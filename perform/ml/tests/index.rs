//! Similar / suggest / Discover / map placement on a synthetic library (no models needed).

use std::sync::Arc;

use rusqlite::params;
use summit_core::Db;
use summit_ml::index::{f32_blob, Index};
use summit_ml::layout;

/// 3 tight clusters of 40 tracks in a 16-dim space (clap) and 8-dim (effnet); the last 5 tracks of cluster 0 have no
/// map point yet.
fn library() -> (tempfile::TempDir, Arc<Db>) {
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(Db::open(dir.path().join("core.db")).unwrap());
    db.write(|c| {
        c.execute("INSERT INTO watch_folders (path, added_at) VALUES ('/music', 0)", [])?;
        for s in ["clap", "effnet", "combined"] {
            let kinds = match s {
                "clap" => r#"["clap"]"#,
                "effnet" => r#"["effnet"]"#,
                _ => r#"["clap","effnet"]"#,
            };
            c.execute("INSERT OR REPLACE INTO map_spaces (space, label, kinds) VALUES (?, ?, ?)", params![s, s, kinds])?;
            for k in 0..3i64 {
                c.execute(
                    "INSERT INTO map_regions (space, level, region, parent, label_source) VALUES (?, 'cluster', ?, ?, 'auto')",
                    params![s, k, k + 10],
                )?;
            }
        }
        let mut seed = 12345u64;
        let mut rnd = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % 10_000) as f32 / 10_000.0 - 0.5
        };
        for i in 0..120i64 {
            let k = i / 40;
            let path = format!("/music/t{i}.mp3");
            c.execute(
                "INSERT INTO files (folder_id, path, path_key, size, mtime_ns, status, first_seen_at, last_seen_at) VALUES (1, ?, ?, 1, 1, 'ok', 0, 0)",
                params![path, path],
            )?;
            let f = c.last_insert_rowid();
            c.execute(
                "INSERT INTO tracks (uid, file_id, title, artist, duration_ms, added_at, updated_at) VALUES (?, ?, ?, 'Artist', 300000, 0, 0)",
                params![format!("u{i:03}"), f, format!("Song {i} cluster {k}")],
            )?;
            let id = c.last_insert_rowid();
            let mut clap = vec![0f32; 16];
            clap[k as usize] = 3.0;
            let mut eff = vec![0f32; 8];
            eff[k as usize] = 2.0;
            for x in clap.iter_mut().chain(eff.iter_mut()) {
                *x += rnd() * 0.6;
            }
            for (kind, v) in [("clap", &clap), ("effnet", &eff)] {
                c.execute(
                    "INSERT INTO embeddings (track_id, kind, model, dim, vec, updated_at) VALUES (?,?,?,?,?,0)",
                    params![id, kind, "test", v.len() as i64, f32_blob(v)],
                )?;
            }
            if !(35..40).contains(&i) {
                let (cx, cy) = [(0.0, 0.0), (8.0, 0.0), (0.0, 8.0)][k as usize];
                for s in ["clap", "effnet", "combined"] {
                    c.execute(
                        "INSERT INTO map_points (space, track_id, x, y, x3, y3, z3, cluster, family) VALUES (?,?,?,?,?,?,?,?,?)",
                        params![s, id, cx + rnd() as f64, cy + rnd() as f64, cx, cy, 1.0, k, k + 10],
                    )?;
                }
            }
        }
        Ok(())
    })
    .unwrap();
    (dir, db)
}

#[test]
fn similar_and_suggest_stay_in_cluster() {
    let (_d, db) = library();
    let ix = db.read(|c| Ok(Index::build(c)?)).unwrap();
    assert_eq!(ix.ids.len(), 120);
    for space in ["clap", "effnet", "combined"] {
        let s = ix.similar("u050", 10, space);
        assert_eq!(s.len(), 10);
        assert!(!s.contains(&"u050".to_string()));
        assert!(s.iter().all(|u| (40..80).contains(&u[1..].parse::<i64>().unwrap())), "{space}: {s:?}");
    }
    let sug = ix.suggest(&["u081".into(), "u082".into()], 5, "combined");
    assert!(sug.iter().all(|u| (80..120).contains(&u[1..].parse::<i64>().unwrap()) && u != "u081" && u != "u082"));
}

