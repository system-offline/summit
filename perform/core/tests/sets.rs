//! [rec] Recorded sets: `sets.save` writes a set and its tracklist as plays (Recording & Reliability).
mod common;

use common::write_wav;
use serde_json::json;
use summit_core::{api, library, Core};

#[test]
fn save_set_with_plays() {
    let dir = tempfile::tempdir().unwrap();
    let music = dir.path().join("music");
    std::fs::create_dir_all(&music).unwrap();
    let core = Core::open(dir.path().join("data/core.db")).unwrap();
    core.scanner.options.lock().unwrap().min_duration_ms = 2_000;
    core.db.write(|c| library::add_watch_folder(c, music.to_str().unwrap())).unwrap();
    write_wav(&music.join("a.wav"), 3.0, 440.0);
    core.scanner.scan_all().unwrap();
    let uid: String = core.db.read(|c| Ok(c.query_row("SELECT uid FROM tracks LIMIT 1", [], |r| r.get(0))?)).unwrap();
    let r = api::call(
        &core,
        "sets.save",
        &json!({"name": "Friday", "started_at": 1000, "ended_at": 5000,
                "plays": [{"uid": uid, "at": 1000, "secs": 300.0, "deck": 0}, {"uid": "nope", "at": 2000, "secs": 10.0}]}),
    )
    .unwrap();
    assert_eq!(r["plays"], 1);
    let (name, kind, n): (String, String, i64) = core
        .db
        .read(|c| {
            Ok(c.query_row(
                "SELECT s.name, s.kind, (SELECT count(*) FROM plays p WHERE p.set_id = s.id AND p.context = 'deck') FROM sets s",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?)
        })
        .unwrap();
    assert_eq!((name.as_str(), kind.as_str(), n), ("Friday", "set", 1));
}
