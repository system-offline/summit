//! [library] Smart playlist rules (nesting, NOT, every field), the pairs table, history suggestions, the
//! migration from schema 2, and the speed of a rule query.
use std::time::Instant;

use rusqlite::{params, Connection};
use serde_json::{json, Value};
use summit_core::smart::{self, Ctx};
use summit_core::{library, pairs, Db};

const NOW: i64 = 1_800_000_000_000;
const DAY: i64 = 86_400_000;

fn ctx() -> Ctx {
    Ctx { now_ms: NOW, stems_dir: None }
}

/// Six tracks: (title, genre field, bpm, key, year, format, bitrate, added days ago).
fn fixture(db: &Db) {
    db.write(|c| {
        c.execute("INSERT INTO watch_folders (path, added_at) VALUES ('/m', 0)", [])?;
        let rows = [
            ("House Vocal", "House", 124.0, "8A", 2019, "mp3", 320, 2),
            ("House Acapella", "House", 126.0, "9A", 2021, "aiff", 1411, 40),
            ("Deep Instrumental", "Deep House", 122.0, "8A", 2015, "m4a", 256, 400),
            ("Techno Tool", "Techno", 132.0, "5A", 2022, "wav", 1411, 1),
            ("Pop Song", "Pop", 100.0, "1B", 2001, "m4a", 900, 10),
            ("No Bpm", "Ambient", 0.0, "", 1990, "mp3", 192, 3),
        ];
        for (i, (title, genre, bpm, key, year, fmt, br, ago)) in rows.iter().enumerate() {
            let path = format!("/m/{i}.{fmt}");
            c.execute(
                "INSERT INTO files (folder_id, path, path_key, size, mtime_ns, format, bitrate, status, first_seen_at, last_seen_at) VALUES (1,?,?,100,7,?,?,'ok',0,0)",
                params![path, path, fmt, br],
            )?;
            let f = c.last_insert_rowid();
            c.execute(
                "INSERT INTO tracks (uid, file_id, title, artist, genre, bpm, key, year, added_at, updated_at) VALUES (?,?,?,'A',?,?,?,?,?,0)",
                params![format!("t{}", i + 1), f, title, genre, if *bpm > 0.0 { Some(*bpm) } else { None }, if key.is_empty() { None } else { Some(*key) }, year, NOW - ago * DAY],
            )?;
            c.execute("UPDATE files SET track_id = ? WHERE id = ?", params![c.last_insert_rowid(), f])?;
        }
        // Taxonomy: Genre House > Deep House; Vocals: vocal, acapella.
        c.execute("INSERT INTO tag_categories (id, name, rb_column, position) VALUES (1,'Genre','Genre',1),(2,'Vocals','Components',7)", [])?;
        c.execute("INSERT INTO tags (id, category_id, name, parent_id) VALUES (1,1,'House',NULL),(2,1,'Deep House',1),(3,1,'Techno',NULL),(4,2,'vocal',NULL),(5,2,'acapella',NULL)", [])?;
        let tt = [(1, 1), (2, 1), (3, 2), (4, 3), (1, 4), (2, 5), (5, 4)];
        for (t, g) in tt {
            c.execute("INSERT INTO track_tags (track_id, tag_id, status, source, updated_at) VALUES (?,?,'confirmed','user',0)", [t, g])?;
        }
        // A rejected tag never matches.
        c.execute("INSERT INTO track_tags (track_id, tag_id, status, source, updated_at) VALUES (4,1,'rejected','user',0)", [])?;
        // Plays: t1 tonight (2 h ago), t2 last week, t2 also a preview tonight (doesn't count).
        c.execute("INSERT INTO plays (track_id, at, context) VALUES (1, ?, 'deck'), (2, ?, 'listen'), (2, ?, 'preview'), (2, ?, 'listen')",
                  params![NOW - 2 * 3_600_000, NOW - 7 * DAY, NOW - 3_600_000, NOW - 8 * DAY])?;
        c.execute("INSERT INTO likes (track_id, created_at) VALUES (5, 0)", [])?;
        Ok(())
    })
    .unwrap();
}

fn titles(db: &Db, rules: Value) -> Vec<String> {
    db.read(|c| {
        let ids = smart::evaluate(c, &rules, &ctx())?;
        let mut v: Vec<String> = ids
            .iter()
            .map(|id| c.query_row("SELECT title FROM tracks WHERE id = ?", [id], |r| r.get(0)).unwrap())
            .collect();
        v.sort();
        Ok(v)
    })
    .unwrap()
}

