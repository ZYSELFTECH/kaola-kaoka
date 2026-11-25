// 考拉考卡 desktop shell: exposes the copy engine (kaola-core) to the web interface in ../ui.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use kaola_core::still::{self, StillJob};
use kaola_core::{check_duplicates, free_space, reverify_folder, run, scan, thumb, Event, Inventory, Job};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

/// Name of the event channel the interface listens to.
const EVENTS: &str = "kaola";

#[derive(Default)]
struct AppState {
    /// Cancel flag of the running copy or re-verification, if any
    cancel: Mutex<Option<Arc<AtomicBool>>>,
}

#[derive(serde::Serialize)]
struct Volume {
    path: String,
    name: String,
}

#[derive(serde::Serialize)]
struct DiskInfo {
    path: String,
    name: String,
    volume: String,
    free: Option<u64>,
    total: Option<u64>,
}

/// Top-level folders that cameras write. A volume with one of them is offered as a card;
/// other drives (the startup disk, project drives) are never listed nor scanned.
fn looks_like_card(root: &Path) -> bool {
    let Ok(rd) = std::fs::read_dir(root) else { return false };
    rd.flatten().any(|e| {
        let n = e.file_name().to_string_lossy().to_ascii_uppercase();
        matches!(n.as_str(), "DCIM" | "PRIVATE" | "XDROOT" | "AVF_INFO" | "MP_ROOT" | "CLIP" | "CONTENTS" | "BPAV")
            || n.ends_with("_CINE")
            || n.ends_with(".RDM")
    })
}

/// Camera cards currently mounted under /Volumes.
#[tauri::command]
fn list_volumes() -> Vec<Volume> {
    let mut out = vec![];
    let Ok(rd) = std::fs::read_dir("/Volumes") else { return out };
    for e in rd.flatten() {
        let p = e.path();
        // the startup disk appears here as a link to "/"
        if e.file_type().map(|t| t.is_symlink()).unwrap_or(true) || !p.is_dir() {
            continue;
        }
        if looks_like_card(&p) {
            out.push(Volume { path: p.display().to_string(), name: e.file_name().to_string_lossy().into_owned() });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

#[tauri::command]
async fn scan_card(path: String) -> Result<Inventory, String> {
    tauri::async_runtime::spawn_blocking(move || scan(Path::new(&path))).await.map_err(|e| e.to_string())?
}

/// A JPEG preview of a card image as a data: URL. Only JPEG files inside `card` are read.
#[tauri::command]
async fn thumb(card: String, rel: String) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let rel_path = Path::new(&rel);
        if rel_path.components().any(|c| !matches!(c, Component::Normal(_))) {
            return None;
        }
        let lower = rel.to_ascii_lowercase();
        if !(lower.ends_with(".jpg") || lower.ends_with(".jpeg")) {
            return None;
        }
        let card = Path::new(&card).canonicalize().ok()?;
        let p = card.join(rel_path).canonicalize().ok()?;
        if !p.starts_with(&card) {
            return None;
        }
        let data = thumb::jpeg_preview(&p, 512 * 1024)?;
        Some(format!("data:image/jpeg;base64,{}", thumb::base64(&data)))
    })
    .await
    .ok()
    .flatten()
}

#[tauri::command]
fn disk_info(path: String) -> Option<DiskInfo> {
    let p = PathBuf::from(&path);
    if !p.is_dir() {
        return None;
    }
    let volume = match p.strip_prefix("/Volumes").ok().and_then(|r| r.components().next()) {
        Some(c) => c.as_os_str().to_string_lossy().into_owned(),
        None => "本机硬盘".into(),
    };
    Some(DiskInfo {
        name: p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.clone()),
        volume,
        free: free_space(&p),
        total: fs2_total(&p),
        path,
    })
}

fn fs2_total(p: &Path) -> Option<u64> {
    fs2::total_space(p).ok()
}

/// Folder picker. `start`: last folder chosen for this role; the dialog opens in its parent.
#[tauri::command]
async fn pick_folder(app: AppHandle, start: Option<String>) -> Option<String> {
    let mut dialog = app.dialog().file();
    if let Some(s) = start.filter(|s| !s.is_empty()) {
        let p = PathBuf::from(s);
        let dir = p.parent().filter(|d| d.is_dir()).map(|d| d.to_path_buf()).unwrap_or(p);
        if dir.is_dir() {
            dialog = dialog.set_directory(dir);
        }
    }
    dialog.blocking_pick_folder().map(|p| p.to_string())
}

#[tauri::command]
async fn duplicates(job: Job) -> Result<Option<kaola_core::Duplicates>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let inv = scan(&job.source)?;
        let dest = job.destinations.first().ok_or("no destination")?;
        Ok(check_duplicates(&job, &inv, dest))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Runs a long task (copy, re-verification, stills) on its own thread, one at a time,
