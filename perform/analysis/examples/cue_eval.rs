//! Auto cues vs a DJ's own cues: reads a JSON-lines file of tracks (`path`, rekordbox `tempos`
//! [[inizio_s, bpm, battito]], `cues` [{type, num, start, end}]) — made from a rekordbox.xml export —
//! decodes each file (read-only), places auto cues on (a) the rekordbox grid and (b) Summit's own
//! grid, and prints hit rates.
//!
//! ```text
//! cargo run --release -p summit_analysis --example cue_eval -- tracks.jsonl [out.json]
//! ```

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use serde_json::{json, Value};
use summit_analysis::cues::{self, CueKind, CueOptions};
use summit_analysis::grid::{BeatGrid, TempoMarker};
use summit_analysis::{analyze_grid, decode_file, sections, AnalysisOptions};

fn rb_grid(tempos: &[Value]) -> Option<BeatGrid> {
    let ms: Vec<TempoMarker> = tempos
        .iter()
        .filter_map(|t| Some(TempoMarker { time: t[0].as_f64()?, bpm: t[1].as_f64()?, beat_in_bar: t[2].as_u64().unwrap_or(1).clamp(1, 4) as u8, flags: 0 }))
        .collect();
    let first = ms.first()?.clone();
    let mut g = BeatGrid::constant(first.bpm, first.time, first.beat_in_bar);
    if ms.len() > 1 {
        g.markers = ms;
        g.normalize();
    }
    Some(g)
}

#[derive(Default, Clone, Copy)]
struct Tally {
    rb: usize,
    hit_beat: usize,
    hit_bar: usize,
    hit_2bar: usize,
    auto_hot: usize,
    auto_hot_hit: usize,
    a_total: usize,
    a_hit: usize,
    rb_on_bar: usize,
    rb_on_phrase: usize,
    /// per slot A–H: (user cue in this slot and an auto cue in the same slot, of those: within ±½ bar)
    slot_pairs: [usize; 8],
    slot_hits: [usize; 8],
}

