//! What is on the card and where each file goes.
//!
//! `inventory()` lists every file on the card, sorts it into a kind (video, photo, sidecar,
//! camera thumbnail, camera bookkeeping, other) and groups files into items: one item per
//! clip or per photo (a JPEG and its RAW are one photo).
//!
//! `plan()` turns an inventory plus the user's choices into a list of (card file -> path in
//! the copy folder). Flat layout puts clip files side by side instead of one folder per clip;
//! folder-based clips that would break if split (RED .RDC, image sequences) keep their folder.
//! Unknown files are always copied (to "其他/") so nothing on the card is silently left behind.

use crate::card::{self, CardInfo, CardKind};
use crate::clips;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    /// Main media file of a video clip
    Video,
    /// Still image (JPEG, HEIF, RAW…)
    Photo,
    /// Sound recording (WAV, MP3…)
    Audio,
    /// File that belongs to a clip or photo (Sony M01.XML, same-name .srt…)
    Sidecar,
    /// Thumbnail written by the camera for its own index
    Thumb,
    /// Camera bookkeeping (MEDIAPRO, database…)
    System,
    /// Anything else (proxies, LUTs, documents): copied to "other" when asked
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    Video,
    Photo,
    Audio,
}

#[derive(Debug, Clone, Serialize)]
pub struct CardFile {
    /// Path relative to the card root, '/' separators
    pub rel: String,
    pub size: u64,
    #[serde(skip)]
    pub abs: PathBuf,
    #[serde(skip)]
    pub mtime: Option<filetime::FileTime>,
    pub kind: FileKind,
    /// Index into `Inventory::items`
    pub item: Option<usize>,
}

