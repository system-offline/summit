//! Auto cues vs a DJ's own cues: reads a JSON-lines file of tracks (`path`, rekordbox `tempos`
//! [[inizio_s, bpm, battito]], `cues` [{type, num, start, end}], optional `genre`) — made from a
//! rekordbox.xml export — decodes each file (read-only), places auto cues on (a) the rekordbox grid
//! and (b) Summit's own grid, and prints hit rates, overall and per hot-cue slot.
//!
//! rekordbox positions are on Pioneer's timeline (no gapless trim): they are moved onto Summit's
//! gapless timeline with `summit_codec::foreign` first (AAC −47.9 ms, MP3 per file), or every cue
//! would score up to ~50 ms late.
//!
//! ```text
//! cargo run --release -p summit_analysis --example cue_eval -- tracks.jsonl [out.json]
//!   CUE_EVAL_CACHE=dir   cache each track's section analysis (rekordbox grid) as JSON: re-runs
//!                        after a cues.rs change skip the decode (delete it after a sections.rs change)
//!   CUE_EVAL_RB_ONLY=1   score the rekordbox grid only (skip Summit's own grid analysis)
//!   CUE_EVAL_THREADS=n   worker threads (default 4)
//! ```

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use serde_json::{json, Value};
use summit_analysis::cues::{self, CueKind, CueOptions};
use summit_analysis::grid::{BeatGrid, TempoMarker};
use summit_analysis::sections::{self, Analysis};
use summit_analysis::{analyze_grid, decode_file, AnalysisOptions};
use summit_codec::foreign;

fn rb_grid(tempos: &[Value], shift: f64) -> Option<BeatGrid> {
    let ms: Vec<TempoMarker> = tempos
        .iter()
        .filter_map(|t| Some(TempoMarker { time: t[0].as_f64()? - shift, bpm: t[1].as_f64()?, beat_in_bar: t[2].as_u64().unwrap_or(1).clamp(1, 4) as u8, flags: 0 }))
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
    tracks: usize,
    rb: usize,
    hit_beat: usize,
    hit_bar: usize,
    hit_2bar: usize,
    auto_hot: usize,
    auto_hot_hit: usize,
    a_total: usize,
    a_hit: usize,
    rb_on_bar: usize,
    /// per slot A–H: user cues in the slot
    slot_user: [usize; 8],
    /// user cue in this slot and an auto cue in the same slot
    slot_pairs: [usize; 8],
    /// of the pairs: within ±½ bar / ±2 bars
    slot_hits: [usize; 8],
    slot_hits2: [usize; 8],
}

impl Tally {
    fn add(&mut self, o: &Tally) {
        self.tracks += o.tracks;
        self.rb += o.rb;
        self.hit_beat += o.hit_beat;
        self.hit_bar += o.hit_bar;
        self.hit_2bar += o.hit_2bar;
        self.auto_hot += o.auto_hot;
        self.auto_hot_hit += o.auto_hot_hit;
        self.a_total += o.a_total;
        self.a_hit += o.a_hit;
        self.rb_on_bar += o.rb_on_bar;
        for k in 0..8 {
            self.slot_user[k] += o.slot_user[k];
            self.slot_pairs[k] += o.slot_pairs[k];
            self.slot_hits[k] += o.slot_hits[k];
            self.slot_hits2[k] += o.slot_hits2[k];
        }
    }
}

/// rekordbox hot cues of a track as (slot, start on Summit's timeline).
fn rb_hot(rb: &[Value], shift: f64) -> Vec<(i64, f64)> {
    rb.iter().filter(|c| c["num"].as_i64().unwrap_or(-1) >= 0).map(|c| (c["num"].as_i64().unwrap(), c["start"].as_f64().unwrap() - shift)).collect()
}

