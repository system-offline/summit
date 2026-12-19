//! End to end on a temp core DB with generated WAVs (never the real library): USB export into a temp folder, read
//! back with rekordcrate / rekordbox-pdb / SQLite; incremental re-export; removal; foreign-library refusal; XML.
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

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
    assert!(usb::check_target(Path::new("/")).is_err());
    assert!(usb::check_target(Path::new("/nonexistent-summit")).is_err());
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
