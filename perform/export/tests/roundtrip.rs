//! End to end on a temp core DB with generated WAVs (never the real library): USB export into a temp folder, read
//! back with rekordcrate / rekordbox-pdb / SQLite; incremental re-export; removal; foreign-library refusal; XML.
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use summit_core::keepout::Protected;
use summit_core::library::{self, Beatgrid, Cue};
use summit_core::Core;
use summit_export::{model, usb, verify, xml};

fn write_wav(path: &Path, secs: f64, freq: f64) {
    let sr = 44100u32;
    let n = (secs * sr as f64) as u32;
    let mut b = Vec::new();
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + n * 2).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    for v in [16u32.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec(), sr.to_le_bytes().to_vec(), (sr * 2).to_le_bytes().to_vec(), 2u16.to_le_bytes().to_vec(), 16u16.to_le_bytes().to_vec()] {
        b.extend_from_slice(&v);
    }
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(n * 2).to_le_bytes());
    for i in 0..n {
        let s = ((i as f64 / sr as f64 * freq * std::f64::consts::TAU).sin() * 12000.0) as i16;
        b.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b).unwrap();
}

struct Fx {
    _dir: tempfile::TempDir,
    core: Core,
    stick: std::path::PathBuf,
    a: i64,
    b: i64,
}

fn setup() -> Fx {
    let dir = tempfile::tempdir().unwrap();
    let music = dir.path().join("music");
    let stick = dir.path().join("STICK");
    std::fs::create_dir_all(&stick).unwrap();
    write_wav(&music.join("Artist A/Album X/One.wav"), 6.0, 440.0);
    write_wav(&music.join("Artist A/Album X/Two: Colon?.wav"), 7.0, 550.0);
    write_wav(&music.join("Artist B/Three.wav"), 8.0, 660.0);
    let core = Core::open(dir.path().join("data/core.db")).unwrap();
    core.scanner.options.lock().unwrap().min_duration_ms = 2_000;
    let folder = core.db.write(|c| library::add_watch_folder(c, music.to_str().unwrap())).unwrap();
    core.scanner.scan_folder(folder).unwrap();
    let (a, b) = core
        .db
        .write(|c| {
            let ids: Vec<i64> = c.prepare("SELECT id FROM tracks ORDER BY id")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
            for (i, &id) in ids.iter().enumerate() {
                let g = Beatgrid { id: 0, source: "user".into(), imported_from: None, analyzer_version: None, is_active: true, bpm: 120.0 + i as f64, first_beat_ms: 250.0, beats_per_bar: 4, markers: vec![], confidence: None, static_grid: None };
                library::put_grid(c, id, "user", &g)?;
                library::activate_grid(c, id, "user")?;
                library::set_cues(c, id, &[
                    Cue { id: 0, kind: "hot".into(), slot: Some(0), start_ms: 250.0, end_ms: None, name: Some("A".into()), color: Some("#28e214".into()), source: "user".into() },
                    Cue { id: 0, kind: "memory".into(), slot: None, start_ms: 2250.0, end_ms: Some(4250.0), name: None, color: None, source: "user".into() },
                ])?;
            }
            let f = library::create_playlist(c, "Gigs", "folder", None, None)?;
            let a = library::create_playlist(c, "Warmup", "playlist", Some(f), None)?;
            library::set_playlist_tracks(c, a, &ids[0..2])?;
            let b = library::create_playlist(c, "Peak", "playlist", None, None)?;
            library::set_playlist_tracks(c, b, &[ids[2], ids[0]])?;
            Ok((a, b))
        })
        .unwrap();
    Fx { _dir: dir, core, stick, a, b }
}

fn run(fx: &Fx, pls: &[i64], opts: usb::UsbOptions) -> Result<usb::Report, String> {
    let sel = model::Selection { playlists: pls.to_vec(), tracks: vec![] };
    usb::export(&fx.core.db, &sel, &fx.stick, &opts, Arc::new(Mutex::new(usb::Progress::default())), Arc::new(AtomicBool::new(false)))
}

fn opts() -> usb::UsbOptions {
    usb::UsbOptions { verify: true, ..Default::default() }
}

fn assert_ok(r: &usb::Report) {
    let v = r.verify.as_ref().unwrap();
    assert!(v.ok, "{}", serde_json::to_string_pretty(v).unwrap());
}

