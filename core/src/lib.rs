//! kaola-core: copies a camera card to one or more folders.
//!
//! One read of the card feeds every destination, with the checksum computed on the fly. Each
//! file is written under a temporary name and only renamed once it passed its checks, so a copy
//! that looks finished is never a partial file. Checks come in two levels:
//! - Fast: the written size is checked after flushing to disk, and the card is watched for changes.
//! - Full: every copy is also read back from disk, bypassing the system cache, and its checksum
//!   compared with the card's.
//!
//! After the copy the folder gets an MHL checksum list, an HTML report and a hidden record
//! (`.kaola.json`) used to spot clips that were already copied.
//!
//! Based on Bandua by Domingo Olmo Martin (MIT).

pub mod card;
pub mod clips;
pub mod hash;
pub mod history;
pub mod i18n;
pub mod naming;
pub mod plan;
pub mod rawio;
mod report;
pub mod still;
pub mod thumb;

pub use hash::Algo;
pub use history::{Duplicates, Level};
pub use plan::{Filter, Inventory, Item, ItemKind, Layout};

use chrono::{DateTime, Local};
use i18n::{fill, tr};
use plan::{CardFile, FileKind, Planned, Selection};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub const APP_NAME: &str = "考拉考卡";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const BUF: usize = 8 * 1024 * 1024;
/// Blocks read ahead of the writer (each BUF bytes)
const PIPE_BLOCKS: usize = 2;
const PART_SUFFIX: &str = ".kaola-part";
const BAD_SUFFIX: &str = ".校验失败";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Verify {
    #[default]
    Fast,
    Full,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    pub source: PathBuf,
    pub destinations: Vec<PathBuf>,
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub operator: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default = "default_algo")]
    pub algo: Algo,
    /// Report language: "zh" (default) or "en"
    #[serde(default = "default_lang")]
    pub lang: String,
    /// Read the card a second time to catch a failing reader or cable
    #[serde(default)]
    pub source_reread: bool,
    #[serde(default)]
    pub verify: Verify,
    #[serde(default)]
    pub layout: Layout,
    #[serde(default)]
    pub filter: Filter,
    /// Videos, photos and sound in their own subfolders when the copy has more than one kind
    #[serde(default = "default_true")]
    pub split: bool,
    /// Flat layout: also copy clip sidecars and the card's other files. Off: footage only.
    #[serde(default = "default_true")]
    pub extras: bool,
    /// Item ids already copied earlier, left out
    #[serde(default)]
    pub skip_items: Vec<String>,
    /// Card-relative paths of "other" files already copied earlier, left out
    #[serde(default)]
    pub skip_files: Vec<String>,
    /// Only these item ids (retrying failed clips)
    #[serde(default)]
    pub only_items: Option<Vec<String>>,
    /// Add to this existing copy folder (name inside each destination) instead of creating one
    #[serde(default)]
    pub append_to: Option<String>,
    /// Copy folder name template, see `naming`
    #[serde(default = "default_template")]
    pub folder_template: String,
}

fn default_algo() -> Algo {
    Algo::Xxh64
}
fn default_lang() -> String {
    "zh".into()
}
fn default_true() -> bool {
    true
}
fn default_template() -> String {
    naming::DEFAULT_TEMPLATE.into()
}

impl Job {
    /// A job with default options, for tools and tests.
    pub fn new(source: impl Into<PathBuf>, destinations: Vec<PathBuf>) -> Self {
        Job {
            source: source.into(),
            destinations,
            project: String::new(),
            operator: String::new(),
            notes: String::new(),
            algo: Algo::Xxh64,
            lang: default_lang(),
            source_reread: false,
            verify: Verify::Fast,
            layout: Layout::Flat,
            filter: Filter::All,
            split: true,
            extras: true,
            skip_items: vec![],
            skip_files: vec![],
            only_items: None,
            append_to: None,
            folder_template: default_template(),
        }
    }

