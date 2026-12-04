//! Files written into each copy folder: the MHL checksum list and a self-contained HTML report.
//! A later copy into the same folder adds `_第2次` lists and reports instead of replacing them.

use crate::i18n::{date_fmt, fill, tr};
use crate::plan::{FileKind, Inventory, ItemKind};
use crate::thumb::base64;
use crate::{hb, history, ReverifyReport, Summary, APP_NAME, APP_VERSION};
use chrono::{DateTime, TimeZone};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

/// Embedded thumbnails stop after this many bytes, to keep the report light.
const THUMB_BUDGET: usize = 12 * 1024 * 1024;

/// Writes the checksum list and the report of one copy folder into its "not footage" folder.
pub fn write_all(s: &Summary, inv: &Inventory, folder: &Path) -> Result<Vec<PathBuf>, String> {
    let l = s.job.lang.as_str();
    let base = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| s.folder_name.clone());
    let dir = history::aux_dir(folder, tr(l, "dir_aux"));
    fs::create_dir_all(&dir).map_err(|e| format!("{} : {e}", dir.display()))?;
    let up = up_to(folder, &dir);
    let part = if s.session > 1 { format!("_{}", fill(tr(l, "session_suffix"), &[("n", s.session.to_string())])) } else { String::new() };
    let mut out = vec![];
    let mut w = |name: String, data: Vec<u8>| -> Result<(), String> {
        let p = dir.join(name);
        fs::write(&p, data).map_err(|e| format!("{} : {e}", p.display()))?;
        out.push(p);
        Ok(())
    };
    if s.files.iter().any(|f| f.ok) {
        w(format!("{base}{part}.mhl"), mhl(s, &up).into_bytes())?;
    }
    w(format!("{base}_{}{part}.html", tr(l, "report_suffix")), html(s, inv).into_bytes())?;
    Ok(out)
}

fn user_host() -> (String, String) {
    let user = std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_default();
    let host = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_default();
    (user, host)
}

fn duration(secs: f64) -> String {
    let s = secs.round() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

// ---------------------------------------------------------------- MHL

pub(crate) fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
pub(crate) fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&amp;", "&")
}

fn iso<Tz: TimeZone>(d: &DateTime<Tz>) -> String
where
    Tz::Offset: std::fmt::Display,
{
    d.format("%Y-%m-%dT%H:%M:%S%:z").to_string()
}

/// "../" for each level between `dir` and `folder` (MHL paths are relative to the list itself).
fn up_to(folder: &Path, dir: &Path) -> String {
    "../".repeat(dir.strip_prefix(folder).map(|r| r.components().count()).unwrap_or(0))
}