fn score(t: &mut Tally, grid: &BeatGrid, auto: &[cues::AutoCue], rb: &[Value]) {
    let beat = 60.0 / grid.bpm;
    let bar = 4.0 * beat;
    let pos: Vec<f64> = auto.iter().map(|c| c.start).collect();
    let hot: Vec<f64> = auto.iter().filter(|c| c.kind == CueKind::Hot).map(|c| c.start).collect();
    let dist = |x: f64, v: &[f64]| v.iter().map(|p| (p - x).abs()).fold(f64::INFINITY, f64::min);
    let rbs: Vec<(i64, f64)> = rb.iter().filter(|c| c["num"].as_i64().unwrap_or(-1) >= 0).map(|c| (c["num"].as_i64().unwrap(), c["start"].as_f64().unwrap())).collect();
    let downs: Vec<f64> = grid.beats(1e5).iter().filter(|b| b.in_bar == 1).map(|b| b.time).collect();
    for &(num, s) in &rbs {
        t.rb += 1;
        let d = dist(s, &pos);
        if d <= beat * 0.5 {
            t.hit_beat += 1;
        }
        if d <= bar * 0.5 {
            t.hit_bar += 1;
        }
        if d <= bar * 2.0 {
            t.hit_2bar += 1;
        }
        if dist(s, &downs) < 0.05 {
            t.rb_on_bar += 1;
        }
        if num == 0 {
            t.a_total += 1;
            if let Some(mi) = auto.iter().find(|c| c.kind == CueKind::Load) {
                if (mi.start - s).abs() <= beat * 0.5 {
                    t.a_hit += 1;
                }
            }
        }
    }
    let rbpos: Vec<f64> = rbs.iter().map(|x| x.1).collect();
    for &h in &hot {
        t.auto_hot += 1;
        if dist(h, &rbpos) <= bar * 0.5 {
            t.auto_hot_hit += 1;
        }
    }
    for c in auto.iter().filter(|c| c.kind == CueKind::Hot) {
        let sl = c.slot.unwrap_or(0) as usize;
        if let Some(&(_, s)) = rbs.iter().find(|x| x.0 == sl as i64) {
            t.slot_pairs[sl] += 1;
            if (s - c.start).abs() <= bar * 0.5 {
                t.slot_hits[sl] += 1;
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let lines: Vec<Value> = std::fs::read_to_string(&args[1]).unwrap().lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    let next = AtomicUsize::new(0);
    let tallies = Mutex::new((Tally::default(), Tally::default(), 0usize, Vec::<Value>::new()));
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(tr) = lines.get(i) else { break };
                let Ok(pcm) = decode_file(std::path::Path::new(tr["path"].as_str().unwrap()), None) else { continue };
                let dur = pcm.duration();
                let rbc = tr["cues"].as_array().cloned().unwrap_or_default();
                let mut out = json!({"title": tr["title"], "rb": rbc});
                let mut ta = Tally::default();
                let mut tb = Tally::default();
                if let Some(g) = rb_grid(tr["tempos"].as_array().map(|v| v.as_slice()).unwrap_or(&[])) {
                    let a = sections::analyse_pcm(&pcm.samples, pcm.sample_rate, g.bpm, g.first_downbeat);
                    let c = cues::plan(&g, dur, &a, &CueOptions::default());
                    score(&mut ta, &g, &c, &rbc);
                    out["auto_rbgrid"] = json!(c);
                    out["sections"] = json!(a.sections.iter().map(|s| json!([s.kind, s.start])).collect::<Vec<_>>());
                }
                if let Some(g) = analyze_grid(pcm.view(), &AnalysisOptions::default()) {
                    let a = sections::analyse_pcm(&pcm.samples, pcm.sample_rate, g.bpm, g.first_downbeat);
                    let c = cues::plan(&g, dur, &a, &CueOptions::default());
                    score(&mut tb, &g, &c, &rbc);
                    out["auto_summit"] = json!(c);
                }
                let mut guard = tallies.lock().unwrap();
                let t = &mut *guard;
                for (dst, src) in [(&mut t.0, ta), (&mut t.1, tb)] {
                    dst.rb += src.rb;
                    dst.hit_beat += src.hit_beat;
                    dst.hit_bar += src.hit_bar;
                    dst.hit_2bar += src.hit_2bar;
                    dst.auto_hot += src.auto_hot;
                    dst.auto_hot_hit += src.auto_hot_hit;
                    dst.a_total += src.a_total;
                    dst.a_hit += src.a_hit;
                    dst.rb_on_bar += src.rb_on_bar;
                    for k in 0..8 {
                        dst.slot_pairs[k] += src.slot_pairs[k];
                        dst.slot_hits[k] += src.slot_hits[k];
                    }
                }
                t.2 += 1;
                t.3.push(out);
            });
        }
    });
    let (a, b, n, outs) = tallies.into_inner().unwrap();
    let pct = |x: usize, y: usize| if y == 0 { 0.0 } else { 100.0 * x as f64 / y as f64 };
    println!("tracks evaluated: {n}");
    for (name, t) in [("rekordbox grid", a), ("Summit grid", b)] {
        println!(
            "{name}: {} rekordbox hot cues | hit by any auto cue: ±½ beat {:.1}%, ±½ bar {:.1}%, ±2 bars {:.1}% | auto hot cues A–E near a rekordbox cue (±½ bar) {:.1}% of {} | hot cue A = auto Mix in (±½ beat) {:.1}% of {} | rekordbox cues on a downbeat of this grid {:.1}%",
            t.rb,
            pct(t.hit_beat, t.rb),
            pct(t.hit_bar, t.rb),
            pct(t.hit_2bar, t.rb),
            pct(t.auto_hot_hit, t.auto_hot),
            t.auto_hot,
            pct(t.a_hit, t.a_total),
            t.a_total,
            pct(t.rb_on_bar, t.rb)
        );
        let per: Vec<String> = (0..8)
            .filter(|&k| t.slot_pairs[k] > 0)
            .map(|k| format!("{}: {:.0}% of {}", (b'A' + k as u8) as char, pct(t.slot_hits[k], t.slot_pairs[k]), t.slot_pairs[k]))
            .collect();
        println!("  same slot, within ±½ bar: {}", per.join(" · "));
    }
    if let Some(p) = args.get(2) {
        std::fs::write(p, serde_json::to_string(&outs).unwrap()).unwrap();
    }
}
