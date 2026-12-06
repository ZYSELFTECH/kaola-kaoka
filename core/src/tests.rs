//! End-to-end tests of the copy engine on generated cards.
//! The first six scenarios come from Bandua and keep its failure cases.

use super::*;
use crate::plan::tests::{fx5_card, mixed_card, tmp};
use walkdir::WalkDir;

/// Card without an index: one RED file (size not aligned), a metadata file, an empty text file.
fn card(root: &Path) -> PathBuf {
    let src = root.join("A001_RED");
    let clip = src.join("A001_C001_1106AB.RDM/A001_C001_1106AB_001.R3D");
    fs::create_dir_all(clip.parent().unwrap()).unwrap();
    fs::write(&clip, (0..3_000_123u32).map(|i| (i % 251) as u8).collect::<Vec<_>>()).unwrap();
    fs::write(src.join("A001_C001_1106AB.RDM/A001_C001_1106AB.RTN"), b"meta").unwrap();
    fs::write(src.join("notes.txt"), b"").unwrap();
    src
}

fn dests(root: &Path, n: usize) -> Vec<PathBuf> {
    (0..n)
        .map(|i| {
            let d = root.join(format!("dest{i}"));
            fs::create_dir_all(&d).unwrap();
            d
        })
        .collect()
}

fn leftovers(dir: &Path) -> Vec<String> {
    WalkDir::new(dir)
        .into_iter()
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(PART_SUFFIX) || n.ends_with(BAD_SUFFIX))
        .collect()
}

/// Every file reported as copied is byte-identical to the card file.
fn assert_copies_match(s: &Summary) {
    for d in &s.dest_dirs {
        for f in s.files.iter().filter(|f| f.ok) {
            assert_eq!(fs::read(d.join(&f.dest)).unwrap(), fs::read(s.job.source.join(&f.rel)).unwrap(), "{}", f.dest);
        }
        assert!(leftovers(d).is_empty(), "{:?}", leftovers(d));
    }
}

fn quiet() -> impl FnMut(Event) {
    |_| {}
}

// ------------------------------------------------------------------ scenarios kept from Bandua

