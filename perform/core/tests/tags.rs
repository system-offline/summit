//! [tagui] Tags: batch add/remove, partial states, exact undo/redo snapshots, rejected-stays-rejected, exclusive
//! categories, management (create / rename / move / merge / delete + undo).
use rusqlite::params;
use serde_json::{json, Value};
use summit_core::tags::{self, RowState};
use summit_core::Db;

fn fixture() -> (tempfile::TempDir, Db) {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path().join("core.db")).unwrap();
    db.write(|c| {
        c.execute("INSERT INTO watch_folders (path, added_at) VALUES ('/m', 0)", [])?;
        for i in 1..=5 {
            let path = format!("/m/{i}.mp3");
            c.execute(
                "INSERT INTO files (folder_id, path, path_key, size, mtime_ns, format, status, first_seen_at, last_seen_at) VALUES (1,?,?,1,1,'mp3','ok',0,0)",
                params![path, path],
            )?;
            let f = c.last_insert_rowid();
            c.execute("INSERT INTO tracks (uid, file_id, title, artist, added_at, updated_at) VALUES (?,?,?,'A',0,0)", params![format!("t{i}"), f, format!("S{i}")])?;
        }
        tags::ensure_defaults(c)?;
        Ok(())
    })
    .unwrap();
    (dir, db)
}

fn tag(db: &Db, cat: &str, name: &str) -> i64 {
    db.write(|c| tags::create(c, &json!({"category": cat, "name": name}))).unwrap()["id"].as_i64().unwrap()
}

fn status(db: &Db, uid: &str, tag: i64) -> Option<(String, String)> {
    db.read(|c| {
        Ok(c.query_row(
            "SELECT status, source FROM track_tags x JOIN tracks k ON k.id = x.track_id WHERE k.uid = ? AND x.tag_id = ?",
            params![uid, tag],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok())
    })
    .unwrap()
}

fn confirmed(db: &Db) -> Value {
    db.read(tags::track_map).unwrap()["confirmed"].clone()
}

fn uids(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn batch_add_and_remove_with_partial_states() {
    let (_d, db) = fixture();
    let rolling = tag(&db, "Feel", "Rolling");
    // t1 already has it: adding to t1..t3 changes 2 tracks, t1 untouched.
    db.write(|c| tags::apply(c, &uids(&["t1"]), &[rolling], &[])).unwrap();
    let a = db.write(|c| tags::apply(c, &uids(&["t1", "t2", "t3"]), &[rolling], &[])).unwrap();
    assert_eq!(a.changed, 2);
    assert_eq!(a.before.len(), 2);
    assert!(a.before.iter().all(|s| s.row.is_none()));
    let m = confirmed(&db);
    for u in ["t1", "t2", "t3"] {
        assert_eq!(m[u], json!([rolling]), "{u}");
    }
    assert!(m.get("t4").is_none());
    assert_eq!(status(&db, "t2", rolling), Some(("confirmed".into(), "user".into())));
    // Remove from a selection where only some have it: only those change; no rejected rows out of nowhere.
    let r = db.write(|c| tags::apply(c, &uids(&["t3", "t4"]), &[], &[rolling])).unwrap();
    assert_eq!(r.changed, 1);
    assert_eq!(status(&db, "t3", rolling), Some(("rejected".into(), "user".into())));
    assert_eq!(status(&db, "t4", rolling), None);
    // Unknown uids are skipped, unknown tags refused.
    assert!(db.write(|c| tags::apply(c, &uids(&["nope"]), &[rolling], &[])).unwrap().changed == 0);
    assert!(db.write(|c| tags::apply(c, &uids(&["t1"]), &[9999], &[])).is_err());
    let cat = db.read(tags::catalog).unwrap();
    let t = cat["tags"].as_array().unwrap().iter().find(|t| t["id"] == json!(rolling)).unwrap().clone();
    assert_eq!(t["count"], json!(2));
}

#[test]
fn undo_and_redo_of_a_batch_are_exact() {
    let (_d, db) = fixture();
    let dense = tag(&db, "Texture", "dense");
    // A rule-confirmed tag on t2 that the batch removal will reject.
    db.write(|c| {
        c.execute("INSERT INTO track_tags VALUES (2, ?, 'confirmed', 'rule', 0.5, 7)", [dense])?;
        Ok(())
    })
    .unwrap();
    let before = confirmed(&db);
    let a = db.write(|c| tags::apply(c, &uids(&["t1", "t3", "t4"]), &[dense], &[])).unwrap();
    let r = db.write(|c| tags::apply(c, &uids(&["t2"]), &[], &[dense])).unwrap();
    assert_eq!(status(&db, "t2", dense), Some(("rejected".into(), "user".into())));
    // Undo the removal: the rule row comes back exactly.
    db.write(|c| tags::restore(c, &r.before)).unwrap();
    let row = db
        .read(|c| Ok(c.query_row("SELECT status, source, weight, updated_at FROM track_tags WHERE track_id = 2 AND tag_id = ?", [dense], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, f64>(2)?, r.get::<_, i64>(3)?))
        })?))
        .unwrap();
    assert_eq!(row, ("confirmed".into(), "rule".into(), 0.5, 7));
    // Undo the add batch: back to the start.
    db.write(|c| tags::restore(c, &a.before)).unwrap();
    assert_eq!(confirmed(&db), before);
    // Redo: the batch again.
    db.write(|c| tags::restore(c, &a.after)).unwrap();
    for u in ["t1", "t3", "t4"] {
        assert_eq!(status(&db, u, dense), Some(("confirmed".into(), "user".into())));
    }
}

