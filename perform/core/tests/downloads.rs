//! [downloads] The Downloads page's core on temp folders with generated WAVs: migration 4, the delta's groups,
//! the DJ's corrections, and the whole way staging → cleanup → hand-off → "Music imported it" → playlists →
//! analysis queue. The hand-off folder is a temp folder; "Apple Music" is this test moving the file.
mod common;

use std::path::{Path, PathBuf};

use common::write_wav;
use serde_json::{json, Value};
use summit_core::downloads::pipeline;
use summit_core::{api, db, library, Core};

struct Rig {
    _dir: tempfile::TempDir,
    core: Core,
    music: PathBuf,
    auto_add: PathBuf,
    staging: PathBuf,
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let music = dir.path().join("music");
    let auto_add = music.join("Automatically Add to Music.localized");
    std::fs::create_dir_all(&auto_add).unwrap();
    let core = Core::open(dir.path().join("data/core.db")).unwrap();
    core.scanner.options.lock().unwrap().min_duration_ms = 2_000;
    core.db.write(|c| library::add_watch_folder(c, music.to_str().unwrap())).unwrap();
    write_wav(&music.join("Tove Lo/Queen/Talking Body (Original Mix).wav"), 3.0, 440.0);
    write_wav(&music.join("Four Tet/Baby/Baby.wav"), 4.0, 550.0);
    core.scanner.scan_all().unwrap();
    let staging = PathBuf::from(call(&core, "downloads.folders", json!({}))["staging"].as_str().unwrap());
    Rig { _dir: dir, core, music, auto_add, staging }
}

fn call(core: &Core, m: &str, p: Value) -> Value {
    api::call(core, m, &p).unwrap_or_else(|e| panic!("{m}: {e}"))
}

fn remote(id: &str, artist: &str, title: &str, secs: i64, how: Value) -> Value {
    json!({"id": id, "service": id.split(':').next().unwrap(), "kind": "track", "remote_id": id.rsplit(':').next().unwrap(),
           "title": title, "artist": artist, "raw_title": title, "duration_ms": secs * 1000,
           "permalink_url": format!("https://example.test/{id}"), "availability": how})
}

fn group<'a>(d: &'a Value, ext: &str) -> &'a str {
    d["items"].as_array().unwrap().iter().find(|i| i["ext_id"] == ext).unwrap_or_else(|| panic!("no item {ext}"))["group"].as_str().unwrap()
}
fn item(d: &Value, ext: &str) -> Value {
    d["items"].as_array().unwrap().iter().find(|i| i["ext_id"] == ext).unwrap().clone()
}

fn follow(r: &Rig) -> (i64, Value) {
    let src = call(&r.core, "downloads.source.put", json!({"service": "soundcloud", "kind": "playlist", "ext_id": "soundcloud:playlist:9", "name": "Deep Cuts"}))["id"].as_i64().unwrap();
    let bc = call(&r.core, "downloads.source.put", json!({"service": "bandcamp", "kind": "purchases", "ext_id": "bandcamp:purchases", "name": "Purchases"}))["id"].as_i64().unwrap();
    let tracks = json!([
        remote("soundcloud:track:1", "Tove Lo", "Talking Body", 3, json!({"how": "none"})),
        remote("soundcloud:track:2", "Four Tet", "Baby (Tony Romera Remix)", 6, json!({"how": "gated", "url": "https://gate.test/x", "gate": "hypeddit"})),
        remote("soundcloud:track:3", "Daphni", "Goldie", 5, json!({"how": "none"})),
        remote("soundcloud:track:4", "Label Channel", "Barry Can't Swim - Childhood [FREE DL]", 5, json!({"how": "on_site", "url": "https://sc.test/4"})),
    ]);
    let s = call(&r.core, "downloads.ingest", json!({"source": src, "tracks": tracks}));
    assert_eq!((s["seen"].as_i64(), s["new"].as_i64()), (Some(4), Some(4)));
    let album = json!({"id": "bandcamp:album:77", "service": "bandcamp", "kind": "album", "remote_id": "77", "title": "Loner", "artist": "Barry Can't Swim",
        "raw_title": "Loner", "permalink_url": "https://bc.test/loner", "availability": {"how": "direct"},
        "album_tracks": [{"title": "Childhood", "track_number": 1, "duration_ms": 5000}, {"title": "Kimpton", "track_number": 2, "duration_ms": 4000}]});
    let single = remote("bandcamp:track:5", "1-800 GIRLS", "Signal", 4, json!({"how": "direct"}));
    let wish = remote("bandcamp:track:6", "Someone", "Wished", 4, json!({"how": "not_purchased", "url": "https://bc.test/w"}));
    call(&r.core, "downloads.ingest", json!({"source": bc, "tracks": [album, single, wish]}));
    (src, call(&r.core, "downloads.delta", json!({})))
}

