//! Still frames from ordinary video clips (XAVC S / HS and other H.264, H.265, ProRes files).
//!
//! ffmpeg does the decoding. One frame is taken at a set time (the first frame at or after it;
//! the last frame when the clip is shorter), converted to RGB at full resolution, optionally run
//! through a 3D LUT (.cube) and written as an 8-bit JPEG or a 16-bit TIFF.
//!
//! Camera RAW video (Sony X-OCN, RED, Blackmagic RAW, ARRIRAW, Canon RAW…) is refused: ffmpeg
//! cannot decode it. Sony files name their codec in the XML they carry
//! (`videoCodec="X-OCN_H_C2_5K_3:2"`), near the start of an MXF file, so a copied X-OCN clip is
//! recognised even without the card's index.
//!
//! Safety, as for copies: each image is written under a temporary name and only given its final
//! name once ffmpeg succeeded, and an existing file is never replaced (a `_2` is added instead).

use crate::plan::{Inventory, ItemKind};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// Containers of ordinary (non-RAW) video that ffmpeg reads.
const STILL_EXT: &[&str] = &["mp4", "mov", "m4v", "mxf", "mts", "m2ts", "avi", "mkv"];
/// How far into a file the camera's codec name is looked for.
const HINT_BYTES: usize = 256 * 1024;

// ------------------------------------------------------------------ which clips

/// Camera codec name from the clip's own XML (Sony: `videoCodec="…"`), if it is near the start
/// of the file (always the case for Sony MXF).
pub fn codec_hint(path: &Path) -> Option<String> {
    let mut f = fs::File::open(path).ok()?;
    let mut buf = vec![0u8; HINT_BYTES];
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..]) {
            Ok(0) | Err(_) => break,
            Ok(k) => n += k,
        }
    }
    let hay = &buf[..n];
    let key = b"videoCodec=\"";
    let at = hay.windows(key.len()).position(|w| w == key)? + key.len();
    let end = hay[at..].iter().take(128).position(|&b| b == b'"')?;
    Some(String::from_utf8_lossy(&hay[at..at + end]).into_owned())
}

/// Camera RAW codecs that ffmpeg cannot decode.
pub fn is_raw_codec(codec: &str) -> bool {
    let c = codec.to_ascii_uppercase();
    c.contains("X-OCN") || c.contains("XOCN") || c.contains("RAW")
}

/// Whether a still can be taken from a clip whose main file has extension `ext`.
/// `codec` is the camera's codec name when known (card index or the file's own XML).
pub fn supported(ext: &str, is_folder: bool, codec: Option<&str>) -> bool {
    !is_folder && STILL_EXT.contains(&ext.to_ascii_lowercase().as_str()) && !codec.is_some_and(is_raw_codec)
}

// ------------------------------------------------------------------ ffmpeg

/// The ffmpeg and ffprobe programs used for stills.
#[derive(Debug, Clone)]
pub struct Tools {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
}

impl Tools {
    /// Looks, in order: `KAOLA_FFMPEG_DIR`, next to this program (inside the app), the app's
    /// Resources folder, Homebrew, /usr/local/bin, then every folder of `PATH`.
    pub fn find() -> Option<Tools> {
        let mut dirs: Vec<PathBuf> = vec![];
        if let Some(d) = std::env::var_os("KAOLA_FFMPEG_DIR") {
            dirs.push(PathBuf::from(d));
        }
        if let Some(exe_dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
            dirs.push(exe_dir.join("../Resources/ffmpeg"));
            dirs.push(exe_dir.join("../Resources"));
            dirs.push(exe_dir);
        }
        dirs.push(PathBuf::from("/opt/homebrew/bin"));
        dirs.push(PathBuf::from("/usr/local/bin"));
        if let Some(path) = std::env::var_os("PATH") {
            dirs.extend(std::env::split_paths(&path));
        }
        dirs.into_iter().find_map(|d| {
            let (ffmpeg, ffprobe) = (d.join("ffmpeg"), d.join("ffprobe"));
            (ffmpeg.is_file() && ffprobe.is_file()).then_some(Tools { ffmpeg, ffprobe })
        })
    }
}

