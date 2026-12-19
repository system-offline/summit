//! Sections from the structure model on the labelled anchor set, for the sectruth scorer
//! (`section_eval --algo json:DIR`) and for plots. Music files are only decoded.
//!
//!   cargo run --release -p summit_ml --example sections_ml -- predict CACHE OUT [--truth DIR] [--only A,B] [--base none]
//!       for every truth track with CACHE/<uid>/{spec.f32,act.f32} (made by `allin1_tool sep` + `act`): the DSP
//!       analysis on the truth grid, then the model pass (`summit_analysis::sections_ml`); writes
//!       OUT/<uid>.json: {sections: [{start_ms, end_ms, label, function, confidence, why}], report, v3: [...]}
//!   cargo run --release -p summit_ml --example sections_ml -- frames CACHE_TRACK_DIR BARS.json OUT.json
//!       decode one cached track on the given bar lines (seconds) without audio (stability / version checks)
//!   cargo run --release -p summit_ml --example sections_ml -- stability CACHE OUT.json --only ID,ID
//!       label-free: the same track at -6 dB, with a tilt EQ, with the first bar cut off and 2 % faster
//!       (separated and run through the model again), and with 1 and 2 folds instead of all; how many bar
//!       lines keep their section class and how many boundaries stay on the same bar line

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use summit_analysis::grid::{BeatGrid, TempoMarker};
use summit_analysis::section_eval::TruthTrack;
use summit_analysis::sections_ml::{self, ModelFrames, Params};
use summit_analysis::{decode_file, sections};
use summit_ml::allin1::{self, BANDS, N_LABELS, STEMS};

fn arg(args: &[String], key: &str) -> Option<String> {
    args.iter().position(|a| a == key).and_then(|i| args.get(i + 1).cloned())
}

fn read_f32(p: &Path) -> Vec<f32> {
    std::fs::read(p).unwrap_or_default().chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
}

/// The cached model output of a track as the decoder's input.
pub fn cached_frames(dir: &Path) -> Option<ModelFrames> {
    let act = read_f32(&dir.join("act.f32"));
    let spec = read_f32(&dir.join("spec.f32"));
    let t = act.len() / (3 + N_LABELS);
    if t == 0 || spec.len() != STEMS * t * BANDS {
        return None;
    }
    let mut m = ModelFrames { fps: allin1::FPS, model: "All-In-One (cached)".into(), stems_source: "cache".into(), ..Default::default() };
    m.stems_db = allin1::stem_levels_db(&spec, t);
    for f in 0..t {
        let row = &act[f * (3 + N_LABELS)..(f + 1) * (3 + N_LABELS)];
        m.boundary.push(row[2]);
        m.function.extend_from_slice(&row[3..]);
    }
    Some(m)
}

fn truth_grid(t: &TruthTrack) -> BeatGrid {
    let mut g = BeatGrid::constant(t.grid.bpm, t.grid.first_downbeat_ms / 1000.0, 1);
    if t.grid.markers.len() > 1 {
        g.markers = t.grid.markers.iter().map(|&(ms, bpm, bib)| TempoMarker { time: ms / 1000.0, bpm, beat_in_bar: bib.clamp(1, 4), flags: 0 }).collect();
        g.normalize();
    }
    g
}

fn sections_json(a: &sections::Analysis) -> Vec<Value> {
    a.sections.iter().map(|s| json!({"start_ms": s.start * 1000.0, "end_ms": s.end * 1000.0, "label": s.kind.as_str(), "why": s.reason, "bars": s.bars})).collect()
}