fn score(t: &mut Tally, grid: &BeatGrid, auto: &[cues::AutoCue], rbs: &[(i64, f64)]) {
    t.tracks += 1;
    let beat = 60.0 / grid.bpm;
    let bar = 4.0 * beat;
    let pos: Vec<f64> = auto.iter().map(|c| c.start).collect();
    let hot: Vec<f64> = auto.iter().filter(|c| c.kind == CueKind::Hot).map(|c| c.start).collect();
    let dist = |x: f64, v: &[f64]| v.iter().map(|p| (p - x).abs()).fold(f64::INFINITY, f64::min);
    let downs: Vec<f64> = grid.beats(1e5).iter().filter(|b| b.in_bar == 1).map(|b| b.time).collect();
    for &(num, s) in rbs {
        t.rb += 1;
        if (0..8).contains(&num) {
            t.slot_user[num as usize] += 1;
        }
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
            if (s - c.start).abs() <= bar * 0.5 + 1e-6 {
                t.slot_hits[sl] += 1;
            }
            if (s - c.start).abs() <= bar * 2.0 + 1e-6 {
                t.slot_hits2[sl] += 1;
            }
        }
    }
}

fn cache_path(dir: &str, path: &str, shift: f64, g: &BeatGrid) -> std::path::PathBuf {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut h);
    format!("{:.6}/{:.6}/{:.4}/{}", shift, g.first_downbeat, g.bpm, sections::ANALYSIS_VERSION).hash(&mut h);
    Path::new(dir).join(format!("{:016x}.json", h.finish()))
}

