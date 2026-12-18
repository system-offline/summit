//! Library listing of 10k tracks must stay under 20 ms (query + row decode; JSON encode measured too).
use std::time::Instant;

use rusqlite::params;
use summit_core::library::{self, ListQuery};
use summit_core::Db;

#[test]
fn ten_thousand_tracks_list_fast() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path().join("core.db")).unwrap();
    let words = [
        "deep",
        "house",
        "acid",
        "night",
        "sun",
        "groove",
        "techno",
        "disco",
        "love",
        "machine",
        "warehouse",
        "rain",
    ];
    db.write(|c| {
        c.execute("INSERT INTO watch_folders (path, added_at) VALUES ('/music', 0)", [])?;
        for i in 0..10_000i64 {
            let path = format!("/music/Artist {}/Album {}/{} {} {}.mp3", i % 700, i % 1500, words[(i % 12) as usize], words[(i * 7 % 12) as usize], i);
            c.execute(
                "INSERT INTO files (folder_id, path, path_key, size, mtime_ns, status, first_seen_at, last_seen_at) VALUES (1, ?, ?, 1, 1, 'ok', 0, 0)",
                params![path, path.to_lowercase()],
            )?;
            let f = c.last_insert_rowid();
            c.execute(
                "INSERT INTO tracks (uid, file_id, title, artist, album, genre, label, year, duration_ms, bpm, key, lufs, added_at, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?, 'Label', 2020, 300000, ?, '8A', -9.0, ?, 0)",
                params![format!("{i:016x}"), f, format!("{} {} {i}", words[(i % 12) as usize], words[(i * 5 % 12) as usize]),
                        format!("Artist {}", i % 700), format!("Album {}", i % 1500), words[(i * 3 % 12) as usize], 120.0 + (i % 10) as f64, i],
            )?;
            c.execute("UPDATE files SET track_id = ? WHERE id = ?", params![c.last_insert_rowid(), f])?;
            if i % 10 == 0 {
                c.execute("INSERT INTO likes VALUES (?, 0)", [i + 1])?;
            }
        }
        Ok(())
    })
    .unwrap();
    db.with_writer(|w| Ok(w.execute_batch("ANALYZE")?)).unwrap();

    let time = |q: &ListQuery| {
        let mut best = f64::MAX;
        let mut n = 0;
        for _ in 0..10 {
            let t = Instant::now();
            n = db.read(|c| library::list_tracks(c, q)).unwrap().len();
            best = best.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        (n, best)
    };
    let (n, ms) = time(&ListQuery::default());
    let t = Instant::now();
    let rows = db
        .read(|c| library::list_tracks(c, &ListQuery::default()))
        .unwrap();
    let json = serde_json::to_string(&rows).unwrap();
    let with_json = t.elapsed().as_secs_f64() * 1000.0;
    let (_, ms_sorted) = time(&ListQuery {
        sort: Some("artist".into()),
        ..Default::default()
    });
    let (hits, ms_search) = time(&ListQuery {
        search: Some("acid ware".into()),
        ..Default::default()
    });
    println!("10k list: {ms:.2} ms (+json {with_json:.2} ms, {} KB); by artist {ms_sorted:.2} ms; search {hits} hits {ms_search:.2} ms", json.len() / 1024);
    assert_eq!(n, 10_000);
    assert!(hits > 0);
    assert!(ms < 20.0, "10k listing took {ms:.2} ms");
    assert!(ms_sorted < 20.0, "sorted listing took {ms_sorted:.2} ms");
    assert!(ms_search < 20.0, "search took {ms_search:.2} ms");
}