fn leaf(field: &str, extra: Value) -> Value {
    let mut v = json!({"field": field});
    for (k, x) in extra.as_object().unwrap() {
        v[k] = x.clone();
    }
    v
}

#[test]
fn rules_nest_and_negate() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path().join("c.db")).unwrap();
    fixture(&db);
    // House (incl. Deep House under it) AND (vocal OR acapella) AND NOT played tonight.
    let r = json!({"v": 1, "root": {"op": "and", "rules": [
        {"field": "tag", "value": "Genre:House"},
        {"op": "or", "rules": [{"field": "tag", "value": "Vocals:vocal"}, {"field": "tag", "value": "Vocals:acapella"}]},
        {"field": "played_tonight", "not": true},
    ]}});
    assert_eq!(titles(&db, r), vec!["House Acapella"]);
    // Without the NOT: both House vocal tracks.
    let r = json!({"op": "and", "rules": [
        {"field": "tag", "value": "House"},
        {"op": "or", "rules": [{"field": "tag", "value": "vocal"}, {"field": "tag", "value": "acapella"}]},
    ]});
    assert_eq!(titles(&db, r), vec!["House Acapella", "House Vocal"]);
    // Parent tag includes children; a rejected tag doesn't count (Techno Tool has House rejected).
    assert_eq!(titles(&db, json!({"field": "tag", "value": "Genre:House"})), vec!["Deep Instrumental", "House Acapella", "House Vocal"]);
    // NOT on a group.
    let r = json!({"op": "and", "rules": [{"op": "or", "not": true, "rules": [{"field": "tag", "value": "House"}, {"field": "tag", "value": "Techno"}]}]});
    assert_eq!(titles(&db, r), vec!["No Bpm", "Pop Song"]);
    // NOT of a NULL comparison is definite: tracks without BPM are "not 120–130".
    assert_eq!(titles(&db, json!({"field": "bpm", "min": 120, "max": 130, "not": true})), vec!["No Bpm", "Pop Song", "Techno Tool"]);
    // Empty group = everything.
    assert_eq!(titles(&db, json!({"op": "and", "rules": []})).len(), 6);
    // An unfinished rule (nothing picked yet) doesn't narrow.
    assert_eq!(titles(&db, json!({"op": "and", "rules": [{"field": "tag", "value": ""}, {"field": "key", "values": []}]})).len(), 6);
    // A missing tag matches nothing (and its NOT matches everything).
    assert!(titles(&db, json!({"field": "tag", "value": "Genre:Polka"})).is_empty());
    assert_eq!(titles(&db, json!({"field": "tag", "value": "Genre:Polka", "not": true})).len(), 6);
}

