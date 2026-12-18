//! Shift matches ([shift-match]): the whole query (SQLite read + scoring + JSON) over 4,000 tracks stays under 20 ms.
//! `SUMMIT_SHIFT_DB=<copy of summit-core.db> cargo test -p summit_core --test shift -- --ignored --nocapture` also
//! times it on a real library and prints example matches.
use std::time::Instant;

use rusqlite::params;
use serde_json::json;
use summit_core::{shift, Db};

#[test]
fn four_thousand_tracks_fast() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path().join("core.db")).unwrap();
    let keys: Vec<String> = (1..=12).flat_map(|n| [format!("{n}A"), format!("{n}B")]).collect();
    db.write(|c| {
        c.execute("INSERT INTO watch_folders (path, added_at) VALUES ('/music', 0)", [])?;
        for i in 0..4_000i64 {
            let path = format!("/music/{i}.mp3");
            c.execute(
                "INSERT INTO files (folder_id, path, path_key, size, mtime_ns, status, first_seen_at, last_seen_at) VALUES (1, ?, ?, 1, 1, 'ok', 0, 0)",
                params![path, path],
            )?;
            let f = c.last_insert_rowid();
            c.execute(
                "INSERT INTO tracks (uid, file_id, title, bpm, key, added_at, updated_at) VALUES (?, ?, ?, ?, ?, 0, 0)",
                params![format!("{i:016x}"), f, format!("t{i}"), 90.0 + (i as f64 * 0.37) % 60.0, keys[(i * 7 % 24) as usize]],
            )?;
            c.execute("UPDATE files SET track_id = ? WHERE id = ?", params![c.last_insert_rowid(), f])?;
        }
        Ok(())
    })
    .unwrap();
    let p = json!({"ref": {"bpm": 128.0, "key": "8A"}, "exclude": format!("{:016x}", 5)});
    let mut best = f64::MAX;
    let mut n = 0;
    for _ in 0..10 {
        let t = Instant::now();
        let v = db.read(|c| shift::query(c, &p)).unwrap();
        let _ = serde_json::to_string(&v).unwrap();
        n = v.as_array().unwrap().len();
        best = best.min(t.elapsed().as_secs_f64() * 1000.0);
    }
    // A track as the reference (its own tempo and key), excluded from its own list.
    let by_uid = db.read(|c| shift::query(c, &json!({"ref": {"uid": format!("{:016x}", 7)}}))).unwrap();
    let by_uid = by_uid.as_array().unwrap();
    assert!(!by_uid.is_empty());
    assert!(by_uid.iter().all(|h| h["uid"] != format!("{:016x}", 7)));
    // Tuning stored with the analyzed key counts: a candidate 40 c sharp lands 40 c off.
    db.write(|c| {
        c.execute("UPDATE tracks SET bpm = 120.0, key = '3A' WHERE uid = ?", [format!("{:016x}", 9)])?;
        c.execute(
            "INSERT INTO track_keys (track_id, source, key, alternatives, created_at)
             SELECT id, 'analyzed', '3A', '{\"tuning_cents\": 40.0}', 0 FROM tracks WHERE uid = ?",
            [format!("{:016x}", 9)],
        )?;
        Ok(())
    })
    .unwrap();
    let v = db.read(|c| shift::query(c, &json!({"ref": {"bpm": 127.14, "key": "10A"}, "limit": 4000}))).unwrap();
    let h = v.as_array().unwrap().iter().find(|h| h["uid"] == format!("{:016x}", 9)).expect("tuned track");
    assert!((h["cents"].as_f64().unwrap() - 40.0).abs() < 1.5, "{h}");
    println!("shift.matches over 4000 tracks: {n} hits in {best:.2} ms (query + score + json)");
    assert!(n > 0);
    assert!(best < 20.0, "{best:.2} ms");
}

#[test]
#[ignore]
fn real_library() {
    let Ok(path) = std::env::var("SUMMIT_SHIFT_DB") else { return };
    let db = Db::open(path).unwrap();
    // A few references from the library: a slow-ish track of each common key.
    let refs: Vec<(String, String, f64, String)> = db
        .read(|c| {
            Ok(c.prepare("SELECT uid, COALESCE(artist,'') || ' - ' || COALESCE(title,''), bpm, key FROM tracks
                          WHERE bpm > 0 AND key IS NOT NULL ORDER BY id LIMIT 400")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .unwrap();
    for (uid, name, bpm, key) in refs.iter().step_by(80) {
        let p = json!({"ref": {"bpm": bpm, "key": key}, "exclude": uid, "limit": 5});
        let t = Instant::now();
        let v = db.read(|c| shift::query(c, &p)).unwrap();
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        let all = db.read(|c| shift::query(c, &json!({"ref": {"bpm": bpm, "key": key}, "exclude": uid}))).unwrap();
        println!("\nREF {name} [{bpm} {key}] — {} matches, top 5 in {ms:.2} ms", all.as_array().unwrap().len());
        for h in v.as_array().unwrap() {
            let id = h["id"].as_i64().unwrap();
            let title: String = db
                .read(|c| Ok(c.query_row("SELECT COALESCE(artist,'') || ' - ' || COALESCE(title,'') FROM tracks WHERE id = ?", [id], |r| r.get(0))?))
                .unwrap();
            println!(
                "  {:+.1}%  {} → {} ({}, {:+.0} c, ×{})  score {:.2}  {title} [{} bpm]",
                h["tempo_pct"].as_f64().unwrap(),
                h["key"].as_str().unwrap(),
                h["effective_key"].as_str().unwrap(),
                h["relation"].as_str().unwrap(),
                h["cents"].as_f64().unwrap(),
                h["time_mult"],
                h["score"].as_f64().unwrap(),
                h["bpm"]
            );
        }
    }
}
