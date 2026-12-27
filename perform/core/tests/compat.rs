//! The `app.*` methods (compat.rs): the Python service's JSON shapes served from the core, after a legacy import.
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use summit_core::{api, library, Core};

fn legacy(path: &std::path::Path) {
    let c = Connection::open(path).unwrap();
    c.execute_batch(
        "CREATE TABLE tracks (id TEXT PRIMARY KEY, path TEXT UNIQUE NOT NULL, hash TEXT, artist TEXT, title TEXT, album TEXT, genre TEXT,
           duration REAL, format TEXT, size INTEGER, mtime REAL, bpm REAL, key TEXT, audition REAL, added_at REAL, missing INTEGER DEFAULT 0, year INTEGER);
         CREATE TABLE layouts (space TEXT, track_id TEXT, x REAL, y REAL, cluster INTEGER, family INTEGER, PRIMARY KEY (space, track_id));
         CREATE TABLE clusters (space TEXT, cluster INTEGER, label TEXT, label_source TEXT DEFAULT 'auto', family INTEGER, PRIMARY KEY (space, cluster));
         CREATE TABLE families (space TEXT, family INTEGER, label TEXT, label_source TEXT DEFAULT 'auto', PRIMARY KEY (space, family));
         CREATE TABLE playlists (id INTEGER PRIMARY KEY, name TEXT, kind TEXT DEFAULT 'playlist', data TEXT, created_at REAL, updated_at REAL, version INTEGER DEFAULT 0, folder_id INTEGER);
         CREATE TABLE playlist_tracks (playlist_id INTEGER, position INTEGER, track_id TEXT, PRIMARY KEY (playlist_id, position));
         CREATE TABLE folders (id INTEGER PRIMARY KEY, name TEXT, parent_id INTEGER, created_at REAL, updated_at REAL);
         CREATE TABLE likes (track_id TEXT PRIMARY KEY, created_at REAL);
         CREATE TABLE rb_tracks (track_id TEXT PRIMARY KEY, attrs TEXT);
         CREATE TABLE loudness (track_id TEXT PRIMARY KEY, lufs REAL, peak REAL, lra REAL, mtime REAL, at REAL, error TEXT);",
    )
    .unwrap();
    for i in 0..6 {
        c.execute(
            "INSERT INTO tracks VALUES (?, ?, ?, 'Artist', ?, 'Album', 'House', 200.5, 'mp3', 1000, 1700000000.0, 120.0, '8A', 30.0, ?, 0, 2020)",
            params![format!("t{i}"), format!("/lib/Artist/Album/0{i} Song.mp3"), format!("h{i}"), format!("Song {i}"), 1_700_000_000.0 + i as f64],
        )
        .unwrap();
        if i < 5 {
            c.execute("INSERT INTO layouts VALUES ('clap', ?, ?, 2.0, 3, 1)", params![format!("t{i}"), i as f64]).unwrap();
        }
    }
    c.execute("INSERT INTO clusters VALUES ('clap', 3, 'Deep', 'user', 1)", []).unwrap();
    c.execute("INSERT INTO families VALUES ('clap', 1, 'auto name', 'auto')", []).unwrap();
    c.execute("INSERT INTO rb_tracks VALUES ('t0', ?)", [r#"{"AverageBpm": "124.50", "Tonality": "Am", "Genre": "Tech House"}"#]).unwrap();
    c.execute("INSERT INTO loudness VALUES ('t0', -9.0, -0.5, 5.0, 0, 1700000000, NULL)", []).unwrap();
    c.execute("INSERT INTO loudness VALUES ('t1', -11.0, -0.5, 5.0, 0, 1700000000, NULL)", []).unwrap();
    c.execute("INSERT INTO folders VALUES (7, 'Gigs', NULL, 0, 0)", []).unwrap();
    c.execute("INSERT INTO playlists VALUES (3, 'Warmup', 'playlist', '{\"x\": 1}', 0, 0, 4, 7)", []).unwrap();
    c.execute("INSERT INTO playlist_tracks VALUES (3, 0, 't2'), (3, 1, 't0')", []).unwrap();
    c.execute("INSERT INTO likes VALUES ('t1', 10), ('t4', 20)", []).unwrap();
}

fn call(core: &Core, m: &str, p: Value) -> Value {
    api::call(core, m, &p).unwrap_or_else(|e| panic!("{m}: {e}"))
}

fn setup() -> (tempfile::TempDir, Core) {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("summit.db");
    legacy(&src);
    let core = Core::open(dir.path().join("summit-core.db")).unwrap();
    call(&core, "legacy.import", json!({"source": src.to_string_lossy(), "library_root": "/lib"}));
    (dir, core)
}

#[test]
fn library_payload_has_the_python_shape() {
    let (_d, core) = setup();
    let lib = call(&core, "app.library", json!({}));
    let tracks = lib["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 6);
    let t0 = &tracks[0];
    assert_eq!(t0["id"], "t0");
    assert_eq!(t0["dur"], 201);
    assert_eq!(t0["no"], 0);
    assert_eq!(t0["audition"], 30.0);
    assert_eq!(t0["added"], 1_700_000_000);
    // rekordbox's BPM and key are the active values after the import.
    assert_eq!(t0["bpm"], 124.5);
    assert_eq!(t0["key"], "8A");
    assert_eq!(tracks[1]["bpm"], 120.0);
    // Map: aligned with tracks; the unmapped track sits at the centre in no region.
    let sp = &lib["spaces"]["clap"];
    assert_eq!(sp["x"].as_array().unwrap().len(), 6);
    assert_eq!(sp["x"][5], 2.0);
    assert_eq!(sp["c"][5], -1);
    assert_eq!(sp["c"][0], 3);
    assert_eq!(lib["clusters"]["clap"][0]["label"], "Deep");
    assert_eq!(lib["families"]["clap"][0]["label"], Value::Null, "auto names are not shown");
    assert_eq!(lib["liked"], json!(["t4", "t1"]));
    let pl = &lib["playlists"][0];
    assert_eq!(pl["name"], "Warmup");
    assert_eq!(pl["ids"], json!(["t2", "t0"]));
    assert_eq!(pl["data"], json!({"x": 1}));
    let folder = lib["folders"][0]["id"].as_i64().unwrap();
    assert_eq!(pl["folder"], folder);
}

#[test]
fn analysis_is_stored_next_to_imported_values() {
    let (_d, core) = setup();
    let id = core.db.read(|c| library::track_id_by_uid(c, "t0")).unwrap().unwrap();
    let g = library::Beatgrid {
        id: 0,
        source: "analyzed".into(),
        imported_from: None,
        analyzer_version: Some(1),
        is_active: false,
        bpm: 125.0,
        first_beat_ms: 120.0,
        beats_per_bar: 4,
        markers: vec![],
        confidence: Some(0.9),
        static_grid: None,
    };
    let (_, active) = core.db.write(|c| library::put_grid(c, id, "analyzed", &g)).unwrap();
    assert!(!active, "an analysis never replaces the imported (rekordbox) BPM");
    let t = core.db.read(|c| library::track(c, id)).unwrap().unwrap();
    assert_eq!(t.row.bpm, Some(124.5));
    // The user chooses Summit's analysis: it becomes active.
    call(&core, "grid.reset", json!({"id": id}));
    let t = core.db.read(|c| library::track(c, id)).unwrap().unwrap();
    assert_eq!(t.row.bpm, Some(125.0));
    let r = call(&core, "db.report", json!({}));
    assert_eq!(r["bpm_sources"]["analysis_stored"], 1);
}

#[test]
fn playlists_and_folders_edit_like_the_service() {
    let (_d, core) = setup();
    let pl = call(&core, "app.playlists", json!({}))[0].clone();
    let id = pl["id"].as_i64().unwrap();
    let v = pl["version"].as_i64().unwrap();
    let up = call(&core, "app.playlist.update", json!({"id": id, "ids": ["t0", "t2", "nope"], "name": "Warm", "base": v}));
    assert_eq!(up["ids"], json!(["t0", "t2"]));
    assert_eq!(up["version"], v + 1);
    let stale = call(&core, "app.playlist.update", json!({"id": id, "name": "x", "base": v}));
    assert_eq!(stale["conflict"], true);
    let new = call(&core, "app.playlist.create", json!({"name": "New", "ids": ["t5"], "folder": 0}));
    assert_eq!(new["version"], 1);
    let f = call(&core, "app.folder.create", json!({"name": "Sub", "parent": pl["folder"]}));
    let fid = f["id"].as_i64().unwrap();
    assert!(api::call(&core, "app.folder.update", &json!({"id": pl["folder"], "parent": fid})).is_err(), "no cycles");
    call(&core, "app.playlist.update", json!({"id": new["id"], "folder": fid}));
    call(&core, "app.folder.delete", json!({"id": fid}));
    let moved = call(&core, "app.playlists", json!({}));
    let n = moved.as_array().unwrap().iter().find(|p| p["id"] == new["id"]).unwrap();
    assert_eq!(n["folder"], pl["folder"], "a deleted folder's playlists move up");
    call(&core, "app.playlist.delete", json!({"id": new["id"]}));
    assert_eq!(call(&core, "app.playlists", json!({})).as_array().unwrap().len(), 1);
}

#[test]
fn likes_plays_cues_info_genres() {
    let (_d, core) = setup();
    call(&core, "app.like", json!({"id": "t0", "liked": true}));
    assert_eq!(call(&core, "app.library", json!({}))["liked"][0], "t0");
    call(&core, "app.play", json!({"id": "t0", "secs": 31.25, "client": "mac"}));
    let c = call(&core, "app.cues.put", json!({"id": "t0", "cue_point": 1.5, "hotcues": [null, 10.0, null, null, null, null, null, null]}));
    assert_eq!(c["cue_point"], 1.5);
    assert_eq!(c["hotcues"][1], 10.0);
    let p = call(&core, "app.perform_track", json!({"id": "t0"}));
    assert_eq!((p["lufs"].as_f64(), p["true_peak_db"].as_f64()), (Some(-9.0), Some(-0.5))); // for the automatic gain
    assert_eq!(p["bpm"], 124.5);
    assert_eq!(p["exists"], false);
    assert_eq!(p["hotcues"][1], 10.0);
    // Memory cues: replaced only when sent, sorted, deduplicated, user source; hot cues untouched.
    let hot = json!([null, 10.0, null, null, null, null, null, null]);
    let c = call(&core, "app.cues.put", json!({"id": "t0", "cue_point": 1.5, "hotcues": hot, "memory": [40.0, 12.5, 12.51]}));
    assert_eq!(c["memory"], json!([12.5, 40.0]));
    assert_eq!(c["hotcues"][1], 10.0);
    let c = call(&core, "app.cues.put", json!({"id": "t0", "cue_point": 1.5, "hotcues": hot}));
    assert_eq!(c["memory"], json!([12.5, 40.0]), "kept when not sent");
    assert_eq!(call(&core, "app.perform_track", json!({"id": "t0"}))["memory"], json!([12.5, 40.0]));
    let c = call(&core, "app.cues.put", json!({"id": "t0", "cue_point": 1.5, "hotcues": hot, "memory": [40.0]}));
    assert_eq!(c["memory"], json!([40.0]));
    let i = call(&core, "app.track_info", json!({"id": "t0"}));
    assert_eq!(i["track"]["file"], "/lib/Artist/Album/00 Song.mp3");
    assert_eq!(i["loudness"]["median"], -10.0);
    assert_eq!(i["loudness"]["trim"], -1.0);
    assert_eq!(call(&core, "app.genres", json!({}))["t0"], "Tech House");
    assert_eq!(call(&core, "app.genres", json!({}))["t1"], "House");
    call(&core, "app.rename_region", json!({"space": "clap", "cluster": 1, "label": "Warm", "level": "family"}));
    assert_eq!(call(&core, "app.library", json!({}))["families"]["clap"][0]["label"], "Warm");
    assert_eq!(call(&core, "app.search", json!({"q": "song 3"})), json!(["t3"]));
    let q = call(&core, "analysis.queue_missing", json!({}));
    // 6 tracks × (beatgrid, key, waveform, structure = sections + auto cues) + loudness for the 4 without an
    // imported measurement.
    assert_eq!(q["queued"], 6 * 4 + 4);
    call(&core, "settings.set", json!({"key": "k", "value": {"a": 1}}));
    assert_eq!(call(&core, "settings.get", json!({"key": "k"})), json!({"a": 1}));
}

#[test]
fn perform_track_gives_static_and_dynamic_grids() {
    // [sync] Both analysed grids in one row; the imported (rekordbox) grid stays active and is the
    // static grid; the analysed tempo map is the dynamic one; the track remembers its choice.
    let (_d, core) = setup();
    let id = core.db.read(|c| library::track_id_by_uid(c, "t0")).unwrap().unwrap();
    let m = |ms: f64, bpm: f32, b: u8, f: u8| library::TempoMarker { position_ms: ms, bpm, beat_in_bar: b, flags: f };
    let g = library::Beatgrid {
        id: 0,
        source: "analyzed".into(),
        imported_from: None,
        analyzer_version: Some(2),
        is_active: false,
        bpm: 124.0,
        first_beat_ms: 100.0,
        beats_per_bar: 4,
        markers: vec![m(100.0, 124.0, 1, 0), m(60_100.0, 125.0, 1, library::MARKER_UNSURE)],
        confidence: Some(0.8),
        static_grid: Some(library::StaticGrid { bpm: 124.4, first_beat_ms: 98.0, confidence: Some(0.7) }),
    };
    core.db.write(|c| library::put_grid(c, id, "analyzed", &g)).unwrap();
    let back = core.db.read(|c| library::grids(c, id)).unwrap();
    let a = back.iter().find(|x| x.source == "analyzed").unwrap();
    assert_eq!(a.static_grid, g.static_grid, "static grid stored next to the dynamic one");
    let p = call(&core, "app.perform_track", json!({"id": "t0"}));
    assert_eq!(p["sync_grid"], "static");
    assert_eq!(p["grids"]["static"]["bpm"], 124.4, "[onebar] the import is a BPM without a beat 1: the analysis' own static grid");
    assert_eq!(p["grids"]["static"]["first_beat"], 0.098);
    assert_eq!(p["bpm"], 124.5, "the shown BPM stays the one the user knows");
    assert_eq!(p["grids"]["dynamic"]["markers"].as_array().unwrap().len(), 2);
    assert_eq!(p["grids"]["dynamic"]["markers"][1]["flags"], 4);
    assert_eq!(p["grids"]["dynamic"]["markers"][1]["time"], 60.1);
    // Analysed grid active: its own static grid.
    call(&core, "grid.reset", json!({"id": id}));
    let p = call(&core, "app.perform_track", json!({"id": "t0"}));
    assert_eq!(p["grids"]["static"]["bpm"], 124.4);
    assert_eq!(p["grids"]["static"]["source"], "analyzed_static");
    // Remembered per track, then the app default.
    call(&core, "app.perform_sync_grid", json!({"id": "t0", "mode": "dynamic"}));
    let p = call(&core, "app.perform_track", json!({"id": "t0"}));
    assert_eq!((p["sync_grid"].as_str(), p["sync_grid_remembered"].as_bool()), (Some("dynamic"), Some(true)));
    assert_eq!(p["grids"]["mode"], "dynamic");
    call(&core, "app.perform_sync_grid", json!({"id": "t0", "mode": null}));
    call(&core, "settings.set", json!({"key": "perform.sync_grid", "value": "dynamic"}));
    let p = call(&core, "app.perform_track", json!({"id": "t0"}));
    assert_eq!((p["sync_grid"].as_str(), p["sync_grid_remembered"].as_bool()), (Some("dynamic"), Some(false)));
    assert!(api::call(&core, "app.perform_sync_grid", &json!({"id": "t0", "mode": "wobbly"})).is_err());
    // A user's constant grid wins: no dynamic grid offered.
    let mut u = g.clone();
    u.markers.clear();
    u.static_grid = None;
    core.db.write(|c| library::put_grid(c, id, "user", &u)).unwrap();
    let p = call(&core, "app.perform_track", json!({"id": "t0"}));
    assert!(p["grids"]["dynamic"].is_null());
    assert_eq!(p["grids"]["static"]["source"], "user");
}

/// [onebar] One rule for which beats and bars count: decks, the lighting reference and the lock all follow it, and
/// no stored row changes.
#[test]
fn a_bpm_without_a_beat_1_never_counts_the_bars() {
    let (_d, core) = setup();
    let id = core.db.read(|c| library::track_id_by_uid(c, "t0")).unwrap().unwrap();
    let grid = |bpm: f64, first: f64, conf: f64| library::Beatgrid {
        id: 0, source: "analyzed".into(), imported_from: None, analyzer_version: Some(3), is_active: false, bpm, first_beat_ms: first,
        beats_per_bar: 4, markers: vec![], confidence: Some(conf), static_grid: None,
    };
    let put = |g: &library::Beatgrid, src: &str| core.db.write(|c| library::put_grid(c, id, src, g)).unwrap();
    let deck = || call(&core, "app.perform_track", json!({"id": "t0"}))["grids"].clone();
    let light = || core.db.read(|c| summit_core::dropsync::sync_refs(c, &["t0".to_string()])).unwrap()["t0"]["grid"].clone();
    let rows = || core.db.read(|c| library::grids(c, id)).unwrap();
    // only the import's BPM: its beats start at 0:00, and the deck is told to say so
    let g = deck();
    assert_eq!((g["static"]["bpm"].as_f64(), g["static"]["first_beat"].as_f64()), (Some(124.5), Some(0.0)));
    assert_eq!((g["why"].as_str(), g["check"].as_bool()), (Some("no_beat1"), Some(true)));
    // measured beats: tempo and first beat both from the analysis; the import stays the active row, untouched
    put(&grid(124.48, 210.0, 0.9), "analyzed");
    let before = rows();
    let g = deck();
    assert_eq!((g["static"]["bpm"].as_f64(), g["static"]["first_beat"].as_f64()), (Some(124.48), Some(0.21)));
    assert_eq!((g["why"].as_str(), g["check"].as_bool(), g["known_bpm"].as_f64()), (Some("analyzed"), Some(false), Some(124.5)));
    assert_eq!(light()["first_beat_ms"], 210.0, "the lighting compares with the grid the deck plays");
    assert_eq!(rows(), before);
    assert!(before.iter().any(|r| r.source == "imported" && r.is_active));
    // low confidence, and another tempo: used, but marked to be checked
    put(&grid(124.48, 210.0, 0.2), "analyzed");
    assert_eq!((deck()["why"].as_str(), deck()["check"].as_bool()), (Some("analyzed"), Some(true)));
    put(&grid(140.0, 210.0, 0.9), "analyzed");
    assert_eq!((deck()["why"].as_str(), deck()["check"].as_bool()), (Some("tempo"), Some(true)));
    assert_eq!((deck()["static"]["bpm"].as_f64(), deck()["static"]["first_beat"].as_f64()), (Some(140.0), Some(0.21)));
    // locking what the deck shows keeps what the deck shows
    put(&grid(124.48, 210.0, 0.9), "analyzed");
    core.db.write(|c| library::set_grid_locked(c, id, true)).unwrap();
    let g = deck();
    assert_eq!((g["static"]["source"].as_str(), g["static"]["first_beat"].as_f64(), g["why"].as_str()), (Some("user"), Some(0.21), Some("user")));
    // the user's grid wins, wherever it starts
    put(&grid(124.0, 0.0, 0.9), "user");
    assert_eq!((deck()["static"]["first_beat"].as_f64(), deck()["why"].as_str(), deck()["check"].as_bool()), (Some(0.0), Some("user"), Some(false)));
    assert_eq!(light()["source"], "user");
}

/// [onebar] An analysis at double or half the known BPM keeps the BPM the user knows and the measured beats.
#[test]
fn the_known_bpm_keeps_its_octave() {
    let m = |t: f64, bpm: f32, b: u8| library::TempoMarker { position_ms: t, bpm, beat_in_bar: b, flags: 0 };
    let row = |source: &str, active: bool, bpm: f64, first: f64, markers: Vec<library::TempoMarker>| library::Beatgrid {
        id: 0, source: source.into(), imported_from: None, analyzer_version: None, is_active: active, bpm, first_beat_ms: first, beats_per_bar: 4,
        static_grid: (!markers.is_empty()).then_some(library::StaticGrid { bpm, first_beat_ms: first, confidence: None }), markers, confidence: Some(0.9),
    };
    // analysed at 60 (beats every 1000 ms), known as 120: 500 ms beats, the downbeats stay downbeats
    let up = library::played_grid(&[row("imported", true, 120.0, 0.0, vec![]), row("analyzed", false, 60.0, 100.0, vec![m(100.0, 60.0, 1), m(2100.0, 60.0, 3)])]).unwrap();
    assert_eq!((up.why, up.check, up.grid.bpm, up.grid.first_beat_ms), ("octave", true, 120.0, 100.0));
    assert_eq!(up.grid.static_grid.unwrap().bpm, 120.0);
    assert_eq!(up.grid.markers, vec![m(100.0, 120.0, 1), m(2100.0, 120.0, 1)]);
    // analysed at 160 (375 ms), known as 80: every other beat; a marker on an odd beat moves one on
    let down = library::played_grid(&[row("imported", true, 80.0, 0.0, vec![]), row("analyzed", false, 160.0, 100.0, vec![m(100.0, 160.0, 1), m(1225.0, 160.0, 4), m(3100.0, 160.0, 1)])]).unwrap();
    assert_eq!((down.why, down.grid.bpm), ("octave", 80.0));
    // A pick-up beat before the first bar line: that bar line stays one at half speed.
    let pick = library::played_grid(&[row("imported", true, 80.0, 0.0, vec![]), row("analyzed", false, 160.0, 400.0, vec![m(25.0, 160.0, 4), m(400.0, 160.0, 1), m(775.0, 160.0, 2), m(1150.0, 160.0, 3)])]).unwrap();
    assert_eq!(pick.grid.markers.iter().map(|m| (m.position_ms, m.beat_in_bar)).collect::<Vec<_>>(), [(400.0, 1), (1150.0, 2)]);
    assert_eq!(down.grid.markers, vec![m(100.0, 80.0, 1), m(1600.0, 80.0, 3), m(3100.0, 80.0, 1)]);
}

/// [onebar] The Beat 1 inbox: what is asked, the answer as the user's grid and a truth, and an exact undo.
#[test]
fn beat_1_answers_are_the_users_grid_and_undo_exactly() {
    let (_d, core) = setup();
    let ids: Vec<i64> = (0..6).map(|i| core.db.read(|c| library::track_id_by_uid(c, &format!("t{i}"))).unwrap().unwrap()).collect();
    core.db.write(|c| { c.execute("UPDATE files SET status = 'ok'", [])?; Ok(()) }).unwrap();
    let g = |bpm: f64, conf: f64| library::Beatgrid {
        id: 0, source: "analyzed".into(), imported_from: None, analyzer_version: Some(3), is_active: false, bpm, first_beat_ms: 1300.0,
        beats_per_bar: 4, markers: vec![], confidence: Some(conf), static_grid: None,
    };
    // t0 sure; t1 unsure and played; t2 another tempo; t3 unsure, never played
    for (i, bpm, conf) in [(0, 124.5, 0.9), (1, 120.0, 0.2), (2, 90.0, 0.9), (3, 120.0, 0.2)] {
        core.db.write(|c| library::put_grid(c, ids[i], "analyzed", &g(bpm, conf))).unwrap();
    }
    core.db.write(|c| { c.execute("INSERT INTO plays (track_id, at) VALUES (?, 1)", [ids[1]])?; Ok(()) }).unwrap();
    let q = call(&core, "grid.checks", json!({}));
    let order: Vec<_> = q["items"].as_array().unwrap().iter().map(|x| (x["uid"].as_str().unwrap().to_string(), x["reason"].as_str().unwrap().to_string())).collect();
    let want: Vec<(String, String)> = [("t2", "tempo"), ("t1", "unsure"), ("t3", "unsure")].map(|(a, b)| (a.into(), b.into())).to_vec();
    assert_eq!(order, want, "tempo first, then most played");
    assert_eq!((q["total"].as_i64(), q["answered"].as_i64()), (Some(3), Some(0)));
    let (tempo, bar) = (&q["items"][0], &q["items"][1]);
    assert_eq!((tempo["this"]["bpm"].as_f64(), tempo["that"]["bpm"].as_f64()), (Some(90.0), Some(120.0)));
    // the other answer to an unsure bar line: half a bar away
    assert_eq!((bar["this"]["first_beat_ms"].as_f64(), bar["that"]["first_beat_ms"].as_f64()), (Some(1300.0), Some(300.0)));

    let all = || core.db.read(|c| Ok((library::grids(c, ids[1])?, library::track(c, ids[1])?.map(|t| (t.grid_locked, t.row.bpm, t.bpm_source))))).unwrap();
    let before = all();
    call(&core, "grid.answer", json!({"uid": "t1", "grid": bar["that"], "how": "that", "reason": bar["reason"], "this": bar["this"], "that": bar["that"]}));
    let deck = call(&core, "app.perform_track", json!({"id": "t1"}));
    assert_eq!((deck["grids"]["static"]["first_beat"].as_f64(), deck["grids"]["static"]["source"].as_str()), (Some(0.3), Some("user")));
    let q = call(&core, "grid.checks", json!({}));
    assert_eq!((q["total"].as_i64(), q["answered"].as_i64()), (Some(2), Some(1)));
    let t = call(&core, "grid.truth", json!({}));
    assert_eq!(t["tracks"].as_array().unwrap().len(), 1);
    assert_eq!((t["tracks"][0]["truth"]["first_beat_ms"].as_f64(), t["tracks"][0]["was"]["first_beat_ms"].as_f64(), t["tracks"][0]["now"]["first_beat_ms"].as_f64()), (Some(300.0), Some(1300.0), Some(1300.0)));

    call(&core, "grid.unanswer", json!({"uid": "t1"}));
    assert_eq!(all(), before);
    assert_eq!(call(&core, "grid.checks", json!({}))["total"], 3);
    assert_eq!(call(&core, "grid.truth", json!({}))["tracks"], json!([]));
}

/// [swlib] Undoing an unlike sends the old time back: the song keeps its place in Liked.
#[test]
fn undone_unlike_keeps_its_place() {
    let (_d, core) = setup();
    let first = call(&core, "app.library", json!({}))["liked"].clone();
    for (id, at) in [("t0", 3000), ("t1", 2000), ("t3", 1000)] {
        call(&core, "app.like", json!({"id": id, "liked": false}));
        call(&core, "app.like", json!({"id": id, "liked": true, "at": at}));
    }
    let order = || call(&core, "app.library", json!({}))["liked"].clone();
    let before = order();
    let r = call(&core, "app.like", json!({"id": "t1", "liked": false}));
    assert_eq!(r["at"], 2000, "{first}");
    assert_ne!(order(), before);
    call(&core, "app.like", json!({"id": "t1", "liked": true, "at": r["at"]}));
    assert_eq!(order(), before);
}

/// [swlib] Undo of an edit to a playlist that follows rekordbox sends the mark for the version it makes: it follows again.
#[test]
fn undo_can_restore_a_rekordbox_mirror() {
    let (_d, core) = setup();
    let data = |v: i64| json!({"rekordbox": ["Micros"], "key": "k", "total": 1, "v": v});
    let id = call(&core, "app.playlist.create", json!({"name": "Micros", "ids": ["t0"], "data": data(1)}))["id"].clone();
    let get = || call(&core, "app.playlists", json!({})).as_array().unwrap().iter().find(|p| p["id"] == id).unwrap().clone();
    assert_eq!((get()["version"].as_i64(), get()["data"]["v"].as_i64()), (Some(1), Some(1)));
    call(&core, "app.playlist.update", json!({"id": id, "ids": ["t0", "t1"], "base": 1}));
    assert_eq!((get()["version"].as_i64(), get()["data"]["v"].as_i64()), (Some(2), Some(1)), "edited by hand");
    call(&core, "app.playlist.update", json!({"id": id, "ids": ["t0"], "base": 2, "data": data(3)}));
    assert_eq!((get()["version"].as_i64(), get()["data"]["v"].as_i64()), (Some(3), Some(3)), "follows again");
}

/// [onebar] One skipped beat in an analysed grid throws a plain constant fit off for the whole song: STATIC then takes
/// the tempo and beat 1 of the long steady part. A stored fit that is fine is left alone, and nothing is written.
#[test]
fn one_skipped_beat_does_not_spoil_static() {
    let m = |t: f64, b: usize| library::TempoMarker { position_ms: t, bpm: 125.0, beat_in_bar: (b % 4 + 1) as u8, flags: 0 };
    // 480 ms beats, downbeat at 500; after beat 100 the tracker slips by a third of a beat, for good
    let markers: Vec<_> = (0..500).map(|i| m(500.0 + i as f64 * 480.0 - if i < 100 { 160.0 } else { 0.0 }, i)).collect();
    let row = |fit: f64| library::Beatgrid {
        id: 0, source: "analyzed".into(), imported_from: None, analyzer_version: Some(3), is_active: true, bpm: 125.0, first_beat_ms: 340.0, beats_per_bar: 4,
        markers: markers.clone(), confidence: Some(0.9), static_grid: Some(library::StaticGrid { bpm: 124.93, first_beat_ms: 300.0, confidence: Some(fit) }),
    };
    let s = library::played_grid(&[row(0.06)]).unwrap().grid.static_grid.unwrap();
    assert!((s.bpm - 125.0).abs() < 0.001 && (s.first_beat_ms - 500.0).abs() < 1.0 && (s.confidence.unwrap() - 0.8).abs() < 0.01, "{s:?}");
    assert_eq!(library::played_grid(&[row(0.7)]).unwrap().grid.static_grid.unwrap().bpm, 124.93);
    // no steady part (the tempo wanders): what is stored stays
    let mut t = 0.0;
    let wander: Vec<_> = (0..400).map(|i| { t += 480.0 + 40.0 * (i as f64 / 9.0).sin(); m(t, i) }).collect();
    let g = library::Beatgrid { markers: wander, ..row(0.06) };
    assert_eq!(library::played_grid(&[g]).unwrap().grid.static_grid.unwrap().bpm, 124.93);
}

/// L25: a deck loaded before a re-analysis sends the old automatic cues back with the user's new one: only the new
/// one becomes the user's, and the new automatic cues stay.
#[test]
fn a_deck_loaded_before_a_reanalysis_keeps_no_old_auto_cues() {
    let (_d, core) = setup();
    let id: i64 = core.db.read(|c| Ok(c.query_row("SELECT id FROM tracks WHERE uid = 't0'", [], |r| r.get(0))?)).unwrap();
    let cue = |kind: &str, slot: Option<i64>, ms: f64| library::Cue { id: 0, kind: kind.into(), slot, start_ms: ms, end_ms: None, name: None, color: None, source: "analyzed".into() };
    core.db.write(|c| library::put_auto_cues(c, id, &[cue("hot", Some(0), 1000.0), cue("hot", Some(1), 30000.0), cue("memory", None, 60000.0)])).unwrap();
    core.db.write(|c| library::put_auto_cues(c, id, &[cue("hot", Some(0), 1200.0), cue("hot", Some(1), 30000.0), cue("memory", None, 60300.0)])).unwrap();
    core.db
        .write(|c| compat_put(c, json!({"cue_point": 1.0, "hotcues": [1.0, 30.0, 45.0], "memory": [60.0, 90.0]})))
        .unwrap();
    let rows: Vec<(String, Option<i64>, f64, String)> = core
        .db
        .read(|c| {
            Ok(c.prepare("SELECT kind, slot, start_ms, source FROM cues WHERE track_id = ? AND end_ms IS NULL AND kind <> 'load' ORDER BY kind, start_ms")?
                .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<Result<_, _>>()?)
        })
        .unwrap();
    let want = [("hot", Some(0), 1200.0, "analyzed"), ("hot", Some(1), 30000.0, "analyzed"), ("hot", Some(2), 45000.0, "user"), ("memory", None, 60300.0, "analyzed"), ("memory", None, 90000.0, "user")];
    assert_eq!(rows.iter().map(|r| (r.0.as_str(), r.1, r.2, r.3.as_str())).collect::<Vec<_>>(), want);
}

fn compat_put(c: &Connection, p: Value) -> summit_core::Result<Value> {
    summit_core::compat::put_perform_cues(c, "t0", &p)
}

/// P33: what remembers a playlist by its id (an export target) still means it after Delete and Undo.
#[test]
fn an_undone_delete_keeps_what_the_exports_remember() {
    let (_d, core) = setup();
    let ids = |core: &Core| -> Vec<i64> {
        let s: String = core.db.read(|c| Ok(c.query_row("SELECT json_extract(settings, '$.playlists') FROM export_targets", [], |r| r.get(0))?)).unwrap();
        serde_json::from_str(&s).unwrap()
    };
    let new = |name: &str, was: Option<i64>| call(&core, "app.playlist.create", json!({"name": name, "ids": ["t5"], "was": was}))["id"].as_i64().unwrap();
    let other = new("Other", None);
    let id = new("Set", None);
    core.db
        .write(|c| Ok(c.execute("INSERT INTO export_targets (kind, name, settings) VALUES ('device_usb', 'S', ?)", [json!({"playlists": [other, id]}).to_string()])?))
        .unwrap();
    call(&core, "app.playlist.delete", json!({"id": id}));
    assert_eq!(new("Set", Some(id)), id, "the id is still free");
    assert_eq!(ids(&core), [other, id]);
    call(&core, "app.playlist.delete", json!({"id": id}));
    let taken = new("New one", Some(id));
    let back = new("Set", Some(id));
    assert_eq!(taken, id);
    assert_ne!(back, id);
    assert_eq!(ids(&core), [other, back], "the export follows it");
    let f = call(&core, "app.folder.create", json!({"name": "F"}))["id"].as_i64().unwrap();
    call(&core, "app.folder.delete", json!({"id": f}));
    assert_eq!(call(&core, "app.folder.create", json!({"name": "F", "was": f}))["id"], f);
}
