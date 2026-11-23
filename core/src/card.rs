//! Card recognition. Reads the camera's own clip index when there is one (Sony MEDIAPRO.XML),
//! so the app knows which files make up each clip, where its thumbnail is, and can later check
//! that every clip the camera recorded was copied.
//!
//! Supported layouts (paths relative to the card root, case-insensitive):
//! - `<NAME>_CINE/MEDIAPRO.xml`  (FX5 and other cine cameras writing X-OCN)
//! - `XDROOT/MEDIAPRO.XML`        (XDCAM / Venice-style cards)
//! - `PRIVATE/M4ROOT/MEDIAPRO.XML` (Alpha / FX3 / FX30 XAVC S cards)
//! - `M4ROOT/MEDIAPRO.XML`         (XAVC on cinema cameras such as the FX5, next to `_CINE`)
//!
//! Parsing is deliberately simple string scanning: these files are small, flat and
//! machine-written, and a parsing failure only means falling back to extension rules.

use serde::Serialize;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CardKind {
    /// Sony card with a MEDIAPRO index
    Sony,
    /// No index found: files are recognised by extension only
    Generic,
}

#[derive(Debug, Clone, Serialize)]
pub struct CardClip {
    pub name: String,
    /// Media file, relative to the card root, with '/' separators
    pub media: String,
    /// Metadata sidecars (M01.XML…) that belong to the clip, relative to the card root
    pub sidecars: Vec<String>,
    /// Thumbnail written by the camera, relative to the card root
    pub thumb: Option<String>,
    pub frames: u64,
    /// As written by the camera, e.g. "29.97p"
    pub fps: String,
    /// As written by the camera, e.g. "X-OCN_H_C2_5K_3:2"
    pub codec: String,
    pub duration_s: f64,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CardInfo {
    pub kind: CardKind,
    /// Volume or folder name
    pub label: String,
    /// Identity of the physical card, stable across insertions (MEDIAPRO mediaId), if known
    pub media_id: Option<String>,
    /// Friendly camera name, e.g. "FX5"
    pub model: Option<String>,
    /// Short format summary for display, e.g. "X-OCN C2  5K 3:2  29.97p"
    pub format: Option<String>,
    /// Index files and other camera bookkeeping, relative to the card root (not copied in flat layout)
    pub system_files: Vec<String>,
    /// Folders holding a MEDIAPRO index, relative to the card root (e.g. "A001_CINE", "PRIVATE/M4ROOT").
    /// Unindexed media inside them (proxies, audio) is kept as "other", and images in their
    /// THMBNL folder are camera thumbnails, not photos.
    pub index_dirs: Vec<String>,
    pub clips: Vec<CardClip>,
}

impl CardInfo {
    /// Key used to recognise the same card in earlier copies.
    pub fn identity(&self) -> String {
        match &self.media_id {
            Some(id) => format!("sony:{id}"),
            None => format!("volume:{}", self.label),
        }
    }
}

/// Recognise the card at `root`. Never fails: an unreadable or unknown card is `Generic`.
pub fn detect(root: &Path) -> CardInfo {
    let label = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| root.display().to_string());
    let mut info = CardInfo {
        kind: CardKind::Generic,
        label,
        media_id: None,
        model: None,
        format: None,
        system_files: vec![],
        index_dirs: vec![],
        clips: vec![],
    };
    for (dir_rel, file_rel) in find_mediapro(root) {
        let Ok(xml) = fs::read_to_string(root.join(&file_rel)) else { continue };
        let Some(parsed) = parse_mediapro(&xml) else { continue };
        info.kind = CardKind::Sony;
        info.media_id = info.media_id.or(parsed.media_id);
        info.model = info.model.or(parsed.model);
        info.system_files.push(file_rel.clone());
        info.index_dirs.push(dir_rel.clone());
        for m in parsed.materials {
            let media = join_rel(&dir_rel, &m.uri);
            let sidecars: Vec<String> = m.xml.iter().map(|u| join_rel(&dir_rel, u)).collect();
            let thumb = m.thumb.as_ref().map(|u| join_rel(&dir_rel, u));
            let (width, height) = sidecars
                .first()
                .and_then(|s| fs::read_to_string(root.join(s)).ok())
                .map(|x| parse_layout(&x))
                .unwrap_or((None, None));
            let fps_num = fps_value(&m.fps);
            let name = media
                .rsplit('/')
                .next()
                .map(|f| f.rsplit_once('.').map(|(s, _)| s).unwrap_or(f).to_string())
                .unwrap_or_default();
            info.clips.push(CardClip {
                name,
                media,
                sidecars,
                thumb,
                frames: m.dur,
                duration_s: if fps_num > 0.0 { m.dur as f64 / fps_num } else { 0.0 },
                fps: m.fps,
                codec: m.video_type,
                width,
                height,
            });
        }
    }
    if info.kind == CardKind::Sony {
        info.system_files.extend(sony_system_files(root));
        info.format = format_summary(&info.clips);
    }
    info
}

