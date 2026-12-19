//! Debug: per-bar novelty / loudness / bass around the section boundaries of one file.
//! cargo run --release -p summit_analysis --example drop_probe -- FILE BPM OFFSET_MS [bar0 bar1]
use std::path::Path;
use summit_analysis::decode::decode_file;
use summit_analysis::sections::analyse_channels;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let pcm = decode_file(Path::new(&a[1]), None).expect("decode");
    let bpm: f64 = a[2].parse().unwrap();
    let off: f64 = a[3].parse::<f64>().unwrap() / 1000.0;
    let an = analyse_channels(&pcm.samples, pcm.channels as usize, pcm.sample_rate, bpm, off);
    println!("bpm {:.3} offset {:.4} downbeat_phase {} phrase_phase {} bars {}", an.bpm, an.beat_offset, an.downbeat_phase, an.phrase_phase, an.bars.len());
    for s in &an.sections {
        println!("  {:>7.3}-{:>7.3}s bar {:>3} {:<6} {:>3} bars  {}", s.start, s.end, (s.start_beat.saturating_sub(an.downbeat_phase)) / 4, s.kind.as_str(), s.bars, s.reason);
    }
    for b in &an.boundaries {
        println!("  boundary bar {:>3} {:>8.3}s conf {:.2} moved {:+} {}", b.bar, b.time, b.confidence, b.moved_bars, b.why);
    }
    println!("  drop1 {:?}", an.drop1);
    let b0: usize = a.get(4).and_then(|s| s.parse().ok()).unwrap_or(0);
    let b1: usize = a.get(5).and_then(|s| s.parse().ok()).unwrap_or(0);
    for j in b0..b1.min(an.bars.len()) {
        let b = an.downbeat_phase + 4 * j;
        let f = |v: &[f32]| (0..4).map(|k| format!("{:.2}", v.get(b + k).copied().unwrap_or(0.0))).collect::<Vec<_>>().join(" ");
        println!("bar {:>3} {:>8.3}s nov [{}] loud [{}] low [{}]", j, an.bars[j], f(&an.curves.novelty), f(&an.curves.loudness), f(&an.curves.low));
    }
}
