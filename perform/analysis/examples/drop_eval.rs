//! Section boundaries vs a DJ's own drop: how far (in beats) the analysed "drop" section start, the
//! nearest section start of any kind and the auto *Drop 1* cue are from the user's hot cue D, and
//! whether the analysis' own bar line and 8-bar phrase grid agree with the rekordbox grid the user
//! set the cue on. Same input as `cue_eval` (a JSON-lines file made from a rekordbox.xml export:
//! `path`, `tempos`, `cues`); rekordbox positions are moved onto Summit's gapless timeline with
//! `summit_codec::foreign`. Files are only decoded (read-only).
//!
//! ```text
//! cargo run --release -p summit_analysis --example drop_eval -- tracks.jsonl [out.json]
//!   CUE_EVAL_CACHE=dir   cache each track's section analysis (the cue_eval cache: same keys)
//!   CUE_EVAL_THREADS=n   worker threads (default 4)
//!   DROP_EVAL_FREE=1     don't tell the analysis the grid's bar line (the old behaviour: it guesses)
//! ```

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use serde_json::{json, Value};
use summit_analysis::cues::{self, CueKind, CueOptions, Role};
use summit_analysis::grid::{BeatGrid, TempoMarker};
use summit_analysis::sections::{self, Analysis, SectionKind};
use summit_analysis::decode_file;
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

fn cache_path(dir: &str, path: &str, shift: f64, g: &BeatGrid, free: bool) -> std::path::PathBuf {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut h);
    format!("{:.6}/{:.6}/{:.4}/{}", shift, g.first_downbeat, g.bpm, sections::ANALYSIS_VERSION).hash(&mut h);
    Path::new(dir).join(format!("{:016x}{}.json", h.finish(), if free { "f" } else { "" }))
}

/// Signed distance in beats of the grid from `from` to `x` (+ = `x` is later), rounded to a beat.
fn beats_between(beats: &[f64], from: f64, x: f64) -> i64 {
    let idx = |t: f64| -> i64 {
        let i = beats.partition_point(|&b| b < t);
        if i == 0 {
            0
        } else if i >= beats.len() {
            beats.len() as i64 - 1
        } else if t - beats[i - 1] <= beats[i] - t {
            i as i64 - 1
        } else {
            i as i64
        }
    };
    idx(x) - idx(from)
}

#[derive(Default)]
struct Hist(BTreeMap<i64, usize>, usize);