#[test]
fn usb_export_reads_back_and_is_incremental() {
    let fx = setup();
    let dry = run(&fx, &[fx.a, fx.b], usb::UsbOptions { dry_run: true, ..opts() }).unwrap();
    assert_eq!((dry.added, dry.tracks), (3, 3));
    assert!(!fx.stick.join("PIONEER").exists(), "dry run writes nothing");

    let r = run(&fx, &[fx.a, fx.b], opts()).unwrap();
    assert_eq!((r.added, r.updated, r.removed), (3, 0, 0));
    assert_ok(&r);
    assert!(r.copied_bytes > 0);
    assert!(fx.stick.join("Contents/Artist A/Album X/Two_ Colon_.wav").exists(), "FAT-safe name");

    let r = run(&fx, &[fx.a, fx.b], opts()).unwrap();
    assert_eq!((r.added, r.updated, r.unchanged, r.copied_bytes), (0, 0, 3, 0));
    assert_ok(&r);

    // A cue change rewrites ANLZ only.
    let one = fx.core.db.read(|c| Ok(c.query_row("SELECT MIN(id) FROM tracks", [], |r| r.get::<_, i64>(0))?)).unwrap();
    fx.core.db.write(|c| library::set_cues(c, one, &[])).unwrap();
    let r = run(&fx, &[fx.a, fx.b], opts()).unwrap();
    assert_eq!((r.updated, r.copied_bytes), (1, 0));
    assert_ok(&r);

    // Dropping "Peak" removes Three (only there) but keeps One (also in Warmup).
    let r = run(&fx, &[fx.a], opts()).unwrap();
    assert_eq!((r.removed, r.unchanged), (1, 2));
    assert_eq!(r.playlists_removed, vec!["Peak".to_string()]);
    assert!(!fx.stick.join("Contents/Artist B").exists(), "file and empty folder removed");
    assert_ok(&r);
}

#[test]
fn refuses_a_foreign_rekordbox_stick() {
    let fx = setup();
    std::fs::create_dir_all(fx.stick.join("PIONEER/rekordbox")).unwrap();
    std::fs::write(fx.stick.join("PIONEER/rekordbox/export.pdb"), b"theirs").unwrap();
    let e = run(&fx, &[fx.a], opts()).unwrap_err();
    assert!(e.starts_with("foreign_export"), "{e}");
    assert_eq!(std::fs::read(fx.stick.join("PIONEER/rekordbox/export.pdb")).unwrap(), b"theirs");
    let r = run(&fx, &[fx.a], usb::UsbOptions { replace_foreign: true, ..opts() }).unwrap();
    assert_ok(&r);
}

#[test]
fn xml_reads_back_without_rating_or_colour() {
    let fx = setup();
    let sel = model::Selection { playlists: vec![fx.a, fx.b], tracks: vec![] };
    let mut lib = fx.core.db.read(|c| model::load(c, &sel)).unwrap();
    model::prepare(&mut lib, &Default::default(), 0.0);
    let text = xml::write(&lib);
    assert!(!text.contains("Rating=") && !text.contains("Colour="));
    let v = verify::verify_xml(&text, &lib);
    assert!(v.ok, "{}", serde_json::to_string_pretty(&v).unwrap());
}

#[test]
fn refuses_system_targets() {
    let none = Protected::default();
    assert!(usb::open_target(Path::new("/"), &none).is_err());
    assert!(usb::open_target(Path::new("/nonexistent-summit"), &none).is_err());
}