fn print(name: &str, t: &Tally) {
    let pct = |x: usize, y: usize| if y == 0 { 0.0 } else { 100.0 * x as f64 / y as f64 };
    println!(
        "{name}: {} tracks, {} rekordbox hot cues | hit by any auto cue: ±½ beat {:.1}%, ±½ bar {:.1}%, ±2 bars {:.1}% | auto hot cues near a rekordbox cue (±½ bar) {:.1}% of {} | hot cue A = auto Mix in (±½ beat) {:.1}% of {} | rekordbox cues on a downbeat {:.1}%",
        t.tracks,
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
    println!("  slot  user  paired  ±½bar  ±2bars");
    for k in 0..8 {
        if t.slot_user[k] == 0 {
            continue;
        }
        println!(
            "  {}     {:>4}  {:>4}   {:>5.1}%  {:>5.1}%",
            (b'A' + k as u8) as char,
            t.slot_user[k],
            t.slot_pairs[k],
            pct(t.slot_hits[k], t.slot_pairs[k]),
            pct(t.slot_hits2[k], t.slot_pairs[k])
        );
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let lines: Vec<Value> = std::fs::read_to_string(&args[1]).unwrap().lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    let cache = std::env::var("CUE_EVAL_CACHE").ok();
    if let Some(d) = &cache {
        std::fs::create_dir_all(d).unwrap();
    }
    let rb_only = std::env::var("CUE_EVAL_RB_ONLY").is_ok();
    let threads: usize = std::env::var("CUE_EVAL_THREADS").ok().and_then(|s| s.parse().ok()).unwrap_or(4);
    let next = AtomicUsize::new(0);
    #[derive(Default)]
    struct Acc {
        rb: Tally,
        summit: Tally,
        by_genre: BTreeMap<String, Tally>,
        outs: Vec<Value>,
    }
    let acc = Mutex::new(Acc::default());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(tr) = lines.get(i) else { break };
                let path = tr["path"].as_str().unwrap();
                // rekordbox → Summit timeline (seconds to subtract)
                let shift = if std::env::var("CUE_EVAL_NO_SHIFT").is_ok() { 0.0 } else { foreign::offset(foreign::Tool::Pioneer, Path::new(path)).map(|o| o.ms / 1000.0).unwrap_or(0.0) };
                let rbc = tr["cues"].as_array().cloned().unwrap_or_default();
                let rbs = rb_hot(&rbc, shift);
                let genre = tr["genre"].as_str().unwrap_or("").to_string();
                let mut out = json!({"title": tr["title"], "genre": genre, "shift_ms": shift * 1000.0,
                    "rb": rbs.iter().map(|x| json!([x.0, x.1])).collect::<Vec<_>>()});
                let mut ta = Tally::default();
                let mut tb = Tally::default();
                let g = rb_grid(tr["tempos"].as_array().map(|v| v.as_slice()).unwrap_or(&[]), shift);
                let cp = match (&cache, &g) {
                    (Some(d), Some(g)) => Some(cache_path(d, path, shift, g)),
                    _ => None,
                };
                let cached: Option<(Analysis, f64)> = cp.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok());
                let mut pcm = None;
                if cached.is_none() || !rb_only {
                    match decode_file(Path::new(path), None) {
                        Ok(p) => pcm = Some(p),
                        Err(_) => continue,
                    }
                }
                if let Some(g) = &g {
                    let (a, dur) = match cached {
                        Some(x) => x,
                        None => {
                            let p = pcm.as_ref().unwrap();
                            // as the "structure" analyzer does: on the grid itself when it is one tempo
                            let a = sections::analyse_for_grid(&p.samples, p.channels as usize, p.sample_rate, g);
                            let dur = p.duration();
                            if let Some(cp) = &cp {
                                let _ = std::fs::write(cp, serde_json::to_vec(&(&a, dur)).unwrap());
                            }
                            (a, dur)
                        }
                    };
                    let c = cues::plan(g, dur, &a, &CueOptions::default());
                    let bars = cues::Bars::new(g, dur, &a);
                    out["downbeats"] = json!(bars.downbeats);
                    out["origin"] = json!(bars.origin);
                    out["cache"] = json!(cp.as_ref().map(|p| p.to_string_lossy().to_string()));
                    score(&mut ta, g, &c, &rbs);
                    out["bpm"] = json!(g.bpm);
                    let per = 60.0 / g.bpm;
                    out["refine_ms"] = json!(((a.beat_offset - g.first_downbeat) / per + 0.5).rem_euclid(1.0) * per * 1000.0 - per * 500.0);
                    out["auto_rbgrid"] = json!(c.iter().filter(|c| c.kind != CueKind::Memory).collect::<Vec<_>>());
                    out["sections"] = json!(a.sections.iter().map(|s| json!([s.kind, s.start, s.end, s.energy, s.low, s.high])).collect::<Vec<_>>());
                }
                if !rb_only {
                    let p = pcm.as_ref().unwrap();
                    if let Some(g) = analyze_grid(p.view(), &AnalysisOptions::default()) {
                        let a = sections::analyse_for_grid(&p.samples, p.channels as usize, p.sample_rate, &g);
                        let c = cues::plan(&g, p.duration(), &a, &CueOptions::default());
                        score(&mut tb, &g, &c, &rbs);
                    }
                }
                let mut guard = acc.lock().unwrap();
                guard.rb.add(&ta);
                guard.summit.add(&tb);
                let gk = genre_key(&genre);
                guard.by_genre.entry(gk).or_default().add(&ta);
                guard.outs.push(out);
            });
        }
    });
    let acc = acc.into_inner().unwrap();
    print("rekordbox grid", &acc.rb);
    if !rb_only {
        print("Summit grid", &acc.summit);
    }
    let pct = |x: usize, y: usize| if y == 0 { 0.0 } else { 100.0 * x as f64 / y as f64 };
    println!("Drop 1 (D) by genre, rekordbox grid (±2 bars of pairs):");
    for (g, t) in &acc.by_genre {
        if t.slot_pairs[3] >= 10 {
            println!("  {g:<14} D {:>5.1}% of {:>3}  G {:>5.1}% of {:>3}", pct(t.slot_hits2[3], t.slot_pairs[3]), t.slot_pairs[3], pct(t.slot_hits2[6], t.slot_pairs[6]), t.slot_pairs[6]);
        }
    }
    if let Some(p) = args.get(2) {
        std::fs::write(p, serde_json::to_string(&acc.outs).unwrap()).unwrap();
    }
}

/// Coarse genre families (rekordbox genre strings are free text).
fn genre_key(g: &str) -> String {
    let l = g.to_lowercase();
    let k = if l.contains("tech house") {
        "tech house"
    } else if l.contains("house") || l.contains("techno") {
        "house"
    } else if l.contains("pop") || l == "dance" {
        "pop/dance"
    } else if l.contains("hip") || l.contains("rap") || l.contains("r&b") {
        "hip hop"
    } else if l.contains("bass") || l.contains("dubstep") || l.contains("trap") || l.contains("drum") {
        "bass"
    } else if l.is_empty() {
        "(none)"
    } else {
        "other"
    };
    k.to_string()
}