#[test]
fn rejected_stays_rejected() {
    let (_d, db) = fixture();
    let beat = db.read(|c| Ok(c.query_row("SELECT id FROM tags WHERE name = 'four-on-the-floor'", [], |r| r.get::<_, i64>(0))?)).unwrap();
    // An imported tag (rekordbox My Tag / legacy) the user removes: rejected, never shown, and a second removal or a
    // batch that only adds other tags leaves it rejected.
    db.write(|c| {
        c.execute("INSERT INTO track_tags VALUES (1, ?, 'confirmed', 'imported', NULL, 0)", [beat])?;
        Ok(())
    })
    .unwrap();
    assert_eq!(confirmed(&db)["t1"], json!([beat]));
    let r = db.write(|c| tags::apply(c, &uids(&["t1"]), &[], &[beat])).unwrap();
    assert_eq!(r.changed, 1);
    assert_eq!(status(&db, "t1", beat), Some(("rejected".into(), "user".into())));
    assert!(confirmed(&db).get("t1").is_none());
    assert_eq!(db.write(|c| tags::apply(c, &uids(&["t1"]), &[], &[beat])).unwrap().changed, 0);
    let other = tag(&db, "Feel", "Bouncing");
    db.write(|c| tags::apply(c, &uids(&["t1"]), &[other], &[])).unwrap();
    assert_eq!(status(&db, "t1", beat), Some(("rejected".into(), "user".into())));
    assert_eq!(confirmed(&db)["t1"], json!([other]));
    // Counts only count confirmed tags.
    let cat = db.read(tags::catalog).unwrap();
    assert_eq!(cat["tags"].as_array().unwrap().iter().find(|t| t["id"] == json!(beat)).unwrap()["count"], json!(0));
    // The user can change their mind.
    db.write(|c| tags::apply(c, &uids(&["t1"]), &[beat], &[])).unwrap();
    assert_eq!(status(&db, "t1", beat), Some(("confirmed".into(), "user".into())));
}

#[test]
fn exclusive_category_replaces() {
    let (_d, db) = fixture();
    let orig = tag(&db, "Edit", "original");
    let remix = tag(&db, "Edit", "remix");
    db.write(|c| tags::apply(c, &uids(&["t1", "t2"]), &[orig], &[])).unwrap();
    let a = db.write(|c| tags::apply(c, &uids(&["t1"]), &[remix], &[])).unwrap();
    assert_eq!(status(&db, "t1", orig), Some(("rejected".into(), "user".into())));
    assert_eq!(confirmed(&db)["t1"], json!([remix]));
    db.write(|c| tags::restore(c, &a.before)).unwrap();
    assert_eq!(confirmed(&db)["t1"], json!([orig]));
}

#[test]
fn manage_rename_move_merge_delete_with_undo() {
    let (_d, db) = fixture();
    let a = tag(&db, "Feel", "pressing");
    let b = tag(&db, "Feel", "Pressing!");
    assert_eq!(tag(&db, "Feel", "PRESSING"), a, "same name (any case) is the same tag");
    db.write(|c| tags::apply(c, &uids(&["t1", "t2"]), &[a], &[])).unwrap();
    db.write(|c| tags::apply(c, &uids(&["t2", "t3"]), &[b], &[])).unwrap();
    // Rename onto an existing name is refused (merge instead).
    assert!(db.write(|c| tags::update(c, &json!({"id": b, "name": "pressing"}))).is_err());
    // Rename + recolor + move, then undo by writing the old values back.
    let old = db.write(|c| tags::update(c, &json!({"id": b, "name": "Driving", "color": "#ff0000", "category": "Beat"}))).unwrap();
    let cat = db.read(tags::catalog).unwrap();
    let t = cat["tags"].as_array().unwrap().iter().find(|t| t["id"] == json!(b)).unwrap().clone();
    assert_eq!(t["name"], json!("Driving"));
    assert_eq!(t["color"], json!("#ff0000"));
    db.write(|c| tags::update(c, &old)).unwrap();
    // Merge b into a: t3 gains a; undo restores both exactly.
    let before = confirmed(&db);
    let m = db.write(|c| tags::merge(c, b, a)).unwrap();
    let after = confirmed(&db);
    assert_eq!(after["t3"], json!([a]));
    assert_eq!(after["t2"], json!([a]));
    db.write(|c| tags::unmerge(c, &m)).unwrap();
    assert_eq!(confirmed(&db), before);
    // Delete and undelete (same id, same rows).
    let snap = db.write(|c| tags::delete(c, a)).unwrap();
    assert!(confirmed(&db).get("t1").is_none());
    db.write(|c| tags::undelete(c, &snap)).unwrap();
    assert_eq!(confirmed(&db), before);
    // New categories by name (e.g. rekordbox's Sound / Components).
    let s = tag(&db, "Sound", "Spaced");
    assert!(s > 0);
}

#[test]
fn restore_rows_serialize() {
    let s = RowState { uid: "t1".into(), tag: 3, row: None };
    let v = serde_json::to_value(&s).unwrap();
    let back: RowState = serde_json::from_value(v).unwrap();
    assert_eq!(back, s);
}
