//! [library] Time smart-playlist rules on a scratch copy of the real library:
//! `SUMMIT_CORE_DB=/scratch/copy.db cargo run --release -p summit_core --example smart_bench`
//! (opening migrates the copy; never point this at ~/summit/data/summit-core.db).
use std::time::Instant;

use serde_json::json;
use summit_core::smart::{self, Ctx};

fn main() {
    let path = std::env::var("SUMMIT_CORE_DB").expect("SUMMIT_CORE_DB = a scratch copy");
    assert!(!path.ends_with("data/summit-core.db"), "use a copy");
    let db = summit_core::Db::open(&path).unwrap();
    let n: i64 = db.read(|c| Ok(c.query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get(0))?)).unwrap();
    let cases = [
        ("House AND (vocal OR acapella) AND NOT played tonight", json!({"op": "and", "rules": [
            {"field": "tag", "value": "Genre:House"},
            {"op": "or", "rules": [{"field": "tag", "value": "Vocals:vocal"}, {"field": "tag", "value": "Vocals:acapella"}, {"field": "tag", "value": "Vocals:female vocal"}]},
            {"field": "played_tonight", "not": true}]})),
        ("BPM 120–128 AND lossless AND NOT (year ≤ 2000)", json!({"op": "and", "rules": [
            {"field": "bpm", "min": 120, "max": 128}, {"field": "lossless"}, {"field": "year", "max": 2000, "not": true}]})),
        ("key 8A/9A OR added 90 days OR played ≥ 1", json!({"op": "or", "rules": [
            {"field": "key", "values": ["8A", "9A"]}, {"field": "added", "days": 90}, {"field": "plays", "min": 1}]})),
        ("has stems OR has a light show OR in a pair", json!({"op": "or", "rules": [
            {"field": "has_stems"}, {"field": "has_show"}, {"field": "in_pair"}]})),
        ("everything (empty group)", json!({"op": "and", "rules": []})),
    ];
    let ctx = Ctx::default();
    println!("{n} tracks in {path}");
    for (name, r) in cases {
        let mut best = f64::MAX;
        let mut rows = 0;
        for _ in 0..15 {
            let t = Instant::now();
            rows = db.read(|c| smart::evaluate_uids(c, &r, &ctx)).unwrap().len();
            best = best.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        println!("{best:7.2} ms  {rows:5} rows  {name}");
    }
    let t = Instant::now();
    let p = db.read(summit_core::compat::playlists).unwrap();
    println!("app.playlists ({} playlists): {:.2} ms", p.len(), t.elapsed().as_secs_f64() * 1000.0);
}