fn predict(args: &[String]) {
    let (cache, out) = (PathBuf::from(&args[1]), PathBuf::from(&args[2]));
    let truth = arg(args, "--truth").map(PathBuf::from).unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../analysis/eval/sections_truth"));
    let only: Option<Vec<String>> = arg(args, "--only").map(|s| s.split(',').map(|x| x.to_string()).collect());
    std::fs::create_dir_all(&out).expect("mkdir");
    let index: Vec<String> = serde_json::from_str(&std::fs::read_to_string(truth.join("index.json")).expect("index.json")).expect("index");
    for uid in index {
        let t: TruthTrack = serde_json::from_str(&std::fs::read_to_string(truth.join(format!("{uid}.json"))).expect("truth")).expect("truth json");
        if let Some(o) = &only {
            if !o.contains(&uid) && !o.contains(&t.id.to_string()) {
                continue;
            }
        }
        let Some(m) = cached_frames(&cache.join(&uid)) else {
            eprintln!("{uid} {}: no cached model output, skipped", t.title);
            continue;
        };
        let pcm = match decode_file(Path::new(&t.path), None) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("{uid}: decode: {e:?}");
                continue;
            }
        };
        let grid = truth_grid(&t);
        let mut a = sections::analyse_for_grid(&pcm.samples, pcm.channels as usize, pcm.sample_rate, &grid);
        let v3 = sections_json(&a);
        // decode on the truth's bar lines when the analysis ran on its own constant grid (tempo-mapped tracks)
        let downbeats: Vec<f64> = grid.beats(a.duration).iter().filter(|b| b.in_bar == 1).map(|b| b.time).collect();
        let rep = sections_ml::apply_on_bars(&mut a, &m, &Params::default(), &downbeats);
        let secs: Vec<Value> = a
            .sections
            .iter()
            .zip(rep.sections.iter())
            .map(|(s, r)| json!({"start_ms": s.start * 1000.0, "end_ms": s.end * 1000.0, "label": s.kind.as_str(), "function": r.function, "function_p": r.function_p, "confidence": r.confidence, "evidence": r.evidence, "why": r.why}))
            .collect();
        println!("{} {} — {}: {} sections, confidence {:.2}{}", t.id, t.artist, t.title, secs.len(), rep.confidence, if rep.drop1_note.is_empty() { String::new() } else { format!(" · {}", rep.drop1_note) });
        let doc = json!({"uid": uid, "id": t.id, "title": t.title, "sections": secs, "report": rep, "v3": v3, "bars": downbeats, "drop1": a.drop1});
        std::fs::write(out.join(format!("{uid}.json")), serde_json::to_string_pretty(&doc).unwrap()).expect("write");
    }
}

fn frames(args: &[String]) {
    let m = cached_frames(Path::new(&args[1])).expect("cached frames");
    let bars: Vec<f64> = serde_json::from_str(&std::fs::read_to_string(&args[2]).expect("bars")).expect("bars json");
    let dur = m.frames() as f64 / m.fps;
    let (secs, e) = sections_ml::decode(&m, &bars, dur, &Params::default());
    let out: Vec<Value> = secs
        .iter()
        .map(|s| {
            let st = if s.start_bar == 0 { 0.0 } else { bars[s.start_bar] };
            let en = if s.end_bar >= bars.len() { dur } else { bars[s.end_bar] };
            json!({"start_ms": st * 1000.0, "end_ms": en * 1000.0, "label": s.kind.as_str(), "function": s.function, "confidence": s.confidence, "start_bar": s.start_bar, "why": s.why})
        })
        .collect();
    std::fs::write(&args[3], serde_json::to_string_pretty(&json!({"sections": out, "evidence": e})).unwrap()).expect("write");
}

/// Section class per bar of `bars` (decoded on the bars mapped by `map`), and the boundary bars.
fn per_bar(m: &ModelFrames, bars: &[f64], map: &dyn Fn(f64) -> f64) -> (Vec<Option<&'static str>>, Vec<usize>) {
    // bars that exist in the changed audio
    let idx: Vec<usize> = (0..bars.len()).filter(|&i| map(bars[i]) >= -0.02).collect();
    let mapped: Vec<f64> = idx.iter().map(|&i| map(bars[i]).max(0.0)).collect();
    let dur = m.frames() as f64 / m.fps;
    let (secs, _) = sections_ml::decode(m, &mapped, dur, &Params::default());
    let mut out = vec![None; bars.len()];
    let mut bounds = vec![];
    for s in &secs {
        if s.start_bar > 0 && s.start_bar < idx.len() {
            bounds.push(idx[s.start_bar]);
        }
        for b in s.start_bar..s.end_bar.min(idx.len()) {
            out[idx[b]] = Some(s.kind.as_str());
        }
    }
    (out, bounds)
}

fn frames_of(spec: &[f32], n: usize, folds: &[usize]) -> ModelFrames {
    let act = allin1::run_spec_with(spec, n, folds, allin1::DEFAULT_PARALLEL).expect("model");
    ModelFrames { fps: allin1::FPS, boundary: act.section.clone(), function: act.function.clone(), stems_db: allin1::stem_levels_db(spec, n), ..Default::default() }
}

