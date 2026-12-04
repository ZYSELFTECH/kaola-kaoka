//! Command-line tool to drive the engine without the interface (tests, scripts).
//!
//!   kaola-cli <card> <dest> [dest…] [options]      copy a card
//!   kaola-cli --scan <card>                        list what is on the card (JSON)
//!   kaola-cli --check-dups <card> <dest>           earlier copies of this card in <dest> (JSON)
//!   kaola-cli --reverify <copy folder>             read a copy back and compare checksums
//!   kaola-cli --stills <card> <out folder>         one still per clip (XAVC S / HS…, not X-OCN)
//!
//! Still options:
//!   --at SECONDS          time of the frame (default 0; the last frame when a clip is shorter)
//!   --format jpg|tiff     8-bit JPEG (default) or 16-bit TIFF
//!   --lut FILE.cube       3D LUT applied to the picture
//!   --items ID,ID…        clip ids from --scan (default: every clip that supports stills)
//!   --json / --events     summary as JSON / every event as one JSON line
//!
//! Copy options:
//!   --project NAME        project name in the folder name
//!   --name TEMPLATE       folder name template, e.g. "{短日期}_{机型}_{卷号}" (default "{日期}_{项目}_{卡名}")
//!   --verify fast|full    fast (default) or full read-back
//!   --reread              read the card twice
//!   --only video|photo|audio  copy one kind only
//!   --footage-only        footage only: no clip sidecars (Sony M01.XML…), no other files
//!   --no-split            keep videos, photos and sound in the same folder
//!   --layout flat|mirror  flat (default) or an exact copy of the card's folders
//!   --skip-duplicates     leave out clips already copied to the first destination, add the rest to that copy
//!   --algo xxh64|xxh3|md5|sha1
//!   --lang zh|en
//!   --json                print the summary as JSON on stdout (messages go to stderr)
//!   --events              print every engine event as one JSON line on stdout (what the app receives)

use kaola_core::still::{self, StillEvent, StillFormat, StillJob};
use kaola_core::{check_duplicates, reverify_folder, run, scan, Algo, Event, Filter, Job, Layout, Verify};
use std::path::PathBuf;
use std::process::exit;
use std::sync::atomic::AtomicBool;

fn usage(msg: &str) -> ! {
    eprintln!("{msg}");
    eprintln!("usage: kaola-cli <card> <dest> [dest…] [--project X] [--name TEMPLATE] [--verify fast|full] [--reread] [--only video|photo|audio] [--footage-only] [--no-split] [--layout flat|mirror] [--skip-duplicates] [--algo xxh64|xxh3|md5|sha1] [--lang zh|en] [--json]");
    eprintln!("       kaola-cli --scan <card> | --check-dups <card> <dest> | --reverify <folder>");
    eprintln!("       kaola-cli --stills <card> <out folder> [--at SECONDS] [--format jpg|tiff] [--lut FILE.cube] [--items ID,ID] [--json] [--events]");
    exit(2)
}

