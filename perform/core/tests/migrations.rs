use summit_core::db::{self, Db};

#[test]
fn fresh_database_migrates_and_reopens() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("core.db");
    {
        let db = Db::open(&path).unwrap();
        db.read(|c| {
            let v: u32 = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
            assert_eq!(v, db::schema_version());
            let mode: String = c.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
            assert_eq!(mode, "wal");
            let fk: i64 = c.query_row("PRAGMA foreign_keys", [], |r| r.get(0))?;
            assert_eq!(fk, 1);
            for t in [
                "tracks",
                "files",
                "watch_folders",
                "beatgrids",
                "track_keys",
                "waveforms",
                "segments",
                "cues",
                "playlists",
                "playlist_items",
                "likes",
                "plays",
                "sets",
                "tags",
                "track_tags",
                "embeddings",
                "map_points",
                "venues",
                "fixtures",
                "shows",
                "scenes",
                "cue_stacks",
                "controllers",
                "controller_mappings",
                "devices",
                "changes",
                "export_targets",
                "analysis_state",
                "tracks_fts",
            ] {
                let n: i64 = c.query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE name = ?",
                    [t],
                    |r| r.get(0),
                )?;
                assert_eq!(n, 1, "table {t}");
            }
            let fkc: Vec<String> = c
                .prepare("PRAGMA foreign_key_check")?
                .query_map([], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            assert!(fkc.is_empty());
            Ok(())
        })
        .unwrap();
    }
    // Reopen: nothing re-applied.
    let db = Db::open(&path).unwrap();
    let n: i64 = db
        .read(|c| Ok(c.query_row("SELECT COUNT(*) FROM schema_migrations", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(n as usize, db::MIGRATIONS.len());
    let ok: String = db
        .read(|c| Ok(c.query_row("PRAGMA integrity_check", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(ok, "ok");
}

#[test]
fn newer_schema_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("core.db");
    drop(Db::open(&path).unwrap());
    let c = rusqlite::Connection::open(&path).unwrap();
    c.execute(
        "INSERT INTO schema_migrations VALUES (999, 'future', 0)",
        [],
    )
    .unwrap();
    drop(c);
    assert!(Db::open(&path).is_err());
}

#[test]
fn change_log_and_cascades() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path().join("core.db")).unwrap();
    db.write(|c| {
        c.execute("INSERT INTO tracks (uid, title, added_at, updated_at) VALUES ('t1', 'A', 0, 0)", [])?;
        c.execute("INSERT INTO likes VALUES (1, 0)", [])?;
        c.execute("INSERT INTO cues (track_id, kind, slot, start_ms, created_at, updated_at) VALUES (1, 'hot', 0, 1000, 0, 0)", [])?;
        Ok(())
    })
    .unwrap();
    // A hot cue needs a slot; a memory cue must not have one.
    assert!(db.write(|c| Ok(c.execute("INSERT INTO cues (track_id, kind, start_ms, created_at, updated_at) VALUES (1, 'hot', 1, 0, 0)", [])?)).is_err());
    let (rows, cursor) = db
        .read(|c| summit_core::library::changes_since(c, 0, 100))
        .unwrap();
    assert_eq!(rows.len(), 2); // track + like
    assert!(cursor > 0);
    db.write(|c| Ok(c.execute("DELETE FROM tracks WHERE id = 1", [])?))
        .unwrap();
    let left: i64 = db
        .read(|c| {
            Ok(c.query_row(
                "SELECT (SELECT COUNT(*) FROM likes) + (SELECT COUNT(*) FROM cues)",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(left, 0);
    let (rows, _) = db
        .read(|c| summit_core::library::changes_since(c, cursor, 100))
        .unwrap();
    assert!(rows.iter().any(|(e, _, op)| e == "track" && op == "delete"));
}