#[test]
fn api_runs_in_background_and_records_the_run() {
    use serde_json::{json, Value};
    use summit_export::api;
    let fx = setup();
    let db = fx.core.db.clone();
    let stick = fx.stick.to_string_lossy().to_string();
    let plan = api::call(&db, "export.plan", &json!({"target": {"kind": "device_usb", "location": stick}, "playlists": [fx.a]})).unwrap();
    assert_eq!(plan["report"]["added"], 2);
    let why = api::call(&db, "export.why", &json!({"playlists": [fx.a]})).unwrap();
    assert_eq!(why["tracks"].as_array().unwrap().len(), 2);
    api::call(&db, "export.start", &json!({"target": {"kind": "device_usb", "location": stick}, "playlists": [fx.a], "options": {"verify": true}})).unwrap();
    let p: Value = loop {
        let p = api::call(&db, "export.progress", &json!({})).unwrap();
        if p["running"] == false { break p; }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert_eq!(p["progress"]["phase"], "done", "{p}");
    assert_eq!(p["progress"]["report"]["verify"]["ok"], true, "{p}");
    let t = api::call(&db, "export.targets", &json!({})).unwrap();
    assert_eq!(t[0]["last_run"]["status"], "done", "{t}");
    let n: i64 = db.read(|c| Ok(c.query_row("SELECT COUNT(*) FROM export_items", [], |r| r.get(0))?)).unwrap();
    assert_eq!(n, 2);
    assert!(api::call(&db, "export.plan", &json!({"target": {"kind": "rekordbox_xml", "location": "/tmp/x.txt"}})).is_err());
}

/// [library] A smart playlist exports as a static snapshot of what its rules match at export time (XML and USB).
#[test]
fn smart_playlist_exports_as_a_snapshot() {
    let fx = setup();
    let rules = serde_json::json!({"v": 1, "root": {"op": "and", "rules": [{"field": "bpm", "min": 121}]}});
    let smart = fx.core.db.write(|c| library::create_playlist(c, "Fast", "smart", None, Some(&rules))).unwrap();
    let lib = fx.core.db.read(|c| model::load(c, &model::Selection { playlists: vec![smart], tracks: vec![] })).unwrap();
    let node = lib.nodes.iter().find(|n| n.id == smart).unwrap();
    assert_eq!(node.tracks.len(), 2, "BPM 121 and 122 match");
    let xml = xml::write(&lib);
    assert!(xml.contains("Name=\"Fast\""), "{xml}");
    assert_eq!(xml.matches("<TRACK Key=").count(), 2, "{xml}");
    let r = run(&fx, &[smart], opts()).unwrap();
    assert_eq!(r.tracks, 2);
    assert_ok(&r);
}

fn track_path(fx: &Fx, title: &str) -> std::path::PathBuf {
    let p: String = fx.core.db.read(|c| Ok(c.query_row("SELECT f.path FROM tracks t JOIN files f ON f.id = t.file_id WHERE f.path LIKE '%' || ?1 || '%'", [title], |r| r.get(0))?)).unwrap();
    p.into()
}

/// Every audio file the manifest lists is on the stick, and nothing else is.
fn assert_stick_matches(fx: &Fx) {
    let m = usb::read_manifest(&fx.stick).unwrap();
    let mut want: Vec<_> = m.tracks.values().map(|t| fx.stick.join(t.usb_path.trim_start_matches('/'))).collect();
    want.sort();
    let mut have = vec![];
    let mut dirs = vec![fx.stick.join("Contents")];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            if e.path().is_dir() { dirs.push(e.path()) } else { have.push(e.path()) }
        }
    }
    have.sort();
    assert_eq!(have, want);
}

fn databases(fx: &Fx) -> Vec<Vec<u8>> {
    ["export.pdb", "exportLibrary.db"].iter().map(|f| std::fs::read(fx.stick.join("PIONEER/rekordbox").join(f)).unwrap_or_default()).collect()
}

/// D59: nothing is ever written into the music library, whatever the target is called.
#[test]
fn never_exports_into_the_music_library() {
    let mut fx = setup();
    let base = fx._dir.path().to_path_buf();
    let music = base.join("music");
    let list = || {
        let mut v = vec![];
        let mut dirs = vec![music.clone()];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                if e.path().is_dir() { dirs.push(e.path()) }
                v.push(e.path());
            }
        }
        v.sort();
        v
    };
    let before = list();
    std::os::unix::fs::symlink(&music, base.join("LINK")).unwrap();
    for t in [music.clone(), music.join("Artist A"), base.clone(), base.join("LINK")] {
        fx.stick = t.clone();
        for dry_run in [true, false] {
            let e = run(&fx, &[fx.a], usb::UsbOptions { replace_foreign: true, dry_run, ..opts() }).unwrap_err();
            assert!(e.contains("music library"), "{}: {e}", t.display());
        }
    }
    // A folder of the stick that is a link into the library.
    fx.stick = base.join("STICK");
    std::os::unix::fs::symlink(&music, fx.stick.join("Contents")).unwrap();
    assert!(run(&fx, &[fx.a], opts()).is_err());
    assert_eq!(list(), before);
    use serde_json::json;
    let xml = music.join("rekordbox.xml");
    let e = summit_export::api::call(&fx.core.db, "export.start", &json!({"target": {"kind": "rekordbox_xml", "location": xml}, "playlists": [fx.a]})).unwrap_err();
    assert!(format!("{e:?}").contains("music library"), "{e:?}");
    assert!(!xml.exists());
}