impl Hist {
    fn add(&mut self, d: Option<i64>) {
        match d {
            Some(d) => *self.0.entry(d).or_default() += 1,
            None => self.1 += 1,
        }
    }
    fn n(&self) -> usize {
        self.0.values().sum::<usize>() + self.1
    }
    fn count(&self, f: impl Fn(i64) -> bool) -> usize {
        self.0.iter().filter(|(k, _)| f(**k)).map(|(_, v)| *v).sum()
    }
    fn print(&self, name: &str) {
        let n = self.n().max(1);
        let pct = |c: usize| 100.0 * c as f64 / n as f64;
        let row = |label: &str, c: usize| print!("  {label} {c} ({:.1}%)", pct(c));
        println!("{name}: {} tracks", self.n());
        row("exact", self.count(|d| d == 0));
        row("| ±1 beat", self.count(|d| d.abs() == 1));
        row("| ±2-3 beats", self.count(|d| (2..=3).contains(&d.abs())));
        row("| +4 (1 bar late)", self.count(|d| d == 4));
        row("| −4 (1 bar early)", self.count(|d| d == -4));
        println!();
        row("±5-7", self.count(|d| (5..=7).contains(&d.abs())));
        row("| +8 (2 bars late)", self.count(|d| d == 8));
        row("| −8", self.count(|d| d == -8));
        row("| ±9-15", self.count(|d| (9..=15).contains(&d.abs())));
        row("| ±16", self.count(|d| d.abs() == 16));
        row("| ±17-32", self.count(|d| (17..=32).contains(&d.abs())));
        row("| further", self.count(|d| d.abs() > 32));
        row("| none", self.1);
        println!();
        println!(
            "  within ±½ bar {:.1}%  ±1 bar {:.1}%  ±2 bars {:.1}%  | a whole number of bars off (≠ 0, ≤ 4 bars) {:.1}%",
            pct(self.count(|d| d.abs() <= 2)),
            pct(self.count(|d| d.abs() <= 4)),
            pct(self.count(|d| d.abs() <= 8)),
            pct(self.count(|d| d != 0 && d % 4 == 0 && d.abs() <= 16))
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
    let free = std::env::var("DROP_EVAL_FREE").is_ok();
    let threads: usize = std::env::var("CUE_EVAL_THREADS").ok().and_then(|s| s.parse().ok()).unwrap_or(4);
    let next = AtomicUsize::new(0);
    #[derive(Default)]
    struct Acc {
        drop_sec: Hist,
        any_sec: Hist,
        cue: Hist,
        cue_vs_sec: Hist,
        all_slots: Hist,
        slot: [Hist; 8],
        /// (bar line of the analysis − rekordbox bar line) in beats mod 4, tracks with D on a rekordbox downbeat
        bar_phase: [usize; 4],
        /// (D's bar − the analysis' phrase start) mod 8
        phrase_phase: [usize; 8],
        outs: Vec<Value>,
        nsec: usize,
        ntr: usize,
        pairs: [usize; 8],
        hit: [usize; 8],
        hit2: [usize; 8],
    }
    // research: DROP_EVAL_VARIANTS="name:K=V,K=V;name2:…" analyses each track once per variant
    let variants: Vec<(String, Vec<(String, f32)>)> = std::env::var("DROP_EVAL_VARIANTS")
        .ok()
        .map(|v| {
            v.split(';')
                .filter(|x| !x.is_empty())
                .map(|x| {
                    let (n, kv) = x.split_once(':').unwrap_or((x, ""));
                    (n.to_string(), kv.split(',').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.to_string(), v.parse().unwrap())).collect())
                })
                .collect()
        })
        .unwrap_or_else(|| vec![("".into(), vec![])]);
    let nv = variants.len();
    let acc = Mutex::new((0..nv).map(|_| Acc::default()).collect::<Vec<Acc>>());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(tr) = lines.get(i) else { break };
                let path = tr["path"].as_str().unwrap();
                let shift = foreign::offset(foreign::Tool::Pioneer, Path::new(path)).map(|o| o.ms / 1000.0).unwrap_or(0.0);
                let hot: Vec<(i64, f64)> = tr["cues"]
                    .as_array()
                    .map(|v| v.iter().filter(|c| c["num"].as_i64().unwrap_or(-1) >= 0).map(|c| (c["num"].as_i64().unwrap(), c["start"].as_f64().unwrap() - shift)).collect())
                    .unwrap_or_default();
                let Some(g) = rb_grid(tr["tempos"].as_array().map(|v| v.as_slice()).unwrap_or(&[]), shift) else { continue };
                let cp = if nv > 1 { None } else { cache.as_ref().map(|d| cache_path(d, path, shift, &g, free)) };
                let cached: Option<(Analysis, f64)> = cp.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok());
                let pcm = if cached.is_none() { decode_file(Path::new(path), None).ok() } else { None };
                if cached.is_none() && pcm.is_none() {
                    continue;
                }
                for (vi, var) in variants.iter().enumerate() {
                sections::set_tune(var.1.clone());
                let (a, dur) = match cached.clone() {
                    Some(x) => x,
                    None => {
                        let p = pcm.as_ref().unwrap();
                        let a = if free {
                            sections::analyse_channels(&p.samples, p.channels as usize, p.sample_rate, g.bpm, g.first_downbeat)
                        } else {
                            sections::analyse_on_grid(&p.samples, p.channels as usize, p.sample_rate, g.bpm, g.first_downbeat)
                        };
                        let dur = p.duration();
                        if let Some(cp) = &cp {
                            let _ = std::fs::write(cp, serde_json::to_vec(&(&a, dur)).unwrap());
                        }
                        (a, dur)
                    }
                };
                let gb: Vec<f64> = g.beats(dur).iter().map(|b| b.time).collect();
                let downs: Vec<f64> = g.beats(dur).iter().filter(|b| b.in_bar == 1).map(|b| b.time).collect();
                if gb.len() < 16 {
                    continue;
                }
                let planned = cues::plan(&g, dur, &a, &CueOptions::default());
                let auto_d = planned.iter().find(|c| c.kind == CueKind::Hot && c.role == Role::Drop1).map(|c| c.start);
                let starts: Vec<(SectionKind, f64)> = a.sections.iter().map(|s| (s.kind, s.start)).collect();
                let nearest = |t: f64, f: &dyn Fn(SectionKind) -> bool| -> Option<i64> {
                    starts.iter().filter(|s| f(s.0)).map(|s| beats_between(&gb, t, s.1)).min_by_key(|d| d.abs())
                };
                let mut guard = acc.lock().unwrap();
                let g_ = &mut guard[vi];
                g_.nsec += a.sections.len();
                g_.ntr += 1;
                for c in planned.iter().filter(|c| c.kind == CueKind::Hot) {
                    let sl = c.slot.unwrap_or(0) as usize;
                    if let Some(&(_, s)) = hot.iter().find(|x| x.0 == sl as i64) {
                        let bar = 240.0 / g.bpm;
                        g_.pairs[sl] += 1;
                        g_.hit[sl] += ((s - c.start).abs() <= bar * 0.5 + 1e-6) as usize;
                        g_.hit2[sl] += ((s - c.start).abs() <= bar * 2.0 + 1e-6) as usize;
                    }
                }
                for &(num, t) in &hot {
                    let d = nearest(t, &|_| true);
                    g_.all_slots.add(d);
                    if (0..8).contains(&num) {
                        g_.slot[num as usize].add(d);
                    }
                }
                let Some(&(_, d)) = hot.iter().find(|c| c.0 == 3) else { continue };
                let e_drop = nearest(d, &|k| k == SectionKind::Drop);
                let e_any = nearest(d, &|_| true);
                let e_cue = auto_d.map(|c| beats_between(&gb, d, c));
                let e_cs = auto_d.and_then(|c| nearest(c, &|_| true));
                g_.drop_sec.add(e_drop);
                g_.any_sec.add(e_any);
                g_.cue.add(e_cue);
                g_.cue_vs_sec.add(e_cs);
                let on_down = downs.iter().any(|&x| (x - d).abs() < 0.05);
                let mut bp = None;
                let mut pp = None;
                if on_down && a.beats.len() > 8 {
                    let per = 60.0 / a.bpm;
                    let k = ((d - a.beat_offset) / per).round() as i64;
                    let rel = (a.downbeat_phase as i64 - k).rem_euclid(4) as usize;
                    g_.bar_phase[rel] += 1;
                    bp = Some(rel);
                    if rel == 0 {
                        let bar = (k - a.downbeat_phase as i64) / 4;
                        let r = (bar - a.phrase_phase as i64).rem_euclid(8) as usize;
                        g_.phrase_phase[r] += 1;
                        pp = Some(r);
                    }
                }
                g_.outs.push(json!({"title": tr["title"], "path": path, "bpm": g.bpm, "d": d, "auto_d": auto_d, "err_drop_section": e_drop, "err_any_section": e_any,
                    "err_cue": e_cue, "cue_vs_section": e_cs, "d1_kind": auto_d.and_then(|c| a.sections.iter().find(|s| (s.start - c).abs() < 0.05).map(|s| s.kind)), "has_drop": a.sections.iter().any(|s| s.kind == SectionKind::Drop), "bar_phase": bp, "phrase_phase": pp,
                    "sections": a.sections.iter().map(|s| json!([s.kind, s.start, s.bars])).collect::<Vec<_>>(), "boundaries": a.boundaries}));
                }
            });
        }
    });
    let accs = acc.into_inner().unwrap();
    if nv > 1 {
        for (v, a) in variants.iter().zip(accs.iter()) {
            let p = |h: &Hist, f: &dyn Fn(i64) -> bool| 100.0 * h.count(f) as f64 / h.n().max(1) as f64;
            let sl = |k: usize| format!("{:.1}/{:.1}", 100.0 * a.hit[k] as f64 / a.pairs[k].max(1) as f64, 100.0 * a.hit2[k] as f64 / a.pairs[k].max(1) as f64);
            println!(
                "{:<14} secD ex {:.1} ±4 {:.1} ≤1b {:.1} ≤2b {:.1} | dropsec ex {:.1} | all ex {:.1} −4 {:.1} +4 {:.1} ≤2b {:.1} | cue=sec {:.1} | cues A {} B {} C {} D {} E {} G {} | sec/trk {:.1} | Dphr {}/{}",
                v.0,
                p(&a.any_sec, &|d| d == 0), p(&a.any_sec, &|d| d.abs() == 4), p(&a.any_sec, &|d| d.abs() <= 4), p(&a.any_sec, &|d| d.abs() <= 8),
                p(&a.drop_sec, &|d| d == 0),
                p(&a.all_slots, &|d| d == 0), p(&a.all_slots, &|d| d == -4), p(&a.all_slots, &|d| d == 4), p(&a.all_slots, &|d| d.abs() <= 8),
                p(&a.cue_vs_sec, &|d| d == 0),
                sl(0), sl(1), sl(2), sl(3), sl(4), sl(6),
                a.nsec as f64 / a.ntr.max(1) as f64,
                a.phrase_phase[0], a.phrase_phase.iter().sum::<usize>()
            );
        }
        return;
    }
    let acc = accs.into_iter().next().unwrap();
    println!("bar line: {}", if free { "guessed by the analysis" } else { "from the grid" });
    acc.drop_sec.print("nearest `drop` section start − user's hot cue D, beats");
    acc.any_sec.print("nearest section start (any kind) − user's hot cue D, beats");
    acc.cue.print("auto Drop 1 cue − user's hot cue D, beats");
    acc.cue_vs_sec.print("nearest section start − auto Drop 1 cue, beats (0 = they are the same moment)");
    acc.all_slots.print("nearest section start − every user hot cue (all slots), beats");
    for (k, h) in acc.slot.iter().enumerate() {
        if h.n() > 0 {
            let n = h.n() as f64;
            println!(
                "  slot {}: {:>4} cues  exact {:>5.1}%  ±1 bar {:>5.1}%  ±2 bars {:>5.1}%  exactly 1 bar off {:>5.1}%",
                (b'A' + k as u8) as char,
                h.n(),
                100.0 * h.count(|d| d == 0) as f64 / n,
                100.0 * h.count(|d| d.abs() <= 4) as f64 / n,
                100.0 * h.count(|d| d.abs() <= 8) as f64 / n,
                100.0 * h.count(|d| d.abs() == 4) as f64 / n
            );
        }
    }
    let bt: usize = acc.bar_phase.iter().sum();
    println!("analysis bar line vs the grid's (tracks with D on a grid downbeat, {bt}): same {} | +1 beat {} | +2 {} | +3 {}", acc.bar_phase[0], acc.bar_phase[1], acc.bar_phase[2], acc.bar_phase[3]);
    println!("user's D on the analysis' 8-bar phrase grid (bar mod 8, of those with the same bar line): {:?}", acc.phrase_phase);
    if let Some(p) = args.get(2) {
        std::fs::write(p, serde_json::to_string(&acc.outs).unwrap()).unwrap();
    }
}