#[test]
fn every_field() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path().join("c.db")).unwrap();
    fixture(&db);
    assert_eq!(titles(&db, leaf("bpm", json!({"min": 124, "max": 126}))), vec!["House Acapella", "House Vocal"]);
    assert_eq!(titles(&db, leaf("bpm", json!({"min": 130}))), vec!["Techno Tool"]);
    assert_eq!(titles(&db, leaf("key", json!({"values": ["8a", "5A"]}))), vec!["Deep Instrumental", "House Vocal", "Techno Tool"]);
    assert_eq!(titles(&db, leaf("year", json!({"max": 2001}))), vec!["No Bpm", "Pop Song"]);
    assert_eq!(titles(&db, leaf("added", json!({"days": 5}))), vec!["House Vocal", "No Bpm", "Techno Tool"]);
    assert_eq!(titles(&db, leaf("liked", json!({}))), vec!["Pop Song"]);
    assert_eq!(titles(&db, leaf("plays", json!({"min": 2}))), vec!["House Acapella"]);
    assert_eq!(titles(&db, leaf("plays", json!({"max": 0}))).len(), 4);
    assert_eq!(titles(&db, leaf("last_played", json!({"days": 7.5}))), vec!["House Acapella", "House Vocal"]);
    assert_eq!(titles(&db, leaf("last_played", json!({"never": true}))).len(), 4);
    // The preview an hour ago doesn't make t2 "played tonight".
    assert_eq!(titles(&db, leaf("played_tonight", json!({}))), vec!["House Vocal"]);
    assert_eq!(titles(&db, leaf("file_type", json!({"values": ["AIFF", "wav"]}))), vec!["House Acapella", "Techno Tool"]);
    // Lossless: aiff, wav, and the m4a at 900 kbit/s (ALAC); not the 256 kbit/s AAC.
    assert_eq!(titles(&db, leaf("lossless", json!({}))), vec!["House Acapella", "Pop Song", "Techno Tool"]);
    assert_eq!(titles(&db, leaf("genre", json!({"op": "contains", "value": "house"}))), vec!["Deep Instrumental", "House Acapella", "House Vocal"]);
    assert_eq!(titles(&db, leaf("genre", json!({"op": "is", "value": "house"}))), vec!["House Acapella", "House Vocal"]);
    assert!(titles(&db, leaf("has_show", json!({}))).is_empty());
    assert!(titles(&db, leaf("has_stems", json!({}))).is_empty());
    // Pairs: t1 → t4 confirmed; t2 → t3 only suggested.
    db.write(|c| {
        pairs::put(c, 1, 4, &Default::default())?;
        c.execute("INSERT INTO pairs (uid, from_track_id, to_track_id, status, source, created_at, updated_at) VALUES ('s', 2, 3, 'suggested', 'history', 0, 0)", [])?;
        Ok(())
    })
    .unwrap();
    assert_eq!(titles(&db, leaf("in_pair", json!({}))), vec!["House Vocal", "Techno Tool"]);
    assert_eq!(titles(&db, leaf("in_pair", json!({"value": "t4"}))), vec!["House Vocal"]);
    assert_eq!(titles(&db, leaf("in_pair", json!({"value": "t1"}))), vec!["Techno Tool"]);
    // Unknown fields are refused.
    assert!(db.read(|c| smart::validate(c, &json!({"field": "energy"}))).is_err());
    assert!(db.read(|c| smart::validate(c, &json!({"op": "xor", "rules": []}))).is_err());
}

#[test]
fn has_stems_reads_the_cache() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path().join("c.db")).unwrap();
    fixture(&db);
    let stems = dir.path().join("stems");
    let key = smart::stems_key("/m/3.wav", 100, 7);
    std::fs::create_dir_all(stems.join(&key)).unwrap();
    std::fs::write(stems.join(&key).join("meta.json"), "{}").unwrap();
    // An unfinished separation (no meta.json) doesn't count.
    std::fs::create_dir_all(stems.join(smart::stems_key("/m/0.mp3", 100, 7))).unwrap();
    let cx = Ctx { now_ms: NOW, stems_dir: Some(stems) };
    let ids = db.read(|c| smart::evaluate(c, &json!({"field": "has_stems"}), &cx)).unwrap();
    assert_eq!(ids, vec![4]);
}

#[test]
fn explain_marks_each_line() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path().join("c.db")).unwrap();
    fixture(&db);
    let r = json!({"op": "and", "rules": [
        {"field": "tag", "value": "House"},
        {"op": "or", "rules": [{"field": "tag", "value": "vocal"}, {"field": "tag", "value": "acapella"}]},
        {"field": "played_tonight", "not": true},
    ]});
    // t1: House ✓, (vocal ✓ or acapella ✗) ✓, not played tonight ✗ → root ✗.
    let hits = db.read(|c| smart::explain(c, &r, 1, &ctx())).unwrap();
    assert_eq!(hits, vec![false, true, true, true, false, false]);
}