impl CardFile {
    pub fn mtime_secs(&self) -> i64 {
        self.mtime.map(|t| t.unix_seconds()).unwrap_or(0)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Item {
    /// Stable id: card-relative path of the clip (file or folder) or of the photo stem
    pub id: String,
    pub name: String,
    pub kind: ItemKind,
    /// Indices into `Inventory::files`; the main media file first
    pub files: Vec<usize>,
    pub bytes: u64,
    /// Display label of the file types, e.g. "MXF", "JPG + ARW"
    pub ext: String,
    /// Card-relative path of a thumbnail image, if any
    pub thumb: Option<String>,
    pub duration_s: Option<f64>,
    pub res: String,
    pub fps: String,
    /// Folder-based clip (RED .RDC, image sequence): its folder is kept when copying
    pub folder: Option<String>,
    /// Listed in the camera's own index
    pub indexed: bool,
    /// When it was shot: modification time of the main file, Unix seconds (0 if unknown)
    pub time: i64,
    /// A still frame can be exported (ordinary video such as XAVC S / HS; not X-OCN or other RAW)
    pub stills: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Inventory {
    pub card: CardInfo,
    pub files: Vec<CardFile>,
    pub items: Vec<Item>,
    /// Clips listed in the camera index whose media file is not on the card
    pub missing: Vec<String>,
    /// Display name of the camera brand when the card has no index
    pub brand: String,
}

impl Inventory {
    pub fn total_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
    pub fn other_files(&self) -> impl Iterator<Item = &CardFile> {
        self.files.iter().filter(|f| f.kind == FileKind::Other)
    }
    pub fn item_by_id(&self, id: &str) -> Option<usize> {
        self.items.iter().position(|i| i.id == id)
    }
}

pub const PHOTO_EXT: &[&str] = &[
    "jpg", "jpeg", "heif", "heic", "hif", "arw", "cr2", "cr3", "nef", "nrw", "raf", "rw2", "orf", "dng", "pef",
    "srw", "x3f", "3fr", "iiq", "png", "tif", "tiff",
];
pub const AUDIO_EXT: &[&str] = &["wav", "bwf", "mp3", "m4a", "aac", "flac", "aif", "aiff", "ogg", "opus"];
const JPEG_LIKE: &[&str] = &["jpg", "jpeg"];
const SIDECAR_EXT: &[&str] = &["xml", "srt", "lrf", "thm", "xmp", "sidecar", "rmd"];

/// System files never copied, whatever the camera (macOS / Windows bookkeeping).
pub fn is_junk(name: &str) -> bool {
    matches!(
        name,
        ".DS_Store" | ".Spotlight-V100" | ".Trashes" | ".fseventsd" | ".TemporaryItems" | ".DocumentRevisions-V100"
            | "System Volume Information" | "$RECYCLE.BIN" | "Thumbs.db" | "desktop.ini"
    ) || name.starts_with("._")
}

fn ext_of(rel: &str) -> String {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

fn stem_of(rel: &str) -> &str {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name)
}

fn parent_of(rel: &str) -> &str {
    rel.rsplit_once('/').map(|(p, _)| p).unwrap_or("")
}

fn name_of(rel: &str) -> &str {
    rel.rsplit('/').next().unwrap_or(rel)
}

/// Lists the card and recognises its contents.
pub fn inventory(root: &Path) -> Result<Inventory, String> {
    if !root.is_dir() {
        return Err(format!("{} : not a folder", root.display()));
    }
    let card = card::detect(root);
    let mut files = list_files(root)?;
    let index: HashMap<String, usize> = files.iter().enumerate().map(|(i, f)| (f.rel.to_ascii_lowercase(), i)).collect();
    let find = |rel: &str| index.get(&rel.to_ascii_lowercase()).copied();
    let mut items: Vec<Item> = vec![];
    let mut missing = vec![];

    // 1. Clips from the camera index
    for c in &card.clips {
        let Some(mi) = find(&c.media) else {
            missing.push(c.media.clone());
            continue;
        };
        let id = items.len();
        files[mi].kind = FileKind::Video;
        files[mi].item = Some(id);
        let mut member = vec![mi];
        for s in &c.sidecars {
            if let Some(si) = find(s) {
                files[si].kind = FileKind::Sidecar;
                files[si].item = Some(id);
                member.push(si);
            }
        }
        if let Some(ti) = c.thumb.as_deref().and_then(&find) {
            files[ti].kind = FileKind::Thumb;
        }
        items.push(Item {
            id: files[mi].rel.clone(),
            name: c.name.clone(),
            kind: ItemKind::Video,
            bytes: member.iter().map(|&i| files[i].size).sum(),
            files: member,
            ext: ext_of(&c.media).to_ascii_uppercase(),
            thumb: c.thumb.clone().filter(|t| find(t).is_some()),
            duration_s: Some(c.duration_s),
            res: card::resolution_label(c.width),
            fps: c.fps.clone(),
            folder: None,
            indexed: true,
            time: 0,
            stills: crate::still::supported(&ext_of(&c.media), false, Some(&c.codec)),
        });
    }
    for s in &card.system_files {
        if let Some(i) = find(s) {
            if files[i].item.is_none() {
                files[i].kind = FileKind::System;
            }
        }
    }
    let index_dirs: Vec<String> = card.index_dirs.iter().map(|d| d.to_ascii_lowercase()).collect();
    let in_index_dir = |rel: &str| {
        let low = rel.to_ascii_lowercase();
        index_dirs.iter().any(|d| low.starts_with(&format!("{d}/")))
    };
    let in_thumb_dir = |rel: &str| {
        let low = rel.to_ascii_lowercase();
        index_dirs.iter().any(|d| low.starts_with(&format!("{d}/thmbnl/")))
    };

    // 2. Everything not claimed by the index
    let free: Vec<usize> = (0..files.len()).filter(|&i| files[i].item.is_none() && files[i].kind == FileKind::Other).collect();
    for &i in &free {
        let rel = files[i].rel.clone();
        let e = ext_of(&rel);
        if in_thumb_dir(&rel) && PHOTO_EXT.contains(&e.as_str()) {
            files[i].kind = FileKind::Thumb;
        }
    }

    // 2a. Video clips by extension (folder clips such as RED .RDC stay grouped).
    //     Unindexed media inside a Sony index folder (proxies in Sub/, Wav/) stays "other".
    let candidates: Vec<(String, u64)> = free
        .iter()
        .filter(|&&i| files[i].kind == FileKind::Other && !(card.kind == CardKind::Sony && in_index_dir(&files[i].rel)))
        .map(|&i| (files[i].rel.clone(), files[i].size))
        .collect();
    let cand_index: Vec<usize> = free
        .iter()
        .copied()
        .filter(|&i| files[i].kind == FileKind::Other && !(card.kind == CardKind::Sony && in_index_dir(&files[i].rel)))
        .collect();
    let grouped = clips::group_clips(&candidates);
    let mut brand_bytes: BTreeMap<String, u64> = BTreeMap::new();
    for g in grouped {
        let members: Vec<usize> = g.files.iter().map(|&k| cand_index[k]).collect();
        // group_clips also groups still-image extensions; real photos are handled below
        let first_ext = ext_of(&files[members[0]].rel);
        if !g.is_folder && PHOTO_EXT.contains(&first_ext.as_str()) {
            continue;
        }
        let id = items.len();
        for &m in &members {
            files[m].kind = FileKind::Video;
            files[m].item = Some(id);
        }
        // the main media file first, then any non-media member
        let mut ordered = members.clone();
        ordered.sort_by_key(|&m| {
            let e = ext_of(&files[m].rel);
            (SIDECAR_EXT.contains(&e.as_str()), files[m].rel.clone())
        });
        for &m in &ordered[1..] {
            if SIDECAR_EXT.contains(&ext_of(&files[m].rel).as_str()) {
                files[m].kind = FileKind::Sidecar;
            }
        }
        *brand_bytes.entry(g.brand.label().to_string()).or_default() += g.bytes;
        // a copied X-OCN clip has no card index any more: its MXF names its own codec
        let main_ext = ext_of(&files[ordered[0]].rel);
        let codec = if main_ext == "mxf" { crate::still::codec_hint(&files[ordered[0]].abs) } else { None };
        let stills = crate::still::supported(&main_ext, g.is_folder, codec.as_deref());
        items.push(Item {
            id: g.rel_path.clone(),
            name: g.name.clone(),
            kind: ItemKind::Video,
            bytes: g.bytes,
            ext: if g.is_folder { first_ext.to_ascii_uppercase() } else { ext_of(&g.rel_path).to_ascii_uppercase() },
            files: ordered,
            thumb: None,
            duration_s: None,
            res: String::new(),
            fps: String::new(),
            folder: g.is_folder.then(|| g.rel_path.clone()),
            indexed: false,
            time: 0,
            stills,
        });
    }

    // 2b. Same-name sidecars next to single-file video clips (DJI .SRT, GoPro .THM…)
    let mut by_stem: HashMap<(String, String), usize> = HashMap::new();
    for (id, it) in items.iter().enumerate() {
        if it.kind == ItemKind::Video && it.folder.is_none() && !it.indexed {
            let main = &files[it.files[0]].rel;
            by_stem.insert((parent_of(main).to_ascii_lowercase(), stem_of(main).to_ascii_lowercase()), id);
        }
    }
    for i in 0..files.len() {
        if files[i].kind != FileKind::Other || files[i].item.is_some() {
            continue;
        }
        let rel = files[i].rel.clone();
        if !SIDECAR_EXT.contains(&ext_of(&rel).as_str()) {
            continue;
        }
        if let Some(&id) = by_stem.get(&(parent_of(&rel).to_ascii_lowercase(), stem_of(&rel).to_ascii_lowercase())) {
            files[i].kind = FileKind::Sidecar;
            files[i].item = Some(id);
            items[id].files.push(i);
            items[id].bytes += files[i].size;
        }
    }

    // 2c. Photos: files with the same name in the same folder are one photo (JPG + ARW)
    let mut photos: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
    for i in 0..files.len() {
        if files[i].kind != FileKind::Other || files[i].item.is_some() {
            continue;
        }
        let rel = &files[i].rel;
        if PHOTO_EXT.contains(&ext_of(rel).as_str()) {
            photos.entry((parent_of(rel).to_string(), stem_of(rel).to_string())).or_default().push(i);
        }
    }
    for ((_, stem), mut members) in photos {
        // JPEG first: it is the one the interface can show
        members.sort_by_key(|&m| {
            let e = ext_of(&files[m].rel);
            (!JPEG_LIKE.contains(&e.as_str()), e)
        });
        let id = items.len();
        for &m in &members {
            files[m].kind = FileKind::Photo;
            files[m].item = Some(id);
        }
        let exts: Vec<String> = members.iter().map(|&m| ext_of(&files[m].rel).to_ascii_uppercase()).collect();
        let main = &files[members[0]].rel;
        let thumb = JPEG_LIKE.contains(&ext_of(main).as_str()).then(|| main.clone());
        items.push(Item {
            id: format!("{}/{}", parent_of(main), stem).trim_start_matches('/').to_string(),
            name: stem,
            kind: ItemKind::Photo,
            bytes: members.iter().map(|&m| files[m].size).sum(),
            files: members,
            ext: exts.join(" + "),
            thumb,
            duration_s: None,
            res: String::new(),
            fps: String::new(),
            folder: None,
            indexed: false,
            time: 0,
            stills: false,
        });
    }

    // 2d. Sound recordings: one item per file (recorders, separate camera audio)
    for i in 0..files.len() {
        if files[i].kind != FileKind::Other || files[i].item.is_some() {
            continue;
        }
        let rel = files[i].rel.clone();
        let e = ext_of(&rel);
        if !AUDIO_EXT.contains(&e.as_str()) {
            continue;
        }
        let id = items.len();
        files[i].kind = FileKind::Audio;
        files[i].item = Some(id);
        items.push(Item {
            id: rel.clone(),
            name: stem_of(&rel).to_string(),
            kind: ItemKind::Audio,
            bytes: files[i].size,
            files: vec![i],
            ext: e.to_ascii_uppercase(),
            thumb: None,
            duration_s: if matches!(e.as_str(), "wav" | "bwf") { wav_duration(&files[i].abs) } else { None },
            res: String::new(),
            fps: String::new(),
            folder: None,
            indexed: false,
            time: 0,
            stills: false,
        });
    }

    // Items in card order (by the main file's path), so the interface lists them as the camera does
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&a, &b| files[items[a].files[0]].rel.cmp(&files[items[b].files[0]].rel));
    let remap: HashMap<usize, usize> = order.iter().enumerate().map(|(new, &old)| (old, new)).collect();
    let mut sorted: Vec<Option<Item>> = items.into_iter().map(Some).collect();
    let items: Vec<Item> = order.iter().map(|&old| sorted[old].take().unwrap()).collect();
    for f in &mut files {
        f.item = f.item.map(|old| remap[&old]);
    }
    let mut items = items;
    for it in &mut items {
        it.time = files[it.files[0]].mtime_secs();
    }

    let brand = if card.kind == CardKind::Sony {
        "Sony".to_string()
    } else {
        brand_bytes.into_iter().max_by_key(|(_, b)| *b).map(|(n, _)| n).unwrap_or_default()
    };
    Ok(Inventory { card, files, items, missing, brand })
}

/// Length of a WAV / BWF recording from its header (data size / byte rate), without reading the
/// sound itself. None for RF64 (over 4 GB) or anything unexpected.
fn wav_duration(path: &Path) -> Option<f64> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let mut head = [0u8; 12];
    f.read_exact(&mut head).ok()?;
    if &head[0..4] != b"RIFF" || &head[8..12] != b"WAVE" {
        return None;
    }
    let mut byte_rate = None;
    // walk the chunks: a BWF has "bext" (and often large iXML) before "fmt " / "data"
    for _ in 0..64 {
        let mut ch = [0u8; 8];
        f.read_exact(&mut ch).ok()?;
        let len = u32::from_le_bytes([ch[4], ch[5], ch[6], ch[7]]) as u64;
        match &ch[0..4] {
            b"fmt " => {
                let mut fmt = [0u8; 12];
                f.read_exact(&mut fmt).ok()?;
                byte_rate = Some(u32::from_le_bytes([fmt[8], fmt[9], fmt[10], fmt[11]]) as u64);
                f.seek(SeekFrom::Current(len as i64 - 12 + (len % 2) as i64)).ok()?;
            }
            b"data" => {
                let br = byte_rate.filter(|&b| b > 0)?;
                return (len != u32::MAX as u64).then(|| len as f64 / br as f64);
            }
            _ => {
                f.seek(SeekFrom::Current(len as i64 + (len % 2) as i64)).ok()?;
            }
        }
    }
    None
}

fn list_files(root: &Path) -> Result<Vec<CardFile>, String> {
    let mut files = vec![];
    let walker = WalkDir::new(root)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !is_junk(&e.file_name().to_string_lossy()));
    for entry in walker {
        let entry = entry.map_err(|e| e.to_string())?;
        if !entry.file_type().is_file() {
            continue;
        }
        let md = entry.metadata().map_err(|e| e.to_string())?;
        let rel = entry
            .path()
            .strip_prefix(root)
            .map_err(|e| e.to_string())?
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        files.push(CardFile {
            rel,
            size: md.len(),
            abs: entry.path().to_path_buf(),
            mtime: Some(filetime::FileTime::from_last_modification_time(&md)),
            kind: FileKind::Other,
            item: None,
        });
    }
    Ok(files)
}

