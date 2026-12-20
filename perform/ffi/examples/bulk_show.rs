//! [songform2] Lab: a batch of shows the way the app's Generate makes them (the lighting job on its own thread,
//! the section model's provider registered), to time the two passes of a batch (perform/SECTIONS_EVAL.md,
//! "Song form, round 2"). Scratch only: it refuses to run without `SUMMIT_LIGHTING_DIR` (shows) and
//! `SUMMIT_SECTIONS_CACHE` (the model's kept frames) pointing somewhere else than the app's data.
//!
//!   SUMMIT_LIGHTING_DIR=/scratch/l SUMMIT_SECTIONS_CACHE=/scratch/s \
//!   cargo run --release -p perform_ffi --features core --example bulk_show -- LIST.tsv [--bulk] [--limit N] [--wide N]
//!
//! LIST.tsv: track id, …, the file path (first column starting with `/`), optionally BPM right after the path.
//! `--bulk`: the first pass (prepared stems and kept frames only). Without it: the pass that may separate.
//! `--wide N`: N jobs at a time (the app's listening pass runs two: one separates while the other's model runs).
//! Prints per track: seconds, the stages seen, whether the model listened; then the wall time a track.
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let list = args.first().expect("usage: bulk_show LIST.tsv [--bulk] [--limit N]");
    let bulk = args.iter().any(|a| a == "--bulk");
    let limit: usize = args.iter().position(|a| a == "--limit").and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok()).unwrap_or(usize::MAX);
    for k in ["SUMMIT_LIGHTING_DIR", "SUMMIT_SECTIONS_CACHE"] {
        let v = std::env::var(k).unwrap_or_default();
        assert!(!v.is_empty() && !v.contains("summit/data"), "{k} must point at a scratch folder");
    }
    perform_ffi::sections_model::register(&serde_json::Value::Null);
    let mut jobs = perform_lighting::jobs::Jobs::new();
    let wide: usize = args.iter().position(|a| a == "--wide").and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok()).unwrap_or(1);
    let (mut n, mut used) = (0, 0);
    let all = Instant::now();
    let text = std::fs::read_to_string(list).expect("list");
    let mut todo = text.lines().take(limit).filter_map(|line| {
        let f: Vec<&str> = line.split('\t').collect();
        let pi = f.iter().position(|x| x.starts_with('/'))?;
        let bpm: f64 = f.get(pi + 1).and_then(|s| s.parse().ok()).unwrap_or(f64::NAN);
        Some((f[0].to_string(), perform_lighting::analysis::AnalysisRequest { track_id: format!("lab{}", f[0]), path: f[pi].to_string(), bpm, beat_offset_ms: 0.0, duration_ms: 0.0 }))
    });
    // (job id, key, started, stages seen)
    let mut active: Vec<(u64, String, Instant, Vec<(String, f64)>)> = vec![];
    loop {
        while active.len() < wide {
            let Some((key, req)) = todo.next() else { break };
            let id = jobs.start(req, if bulk { "{\"bulk\":true,\"style\":\"club\"}".into() } else { "{\"style\":\"club\"}".into() });
            active.push((id, key, Instant::now(), vec![]));
        }
        if active.is_empty() {
            break;
        }
        let mut k = 0;
        while k < active.len() {
            let s = jobs.state(active[k].0).expect("job");
            let at = active[k].2.elapsed().as_secs_f64();
            if active[k].3.last().is_none_or(|x| x.0 != s.stage) {
                active[k].3.push((s.stage.clone(), at));
            }
            if s.done {
                let (_, key, t, stages) = active.remove(k);
                n += 1;
                used += (s.model_used == Some(true)) as usize;
                let stages: Vec<String> = stages.iter().map(|(s, at)| format!("{s}@{at:.1}")).collect();
                println!("{key}\t{:.2}s\t{}\tmodel {:?} pending {}\t{}\t{}", t.elapsed().as_secs_f64(), stages.join(" "), s.model_used, s.model_pending, s.error.clone().unwrap_or_default(), s.model_note);
            } else {
                k += 1;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let total = all.elapsed().as_secs_f64();
    println!("{n} tracks, {:.2} s a track, the model listened to {used}", total / n.max(1) as f64);
}