    fn selection(&self) -> Selection {
        let lg = self.lang.as_str();
        Selection {
            layout: self.layout,
            filter: self.filter,
            split: self.split,
            extras: self.extras,
            skip_items: self.skip_items.iter().cloned().collect(),
            skip_files: self.skip_files.iter().cloned().collect(),
            only_items: self.only_items.as_ref().map(|v| v.iter().cloned().collect()),
            names: plan::DirNames {
                video: tr(lg, "dir_video").into(),
                photo: tr(lg, "dir_photo").into(),
                audio: tr(lg, "dir_audio").into(),
                other: tr(lg, "dir_other").into(),
            },
            aux: tr(lg, "dir_aux").into(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct DestCheck {
    /// Checksum read back from the copy (empty in fast mode)
    pub hash: String,
    pub ok: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileResult {
    /// Card-relative path
    pub rel: String,
    /// Path inside the copy folder
    pub dest: String,
    pub size: u64,
    pub source_hash: String,
    pub dests: Vec<DestCheck>,
    pub ok: bool,
    pub error: Option<String>,
    /// The copies were read back from disk without the system cache (full mode)
    pub uncached: bool,
    /// Index into `Inventory::items`
    pub item: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ItemStatus {
    pub id: String,
    pub name: String,
    pub kind: ItemKind,
    pub ext: String,
    pub bytes: u64,
    pub duration_s: Option<f64>,
    pub res: String,
    pub fps: String,
    /// Card-relative thumbnail path
    pub thumb: Option<String>,
    /// Copied this time
    pub copied: bool,
    /// Already copied earlier, left out
    pub skipped: bool,
    pub ok: bool,
    /// Main file: path in the copy and checksum
    pub dest: Option<String>,
    pub hash: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    pub job: Job,
    pub folder_name: String,
    pub dest_dirs: Vec<PathBuf>,
    pub started: DateTime<Local>,
    pub finished: DateTime<Local>,
    pub duration_s: f64,
    pub card_label: String,
    pub card_model: Option<String>,
    pub card_format: Option<String>,
    pub brand: String,
    /// Files planned for this copy
    pub total_files: usize,
    pub total_bytes: u64,
    pub files_ok: usize,
    pub files_failed: usize,
    pub cancelled: bool,
    pub avg_mb_s: f64,
    pub items: Vec<ItemStatus>,
    pub files: Vec<FileResult>,
    pub reports: Vec<PathBuf>,
    /// Full mode: every read-back bypassed the system cache
    pub uncached: bool,
    /// Changes seen on the card during the copy
    pub source_changes: Vec<String>,
    /// Clips listed by the camera that were not copied (missing on the card)
    pub missing: Vec<String>,
    /// Card files left on the card because only footage was asked for (clip sidecars, other files)
    #[serde(default)]
    pub left_out: Vec<String>,
    /// 1 for the first copy into the folder, 2 when adding to it…
    pub session: u32,
    pub level: Level,
    pub ok: bool,
}

impl Summary {
    pub fn success(&self) -> bool {
        !self.cancelled
            && self.files_failed == 0
            && self.files_ok == self.total_files
            && self.source_changes.is_empty()
            && self.missing.is_empty()
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    Started {
        total_files: usize,
        total_bytes: u64,
        work_bytes: u64,
        folder_name: String,
        /// What this copy takes of each clip (footage only leaves sidecars out): the interface
        /// counts a clip as done when all of these are copied. Empty for a re-verification.
        items: Vec<PlannedItem>,
    },
    File { index: usize, rel: String, size: u64, item: Option<String> },
    Progress { done: u64, total: u64, phase: Phase, file_index: usize },
    FileResult { index: usize, result: FileResult },
    Log { level: String, message: String },
    Finished { summary: Box<Summary> },
    ReverifyFinished { report: ReverifyReport },
}

/// Files of one clip in this copy.
#[derive(Debug, Clone, Serialize)]
pub struct PlannedItem {
    pub id: String,
    pub files: usize,
    pub bytes: u64,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Copy,
    Verify,
    /// Second read of the card
    Source,
}

/// Lists and recognises a card (for the interface, before copying).
pub fn scan(source: &Path) -> Result<Inventory, String> {
    plan::inventory(source)
}

/// Earlier copies of this card in `dest_root`, for the items the job would copy.
pub fn check_duplicates(job: &Job, inv: &Inventory, dest_root: &Path) -> Option<Duplicates> {
    let sel = job.selection();
    // a whole-card backup always goes to a new folder of its own
    if sel.layout == Layout::Mirror {
        return None;
    }
    let ids: Vec<String> = (0..inv.items.len()).filter(|&i| plan::item_selected(inv, &sel, i)).map(|i| inv.items[i].id.clone()).collect();
    history::find_duplicates(dest_root, inv, &sel, &ids)
}

/// Free space on the volume holding `path`.
pub fn free_space(path: &Path) -> Option<u64> {
    fs2::available_space(path).ok()
}

/// Copy folder name from the job's template (default "2026-11-22_项目名_A001C2UL").
pub fn folder_name(job: &Job, card: &card::CardInfo, at: DateTime<Local>) -> String {
    naming::render(
        &job.folder_template,
        &naming::Fields { project: &job.project, card_label: &card.label, camera: card.model.as_deref().unwrap_or(""), at },
    )
}

fn unique_dir(base: &Path, name: &str) -> PathBuf {
    let mut p = base.join(name);
    let mut n = 2;
    while p.exists() {
        p = base.join(format!("{name}_{n}"));
        n += 1;
    }
    p
}

struct Throttle {
    last: Instant,
}
impl Throttle {
    fn ready(&mut self) -> bool {
        if self.last.elapsed() >= Duration::from_millis(80) {
            self.last = Instant::now();
            true
        } else {
            false
        }
    }
}

/// Runs the whole copy. Blocking: call from a dedicated thread.
pub fn run(job: &Job, cancel: &AtomicBool, emit: &mut dyn FnMut(Event)) -> Result<Summary, String> {
    let lg = job.lang.as_str();
    if job.destinations.is_empty() {
        return Err(tr(lg, "err_no_dest").into());
    }
    let started = Local::now();
    let t0 = Instant::now();
    if !job.source.is_dir() {
        return Err(fill(tr(lg, "err_src"), &[("p", job.source.display().to_string())]));
    }
    let inv = plan::inventory(&job.source)?;
    let sel = job.selection();

    for d in &job.destinations {
        if !d.is_dir() {
            return Err(fill(tr(lg, "err_dest"), &[("p", d.display().to_string())]));
        }
        if d.starts_with(&job.source) {
            return Err(fill(tr(lg, "err_dest_in_src"), &[("p", d.display().to_string())]));
        }
    }

    // Copy folders: a new one per destination, or the earlier one when adding to it
    let (dest_dirs, fname): (Vec<PathBuf>, String) = match &job.append_to {
        Some(name) => {
            let dirs: Vec<PathBuf> = job.destinations.iter().map(|d| d.join(name)).collect();
            if let Some(bad) = dirs.iter().find(|d| !d.is_dir()) {
                return Err(fill(tr(lg, "err_append"), &[("p", bad.display().to_string())]));
            }
            (dirs, name.clone())
        }
        None => {
            let name = folder_name(job, &inv.card, started);
            let dirs: Vec<PathBuf> = job.destinations.iter().map(|d| unique_dir(d, &name)).collect();
            // the name actually used ("…_2" when the folder already existed)
            let used = dirs.first().and_then(|d| d.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or(name);
            (dirs, used)
        }
    };
    let mut taken = HashSet::new();
    if job.append_to.is_some() {
        for d in &dest_dirs {
            taken.extend(history::taken_paths(d));
        }
    }
    let planned = plan::plan(&inv, &sel, &taken);
    let total_bytes: u64 = planned.iter().map(|p| inv.files[p.file].size).sum();

    for d in &job.destinations {
        if let Some(free) = free_space(d) {
            if free < total_bytes {
                return Err(fill(
                    tr(lg, "err_space"),
                    &[("p", d.display().to_string()), ("free", hb(lg, free)), ("need", hb(lg, total_bytes))],
                ));
            }
        }
    }
    // nothing to copy (everything already copied, or nothing of the chosen kind): leave the disk untouched
    let nothing = planned.is_empty();
    if !nothing {
        for d in &dest_dirs {
            fs::create_dir_all(d).map_err(|e| fill(tr(lg, "err_create"), &[("p", d.display().to_string()), ("e", e.to_string())]))?;
        }
    }
    let mut records: Vec<history::Record> = dest_dirs
        .iter()
        .map(|d| {
            history::load(d)
                .filter(|r| r.card_id == inv.card.identity())
                .unwrap_or_else(|| history::Record::new(inv.card.identity(), inv.card.label.clone()))
        })
        .collect();
    let session = records.iter().map(|r| r.next_session()).max().unwrap_or(1);

    let n = dest_dirs.len() as u64;
    let readbacks = if job.verify == Verify::Full { n } else { 0 };
    let passes = 1 + readbacks + job.source_reread as u64;
    let work = total_bytes * passes;
    let mut per_item: Vec<PlannedItem> = vec![];
    let mut slot: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    for p in &planned {
        let Some(it) = inv.files[p.file].item else { continue };
        let k = *slot.entry(it).or_insert_with(|| {
            per_item.push(PlannedItem { id: inv.items[it].id.clone(), files: 0, bytes: 0 });
            per_item.len() - 1
        });
        per_item[k].files += 1;
        per_item[k].bytes += inv.files[p.file].size;
    }
    emit(Event::Started { total_files: planned.len(), total_bytes, work_bytes: work, folder_name: fname.clone(), items: per_item });
    emit(Event::Log {
        level: "info".into(),
        message: fill(
            tr(lg, "msg_summary"),
            &[
                ("card", inv.card.label.clone()),
                ("n", planned.len().to_string()),
                ("size", hb(lg, total_bytes)),
                ("d", n.to_string()),
            ],
        ),
    });

    let mut done: u64 = 0;
    let mut results: Vec<FileResult> = Vec::with_capacity(planned.len());
    let mut buf = rawio::AlignedBuf::new(BUF);
    let mut th = Throttle { last: Instant::now() };
    let mut cancelled = false;
    let opts = CopyOpts { algo: job.algo, lang: lg, verify: job.verify, reread: job.source_reread };

    for (i, p) in planned.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            cancelled = true;
            break;
        }
        let f = &inv.files[p.file];
        emit(Event::File { index: i, rel: f.rel.clone(), size: f.size, item: f.item.map(|it| inv.items[it].id.clone()) });
        let finals: Vec<PathBuf> = dest_dirs.iter().map(|d| d.join(&p.dest)).collect();
        let r = copy_and_verify(&opts, f, &finals, &mut buf, cancel, &mut |phase, delta| {
            done += delta;
            if th.ready() {
                emit(Event::Progress { done, total: work, phase, file_index: i });
            }
        });
        // keep the counter exact even when a file failed half way
        done = (results.iter().map(|r| r.size).sum::<u64>() + f.size) * passes;
        emit(Event::Progress { done, total: work, phase: Phase::Copy, file_index: i });

        let mut res = match r {
            Ok(res) => res,
            Err(e) => FileResult {
                rel: f.rel.clone(),
                dest: String::new(),
                size: f.size,
                source_hash: String::new(),
                dests: vec![],
                ok: false,
                error: Some(e),
                uncached: false,
                item: None,
            },
        };
        res.dest = p.dest.clone();
        res.item = f.item;
        if !res.ok {
            emit(Event::Log {
                level: "error".into(),
                message: format!("{} {}：{}", tr(lg, "msg_fail"), res.rel, res.error.clone().unwrap_or_default()),
            });
        }
        emit(Event::FileResult { index: i, result: res.clone() });
        results.push(res);
        if cancel.load(Ordering::Relaxed) {
            cancelled = true;
            break;
        }
    }

    // Whole-card backup: the card's folders too, empty ones included (the files made the others)
    if job.layout == Layout::Mirror && !cancelled {
        let walker = walkdir::WalkDir::new(&job.source)
            .follow_links(false)
            .min_depth(1)
            .into_iter()
            .filter_entry(|e| !plan::is_junk(&e.file_name().to_string_lossy()));
        for e in walker.flatten().filter(|e| e.file_type().is_dir()) {
            let Ok(rel) = e.path().strip_prefix(&job.source) else { continue };
            for d in &dest_dirs {
                if let Err(err) = fs::create_dir_all(d.join(rel)) {
                    emit(Event::Log { level: "warn".into(), message: format!("{}：{err}", d.join(rel).display()) });
                }
            }
        }
    }

    let source_changes = if cancelled { vec![] } else { source_changes(lg, &job.source, &inv, &planned, &results) };
    for c in &source_changes {
        emit(Event::Log { level: "error".into(), message: c.clone() });
    }

    // Reconciliation with the camera's index: every clip it lists must be on the card
    let videos_wanted = matches!(job.filter, Filter::All | Filter::Video) && job.only_items.is_none();
    let missing: Vec<String> = if videos_wanted { inv.missing.clone() } else { vec![] };
    for m in &missing {
        emit(Event::Log { level: "error".into(), message: fill(tr(lg, "msg_missing_clip"), &[("p", m.clone())]) });
    }

    // What "footage only" left on the card: sidecars of the copied clips, the other files
    let planned_files: HashSet<usize> = planned.iter().map(|p| p.file).collect();
    let left_out: Vec<String> = inv
        .files
        .iter()
        .enumerate()
        .filter(|(i, f)| {
            !planned_files.contains(i)
                && match f.kind {
                    FileKind::Sidecar => f.item.is_some_and(|it| plan::item_selected(&inv, &sel, it) && !sel.skip_items.contains(&inv.items[it].id)),
                    FileKind::Other => sel.filter == Filter::All && sel.only_items.is_none() && !sel.skip_files.contains(&f.rel),
                    _ => false,
                }
        })
        .map(|(_, f)| f.rel.clone())
        .collect();

    let items = item_statuses(&inv, &sel, &planned, &results);
    let finished = Local::now();
    let secs = t0.elapsed().as_secs_f64().max(0.001);
    let files_ok = results.iter().filter(|r| r.ok).count();
    let copied_bytes: u64 = results.iter().filter(|r| r.ok).map(|r| r.size).sum();
    let level = if job.verify == Verify::Full { Level::Full } else { Level::Fast };
    let mut summary = Summary {
        job: job.clone(),
        folder_name: fname,
        dest_dirs: dest_dirs.clone(),
        started,
        finished,
        duration_s: secs,
        card_label: inv.card.label.clone(),
        card_model: inv.card.model.clone(),
        card_format: inv.card.format.clone(),
        brand: inv.brand.clone(),
        total_files: planned.len(),
        total_bytes,
        files_ok,
        files_failed: results.len() - files_ok,
        cancelled,
        avg_mb_s: copied_bytes as f64 / 1_000_000.0 / secs,
        items,
        uncached: job.verify == Verify::Full
            && results.iter().any(|r| r.ok)
            && results.iter().filter(|r| r.ok).all(|r| r.uncached),
        files: results,
        reports: vec![],
        source_changes,
        missing,
        left_out,
        session,
        level,
        ok: false,
    };
    summary.ok = summary.success();
    if job.verify == Verify::Full && summary.files_ok > 0 && !summary.uncached {
        emit(Event::Log { level: "warn".into(), message: tr(lg, "msg_cached_warn").into() });
    }

    // Record, checksum list and report in every copy folder
    let rec_files: Vec<history::RecFile> = summary
        .files
        .iter()
        .filter(|r| r.ok)
        .map(|r| history::RecFile {
            src: r.rel.clone(),
            dest: r.dest.clone(),
            size: r.size,
            mtime: inv.files.iter().find(|f| f.rel == r.rel).map(|f| f.mtime_secs()).unwrap_or(0),
            hash: r.source_hash.clone(),
            algo: job.algo.mhl_tag().into(),
        })
        .collect();
    for (d, rec) in dest_dirs.iter().zip(records.iter_mut()).filter(|_| !nothing) {
        if !rec_files.is_empty() {
            rec.sessions.push(history::Session { n: session, date: started, level, verified_at: None, files: rec_files.clone() });
            if let Err(e) = history::save(d, rec, tr(lg, "dir_aux")) {
                emit(Event::Log { level: "error".into(), message: fill(tr(lg, "err_report"), &[("p", d.display().to_string()), ("e", e)]) });
            }
        }
        match report::write_all(&summary, &inv, d) {
            Ok(mut paths) => summary.reports.append(&mut paths),
            Err(e) => emit(Event::Log {
                level: "error".into(),
                message: fill(tr(lg, "err_report"), &[("p", d.display().to_string()), ("e", e)]),
            }),
        }
    }
    emit(Event::Log {
        level: if summary.success() { "ok" } else { "error" }.into(),
        message: if summary.success() {
            fill(
                tr(lg, "msg_done"),
                &[("n", summary.files_ok.to_string()), ("s", format!("{secs:.0}")), ("r", format!("{:.0}", summary.avg_mb_s))],
            )
        } else if cancelled {
            tr(lg, "msg_cancelled").into()
        } else if summary.files_failed == 0 && summary.missing.is_empty() {
            fill(tr(lg, "msg_src_changed"), &[("n", summary.source_changes.len().to_string())])
        } else {
            fill(tr(lg, "msg_done_errors"), &[("n", (summary.files_failed + summary.missing.len()).to_string())])
        },
    });
    emit(Event::Finished { summary: Box::new(summary.clone()) });
    Ok(summary)
}

fn item_statuses(inv: &Inventory, sel: &Selection, planned: &[Planned], results: &[FileResult]) -> Vec<ItemStatus> {
    let mut out = vec![];
    for (ix, it) in inv.items.iter().enumerate() {
        if !plan::item_selected(inv, sel, ix) {
            continue;
        }
        let skipped = sel.skip_items.contains(&it.id);
        let mine: Vec<usize> = planned.iter().enumerate().filter(|(_, p)| inv.files[p.file].item == Some(ix)).map(|(k, _)| k).collect();
        let copied = !mine.is_empty() && mine.iter().all(|&k| results.get(k).is_some());
        let ok = skipped || (copied && mine.iter().all(|&k| results[k].ok));
        let main = mine.first().and_then(|&k| results.get(k));
        out.push(ItemStatus {
            id: it.id.clone(),
            name: it.name.clone(),
            kind: it.kind,
            ext: it.ext.clone(),
            bytes: it.bytes,
            duration_s: it.duration_s,
            res: it.res.clone(),
            fps: it.fps.clone(),
            thumb: it.thumb.clone(),
            copied,
            skipped,
            ok,
            dest: main.map(|r| r.dest.clone()),
            hash: main.map(|r| r.source_hash.clone()).filter(|h| !h.is_empty()),
        });
    }
    out
}

fn part_path(final_path: &Path) -> PathBuf {
    let mut s = final_path.as_os_str().to_owned();
    s.push(PART_SUFFIX);
    PathBuf::from(s)
}

/// Current size and modification time of a card file.
fn source_sig(p: &Path) -> std::io::Result<(u64, filetime::FileTime)> {
    let md = fs::metadata(p)?;
    Ok((md.len(), filetime::FileTime::from_last_modification_time(&md)))
}

/// Is the card file still the one listed at the start?
fn source_unchanged(f: &CardFile) -> bool {
    match source_sig(&f.abs) {
        Ok((size, mt)) => size == f.size && f.mtime.is_none_or(|m| m == mt),
        Err(_) => false,
    }
}

fn read_err(lg: &str, what: &str, e: rawio::ReadError, expected: u64) -> String {
    match e {
        rawio::ReadError::Io(e) => format!("{what}：{e}"),
        rawio::ReadError::Short(got) => {
            format!("{what}：{}", fill(tr(lg, "err_short"), &[("got", got.to_string()), ("exp", expected.to_string())]))
        }
        rawio::ReadError::Long => format!("{what}：{}", fill(tr(lg, "err_long"), &[("exp", expected.to_string())])),
        rawio::ReadError::Abort(m) => m,
    }
}

#[cfg(test)]
thread_local! {
    /// Test hook: called just before the second card read.
    static BEFORE_REREAD: std::cell::Cell<Option<fn(&Path)>> = const { std::cell::Cell::new(None) };
    /// Test hook: called on each temporary copy right after it was flushed to disk.
    static AFTER_WRITE: std::cell::Cell<Option<fn(&Path)>> = const { std::cell::Cell::new(None) };
    /// Test hook: writing fails once this many bytes of a file were written.
    static FAIL_WRITE_AT: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
    /// Test hook: the user cancels once this many bytes of a file were written.
    static CANCEL_WRITE_AT: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

struct CopyOpts<'a> {
    algo: Algo,
    lang: &'a str,
    verify: Verify,
    reread: bool,
}

fn copy_and_verify(
    o: &CopyOpts,
    f: &CardFile,
    finals: &[PathBuf],
    buf: &mut [u8],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Phase, u64),
) -> Result<FileResult, String> {
    let parts: Vec<PathBuf> = finals.iter().map(|p| part_path(p)).collect();
    // nothing half-written is left behind when something fails before the rename
    copy_and_verify_inner(o, f, finals, &parts, buf, cancel, progress).inspect_err(|_| cleanup(&parts))
}

fn copy_and_verify_inner(
    o: &CopyOpts,
    f: &CardFile,
    finals: &[PathBuf],
    parts: &[PathBuf],
    buf: &mut [u8],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Phase, u64),
) -> Result<FileResult, String> {
    let lg = o.lang;
    let cancelled = || -> Result<(), String> {
        if cancel.load(Ordering::Relaxed) {
            Err(tr(lg, "cancelled_word").into())
        } else {
            Ok(())
        }
    };

    // 0. Is the card file still the one listed?
    if !source_unchanged(f) {
        return Err(tr(lg, "err_src_changed").into());
    }

    // 1. Copy: one read of the card, written to every destination
    let (mut src, _) = rawio::open_uncached(&f.abs).map_err(|e| format!("{}：{e}", tr(lg, "src_read")))?;
    let mut outs: Vec<File> = vec![];
    for p in parts {
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("{}：{e}", parent.display()))?;
        }
        let out = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(p)
            .map_err(|e| format!("{} {}：{e}", tr(lg, "write"), p.display()))?;
        rawio::prepare_write(&out);
        outs.push(out);
    }
    // Reading the next block and writing this one happen at the same time: a reader thread hands
    // full blocks over, this thread hashes and writes them. A copy then runs at the speed of the
    // slower side instead of the two added up (card reader 250 MB/s, NAS 100 MB/s: 72 -> ~100).
    let mut h = hash::Hasher::new(o.algo);
    let (full_tx, full_rx) = mpsc::sync_channel::<Vec<u8>>(PIPE_BLOCKS);
    let (free_tx, free_rx) = mpsc::channel::<Vec<u8>>();
    for _ in 0..=PIPE_BLOCKS {
        let _ = free_tx.send(Vec::with_capacity(buf.len()));
    }
    let read_buf: &mut [u8] = &mut *buf; // lent to the reader thread until the scope ends
    let (read_result, write_result) = std::thread::scope(|scope| {
        let reader = scope.spawn(move || {
            rawio::read_sized(&mut src, f.size, read_buf, |data| {
                if cancel.load(Ordering::Relaxed) {
                    return Err(tr(lg, "cancelled_word").into());
                }
                // the writer stopped (write error, cancel): its side of the pipe is gone
                let mut block = free_rx.recv().map_err(|_| String::new())?;
                block.clear();
                block.extend_from_slice(data);
                full_tx.send(block).map_err(|_| String::new())
            })
        });
        let written = (|| -> Result<(), String> {
            let (full_rx, free_tx) = (full_rx, free_tx); // dropped on return: stops the reader
            #[cfg(test)]
            let mut written = 0u64;
            for block in full_rx.iter() {
                cancelled()?;
                #[cfg(test)]
                {
                    if FAIL_WRITE_AT.with(|c| c.get()).is_some_and(|at| written >= at) {
                        return Err("simulated write failure".into());
                    }
                    if CANCEL_WRITE_AT.with(|c| c.get()).is_some_and(|at| written >= at) {
                        cancel.store(true, Ordering::Relaxed);
                        cancelled()?;
                    }
                    written += block.len() as u64;
                }
                h.update(&block);
                for (out, p) in outs.iter_mut().zip(parts) {
                    out.write_all(&block).map_err(|e| format!("{} {}：{e}", tr(lg, "write"), p.display()))?;
                }
                progress(Phase::Copy, block.len() as u64);
                let _ = free_tx.send(block);
            }
            Ok(())
        })();
        (reader.join(), written)
    });
    write_result?;
    match read_result {
        Ok(r) => r.map_err(|e| read_err(lg, tr(lg, "src_read"), e, f.size))?,
        Err(_) => return Err(tr(lg, "src_read").into()),
    }
    // physically on disk (F_FULLFSYNC on macOS, plain fsync on network shares), then out of the cache
    for out in &outs {
        rawio::flush_to_disk(out).map_err(|e| format!("{}：{e}", tr(lg, "sync")))?;
        rawio::drop_cache(out);
    }
    drop(outs);
    let source_hash = h.finish_hex();
    #[cfg(test)]
    if let Some(hook) = AFTER_WRITE.with(|c| c.get()) {
        parts.iter().for_each(|p| hook(p));
    }

    // 2. Check each copy
    let mut dests = vec![];
    let mut uncached = true;
    let mut check_error: Option<String> = None;
    for p in parts {
        match o.verify {
            Verify::Fast => {
                // size of what actually landed on disk
                let got = fs::metadata(p).map(|m| m.len()).map_err(|e| format!("{} {}：{e}", tr(lg, "readback"), p.display()))?;
                if got != f.size && check_error.is_none() {
                    check_error = Some(fill(tr(lg, "err_size"), &[("got", got.to_string()), ("exp", f.size.to_string())]));
                }
                dests.push(DestCheck { hash: String::new(), ok: got == f.size });
                uncached = false;
            }
            Verify::Full => {
                let (mut rf, unc) = rawio::open_uncached(p).map_err(|e| format!("{} {}：{e}", tr(lg, "readback"), p.display()))?;
                uncached &= unc;
                let mut hh = hash::Hasher::new(o.algo);
                rawio::read_sized(&mut rf, f.size, buf, |data| {
                    cancelled()?;
                    hh.update(data);
                    progress(Phase::Verify, data.len() as u64);
                    Ok(())
                })
                .map_err(|e| read_err(lg, &format!("{} {}", tr(lg, "readback"), p.display()), e, f.size))?;
                let hx = hh.finish_hex();
                if hx != source_hash && check_error.is_none() {
                    check_error = Some(tr(lg, "err_hash").into());
                }
                dests.push(DestCheck { ok: hx == source_hash, hash: hx });
            }
        }
    }

    // 3. Second card read: a failing reader or cable does not return the same data twice
    let mut source_error: Option<String> = None;
    if o.reread {
        #[cfg(test)]
        if let Some(hook) = BEFORE_REREAD.with(|c| c.get()) {
            hook(&f.abs);
        }
        let mut h2 = hash::Hasher::new(o.algo);
        let r = rawio::open_uncached(&f.abs).map_err(rawio::ReadError::Io).and_then(|(mut s2, _)| {
            rawio::read_sized(&mut s2, f.size, buf, |data| {
                cancelled()?;
                h2.update(data);
                progress(Phase::Source, data.len() as u64);
                Ok(())
            })
        });
        match r {
            Ok(()) if h2.finish_hex() == source_hash => {}
            Ok(()) => source_error = Some(tr(lg, "err_src_unstable").into()),
            Err(rawio::ReadError::Abort(m)) => return Err(m),
            Err(rawio::ReadError::Io(e)) => source_error = Some(format!("{}：{e}", tr(lg, "err_src_reread"))),
            Err(_) => source_error = Some(tr(lg, "err_src_changed").into()),
        }
    }

    // 4. Did the card file change meanwhile?
    if source_error.is_none() && !source_unchanged(f) {
        source_error = Some(tr(lg, "err_src_changed").into());
    }

    // 5. Final name and original modification time, or a visible failure marker
    let trusted = source_error.is_none() && dests.iter().all(|d| d.ok);
    let mut error = source_error.or(check_error);
    for (p, fin) in parts.iter().zip(finals) {
        if trusted {
            if let Err(e) = fs::rename(p, fin) {
                error = Some(format!("{}：{e}", tr(lg, "rename")));
            } else if let Some(mt) = f.mtime {
                let _ = filetime::set_file_mtime(fin, mt);
            }
        } else {
            let mut bad = fin.as_os_str().to_owned();
            bad.push(BAD_SUFFIX);
            let _ = fs::rename(p, PathBuf::from(bad));
        }
    }
    Ok(FileResult {
        rel: f.rel.clone(),
        dest: String::new(),
        size: f.size,
        source_hash,
        dests,
        ok: trusted && error.is_none(),
        error,
        uncached: o.verify == Verify::Full && uncached,
        item: None,
    })
}

fn cleanup(parts: &[PathBuf]) {
    for p in parts {
        let _ = fs::remove_file(p);
    }
}

/// Compares the card at the end with its state at the start: new media (not copied),
/// copied files that changed or disappeared.
fn source_changes(lg: &str, source: &Path, before: &Inventory, planned: &[Planned], results: &[FileResult]) -> Vec<String> {
    let after = match plan::inventory(source) {
        Ok(inv) => inv,
        Err(e) => return vec![fill(tr(lg, "chg_unreadable"), &[("e", e)])],
    };
    let old: std::collections::HashMap<&str, &CardFile> = before.files.iter().map(|f| (f.rel.as_str(), f)).collect();
    let new: std::collections::HashMap<&str, &CardFile> = after.files.iter().map(|f| (f.rel.as_str(), f)).collect();
    let mut changes = vec![];
    for f in &after.files {
        if !old.contains_key(f.rel.as_str()) && !matches!(f.kind, FileKind::Thumb | FileKind::System) {
            changes.push(fill(tr(lg, "chg_added"), &[("p", f.rel.clone())]));
        }
    }
    for (k, p) in planned.iter().enumerate() {
        let copied_ok = results.get(k).is_some_and(|r| r.ok);
        if !copied_ok {
            continue;
        }
        let o = &before.files[p.file];
        match new.get(o.rel.as_str()) {
            None => changes.push(fill(tr(lg, "chg_removed"), &[("p", o.rel.clone())])),
            Some(n) if n.size != o.size || n.mtime != o.mtime => changes.push(fill(tr(lg, "chg_modified"), &[("p", o.rel.clone())])),
            _ => {}
        }
    }
    changes
}

/// Human-readable size (decimal units, like Finder).
pub fn hb(_lang: &str, b: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut v = b as f64;
    let mut u = 0;
    while v >= 1000.0 && u < units.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    match u {
        0 => format!("{b} B"),
        _ if v >= 100.0 => format!("{v:.0} {}", units[u]),
        _ => format!("{v:.1} {}", units[u]),
    }
}

// ------------------------------------------------------------------ re-verification

/// One line of an MHL file
struct MhlEntry {
    rel: String,
    size: Option<u64>,
    algo: Algo,
    hash: String,
}

fn parse_mhl(txt: &str) -> Result<Vec<MhlEntry>, String> {
    let mut out = vec![];
    for block in txt.split("<hash>").skip(1) {
        let tag = |t: &str| -> Option<String> {
            let a = block.find(&format!("<{t}>"))? + t.len() + 2;
            let b = block[a..].find(&format!("</{t}>"))? + a;
            Some(report::xml_unescape(&block[a..b]))
        };
        let Some(rel) = tag("file") else { continue };
        let (algo, hash) = [Algo::Xxh64, Algo::Xxh3, Algo::Md5, Algo::Sha1]
            .into_iter()
            .find_map(|a| tag(a.mhl_tag()).map(|h| (a, h.trim().to_ascii_lowercase())))
            .ok_or_else(|| format!("no checksum for {rel}"))?;
        let size = tag("size").and_then(|v| v.trim().parse::<u64>().ok());
        out.push(MhlEntry { rel: rel.replace('\\', "/"), size, algo, hash });
    }
    Ok(out)
}

fn rel_string(p: &Path) -> String {
    p.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/")
}

/// A path from an MHL list (relative to the list's folder `dir`) as a path in the copy folder.
fn resolve_rel(dir: &str, file: &str) -> String {
    let mut parts: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    for seg in file.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

/// Result of a re-verification.
#[derive(Debug, Clone, Serialize)]
pub struct ReverifyReport {
    pub folder: PathBuf,
    pub checked: usize,
    pub total_files: usize,
    pub files_ok: usize,
    /// Listed but not found
    pub missing: usize,
    /// Checksum (or size) no longer matches
    pub mismatched: usize,
    pub errors: Vec<String>,
    /// Present in the folder but not listed (not verified)
    pub extra: Vec<String>,
    pub cancelled: bool,
    pub ok: bool,
    pub mhls: Vec<PathBuf>,
    pub started: DateTime<Local>,
    pub finished: DateTime<Local>,
    pub duration_s: f64,
    pub total_bytes: u64,
    /// Every read bypassed the system cache
    pub uncached: bool,
    pub reports: Vec<PathBuf>,
    #[serde(skip)]
    pub files: Vec<FileResult>,
}

/// Re-verifies a copy folder against all its MHL lists: every file is read back from disk
/// (bypassing the system cache) and its checksum compared. Marks the record as verified.
pub fn reverify_folder(folder: &Path, lang: &str, cancel: &AtomicBool, emit: &mut dyn FnMut(Event)) -> Result<ReverifyReport, String> {
    let lg = lang;
    let started = Local::now();
    let t0 = Instant::now();
    // lists at the top of the copy (older copies) and in its "not footage" folder
    let list_mhls = |dir: &Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("mhl")))
            .collect();
        v.sort();
        v
    };
    if !folder.is_dir() {
        return Err(format!("{} : {}", folder.display(), tr(lg, "err_missing")));
    }
    let mut mhls = list_mhls(folder);
    for a in history::AUX_DIRS {
        mhls.extend(list_mhls(&folder.join(a)));
    }
    if mhls.is_empty() {
        return Err(fill(tr(lg, "err_no_mhl"), &[("p", folder.display().to_string())]));
    }
    // later lists win for the same file
    let mut entries: Vec<MhlEntry> = vec![];
    for m in &mhls {
        let txt = fs::read_to_string(m).map_err(|e| format!("{} : {e}", m.display()))?;
        let list_dir = m.parent().and_then(|p| p.strip_prefix(folder).ok()).map(rel_string).unwrap_or_default();
        for mut e in parse_mhl(&txt)? {
            e.rel = resolve_rel(&list_dir, &e.rel);
            entries.retain(|x| x.rel != e.rel);
            entries.push(e);
        }
    }
    if entries.is_empty() {
        return Err(fill(tr(lg, "err_mhl_empty"), &[("p", folder.display().to_string())]));
    }
    let sizes: Vec<u64> = entries
        .iter()
        .map(|e| e.size.or_else(|| fs::metadata(folder.join(&e.rel)).ok().map(|m| m.len())).unwrap_or(0))
        .collect();
    let total_bytes: u64 = sizes.iter().sum();
    let fname = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    emit(Event::Started { total_files: entries.len(), total_bytes, work_bytes: total_bytes, folder_name: fname, items: vec![] });
    emit(Event::Log {
        level: "info".into(),
        message: fill(
            tr(lg, "msg_reverify"),
            &[("p", folder.display().to_string()), ("n", entries.len().to_string()), ("size", hb(lg, total_bytes))],
        ),
    });