fn print_json<T: serde::Serialize>(v: &T) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cancel = AtomicBool::new(false);
    match args.first().map(String::as_str) {
        Some("--scan") => {
            let card = args.get(1).unwrap_or_else(|| usage("--scan needs a card path"));
            match scan(&PathBuf::from(card)) {
                Ok(inv) => print_json(&inv),
                Err(e) => usage(&e),
            }
            return;
        }
        Some("--check-dups") => {
            let (Some(card), Some(dest)) = (args.get(1), args.get(2)) else { usage("--check-dups needs a card and a destination") };
            let inv = scan(&PathBuf::from(card)).unwrap_or_else(|e| usage(&e));
            let job = Job::new(card, vec![PathBuf::from(dest)]);
            print_json(&check_duplicates(&job, &inv, &PathBuf::from(dest)));
            return;
        }
        Some("--reverify") => {
            let folder = args.get(1).unwrap_or_else(|| usage("--reverify needs a folder"));
            let lang = if args.iter().any(|a| a == "en") { "en" } else { "zh" };
            let events = args.iter().any(|a| a == "--events");
            match reverify_folder(&PathBuf::from(folder), lang, &cancel, &mut |e| {
                if events {
                    println!("{}", serde_json::to_string(&e).unwrap_or_default());
                }
                if let Event::Log { level, message } = e {
                    eprintln!("[{level}] {message}");
                }
            }) {
                Ok(r) => {
                    eprintln!("checked {} / {}, ok {}, missing {}, mismatched {}", r.checked, r.total_files, r.files_ok, r.missing, r.mismatched);
                    exit(if r.ok { 0 } else { 1 });
                }
                Err(e) => {
                    eprintln!("{e}");
                    exit(2)
                }
            }
        }
        Some("--stills") => stills(&args[1..], &cancel),
        _ => {}
    }

    let mut pos: Vec<PathBuf> = vec![];
    let mut job = Job::new(PathBuf::new(), vec![]);
    let mut json = false;
    let mut events = false;
    let mut skip_dups = false;
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let mut value = |name: &str| it.next().unwrap_or_else(|| usage(&format!("{name} needs a value")));
        match a.as_str() {
            "--project" => job.project = value("--project"),
            "--name" => job.folder_template = value("--name"),
            "--operator" => job.operator = value("--operator"),
            "--notes" => job.notes = value("--notes"),
            "--reread" => job.source_reread = true,
            "--no-split" => job.split = false,
            "--json" => json = true,
            "--events" => events = true,
            "--skip-duplicates" => skip_dups = true,
            "--footage-only" => job.extras = false,
            "--verify" => {
                job.verify = match value("--verify").as_str() {
                    "fast" => Verify::Fast,
                    "full" => Verify::Full,
                    other => usage(&format!("unknown verify mode: {other}")),
                }
            }
            "--only" => {
                job.filter = match value("--only").as_str() {
                    "video" => Filter::Video,
                    "photo" => Filter::Photo,
                    "audio" => Filter::Audio,
                    other => usage(&format!("unknown kind: {other}")),
                }
            }
            "--layout" => {
                job.layout = match value("--layout").as_str() {
                    "flat" => Layout::Flat,
                    "mirror" => Layout::Mirror,
                    other => usage(&format!("unknown layout: {other}")),
                }
            }
            "--lang" => {
                job.lang = match value("--lang").as_str() {
                    l @ ("zh" | "en") => l.to_string(),
                    other => usage(&format!("unknown language: {other}")),
                }
            }
            "--algo" => {
                job.algo = match value("--algo").as_str() {
                    "xxh64" => Algo::Xxh64,
                    "xxh3" => Algo::Xxh3,
                    "md5" => Algo::Md5,
                    "sha1" => Algo::Sha1,
                    other => usage(&format!("unknown checksum: {other}")),
                }
            }
            s if s.starts_with("--") => usage(&format!("unknown option: {s}")),
            _ => pos.push(PathBuf::from(a)),
        }
    }
    if pos.len() < 2 {
        usage("a card and at least one destination are needed");
    }
    job.source = pos.remove(0);
    job.destinations = pos;

    if skip_dups {
        let inv = scan(&job.source).unwrap_or_else(|e| usage(&e));
        if let Some(d) = check_duplicates(&job, &inv, &job.destinations[0]) {
            eprintln!("already copied: {} item(s) in {}", d.items.len(), d.folder_name);
            job.skip_items = d.items;
            job.skip_files = d.other_files;
            job.append_to = Some(d.folder_name);
        }
    }

    let res = run(&job, &cancel, &mut |e| {
        if events {
            println!("{}", serde_json::to_string(&e).unwrap_or_default());
        }
        match e {
            Event::Log { level, message } => eprintln!("[{level}] {message}"),
            Event::FileResult { result, .. } if !result.ok => eprintln!("  ERROR {}", result.rel),
            _ => {}
        }
    });
    match res {
        Ok(s) => {
            if json {
                print_json(&s);
            } else if !events {
                for r in &s.reports {
                    println!("report: {}", r.display());
                }
            }
            if !s.success() {
                exit(1);
            }
        }
        Err(e) => {
            eprintln!("{e}");
            exit(2);
        }
    }
}

fn stills(args: &[String], cancel: &AtomicBool) -> ! {
    let mut pos: Vec<PathBuf> = vec![];
    let (mut at_s, mut format, mut lut, mut items) = (0.0, StillFormat::Jpg, None, None);
    let (mut json, mut events) = (false, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = |name: &str| it.next().cloned().unwrap_or_else(|| usage(&format!("{name} needs a value")));
        match a.as_str() {
            "--at" => at_s = value("--at").parse::<f64>().ok().filter(|s| *s >= 0.0).unwrap_or_else(|| usage("--at needs a number of seconds")),
            "--format" => {
                format = match value("--format").as_str() {
                    "jpg" | "jpeg" => StillFormat::Jpg,
                    "tif" | "tiff" => StillFormat::Tiff,
                    other => usage(&format!("unknown still format: {other}")),
                }
            }
            "--lut" => lut = Some(PathBuf::from(value("--lut"))),
            "--items" => items = Some(value("--items").split(',').map(str::to_string).filter(|s| !s.is_empty()).collect::<Vec<_>>()),
            "--json" => json = true,
            "--events" => events = true,
            s if s.starts_with("--") => usage(&format!("unknown option: {s}")),
            _ => pos.push(PathBuf::from(a)),
        }
    }
    let [source, out_dir] = <[PathBuf; 2]>::try_from(pos).unwrap_or_else(|_| usage("--stills needs a card and an output folder"));
    let tools = still::Tools::find().unwrap_or_else(|| usage("ffmpeg and ffprobe not found"));
    let inv = scan(&source).unwrap_or_else(|e| usage(&e));
    let items = items.unwrap_or_else(|| inv.items.iter().filter(|i| i.stills).map(|i| i.id.clone()).collect());
    let job = StillJob { source, items, at_s, format, lut, out_dir };
    match still::export(&job, &inv, &tools, cancel, &mut |e| {
        if events {
            println!("{}", serde_json::to_string(&e).unwrap_or_default());
        }
        if let StillEvent::StillDone { result, .. } = &e {
            match (&result.path, &result.error) {
                (Some(p), _) => eprintln!("  {}  ->  {p}", result.name),
                (_, Some(err)) => eprintln!("  {}  ERROR {err}", result.name),
                _ => {}
            }
        }
    }) {
        Ok(s) => {
            if json {
                print_json(&s);
            }
            eprintln!("stills: {} done, {} failed, {:.1} s", s.done, s.failed, s.seconds);
            exit(if s.failed == 0 && !s.cancelled { 0 } else { 1 })
        }
        Err(e) => {
            eprintln!("{e}");
            exit(2)
        }
    }
}