/// D57: a song whose file is missing on the Mac stays on the stick and in its playlists; a song taken out goes.
#[test]
fn a_song_missing_on_the_mac_stays_on_the_stick() {
    let fx = setup();
    assert_ok(&run(&fx, &[fx.a, fx.b], opts()).unwrap());
    let src = track_path(&fx, "Three");
    assert_stick_matches(&fx);
    let away = fx._dir.path().join("away.wav");
    std::fs::rename(&src, &away).unwrap();
    for scanned in [false, true] {
        if scanned {
            fx.core.scanner.scan_all_with(false).unwrap();
        }
        let r = run(&fx, &[fx.a, fx.b], opts()).unwrap();
        assert_eq!((r.kept, r.removed, r.skipped, r.unchanged), (1, 0, 0, 2), "scanned {scanned}");
        assert_eq!(usb::read_manifest(&fx.stick).unwrap().tracks.len(), 3);
        assert_stick_matches(&fx);
        assert_ok(&r);
    }
    std::fs::rename(&away, &src).unwrap();
    fx.core.scanner.scan_all_with(false).unwrap();
    let r = run(&fx, &[fx.a, fx.b], opts()).unwrap();
    assert_eq!((r.kept, r.unchanged, r.copied_bytes), (0, 3, 0), "back again: nothing to copy");
    assert_stick_matches(&fx);
}

/// D58, D64: a stopped export leaves the old databases with every file they list; the next one goes on from there and
/// leaves no file behind that nothing lists.
#[test]
fn a_stopped_export_leaves_a_stick_that_plays() {
    use std::os::unix::fs::PermissionsExt;
    let fx = setup();
    assert_ok(&run(&fx, &[fx.a], opts()).unwrap());
    let (dbs, two) = (databases(&fx), fx.stick.join("Contents/Artist A/Album X/Two_ Colon_.wav"));
    // Peak: Three is copied first, then a new song can't be read.
    let extra = fx._dir.path().join("music/Artist C/Four.wav");
    write_wav(&extra, 5.0, 330.0);
    fx.core.scanner.scan_all_with(false).unwrap();
    fx.core.db.write(|c| {
        let mut ids = library::playlist_track_ids(c, fx.b)?;
        ids.push(c.query_row("SELECT MAX(id) FROM tracks", [], |r| r.get(0))?);
        library::set_playlist_tracks(c, fx.b, &ids)
    }).unwrap();
    std::fs::set_permissions(&extra, std::fs::Permissions::from_mode(0o000)).unwrap();
    assert!(run(&fx, &[fx.b], opts()).is_err());
    assert_eq!(databases(&fx), dbs, "the player's databases are untouched");
    assert!(two.exists(), "nothing is deleted before the new songs are there");
    std::fs::set_permissions(&extra, std::fs::Permissions::from_mode(0o644)).unwrap();
    // The user changes their mind: the copy of the stopped run is cleaned up.
    let r = run(&fx, &[fx.a], opts()).unwrap();
    assert_eq!((r.unchanged, r.removed, r.copied_bytes), (2, 0, 0));
    assert_ok(&r);
    assert_stick_matches(&fx);
    // ... or carries on.
    let r = run(&fx, &[fx.b], opts()).unwrap();
    assert_eq!((r.added, r.removed), (2, 1));
    assert_ok(&r);
    assert_stick_matches(&fx);
}

/// D58: no room → nothing is touched; room only once the old songs are gone → the databases stop listing them first.
#[test]
fn a_full_stick_is_refused_or_updated_in_a_safe_order() {
    let fx = setup();
    assert_ok(&run(&fx, &[fx.a], opts()).unwrap());
    let dbs = databases(&fx);
    let dry = run(&fx, &[fx.b], usb::UsbOptions { dry_run: true, ..opts() }).unwrap();
    let e = run(&fx, &[fx.b], usb::UsbOptions { assume_free: Some(1_000_000), ..opts() }).unwrap_err();
    assert!(e.contains("not enough space"), "{e}");
    assert_eq!(databases(&fx), dbs);
    assert_stick_matches(&fx);

    let tight = usb::UsbOptions { assume_free: Some(dry.need_bytes - 200_000), ..opts() };
    let plan = run(&fx, &[fx.b], usb::UsbOptions { dry_run: true, ..tight.clone() }).unwrap();
    assert_eq!(plan.room, "after_removing");
    let sel = model::Selection { playlists: vec![fx.b], tracks: vec![] };
    let stop = usb::export(&fx.core.db, &sel, &fx.stick, &tight, Default::default(), Arc::new(AtomicBool::new(true)));
    assert_eq!(stop.unwrap_err(), "cancelled");
    assert_ne!(databases(&fx), dbs, "the databases no longer list the song that was deleted");
    assert_stick_matches(&fx);
    let r = run(&fx, &[fx.b], opts()).unwrap();
    assert_ok(&r);
    assert_stick_matches(&fx);
}