/// MEDIAPRO files under the card root: (directory of the file, path of the file), both relative.
fn find_mediapro(root: &Path) -> Vec<(String, String)> {
    let mut out = vec![];
    let mut try_dir = |dir_rel: String| {
        let dir = root.join(&dir_rel);
        if let Ok(rd) = fs::read_dir(&dir) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if n.eq_ignore_ascii_case("MEDIAPRO.XML") && e.path().is_file() {
                    out.push((dir_rel.clone(), join_rel(&dir_rel, &n)));
                }
            }
        }
    };
    if let Ok(rd) = fs::read_dir(root) {
        let mut tops: Vec<String> = rd
            .flatten()
            .filter(|e| e.path().is_dir())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        tops.sort();
        for top in tops {
            let up = top.to_ascii_uppercase();
            if up.ends_with("_CINE") || up == "XDROOT" || up == "M4ROOT" {
                try_dir(top);
            } else if up == "PRIVATE" {
                // PRIVATE/M4ROOT, whatever its case
                if let Ok(rd) = fs::read_dir(root.join(&top)) {
                    for e in rd.flatten() {
                        let n = e.file_name().to_string_lossy().into_owned();
                        if n.eq_ignore_ascii_case("M4ROOT") && e.path().is_dir() {
                            try_dir(format!("{top}/{n}"));
                        }
                    }
                }
            }
        }
    }
    out
}

/// Camera bookkeeping files present on a Sony card, relative to the root.
fn sony_system_files(root: &Path) -> Vec<String> {
    let mut out = vec![];
    for entry in walkdir::WalkDir::new(root).follow_links(false).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(root) else { continue };
        let rel = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/");
        let up = rel.to_ascii_uppercase();
        let name = up.rsplit('/').next().unwrap_or(&up);
        let system = up.starts_with("AVF_INFO/")
            || up == "SONY/SONYCARD.IND"
            || up.starts_with("PRIVATE/DATABASE/")
            || ((up.starts_with("PRIVATE/M4ROOT/") || up.starts_with("M4ROOT/")) && matches!(name, "STATUS.BIN" | "CUEUP.XML"))
            || (up.starts_with("XDROOT/") && name == "CUEUP.XML");
        if system {
            out.push(rel);
        }
    }
    out
}

struct Material {
    uri: String,
    dur: u64,
    fps: String,
    video_type: String,
    xml: Vec<String>,
    thumb: Option<String>,
}

struct MediaPro {
    media_id: Option<String>,
    model: Option<String>,
    materials: Vec<Material>,
}

fn parse_mediapro(xml: &str) -> Option<MediaPro> {
    if !xml.contains("<MediaProfile") {
        return None;
    }
    let attached = tag_attrs(xml, "Attached");
    let system = tag_attrs(xml, "System");
    let media_id = attached.and_then(|a| attr(a, "mediaId")).filter(|s| !s.is_empty());
    let model = system.and_then(|a| attr(a, "systemKind")).map(|k| friendly_model(&k));
    let mut materials = vec![];
    let mut rest = xml;
    while let Some(start) = rest.find("<Material ") {
        let block_start = &rest[start..];
        // a Material is either self-closing or ends with </Material>
        let open_end = block_start.find('>')?;
        let self_closing = block_start[..open_end].ends_with('/');
        let block_end = if self_closing {
            open_end + 1
        } else {
            block_start.find("</Material>").map(|i| i + "</Material>".len()).unwrap_or(open_end + 1)
        };
        let block = &block_start[..block_end];
        let head = &block_start[..open_end];
        if let Some(uri) = attr(head, "uri") {
            let mut m = Material {
                uri,
                dur: attr(head, "dur").and_then(|v| v.parse().ok()).unwrap_or(0),
                fps: attr(head, "fps").unwrap_or_default(),
                video_type: attr(head, "videoType").unwrap_or_default(),
                xml: vec![],
                thumb: None,
            };
            let mut inner = block;
            while let Some(i) = inner.find("<RelevantInfo ") {
                let tail = &inner[i..];
                let end = tail.find('>').unwrap_or(tail.len());
                let tag = &tail[..end];
                if let Some(u) = attr(tag, "uri") {
                    match attr(tag, "type").unwrap_or_default().to_ascii_uppercase().as_str() {
                        "XML" => m.xml.push(u),
                        "JPG" | "JPEG" if m.thumb.is_none() => m.thumb = Some(u),
                        _ => {}
                    }
                }
                inner = &tail[end..];
            }
            materials.push(m);
        }
        rest = &block_start[block_end..];
    }
    Some(MediaPro { media_id, model, materials })
}

