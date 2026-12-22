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
    assert_eq!(p["grids"]["static"]["bpm"], 124.5, "the active imported grid is the static grid");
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
