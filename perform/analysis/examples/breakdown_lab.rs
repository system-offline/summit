//! Scores the song breakdown (perform/BREAKDOWN.md) against the labelled anchor tracks and their stems.
//! Music files are only decoded.
//!
//!   cargo run --release -p summit_analysis --example breakdown_lab -- FRAMES_DIR [--truth DIR] [--only ID,ID] [--show] [--mix]
//!
//! FRAMES_DIR/<id>.mf: cached structure-model frames (`summit_ml`'s `sections_cache`), which carry the stem
//! levels the bass and drum moments are judged against. `--mix`: sections without the model. `--show`: each
//! track's bars and moments.

use std::path::{Path, PathBuf};

use serde_json::Value;
use summit_analysis::breakdown::{breakdown, MomentKind};
use summit_analysis::sections::{self, segment, segment::Algo};
use summit_analysis::sections_ml::{ModelFrames, BASS, DRUMS};
use summit_analysis::{BeatGrid, GridSource, TempoMarker};

#[derive(Default)]
struct Pr {
    hit: usize,
    pred: usize,
    found: usize,
    truth: usize,
}

impl Pr {
    fn add(&mut self, pred: &[usize], truth: &[usize], tol: usize) {
        self.pred += pred.len();
        self.truth += truth.len();
        self.hit += pred.iter().filter(|p| truth.iter().any(|t| t.abs_diff(**p) <= tol)).count();
        self.found += truth.iter().filter(|t| pred.iter().any(|p| t.abs_diff(*p) <= tol)).count();
    }
    fn line(&self) -> String {
        format!("precision {:.0}% of {}, recall {:.0}% of {}", 100.0 * self.hit as f64 / self.pred.max(1) as f64, self.pred, 100.0 * self.found as f64 / self.truth.max(1) as f64, self.truth)
    }
}

/// Per bar, whether a stem plays, from its level: there within 12 dB of its loud bars, gone 20 dB under them.
fn stem_on(db: &[f32]) -> Vec<bool> {
    let mut s = db.to_vec();
    s.sort_by(f32::total_cmp);
    let top = s[(s.len() - 1) * 9 / 10];
    let mut cur = db[0] > top - 16.0;
    db.iter()
        .map(|&x| {
            cur = if x > top - 12.0 { true } else if x < top - 20.0 { false } else { cur };
            cur
        })
        .collect()
}