#[test]
fn migration_4_from_schema_3() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("core.db");
    {
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute_batch("CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at INTEGER NOT NULL)").unwrap();
        for (v, name, sql) in db::MIGRATIONS.iter().filter(|m| m.0 <= 3) {
            c.execute_batch(sql).unwrap();
            c.execute("INSERT INTO schema_migrations VALUES (?,?,0)", rusqlite::params![v, name]).unwrap();
        }
        c.execute("INSERT INTO watch_folders (path, added_at) VALUES ('/m', 0)", []).unwrap();
    }
    let d = db::Db::open(&path).unwrap();
    assert!(db::schema_version() >= 4);
    d.read(|c| {
        for t in ["dl_sources", "dl_items", "dl_item_sources", "dl_verdicts"] {
            let n: i64 = c.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?", [t], |r| r.get(0))?;
            assert_eq!(n, 1, "{t}");
        }
        // what was there is still there
        assert_eq!(c.query_row("SELECT COUNT(*) FROM watch_folders", [], |r| r.get::<_, i64>(0))?, 1);
        Ok(())
    })
    .unwrap();
}

#[test]
fn delta_groups_and_corrections() {
    let r = rig();
    let (src, d) = follow(&r);
    assert_eq!(group(&d, "soundcloud:track:1"), "have");
    let m = &item(&d, "soundcloud:track:1")["match"];
    assert_eq!((m["why"]["title"].as_str(), m["why"]["artist"].as_str(), m["why"]["duration"].as_str()), (Some("exact"), Some("same"), Some("close")));
    // another remix of a track in the library is not "have": it needs the DJ, and the original is a hint
    assert_eq!(group(&d, "soundcloud:track:2"), "needs_you");
    let other = item(&d, "soundcloud:track:2");
    assert!(other["match"].is_null());
    assert_eq!(other["others"][0]["why"]["version"], "different");
    assert_eq!(other["link"]["gate"], "hypeddit");
    assert_eq!(group(&d, "soundcloud:track:3"), "unavailable");
    assert_eq!(group(&d, "soundcloud:track:4"), "needs_you");
    // the album became one item per track
    assert_eq!(group(&d, "bandcamp:album:77#1"), "ready");
    assert_eq!(group(&d, "bandcamp:album:77#2"), "ready");
    assert_eq!(item(&d, "bandcamp:album:77#2")["job"], "bandcamp:album:77");
    assert_eq!(item(&d, "bandcamp:album:77#2")["playlists"], json!(["BC · Purchases"]));
    assert_eq!(group(&d, "bandcamp:track:6"), "to_buy");
    assert_eq!(d["counts"]["ready"], 3);
    let sc = d["sources"].as_array().unwrap().iter().find(|s| s["id"] == src).unwrap().clone();
    assert_eq!((sc["counts"]["have"].as_i64(), sc["counts"]["needs_you"].as_i64(), sc["total"].as_i64()), (Some(1), Some(2), Some(4)));
    assert_eq!(sc["playlist_name"], "SC · Deep Cuts");

    // "that's a different version": remembered, the item leaves "have"
    let id = item(&d, "soundcloud:track:1")["id"].as_i64().unwrap();
    let uid = m["track_uid"].as_str().unwrap().to_string();
    call(&r.core, "downloads.decide", json!({"item": id, "action": "different", "track": uid}));
    let d = call(&r.core, "downloads.delta", json!({}));
    assert_eq!(group(&d, "soundcloud:track:1"), "unavailable");
    // a re-check of the list doesn't forget it
    call(&r.core, "downloads.ingest", json!({"source": src, "tracks": [remote("soundcloud:track:1", "Tove Lo", "Talking Body", 3, json!({"how": "none"}))]}));
    let d = call(&r.core, "downloads.delta", json!({}));
    assert_eq!(group(&d, "soundcloud:track:1"), "unavailable");
    assert!(d["items"].as_array().unwrap().iter().all(|i| i["ext_id"] != "soundcloud:track:3"), "items that left every list go");
    // undo
    call(&r.core, "downloads.decide", json!({"item": id, "action": "forget", "track": uid}));
    assert_eq!(group(&call(&r.core, "downloads.delta", json!({})), "soundcloud:track:1"), "have");

    // "that IS the same track" on something the matcher wouldn't match
    let wish = item(&d, "bandcamp:track:6")["id"].as_i64().unwrap();
    call(&r.core, "downloads.decide", json!({"item": wish, "action": "same", "track": uid}));
    let d = call(&r.core, "downloads.delta", json!({}));
    assert_eq!(group(&d, "bandcamp:track:6"), "have");
    assert_eq!(item(&d, "bandcamp:track:6")["match"]["why"]["user"], true);
    call(&r.core, "downloads.decide", json!({"item": wish, "action": "forget"}));

    // ignore is reversible
    call(&r.core, "downloads.decide", json!({"item": wish, "action": "ignore"}));
    assert_eq!(group(&call(&r.core, "downloads.delta", json!({})), "bandcamp:track:6"), "ignored");
    call(&r.core, "downloads.decide", json!({"item": wish, "action": "unignore"}));
    assert_eq!(group(&call(&r.core, "downloads.delta", json!({})), "bandcamp:track:6"), "to_buy");

    // a failed check keeps the last good content and says why
    call(&r.core, "downloads.ingest", json!({"source": src, "error": "SoundCloud: sign in again"}));
    let d = call(&r.core, "downloads.delta", json!({}));
    let sc = d["sources"].as_array().unwrap().iter().find(|s| s["id"] == src).unwrap().clone();
    assert_eq!((sc["last_error"].as_str(), sc["total"].as_i64()), (Some("SoundCloud: sign in again"), Some(1)));
}