#[test]
fn smart_playlists_through_the_library_and_app_api() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path().join("c.db")).unwrap();
    fixture(&db);
    let rules = json!({"v": 1, "root": {"op": "and", "rules": [{"field": "bpm", "min": 120, "max": 130}]}});
    let id = db
        .write(|c| summit_core::compat::create_playlist(c, &json!({"name": "Mid", "kind": "smart", "data": {"rules": rules}})))
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    db.read(|c| {
        // Every reader sees the current matches: tree count, track ids (export), the listing, the app's shape.
        let n = library::playlists(c)?.into_iter().find(|p| p.id == id).unwrap();
        assert_eq!((n.kind.as_str(), n.count), ("smart", 3));
        assert_eq!(library::playlist_track_ids(c, id)?.len(), 3);
        let rows = library::list_tracks(c, &library::ListQuery { playlist_id: Some(id), ..Default::default() })?;
        assert_eq!(rows.len(), 3);
        let p = summit_core::compat::playlist(c, id)?;
        assert_eq!(p["kind"], "smart");
        assert_eq!(p["ids"].as_array().unwrap().len(), 3);
        assert_eq!(p["data"]["rules"], rules);
        Ok(())
    })
    .unwrap();
    // Editing the rules changes the tracks; sending ids is refused; bad rules are refused.
    let narrower = json!({"v": 1, "root": {"op": "and", "rules": [{"field": "bpm", "min": 125}]}});
    db.write(|c| summit_core::compat::update_playlist(c, id, &json!({"data": {"rules": narrower}}))).unwrap();
    assert_eq!(db.read(|c| library::playlist_track_ids(c, id)).unwrap().len(), 2);
    assert!(db.write(|c| summit_core::compat::update_playlist(c, id, &json!({"ids": ["t1"]}))).is_err());
    assert!(db.write(|c| summit_core::compat::update_playlist(c, id, &json!({"data": {"rules": {"field": "nope"}}}))).is_err());
    assert!(db.write(|c| library::set_playlist_tracks(c, id, &[1])).is_err());
    // A new playlist's track changes show up without touching the playlist (it's live).
    db.write(|c| {
        c.execute("UPDATE tracks SET bpm = 128 WHERE id = 6", [])?;
        Ok(())
    })
    .unwrap();
    assert_eq!(db.read(|c| library::playlist_track_ids(c, id)).unwrap().len(), 3);
}

#[test]
fn pairs_put_edit_delete_and_restore() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path().join("c.db")).unwrap();
    fixture(&db);
    let p = db
        .write(|c| pairs::put(c, 1, 2, &pairs::PairIn { note: Some(" B's intro over A's outro ".into()), exit_cue: Some("hot:C".into()), ..Default::default() }))
        .unwrap();
    assert_eq!((p.from.as_str(), p.to.as_str(), p.status.as_str()), ("t1", "t2", "confirmed"));
    assert_eq!(p.note.as_deref(), Some("B's intro over A's outro"));
    // Directional: B → A is another pair; the same direction again edits (keeps the note when not sent).
    db.write(|c| pairs::put(c, 2, 1, &Default::default())).unwrap();
    let again = db.write(|c| pairs::put(c, 1, 2, &pairs::PairIn { entry_ms: Some(32_000.0), ..Default::default() })).unwrap();
    assert_eq!(again.id, p.id);
    assert_eq!(again.note, p.note);
    assert_eq!(again.entry_ms, Some(32000.0));
    assert!(db.write(|c| pairs::put(c, 3, 3, &Default::default())).is_err());
    let e = db.write(|c| pairs::update(c, p.id, &json!({"note": null, "exit_cue": "memory:Outro"}))).unwrap();
    assert_eq!((e.note, e.exit_cue.as_deref()), (None, Some("memory:Outro")));
    assert_eq!(db.read(|c| pairs::for_track(c, 1)).unwrap().len(), 2);
    // Delete returns the row, so undo can put it back as it was (created_at kept).
    let gone = db.write(|c| pairs::delete(c, p.id)).unwrap().unwrap();
    assert_eq!(db.read(|c| pairs::for_track(c, 1)).unwrap().len(), 1);
    let back = db
        .write(|c| pairs::put(c, 1, 2, &pairs::PairIn { note: gone.note.clone(), exit_cue: gone.exit_cue.clone(), entry_ms: gone.entry_ms, created_at: Some(gone.created_at), ..Default::default() }))
        .unwrap();
    assert_eq!((back.created_at, back.exit_cue), (gone.created_at, gone.exit_cue));
    // Pairs go away with their track; changes are logged for sync.
    db.write(|c| {
        c.execute("DELETE FROM tracks WHERE id = 2", [])?;
        Ok(())
    })
    .unwrap();
    assert!(db.read(|c| pairs::for_track(c, 1)).unwrap().is_empty());
    let logged: i64 = db.read(|c| Ok(c.query_row("SELECT COUNT(*) FROM changes WHERE entity = 'pair'", [], |r| r.get(0))?)).unwrap();
    assert!(logged >= 5);
}