// ------------------------------------------------------------------ destinations

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    /// Clip files side by side; photos side by side
    #[default]
    Flat,
    /// Exact copy of the card's folders, camera bookkeeping included
    Mirror,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Filter {
    #[default]
    All,
    Video,
    Photo,
    Audio,
}

#[derive(Debug, Clone, Default)]
pub struct Selection {
    pub layout: Layout,
    pub filter: Filter,
    /// Put videos, photos and sound in their own subfolders when the copy has more than one kind
    pub split: bool,
    /// Flat layout: also copy clip sidecars (Sony M01.XML…) and the files that are not footage
    /// ("other"). Off: footage only (video, photos, sound).
    pub extras: bool,
    /// Item ids left out (already copied earlier)
    pub skip_items: HashSet<String>,
    /// Card-relative paths of "other" files left out (already copied earlier)
    pub skip_files: HashSet<String>,
    /// When set, only these item ids are copied (retrying failed clips)
    pub only_items: Option<HashSet<String>>,
    /// Folder names used in flat layout
    pub names: DirNames,
    /// Folder for what is not footage (checksum lists, reports, video clip sidecars such as
    /// Sony M01.XML), so the copy's own level holds footage only. Empty: sidecars stay with clips.
    pub aux: String,
}

#[derive(Debug, Clone, Default)]
pub struct DirNames {
    pub video: String,
    pub photo: String,
    pub audio: String,
    pub other: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Planned {
    /// Index into `Inventory::files`
    pub file: usize,
    /// Path inside the copy folder, '/' separators
    pub dest: String,
}

/// Does the item take part in this copy?
pub fn item_selected(inv: &Inventory, sel: &Selection, idx: usize) -> bool {
    let it = &inv.items[idx];
    let kind_ok = match sel.filter {
        Filter::All => true,
        Filter::Video => it.kind == ItemKind::Video,
        Filter::Photo => it.kind == ItemKind::Photo,
        Filter::Audio => it.kind == ItemKind::Audio,
    };
    kind_ok && sel.only_items.as_ref().is_none_or(|only| only.contains(&it.id))
}

/// Files of an item that this copy takes: all of them, except clip sidecars when only footage
/// is copied in the flat layout. A folder clip (RED .RDC, image sequence) always keeps its folder whole.
pub fn item_files(inv: &Inventory, sel: &Selection, idx: usize) -> Vec<usize> {
    let it = &inv.items[idx];
    let keep_all = sel.layout == Layout::Mirror || sel.extras || it.folder.is_some();
    it.files.iter().copied().filter(|&f| keep_all || inv.files[f].kind != FileKind::Sidecar).collect()
}

/// Does this copy take the card's "other" files (not footage, not camera bookkeeping)?
pub fn takes_other(sel: &Selection) -> bool {
    sel.layout == Layout::Mirror || (sel.extras && sel.filter == Filter::All && sel.only_items.is_none())
}

/// Where each file goes. `taken` holds lower-cased paths that already exist in the copy
/// folder (when adding to an earlier copy); planned paths never reuse them.
pub fn plan(inv: &Inventory, sel: &Selection, taken: &HashSet<String>) -> Vec<Planned> {
    let mut used: HashSet<String> = taken.clone();
    let mut out = vec![];
    let mut push = |file: usize, wanted: String, used: &mut HashSet<String>| {
        let dest = free_name(&wanted, used);
        used.insert(dest.to_ascii_lowercase());
        out.push(Planned { file, dest });
    };

    if sel.layout == Layout::Mirror {
        for (i, f) in inv.files.iter().enumerate() {
            let skipped = f.item.is_some_and(|it| sel.skip_items.contains(&inv.items[it].id)) || sel.skip_files.contains(&f.rel);
            let filtered = f.item.is_some_and(|it| !item_selected(inv, sel, it));
            if !skipped && !filtered {
                push(i, f.rel.clone(), &mut used);
            }
        }
        return out;
    }

    let chosen: Vec<usize> = (0..inv.items.len())
        .filter(|&i| item_selected(inv, sel, i) && !sel.skip_items.contains(&inv.items[i].id))
        .collect();
    let has = |k: ItemKind| inv.items.iter().enumerate().any(|(i, it)| it.kind == k && item_selected(inv, sel, i));
    let kinds = [ItemKind::Video, ItemKind::Photo, ItemKind::Audio].into_iter().filter(|&k| has(k)).count();
    let split = sel.split && kinds > 1;
    for &i in &chosen {
        let it = &inv.items[i];
        let prefix = match (split, it.kind) {
            (true, ItemKind::Video) => format!("{}/", sel.names.video),
            (true, ItemKind::Photo) => format!("{}/", sel.names.photo),
            (true, ItemKind::Audio) => format!("{}/", sel.names.audio),
            _ => String::new(),
        };
        for f in item_files(inv, sel, i) {
            let rel = &inv.files[f].rel;
            let wanted = match &it.folder {
                // keep the clip folder and what is inside it
                Some(folder) => {
                    let folder_name = name_of(folder);
                    let inside = rel.strip_prefix(folder.as_str()).unwrap_or(rel).trim_start_matches('/');
                    format!("{prefix}{folder_name}/{inside}")
                }
                // a video clip's sidecar goes with the other files that are not footage
                None if it.kind == ItemKind::Video && inv.files[f].kind == FileKind::Sidecar && !sel.aux.is_empty() => {
                    format!("{}/{}", sel.aux, name_of(rel))
                }
                None => format!("{prefix}{}", name_of(rel)),
            };
            push(f, wanted, &mut used);
        }
    }
    // Unknown files, with their card path: only when asked for, and not when one kind only is copied
    if takes_other(sel) {
        for (i, f) in inv.files.iter().enumerate() {
            if f.kind == FileKind::Other && !sel.skip_files.contains(&f.rel) {
                push(i, format!("{}/{}", sel.names.other, f.rel), &mut used);
            }
        }
    }
    out
}

/// `name` if free, else `name_2`, `name_3`… (before the extension), case-insensitively.
fn free_name(wanted: &str, used: &HashSet<String>) -> String {
    if !used.contains(&wanted.to_ascii_lowercase()) {
        return wanted.to_string();
    }
    let (dir, file) = match wanted.rsplit_once('/') {
        Some((d, f)) => (format!("{d}/"), f),
        None => (String::new(), wanted),
    };
    let (stem, ext) = match file.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (file, String::new()),
    };
    (2..)
        .map(|n| format!("{dir}{stem}_{n}{ext}"))
        .find(|c| !used.contains(&c.to_ascii_lowercase()))
        .unwrap()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fs;