/// D60: a player format that was switched off doesn't stay on the stick with the old library.
#[test]
fn a_format_that_is_off_leaves_no_old_database() {
    let fx = setup();
    assert_ok(&run(&fx, &[fx.a], opts()).unwrap());
    let r = run(&fx, &[fx.b], usb::UsbOptions { device_library: false, one_library: true, ..opts() }).unwrap();
    assert!(!fx.stick.join("PIONEER/rekordbox/export.pdb").exists());
    assert!(fx.stick.join("PIONEER/rekordbox/exportLibrary.db").exists());
    assert!(!r.databases_removed.is_empty());
}

/// D66: the list of playlists counts what a smart playlist matches. D109: a song twice in a playlist is said.
#[test]
fn smart_counts_and_doubled_songs_are_reported() {
    use serde_json::json;
    let fx = setup();
    let rules = json!({"v": 1, "root": {"op": "and", "rules": [{"field": "bpm", "min": 121}]}});
    let smart = fx.core.db.write(|c| {
        let ids = library::playlist_track_ids(c, fx.a)?;
        library::set_playlist_tracks(c, fx.a, &[ids[0], ids[1], ids[0]])?;
        library::create_playlist(c, "Fast", "smart", None, Some(&rules))
    }).unwrap();
    let l = summit_export::api::call(&fx.core.db, "export.playlists", &json!({})).unwrap();
    let n = l.as_array().unwrap().iter().find(|n| n["id"] == smart).unwrap();
    assert_eq!(n["count"], 2, "{l}");
    let r = run(&fx, &[fx.a], opts()).unwrap();
    assert_eq!(r.playlists_doubled, vec!["Warmup".to_string()]);
    assert_ok(&r);
}

/// P32: "done" means on the drive. Every file is flushed after it was written, the songs before the databases list
/// them, the whole drive last; and a drive that doesn't take one of them fails the export.
#[test]
fn done_means_everything_is_on_the_drive() {
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;
    use summit_export::flush;
    let fx = setup();
    let log: Rc<RefCell<Vec<PathBuf>>> = Rc::default();
    let l = log.clone();
    flush::watch(Some(Box::new(move |p| { l.borrow_mut().push(p.to_path_buf()); Ok(()) })));
    assert_ok(&run(&fx, &[fx.a], opts()).unwrap());
    flush::watch(None);
    let log = log.take();
    let stick = summit_core::keepout::resolve(&fx.stick);
    let at = |p: &Path| log.iter().rposition(|x| x == p);
    let swap = log.iter().position(|p| p.ends_with("PIONEER/rekordbox/export.pdb")).expect("the databases are flushed");
    let (mut dirs, mut files) = (vec![stick.clone()], 0);
    while let Some(d) = dirs.pop() {
        assert!(at(&d).is_some(), "the folder {} is never flushed", d.display());
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() { dirs.push(p); continue }
            files += 1;
            let n = at(&p).unwrap_or_else(|| panic!("{} is never flushed", p.display()));
            assert!(p.starts_with(stick.join("PIONEER/rekordbox")) || p.ends_with("manifest.json") || n < swap, "{} is flushed after the databases that list it", p.display());
        }
    }
    assert!(files >= 2 + 6 + 3 + 1, "{files} files");
    assert_eq!(log.last(), Some(&stick), "the whole drive last");
    assert!(log[..swap].contains(&stick), "and before the databases change over");

    // A drive that fails: on one song's analysis, at the first flush of the whole drive, and at the last one.
    let dbs = databases(&fx);
    let fail = |what: &'static str, nth: usize| {
        let (stick, mut n) = (stick.clone(), 0);
        flush::watch(Some(Box::new(move |p| {
            if (what.is_empty() && p == stick) || (!what.is_empty() && p.ends_with(what)) { n += 1 }
            if n == nth { n += 1; Err(std::io::Error::from_raw_os_error(5)) } else { Ok(()) }
        })));
        let r = run(&fx, &[fx.b], opts());
        flush::watch(None);
        r
    };
    let e = fail("ANLZ0000.EXT", 1).unwrap_err();
    assert!(e.contains("ANLZ"), "{e}");
    assert_eq!(databases(&fx), dbs, "the databases don't list songs that may not be there");
    assert_eq!(usb::read_manifest(&fx.stick).unwrap().tracks.len(), 2);
    // (the root is flushed as a folder too, with each manifest)
    let mut failed = 0;
    for nth in 1..40 {
        match fail("", nth) {
            Err(e) => { failed += 1; assert!(e.contains("Input/output error"), "{e}") }
            Ok(r) => { assert_ok(&r); break }
        }
    }
    assert!(failed >= 4, "{failed}");
    assert_ok(&run(&fx, &[fx.b], opts()).unwrap());
    assert_stick_matches(&fx);
}
