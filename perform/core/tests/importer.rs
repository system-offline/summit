//! Legacy importer against a synthetic database in the Python app's schema (src/summit/db.py).
use rusqlite::{params, Connection};
use summit_core::library::{self, ListQuery};
use summit_core::{legacy, Core};

fn legacy_db(path: &std::path::Path) {
    let c = Connection::open(path).unwrap();
    c.execute_batch(
        "CREATE TABLE tracks (id TEXT PRIMARY KEY, path TEXT UNIQUE NOT NULL, hash TEXT, artist TEXT, title TEXT, album TEXT, genre TEXT,
           duration REAL, format TEXT, size INTEGER, mtime REAL, bpm REAL, key TEXT, audition REAL, added_at REAL, missing INTEGER DEFAULT 0, year INTEGER);
         CREATE TABLE vectors (track_id TEXT, kind TEXT, vec BLOB NOT NULL, PRIMARY KEY (track_id, kind));
         CREATE TABLE clap_windows (track_id TEXT, idx INTEGER, offset REAL, vec BLOB NOT NULL, PRIMARY KEY (track_id, idx));
         CREATE TABLE layouts (space TEXT, track_id TEXT, x REAL, y REAL, cluster INTEGER, family INTEGER, PRIMARY KEY (space, track_id));
         CREATE TABLE layouts3d (space TEXT, track_id TEXT, x REAL, y REAL, z REAL, PRIMARY KEY (space, track_id));
         CREATE TABLE clusters (space TEXT, cluster INTEGER, label TEXT, label_source TEXT DEFAULT 'auto', family INTEGER, PRIMARY KEY (space, cluster));
         CREATE TABLE families (space TEXT, family INTEGER, label TEXT, label_source TEXT DEFAULT 'auto', PRIMARY KEY (space, family));
         CREATE TABLE playlists (id INTEGER PRIMARY KEY, name TEXT, kind TEXT DEFAULT 'playlist', data TEXT, created_at REAL, updated_at REAL, version INTEGER DEFAULT 0, folder_id INTEGER);
         CREATE TABLE playlist_tracks (playlist_id INTEGER, position INTEGER, track_id TEXT, PRIMARY KEY (playlist_id, position));
         CREATE TABLE folders (id INTEGER PRIMARY KEY, name TEXT, parent_id INTEGER, created_at REAL, updated_at REAL);
         CREATE TABLE likes (track_id TEXT PRIMARY KEY, created_at REAL);
         CREATE TABLE plays (track_id TEXT, at REAL, client TEXT, secs REAL);
         CREATE TABLE skipped (path TEXT PRIMARY KEY, size INTEGER, mtime REAL);
         CREATE TABLE loudness (track_id TEXT PRIMARY KEY, lufs REAL, peak REAL, lra REAL, mtime REAL, at REAL, error TEXT);
         CREATE TABLE rb_tracks (track_id TEXT PRIMARY KEY, attrs TEXT);
         CREATE TABLE tags (id INTEGER PRIMARY KEY, category TEXT, name TEXT UNIQUE, prompt TEXT, parent TEXT);
         CREATE TABLE track_tags (track_id TEXT, tag_id INTEGER, status TEXT, source TEXT, updated_at REAL, PRIMARY KEY (track_id, tag_id));
         CREATE TABLE perform_cues (track_id TEXT PRIMARY KEY, cue_point REAL, hotcues TEXT, updated_at REAL);",
    )
    .unwrap();
    for i in 0..50 {
        c.execute(
            "INSERT INTO tracks VALUES (?, ?, ?, 'Artist', ?, 'Album', 'House', 200.5, 'mp3', 1000, 1700000000.123456, 124.0, ?, 30.0, 1700000000.0, ?, 2020)",
            params![format!("{i:016x}"), format!("/lib/Artist/Album/{i}.mp3"), format!("h{i}"), format!("Song {i}"),
                    if i % 2 == 0 { "8A" } else { "Am" }, (i == 49) as i64],
        )
        .unwrap();
        c.execute(
            "INSERT INTO vectors VALUES (?, 'clap', ?)",
            params![format!("{i:016x}"), vec![0u8; 2048]],
        )
        .unwrap();
        c.execute(
            "INSERT INTO vectors VALUES (?, 'styles', ?)",
            params![format!("{i:016x}"), vec![0u8; 16]],
        )
        .unwrap();
        c.execute(
            "INSERT INTO layouts VALUES ('clap', ?, 1.0, 2.0, 3, 1)",
            [format!("{i:016x}")],
        )
        .unwrap();
        c.execute(
            "INSERT INTO layouts3d VALUES ('clap', ?, 1.0, 2.0, 3.0)",
            [format!("{i:016x}")],
        )
        .unwrap();
        c.execute(
            "INSERT INTO loudness VALUES (?, -9.5, -0.3, 6.0, 0, 1700000000, NULL)",
            [format!("{i:016x}")],
        )
        .unwrap();
    }
    c.execute_batch(
        "INSERT INTO clusters VALUES ('clap', 3, 'Warm house', 'user', 1), ('clap', 4, 'auto name', 'auto', 1);
         INSERT INTO families VALUES ('clap', 1, NULL, 'auto');
         INSERT INTO folders VALUES (1, 'Sets', NULL, 0, 0), (2, 'Old', 1, 0, 0);
         INSERT INTO playlists VALUES (1, 'Warmup', 'playlist', NULL, 0, 0, 3, 2), (2, 'Loose', 'playlist', 'null', 0, 0, 0, NULL);
         INSERT INTO playlist_tracks VALUES (1, 0, '0000000000000003'), (1, 1, '0000000000000001'), (1, 2, 'gone'), (2, 0, '0000000000000002');
         INSERT INTO likes VALUES ('0000000000000001', 1700000000), ('0000000000000002', 1700000001);
         INSERT INTO plays VALUES ('0000000000000001', 1700000000, 'desktop', 30.2);
         INSERT INTO skipped VALUES ('/lib/stinger.wav', 10, 1.0);
         INSERT INTO rb_tracks VALUES ('0000000000000001', '{\"Label\": \"Defected\", \"Remixer\": \"X\"}');
         INSERT INTO tags VALUES (1, 'Genre', 'House', 'house music', NULL), (2, 'Genre', 'Deep House', NULL, 'House'), (3, 'Feel', 'swung', NULL, NULL),
                                 (4, 'Vocals', 'female vocal', NULL, NULL);
         INSERT INTO track_tags VALUES ('0000000000000001', 1, 'confirmed', 'user', 0), ('0000000000000001', 3, 'rejected', 'user', 0),
                                       ('0000000000000002', 2, 'confirmed', 'rule', 0);
         INSERT INTO perform_cues VALUES ('0000000000000001', 1.5, '[2.0, null, 64.25, null, null, null, null, null]', 0);",
    )
    .unwrap();
}