fn library_snapshot(music: &Path) -> Vec<(PathBuf, u64, std::time::SystemTime)> {
    let mut v: Vec<_> = walkdir::WalkDir::new(music)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .map(|e| (e.path().to_path_buf(), e.metadata().unwrap().len(), e.metadata().unwrap().modified().unwrap()))
        .collect();
    v.sort();
    v
}

#[test]
fn sync_cleanup_handoff_import() {
    let r = rig();
    let (_src, d) = follow(&r);
    let before = library_snapshot(&r.music);

    // the download queue reports: album (2 files + cover) and the single
    let a1 = r.staging.join("bandcamp-77/01 Childhood.wav");
    let a2 = r.staging.join("bandcamp-77/02 Kimpton.wav");
    let cover = r.staging.join("bandcamp-77/cover.jpg");
    let s1 = r.staging.join("signal.wav");
    write_wav(&a1, 5.0, 300.0);
    write_wav(&a2, 4.0, 310.0);
    write_wav(&s1, 4.0, 320.0);
    std::fs::write(&cover, [0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3, 4]).unwrap();
    call(&r.core, "downloads.stage", json!({"job": "bandcamp:album:77", "stage": "downloading"}));
    assert_eq!(group(&call(&r.core, "downloads.delta", json!({})), "bandcamp:album:77#1"), "syncing");
    call(&r.core, "downloads.stage", json!({"job": "bandcamp:album:77", "stage": "staged", "files": [
        {"path": a2, "role": "audio", "track_number": 2, "title": "Kimpton"},
        {"path": a1, "role": "audio", "track_number": 1, "title": "Childhood"},
        {"path": cover, "role": "artwork"}]}));
    call(&r.core, "downloads.stage", json!({"job": "bandcamp:track:5", "stage": "staged", "files": [{"path": s1, "role": "audio"}]}));
    let d2 = call(&r.core, "downloads.delta", json!({}));
    assert_eq!(group(&d2, "bandcamp:album:77#1"), "staged");
    assert!(item(&d2, "bandcamp:album:77#1")["staged_path"].as_str().unwrap().ends_with("01 Childhood.wav"));
    assert!(item(&d2, "bandcamp:album:77#2")["staged_path"].as_str().unwrap().ends_with("02 Kimpton.wav"));
    let ids: Vec<i64> = ["bandcamp:album:77#1", "bandcamp:album:77#2", "bandcamp:track:5"].iter().map(|e| item(&d, e)["id"].as_i64().unwrap()).collect();

    // cleanup: title / mix / playlists; written to the staged file only
    call(&r.core, "downloads.edit", json!({"item": ids[2], "edit": {"title": "Signal", "mix": "Extended Mix", "artist": "1-800 GIRLS", "playlists": ["SC · Deep Cuts", "Warm Up"]}, "write": true}));
    let f = call(&r.core, "downloads.staged_file", json!({"item": ids[2]}));
    assert_eq!((f["title"].as_str(), f["artist"].as_str()), (Some("Signal (Extended Mix)"), Some("1-800 GIRLS")));

    // discard one (undo before hand-off): the file goes, the item is "ready" again
    assert_eq!(call(&r.core, "downloads.discard", json!({"items": [ids[1]]}))["discarded"], 1);
    assert!(!a2.exists());
    assert_eq!(group(&call(&r.core, "downloads.delta", json!({})), "bandcamp:album:77#2"), "ready");

    // hand-off: one rename into the (scratch) Auto-Add folder
    let rep = call(&r.core, "downloads.handoff", json!({"items": [ids[0], ids[2], ids[1]], "folder": r.auto_add}));
    assert_eq!(rep["handed"], json!([ids[0], ids[2]]));
    assert_eq!(rep["failed"][0]["item"], ids[1]);
    assert!(!a1.exists() && !s1.exists());
    let handed = r.auto_add.join("1-800 GIRLS - Signal (Extended Mix).wav");
    assert!(handed.exists(), "{:?}", std::fs::read_dir(&r.auto_add).unwrap().map(|e| e.unwrap().file_name()).collect::<Vec<_>>());
    let handed_album = r.auto_add.join("Barry Can't Swim - Childhood.wav");
    assert!(handed_album.exists());
    // nothing that was in the library changed
    assert_eq!(library_snapshot(&r.music).into_iter().filter(|f| !f.0.starts_with(&r.auto_add)).collect::<Vec<_>>(), before);

    // Music hasn't taken them yet (even if the scan already saw them in the Auto-Add folder)
    r.core.scanner.scan_all().unwrap();
    let rec = call(&r.core, "downloads.reconcile", json!({"scan": false}));
    assert_eq!((rec["imported"].as_array().unwrap().len(), rec["status"]["waiting"].as_i64(), rec["status"]["in_folder"].as_i64()), (0, Some(2), Some(2)));
    assert_eq!(group(&call(&r.core, "downloads.delta", json!({})), "bandcamp:track:5"), "handed");

    // "Apple Music" imports one: moves it into the library
    let dest = r.music.join("1-800 GIRLS/Unknown Album/Signal (Extended Mix).wav");
    std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
    std::fs::rename(&handed, &dest).unwrap();
    r.core.scanner.scan_all().unwrap();
    let rec = call(&r.core, "downloads.reconcile", json!({"scan": false}));
    assert_eq!(rec["imported"].as_array().unwrap().len(), 1, "{rec}");
    let imp = &rec["imported"][0];
    assert_eq!((imp["item"].as_i64(), imp["title"].as_str(), imp["path"].as_str()), (Some(ids[2]), Some("Signal (Extended Mix)"), dest.to_str()));
    assert_eq!(imp["playlists"], json!(["SC · Deep Cuts", "Warm Up"]));
    assert_eq!((rec["status"]["imported"].as_i64(), rec["status"]["waiting"].as_i64(), rec["status"]["total"].as_i64()), (Some(1), Some(1), Some(2)));
    // in both Summit playlists (made on the way), once
    let tid = imp["track_id"].as_i64().unwrap();
    r.core
        .db
        .read(|c| {
            for name in ["SC · Deep Cuts", "Warm Up"] {
                let pid: i64 = c.query_row("SELECT id FROM playlists WHERE name = ?", [name], |r| r.get(0))?;
                assert_eq!(library::playlist_track_ids(c, pid)?, vec![tid], "{name}");
            }
            Ok(())
        })
        .unwrap();
    // a second look changes nothing
    let rec = call(&r.core, "downloads.reconcile", json!({"scan": false}));
    assert_eq!(rec["imported"].as_array().unwrap().len(), 0);
    let d3 = call(&r.core, "downloads.delta", json!({}));
    assert_eq!(group(&d3, "bandcamp:track:5"), "have");
    assert_eq!(item(&d3, "bandcamp:track:5")["imported"], true);

    // Music rewrites the other file on the way in (different bytes, same tags and length): still recognised
    let dest2 = r.music.join("Barry Can't Swim/Loner/Childhood.wav");
    write_wav(&dest2, 5.0, 999.0);
    std::fs::remove_file(&handed_album).unwrap();
    r.core.scanner.scan_all().unwrap();
    let rec = call(&r.core, "downloads.reconcile", json!({"scan": false}));
    assert_eq!(rec["imported"].as_array().unwrap().len(), 1, "{rec}");
    assert_eq!(rec["imported"][0]["playlists"], json!(["BC · Purchases"]));
    assert_eq!((rec["status"]["imported"].as_i64(), rec["status"]["waiting"].as_i64()), (Some(2), Some(0)));
    let mut pls: Vec<String> = serde_json::from_value(rec["status"]["playlists"].clone()).unwrap();
    pls.sort();
    assert_eq!(pls, ["BC · Purchases", "SC · Deep Cuts", "Warm Up"]);
}

