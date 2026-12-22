//! Scores analysed grids against the answers given in Beat 1 Checks (perform/BEAT1.md). The answers were made by ear,
//! so unlike the section sets, whose bars come from Summit's own grids, they are independent of the tracker. Score
//! with them; don't tune on them.
//!
//!   cargo run -p summit_analysis --features core --example beat1_score -- answers.json [--show]
//!
//! `answers.json`: "Export answers…" in Beat 1 Checks, or `grid.truth`. Each track is scored twice: "was" (what Summit
//! showed when it asked) and "now" (its analysed grid at export).
use std::collections::BTreeMap;

use summit_analysis::core_adapter::from_core;
use summit_analysis::Beat;
use summit_core::library::Beatgrid;

/// How `got` differs from `truth`, over the whole track.
fn verdict(truth: &Beatgrid, got: &Beatgrid, secs: f64) -> String {
    if (got.bpm / truth.bpm - 1.0).abs() > 0.01 {
        let r = got.bpm / truth.bpm;
        return if (r / 2.0 - 1.0).abs() < 0.01 || (r * 2.0 - 1.0).abs() < 0.01 { "half or double tempo".into() } else { "other tempo".into() };
    }
    let (t, g): (Vec<Beat>, Vec<Beat>) = (from_core(truth, false).beats(secs), from_core(got, false).beats(secs));
    let period = 60.0 / truth.bpm;
    let (mut off, mut bar) = (0usize, [0usize; 16]);
    for b in &t {
        let i = g.partition_point(|x| x.time < b.time);
        let near = [i.wrapping_sub(1), i].iter().filter_map(|&j| g.get(j)).min_by(|x, y| (x.time - b.time).abs().total_cmp(&(y.time - b.time).abs()));
        match near {
            Some(n) if (n.time - b.time).abs() <= 0.07f64.min(period * 0.2) => bar[(b.in_bar as i64 - n.in_bar as i64).rem_euclid(truth.beats_per_bar.max(1)) as usize % 16] += 1,
            _ => off += 1,
        }
    }
    if t.is_empty() || off * 5 > t.len() {
        return "beats off".into();
    }
    let (k, n) = bar.iter().enumerate().max_by_key(|x| x.1).unwrap();
    if n * 10 < (t.len() - off) * 9 {
        return "bar line slips".into();
    }
    if k == 0 { "right".into() } else { format!("bar line {k} beat{} off", if k == 1 { "" } else { "s" }) }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let file = args.first().expect("usage: beat1_score <answers.json> [--show]");
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    assert_eq!(v["format"], "summit-beat1-truth", "not a Beat 1 answers file");
    let mut sums: BTreeMap<&str, BTreeMap<String, usize>> = BTreeMap::new();
    let tracks = v["tracks"].as_array().unwrap();
    for t in tracks {
        let grid = |k: &str| serde_json::from_value::<Beatgrid>(t[k].clone()).ok();
        let Some(truth) = grid("truth") else { continue };
        let secs = t["duration_ms"].as_f64().unwrap_or(240_000.0) / 1000.0;
        let mut line = String::new();
        for k in ["was", "now"] {
            let r = grid(k).map_or("no grid".into(), |g| verdict(&truth, &g, secs));
            line += &format!("  {k}: {r:<22}");
            *sums.entry(k).or_default().entry(r).or_default() += 1;
        }
        if args.iter().any(|a| a == "--show") {
            println!("{line} ({}) {}", t["reason"].as_str().unwrap_or(""), t["title"].as_str().unwrap_or(""));
        }
    }
    println!("{} answers", tracks.len());
    for (k, m) in sums {
        let all: usize = m.values().sum();
        println!("{k}: right {} of {all}; {}", m.get("right").unwrap_or(&0), m.iter().filter(|x| x.0 != "right").map(|x| format!("{} {}", x.1, x.0)).collect::<Vec<_>>().join(", "));
    }
}

#[test]
fn verdicts() {
    let g = |bpm: f64, first: f64| Beatgrid {
        id: 0, source: "user".into(), imported_from: None, analyzer_version: None, is_active: true, bpm, first_beat_ms: first, beats_per_bar: 4, markers: vec![],
        confidence: None, static_grid: None,
    };
    let t = g(120.0, 500.0);
    assert_eq!(verdict(&t, &g(120.0, 510.0), 200.0), "right");
    assert_eq!(verdict(&t, &g(120.0, 1500.0), 200.0), "bar line 2 beats off");
    assert_eq!(verdict(&t, &g(120.0, 750.0), 200.0), "beats off");
    assert_eq!(verdict(&t, &g(60.0, 500.0), 200.0), "half or double tempo");
    assert_eq!(verdict(&t, &g(100.0, 500.0), 200.0), "other tempo");
}