#[test]
fn imports_everything_worth_keeping() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("legacy.db");
    legacy_db(&src);
    let before = std::fs::read(&src).unwrap();
    let core = Core::open(dir.path().join("core.db")).unwrap();
    let rep = legacy::import(
        &core.db,
        &src,
        &legacy::ImportOptions {
            library_root: Some("/lib".into()),
            shows_dir: None,
        },
    )
    .unwrap();
    assert_eq!(
        std::fs::read(&src).unwrap(),
        before,
        "the source is never written"
    );
    let get = |w: &str| {
        rep.counts
            .iter()
            .find(|c| c.0 == w)
            .map(|c| (c.1, c.2))
            .unwrap()
    };
    assert_eq!(get("tracks"), (50, 50));
    assert_eq!(
        get("embeddings"),
        (50, 50),
        "styles vectors are left behind"
    );
    assert_eq!(get("map points"), (50, 50));
    assert_eq!(get("playlists"), (2, 2));
    assert_eq!(
        get("playlist entries"),
        (4, 3),
        "the entry for a deleted track is dropped"
    );
    assert_eq!(get("likes"), (2, 2));
    assert_eq!(get("track tags"), (3, 3));
    assert_eq!(get("cues (perform_cues rows → cues)"), (1, 3));

    core.db
        .read(|c| {
            let one = library::track_id_by_uid(c, "0000000000000001")?.unwrap();
            let t = library::track(c, one)?.unwrap();
            assert_eq!(t.row.label.as_deref(), Some("Defected"));
            assert_eq!(t.remixer.as_deref(), Some("X"));
            assert_eq!(t.row.bpm, Some(124.0));
            assert_eq!(t.bpm_source.as_deref(), Some("imported"));
            assert_eq!(t.row.key.as_deref(), Some("8A"));
            assert_eq!(t.row.lufs, Some(-9.5));
            assert_eq!(t.preview_ms, Some(30000.0));
            assert_eq!(t.row.duration_ms, Some(200500));
            assert!(t.row.liked);
            let cues = library::cues(c, one)?;
            assert_eq!(cues.len(), 3);
            assert!(cues.iter().any(|q| q.kind == "hot" && q.slot == Some(2) && q.start_ms == 64250.0));
            // folder tree: Sets / Old / Warmup
            let tree = library::playlists(c)?;
            let warm = tree.iter().find(|p| p.name == "Warmup").unwrap();
            let old = tree.iter().find(|p| p.name == "Old").unwrap();
            let sets = tree.iter().find(|p| p.name == "Sets").unwrap();
            assert_eq!(warm.parent_id, Some(old.id));
            assert_eq!(old.parent_id, Some(sets.id));
            assert_eq!(warm.version, 3);
            let items = library::list_tracks(c, &ListQuery { playlist_id: Some(warm.id), ..Default::default() })?;
            assert_eq!(items.iter().map(|t| t.uid.as_str()).collect::<Vec<_>>(), ["0000000000000003", "0000000000000001"]);
            // tags: Feel maps to rekordbox's Beat column; parent kept
            let col: String = c.query_row("SELECT rb_column FROM tag_categories WHERE name = 'Feel'", [], |r| r.get(0))?;
            assert_eq!(col, "Beat");
            let parent: String = c.query_row("SELECT p.name FROM tags t JOIN tags p ON p.id = t.parent_id WHERE t.name = 'Deep House'", [], |r| r.get(0))?;
            assert_eq!(parent, "House");
            // map region names: only the user's
            let labels: Vec<Option<String>> = c.prepare("SELECT label FROM map_regions WHERE level = 'cluster' ORDER BY region")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
            assert_eq!(labels, vec![Some("Warm house".to_string()), None]);
            let z: f64 = c.query_row("SELECT z3 FROM map_points LIMIT 1", [], |r| r.get(0))?;
            assert_eq!(z, 3.0);
            let missing: i64 = c.query_row("SELECT COUNT(*) FROM files WHERE status = 'missing'", [], |r| r.get(0))?;
            assert_eq!(missing, 1);
            let skipped: i64 = c.query_row("SELECT COUNT(*) FROM files WHERE status = 'skipped'", [], |r| r.get(0))?;
            assert_eq!(skipped, 1);
            // mtime: float seconds → ns, within the scanner's 2 µs tolerance
            let m: i64 = c.query_row("SELECT mtime_ns FROM files WHERE path = '/lib/Artist/Album/1.mp3'", [], |r| r.get(0))?;
            assert!((m - 1_700_000_000_123_456_000).abs() < 2_000);
            Ok(())
        })
        .unwrap();

    // A second import into the same database is refused.
    assert!(legacy::import(
        &core.db,
        &src,
        &legacy::ImportOptions {
            library_root: None,
            shows_dir: None
        }
    )
    .is_err());
}
