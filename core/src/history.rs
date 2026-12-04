//! Copy records and duplicate detection.
//!
//! Every copy folder gets a hidden `.kaola.json` listing, for each session, which card file went
//! where (size, modification time, hash). Before a new copy, the records of the folders in the
//! destination are read: a card file counts as already copied when the same card (MEDIAPRO
//! mediaId, or volume name) had a file at the same path with the same size and modification
//! time, and that copy is still there with the right size. Nothing is re-read, so the check is quick.

use crate::plan::{FileKind, Inventory};
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

pub const RECORD_FILE: &str = ".kaola.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Written in full, sizes checked, card unchanged
    #[default]
    Fast,
    /// Every copy read back from disk and its hash compared
    Full,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecFile {
    /// Card-relative path
    pub src: String,
    /// Path inside the copy folder
    pub dest: String,
    pub size: u64,
    /// Modification time on the card, Unix seconds
    pub mtime: i64,
    pub hash: String,
    pub algo: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    /// 1 for the first copy into this folder, 2 for the next one…
    pub n: u32,
    pub date: DateTime<Local>,
    pub level: Level,
    /// Set when a later re-verification read everything back without error
    #[serde(default)]
    pub verified_at: Option<DateTime<Local>>,
    pub files: Vec<RecFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    pub version: u32,
    pub app: String,
    pub card_id: String,
    pub card_label: String,
    pub sessions: Vec<Session>,
}

impl Record {
    pub fn new(card_id: String, card_label: String) -> Self {
        Record { version: 1, app: format!("{} {}", crate::APP_NAME, crate::APP_VERSION), card_id, card_label, sessions: vec![] }
    }
    pub fn next_session(&self) -> u32 {
        self.sessions.iter().map(|s| s.n).max().unwrap_or(0) + 1
    }
}

/// Names of the folder that holds everything that is not footage (record, checksum lists,
/// reports, clip sidecars), in every interface language. Copies made before this folder existed
/// keep those files at the top of the copy folder; both places are read.
pub const AUX_DIRS: &[&str] = &["_附属文件", "_Extras"];

/// Is this top-level folder of a copy our "not footage" folder?
pub fn is_aux_dir(name: &str) -> bool {
    AUX_DIRS.iter().any(|a| a.eq_ignore_ascii_case(name))
}

/// The copy's "not footage" folder: the one already there, else `preferred` (not created).
pub fn aux_dir(folder: &Path, preferred: &str) -> PathBuf {
    AUX_DIRS
        .iter()
        .map(|a| folder.join(a))
        .find(|p| p.is_dir())
        .unwrap_or_else(|| folder.join(preferred))
}

/// Where the record of a copy folder is, if it has one.
pub fn record_path(folder: &Path) -> Option<PathBuf> {
    AUX_DIRS
        .iter()
        .map(|a| folder.join(a).join(RECORD_FILE))
        .chain(std::iter::once(folder.join(RECORD_FILE)))
        .find(|p| p.is_file())
}

pub fn load(folder: &Path) -> Option<Record> {
    let txt = fs::read_to_string(record_path(folder)?).ok()?;
    serde_json::from_str(&txt).ok()
}

/// Writes the record where it already is, else into the "not footage" folder
/// (atomically: temp file then rename).
pub fn save(folder: &Path, rec: &Record, aux_name: &str) -> Result<(), String> {
    let path = record_path(folder).unwrap_or_else(|| aux_dir(folder, aux_name).join(RECORD_FILE));
    let dir = path.parent().unwrap_or(folder);
    fs::create_dir_all(dir).map_err(|e| format!("{} : {e}", dir.display()))?;
    let data = serde_json::to_vec_pretty(rec).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("{RECORD_FILE}.tmp"));
    fs::write(&tmp, data).map_err(|e| format!("{} : {e}", tmp.display()))?;
    fs::rename(&tmp, &path).map_err(|e| format!("{} : {e}", path.display()))
}

#[derive(Debug, Clone, Serialize)]
pub struct Duplicates {
    /// Copy folder that already holds these files
    pub folder: PathBuf,
    pub folder_name: String,
    /// Date of the latest session in that folder
    pub date: DateTime<Local>,
    /// Item ids whose every file is already there
    pub items: Vec<String>,
    /// Item ids not yet copied (or only partly)
    pub fresh_items: Vec<String>,
    /// Card-relative paths of "other" files already there
    pub other_files: Vec<String>,
}

/// Looks in `dest_root` (one level of folders) for earlier copies of this card.
/// `candidates` are the item ids about to be copied; only the files `sel` takes are compared
/// (footage only: a clip without its sidecar is already there). Returns the folder with the most matches.
pub fn find_duplicates(dest_root: &Path, inv: &Inventory, sel: &crate::plan::Selection, candidates: &[String]) -> Option<Duplicates> {
    let with_other = crate::plan::takes_other(sel);
    let card_id = inv.card.identity();
    let rd = fs::read_dir(dest_root).ok()?;
    let mut best: Option<Duplicates> = None;
    for entry in rd.flatten() {
        let folder = entry.path();
        if !folder.is_dir() {
            continue;
        }
        let Some(rec) = load(&folder) else { continue };
        if rec.card_id != card_id || rec.sessions.is_empty() {
            continue;
        }
        // latest copy of each card file in this folder
        let mut known: HashMap<&str, &RecFile> = HashMap::new();
        for s in &rec.sessions {
            for f in &s.files {
                known.insert(f.src.as_str(), f);
            }
        }
        let present = |src: &str, size: u64, mtime: i64| -> bool {
            known.get(src).is_some_and(|r| {
                r.size == size
                    && r.mtime == mtime
                    && fs::metadata(folder.join(&r.dest)).map(|m| m.is_file() && m.len() == size).unwrap_or(false)
            })
        };
        let mut items = vec![];
        let mut fresh = vec![];
        for id in candidates {
            let Some(ix) = inv.item_by_id(id) else { continue };
            let all = crate::plan::item_files(inv, sel, ix).into_iter().all(|fi| {
                let f = &inv.files[fi];
                present(&f.rel, f.size, f.mtime_secs())
            });
            if all {
                items.push(id.clone());
            } else {
                fresh.push(id.clone());
            }
        }
        let other_files: Vec<String> = inv
            .files
            .iter()
            .filter(|f| with_other && f.kind == FileKind::Other && present(&f.rel, f.size, f.mtime_secs()))
            .map(|f| f.rel.clone())
            .collect();
        if items.is_empty() && other_files.is_empty() {
            continue;
        }
        let date = rec.sessions.iter().map(|s| s.date).max().unwrap();
        let better = best.as_ref().is_none_or(|b| items.len() > b.items.len());
        if better {
            best = Some(Duplicates {
                folder_name: folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                folder,
                date,
                items,
                fresh_items: fresh,
                other_files,
            });
        }
    }
    best
}

/// Paths (lower-cased) already present in a copy folder, so new files never take their name.
pub fn taken_paths(folder: &Path) -> HashSet<String> {
    let mut out = HashSet::new();
    for e in walkdir::WalkDir::new(folder).into_iter().flatten() {
        if e.file_type().is_file() {
            if let Ok(rel) = e.path().strip_prefix(folder) {
                let rel = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/");
                out.insert(rel.to_ascii_lowercase());
            }
        }
    }
    out
}