#[test]
fn analysis_is_queued_first_for_new_tracks() {
    use std::sync::Arc;
    use summit_core::jobs::{Analyzer, Context, Input, Output};
    struct Nop;
    impl Analyzer for Nop {
        fn kind(&self) -> &str {
            "beatgrid"
        }
        fn version(&self) -> u32 {
            1
        }
        fn wants_pcm(&self) -> bool {
            false
        }
        fn run(&self, _input: Input<'_>, _cx: &Context<'_>) -> Result<Output, String> {
            Ok(Output::Loudness { integrated_lufs: -9.0, true_peak_db: None, lra: None })
        }
    }
    let r = rig();
    r.core.analysis.register(Arc::new(Nop));
    let (_s, d) = follow(&r);
    let f = r.staging.join("signal.wav");
    write_wav(&f, 4.0, 320.0);
    let id = item(&d, "bandcamp:track:5")["id"].as_i64().unwrap();
    call(&r.core, "downloads.stage", json!({"item": id, "stage": "staged", "path": f}));
    call(&r.core, "downloads.handoff", json!({"items": [id], "folder": r.auto_add}));
    let dest = r.music.join("1-800 GIRLS/Signal.wav");
    std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
    std::fs::rename(r.auto_add.join("1-800 GIRLS - Signal.wav"), &dest).unwrap();
    r.core.scanner.scan_all().unwrap();
    let rec = call(&r.core, "downloads.reconcile", json!({"scan": false}));
    let tid = rec["imported"][0]["track_id"].as_i64().unwrap();
    let (status, prio): (String, i64) = r.core.db.read(|c| Ok(c.query_row("SELECT status, priority FROM analysis_state WHERE track_id = ? AND kind = 'beatgrid'", [tid], |r| Ok((r.get(0)?, r.get(1)?)))?)).unwrap();
    assert_eq!((status.as_str(), prio), ("queued", pipeline::NEW_TRACK_PRIORITY));
    assert_eq!(rec["status"]["analysed"], 0);
    r.core.analysis.run_until_empty().unwrap();
    assert_eq!(call(&r.core, "downloads.batch", json!({}))["analysed"], 1);
}

