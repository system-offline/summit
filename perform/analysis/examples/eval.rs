//! Batch-analyse a list of files (one path per line) and write one JSON object per line, for
//! evaluation against a reference (the scratch scripts compare with rekordbox's export).
//!
//! cargo run --release -p summit_analysis --example eval -- LIST OUT.jsonl [--threads N] [--grid auto|constant|dynamic]
//! cargo run --release -p summit_analysis --example eval -- --bench FILE   (one core, per-stage timings)

use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use summit_analysis::*;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(|s| s.as_str()) == Some("--bench") {
        let path = PathBuf::from(&args[1]);
        let opts = AnalysisOptions::default();
        for _ in 0..3 {
            let a = analyze_file(&path, &opts).expect("analyse");
            println!("{:.1}s audio: {:?}", a.duration, a.timings);
            if let Some(g) = &a.grid {
                println!("  bpm {:.3} markers {} dynamic {} downbeat {:.3}", g.bpm, g.markers.len(), g.dynamic, g.first_downbeat);
            }
            if let Some(k) = &a.key {
                println!("  key {} ({}) conf {:.2}", k.camelot, k.name, k.confidence);
            }
            if let Some(l) = &a.loudness {
                println!("  {:.2} LUFS, TP {:.2} dB, LRA {:.1}", l.integrated_lufs, l.true_peak_db, l.lra);
            }
        }
        return;
    }
    let list = std::fs::read_to_string(&args[0]).expect("list");
    let paths: Vec<PathBuf> = list.lines().filter(|l| !l.trim().is_empty()).map(PathBuf::from).collect();
    let mut threads = 0;
    let mut opts = AnalysisOptions { debug: true, ..Default::default() };
    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--threads" => {
                threads = args[i + 1].parse().unwrap();
                i += 1;
            }
            "--grid" => {
                opts.grid_mode = match args[i + 1].as_str() {
                    "constant" => GridMode::Constant,
                    "dynamic" => GridMode::Dynamic,
                    _ => GridMode::Auto,
                };
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    let out = Mutex::new(std::fs::File::create(&args[1]).expect("out"));
    let done = std::sync::atomic::AtomicUsize::new(0);
    let t0 = std::time::Instant::now();
    analyze_batch(&paths, &opts, threads, None, |i, r| {
        let line = match r {
            Ok(mut a) => {
                if let Some(w) = a.waveform.as_mut() {
                    w.detail.clear();
                    w.overview.clear();
                }
                if let Some(s) = a.structure.as_mut() {
                    s.bar_db.clear();
                    s.bars.clear();
                    s.phrases.clear();
                }
                serde_json::json!({"path": paths[i], "a": a})
            }
            Err(e) => serde_json::json!({"path": paths[i], "error": e.to_string()}),
        };
        let mut f = out.lock().unwrap();
        writeln!(f, "{line}").unwrap();
        let n = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if n % 50 == 0 {
            eprintln!("{n}/{} {:.1}s", paths.len(), t0.elapsed().as_secs_f64());
        }
    });
    eprintln!("done {} in {:.1}s", paths.len(), t0.elapsed().as_secs_f64());
}
