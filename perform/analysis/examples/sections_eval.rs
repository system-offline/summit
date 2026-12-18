//! Print the section labels (and why) for a list of files, to check section detection on real
//! music. Files are only decoded (read-only).
//!
//! cargo run --release -p summit_analysis --example sections_eval -- LIST.tsv
//! LIST.tsv: `path<TAB>bpm<TAB>beat_offset_ms` per line (`nan` = estimate).

use std::path::Path;

use summit_analysis::decode::decode_file;
use summit_analysis::sections::analyse_channels;

fn main() {
    let list = std::fs::read_to_string(std::env::args().nth(1).expect("LIST.tsv")).expect("list");
    for line in list.lines().filter(|l| !l.trim().is_empty()) {
        let f: Vec<&str> = line.split('\t').collect();
        let path = f[0];
        let bpm: f64 = f.get(1).and_then(|s| s.parse().ok()).unwrap_or(f64::NAN);
        let off: f64 = f.get(2).and_then(|s| s.parse::<f64>().ok()).map(|ms| ms / 1000.0).unwrap_or(0.0);
        let name = Path::new(path).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let pcm = match decode_file(Path::new(path), None) {
            Ok(p) => p,
            Err(e) => {
                println!("## {name}: {e:?}");
                continue;
            }
        };
        let a = analyse_channels(&pcm.samples, pcm.channels as usize, pcm.sample_rate, bpm, if off.is_finite() { off } else { 0.0 });
        println!("## {name}  ({:.1} bpm)", a.bpm);
        for s in &a.sections {
            println!("  {:>6.1}-{:>6.1}s {:<6} {:>3} bars  {}", s.start, s.end, s.kind.as_str(), s.bars, s.reason);
        }
    }
}