/// What ffprobe says about a clip's picture.
#[derive(Debug, Clone, Default)]
struct Probe {
    codec: String,
    width: u32,
    height: u32,
    fps: f64,
    duration: f64,
    full_range: bool,
    matrix: &'static str,
}

fn probe(tools: &Tools, file: &Path) -> Result<Probe, String> {
    let out = Command::new(&tools.ffprobe)
        .args(["-v", "error", "-select_streams", "v:0", "-of", "json", "-show_entries"])
        .arg("stream=codec_name,width,height,pix_fmt,color_range,color_space,r_frame_rate,avg_frame_rate,duration:format=duration")
        .arg(file)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("ffprobe: {e}"))?;
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|_| last_line(&out.stderr))?;
    let s = v["streams"].get(0).ok_or_else(|| "没有视频画面".to_string())?;
    let text = |k: &str| s[k].as_str().unwrap_or("").to_string();
    let num = |x: &serde_json::Value| x.as_str().and_then(|t| t.parse::<f64>().ok());
    let rate = |k: &str| {
        let r = text(k);
        let (a, b) = r.split_once('/').unwrap_or((&r, "1"));
        match (a.parse::<f64>(), b.parse::<f64>()) {
            (Ok(a), Ok(b)) if a > 0.0 && b > 0.0 => a / b,
            _ => 0.0,
        }
    };
    let width = s["width"].as_u64().unwrap_or(0) as u32;
    let height = s["height"].as_u64().unwrap_or(0) as u32;
    let codec = text("codec_name");
    if codec.is_empty() || codec == "unknown" || width == 0 || height == 0 {
        return Err("无法解码这种编码（可能是 X-OCN 等 RAW 素材）".into());
    }
    let fps = match rate("r_frame_rate") {
        f if f > 0.0 && f < 1000.0 => f,
        _ => rate("avg_frame_rate"),
    };
    let duration = num(&s["duration"]).or_else(|| num(&v["format"]["duration"])).unwrap_or(0.0);
    let matrix = match text("color_space").as_str() {
        "bt709" => "bt709",
        "bt2020nc" | "bt2020c" => "bt2020",
        "smpte170m" | "bt470bg" => "bt601",
        _ if height >= 720 => "bt709",
        _ => "bt601",
    };
    Ok(Probe { codec, width, height, fps, duration, full_range: matches!(text("color_range").as_str(), "pc" | "jpeg"), matrix })
}

fn last_line(stderr: &[u8]) -> String {
    let s = String::from_utf8_lossy(stderr);
    s.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("ffmpeg 出错").trim().to_string()
}

// ------------------------------------------------------------------ job

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StillFormat {
    /// 8-bit JPEG, full chroma
    Jpg,
    /// 16-bit RGB TIFF
    Tiff,
}