#[test]
fn search_scores_and_name_matches() {
    let (_d, db) = library();
    let ix = db.read(|c| Ok(Index::build(c)?)).unwrap();
    let mut q = vec![0f32; 16];
    q[2] = 1.0;
    let hits = ix.search(&q, "", 10, "vibe");
    assert_eq!(hits[0].1, 1.0);
    assert!(hits.iter().all(|(u, _)| u[1..].parse::<i64>().unwrap() >= 80));
    // "both": a name match comes first even if it sounds different
    let hits = ix.search(&q, "song 7 cluster", 5, "both");
    assert_eq!(hits[0].0, "u007");
}

#[test]
fn new_tracks_are_placed_without_moving_others() {
    let (_d, db) = library();
    let ix = db.read(|c| Ok(Index::build(c)?)).unwrap();
    let before = db.read(|c| Ok(layout::points(c, "combined")?)).unwrap();
    let rep = db.write(|c| Ok(layout::place_unplaced(c, &ix, None)?)).unwrap();
    assert_eq!(rep.placed["combined"], 5);
    let after = db.read(|c| Ok(layout::points(c, "combined")?)).unwrap();
    for (id, p) in &before {
        let q = after[id];
        assert_eq!((p.x, p.y, p.cluster), (q.x, q.y, q.cluster), "existing points never move");
    }
    for id in 36..=40i64 {
        let p = after[&id];
        assert_eq!(p.cluster, Some(0));
        assert_eq!(p.family, Some(10), "family = the cluster's parent region");
        assert!(p.x.abs() < 1.0 && p.y.abs() < 1.0, "placed among its neighbours: {p:?}");
    }
    // idempotent
    let rep = db.write(|c| Ok(layout::place_unplaced(c, &ix, None)?)).unwrap();
    assert_eq!(rep.placed["combined"], 0);
    // leave-one-out agrees with the clusters
    let cons = db.read(|c| Ok(layout::consistency(c, &ix, "combined", 50)?)).unwrap().unwrap();
    assert!(cons.cluster_agreement > 0.95, "{cons:?}");
}

#[test]
fn discover_near_and_far() {
    let (_d, db) = library();
    let now = 1_800_000_000_000i64;
    db.write(|c| {
        for id in 1..=5i64 {
            c.execute("INSERT INTO plays (track_id, at, client) VALUES (?, ?, 'mac')", params![id, now - id * 3_600_000])?;
        }
        Ok(())
    })
    .unwrap();
    let ix = db.read(|c| Ok(Index::build(c)?)).unwrap();
    let d = db.read(|c| Ok(ix.discover(c, "combined", 6, &[], now, 42)?)).unwrap();
    assert_eq!(d.basis.as_ref().unwrap()["kind"], "plays");
    assert_eq!(d.near.len(), 6);
    // near: like what was played (cluster 0; the pool is 6·n deep, so one may come from the edge of another),
    // never the played tracks themselves
    let idx: Vec<i64> = d.near.iter().map(|u| u[1..].parse::<i64>().unwrap()).collect();
    assert!(idx.iter().filter(|i| **i < 40).count() >= 5, "{idx:?}");
    assert!(idx.iter().all(|i| !(0..5).contains(i)), "{idx:?}");
    // far: from the other clusters
    assert!(d.far.iter().all(|u| u[1..].parse::<i64>().unwrap() >= 40), "{:?}", d.far);
    // no plays, no likes: nothing to go on
    let empty = Arc::new(Db::open(tempfile::tempdir().unwrap().path().join("e.db")).unwrap());
    let ix2 = empty.read(|c| Ok(Index::build(c)?)).unwrap();
    assert!(empty.read(|c| Ok(ix2.discover(c, "combined", 5, &[], now, 1)?)).unwrap().basis.is_none());
}