    let mut buf = rawio::AlignedBuf::new(BUF);
    let mut th = Throttle { last: Instant::now() };
    let mut done = 0u64;
    let (mut checked, mut files_ok, mut missing, mut mismatched) = (0, 0, 0, 0);
    let mut errors = vec![];
    let mut results: Vec<FileResult> = vec![];
    let mut cancelled = false;
    for (i, (e, &size)) in entries.iter().zip(&sizes).enumerate() {
        if cancel.load(Ordering::Relaxed) {
            cancelled = true;
            break;
        }
        emit(Event::File { index: i, rel: e.rel.clone(), size, item: None });
        let p = folder.join(&e.rel);
        let mut h = hash::Hasher::new(e.algo);
        let base = done;
        let mut uncached = false;
        let res: Result<(), (bool, String)> = match rawio::open_uncached(&p) {
            Err(_) => Err((true, tr(lg, "err_missing").into())),
            Ok((mut f, unc)) => {
                uncached = unc;
                rawio::read_sized(&mut f, size, &mut buf, |d| {
                    if cancel.load(Ordering::Relaxed) {
                        return Err(tr(lg, "cancelled_word").into());
                    }
                    h.update(d);
                    done += d.len() as u64;
                    if th.ready() {
                        emit(Event::Progress { done, total: total_bytes, phase: Phase::Verify, file_index: i });
                    }
                    Ok(())
                })
                .map_err(|err| match err {
                    rawio::ReadError::Abort(m) => (false, m),
                    other => (false, read_err(lg, tr(lg, "reading"), other, size)),
                })
            }
        };
        if cancel.load(Ordering::Relaxed) {
            cancelled = true;
            break;
        }
        done = base + size;
        emit(Event::Progress { done, total: total_bytes, phase: Phase::Verify, file_index: i });
        checked += 1;
        let actual = h.finish_hex();
        let error = match res {
            Ok(()) if actual == e.hash => None,
            Ok(()) => {
                mismatched += 1;
                Some(tr(lg, "err_hash_changed").to_string())
            }
            Err((true, m)) => {
                missing += 1;
                Some(m)
            }
            Err((false, m)) => {
                mismatched += 1;
                Some(m)
            }
        };
        let ok = error.is_none();
        if ok {
            files_ok += 1;
        } else {
            let m = format!("{} {}：{}", tr(lg, "msg_fail"), e.rel, error.clone().unwrap_or_default());
            emit(Event::Log { level: "error".into(), message: m.clone() });
            errors.push(m);
        }
        let is_missing = error.as_deref() == Some(tr(lg, "err_missing"));
        let result = FileResult {
            rel: e.rel.clone(),
            dest: e.rel.clone(),
            size,
            source_hash: e.hash.clone(),
            dests: if is_missing { vec![] } else { vec![DestCheck { ok, hash: actual }] },
            ok,
            error,
            uncached,
            item: None,
        };
        emit(Event::FileResult { index: i, result: result.clone() });
        results.push(result);
    }