/// cancellable. Engine events go to the interface on the "kaola" channel; an error that stops
/// the task before it starts goes as `{ type: "fatal", message }`.
fn spawn_task<E, F>(app: AppHandle, state: State<AppState>, task: F) -> Result<(), String>
where
    E: serde::Serialize,
    F: FnOnce(&AtomicBool, &mut dyn FnMut(E)) -> Result<(), String> + Send + 'static,
{
    let mut guard = state.cancel.lock().unwrap();
    if guard.is_some() {
        return Err("已经有一个任务在进行".into());
    }
    let flag = Arc::new(AtomicBool::new(false));
    *guard = Some(flag.clone());
    drop(guard);
    std::thread::spawn(move || {
        let app2 = app.clone();
        let res = task(&flag, &mut |e: E| {
            let _ = app2.emit(EVENTS, &e);
        });
        if let Some(st) = app.try_state::<AppState>() {
            *st.cancel.lock().unwrap() = None;
        }
        if let Err(message) = res {
            let _ = app.emit(EVENTS, serde_json::json!({ "type": "fatal", "message": message }));
        }
    });
    Ok(())
}

/// True when ffmpeg is available (bundled in the app, or installed) for stills.
#[tauri::command]
fn stills_ready() -> bool {
    still::Tools::find().is_some()
}

/// Default folder for the stills of `source` (see `still::default_out_dir`).
#[tauri::command]
async fn stills_default_dir(source: String, dest: Option<String>) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let inv = scan(Path::new(&source)).ok()?;
        still::default_out_dir(Path::new(&source), &inv, dest.as_deref().map(Path::new)).map(|p| p.display().to_string())
    })
    .await
    .ok()
    .flatten()
}

/// The frame a still would take at `at` seconds, small, as a data: URL. Only files inside
/// `card` are read.
#[tauri::command]
async fn still_preview(card: String, rel: String, at: f64) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let rel_path = Path::new(&rel);
        if rel_path.components().any(|c| !matches!(c, Component::Normal(_))) {
            return None;
        }
        let card = Path::new(&card).canonicalize().ok()?;
        let p = card.join(rel_path).canonicalize().ok()?;
        if !p.starts_with(&card) {
            return None;
        }
        let tools = still::Tools::find()?;
        let data = still::preview(&tools, &p, at, 360).ok()?;
        Some(format!("data:image/jpeg;base64,{}", thumb::base64(&data)))
    })
    .await
    .ok()
    .flatten()
}

/// File picker for a 3D LUT (.cube).
#[tauri::command]
async fn pick_lut(app: AppHandle) -> Option<String> {
    app.dialog().file().add_filter("LUT", &["cube", "CUBE"]).blocking_pick_file().map(|p| p.to_string())
}

#[tauri::command]
fn start_stills(app: AppHandle, state: State<AppState>, job: StillJob) -> Result<(), String> {
    let tools = still::Tools::find().ok_or("找不到 ffmpeg")?;
    spawn_task(app, state, move |flag, emit| {
        let inv = scan(&job.source)?;
        still::export(&job, &inv, &tools, flag, emit).map(|_| ())
    })
}

#[tauri::command]
fn start_copy(app: AppHandle, state: State<AppState>, job: Job) -> Result<(), String> {
    spawn_task(app, state, move |flag, emit: &mut dyn FnMut(Event)| run(&job, flag, emit).map(|_| ()))
}

#[tauri::command]
fn start_reverify(app: AppHandle, state: State<AppState>, folder: String) -> Result<(), String> {
    spawn_task(app, state, move |flag, emit: &mut dyn FnMut(Event)| reverify_folder(Path::new(&folder), "zh", flag, emit).map(|_| ()))
}

#[tauri::command]
fn cancel_task(state: State<AppState>) {
    if let Some(f) = state.cancel.lock().unwrap().as_ref() {
        f.store(true, Ordering::Relaxed);
    }
}

#[tauri::command]
fn reveal_path(app: AppHandle, path: String) -> Result<(), String> {
    app.opener().reveal_item_in_dir(path).map_err(|e| e.to_string())
}

#[tauri::command]
fn open_license(app: AppHandle) -> Result<(), String> {
    let p = app.path().resource_dir().map_err(|e| e.to_string())?.join("LICENSE.txt");
    app.opener().open_path(p.display().to_string(), None::<&str>).map_err(|e| e.to_string())
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            list_volumes,
            scan_card,
            thumb,
            disk_info,
            pick_folder,
            duplicates,
            start_copy,
            start_reverify,
            stills_ready,
            stills_default_dir,
            still_preview,
            pick_lut,
            start_stills,
            cancel_task,
            reveal_path,
            open_license
        ])
        .run(tauri::generate_context!())
        .expect("考拉考卡 failed to start");
}