#[test]
fn api_methods_answer_without_models() {
    let (_d, db) = library();
    let r: serde_json::Value = serde_json::from_str(&summit_ml::api::call_json(&db, None, "ml.similar", r#"{"uid":"u001","k":3}"#)).unwrap();
    assert_eq!(r["ok"].as_array().unwrap().len(), 3);
    let r: serde_json::Value = serde_json::from_str(&summit_ml::api::call_json(&db, None, "ml.layout_new", "{}")).unwrap();
    assert_eq!(r["ok"]["placed"]["clap"], 5);
    let r: serde_json::Value = serde_json::from_str(&summit_ml::api::call_json(&db, None, "ml.pause", r#"{"paused":true}"#)).unwrap();
    assert_eq!(r["ok"]["paused"], true);
    summit_ml::api::call_json(&db, None, "ml.pause", r#"{"paused":false}"#);
    let r: serde_json::Value = serde_json::from_str(&summit_ml::api::call_json(&db, None, "ml.status", "{}")).unwrap();
    assert_eq!(r["ok"]["python"], false);
    assert_eq!(r["ok"]["counts"]["embedded"], 120);
    let r: serde_json::Value = serde_json::from_str(&summit_ml::api::call_json(&db, None, "ml.track", r#"{"uid":"u037"}"#)).unwrap();
    assert_eq!(r["ok"]["in_index"], true);
    let r: serde_json::Value = serde_json::from_str(&summit_ml::api::call_json(&db, None, "ml.nope", "{}")).unwrap();
    assert!(r["error"].is_string());
}

/// [fixlib] ml.status counts only library tracks (file present, not hidden): a missing file's old fingerprint
/// without a map point used to make "unplaced" 1 (the top bar said "1 to analyze" while everything was done).
#[test]
fn status_counts_only_library_tracks() {
    let (_d, db) = library();
    // Place the 5 unplaced tracks, then lose one placed track's file and its map point.
    summit_ml::api::call_json(&db, None, "ml.layout_new", "{}");
    db.write(|c| {
        c.execute("UPDATE files SET status = 'missing' WHERE id = (SELECT file_id FROM tracks WHERE uid = 'u050')", [])?;
        c.execute("DELETE FROM map_points WHERE track_id = (SELECT id FROM tracks WHERE uid = 'u050')", [])?;
        c.execute("UPDATE tracks SET hidden = 1 WHERE uid = 'u051'", [])?;
        Ok(())
    })
    .unwrap();
    let r: serde_json::Value = serde_json::from_str(&summit_ml::api::call_json(&db, None, "ml.status", "{}")).unwrap();
    let c = &r["ok"]["counts"];
    assert_eq!(c["library"], 118, "{c}");
    assert_eq!(c["embedded"], 118, "{c}");
    assert_eq!(c["unplaced"], 0, "{c}");
}

/// P97: a song that was missing or hidden and comes back (its embedding as it was) is found again.
#[test]
fn a_song_that_comes_back_is_seen() {
    let (_d, db) = library();
    let stamp = || db.read(|c| Ok(summit_ml::index::stamp(c)?)).unwrap();
    let set = |s: &str| db.write(|c| Ok(c.execute(s, [])?)).unwrap();
    set("UPDATE files SET status = 'missing' WHERE id = 8");
    let ix = db.read(|c| Ok(Index::build(c)?)).unwrap();
    assert!(!ix.uids.contains(&"u007".to_string()));
    assert_eq!(ix.stamp, stamp());
    set("UPDATE files SET status = 'ok' WHERE id = 8");
    assert_ne!(ix.stamp, stamp(), "back");
    set("UPDATE files SET status = 'missing' WHERE id = 9");
    assert_ne!(ix.stamp, stamp(), "one back, another gone: as many as before");
}