/// Attributes text of the first `<tag ...>` element.
fn tag_attrs<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag} ");
    let i = xml.find(&open)?;
    let tail = &xml[i + open.len()..];
    let end = tail.find('>')?;
    Some(&tail[..end])
}

/// Value of `name="..."` inside an attributes text (entities decoded).
fn attr(attrs: &str, name: &str) -> Option<String> {
    let mut search = attrs;
    let key = format!("{name}=\"");
    loop {
        let i = search.find(&key)?;
        // make sure we matched a whole attribute name (preceded by whitespace)
        let ok = i == 0 || search[..i].ends_with(|c: char| c.is_whitespace());
        let tail = &search[i + key.len()..];
        if ok {
            let end = tail.find('"')?;
            return Some(unescape(&tail[..end]));
        }
        search = tail;
    }
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// Width and height from a clip's M01.XML `<VideoLayout pixel=".." numOfVerticalLine="..">`.
fn parse_layout(xml: &str) -> (Option<u32>, Option<u32>) {
    match tag_attrs(xml, "VideoLayout") {
        Some(a) => (
            attr(a, "pixel").and_then(|v| v.parse().ok()),
            attr(a, "numOfVerticalLine").and_then(|v| v.parse().ok()),
        ),
        None => (None, None),
    }
}

/// "./Clip/A/A.mxf" relative to "A001_CINE" -> "A001_CINE/Clip/A/A.mxf"
fn join_rel(dir: &str, uri: &str) -> String {
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for p in uri.split(['/', '\\']) {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

fn fps_value(fps: &str) -> f64 {
    let digits: String = fps.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let v: f64 = digits.parse().unwrap_or(0.0);
    // interlaced rates are written as fields ("59.94i" = 29.97 frames), but MEDIAPRO
    // durations count frames of the format rate, so the number is used as is
    v
}

/// "ILME-FX5 ver.1.000" -> "FX5"
fn friendly_model(system_kind: &str) -> String {
    let code = system_kind.split_whitespace().next().unwrap_or(system_kind);
    let known = [
        ("ILME-FX5", "FX5"),
        ("ILME-FX6", "FX6"),
        ("ILME-FX3", "FX3"),
        ("ILME-FX30", "FX30"),
        ("ILME-FX2", "FX2"),
        ("ILCE-7M4", "α7 IV"),
        ("ILCE-7M5", "α7 V"),
        ("ILCE-7SM3", "α7S III"),
        ("ILCE-7CM2", "α7C II"),
        ("ILCE-7RM5", "α7R V"),
        ("ILCE-1", "α1"),
        ("ILCE-1M2", "α1 II"),
        ("ILCE-9M3", "α9 III"),
        ("ILCE-6700", "α6700"),
        ("ZV-E1", "ZV-E1"),
    ];
    known.iter().find(|(k, _)| *k == code).map(|(_, v)| v.to_string()).unwrap_or_else(|| code.to_string())
}

/// Resolution class for display: 4992 -> "5K", 3840 -> "4K", 1920 -> "HD".
pub fn resolution_label(width: Option<u32>) -> String {
    match width {
        Some(w) if w >= 7600 => "8K".into(),
        Some(w) if w >= 5700 => "6K".into(),
        Some(w) if w >= 4600 => "5K".into(),
        Some(w) if w >= 3800 => "4K".into(),
        Some(w) if w >= 2500 => "2.7K".into(),
        Some(w) if w >= 1900 => "HD".into(),
        Some(w) => format!("{w}p"),
        None => String::new(),
    }
}

/// "X-OCN_H_C2_5K_3:2" -> "X-OCN C2"; "AVC_3840_2160_HP@L51" -> "XAVC"
pub fn codec_label(codec: &str) -> String {
    let up = codec.to_ascii_uppercase();
    if up.starts_with("X-OCN") {
        let flavour = ["_LT", "_ST", "_XT", "_C1", "_C2"]
            .iter()
            .find(|f| up.contains(&format!("{}_", f)) || up.ends_with(*f))
            .map(|f| f.trim_start_matches('_'))
            .unwrap_or("");
        format!("X-OCN {flavour}").trim().to_string()
    } else if up.starts_with("AVC") || up.contains("XAVC") {
        "XAVC".into()
    } else if up.starts_with("HEVC") {
        "XAVC HS".into()
    } else if up.contains("PRORES") {
        "ProRes".into()
    } else {
        codec.to_string()
    }
}

/// Most common codec / resolution / frame rate across the clips.
fn format_summary(clips: &[CardClip]) -> Option<String> {
    fn most<T: Clone + Eq>(v: impl Iterator<Item = T>) -> Option<T> {
        let mut counts: Vec<(T, usize)> = vec![];
        for x in v {
            match counts.iter_mut().find(|(y, _)| *y == x) {
                Some((_, n)) => *n += 1,
                None => counts.push((x, 1)),
            }
        }
        counts.into_iter().max_by_key(|(_, n)| *n).map(|(x, _)| x)
    }
    let first = clips.first()?;
    let codec = most(clips.iter().map(|c| codec_label(&c.codec))).unwrap_or_default();
    let res = most(clips.iter().map(|c| resolution_label(c.width))).unwrap_or_default();
    let aspect = aspect_label(first.width, first.height);
    let fps = most(clips.iter().map(|c| c.fps.clone())).unwrap_or_default();
    let res_part = [res, aspect].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
    let parts: Vec<String> = [codec, res_part, fps].into_iter().filter(|s| !s.is_empty()).collect();
    (!parts.is_empty()).then(|| parts.join("\u{2003}"))
}

fn aspect_label(w: Option<u32>, h: Option<u32>) -> String {
    match (w, h) {
        (Some(w), Some(h)) if h > 0 => {
            let r = w as f64 / h as f64;
            if (r - 1.5).abs() < 0.02 {
                "3:2".into()
            } else if (r - 17.0 / 9.0).abs() < 0.02 {
                "17:9".into()
            } else {
                String::new() // 16:9 is the default and not worth showing
            }
        }
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEDIAPRO: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<MediaProfile xmlns="http://xmlns.sony.net/pro/metadata/mediaprofile" createdAt="2026-11-22T18:40:38+08:00" version="2.60">
	<Properties>
		<System systemId="0000" systemKind="ILME-FX5 ver.1.000" masterVersion="AXS@2.10.00"/>
		<Attached mediaId="5AC6ABCDEF" mediaKind="AXSMemoryCard"
			mediaName="A001C2UL"/>
	</Properties>
	<Contents>
		<Material uri="./Clip/A002C001_2611227Y/A002C001_2611227Y.mxf" type="MXF" offset="0" dur="190" fps="29.97p" aspectRatio="3:2" ch="4"
			videoType="X-OCN_H_C2_5K_3:2" audioType="LPCM24" status="none">
			<RelevantInfo uri="./Clip/A002C001_2611227Y/A002C001_2611227YM01.xml" type="XML"/>
			<RelevantInfo uri="./Thmbnl/A002C001_2611227YT01.jpg" type="JPG"/>
		</Material>
		<Material uri="./Clip/A002C002_261122J9/A002C002_261122J9.mxf" type="MXF" dur="215" fps="29.97p" videoType="X-OCN_H_C2_5K_3:2">
			<RelevantInfo uri="./Clip/A002C002_261122J9/A002C002_261122J9M01.xml" type="XML"/>
			<RelevantInfo uri="./Thmbnl/A002C002_261122J9T01.jpg" type="JPG"/>
		</Material>
	</Contents>
</MediaProfile>"#;

    #[test]
    fn parses_fx5_mediapro() {
        let m = parse_mediapro(MEDIAPRO).unwrap();
        assert_eq!(m.media_id.as_deref(), Some("5AC6ABCDEF"));
        assert_eq!(m.model.as_deref(), Some("FX5"));
        assert_eq!(m.materials.len(), 2);
        assert_eq!(m.materials[0].uri, "./Clip/A002C001_2611227Y/A002C001_2611227Y.mxf");
        assert_eq!(m.materials[0].dur, 190);
        assert_eq!(m.materials[1].thumb.as_deref(), Some("./Thmbnl/A002C002_261122J9T01.jpg"));
        assert_eq!(m.materials[1].xml.len(), 1);
    }

    #[test]
    fn joins_relative_uris() {
        assert_eq!(join_rel("A001_CINE", "./Clip/A/A.mxf"), "A001_CINE/Clip/A/A.mxf");
        assert_eq!(join_rel("PRIVATE/M4ROOT", "./CLIP/C0001.MP4"), "PRIVATE/M4ROOT/CLIP/C0001.MP4");
        assert_eq!(join_rel("A/B", "../C.xml"), "A/C.xml");
    }

    #[test]
    fn labels() {
        assert_eq!(codec_label("X-OCN_H_C2_5K_3:2"), "X-OCN C2");
        assert_eq!(codec_label("X-OCN_LT_5K"), "X-OCN LT");
        assert_eq!(codec_label("AVC_3840_2160_HP@L51"), "XAVC");
        assert_eq!(resolution_label(Some(4992)), "5K");
        assert_eq!(resolution_label(Some(3840)), "4K");
        assert_eq!(aspect_label(Some(4992), Some(3328)), "3:2");
        assert_eq!(friendly_model("ILCE-7M4 ver.2.00"), "α7 IV");
    }

    #[test]
    fn attribute_names_must_match_whole() {
        // "uri" must not match inside "umidRef"-like names or "xuri"
        assert_eq!(attr(r#" xuri="no" uri="yes""#, "uri").as_deref(), Some("yes"));
    }
}