#[test]
fn full_mode_two_destinations() {
    let root = tmp("full2");
    let src = card(&root);
    let mut job = Job::new(&src, dests(&root, 2));
    job.verify = Verify::Full;
    job.source_reread = true;
    let mut work = 0;
    let mut done = 0;
    let s = run(&job, &AtomicBool::new(false), &mut |e| match e {
        Event::Started { work_bytes, total_bytes, .. } => {
            assert_eq!(work_bytes, total_bytes * 4); // copy + 2 read-backs + second card read
            work = work_bytes;
        }
        Event::Progress { done: d, .. } => done = d,
        _ => {}
    })
    .unwrap();
    assert!(s.success(), "{:?}", s.files.iter().filter(|f| !f.ok).collect::<Vec<_>>());
    assert_eq!(done, work);
    assert_eq!(s.level, Level::Full);
    assert_copies_match(&s);
    for d in &s.dest_dirs {
        let (n, errs) = verify_folder(d, &AtomicBool::new(false)).unwrap();
        assert_eq!((n, errs.len()), (3, 0));
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn fast_mode_reads_the_card_once() {
    let root = tmp("fast");
    let src = card(&root);
    let job = Job::new(&src, dests(&root, 1));
    let s = run(&job, &AtomicBool::new(false), &mut |e| {
        if let Event::Started { work_bytes, total_bytes, .. } = e {
            assert_eq!(work_bytes, total_bytes);
        }
    })
    .unwrap();
    assert!(s.success());
    assert_eq!(s.level, Level::Fast);
    assert!(!s.uncached);
    assert_copies_match(&s);
    let _ = fs::remove_dir_all(&root);
}

/// The reader returns different data on the second read (same size, same date).
#[test]
fn unstable_reader_is_detected() {
    fn flip(p: &Path) {
        if p.extension().is_some_and(|e| e == "R3D") {
            let mt = filetime::FileTime::from_last_modification_time(&fs::metadata(p).unwrap());
            let mut data = fs::read(p).unwrap();
            data[1_234_567] ^= 0x01;
            fs::write(p, data).unwrap();
            filetime::set_file_mtime(p, mt).unwrap();
        }
    }
    let root = tmp("unstable");
    let src = card(&root);
    let mut job = Job::new(&src, dests(&root, 1));
    job.verify = Verify::Full;
    job.source_reread = true;
    BEFORE_REREAD.with(|c| c.set(Some(flip)));
    let s = run(&job, &AtomicBool::new(false), &mut quiet()).unwrap();
    BEFORE_REREAD.with(|c| c.set(None));
    assert!(!s.success());
    let bad: Vec<_> = s.files.iter().filter(|f| !f.ok).collect();
    assert_eq!(bad.len(), 1);
    assert_eq!(bad[0].error.as_deref(), Some(tr("zh", "err_src_unstable")));
    // the doubtful copy is marked, never presented as good
    assert_eq!(leftovers(&s.dest_dirs[0]).len(), 1);
    assert!(!s.dest_dirs[0].join(&bad[0].dest).exists());
    let _ = fs::remove_dir_all(&root);
}

/// The camera (or someone) writes to the card during the copy, in both modes.
#[test]
fn source_changes_are_detected() {
    for verify in [Verify::Fast, Verify::Full] {
        let root = tmp(&format!("changes-{verify:?}"));
        let src = card(&root);
        let src2 = src.clone();
        let mut job = Job::new(&src, dests(&root, 1));
        job.verify = verify;
        let s = run(&job, &AtomicBool::new(false), &mut |e| {
            if let Event::File { index: 0, .. } = e {
                // a file not copied yet grows, a new file appears
                fs::write(src2.join("notes.txt"), b"ajout").unwrap();
                fs::write(src2.join("A001_C002_1106XY.RDM.txt"), b"nouveau").unwrap();
            }
        })
        .unwrap();
        assert!(!s.success() && !s.ok);
        let bad: Vec<_> = s.files.iter().filter(|f| !f.ok).map(|f| f.rel.as_str()).collect();
        assert_eq!(bad, vec!["notes.txt"]);
        assert_eq!(s.source_changes.len(), 1, "{:?}", s.source_changes);
        assert!(s.source_changes[0].contains("A001_C002_1106XY.RDM.txt"));
        assert!(leftovers(&s.dest_dirs[0]).is_empty());
        let _ = fs::remove_dir_all(&root);
    }
}

/// A card file changed after it was copied successfully.
#[test]
fn change_after_copy_is_detected() {
    let root = tmp("after");
    let src = card(&root);
    let src2 = src.clone();
    let s = run(&Job::new(&src, dests(&root, 1)), &AtomicBool::new(false), &mut |e| {
        if let Event::FileResult { index: 0, result } = e {
            fs::write(src2.join(&result.rel), b"ecrase").unwrap();
        }
    })
    .unwrap();
    assert_eq!(s.files_failed, 0);
    assert!(!s.success());
    assert_eq!(s.source_changes.len(), 1);
    let _ = fs::remove_dir_all(&root);
}

/// Re-verification after a fast copy: damaged file, removed file, added file.
#[test]
fn reverify_finds_damage_after_fast_copy() {
    let root = tmp("reverify");
    let src = card(&root);
    let s = run(&Job::new(&src, dests(&root, 1)), &AtomicBool::new(false), &mut quiet()).unwrap();
    assert!(s.success());
    let dir = &s.dest_dirs[0];
    let ok = reverify_folder(dir, "zh", &AtomicBool::new(false), &mut quiet()).unwrap();
    assert!(ok.ok && ok.extra.is_empty(), "{:?}", ok.extra);
    assert_eq!((ok.checked, ok.files_ok), (3, 3));
    // the record now says the copy was read back
    assert!(history::load(dir).unwrap().sessions.iter().all(|x| x.verified_at.is_some()));

    let r3d = dir.join("A001_C001_1106AB_001.R3D");
    let mut data = fs::read(&r3d).unwrap();
    data[10] ^= 0xff;
    fs::write(&r3d, data).unwrap();
    fs::remove_file(dir.join("其他/notes.txt")).unwrap();
    fs::write(dir.join("ajout.txt"), b"x").unwrap();
    fs::write(dir.join("视频外.mov"), b"x").unwrap();
    let bad = reverify_folder(dir, "zh", &AtomicBool::new(false), &mut quiet()).unwrap();
    assert!(!bad.ok);
    assert_eq!((bad.files_ok, bad.missing, bad.mismatched), (1, 1, 1));
    // files nobody listed are reported, whatever their type
    assert_eq!(bad.extra, vec!["ajout.txt".to_string(), "视频外.mov".to_string()]);
    assert_eq!(bad.reports.len(), 1);
    assert!(bad.reports.iter().all(|p| p.exists()));
    let _ = fs::remove_dir_all(&root);
}

// ------------------------------------------------------------------ 考拉考卡

#[test]
fn fast_mode_catches_a_short_copy() {
    fn truncate(p: &Path) {
        if p.to_string_lossy().contains(".R3D") {
            let f = OpenOptions::new().write(true).open(p).unwrap();
            f.set_len(1000).unwrap();
        }
    }
    let root = tmp("short");
    let src = card(&root);
    AFTER_WRITE.with(|c| c.set(Some(truncate)));
    let s = run(&Job::new(&src, dests(&root, 1)), &AtomicBool::new(false), &mut quiet()).unwrap();
    AFTER_WRITE.with(|c| c.set(None));
    assert!(!s.success());
    let bad: Vec<_> = s.files.iter().filter(|f| !f.ok).collect();
    assert_eq!(bad.len(), 1);
    assert!(bad[0].error.as_deref().unwrap().contains("1000"), "{:?}", bad[0].error);
    assert!(!s.dest_dirs[0].join(&bad[0].dest).exists());
    assert_eq!(leftovers(&s.dest_dirs[0]).len(), 1);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn fx5_card_end_to_end() {
    let root = tmp("fx5e2e");
    let src = fx5_card(&root, "A001TEST", 4);
    let mut job = Job::new(&src, dests(&root, 1));
    job.project = "测试项目".into();
    let s = run(&job, &AtomicBool::new(false), &mut quiet()).unwrap();
    assert!(s.success(), "{:?}", s.files.iter().filter(|f| !f.ok).collect::<Vec<_>>());
    assert!(s.folder_name.ends_with("_测试项目_A001TEST"), "{}", s.folder_name);
    assert_eq!(s.card_model.as_deref(), Some("FX5"));
    assert_eq!(s.items.len(), 4);
    assert!(s.items.iter().all(|i| i.ok && i.copied && !i.skipped));
    assert_copies_match(&s);
    let dir = &s.dest_dirs[0];
    let list = |d: &Path| -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    };
    // footage alone at the top, everything else in _附属文件
    let top = list(dir);
    assert_eq!(top.len(), 4 + 1, "{top:?}");
    assert!(top.iter().all(|n| n.ends_with(".mxf") || n == "_附属文件"), "{top:?}");
    let aux = dir.join("_附属文件");
    let names = list(&aux);
    assert_eq!(names.len(), 4 + 3, "{names:?}"); // sidecars, MHL, report, record
    assert!(names.contains(&history::RECORD_FILE.to_string()));
    assert!(names.contains(&format!("{}.mhl", s.folder_name)));
    assert!(names.contains(&format!("{}_报告.html", s.folder_name)));
    assert!(names.contains(&"A001C001_261122ABM01.xml".to_string()));
    assert!(!names.iter().any(|n| n.contains("Thmbnl") || n.contains("MEDIAPRO") || n == "PRIVATE"));
    // MHL paths are relative to the list itself
    let mhl = fs::read_to_string(aux.join(format!("{}.mhl", s.folder_name))).unwrap();
    assert!(mhl.contains("<file>../A001C001_261122AB.mxf</file>"), "{mhl}");
    assert!(mhl.contains("<file>../_附属文件/A001C001_261122ABM01.xml</file>"), "{mhl}");
    let rec = history::load(dir).unwrap();
    assert_eq!(rec.sessions.len(), 1);
    assert_eq!(rec.sessions[0].files.len(), 8);
    let html = fs::read_to_string(aux.join(format!("{}_报告.html", s.folder_name))).unwrap();
    assert!(html.contains("A001C001_261122AB") && html.contains("data:image/jpeg;base64,"));
    // re-verification finds the list in _附属文件, flags nothing extra, writes its report there too
    let r = reverify_folder(dir, "zh", &AtomicBool::new(false), &mut quiet()).unwrap();
    assert!(r.ok && r.files_ok == 8 && r.extra.is_empty(), "{:?} {:?}", r.errors, r.extra);
    assert!(r.reports[0].starts_with(&aux));
    assert_eq!(list(dir), top);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn folder_name_template() {
    let root = tmp("naming");
    let src = fx5_card(&root, "A001TEST", 1);
    let mut job = Job::new(&src, dests(&root, 1));
    job.folder_template = "{短日期}_{机型}_{项目}_{卷号}".into();
    let s = run(&job, &AtomicBool::new(false), &mut quiet()).unwrap();
    assert!(s.success());
    let want = format!("{}_FX5_A001", s.started.format("%y%m%d"));
    assert_eq!(s.folder_name, want);
    assert_eq!(s.dest_dirs[0].file_name().unwrap().to_string_lossy(), want);
    assert!(s.dest_dirs[0].join("_附属文件").join(format!("{want}.mhl")).is_file());
    // same name again: a new folder "_2", and the summary says so (the app re-verifies by this name)
    let s2 = run(&job, &AtomicBool::new(false), &mut quiet()).unwrap();
    assert_eq!(s2.folder_name, format!("{want}_2"));
    assert_eq!(s2.dest_dirs[0].file_name().unwrap().to_string_lossy(), s2.folder_name);
    assert!(s2.dest_dirs[0].join("_附属文件").join(format!("{want}_2.mhl")).is_file());
    let _ = fs::remove_dir_all(&root);
}

/// Copies made before _附属文件 existed (record, list and sidecars at the top) still work:
/// duplicates are found, re-verification reads them, adding to them keeps everything checkable.
#[test]
fn copies_in_the_old_layout_still_work() {
    let root = tmp("oldlayout");
    let src = fx5_card(&root, "A001OLD", 3);
    let dest = dests(&root, 1);
    let away = root.join("away");
    fs::create_dir_all(&away).unwrap();
    let last = "A001C003_261122AB";
    fs::rename(src.join(format!("A001OLD_CINE/Clip/{last}")), away.join(last)).unwrap();
    let s1 = run(&Job::new(&src, dest.clone()), &AtomicBool::new(false), &mut quiet()).unwrap();
    let dir = s1.dest_dirs[0].clone();
    // turn it into an old-layout copy: everything at the top, list paths without "../"
    let aux = dir.join("_附属文件");
    for e in fs::read_dir(&aux).unwrap().flatten() {
        fs::rename(e.path(), dir.join(e.file_name())).unwrap();
    }
    fs::remove_dir(&aux).unwrap();
    let mhl_path = dir.join(format!("{}.mhl", s1.folder_name));
    let mhl = fs::read_to_string(&mhl_path).unwrap().replace("../_附属文件/", "").replace("../", "");
    fs::write(&mhl_path, mhl).unwrap();
    let mut rec = history::load(&dir).unwrap();
    rec.sessions[0].files.iter_mut().for_each(|f| f.dest = f.dest.replace("_附属文件/", ""));
    fs::write(dir.join(history::RECORD_FILE), serde_json::to_vec(&rec).unwrap()).unwrap();
    assert!(history::record_path(&dir).unwrap().parent() == Some(dir.as_path()));
    let r = reverify_folder(&dir, "zh", &AtomicBool::new(false), &mut quiet()).unwrap();
    assert!(r.ok && r.files_ok == 4 && r.extra.is_empty(), "{:?} {:?}", r.errors, r.extra);

    // a new clip on the card: the old copy is found, and the new clip is added to it
    fs::rename(away.join(last), src.join(format!("A001OLD_CINE/Clip/{last}"))).unwrap();
    let job = Job::new(&src, dest.clone());
    let dup = check_duplicates(&job, &scan(&src).unwrap(), &dest[0]).unwrap();
    assert_eq!((dup.items.len(), dup.fresh_items.len()), (2, 1));
    let mut add = job.clone();
    add.skip_items = dup.items.clone();
    add.append_to = Some(dup.folder_name.clone());
    let s2 = run(&add, &AtomicBool::new(false), &mut quiet()).unwrap();
    assert!(s2.success(), "{:?}", s2.files.iter().filter(|f| !f.ok).collect::<Vec<_>>());
    // the record stays where it was; the new list and report go to _附属文件
    assert!(dir.join(history::RECORD_FILE).is_file() && !aux.join(history::RECORD_FILE).exists());
    assert_eq!(history::load(&dir).unwrap().sessions.len(), 2);
    assert!(aux.join(format!("{}_第2次.mhl", s1.folder_name)).is_file());
    assert!(aux.join(format!("{last}M01.xml")).is_file());
    let r = reverify_folder(&dir, "zh", &AtomicBool::new(false), &mut quiet()).unwrap();
    assert!(r.ok && r.files_ok == 6 && r.extra.is_empty(), "{:?} {:?}", r.errors, r.extra);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn duplicates_skip_append_or_copy_again() {
    let root = tmp("dups");
    let src = fx5_card(&root, "A001DUP", 5);
    let dest = dests(&root, 1);
    // first copy: clips 4 and 5 are not on the card yet (moved away, dates kept)
    let away = root.join("away");
    fs::create_dir_all(&away).unwrap();
    for i in [4, 5] {
        let name = format!("A001C{i:03}_261122AB");
        fs::rename(src.join(format!("A001DUP_CINE/Clip/{name}")), away.join(&name)).unwrap();
    }
    let s1 = run(&Job::new(&src, dest.clone()), &AtomicBool::new(false), &mut quiet()).unwrap();
    // the camera index lists 5 clips, only 3 were on the card: the copy is not a success
    assert_eq!(s1.missing.len(), 2, "{:?}", s1.missing);
    assert!(!s1.success());
    assert_eq!(s1.files_ok, 6);
    let first_dir = s1.dest_dirs[0].clone();
    let old_file = first_dir.join("A001C001_261122AB.mxf");
    let old_mtime = fs::metadata(&old_file).unwrap().modified().unwrap();

    // the new clips are back on the card
    for i in [4, 5] {
        let name = format!("A001C{i:03}_261122AB");
        fs::rename(away.join(&name), src.join(format!("A001DUP_CINE/Clip/{name}"))).unwrap();
    }
    let inv = scan(&src).unwrap();
    let job = Job::new(&src, dest.clone());
    let dup = check_duplicates(&job, &inv, &dest[0]).unwrap();
    assert_eq!(dup.items.len(), 3);
    assert_eq!(dup.fresh_items.len(), 2);
    assert_eq!(dup.folder, first_dir);

    // "跳过重复的": only the new clips, into the same folder
    let mut add = job.clone();
    add.skip_items = dup.items.clone();
    add.append_to = Some(dup.folder_name.clone());
    let s2 = run(&add, &AtomicBool::new(false), &mut quiet()).unwrap();
    assert!(s2.success(), "{:?} {:?}", s2.missing, s2.source_changes);
    assert_eq!(s2.files_ok, 4);
    assert_eq!(s2.session, 2);
    assert_eq!(s2.dest_dirs[0], first_dir);
    assert_eq!(s2.items.iter().filter(|i| i.skipped).count(), 3);
    assert_eq!(fs::metadata(&old_file).unwrap().modified().unwrap(), old_mtime);
    assert!(first_dir.join("_附属文件").join(format!("{}_第2次.mhl", s2.folder_name)).exists());
    assert!(first_dir.join("_附属文件").join(format!("{}_报告_第2次.html", s2.folder_name)).exists());
    assert!(!fs::read_dir(&first_dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains("_2.")));
    assert_eq!(history::load(&first_dir).unwrap().sessions.len(), 2);
    // both lists together cover the whole folder
    let (n, errs) = verify_folder(&first_dir, &AtomicBool::new(false)).unwrap();
    assert_eq!((n, errs.len()), (10, 0));

    // now everything is a duplicate
    let dup = check_duplicates(&job, &scan(&src).unwrap(), &dest[0]).unwrap();
    assert_eq!((dup.items.len(), dup.fresh_items.len()), (5, 0));
    // skipping everything writes nothing at all
    let mut none = job.clone();
    none.skip_items = dup.items.clone();
    none.append_to = Some(dup.folder_name.clone());
    let aux_files = || fs::read_dir(first_dir.join("_附属文件")).unwrap().flatten().map(|e| e.file_name()).collect::<Vec<_>>();
    let before: Vec<_> = fs::read_dir(&first_dir).unwrap().flatten().map(|e| e.file_name()).collect();
    let before_aux = aux_files();
    let s = run(&none, &AtomicBool::new(false), &mut quiet()).unwrap();
    assert_eq!((s.total_files, s.files_ok), (0, 0));
    assert!(s.reports.is_empty());
    assert_eq!(fs::read_dir(&first_dir).unwrap().flatten().map(|e| e.file_name()).collect::<Vec<_>>(), before);
    assert_eq!(aux_files(), before_aux);
    // "全部重新拷": a new folder next to the first one
    let s3 = run(&job, &AtomicBool::new(false), &mut quiet()).unwrap();
    assert!(s3.success());
    assert_ne!(s3.dest_dirs[0], first_dir);
    assert!(s3.dest_dirs[0].file_name().unwrap().to_string_lossy().ends_with("_2"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn mixed_card_is_split_and_filtered() {
    let root = tmp("mixede2e");
    let src = mixed_card(&root);
    let s = run(&Job::new(&src, dests(&root, 1)), &AtomicBool::new(false), &mut quiet()).unwrap();
    assert!(s.success(), "{:?}", s.files.iter().filter(|f| !f.ok).collect::<Vec<_>>());
    let dir = &s.dest_dirs[0];
    for p in ["视频/C0001.MP4", "_附属文件/C0001M01.XML", "照片/DSC00001.ARW", "照片/DSC00004.JPG", "其他/PRIVATE/M4ROOT/SUB/C0001S03.MP4"] {
        assert!(dir.join(p).is_file(), "{p}");
    }
    assert_copies_match(&s);

    let mut only_photos = Job::new(&src, dests(&root, 1));
    only_photos.filter = Filter::Photo;
    only_photos.destinations = vec![root.join("photos")];
    fs::create_dir_all(root.join("photos")).unwrap();
    let s = run(&only_photos, &AtomicBool::new(false), &mut quiet()).unwrap();
    assert!(s.success());
    assert_eq!(s.files_ok, 6);
    assert!(s.files.iter().all(|f| !f.dest.contains('/')));

    let mut en = Job::new(&src, vec![root.join("en")]);
    fs::create_dir_all(root.join("en")).unwrap();
    en.lang = "en".into();
    let s = run(&en, &AtomicBool::new(false), &mut quiet()).unwrap();
    assert!(s.dest_dirs[0].join("Video/C0001.MP4").is_file());
    assert!(s.dest_dirs[0].join("_Extras").join(format!("{}_report.html", s.folder_name)).is_file());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn picked_clips_only() {
    let root = tmp("picked");
    let src = mixed_card(&root);
    let inv = scan(&src).unwrap();
    let id = |name: &str| inv.items.iter().find(|i| i.name == name).unwrap().id.clone();
    let mut job = Job::new(&src, dests(&root, 1));
    job.only_items = Some(vec![id("C0002"), id("DSC00001")]);
    let s = run(&job, &AtomicBool::new(false), &mut quiet()).unwrap();
    // only the ticked clips, no "other" files, and the clips left out are not reported missing
    assert!(s.success(), "{:?} {:?}", s.missing, s.files);
    let mut got: Vec<&str> = s.files.iter().map(|f| f.dest.as_str()).collect();
    got.sort();
    assert_eq!(got, vec!["_附属文件/C0002M01.XML", "照片/DSC00001.ARW", "照片/DSC00001.JPG", "视频/C0002.MP4"]);
    assert_eq!(s.items.len(), 2);
    assert_copies_match(&s);

    // copying the whole card next: the two clips are duplicates, the rest is new
    let all = Job::new(&src, job.destinations.clone());
    let dup = check_duplicates(&all, &inv, &job.destinations[0]).unwrap();
    assert_eq!(dup.items.len(), 2);
    assert_eq!(dup.fresh_items.len(), inv.items.len() - 2);

    // after a whole-card copy, ticking a few clips ignores the "other" files already there
    let s = run(&all, &AtomicBool::new(false), &mut quiet()).unwrap();
    assert!(s.success());
    let dup = check_duplicates(&job, &inv, &job.destinations[0]).unwrap();
    assert_eq!(dup.items.len(), 2);
    assert!(dup.other_files.is_empty(), "{:?}", dup.other_files);
    assert!(!check_duplicates(&all, &inv, &job.destinations[0]).unwrap().other_files.is_empty());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn retry_copies_only_the_failed_clip() {
    let root = tmp("retry");
    let src = fx5_card(&root, "A001RTY", 3);
    let dest = dests(&root, 1);
    let s1 = run(&Job::new(&src, dest.clone()), &AtomicBool::new(false), &mut quiet()).unwrap();
    let dir = s1.dest_dirs[0].clone();
    // pretend clip 2 failed: its files are not in the folder
    let id = s1.items[1].id.clone();
    for f in s1.files.iter().filter(|f| f.item == Some(1)) {
        fs::remove_file(dir.join(&f.dest)).unwrap();
    }
    let mut retry = Job::new(&src, dest);
    retry.only_items = Some(vec![id]);
    retry.append_to = Some(s1.folder_name.clone());
    let s2 = run(&retry, &AtomicBool::new(false), &mut quiet()).unwrap();
    assert!(s2.success(), "{:?}", s2.files);
    assert_eq!(s2.files_ok, 2);
    assert_eq!(s2.items.len(), 1);
    assert!(dir.join("A001C002_261122AB.mxf").is_file());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cancelling_leaves_no_partial_file() {
    let root = tmp("cancel");
    let src = fx5_card(&root, "A001CXL", 4);
    let flag = AtomicBool::new(false);
    let s = run(&Job::new(&src, dests(&root, 1)), &flag, &mut |e| {
        if let Event::FileResult { index: 2, .. } = e {
            flag.store(true, Ordering::Relaxed);
        }
    })
    .unwrap();
    assert!(s.cancelled && !s.success());
    assert_eq!(s.files_ok, 3);
    assert!(leftovers(&s.dest_dirs[0]).is_empty());
    let _ = fs::remove_dir_all(&root);
}

/// A card with one clip of several read blocks (40 MB) and a small one.
fn big_clip_card(root: &Path) -> PathBuf {
    let card = root.join("BIGCARD");
    let dir = card.join("DCIM/100MSDCF");
    fs::create_dir_all(&dir).unwrap();
    let big: Vec<u8> = (0..40u32 * 1024 * 1024).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
    fs::write(dir.join("C0001.MP4"), &big).unwrap();
    fs::write(dir.join("C0002.MP4"), vec![7u8; 1024 * 1024]).unwrap();
    card
}

#[test]
fn write_failure_mid_file_stops_the_reader() {
    // reading and writing run side by side: a write error part-way must stop the reader thread
    // (no hang), fail only that clip and leave no half-written file
    let root = tmp("writefail");
    let src = big_clip_card(&root);
    FAIL_WRITE_AT.with(|c| c.set(Some(16 * 1024 * 1024)));
    let s = run(&Job::new(&src, dests(&root, 1)), &AtomicBool::new(false), &mut quiet()).unwrap();
    FAIL_WRITE_AT.with(|c| c.set(None));
    let ok = |name: &str| s.files.iter().find(|f| f.rel.ends_with(name)).map(|f| f.ok);
    assert_eq!(ok("C0001.MP4"), Some(false));
    assert_eq!(ok("C0002.MP4"), Some(true));
    assert!(!s.success());
    assert!(leftovers(&s.dest_dirs[0]).is_empty(), "{:?}", leftovers(&s.dest_dirs[0]));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cancel_mid_file_and_big_files_copy_exactly() {
    let root = tmp("midcancel");
    let src = big_clip_card(&root);
    // a whole copy first: several blocks in flight, the copy is byte for byte the card file
    let s = run(&Job::new(&src, dests(&root, 2)), &AtomicBool::new(false), &mut quiet()).unwrap();
    assert!(s.success());
    assert_copies_match(&s);
    // then a copy cancelled half-way through the 40 MB clip
    let dest = vec![root.join("cancelled")];
    fs::create_dir_all(&dest[0]).unwrap();
    CANCEL_WRITE_AT.with(|c| c.set(Some(16 * 1024 * 1024)));
    let s = run(&Job::new(&src, dest), &AtomicBool::new(false), &mut quiet()).unwrap();
    CANCEL_WRITE_AT.with(|c| c.set(None));
    assert!(s.cancelled && !s.success());
    assert!(leftovers(&s.dest_dirs[0]).is_empty());
    assert!(WalkDir::new(&s.dest_dirs[0]).into_iter().flatten().all(|e| !e.file_name().to_string_lossy().ends_with("C0001.MP4")));
    let _ = fs::remove_dir_all(&root);
}

// ------------------------------------------------------------------ what to copy: footage only / extras / whole card

/// A WAV file of `secs` seconds (48 kHz, 16-bit stereo) with a Broadcast Wave "bext" chunk of odd
/// length before "fmt ", as recorders write them.
fn wav(secs: u32) -> Vec<u8> {
    let byte_rate = 48_000u32 * 4;
    let data_len = byte_rate * secs;
    let bext = vec![b'b'; 603];
    let mut v = vec![];
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&(4 + 8 + 604 + 8 + 16 + 8 + data_len).to_le_bytes());
    v.extend_from_slice(b"WAVE");
    v.extend_from_slice(b"bext");
    v.extend_from_slice(&(bext.len() as u32).to_le_bytes());
    v.extend_from_slice(&bext);
    v.push(0); // pad byte of the odd-length chunk
    v.extend_from_slice(b"fmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes()); // PCM
    v.extend_from_slice(&2u16.to_le_bytes()); // channels
    v.extend_from_slice(&48_000u32.to_le_bytes());
    v.extend_from_slice(&byte_rate.to_le_bytes());
    v.extend_from_slice(&4u16.to_le_bytes());
    v.extend_from_slice(&16u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&data_len.to_le_bytes());
    v.extend((0..data_len).map(|i| (i % 253) as u8));
    v
}

/// FX5 card with what cameras and users leave next to the footage: LUTs loaded into the camera,
/// an empty X-OCN index, and a sound recording.
fn fx5_card_with_extras(root: &Path, label: &str) -> PathBuf {
    let src = fx5_card(root, label, 3);
    let put = |rel: &str, data: &[u8]| {
        let p = src.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, data).unwrap();
    };
    put("SONY/PRO/LUT/Look.cube", b"LUT_3D_SIZE 2\n");
    put("M4ROOT/GENERAL/LUT/SL3SG3Ctos709.cube", b"LUT_3D_SIZE 2\n");
    put("CINEROOT/MEDIAPRO.xml", b"<MediaProfile><Properties/></MediaProfile>");
    put("REC/ZOOM0001.WAV", &wav(1));
    src
}

#[test]
fn footage_only_leaves_sidecars_and_other_files() {
    let root = tmp("footageonly");
    let src = fx5_card_with_extras(&root, "A001FOOT");
    let inv = scan(&src).unwrap();
    let rec = inv.items.iter().find(|i| i.kind == ItemKind::Audio).expect("the WAV is a sound recording");
    assert_eq!((rec.name.as_str(), rec.ext.as_str()), ("ZOOM0001", "WAV"));
    assert!((rec.duration_s.unwrap() - 1.0).abs() < 1e-6, "{:?}", rec.duration_s);

    let mut job = Job::new(&src, dests(&root, 1));
    job.extras = false;
    let mut planned = vec![];
    let s = run(&job, &AtomicBool::new(false), &mut |e| {
        if let Event::Started { items, .. } = e {
            planned = items;
        }
    })
    .unwrap();
    assert!(s.success(), "{:?} {:?}", s.files.iter().filter(|f| !f.ok).collect::<Vec<_>>(), s.missing);
    // the interface is told each clip's own file count: one (no sidecar), so it can mark it done
    assert_eq!(planned.len(), 4);
    assert!(planned.iter().all(|p| p.files == 1), "{planned:?}");
    assert_copies_match(&s);
    let dir = &s.dest_dirs[0];
    let mut copied: Vec<String> = WalkDir::new(dir)
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_file())
        .map(|e| e.path().strip_prefix(dir).unwrap().to_string_lossy().into_owned())
        .collect();
    copied.sort();
    // footage by kind, the copy's own lists and record; no sidecar, no "other"
    let rec_file = format!("_附属文件/{}", history::RECORD_FILE);
    let mhl = format!("_附属文件/{}.mhl", s.folder_name);
    let report = format!("_附属文件/{}_报告.html", s.folder_name);
    let mut expected = vec![
        "视频/A001C001_261122AB.mxf".to_string(),
        "视频/A001C002_261122AB.mxf".into(),
        "视频/A001C003_261122AB.mxf".into(),
        "音频/ZOOM0001.WAV".into(),
        rec_file,
        mhl,
        report.clone(),
    ];
    expected.sort();
    assert_eq!(copied, expected);
    // what stayed on the card is listed in the summary and the report
    let mut left = s.left_out.clone();
    left.sort();
    assert_eq!(
        left,
        vec![
            "A001FOOT_CINE/Clip/A001C001_261122AB/A001C001_261122ABM01.xml",
            "A001FOOT_CINE/Clip/A001C002_261122AB/A001C002_261122ABM01.xml",
            "A001FOOT_CINE/Clip/A001C003_261122AB/A001C003_261122ABM01.xml",
            "CINEROOT/MEDIAPRO.xml",
            "M4ROOT/GENERAL/LUT/SL3SG3Ctos709.cube",
            "SONY/PRO/LUT/Look.cube",
        ]
    );
    let html = fs::read_to_string(dir.join(&report)).unwrap();
    assert!(html.contains("没有拷贝的附属和其他文件") && html.contains("SONY/PRO/LUT/Look.cube") && html.contains("音频 1 条"));
    // re-verification sees exactly the footage
    let r = reverify_folder(dir, "zh", &AtomicBool::new(false), &mut quiet()).unwrap();
    assert!(r.ok && r.files_ok == 4 && r.extra.is_empty(), "{:?} {:?}", r.errors, r.extra);

    // the same card again: every clip and the recording are already there, sidecars or not
    let dup = check_duplicates(&job, &inv, &job.destinations[0]).unwrap();
    assert_eq!((dup.items.len(), dup.fresh_items.len(), dup.other_files.len()), (4, 0, 0));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn extras_keep_sidecars_and_other_files() {
    let root = tmp("extras");
    let src = fx5_card_with_extras(&root, "A001EXT");
    let job = Job::new(&src, dests(&root, 1)); // extras on by default in the engine
    let s = run(&job, &AtomicBool::new(false), &mut quiet()).unwrap();
    assert!(s.success());
    assert!(s.left_out.is_empty(), "{:?}", s.left_out);
    assert_copies_match(&s);
    let dir = &s.dest_dirs[0];
    for p in [
        "视频/A001C001_261122AB.mxf",
        "音频/ZOOM0001.WAV",
        "_附属文件/A001C001_261122ABM01.xml",
        "其他/SONY/PRO/LUT/Look.cube",
        "其他/M4ROOT/GENERAL/LUT/SL3SG3Ctos709.cube",
        "其他/CINEROOT/MEDIAPRO.xml",
    ] {
        assert!(dir.join(p).is_file(), "{p}");
    }
    // camera bookkeeping is still left on the card
    assert!(!dir.join("其他/PRIVATE").exists() && !dir.join("其他/AVF_INFO").exists());
    // a later footage-only copy of the same card finds everything already there
    let mut only = job.clone();
    only.extras = false;
    let dup = check_duplicates(&only, &scan(&src).unwrap(), &job.destinations[0]).unwrap();
    assert_eq!((dup.items.len(), dup.fresh_items.len()), (4, 0));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn whole_card_backup_is_an_exact_copy() {
    let root = tmp("wholecard");
    let src = fx5_card_with_extras(&root, "A001WHOLE");
    fs::create_dir_all(src.join("A001WHOLE_CINE/General")).unwrap(); // empty folder written by the camera
    let mut job = Job::new(&src, dests(&root, 2));
    job.layout = Layout::Mirror;
    job.extras = false; // no effect on a whole-card backup
    job.verify = Verify::Full;
    let s = run(&job, &AtomicBool::new(false), &mut quiet()).unwrap();
    assert!(s.success(), "{:?}", s.files.iter().filter(|f| !f.ok).collect::<Vec<_>>());
    assert!(s.left_out.is_empty());
    assert_copies_match(&s);
    for dir in &s.dest_dirs {
        // every file and every folder of the card, at the same place
        for e in WalkDir::new(&src).min_depth(1).into_iter().flatten() {
            let rel = e.path().strip_prefix(&src).unwrap();
            let there = dir.join(rel);
            if e.file_type().is_dir() {
                assert!(there.is_dir(), "{}", rel.display());
            } else {
                assert_eq!(fs::read(&there).unwrap(), fs::read(e.path()).unwrap(), "{}", rel.display());
            }
        }
        assert!(dir.join("A001WHOLE_CINE/General").is_dir() && dir.join("A001WHOLE_CINE/Sub").is_dir());
        // nothing else at the top but the card's own folders and _附属文件
        let mut top: Vec<String> = fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        top.sort();
        assert_eq!(top, ["A001WHOLE_CINE", "AVF_INFO", "CINEROOT", "M4ROOT", "PRIVATE", "REC", "SONY", "_附属文件"]);
        let r = reverify_folder(dir, "zh", &AtomicBool::new(false), &mut quiet()).unwrap();
        assert!(r.ok && r.extra.is_empty(), "{:?} {:?}", r.errors, r.extra);
    }
    // a whole-card backup never adds to an earlier copy
    assert!(check_duplicates(&job, &scan(&src).unwrap(), &job.destinations[0]).is_none());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn whole_card_backup_failures_leave_no_partial_file() {
    let root = tmp("wholefail");
    let src = big_clip_card(&root);
    let mut job = Job::new(&src, dests(&root, 1));
    job.layout = Layout::Mirror;
    // a write error part-way through the big clip: that file fails, the rest is copied
    FAIL_WRITE_AT.with(|c| c.set(Some(16 * 1024 * 1024)));
    let s = run(&job, &AtomicBool::new(false), &mut quiet()).unwrap();
    FAIL_WRITE_AT.with(|c| c.set(None));
    assert!(!s.success());
    assert!(leftovers(&s.dest_dirs[0]).is_empty(), "{:?}", leftovers(&s.dest_dirs[0]));
    assert!(!s.dest_dirs[0].join("DCIM/100MSDCF/C0001.MP4").exists());
    assert!(s.dest_dirs[0].join("DCIM/100MSDCF/C0002.MP4").is_file());
    // cancelled half-way: no partial file either
    let dest = vec![root.join("cancelled")];
    fs::create_dir_all(&dest[0]).unwrap();
    let mut job = Job::new(&src, dest);
    job.layout = Layout::Mirror;
    CANCEL_WRITE_AT.with(|c| c.set(Some(16 * 1024 * 1024)));
    let s = run(&job, &AtomicBool::new(false), &mut quiet()).unwrap();
    CANCEL_WRITE_AT.with(|c| c.set(None));
    assert!(s.cancelled && !s.success());
    assert!(leftovers(&s.dest_dirs[0]).is_empty());
    assert!(!s.dest_dirs[0].join("DCIM/100MSDCF/C0001.MP4").exists());
    let _ = fs::remove_dir_all(&root);
}