#[test]
fn only_staged_files_are_ever_written() {
    let r = rig();
    let (_s, d) = follow(&r);
    let id = item(&d, "bandcamp:track:5")["id"].as_i64().unwrap();
    let lib_file = r.music.join("Four Tet/Baby/Baby.wav");
    let before = library_snapshot(&r.music);

    // a library file can't be "staged", tagged, discarded or handed off
    let e = api::call(&r.core, "downloads.stage", &json!({"item": id, "stage": "staged", "path": lib_file})).unwrap_err().to_string();
    assert!(e.contains("staging folder"), "{e}");
    // even if a row pointed at one (a bug, a hand-edited database), every file operation refuses
    r.core.db.write(|c| Ok(c.execute("UPDATE dl_items SET stage = 'staged', staged_path = ?, edit = '{\"title\":\"X\"}' WHERE id = ?", rusqlite::params![lib_file.to_str(), id])?)).unwrap();
    assert!(pipeline::write_tags(&r.core, id).is_err());
    assert!(api::call(&r.core, "downloads.staged_file", &json!({"item": id})).is_err());
    let rep = call(&r.core, "downloads.handoff", json!({"items": [id], "folder": r.auto_add}));
    assert_eq!(rep["handed"], json!([]));
    call(&r.core, "downloads.discard", json!({"items": [id]}));
    assert!(lib_file.exists());
    assert_eq!(library_snapshot(&r.music), before);

    // a symlink in staging that points into the library is refused too
    #[cfg(unix)]
    {
        let link = r.staging.join("sneaky.wav");
        std::os::unix::fs::symlink(&lib_file, &link).unwrap();
        assert!(pipeline::guard_staged(&r.core, &link).is_err());
    }

    // the hand-off folder must exist; a staging folder inside the library is refused
    let f = r.staging.join("ok.wav");
    write_wav(&f, 4.0, 320.0);
    call(&r.core, "downloads.stage", json!({"item": id, "stage": "staged", "path": f}));
    let e = api::call(&r.core, "downloads.handoff", &json!({"items": [id], "folder": r.music.join("nope")})).unwrap_err().to_string();
    assert!(e.contains("doesn't exist"), "{e}");
    assert!(f.exists());
    call(&r.core, "settings.set", json!({"key": "downloads.staging_dir", "value": r.music.join("staging")}));
    let e = api::call(&r.core, "downloads.folders", &json!({})).unwrap_err().to_string();
    assert!(e.contains("overlaps"), "{e}");
    assert_eq!(library_snapshot(&r.music).into_iter().filter(|f| !f.0.starts_with(r.music.join("staging"))).collect::<Vec<_>>(), before);
}

#[test]
fn music_refusing_a_file_is_reported() {
    let r = rig();
    let (_s, d) = follow(&r);
    let id = item(&d, "bandcamp:track:5")["id"].as_i64().unwrap();
    let f = r.staging.join("signal.wav");
    write_wav(&f, 4.0, 320.0);
    call(&r.core, "downloads.stage", json!({"item": id, "stage": "staged", "path": f}));
    call(&r.core, "downloads.handoff", json!({"items": [id], "folder": r.auto_add}));
    let na = r.auto_add.join("Not Added.localized/2026-12-19 10.00.00");
    std::fs::create_dir_all(&na).unwrap();
    std::fs::rename(r.auto_add.join("1-800 GIRLS - Signal.wav"), na.join("1-800 GIRLS - Signal.wav")).unwrap();
    let rec = call(&r.core, "downloads.reconcile", json!({"scan": false}));
    assert_eq!(rec["status"]["failed"], 1);
    let d = call(&r.core, "downloads.delta", json!({}));
    assert_eq!(group(&d, "bandcamp:track:5"), "syncing");
    assert!(item(&d, "bandcamp:track:5")["stage_error"].as_str().unwrap().contains("Not Added"));
}