#[test]
fn history_suggests_but_never_adds() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path().join("c.db")).unwrap();
    fixture(&db);
    let t0 = NOW - DAY;
    db.write(|c| {
        c.execute("INSERT INTO sets (id, uid, name, started_at) VALUES (1, 's1', 'Friday', ?)", [t0])?;
        // t1 on deck 0 (5 min heard), t2 on deck 1 starts 4 min in: a blend.
        // t3 on deck 0 starts after t2 ended: no overlap, not a blend.
        // t4 on deck 0 after t3, same deck: not a blend.
        let ps = [(1, 0, 0, 300.0), (2, 1, 240, 200.0), (3, 0, 460, 300.0), (4, 0, 600, 300.0)];
        for (t, d, at, secs) in ps {
            c.execute("INSERT INTO plays (track_id, at, secs, context, set_id, deck) VALUES (?,?,?,'deck',1,?)", params![t, t0 + at * 1000, secs, d])?;
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(db.write(|c| pairs::suggest_from_history(c)).unwrap(), 1);
    let s = db.read(|c| pairs::suggestions(c)).unwrap();
    assert_eq!((s[0].from.as_str(), s[0].to.as_str(), s[0].source.as_str()), ("t1", "t2", "history"));
    assert_eq!(s[0].evidence.as_ref().unwrap()["set_name"], "Friday");
    assert_eq!(s[0].evidence.as_ref().unwrap()["overlap_s"], 60.0);
    // A suggestion is not a pair.
    assert!(db.read(|c| pairs::confirmed(c)).unwrap().is_empty());
    assert!(titles(&db, json!({"field": "in_pair"})).is_empty());
    // Running again adds nothing; dismissing keeps it from coming back.
    assert_eq!(db.write(|c| pairs::suggest_from_history(c)).unwrap(), 0);
    db.write(|c| pairs::set_status(c, s[0].id, "dismissed")).unwrap();
    assert_eq!(db.write(|c| pairs::suggest_from_history(c)).unwrap(), 0);
    assert!(db.read(|c| pairs::suggestions(c)).unwrap().is_empty());
    // Confirming makes it a pair.
    db.write(|c| pairs::set_status(c, s[0].id, "confirmed")).unwrap();
    assert_eq!(db.read(|c| pairs::confirmed(c)).unwrap().len(), 1);
}

#[test]
fn migrates_a_schema_2_database() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("c.db");
    {
        let mut c = Connection::open(&path).unwrap();
        c.execute_batch("CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at INTEGER NOT NULL)").unwrap();
        for (v, name, sql) in &summit_core::db::MIGRATIONS[..2] {
            let tx = c.transaction().unwrap();
            tx.execute_batch(sql).unwrap();
            tx.execute("INSERT INTO schema_migrations VALUES (?,?,0)", params![v, name]).unwrap();
            tx.commit().unwrap();
        }
        c.execute("INSERT INTO playlists (uid, kind, name, smart, created_at, updated_at) VALUES ('p','smart','Old',NULL,0,0)", []).unwrap();
    }
    let db = Db::open(&path).unwrap();
    db.read(|c| {
        let v: u32 = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        assert_eq!(v, summit_core::db::schema_version());
        assert!(v >= 3);
        for ix in ["pairs_to", "tracks_bpm", "tracks_year", "plays_track_at", "track_tags_confirmed"] {
            let n: i64 = c.query_row("SELECT COUNT(*) FROM sqlite_master WHERE name = ?", [ix], |r| r.get(0))?;
            assert_eq!(n, 1, "{ix}");
        }
        // A smart playlist from before (no rules) reads as matching everything, without failing.
        let n = library::playlists(c)?.into_iter().find(|p| p.name == "Old").unwrap();
        assert_eq!(n.count, 0);
        Ok(())
    })
    .unwrap();
}

/// 4,044 tracks with tags, plays and pairs: a nested rule must evaluate well under the editor's budget.
#[test]
fn rule_query_is_fast() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path().join("c.db")).unwrap();
    db.write(|c| {
        c.execute("INSERT INTO watch_folders (path, added_at) VALUES ('/m', 0)", [])?;
        c.execute("INSERT INTO tag_categories (id, name, rb_column) VALUES (1,'Genre','Genre'),(2,'Vocals','Components'),(3,'Era','Sound')", [])?;
        for t in 0..60 {
            c.execute("INSERT INTO tags (id, category_id, name, parent_id) VALUES (?,?,?,?)",
                      params![t + 1, t % 3 + 1, format!("tag{t}"), if t > 3 && t % 3 == 0 { Some(1) } else { None }])?;
        }
        let fmts = ["mp3", "m4a", "aiff", "wav"];
        for i in 0..4044i64 {
            let path = format!("/m/{i}.{}", fmts[(i % 4) as usize]);
            c.execute("INSERT INTO files (folder_id, path, path_key, size, mtime_ns, format, bitrate, status, first_seen_at, last_seen_at) VALUES (1,?,?,1,1,?,?,'ok',0,0)",
                      params![path, path, fmts[(i % 4) as usize], 256 + (i % 5) * 300])?;
            let f = c.last_insert_rowid();
            c.execute("INSERT INTO tracks (uid, file_id, title, genre, bpm, key, year, added_at, updated_at) VALUES (?,?,?,?,?,?,?,?,0)",
                      params![format!("{i:016x}"), f, format!("T{i}"), "House", 90.0 + (i % 60) as f64, format!("{}A", i % 12 + 1), 1980 + i % 45, NOW - (i % 900) * DAY])?;
            let t = c.last_insert_rowid();
            for k in 0..3 {
                c.execute("INSERT OR IGNORE INTO track_tags (track_id, tag_id, status, source, updated_at) VALUES (?,?,'confirmed','user',0)", params![t, (i * 7 + k * 13) % 60 + 1])?;
            }
            if i % 3 == 0 {
                c.execute("INSERT INTO plays (track_id, at, context) VALUES (?,?,'deck')", params![t, NOW - (i % 50) * 3_600_000])?;
            }
            if i % 20 == 0 && i > 0 {
                c.execute("INSERT INTO pairs (uid, from_track_id, to_track_id, created_at, updated_at) VALUES (?,?,?,0,0)", params![format!("p{i}"), t, t - 1])?;
            }
        }
        Ok(())
    })
    .unwrap();
    db.with_writer(|c| {
        c.execute_batch("ANALYZE")?;
        Ok(())
    })
    .unwrap();
    let rules = json!({"op": "and", "rules": [
        {"field": "tag", "value": "Genre:tag0"},
        {"op": "or", "rules": [{"field": "tag", "value": "tag1"}, {"field": "tag", "value": "tag4"}, {"field": "bpm", "min": 120, "max": 128}]},
        {"field": "played_tonight", "not": true},
        {"op": "or", "not": true, "rules": [{"field": "year", "max": 1990}, {"field": "key", "values": ["1A", "2A"]}]},
        {"field": "lossless"},
    ]});
    let everything = json!({"op": "or", "rules": [{"field": "tag", "value": "tag2"}, {"field": "plays", "min": 0}, {"field": "in_pair"}, {"field": "added", "days": 365}]});
    let mut best = [f64::MAX; 2];
    let mut n = [0usize; 2];
    for _ in 0..20 {
        for (k, r) in [&rules, &everything].iter().enumerate() {
            let t = Instant::now();
            let ids = db.read(|c| smart::evaluate(c, r, &ctx())).unwrap();
            best[k] = best[k].min(t.elapsed().as_secs_f64() * 1000.0);
            n[k] = ids.len();
        }
    }
    eprintln!("smart rules on 4044 tracks: nested {} rows {:.2} ms; broad {} rows {:.2} ms", n[0], best[0], n[1], best[1]);
    assert!(n[0] > 0 && n[1] == 4044);
    assert!(best[0] < 20.0 && best[1] < 40.0, "{best:?}");
}

/// [swlib] Lists show whole BPM, so a whole-number range matches what is shown; an exact one the exact tempo.
#[test]
fn bpm_ranges_match_the_shown_tempo() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path().join("c.db")).unwrap();
    fixture(&db);
    db.write(|c| {
        c.execute("UPDATE tracks SET bpm = 127.98 WHERE uid = 't1'", [])?;
        c.execute("UPDATE tracks SET bpm = 128.02 WHERE uid = 't2'", [])?;
        c.execute("UPDATE tracks SET bpm = 128.6 WHERE uid = 't3'", [])?;
        Ok(())
    })
    .unwrap();
    let hits = |rule: Value| {
        let mut v = db.read(|c| smart::evaluate_uids(c, &json!({"v": 1, "root": {"op": "and", "rules": [rule]}}), &ctx())).unwrap();
        v.sort();
        v
    };
    assert_eq!(hits(json!({"field": "bpm", "min": 128, "max": 128})), ["t1", "t2"]);
    assert_eq!(hits(json!({"field": "bpm", "min": 128.01, "max": 128.5})), ["t2"]);
    assert_eq!(hits(json!({"field": "bpm"})).len(), 5, "any tempo");
}