impl StillFormat {
    fn ext(self) -> &'static str {
        match self {
            StillFormat::Jpg => "jpg",
            StillFormat::Tiff => "tif",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StillJob {
    /// Card or folder the clips are on (as scanned)
    pub source: PathBuf,
    /// Item ids to export
    pub items: Vec<String>,
    /// Time of the frame, in seconds from the start of each clip
    pub at_s: f64,
    pub format: StillFormat,
    /// 3D LUT (.cube) applied to the decoded picture; none keeps the camera's own look (e.g. Log)
    #[serde(default)]
    pub lut: Option<PathBuf>,
    /// Folder the images go to (created if needed)
    pub out_dir: PathBuf,
}

#[derive(Debug, Clone, Serialize)]
pub struct StillResult {
    pub id: String,
    pub name: String,
    pub ok: bool,
    /// Path of the image written
    pub path: Option<String>,
    /// Time of the frame actually taken (earlier than asked when the clip is shorter)
    pub at_s: Option<f64>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StillSummary {
    pub out_dir: String,
    pub total: usize,
    pub done: usize,
    pub failed: usize,
    pub cancelled: bool,
    pub seconds: f64,
    pub results: Vec<StillResult>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StillEvent {
    StillsStarted { total: usize, out_dir: String },
    StillItem { index: usize, id: String, name: String },
    StillDone { index: usize, result: StillResult },
    StillsFinished { summary: StillSummary },
}

/// Exports one still per item of `job`. Items that are not supported (photos, RAW video) get an
/// error result; the others are still exported. Fails only when nothing can start (no ffmpeg,
/// unreadable LUT, output folder cannot be made).
pub fn export(
    job: &StillJob,
    inv: &Inventory,
    tools: &Tools,
    cancel: &AtomicBool,
    emit: &mut dyn FnMut(StillEvent),
) -> Result<StillSummary, String> {
    let started = Instant::now();
    fs::create_dir_all(&job.out_dir).map_err(|e| format!("无法创建文件夹 {}：{e}", job.out_dir.display()))?;
    let lut = match &job.lut {
        Some(p) => Some(LocalLut::new(p)?),
        None => None,
    };
    let out_dir = job.out_dir.display().to_string();
    emit(StillEvent::StillsStarted { total: job.items.len(), out_dir: out_dir.clone() });
    let mut results = vec![];
    let mut cancelled = false;
    for (index, id) in job.items.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            cancelled = true;
            break;
        }
        let item = inv.item_by_id(id).map(|i| &inv.items[i]);
        let name = item.map(|it| it.name.clone()).unwrap_or_else(|| id.clone());
        emit(StillEvent::StillItem { index, id: id.clone(), name: name.clone() });
        let outcome = match item {
            None => Err("卡上找不到这条片段".to_string()),
            Some(it) if it.kind != ItemKind::Video || !it.stills => Err("这种素材不能导出静帧（X-OCN 等 RAW 素材、照片）".to_string()),
            Some(it) => {
                let file = &inv.files[it.files[0]].abs;
                one(tools, file, &it.name, job, lut.as_ref().map(|l| l.path.as_path()))
            }
        };
        let result = match outcome {
            Ok((path, at)) => StillResult { id: id.clone(), name, ok: true, path: Some(path.display().to_string()), at_s: Some(at), error: None },
            Err(e) => StillResult { id: id.clone(), name, ok: false, path: None, at_s: None, error: Some(e) },
        };
        emit(StillEvent::StillDone { index, result: result.clone() });
        results.push(result);
    }
    let done = results.iter().filter(|r| r.ok).count();
    let summary = StillSummary {
        out_dir,
        total: job.items.len(),
        done,
        failed: results.len() - done,
        cancelled,
        seconds: started.elapsed().as_secs_f64(),
        results,
    };
    emit(StillEvent::StillsFinished { summary: summary.clone() });
    Ok(summary)
}

/// The LUT copied to a temporary file with a plain name, so its path never needs escaping in
/// ffmpeg's filter syntax (user paths hold spaces, quotes, colons…). Removed when dropped.
struct LocalLut {
    path: PathBuf,
}

impl LocalLut {
    fn new(src: &Path) -> Result<LocalLut, String> {
        let text = fs::read_to_string(src).map_err(|e| format!("无法读取 LUT {}：{e}", src.display()))?;
        if !text.lines().any(|l| l.trim_start().starts_with("LUT_3D_SIZE")) {
            return Err(format!("{} 不是 3D LUT（.cube 里没有 LUT_3D_SIZE）", src.display()));
        }
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let path = std::env::temp_dir().join(format!("kaola-lut-{}-{nonce}.cube", std::process::id()));
        fs::write(&path, text).map_err(|e| format!("LUT：{e}"))?;
        Ok(LocalLut { path })
    }
}

impl Drop for LocalLut {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// The filter chain: YUV -> 32-bit float RGB at full range (respecting the file's range flag and matrix),
/// the LUT in floating point, then the output pixel format.
pub(crate) fn filter_chain(full_range: bool, matrix: &str, lut: Option<&Path>, format: StillFormat) -> String {
    // ffmpeg's own scaler (no external library), with exact rounding and full-resolution chroma;
    // within 0.05 % of zimg on average on a 10-bit 4:2:2 S-Log3 frame
    let range = if full_range { "full" } else { "limited" };
    let mut vf = format!(
        "scale=in_range={range}:in_color_matrix={matrix}:out_range=full:flags=accurate_rnd+full_chroma_int+full_chroma_inp,format=gbrpf32le"
    );
    if let Some(l) = lut {
        vf.push_str(&format!(",lut3d=file={}:interp=tetrahedral", l.display()));
    }
    vf.push_str(match format {
        StillFormat::Jpg => ",format=yuvj444p",
        StillFormat::Tiff => ",format=rgb48le",
    });
    vf
}

/// "2" for 2.0, "2.5" for 2.5, "24.99" for 24.9917.
fn secs_label(s: f64) -> String {
    let t = format!("{:.2}", s);
    t.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Where to seek for the frame at `at_s`, and that frame's own time. The frame is the first one
/// starting at or after `at_s`; the last frame when the clip is shorter.
fn seek_for(p: &Probe, at_s: f64) -> (f64, f64) {
    let at = at_s.max(0.0);
    // frame k starts at k / fps
    let frames = if p.fps > 0.0 { (p.duration * p.fps).round() as i64 } else { 0 };
    let last_start = if frames > 0 { (frames - 1) as f64 / p.fps } else { 0.0 };
    if frames > 0 && at > last_start {
        ((frames as f64 - 1.5) / p.fps, last_start) // half a frame before the last one: lands on it
    } else {
        (at, if p.fps > 0.0 { (at * p.fps - 1e-6).ceil().max(0.0) / p.fps } else { at })
    }
}

/// A small JPEG of the frame at `at_s` (the frame a still would take), `width` pixels wide,
/// for the interface. Colours as recorded (no LUT).
pub fn preview(tools: &Tools, file: &Path, at_s: f64, width: u32) -> Result<Vec<u8>, String> {
    let p = probe(tools, file)?;
    let (seek, _) = seek_for(&p, at_s);
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!("kaola-preview-{}-{nonce}.jpg", std::process::id()));
    let range = if p.full_range { "full" } else { "limited" };
    let vf = format!("scale={width}:-2:in_range={range}:in_color_matrix={}:out_range=full,format=yuvj420p", p.matrix);
    let out = Command::new(&tools.ffmpeg)
        .args(["-nostdin", "-hide_banner", "-v", "error", "-y", "-ss", &format!("{:.6}", seek.max(0.0)), "-i"])
        .arg(file)
        .args(["-map", "0:v:0", "-frames:v", "1", "-an", "-sn", "-dn", "-vf", &vf, "-c:v", "mjpeg", "-q:v", "4", "-f", "image2", "-update", "1"])
        .arg(&tmp)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("ffmpeg: {e}"))?;
    let data = fs::read(&tmp).unwrap_or_default();
    let _ = fs::remove_file(&tmp);
    if !out.status.success() || data.is_empty() {
        return Err(last_line(&out.stderr));
    }
    Ok(data)
}

/// Name of the folder stills go to inside a copy folder.
pub const STILLS_DIR: &str = "静帧";

/// Default folder for the stills of `source`: its own "静帧" folder when `source` is a copy
/// made by 考拉考卡; otherwise the "静帧" folder of this card's latest copy in `dest_root`.
pub fn default_out_dir(source: &Path, inv: &Inventory, dest_root: Option<&Path>) -> Option<PathBuf> {
    if crate::history::load(source).is_some() {
        return Some(source.join(STILLS_DIR));
    }
    let id = inv.card.identity();
    let rd = fs::read_dir(dest_root?).ok()?;
    rd.flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .filter_map(|p| {
            let rec = crate::history::load(&p)?;
            let last = rec.sessions.iter().map(|s| s.date).max()?;
            (rec.card_id == id).then_some((last, p))
        })
        .max_by_key(|(d, _)| *d)
        .map(|(_, p)| p.join(STILLS_DIR))
}

/// Exports one clip; returns the image path and the time of the frame taken.
fn one(tools: &Tools, file: &Path, name: &str, job: &StillJob, lut: Option<&Path>) -> Result<(PathBuf, f64), String> {
    let p = probe(tools, file)?;
    let (seek, taken) = seek_for(&p, job.at_s);

    let final_name = format!("{name}_{}s.{}", secs_label(taken), job.format.ext());
    let part = job.out_dir.join(format!(".{final_name}.kaola-part"));
    let vf = filter_chain(p.full_range, p.matrix, lut, job.format);
    let mut cmd = Command::new(&tools.ffmpeg);
    cmd.args(["-nostdin", "-hide_banner", "-v", "error", "-y"])
        .args(["-ss", &format!("{:.6}", seek.max(0.0))])
        .arg("-i")
        .arg(file)
        .args(["-map", "0:v:0", "-frames:v", "1", "-an", "-sn", "-dn", "-vf", &vf]);
    match job.format {
        StillFormat::Jpg => cmd.args(["-c:v", "mjpeg", "-q:v", "2"]),
        StillFormat::Tiff => cmd.args(["-c:v", "tiff"]),
    };
    cmd.args(["-f", "image2", "-update", "1"]).arg(&part).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    let out = cmd.output().map_err(|e| format!("ffmpeg: {e}"))?;
    let written = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if !out.status.success() || written == 0 {
        let _ = fs::remove_file(&part);
        return Err(if out.status.success() {
            format!("没有取到画面（{} {}×{}）", p.codec, p.width, p.height)
        } else {
            last_line(&out.stderr)
        });
    }
    let path = place(&part, &job.out_dir, &final_name).inspect_err(|_| {
        let _ = fs::remove_file(&part);
    })?;
    Ok((path, taken))
}

/// Gives `part` its final name without replacing anything: `name`, else `name_2`, `name_3`…
fn place(part: &Path, dir: &Path, name: &str) -> Result<PathBuf, String> {
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    for n in 1..10_000 {
        let candidate = if n == 1 { name.to_string() } else { format!("{stem}_{n}.{ext}") };
        let target = dir.join(&candidate);
        // a hard link fails when the target exists, so nothing is ever replaced
        match fs::hard_link(part, &target) {
            Ok(()) => {
                let _ = fs::remove_file(part);
                return Ok(target);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => {
                // file systems without hard links (some network shares): check, then rename
                if target.exists() {
                    continue;
                }
                return fs::rename(part, &target).map(|_| target).map_err(|e| format!("无法保存 {candidate}：{e}"));
            }
        }
    }
    Err(format!("{name}：同名文件太多"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::inventory;
    use std::process::Command;

    fn tools() -> Option<Tools> {
        let t = Tools::find();
        if t.is_none() {
            eprintln!("ffmpeg not found: still tests skipped");
        }
        t
    }

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("kaola-still-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn ffmpeg(t: &Tools, args: &[&str]) {
        let st = Command::new(&t.ffmpeg).args(["-nostdin", "-v", "error", "-y"]).args(args).status().unwrap();
        assert!(st.success(), "ffmpeg {args:?}");
    }

    fn make_clip(t: &Tools, dir: &Path, name: &str, src: &str) -> PathBuf {
        let p = dir.join(name);
        let ps = p.to_str().unwrap();
        ffmpeg(t, &["-f", "lavfi", "-i", src, "-c:v", "prores_ks", "-profile:v", "2", "-pix_fmt", "yuv422p10le", ps]);
        p
    }

    /// The decoded frame `n` of `clip`, through the same filters, as raw RGB48 bytes.
    fn reference(t: &Tools, clip: &Path, n: usize) -> Vec<u8> {
        let p = probe(t, clip).unwrap();
        let vf = format!("select=eq(n\\,{n}),{}", filter_chain(p.full_range, p.matrix, None, StillFormat::Tiff));
        let out = Command::new(&t.ffmpeg)
            .args(["-nostdin", "-v", "error", "-i"])
            .arg(clip)
            .args(["-vf", &vf, "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb48le", "-"])
            .output()
            .unwrap();
        assert!(!out.stdout.is_empty());
        out.stdout
    }

    /// Pixels of an image file as raw RGB48 bytes.
    fn pixels(t: &Tools, img: &Path, fmt: &str) -> Vec<u8> {
        let out = Command::new(&t.ffmpeg)
            .args(["-nostdin", "-v", "error", "-i"])
            .arg(img)
            .args(["-f", "rawvideo", "-pix_fmt", fmt, "-"])
            .output()
            .unwrap();
        out.stdout
    }

    fn job(card: &Path, out: &Path, items: Vec<String>, at_s: f64, format: StillFormat, lut: Option<PathBuf>) -> StillJob {
        StillJob { source: card.to_path_buf(), items, at_s, format, lut, out_dir: out.to_path_buf() }
    }

    #[test]
    fn which_clips() {
        assert!(supported("MP4", false, None));
        assert!(supported("mxf", false, Some("AVC_3840_2160_H422IP@L51")));
        assert!(!supported("mxf", false, Some("X-OCN_H_C2_5K_3:2")));
        assert!(!supported("mov", false, Some("ProRes RAW")));
        assert!(!supported("r3d", false, None));
        assert!(!supported("braw", false, None));
        assert!(!supported("mov", true, None));

        let d = tmp("hint");
        let xocn = d.join("A.mxf");
        let mut head = vec![0u8; 3000];
        head.extend_from_slice(b"<VideoFrame videoCodec=\"X-OCN_H_C2_5K_3:2\" captureFps=\"29.97p\"/>");
        head.extend(vec![7u8; 10_000]);
        fs::write(&xocn, &head).unwrap();
        assert_eq!(codec_hint(&xocn).as_deref(), Some("X-OCN_H_C2_5K_3:2"));
        assert_eq!(codec_hint(&d.join("missing.mxf")), None);

        // a copied X-OCN clip without its card index is still recognised by the inventory
        let card = d.join("copy");
        fs::create_dir_all(&card).unwrap();
        fs::write(card.join("A003C002_261122VX.mxf"), &head).unwrap();
        fs::write(card.join("C7856.MP4"), vec![0u8; 5000]).unwrap();
        let inv = inventory(&card).unwrap();
        let by = |n: &str| inv.items.iter().find(|i| i.name == n).unwrap().stills;
        assert!(!by("A003C002_261122VX"));
        assert!(by("C7856"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn frame_at_time_and_last_frame() {
        let Some(t) = tools() else { return };
        let d = tmp("frames");
        let card = d.join("card");
        fs::create_dir_all(&card).unwrap();
        let clip = make_clip(&t, &card, "C0001.MOV", "testsrc2=size=320x180:rate=30000/1001:duration=3");
        let inv = inventory(&card).unwrap();
        let id = inv.items[0].id.clone();
        assert!(inv.items[0].stills);
        let out = d.join("stills");

        // 1 s at 29.97p: frame 29 starts at 0.968 s, frame 30 at 1.001 s -> frame 30
        let s = export(&job(&card, &out, vec![id.clone()], 1.0, StillFormat::Tiff, None), &inv, &t, &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert_eq!((s.done, s.failed), (1, 0));
        let r = &s.results[0];
        let img = PathBuf::from(r.path.as_ref().unwrap());
        assert_eq!(img.file_name().unwrap(), "C0001_1s.tif");
        assert_eq!(pixels(&t, &img, "rgb48le"), reference(&t, &clip, 30));
        assert!((r.at_s.unwrap() - 30.0 * 1001.0 / 30000.0).abs() < 1e-6);

        // longer than the clip (90 frames): the last frame, named after its own time
        let s = export(&job(&card, &out, vec![id.clone()], 99.0, StillFormat::Tiff, None), &inv, &t, &AtomicBool::new(false), &mut |_| {}).unwrap();
        let r = &s.results[0];
        assert!(r.ok, "{:?}", r.error);
        let img = PathBuf::from(r.path.as_ref().unwrap());
        assert_eq!(img.file_name().unwrap(), "C0001_2.97s.tif");
        assert_eq!(pixels(&t, &img, "rgb48le"), reference(&t, &clip, 89));

        // 16-bit TIFF at full size, JPEG at full size
        let info = |p: &Path| {
            let o = Command::new(&t.ffprobe).args(["-v", "error", "-show_entries", "stream=width,height,pix_fmt", "-of", "csv=p=0"]).arg(p).output().unwrap();
            String::from_utf8_lossy(&o.stdout).trim().to_string()
        };
        assert_eq!(info(&img), "320,180,rgb48le");
        let s = export(&job(&card, &out, vec![id], 0.0, StillFormat::Jpg, None), &inv, &t, &AtomicBool::new(false), &mut |_| {}).unwrap();
        let jpg = PathBuf::from(s.results[0].path.as_ref().unwrap());
        assert_eq!(jpg.file_name().unwrap(), "C0001_0s.jpg");
        assert!(fs::read(&jpg).unwrap().starts_with(&[0xff, 0xd8]));
        assert_eq!(info(&jpg), "320,180,yuvj444p");
        // no temporary file left behind
        assert!(fs::read_dir(&out).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".kaola-part")));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn lut_and_no_overwrite() {
        let Some(t) = tools() else { return };
        let d = tmp("lut");
        let card = d.join("card");
        fs::create_dir_all(&card).unwrap();
        make_clip(&t, &card, "GREY.MOV", "color=c=0x336699:size=64x36:rate=25:duration=1");
        let inv = inventory(&card).unwrap();
        let id = inv.items[0].id.clone();
        let out = d.join("my stills");

        // a LUT that inverts every channel, in a folder with a space and a quote in its name
        let lut_dir = d.join("LUT's folder");
        fs::create_dir_all(&lut_dir).unwrap();
        let mut cube = String::from("TITLE \"invert\"\nLUT_3D_SIZE 2\n");
        for b in 0..2 {
            for g in 0..2 {
                for r in 0..2 {
                    cube.push_str(&format!("{} {} {}\n", 1 - r, 1 - g, 1 - b));
                }
            }
        }
        let lut = lut_dir.join("invert: test.cube");
        fs::write(&lut, cube).unwrap();

        let rgb = |p: &str| {
            let px = pixels(&t, Path::new(p), "rgb24");
            (px[0] as i32, px[1] as i32, px[2] as i32)
        };
        let plain = export(&job(&card, &out, vec![id.clone()], 0.0, StillFormat::Tiff, None), &inv, &t, &AtomicBool::new(false), &mut |_| {}).unwrap();
        let (r, g, b) = rgb(plain.results[0].path.as_ref().unwrap());
        assert!((r - 0x33).abs() <= 3 && (g - 0x66).abs() <= 3 && (b - 0x99).abs() <= 3, "{r} {g} {b}");
        let first = fs::read(plain.results[0].path.as_ref().unwrap()).unwrap();

        let graded = export(&job(&card, &out, vec![id.clone()], 0.0, StillFormat::Tiff, Some(lut.clone())), &inv, &t, &AtomicBool::new(false), &mut |_| {}).unwrap();
        let gp = graded.results[0].path.clone().unwrap();
        // same name as the first image: a _2 is added and the first one is untouched
        assert!(gp.ends_with("GREY_0s_2.tif"), "{gp}");
        assert_eq!(fs::read(plain.results[0].path.as_ref().unwrap()).unwrap(), first);
        let (r, g, b) = rgb(&gp);
        assert!((r - 0xcc).abs() <= 4 && (g - 0x99).abs() <= 4 && (b - 0x66).abs() <= 4, "{r} {g} {b}");
        // the temporary LUT copy is gone
        assert!(fs::read_dir(std::env::temp_dir()).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().starts_with(&format!("kaola-lut-{}-", std::process::id()))));

        // a 1D LUT or a missing file stops before anything is written
        let one_d = lut_dir.join("1d.cube");
        fs::write(&one_d, "LUT_1D_SIZE 2\n0 0 0\n1 1 1\n").unwrap();
        assert!(export(&job(&card, &out, vec![id.clone()], 0.0, StillFormat::Jpg, Some(one_d)), &inv, &t, &AtomicBool::new(false), &mut |_| {}).is_err());
        assert!(export(&job(&card, &out, vec![id], 0.0, StillFormat::Jpg, Some(lut_dir.join("none.cube"))), &inv, &t, &AtomicBool::new(false), &mut |_| {}).is_err());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn preview_and_default_folder() {
        let Some(t) = tools() else { return };
        let d = tmp("preview");
        let card = d.join("A001TEST");
        fs::create_dir_all(&card).unwrap();
        let clip = make_clip(&t, &card, "C0001.MOV", "testsrc2=size=640x360:rate=25:duration=2");
        let jpg = preview(&t, &clip, 1.0, 160).unwrap();
        assert!(jpg.starts_with(&[0xff, 0xd8]));
        let tmpf = d.join("p.jpg");
        fs::write(&tmpf, &jpg).unwrap();
        let o = Command::new(&t.ffprobe).args(["-v", "error", "-show_entries", "stream=width,height", "-of", "csv=p=0"]).arg(&tmpf).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), "160,90");
        assert!(preview(&t, &card.join("missing.mp4"), 0.0, 160).is_err());

        // no copy yet: no default; after a copy: that copy's 静帧 folder; a copy folder: its own
        let inv = inventory(&card).unwrap();
        let dest = d.join("dest");
        fs::create_dir_all(&dest).unwrap();
        assert_eq!(default_out_dir(&card, &inv, Some(&dest)), None);
        assert_eq!(default_out_dir(&card, &inv, None), None);
        let job = crate::Job::new(&card, vec![dest.clone()]);
        let summary = crate::run(&job, &AtomicBool::new(false), &mut |_| {}).unwrap();
        let copy = dest.join(&summary.folder_name);
        assert_eq!(default_out_dir(&card, &inv, Some(&dest)), Some(copy.join(STILLS_DIR)));
        let copy_inv = inventory(&copy).unwrap();
        assert_eq!(default_out_dir(&copy, &copy_inv, None), Some(copy.join(STILLS_DIR)));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn refused_items_and_cancel() {
        let Some(t) = tools() else { return };
        let d = tmp("refuse");
        let card = d.join("card");
        fs::create_dir_all(&card).unwrap();
        make_clip(&t, &card, "OK.MOV", "color=c=gray:size=64x36:rate=25:duration=1");
        let mut xocn = b"<VideoFrame videoCodec=\"X-OCN_H_C2_5K_3:2\"/>".to_vec();
        xocn.extend(vec![1u8; 4096]);
        fs::write(card.join("RAW.mxf"), xocn).unwrap();
        fs::write(card.join("BROKEN.mp4"), vec![0u8; 4096]).unwrap();
        fs::write(card.join("DSC0001.JPG"), [0xff, 0xd8, 0xff, 0xd9]).unwrap();
        let inv = inventory(&card).unwrap();
        let ids: Vec<String> = ["OK", "RAW", "BROKEN", "DSC0001"]
            .iter()
            .map(|n| inv.items.iter().find(|i| i.name == *n).unwrap().id.clone())
            .chain(["nope.mp4".to_string()])
            .collect();
        let out = d.join("out");
        let mut events = vec![];
        let s = export(&job(&card, &out, ids.clone(), 0.0, StillFormat::Jpg, None), &inv, &t, &AtomicBool::new(false), &mut |e| events.push(e)).unwrap();
        let ok: Vec<bool> = s.results.iter().map(|r| r.ok).collect();
        assert_eq!(ok, [true, false, false, false, false]);
        assert_eq!((s.done, s.failed, s.cancelled), (1, 4, false));
        assert!(s.results[1].error.as_ref().unwrap().contains("X-OCN"));
        assert!(matches!(events.first(), Some(StillEvent::StillsStarted { total: 5, .. })));
        assert!(matches!(events.last(), Some(StillEvent::StillsFinished { .. })));
        assert_eq!(fs::read_dir(&out).unwrap().count(), 1);

        let s = export(&job(&card, &out, ids, 0.0, StillFormat::Jpg, None), &inv, &t, &AtomicBool::new(true), &mut |_| {}).unwrap();
        assert!(s.cancelled && s.results.is_empty());
        let _ = fs::remove_dir_all(&d);
    }
}