fn stability(args: &[String]) {
    use summit_analysis::section_eval::{perturb, Perturb};
    let cache = PathBuf::from(&args[1]);
    let truth = Path::new(env!("CARGO_MANIFEST_DIR")).join("../analysis/eval/sections_truth");
    let only: Vec<String> = arg(args, "--only").map(|s| s.split(',').map(|x| x.to_string()).collect()).unwrap_or_default();
    let index: Vec<String> = serde_json::from_str(&std::fs::read_to_string(truth.join("index.json")).expect("index.json")).expect("index");
    let weights = summit_ml::models::models_dir().join("stems").join("htdemucs.safetensors");
    let mut stems = perform_stems::native::Model::load(&weights).expect("stems model");
    let all = allin1::folds();
    let mut rows = vec![];
    for uid in index {
        let t: TruthTrack = serde_json::from_str(&std::fs::read_to_string(truth.join(format!("{uid}.json"))).expect("truth")).expect("truth json");
        if !only.contains(&t.id.to_string()) {
            continue;
        }
        let Some(base) = cached_frames(&cache.join(&uid)) else { continue };
        let bars: Vec<f64> = t.bars_ms.iter().map(|b| b / 1000.0).collect();
        let (base_cls, base_b) = per_bar(&base, &bars, &|x| x);
        let dec = perform_engine::track::decode_file(Path::new(&t.path)).expect("decode");
        let pcm = perform_engine::track::resample_stereo_parallel(&dec.samples, dec.sample_rate, perform_stems::MODEL_RATE).expect("resample");
        let mut score = |name: &str, m: &ModelFrames, map: &dyn Fn(f64) -> f64| {
            let (cls, b) = per_bar(m, &bars, map);
            let both: Vec<usize> = (0..bars.len()).filter(|&i| cls[i].is_some() && base_cls[i].is_some()).collect();
            let same = both.iter().filter(|&&i| cls[i] == base_cls[i]).count();
            let hit = base_b.iter().filter(|x| b.contains(x)).count();
            let (r, pr) = (hit as f64 / base_b.len().max(1) as f64, hit as f64 / b.len().max(1) as f64);
            let f = if r + pr > 0.0 { 2.0 * r * pr / (r + pr) } else { 0.0 };
            println!("{} {} [{}] {name}: class kept on {:.0}% of bars, boundaries F {:.0}% ({} of {} kept, {} now)", t.id, t.title, t.group, 100.0 * same as f64 / both.len().max(1) as f64, 100.0 * f, hit, base_b.len(), b.len());
            rows.push(json!({"id": t.id, "group": t.group, "title": t.title, "change": name, "class_kept": same as f64 / both.len().max(1) as f64, "boundary_f": f}));
        };
        for (name, kind) in [("gain -6 dB", Perturb::Gain), ("tilt EQ", Perturb::Eq), ("first bar cut", Perturb::TrimBar), ("2% faster", Perturb::Speed)] {
            let q = perturb(kind, &pcm, 2, perform_stems::MODEL_RATE, t.grid.bpm, t.grid.first_downbeat_ms);
            let frames = q.samples.len() / 2;
            let out = stems.separate(&q.samples, |_| {}, &std::sync::atomic::AtomicI32::new(0)).expect("separate");
            // htdemucs: drums, bass, other, vocals -> bass, drums, other, vocals; mono
            let monos: Vec<Vec<f32>> = [1usize, 0, 2, 3].iter().map(|&k| (0..frames).map(|i| 0.5 * (out[k * 2 * frames + i] + out[k * 2 * frames + frames + i])).collect()).collect();
            let (spec, n) = allin1::stem_spectrograms([&monos[0], &monos[1], &monos[2], &monos[3]]);
            let m = frames_of(&spec, n, &all);
            let (scale, shift) = (q.scale, q.shift_ms / 1000.0);
            score(name, &m, &move |x| (x - shift) / scale);
        }
        let spec = read_f32(&cache.join(&uid).join("spec.f32"));
        let n = spec.len() / (STEMS * BANDS);
        for k in [1usize, 2] {
            if all.len() > k {
                score(&format!("{k} fold{} of {}", if k == 1 { "" } else { "s" }, all.len()), &frames_of(&spec, n, &all[..k]), &|x| x);
            }
        }
    }
    std::fs::write(&args[2], serde_json::to_string_pretty(&rows).unwrap()).expect("write");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(|s| s.as_str()) {
        Some("predict") => predict(&args),
        Some("frames") => frames(&args),
        Some("stability") => stability(&args),
        _ => eprintln!("usage: sections_ml predict CACHE OUT [--truth DIR] [--only A,B] | frames CACHE_TRACK_DIR BARS.json OUT.json"),
    }
}
