//! Auto-scripter dev harness (read-only on the music file).
//!
//! `cargo run --release -p perform_lighting --example autoscript -- <audio> <bpm|0> <beat_offset_ms> [style] [--json out.json] [--show out.json]`
//! Prints decode / analysis / generate timings and the detected sections.

use std::sync::atomic::AtomicBool;
use std::time::Instant;

use perform_lighting::analysis::{analyse_pcm, decode_file};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 3 {
        eprintln!("usage: autoscript <audio> <bpm|0> <beat_offset_ms> [style] [--json out] [--show out]");
        std::process::exit(2);
    }
    let path = &args[0];
    let bpm: f64 = args[1].parse().unwrap_or(0.0);
    let off: f64 = args[2].parse().unwrap_or(0.0);
    let style = args.get(3).filter(|s| !s.starts_with("--")).cloned().unwrap_or_else(|| "club".into());
    let opt = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let cancel = AtomicBool::new(false);
    let t0 = Instant::now();
    let (pcm, sr) = decode_file(std::path::Path::new(path), &|_| {}, &cancel).expect("decode");
    let t_dec = t0.elapsed().as_secs_f64();
    let t1 = Instant::now();
    let mut a = analyse_pcm(&pcm, sr, bpm, off / 1000.0);
    let t_an = t1.elapsed().as_secs_f64();
    a.path = path.clone();
    a.track_id = std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let t2 = Instant::now();
    let show = perform_lighting::generate::generate(&a, &style);
    let t_gen = t2.elapsed().as_secs_f64();
    println!(
        "{:.1}s audio @ {} Hz | decode {:.0} ms | analysis {:.0} ms | generate {:.1} ms | bpm {:.2} offset {:.3}s downbeat phase {} phrase phase {}",
        a.duration, sr, t_dec * 1e3, t_an * 1e3, t_gen * 1e3, a.bpm, a.beat_offset_ms / 1000.0, a.downbeat_phase, a.phrase_phase
    );
    println!("kicks {} onsets {} risers {} impacts {}", a.kicks.len(), a.onsets.len(), a.risers.len(), a.impacts.len());
    for s in &a.sections {
        println!("  {:7.2}-{:7.2}s {:>3} bars {:9} e={:.2} low={:.2}  {}", s.start, s.end, s.bars, format!("{:?}", s.kind), s.energy, s.low, s.reason);
    }
    let cues: usize = show.tracks.iter().map(|t| t.cues.len()).sum();
    println!("show: {} group tracks, {} cues, {} sections", show.tracks.len(), cues, show.sections.len());
    if let Some(o) = opt("--json") {
        std::fs::write(o, serde_json::to_string(&a).unwrap()).unwrap();
    }
    if let Some(o) = opt("--show") {
        std::fs::write(o, show.to_json()).unwrap();
    }
}
