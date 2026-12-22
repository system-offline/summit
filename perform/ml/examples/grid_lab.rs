//! Scores the beat-grid analyzer's bar lines (Beat This! + the Summit Beat Tracker) against labelled bar lines.
//! Music files are only decoded.
//!
//!   cargo run --release -p summit_ml --example grid_lab -- CACHE_DIR TRUTH_DIR [TRUTH_DIR ...] [--only ID,ID] [--dump]
//!
//! TRUTH_DIR/*.json: section truth files (perform/SECTIONS_EVAL.md; `path`, `bars_ms`, `grid.bpm`). The neural
//! tracker's beats are kept in CACHE_DIR/<uid>.coarse.json, so a second run takes about a second a track.
//! Per track: the share of the truth's bar lines that have one of the grid's downbeats on them, how far off
//! (in beats) the others are, and why the bar phase was chosen. `--dump`: the per-phase evidence as JSON lines.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use serde_json::{json, Value};
use summit_analysis::sbt::{self, Coarse, Params};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let only: Option<Vec<i64>> = args.iter().position(|a| a == "--only").map(|i| args[i + 1].split(',').filter_map(|x| x.parse().ok()).collect());
    let dump = args.iter().any(|a| a == "--dump");
    let dirs: Vec<&String> = args.iter().take_while(|a| !a.starts_with("--")).collect();
    let (cache, truths) = dirs.split_first().expect("usage: grid_lab CACHE_DIR TRUTH_DIR ...");
    std::fs::create_dir_all(cache).expect("cache dir");
    for dir in truths {
        let mut files: Vec<_> = std::fs::read_dir(dir).expect("truth dir").flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
        files.sort();
        let ts: Vec<Value> = files
            .iter()
            .filter_map(|p| serde_json::from_slice::<Value>(&std::fs::read(p).ok()?).ok())
            .filter(|t| t["bars_ms"].is_array() && only.as_ref().map_or(true, |o| o.contains(&t["id"].as_i64().unwrap_or(-1))))
            .collect();
        let next = AtomicUsize::new(0);
        let rows: Mutex<Vec<(f64, String, Value)>> = Mutex::new(vec![]);
        std::thread::scope(|s| {
            for _ in 0..3 {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(t) = ts.get(i) else { break };
                    match one(t, Path::new(cache.as_str())) {
                        Ok(r) => rows.lock().unwrap().push(r),
                        Err(e) => eprintln!("{}: {e}", t["title"]),
                    }
                });
            }
        });
        let mut rows = rows.into_inner().unwrap();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        for r in &rows {
            if dump {
                println!("{}", r.2);
            } else if r.0 < 0.9 {
                println!("{:5.0}%  {}", 100.0 * r.0, r.1);
            }
        }
        let ok = rows.iter().filter(|r| r.0 >= 0.9).count();
        let mean = rows.iter().map(|r| r.0).sum::<f64>() / rows.len().max(1) as f64;
        eprintln!("{dir}: bar line right (on ≥ 90 % of the bars) on {ok} of {} tracks; bars right, mean {:.1} %", rows.len(), 100.0 * mean);
    }
}

fn one(t: &Value, cache: &Path) -> Result<(f64, String, Value), String> {
    let path = t["path"].as_str().ok_or("no path")?;
    let pcm = summit_analysis::decode_file(Path::new(path), None).map_err(|e| e.to_string())?;
    let ch = pcm.channels.max(1) as usize;
    let mono: Vec<f32> = pcm.samples.chunks_exact(ch).map(|f| f.iter().sum::<f32>() / ch as f32).collect();
    let f = cache.join(format!("{}.coarse.json", t["uid"].as_str().unwrap_or("x")));
    let coarse = match std::fs::read(&f).ok().and_then(|d| serde_json::from_slice::<(Vec<f64>, Vec<f64>)>(&d).ok()) {
        Some((beats, downbeats)) => Coarse { beats, downbeats },
        None => {
            let o = summit_ml::beat_this::track(&mono, pcm.sample_rate)?;
            std::fs::write(&f, serde_json::to_vec(&(&o.beats, &o.downbeats)).unwrap()).map_err(|e| e.to_string())?;
            Coarse { beats: o.beats, downbeats: o.downbeats }
        }
    };
    let r = sbt::analyze_with_coarse_raw(&mono, pcm.sample_rate, &coarse, &Params::default());
    let bars: Vec<f64> = t["bars_ms"].as_array().unwrap().iter().filter_map(|v| v.as_f64()).map(|v| v / 1000.0).collect();
    let beat = 60.0 / t["grid"]["bpm"].as_f64().unwrap_or(120.0);
    let mut hist = std::collections::BTreeMap::<i64, usize>::new();
    let inner = &bars[4.min(bars.len())..bars.len().saturating_sub(4).max(4.min(bars.len()))];
    for &b in inner {
        let k = r.downbeats.partition_point(|&d| d < b);
        let near = r.downbeats[k.saturating_sub(1)..(k + 1).min(r.downbeats.len())].iter().map(|d| d - b).min_by(|a, c| a.abs().total_cmp(&c.abs())).unwrap_or(1e9);
        *hist.entry(if near > 1e8 { 99 } else { (near / beat).round() as i64 }).or_default() += 1;
    }
    let share = hist.get(&0).copied().unwrap_or(0) as f64 / inner.len().max(1) as f64;
    let phase = r.bar_phase.as_ref().map(|p| format!("by {} phase {} votes {:?} audio {:.2?}{}", p.by, p.phase, p.votes, p.audio, p.stretches.iter().map(|s| format!(" [{:.0}s {} beats -> {} {:?} {}]", s.t, s.beats, s.phase, s.votes, if s.accepted { "yes" } else { "no" })).collect::<String>())).unwrap_or_default();
    let line = format!("{:>5} {:<34} {:>7} truth {:.2} got {:.2} {:<13} {:?} {phase}", t["id"], t["title"].as_str().unwrap_or("").chars().take(34).collect::<String>(), t["group"].as_str().unwrap_or(""), 60.0 / beat, r.bpm, r.klass, hist);
    // which phase the truth names on this grid's own beats (dump): per beat-of-bar, the truth bars on it
    let mut truth_votes = [0usize; 8];
    for &b in &bars {
        let k = r.beats.partition_point(|&d| d < b);
        for i in k.saturating_sub(1)..(k + 1).min(r.beats.len()) {
            if (r.beats[i] - b).abs() < 0.25 * beat {
                truth_votes[i % r.beats_per_bar.clamp(1, 8) as usize] += 1;
                break;
            }
        }
    }
    let d = json!({"id": t["id"], "title": t["title"], "group": t["group"], "share": share, "truth_votes": truth_votes, "bpb": r.beats_per_bar, "bpm": r.bpm, "klass": r.klass, "phase": r.bar_phase});
    Ok((share, line, d))
}