    pub fn tmp(name: &str) -> PathBuf {
        let d = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../target/test-tmp")
            .join(format!("plan-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn put(root: &Path, rel: &str, data: &[u8]) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, data).unwrap();
    }

    /// Minimal FX5-like card: `n` clips, camera thumbnails, index and bookkeeping.
    pub fn fx5_card(root: &Path, label: &str, n: usize) -> PathBuf {
        let card = root.join(label);
        let cine = format!("{label}_CINE");
        let mut mats = String::new();
        for i in 1..=n {
            let name = format!("A001C{i:03}_261122AB");
            put(&card, &format!("{cine}/Clip/{name}/{name}.mxf"), &vec![i as u8; 1000 + i * 37]);
            put(
                &card,
                &format!("{cine}/Clip/{name}/{name}M01.xml"),
                br#"<NonRealTimeMeta><VideoLayout pixel="4992" numOfVerticalLine="3328" aspectRatio="3:2"/></NonRealTimeMeta>"#,
            );
            put(&card, &format!("{cine}/Thmbnl/{name}T01.jpg"), b"\xff\xd8thumb");
            mats.push_str(&format!(
                r#"<Material uri="./Clip/{name}/{name}.mxf" type="MXF" dur="300" fps="29.97p" videoType="X-OCN_H_C2_5K_3:2">
<RelevantInfo uri="./Clip/{name}/{name}M01.xml" type="XML"/>
<RelevantInfo uri="./Thmbnl/{name}T01.jpg" type="JPG"/>
</Material>
"#
            ));
        }
        put(
            &card,
            &format!("{cine}/MEDIAPRO.xml"),
            format!(
                r#"<MediaProfile><Properties><System systemKind="ILME-FX5 ver.1.000"/><Attached mediaId="TESTMEDIA{label}" mediaName="{label}"/></Properties><Contents>
{mats}</Contents></MediaProfile>"#
            )
            .as_bytes(),
        );
        fs::create_dir_all(card.join(format!("{cine}/Sub"))).unwrap();
        put(&card, "PRIVATE/DATABASE/DATABASE.BIN", b"db");
        put(&card, "SONY/SONYCARD.IND", b"");
        put(&card, "AVF_INFO/AVIN0001.INP", b"avf");
        card
    }

    /// Mirrorless-like card: photos (some RAW+JPEG), indexed MP4 clips, one proxy.
    pub fn mixed_card(root: &Path) -> PathBuf {
        let card = root.join("Untitled");
        for i in 1..=4 {
            put(&card, &format!("DCIM/100MSDCF/DSC{i:05}.JPG"), &vec![i as u8; 500]);
            if i <= 2 {
                put(&card, &format!("DCIM/100MSDCF/DSC{i:05}.ARW"), &vec![i as u8; 900]);
            }
        }
        let mut mats = String::new();
        for i in 1..=2 {
            let n = format!("C{i:04}");
            put(&card, &format!("PRIVATE/M4ROOT/CLIP/{n}.MP4"), &vec![9; 1200]);
            put(&card, &format!("PRIVATE/M4ROOT/CLIP/{n}M01.XML"), b"<x/>");
            put(&card, &format!("PRIVATE/M4ROOT/THMBNL/{n}T01.JPG"), b"\xff\xd8t");
            mats.push_str(&format!(
                r#"<Material uri="./CLIP/{n}.MP4" type="MP4" dur="250" fps="25p" videoType="AVC_3840_2160_HP@L51"><RelevantInfo uri="./CLIP/{n}M01.XML" type="XML"/><RelevantInfo uri="./THMBNL/{n}T01.JPG" type="JPG"/></Material>
"#
            ));
        }
        put(
            &card,
            "PRIVATE/M4ROOT/MEDIAPRO.XML",
            format!(r#"<MediaProfile><Properties><System systemKind="ILCE-7M4 ver.2.00"/><Attached mediaId="MIX1" mediaName="Untitled"/></Properties><Contents>{mats}</Contents></MediaProfile>"#).as_bytes(),
        );
        put(&card, "PRIVATE/M4ROOT/STATUS.BIN", b"s");
        put(&card, "PRIVATE/M4ROOT/SUB/C0001S03.MP4", b"proxy");
        card
    }

    fn sel() -> Selection {
        Selection {
            split: true,
            extras: true,
            names: DirNames { video: "视频".into(), photo: "照片".into(), audio: "音频".into(), other: "其他".into() },
            ..Default::default()
        }
    }

    fn dests(inv: &Inventory, p: &[Planned]) -> Vec<String> {
        let _ = inv;
        let mut v: Vec<String> = p.iter().map(|x| x.dest.clone()).collect();
        v.sort();
        v
    }

    #[test]
    fn fx5_card_is_sony_and_flattened() {
        let root = tmp("fx5");
        let card = fx5_card(&root, "A001TEST", 3);
        let inv = inventory(&card).unwrap();
        assert_eq!(inv.card.kind, CardKind::Sony);
        assert_eq!(inv.card.model.as_deref(), Some("FX5"));
        assert_eq!(inv.brand, "Sony");
        assert_eq!(inv.items.len(), 3, "{:?}", inv.items.iter().map(|i| &i.id).collect::<Vec<_>>());
        assert!(inv.items.iter().all(|i| i.kind == ItemKind::Video && i.files.len() == 2 && i.indexed));
        assert_eq!(inv.items[0].res, "5K");
        assert!((inv.items[0].duration_s.unwrap() - 300.0 / 29.97).abs() < 0.01);
        // camera thumbnails are not photos
        assert!(inv.files.iter().filter(|f| f.rel.contains("Thmbnl")).all(|f| f.kind == FileKind::Thumb));
        assert!(inv.missing.is_empty());

        let p = plan(&inv, &sel(), &HashSet::new());
        let d = dests(&inv, &p);
        assert_eq!(d.len(), 6, "{d:?}");
        assert!(d.contains(&"A001C001_261122AB.mxf".to_string()));
        assert!(d.contains(&"A001C001_261122ABM01.xml".to_string()));
        assert!(!d.iter().any(|x| x.contains('/')), "flat layout: {d:?}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn fx5_card_with_xavc_clips() {
        // the FX5 writes XAVC to M4ROOT at the card root, next to the X-OCN _CINE folder
        let root = tmp("fx5xavc");
        let card = fx5_card(&root, "A001TEST", 2);
        let mut mats = String::new();
        for i in 1..=2 {
            let n = format!("A002C{i:03}_261123UD");
            put(&card, &format!("M4ROOT/CLIP/{n}.MP4"), &vec![7; 800]);
            put(
                &card,
                &format!("M4ROOT/CLIP/{n}M01.XML"),
                br#"<NonRealTimeMeta><VideoLayout pixel="3840" numOfVerticalLine="2160" aspectRatio="16:9"/></NonRealTimeMeta>"#,
            );
            put(&card, &format!("M4ROOT/THMBNL/{n}T01.JPG"), b"\xff\xd8t");
            mats.push_str(&format!(
                r#"<Material uri="./CLIP/{n}.MP4" type="MP4" videoType="AVC140_3840_2160_H422P@L51" fps="29.97p" dur="165"><RelevantInfo uri="./CLIP/{n}M01.XML" type="XML"/><RelevantInfo uri="./THMBNL/{n}T01.JPG" type="JPG"/></Material>
"#
            ));
        }
        put(
            &card,
            "M4ROOT/MEDIAPRO.XML",
            format!(r#"<?xml version="1.0" encoding="UTF-8"?><MediaProfile xmlns="http://xmlns.sony.net/pro/metadata/mediaprofile" version="2.60"><Properties><System systemKind="ILME-FX5"/><Attached mediaId="XAVC1" mediaName=""/></Properties><Contents>{mats}</Contents></MediaProfile>"#).as_bytes(),
        );
        put(&card, "M4ROOT/GENERAL/LUT/SL3SG3Ctos709.cube", b"lut");
        let inv = inventory(&card).unwrap();
        assert!(inv.items.iter().all(|i| i.kind == ItemKind::Video), "{:?}", inv.items.iter().map(|i| &i.id).collect::<Vec<_>>());
        assert_eq!(inv.items.len(), 4);
        assert!(inv.items.iter().all(|i| i.time > 0), "shooting time from the main file");
        let mp4 = inv.items.iter().find(|i| i.ext == "MP4").unwrap();
        assert!(mp4.indexed && mp4.files.len() == 2, "{mp4:?}");
        assert_eq!(mp4.thumb.as_deref(), Some("M4ROOT/THMBNL/A002C001_261123UDT01.JPG"));
        assert!((mp4.duration_s.unwrap() - 165.0 / 29.97).abs() < 0.01);
        assert_eq!(mp4.res, "4K");
        assert!(inv.files.iter().filter(|f| f.rel.contains("THMBNL")).all(|f| f.kind == FileKind::Thumb));
        assert!(inv.missing.is_empty());

        let d = dests(&inv, &plan(&inv, &Selection { aux: "_附属文件".into(), ..sel() }, &HashSet::new()));
        assert!(d.contains(&"A002C001_261123UD.MP4".to_string()), "{d:?}");
        assert!(d.contains(&"_附属文件/A002C001_261123UDM01.XML".to_string()), "{d:?}");
        assert!(!d.iter().any(|x| x.contains("THMBNL") || x.contains("MEDIAPRO")), "{d:?}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn sidecars_go_to_the_aux_folder() {
        let root = tmp("aux");
        let card = fx5_card(&root, "A001TEST", 2);
        let inv = inventory(&card).unwrap();
        let s = Selection { aux: "_附属文件".into(), ..sel() };
        let d = dests(&inv, &plan(&inv, &s, &HashSet::new()));
        // footage alone at the top, the M01.XML sidecars in the aux folder
        assert_eq!(
            d,
            vec![
                "A001C001_261122AB.mxf",
                "A001C002_261122AB.mxf",
                "_附属文件/A001C001_261122ABM01.xml",
                "_附属文件/A001C002_261122ABM01.xml",
            ],
            "{d:?}"
        );
        // mixed card: video sidecars in the aux folder, next to 视频/ and 照片/
        let card = mixed_card(&root);
        let inv = inventory(&card).unwrap();
        let d = dests(&inv, &plan(&inv, &s, &HashSet::new()));
        assert!(d.iter().any(|x| x.starts_with("_附属文件/") && x.ends_with("M01.XML")), "{d:?}");
        assert!(d.iter().filter(|x| x.starts_with("视频/")).all(|x| x.ends_with(".MP4")), "{d:?}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn mixed_card_split_and_filters() {
        let root = tmp("mixed");
        let card = mixed_card(&root);
        let inv = inventory(&card).unwrap();
        let photos: Vec<&Item> = inv.items.iter().filter(|i| i.kind == ItemKind::Photo).collect();
        let videos: Vec<&Item> = inv.items.iter().filter(|i| i.kind == ItemKind::Video).collect();
        assert_eq!(photos.len(), 4);
        assert_eq!(videos.len(), 2);
        assert_eq!(photos[0].ext, "JPG + ARW");
        assert_eq!(photos[3].ext, "JPG");
        assert_eq!(inv.card.model.as_deref(), Some("α7 IV"));
        // the proxy is kept as "other", camera thumbnails are not photos
        let proxy = inv.files.iter().find(|f| f.rel.ends_with("C0001S03.MP4")).unwrap();
        assert_eq!(proxy.kind, FileKind::Other);
        assert!(inv.files.iter().filter(|f| f.rel.contains("THMBNL")).all(|f| f.kind == FileKind::Thumb));

        let d = dests(&inv, &plan(&inv, &sel(), &HashSet::new()));
        assert!(d.contains(&"视频/C0001.MP4".to_string()), "{d:?}");
        assert!(d.contains(&"视频/C0001M01.XML".to_string()));
        assert!(d.contains(&"照片/DSC00001.ARW".to_string()));
        assert!(d.contains(&"其他/PRIVATE/M4ROOT/SUB/C0001S03.MP4".to_string()));
        assert!(!d.iter().any(|x| x.contains("THMBNL") || x.contains("MEDIAPRO") || x.contains("STATUS")));

        let mut s = sel();
        s.split = false;
        let d = dests(&inv, &plan(&inv, &s, &HashSet::new()));
        assert!(d.contains(&"C0001.MP4".to_string()) && d.contains(&"DSC00001.JPG".to_string()));

        let mut s = sel();
        s.filter = Filter::Photo;
        let d = dests(&inv, &plan(&inv, &s, &HashSet::new()));
        assert_eq!(d.len(), 6, "{d:?}"); // 4 JPG + 2 ARW, no subfolder, no videos, no other
        assert!(d.iter().all(|x| x.starts_with("DSC")));

        let mut s = sel();
        s.filter = Filter::Video;
        let d = dests(&inv, &plan(&inv, &s, &HashSet::new()));
        assert_eq!(d, vec!["C0001.MP4", "C0001M01.XML", "C0002.MP4", "C0002M01.XML"]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn name_clashes_never_overwrite() {
        let root = tmp("clash");
        let card = root.join("CARD");
        put(&card, "DCIM/100A/IMG_0001.JPG", b"a");
        put(&card, "DCIM/101A/IMG_0001.JPG", b"b");
        put(&card, "DCIM/101A/clip.MOV", b"m");
        let inv = inventory(&card).unwrap();
        let taken: HashSet<String> = ["clip.mov".to_string()].into_iter().collect();
        let mut s = sel();
        s.split = false;
        let d = dests(&inv, &plan(&inv, &s, &taken));
        assert_eq!(d, vec!["IMG_0001.JPG", "IMG_0001_2.JPG", "clip_2.MOV"]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn folder_clips_keep_their_folder() {
        let root = tmp("red");
        let card = root.join("RED");
        put(&card, "A001_1106AB.RDM/A001_C001_1106XY.RDC/A001_C001_1106XY_001.R3D", b"1");
        put(&card, "A001_1106AB.RDM/A001_C001_1106XY.RDC/A001_C001_1106XY_002.R3D", b"2");
        put(&card, "A001_1106AB.RDM/A001_C001_1106XY.RDC/A001_C001_1106XY.RMD", b"m");
        let inv = inventory(&card).unwrap();
        assert_eq!(inv.items.len(), 1);
        assert_eq!(inv.brand, "RED");
        let d = dests(&inv, &plan(&inv, &sel(), &HashSet::new()));
        assert_eq!(
            d,
            vec![
                "A001_C001_1106XY.RDC/A001_C001_1106XY.RMD",
                "A001_C001_1106XY.RDC/A001_C001_1106XY_001.R3D",
                "A001_C001_1106XY.RDC/A001_C001_1106XY_002.R3D"
            ]
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn index_listing_a_missing_clip_is_reported() {
        let root = tmp("missing");
        let card = fx5_card(&root, "A001MISS", 2);
        fs::remove_file(card.join("A001MISS_CINE/Clip/A001C002_261122AB/A001C002_261122AB.mxf")).unwrap();
        let inv = inventory(&card).unwrap();
        assert_eq!(inv.missing, vec!["A001MISS_CINE/Clip/A001C002_261122AB/A001C002_261122AB.mxf"]);
        let _ = fs::remove_dir_all(&root);
    }
}