/// MHL 1.1 ("hashlist", read by Silverstack, ShotPut, Hedge, YoYotta, mhl-tool…).
/// Paths are relative to the list's own folder: `up` leads from there to the copy folder.
fn mhl(s: &Summary, up: &str) -> String {
    let (user, host) = user_host();
    let tag = s.job.algo.mhl_tag();
    let mut x = String::new();
    let _ = writeln!(x, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
    let _ = writeln!(x, "<hashlist version=\"1.1\">");
    let _ = writeln!(x, "  <creatorinfo>");
    let _ = writeln!(x, "    <name>{}</name>", xml_escape(&s.job.operator));
    let _ = writeln!(x, "    <username>{}</username>", xml_escape(&user));
    let _ = writeln!(x, "    <hostname>{}</hostname>", xml_escape(&host));
    let _ = writeln!(x, "    <tool>{APP_NAME} {APP_VERSION} (based on Bandua by Domingo Olmo Martin)</tool>");
    let _ = writeln!(x, "    <startdate>{}</startdate>", iso(&s.started));
    let _ = writeln!(x, "    <finishdate>{}</finishdate>", iso(&s.finished));
    let _ = writeln!(x, "  </creatorinfo>");
    for f in s.files.iter().filter(|f| f.ok) {
        let _ = writeln!(x, "  <hash>");
        let _ = writeln!(x, "    <file>{}</file>", xml_escape(&format!("{up}{}", f.dest)));
        let _ = writeln!(x, "    <size>{}</size>", f.size);
        let _ = writeln!(x, "    <{tag}>{}</{tag}>", f.source_hash);
        let _ = writeln!(x, "    <hashdate>{}</hashdate>", iso(&s.finished));
        let _ = writeln!(x, "  </hash>");
    }
    let _ = writeln!(x, "</hashlist>");
    x
}

// ---------------------------------------------------------------- HTML

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

fn clock(secs: f64) -> String {
    let s = secs.round() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

const CSS: &str = r#"
:root{--desk:#f1f2f4;--panel:#fefefe;--inset:#f6f6f6;--line:#e6e6e8;--ink:#231f20;--muted:#6b6c71;--faint:#87888d;
--accent:#f26612;--shade:#fef4eb;--ok:#257145;--ok-t:#e6f2ea;--bad:#b91c1c;--bad-t:#fbeaea;--hair:rgba(35,31,32,.08)}
*{box-sizing:border-box}body{margin:0;background:var(--desk);color:var(--ink);
font:13px/1.5 -apple-system,BlinkMacSystemFont,"PingFang SC","Helvetica Neue","Microsoft YaHei",sans-serif;-webkit-font-smoothing:antialiased}
main{max-width:1040px;margin:0 auto;padding:28px 20px 40px;display:flex;flex-direction:column;gap:14px}
.panel{background:var(--panel);border-radius:14px;padding:16px 18px;box-shadow:0 .5px .5px rgba(0,0,0,.06),0 1px 3px rgba(0,0,0,.05)}
header{display:flex;align-items:flex-end;justify-content:space-between;gap:16px}
.kicker{font-size:12px;color:var(--muted);font-weight:600}
h1{margin:2px 0 0;font-size:24px;line-height:1.2;word-break:break-all}
h2{margin:0 0 10px;font-size:15px}
.badge{display:inline-flex;align-items:center;height:26px;padding:0 12px;border-radius:999px;font-weight:600;white-space:nowrap}
.badge.ok{background:var(--ok-t);color:var(--ok)}.badge.bad{background:var(--bad-t);color:var(--bad)}.badge.warn{background:var(--shade);color:#8a5a00}
.kv{display:grid;grid-template-columns:repeat(auto-fill,minmax(300px,1fr));gap:0 28px}
.kv div{display:flex;gap:12px;padding:7px 0;border-bottom:.5px solid var(--hair);min-width:0}
.kv dt{color:var(--muted);flex:none;width:72px}.kv dd{margin:0;font-weight:500;overflow-wrap:anywhere}
.num{font-variant-numeric:tabular-nums}.mono{font-family:ui-monospace,"SF Mono",Menlo,monospace;font-size:12px}
table{width:100%;border-collapse:collapse}
th{text-align:left;font-size:12px;color:var(--muted);font-weight:600;padding:6px 8px;border-bottom:.5px solid var(--line)}
td{padding:7px 8px;border-bottom:.5px solid var(--hair);vertical-align:middle}
td.r,th.r{text-align:right}
.thumb{width:84px;aspect-ratio:3/2;border-radius:6px;object-fit:cover;display:block;background:var(--inset)}
.st{display:inline-flex;height:20px;padding:0 8px;border-radius:999px;font-size:12px;font-weight:600;align-items:center;white-space:nowrap}
.st.ok{background:var(--ok-t);color:var(--ok)}.st.bad{background:var(--bad-t);color:var(--bad)}.st.skip{background:var(--inset);color:var(--muted)}
.problems li{color:var(--bad);margin:3px 0;overflow-wrap:anywhere}
.list{columns:2;column-gap:28px;margin:0;padding:0;list-style:none}.list li{padding:3px 0;overflow-wrap:anywhere;break-inside:avoid}
details summary{cursor:pointer;color:var(--muted);font-weight:600}
footer{color:var(--faint);font-size:12px;text-align:center;padding-top:6px}
@media print{body{background:#fff}.panel{box-shadow:none;border:.5px solid var(--line)}main{padding:0}}
"#;

fn html(s: &Summary, inv: &Inventory) -> String {
    let l = s.job.lang.as_str();
    let df = date_fmt(l);
    let mut h = String::new();
    let (badge_cls, badge) = if s.cancelled {
        ("warn", tr(l, "st_cancelled"))
    } else if s.success() {
        ("ok", tr(l, "st_verified"))
    } else {
        ("bad", tr(l, "st_errors"))
    };
    let _ = write!(
        h,
        "<!doctype html><html lang=\"{}\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<title>{} {}</title><style>{CSS}</style></head><body><main>",
        if l == "en" { "en" } else { "zh-CN" },
        esc(tr(l, "report_title")),
        esc(&s.folder_name)
    );
    let _ = write!(
        h,
        "<header><div><div class=\"kicker\">{APP_NAME}　{}</div><h1>{}</h1></div><span class=\"badge {badge_cls}\">{}</span></header>",
        esc(tr(l, "report_title")),
        esc(&s.folder_name),
        esc(badge)
    );

    // Key facts
    let videos = s.items.iter().filter(|i| i.kind == ItemKind::Video && i.copied).count();
    let photos = s.items.iter().filter(|i| i.kind == ItemKind::Photo && i.copied).count();
    let audios = s.items.iter().filter(|i| i.kind == ItemKind::Audio && i.copied).count();
    let others = s.files.iter().filter(|f| f.item.is_none()).count();
    let skipped = s.items.iter().filter(|i| i.skipped).count();
    let mut content = vec![];
    if videos > 0 {
        content.push(fill(tr(l, "n_videos"), &[("n", videos.to_string())]));
    }
    if photos > 0 {
        content.push(fill(tr(l, "n_photos"), &[("n", photos.to_string())]));
    }
    if audios > 0 {
        content.push(fill(tr(l, "n_audios"), &[("n", audios.to_string())]));
    }
    if others > 0 {
        content.push(fill(tr(l, "n_other"), &[("n", others.to_string())]));
    }
    if skipped > 0 {
        content.push(fill(tr(l, "n_skipped"), &[("n", skipped.to_string())]));
    }
    let camera = [Some(s.brand.clone()).filter(|b| !b.is_empty()), s.card_model.clone()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ");
    let mut level = match s.level {
        history::Level::Full => tr(l, "level_full").to_string(),
        history::Level::Fast => tr(l, "level_fast").to_string(),
    };
    if s.job.source_reread {
        level = format!("{level}，{}", tr(l, "reread_yes"));
    }
    let mut rows: Vec<(&str, String)> = vec![
        (tr(l, "card"), s.card_label.clone()),
        (tr(l, "camera"), camera),
        (tr(l, "format"), s.card_format.clone().unwrap_or_default()),
        (tr(l, "project"), s.job.project.clone()),
        (tr(l, "content"), content.join("　")),
        (tr(l, "copied"), hb(l, s.files.iter().filter(|f| f.ok).map(|f| f.size).sum())),
        (tr(l, "start"), s.started.format(df).to_string()),
        (tr(l, "end"), s.finished.format(df).to_string()),
        (tr(l, "duration"), duration(s.duration_s)),
        (tr(l, "speed"), format!("{:.0} MB/s", s.avg_mb_s)),
        (tr(l, "verify"), level),
        (tr(l, "algorithm"), s.job.algo.label().into()),
        (tr(l, "source"), s.job.source.display().to_string()),
    ];
    for d in &s.dest_dirs {
        rows.push((tr(l, "destination"), d.display().to_string()));
    }
    if s.session > 1 {
        rows.push((tr(l, "session"), fill(tr(l, "session_n"), &[("n", s.session.to_string())])));
    }
    h.push_str("<section class=\"panel\"><dl class=\"kv\">");
    for (k, v) in rows.iter().filter(|(_, v)| !v.is_empty()) {
        let _ = write!(h, "<div><dt>{}</dt><dd class=\"num\">{}</dd></div>", esc(k), esc(v));
    }
    h.push_str("</dl></section>");

    // Problems first: they are what matters when there are any
    let mut problems: Vec<String> = vec![];
    for m in &s.missing {
        problems.push(fill(tr(l, "msg_missing_clip"), &[("p", m.clone())]));
    }
    for f in s.files.iter().filter(|f| !f.ok) {
        problems.push(format!("{}：{}", f.rel, f.error.clone().unwrap_or_default()));
    }
    problems.extend(s.source_changes.iter().cloned());
    if !problems.is_empty() {
        let _ = write!(h, "<section class=\"panel\"><h2>{}</h2><ul class=\"problems\">", esc(tr(l, "problems")));
        for p in &problems {
            let _ = write!(h, "<li>{}</li>", esc(p));
        }
        h.push_str("</ul></section>");
    }

    // Clips and photos, with the camera's own thumbnails
    let mut budget = THUMB_BUDGET;
    for kind in [ItemKind::Video, ItemKind::Photo, ItemKind::Audio] {
        let list: Vec<_> = s.items.iter().filter(|i| i.kind == kind).collect();
        if list.is_empty() {
            continue;
        }
        let title = match kind {
            ItemKind::Video => tr(l, "videos"),
            ItemKind::Photo => tr(l, "photos"),
            ItemKind::Audio => tr(l, "audios"),
        };
        let timed = kind != ItemKind::Photo;
        let _ = write!(
            h,
            "<section class=\"panel\"><h2>{} <span class=\"num\">{}</span></h2><table><thead><tr><th></th><th>{}</th>{}<th class=\"r\">{}</th><th>{}</th><th>{}</th><th>{}</th></tr></thead><tbody>",
            esc(title),
            list.len(),
            esc(tr(l, "col_name")),
            if timed { format!("<th>{}</th>", esc(tr(l, "col_dur"))) } else { String::new() },
            esc(tr(l, "col_size")),
            esc(tr(l, "col_status")),
            esc(tr(l, "col_path")),
            esc(tr(l, "col_hash")),
        );
        for it in list {
            let img = it
                .thumb
                .as_ref()
                .and_then(|t| fs::read(s.job.source.join(t)).ok())
                .filter(|data| data.len() <= budget && data.starts_with(&[0xff, 0xd8]))
                .map(|data| {
                    budget -= data.len();
                    format!("<img class=\"thumb\" src=\"data:image/jpeg;base64,{}\" alt=\"\">", base64(&data))
                })
                .unwrap_or_else(|| "<div class=\"thumb\"></div>".into());
            let (cls, st) = if it.skipped {
                ("skip", tr(l, "skipped"))
            } else if it.ok {
                ("ok", tr(l, "ok"))
            } else {
                ("bad", tr(l, "error"))
            };
            let meta = [it.ext.as_str(), it.res.as_str(), it.fps.as_str()].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(" ");
            let _ = write!(
                h,
                "<tr><td>{img}</td><td><b>{}</b><br><span class=\"mono\" style=\"color:var(--muted)\">{}</span></td>{}<td class=\"r num\">{}</td><td><span class=\"st {cls}\">{}</span></td><td class=\"mono\">{}</td><td class=\"mono\">{}</td></tr>",
                esc(&it.name),
                esc(&meta),
                if timed { format!("<td class=\"num\">{}</td>", it.duration_s.map(clock).unwrap_or_default()) } else { String::new() },
                esc(&hb(l, it.bytes)),
                esc(st),
                esc(it.dest.as_deref().unwrap_or("")),
                esc(it.hash.as_deref().unwrap_or("")),
            );
        }
        h.push_str("</tbody></table></section>");
    }

    // Other files copied as they are
    let other: Vec<_> = s.files.iter().filter(|f| f.item.is_none()).collect();
    if !other.is_empty() {
        let _ = write!(h, "<section class=\"panel\"><h2>{} <span class=\"num\">{}</span></h2><ul class=\"list mono\">", esc(tr(l, "others")), other.len());
        for f in other {
            let _ = write!(h, "<li>{}　{}</li>", esc(&f.dest), esc(&hb(l, f.size)));
        }
        h.push_str("</ul></section>");
    }

    // Footage only: what was left on the card
    if !s.left_out.is_empty() {
        let _ = write!(
            h,
            "<section class=\"panel\"><details><summary>{} <span class=\"num\">{}</span>　{}</summary><ul class=\"list mono\">",
            esc(tr(l, "left_out")),
            s.left_out.len(),
            esc(tr(l, "left_out_note"))
        );
        for f in &s.left_out {
            let _ = write!(h, "<li>{}</li>", esc(f));
        }
        h.push_str("</ul></details></section>");
    }

    // Camera bookkeeping left on the card (flat layout)
    let system: Vec<_> = inv.files.iter().filter(|f| matches!(f.kind, FileKind::System | FileKind::Thumb)).collect();
    if !system.is_empty() && s.job.layout == crate::Layout::Flat {
        let _ = write!(
            h,
            "<section class=\"panel\"><details><summary>{} <span class=\"num\">{}</span>　{}</summary><ul class=\"list mono\">",
            esc(tr(l, "not_copied")),
            system.len(),
            esc(tr(l, "not_copied_note"))
        );
        for f in system {
            let _ = write!(h, "<li>{}</li>", esc(&f.rel));
        }
        h.push_str("</ul></details></section>");
    }

    let _ = write!(
        h,
        "<footer>{APP_NAME} {APP_VERSION}　{}　{}</footer></main></body></html>",
        esc(tr(l, "based_on")),
        esc(&s.finished.format(df).to_string())
    );
    h
}

// ---------------------------------------------------------------- re-verification report

/// Writes `<folder>_补校验_<date>.html` into the verified folder.
pub fn write_reverify(r: &ReverifyReport, lang: &str) -> Result<Vec<PathBuf>, String> {
    let l = lang;
    let df = date_fmt(l);
    let base = r.folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "kaola".into());
    let name = format!("{base}_{}_{}.html", tr(l, "reverify_suffix"), r.started.format("%Y%m%d-%H%M%S"));
    let (cls, badge) = if r.cancelled {
        ("warn", tr(l, "st_cancelled"))
    } else if r.ok {
        ("ok", tr(l, "st_verified"))
    } else {
        ("bad", tr(l, "st_errors"))
    };
    let mut h = String::new();
    let _ = write!(
        h,
        "<!doctype html><html lang=\"{}\"><head><meta charset=\"utf-8\"><title>{}</title><style>{CSS}</style></head><body><main>\
<header><div><div class=\"kicker\">{APP_NAME}　{}</div><h1>{}</h1></div><span class=\"badge {cls}\">{}</span></header>",
        if l == "en" { "en" } else { "zh-CN" },
        esc(tr(l, "rv_title")),
        esc(tr(l, "rv_title")),
        esc(&base),
        esc(badge)
    );
    let rows = [
        (tr(l, "folder"), r.folder.display().to_string()),
        (tr(l, "rv_checked"), format!("{} / {}", r.checked, r.total_files)),
        (tr(l, "ok"), r.files_ok.to_string()),
        (tr(l, "rv_missing"), r.missing.to_string()),
        (tr(l, "rv_damaged"), r.mismatched.to_string()),
        (tr(l, "copied"), hb(l, r.total_bytes)),
        (tr(l, "start"), r.started.format(df).to_string()),
        (tr(l, "duration"), duration(r.duration_s)),
    ];
    h.push_str("<section class=\"panel\"><dl class=\"kv\">");
    for (k, v) in rows {
        let _ = write!(h, "<div><dt>{}</dt><dd class=\"num\">{}</dd></div>", esc(k), esc(&v));
    }
    h.push_str("</dl></section>");
    if !r.errors.is_empty() {
        let _ = write!(h, "<section class=\"panel\"><h2>{}</h2><ul class=\"problems\">", esc(tr(l, "problems")));
        for e in &r.errors {
            let _ = write!(h, "<li>{}</li>", esc(e));
        }
        h.push_str("</ul></section>");
    }
    if !r.extra.is_empty() {
        let _ = write!(h, "<section class=\"panel\"><h2>{}</h2><ul class=\"list mono\">", esc(tr(l, "rv_extra")));
        for x in &r.extra {
            let _ = write!(h, "<li>{}</li>", esc(x));
        }
        h.push_str("</ul></section>");
    }
    let _ = write!(h, "<footer>{APP_NAME} {APP_VERSION}　{}</footer></main></body></html>", esc(tr(l, "based_on")));
    let dir = history::aux_dir(&r.folder, tr(l, "dir_aux"));
    fs::create_dir_all(&dir).map_err(|e| format!("{} : {e}", dir.display()))?;
    let p = dir.join(name);
    fs::write(&p, h).map_err(|e| format!("{} : {e}", p.display()))?;
    Ok(vec![p])
}