    // Files in the folder that no list mentions (our own reports and record excluded)
    let mut extra = vec![];
    if !cancelled {
        let listed: HashSet<String> = entries.iter().map(|e| e.rel.to_ascii_lowercase()).collect();
        let stem = folder.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        for w in walkdir::WalkDir::new(folder).into_iter().flatten() {
            if !w.file_type().is_file() {
                continue;
            }
            let Ok(rel) = w.path().strip_prefix(folder) else { continue };
            let rel = rel_string(rel);
            let name = rel.rsplit('/').next().unwrap_or(&rel);
            // our own files: the record, the lists and the reports, at the top or in the "not footage" folder
            let low = name.to_ascii_lowercase();
            let parent = rel.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
            let ours = (parent.is_empty() || history::is_aux_dir(parent))
                && (name.starts_with(history::RECORD_FILE)
                    || low.ends_with(".mhl")
                    || (low.ends_with(".html") && (parent.is_empty() && low.starts_with(&stem) || !parent.is_empty())));
            if !listed.contains(&rel.to_ascii_lowercase()) && !ours && !plan::is_junk(name) {
                extra.push(rel);
            }
        }
        extra.sort();
        for (n, x) in extra.iter().enumerate() {
            if n == 20 {
                emit(Event::Log { level: "warn".into(), message: fill(tr(lg, "msg_extra_more"), &[("n", (extra.len() - 20).to_string())]) });
                break;
            }
            emit(Event::Log { level: "warn".into(), message: fill(tr(lg, "msg_extra"), &[("p", x.clone())]) });
        }
    }