/// The bars where that changes, for at least two bars.
fn stem_edges(on: &[bool]) -> Vec<usize> {
    let mut on = on.to_vec();
    for i in 1..on.len().saturating_sub(1) {
        if on[i] != on[i - 1] && on[i] != on[i + 1] {
            on[i] = on[i - 1];
        }
    }
    (1..on.len()).filter(|&i| on[i] != on[i - 1]).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let val = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let has = |k: &str| args.iter().any(|a| a == k);
    let frames = PathBuf::from(&args[0]);
    let truth = val("--truth").map(PathBuf::from).unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("eval/sections_truth"));
    let only: Option<Vec<i64>> = val("--only").map(|s| s.split(',').filter_map(|x| x.parse().ok()).collect());
    let mut files: Vec<_> = std::fs::read_dir(&truth).expect("truth").flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    files.sort();
    let (mut bass, mut bass1, mut kick, mut stops, mut peaks) = (Pr::default(), Pr::default(), Pr::default(), Pr::default(), Pr::default());
    let (mut lean, mut lets_go, mut entries, mut us, mut n) = (0, 0, 0, 0.0, 0);
    let (mut real, mut chance) = ([(0usize, 0usize); 2], [(0usize, 0usize); 2]);
    let mut counts = std::collections::BTreeMap::<&str, usize>::new();
    for f in files {
        let Some(t) = std::fs::read(&f).ok().and_then(|d| serde_json::from_slice::<Value>(&d).ok()).filter(|t| t["bars_ms"].is_array()) else { continue };
        let id = t["id"].as_i64().unwrap_or(-1);
        if only.as_ref().is_some_and(|o| !o.contains(&id)) {
            continue;
        }
        let Some(m) = std::fs::read(frames.join(format!("{id}.mf"))).ok().and_then(|d| ModelFrames::from_bytes(&d)) else { continue };
        let pcm = summit_analysis::decode_file(Path::new(t["path"].as_str().unwrap()), None).expect("decode");
        let bars_s: Vec<f64> = t["bars_ms"].as_array().unwrap().iter().filter_map(|v| v.as_f64()).map(|v| v / 1000.0).collect();
        let bpm = t["grid"]["bpm"].as_f64().unwrap();
        let markers: Vec<TempoMarker> = match t["grid"]["markers"].as_array().filter(|m| !m.is_empty()) {
            Some(ms) => ms.iter().map(|m| TempoMarker { time: m[0].as_f64().unwrap() / 1000.0, bpm: m[1].as_f64().unwrap(), beat_in_bar: m[2].as_u64().unwrap_or(1) as u8, flags: 0 }).collect(),
            None => vec![TempoMarker { time: bars_s[0], bpm, beat_in_bar: 1, flags: 0 }],
        };
        let dynamic = markers.len() > 1;
        let grid = BeatGrid { bpm, markers, dynamic, first_downbeat: bars_s[0], beats_per_bar: 4, confidence: 1.0, source: GridSource::Analyzed, locked: false };
        let o = segment::Options { algo: Some(if has("--mix") { Algo::Analysis } else { Algo::Auto }), model: (!has("--mix")).then_some(&m), bars: Some(&bars_s), ..Default::default() };
        let a = sections::analyse_for_grid_with(&pcm.samples, pcm.channels as usize, pcm.sample_rate, &grid, &o);
        let t0 = std::time::Instant::now();
        let b = breakdown(&a);
        us += t0.elapsed().as_secs_f64() * 1e6;
        n += 1;
        for x in &b.moments {
            *counts.entry(x.kind.label()).or_default() += 1;
        }
        // the stems on the breakdown's own bars
        let level = |k: usize| -> Vec<f32> {
            b.bars
                .iter()
                .map(|r| {
                    let (x, y) = ((r.t * m.fps) as usize, ((r.t + 4.0 * 60.0 / b.bpm) * m.fps) as usize);
                    let v: Vec<f64> = (x..y.min(m.frames())).map(|f| 10f64.powf(m.stems_db[f * 4 + k] as f64 / 10.0)).collect();
                    (10.0 * (v.iter().sum::<f64>() / v.len().max(1) as f64 + 1e-9).log10()) as f32
                })
                .collect()
        };
        let pick = |ks: [MomentKind; 2]| -> Vec<usize> { b.moments.iter().filter(|x| ks.contains(&x.kind)).map(|x| x.bar).collect() };
        let edges = |k: usize| -> Vec<usize> { stem_edges(&stem_on(&level(k))) };
        // the low end = the bass stem or the drum stem
        let either: Vec<bool> = stem_on(&level(BASS)).iter().zip(stem_on(&level(DRUMS))).map(|(a, b)| *a || b).collect();
        let (pb, tb) = (pick([MomentKind::LowIn, MomentKind::LowOut]), stem_edges(&either));
        bass.add(&pb, &tb, 0);
        bass1.add(&pb, &tb, 1);
        kick.add(&pick([MomentKind::KickIn, MomentKind::KickOut]), &edges(DRUMS), 1);
        // does a stem's level really move there, the way the moment says (±1 bar, two bars against two)?
        let (lb, ld) = (level(BASS), level(DRUMS));
        let step = |v: &[f32], j: usize| -> f32 {
            let f = |a: usize, z: usize| v[a.min(v.len())..z.min(v.len())].iter().map(|x| x.max(-60.0)).sum::<f32>() / (z.min(v.len()) - a.min(v.len())).max(1) as f32;
            f(j, j + 2) - f(j.saturating_sub(2), j)
        };
        let moves = |j: usize, up: bool, kick: bool| {
            (j.max(2) - 1..=j + 1).any(|k| {
                let g = |v: &[f32]| if up { step(v, k) >= 6.0 } else { step(v, k) <= -6.0 };
                g(&ld) || (!kick && g(&lb))
            })
        };
        for x in &b.moments {
            let (up, k) = match x.kind {
                MomentKind::LowIn => (true, 0),
                MomentKind::LowOut => (false, 0),
                MomentKind::KickIn => (true, 1),
                MomentKind::KickOut => (false, 1),
                _ => continue,
            };
            real[k].0 += moves(x.bar, up, k == 1) as usize;
            real[k].1 += 1;
        }
        for j in 2..b.bars.len().saturating_sub(2) {
            for k in 0..2 {
                chance[k].0 += moves(j, true, k == 1) as usize + moves(j, false, k == 1) as usize;
                chance[k].1 += 2;
            }
        }
        let bar_of = |s: f64| b.bars.partition_point(|r| r.t < s - 0.5 * 60.0 / b.bpm);
        let ts: Vec<usize> = t["events"].as_array().into_iter().flatten().map(|e| bar_of(e["end_ms"].as_f64().unwrap() / 1000.0)).collect();
        let ps: Vec<usize> = b.moments.iter().filter(|x| matches!(x.kind, MomentKind::Stop | MomentKind::PullBack | MomentKind::Fill | MomentKind::LowIn)).map(|x| x.bar).collect();
        stops.add(&ps, &ts, 1);
        // the truth's peak entries: how the tension runs into them
        let secs = t["sections"].as_array().unwrap();
        let te: Vec<usize> = (1..secs.len()).filter(|&i| secs[i]["lclass"] == "peak" && secs[i - 1]["lclass"] != "peak").map(|i| bar_of(secs[i]["start_ms"].as_f64().unwrap() / 1000.0)).filter(|&j| j > 0 && j < b.bars.len()).collect();
        let pe: Vec<usize> = b.bars.iter().enumerate().filter(|(j, r)| *j > 0 && r.to_peak == Some(0)).map(|x| x.0).collect();
        peaks.add(&pe, &te, 0);
        for &j in &te {
            entries += 1;
            lean += (b.bars[j - 1].tension >= 0.5) as usize;
            lets_go += (b.bars[j].tension <= 0.2) as usize;
        }
        if has("--show") {
            println!("\n{id} {} ({:.1} BPM, {} bars)", t["title"].as_str().unwrap_or(""), b.bpm, b.bars.len());
            let strip = |g: &dyn Fn(usize) -> f32| -> String { (0..b.bars.len()).map(|j| b" .:-=+*#%@"[(g(j).clamp(0.0, 0.999) * 10.0) as usize] as char).collect() };
            println!("  sections {}", a.sections.iter().map(|s| format!("{}{}", bar_of(s.start), &s.kind.as_str()[..2])).collect::<Vec<_>>().join(" "));
            println!("  truth    {}", secs.iter().map(|s| format!("{}{}", bar_of(s["start_ms"].as_f64().unwrap() / 1000.0), &s["label"].as_str().unwrap()[..2])).collect::<Vec<_>>().join(" "));
            println!("  energy   {}", strip(&|j| b.bars[j].energy));
            println!("  low      {}", strip(&|j| b.bars[j].low));
            println!("  bassstem {}", { let l = level(BASS); let top = l.iter().cloned().fold(-90f32, f32::max); strip(&|j| 1.0 + (l[j] - top) / 40.0) });
            println!("  tension  {}", strip(&|j| b.bars[j].tension));
            println!("  moments  {}", b.moments.iter().map(|x| format!("{}:{}{}", x.bar, x.kind.label(), if x.end > x.t { format!("({:.1}b)", (x.end - x.t) * b.bpm / 60.0) } else { String::new() })).collect::<Vec<_>>().join(" "));
        }
    }
    println!("\n{n} tracks, {:.0} µs a track. moments a track: {}", us / n.max(1) as f64, counts.iter().map(|(k, v)| format!("{k} {:.1}", *v as f64 / n.max(1) as f64)).collect::<Vec<_>>().join(", "));
    println!("low end in / out against the bass and drum stems, same bar: {}", bass.line());
    println!("low end in / out against the bass and drum stems, ±1 bar:   {}", bass1.line());
    println!("kick in / out against the drum stem, ±1 bar:   {}", kick.line());
    let pc = |x: (usize, usize)| 100.0 * x.0 as f64 / x.1.max(1) as f64;
    println!("a stem really moves ≥ 6 dB that way within a bar: low end {:.0}% (any bar: {:.0}%), kick {:.0}% (any bar: {:.0}%)", pc(real[0]), pc(chance[0]), pc(real[1]), pc(chance[1]));
    println!("labelled stops and fills found (as any landing): recall {:.0}% of {}", 100.0 * stops.found as f64 / stops.truth.max(1) as f64, stops.truth);
    println!("peak entries on the labelled bar: {}", peaks.line());
    println!("labelled peak entries: tension ≥ 0.5 in the bar before {lean}/{entries}, ≤ 0.2 on the entry {lets_go}/{entries}");
}