    let ok = !cancelled && errors.is_empty() && checked == entries.len();
    emit(Event::Log {
        level: if ok { "ok" } else { "error" }.into(),
        message: if cancelled {
            tr(lg, "msg_reverify_cancelled").into()
        } else if ok {
            fill(tr(lg, "msg_reverify_ok"), &[("n", files_ok.to_string())])
        } else {
            fill(tr(lg, "msg_reverify_err"), &[("n", errors.len().to_string())])
        },
    });
    let mut report = ReverifyReport {
        folder: folder.to_path_buf(),
        checked,
        total_files: entries.len(),
        files_ok,
        missing,
        mismatched,
        errors,
        extra,
        cancelled,
        ok,
        mhls,
        started,
        finished: Local::now(),
        duration_s: t0.elapsed().as_secs_f64().max(0.001),
        total_bytes,
        uncached: results.iter().any(|r| r.dests.len() == 1) && results.iter().filter(|r| r.dests.len() == 1).all(|r| r.uncached),
        reports: vec![],
        files: results,
    };
    if ok {
        if let Some(mut rec) = history::load(folder) {
            let now = Local::now();
            rec.sessions.iter_mut().for_each(|s| s.verified_at = Some(now));
            let _ = history::save(folder, &rec, tr(lg, "dir_aux"));
        }
    }
    // a read-only disk is not an error for the verification itself
    match report::write_reverify(&report, lg) {
        Ok(p) => report.reports = p,
        Err(e) => emit(Event::Log {
            level: "warn".into(),
            message: fill(tr(lg, "err_report"), &[("p", report.folder.display().to_string()), ("e", e)]),
        }),
    }
    emit(Event::ReverifyFinished { report: report.clone() });
    Ok(report)
}

/// Re-verification without an interface: number of files checked and the errors.
pub fn verify_folder(folder: &Path, cancel: &AtomicBool) -> Result<(usize, Vec<String>), String> {
    let r = reverify_folder(folder, "zh", cancel, &mut |_| {})?;
    Ok((r.checked, r.errors))
}

#[cfg(test)]
mod tests;
