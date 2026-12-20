//! Score a section segmenter against the labelled anchor set (`eval/sections_truth/`) and run the
//! label-free self-checks. Spec, metrics and how to add an algorithm: `perform/SECTIONS_EVAL.md`.
//! Audio files are only decoded (read-only).
//!
//! ```text
//! cargo run --release -p summit_analysis --example section_eval -- --algo v3
//!   --algo NAME        v3 (sections v3 on the truth grid) | v3own (… on the stored analysed grid, wrong bar lines
//!                      and all) | v3free (no grid: bar line guessed, what a lighting show without a grid gets)
//!                      | dsp4 / dsp4own / dsp4free (the dsp4 segmenter, same three ways)
//!                      | bars16 (a boundary every 16 bars: the floor) | truth | json:DIR (DIR/<uid>.json)
//!                      | ml / ml2 (the structure model alone, 8 / 2 folds) | auto / auto2 / analysis / model (the fused
//!                      family: with the model's frames, with 2 folds, without, model-first) | autofree / analysisfree
//!   --frames DIR       cached model frames (DIR/<id>.mf, from `summit_ml`'s `sections_cache` example)
//!   --dump DIR         auto: write each track's fusion report to DIR/<id>.json
//!   --truth DIR        default: <crate>/eval/sections_truth
//!   --set NAME         a separate labelled set: <truth>/sets/NAME (e.g. `songheld`, the held-out song-genre set;
//!                      its groups are subgenres). The anchor set is never mixed with it.
//!   --out FILE.json    everything (per-track scores, checks, the predicted sections) as JSON
//!   --only A,B         uids or track ids
//!   --stability        also run the algorithm on perturbed audio (gain, EQ, trim one bar, 2 % faster)
//!   --versions         also compare versions of the same song (truth `version_group`)
//!   --agree NAME       also run a second algorithm and report where the two disagree
//!   --calibrate        how well each label-free check tells the truth from a corrupted truth, per genre group
//!   --threads N        default 4
//! ```

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use serde_json::{json, Value};
use summit_analysis::decode_file;
use summit_analysis::grid::{BeatGrid, TempoMarker};
use summit_analysis::section_eval::*;
use summit_analysis::sections;

/// What a segmenter is given.
struct AlgoInput<'a> {
    samples: &'a [f32],
    channels: usize,
    sample_rate: u32,
    /// the grid to segment on (bar lines the deck shows)
    grid: &'a BeatGrid,
    truth: &'a TruthTrack,
}

use sections::segment::Algo;

static FRAMES: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
static DUMP: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
static PARAMS: std::sync::OnceLock<sections::fuse::Params> = std::sync::OnceLock::new();

fn opts(algo: Algo) -> sections::segment::Options<'static> {
    sections::segment::Options { algo: Some(algo), ..Default::default() }
}

/// The cached structure-model frames of a track (`--frames DIR`: DIR/<id>.mf, DIR/<id>.f2.mf for two folds).
fn frames(x: &AlgoInput, two: bool) -> Option<summit_analysis::sections_ml::ModelFrames> {
    let p = FRAMES.get()?.join(format!("{}{}.mf", x.truth.id, if two { ".f2" } else { "" }));
    summit_analysis::sections_ml::ModelFrames::from_bytes(&std::fs::read(p).ok()?)
}

/// The grid's bar lines (downbeats) up to `dur` seconds.
fn grid_bars(g: &BeatGrid, dur: f64) -> Vec<f64> {
    g.beats(dur).iter().filter(|b| b.in_bar == 1).map(|b| b.time).collect()
}

/// ─── ADD YOUR SEGMENTER HERE ───
/// Return the sections of the track (any labels `LClass::of_label` knows, or set `lclass` yourself).
fn run_algo(name: &str, x: &AlgoInput) -> Result<Vec<PredSection>, String> {
    match name {
        // sections v3 the way the "structure" analyzer ran it before "auto" (on the grid)
        "v3" | "v3own" => Ok(from_analysis(&sections::analyse_for_grid_with(x.samples, x.channels, x.sample_rate, x.grid, &opts(Algo::V3)))),
        // no grid: BPM only, the analysis refines the phase and guesses the bar line (lighting without a grid)
        "v3free" => Ok(from_analysis(&sections::analyse_with(x.samples, x.channels, x.sample_rate, x.grid.bpm, 0.0, false, &opts(Algo::V3)))),
        // [secdsp] the dsp4 segmenter (src/segment/): on the grid, on the stored analysed grid, without a grid
        "dsp4" | "dsp4own" => Ok(from_analysis(&sections::analyse_for_grid_with(x.samples, x.channels, x.sample_rate, x.grid, &opts(Algo::Dsp4)))),
        "dsp4free" => Ok(from_analysis(&sections::analyse_with(x.samples, x.channels, x.sample_rate, x.grid.bpm, 0.0, false, &opts(Algo::Dsp4)))),
        // [secml] the structure model alone, decoded on the grid's bar lines (cached frames: `--frames DIR`, made
        // by `summit_ml`'s `sections_cache`); "ml2" = two folds
        "ml" | "ml2" => {
            let m = frames(x, name == "ml2").ok_or("no cached model frames (--frames DIR)")?;
            let mut a = sections::analyse_for_grid_with(x.samples, x.channels, x.sample_rate, x.grid, &opts(Algo::V3));
            let bars = grid_bars(x.grid, a.duration);
            summit_analysis::sections_ml::apply_on_bars(&mut a, &m, &Default::default(), &bars);
            Ok(from_analysis(&a))
        }
        // [fuse] "auto" (the default): with the model's frames, with two folds, without (= "analysis"), "model";
        // and without a grid
        "auto" | "auto2" | "analysis" | "model" | "autofree" | "analysisfree" => {
            let m = if name.starts_with("analysis") { None } else { frames(x, name == "auto2") };
            let algo = if name == "model" { Algo::Model } else if m.is_some() { Algo::Auto } else { Algo::Analysis };
            if name.ends_with("free") {
                let o = sections::segment::Options { algo: Some(algo), model: m.as_ref(), ..Default::default() };
                return Ok(from_analysis(&sections::analyse_with(x.samples, x.channels, x.sample_rate, x.grid.bpm, 0.0, false, &o)));
            }
            if let Some(p) = PARAMS.get() {
                sections::fuse::PARAMS.with(|c| c.set(Some(*p)));
            }
            let dur = x.samples.len() as f64 / x.channels as f64 / x.sample_rate as f64;
            let bars = grid_bars(x.grid, dur);
            let o = sections::segment::Options { algo: Some(algo), model: m.as_ref(), bars: Some(&bars), ..Default::default() };
            let a = sections::analyse_for_grid_with(x.samples, x.channels, x.sample_rate, x.grid, &o);
            if let Some(d) = DUMP.get() {
                // per bar, one digit per stem: 9 = at its usual level, one step per 3 dB under it
                let lanes = m.as_ref().map(|m| {
                    let st = summit_analysis::sections_ml::stem_bars(m, &bars, &Default::default());
                    let lane = |k: usize| st.levels.iter().map(|l| char::from(b'0' + (((l[k] - st.reference[k]) / 3.0 + 9.0).round().clamp(0.0, 9.0) as u8))).collect::<String>();
                    let top = (0..st.levels.len()).map(|b| st.level(b, b + 1)).fold(f32::MIN, f32::max);
                    let all: String = (0..st.levels.len()).map(|b| char::from(b'0' + (((st.level(b, b + 1) - top) / 2.0 + 9.0).round().clamp(0.0, 9.0) as u8))).collect();
                    json!({"bass": lane(0), "drums": lane(1), "other": lane(2), "vocals": lane(3), "level": all})
                });
                let _ = std::fs::write(d.join(format!("{}.json", x.truth.id)), serde_json::to_string_pretty(&json!({"id": x.truth.id, "title": x.truth.title, "group": x.truth.group, "fused": a.fused, "lanes": lanes, "sections": a.sections.iter().map(|s| json!({"start": s.start, "kind": s.kind.as_str(), "bars": s.bars, "why": s.reason})).collect::<Vec<_>>()})).unwrap());
            }
            Ok(from_analysis(&a))
        }
        "truth" => Ok(truth_as_pred(x.truth)),
        "bars16" => {
            let b = &x.truth.bars_ms;
            let dur = x.samples.len() as f64 / x.channels as f64 / x.sample_rate as f64 * 1000.0;
            let mut cuts: Vec<f64> = b.iter().step_by(16).copied().collect();
            if cuts.first().map(|&c| c > 1.0).unwrap_or(true) {
                cuts.insert(0, 0.0);
            }
            Ok((0..cuts.len()).map(|i| PredSection::new(cuts[i], cuts.get(i + 1).copied().unwrap_or(dur), "verse")).collect())
        }
        n if n.starts_with("json:") => {
            let p = Path::new(&n[5..]).join(format!("{}.json", x.truth.uid));
            let s = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            let v: Value = serde_json::from_str(&s).map_err(|e| e.to_string())?;
            let arr = v.get("sections").and_then(|a| a.as_array()).or_else(|| v.as_array()).ok_or("no sections array")?;
            Ok(arr
                .iter()
                .map(|s| {
                    let label = s["label"].as_str().or_else(|| s["kind"].as_str()).unwrap_or("other");
                    let mut p = PredSection::new(s["start_ms"].as_f64().unwrap_or(0.0), s["end_ms"].as_f64().unwrap_or(0.0), label);
                    if let Some(c) = s["lclass"].as_str().and_then(|c| serde_json::from_value::<LClass>(json!(c)).ok()) {
                        p.lclass = c;
                    }
                    p
                })
                .collect())
        }
        _ => Err(format!("unknown algorithm {name}")),
    }
}

fn truth_grid(t: &TruthTrack, own: bool, raw: &Value) -> BeatGrid {
    if own {
        if let (Some(bpm), Some(first)) = (raw["grid_analysed"]["bpm"].as_f64(), raw["grid_analysed"]["first_downbeat_ms"].as_f64()) {
            return BeatGrid::constant(bpm, first / 1000.0, 1);
        }
    }
    let mut g = BeatGrid::constant(t.grid.bpm, t.grid.first_downbeat_ms / 1000.0, 1);
    if t.grid.markers.len() > 1 {
        g.markers = t.grid.markers.iter().map(|&(ms, bpm, bib)| TempoMarker { time: ms / 1000.0, bpm, beat_in_bar: bib.clamp(1, 4), flags: 0 }).collect();
        g.normalize();
    }
    g
}

fn arg(args: &[String], key: &str) -> Option<String> {
    args.iter().position(|a| a == key).and_then(|i| args.get(i + 1).cloned())
}

fn mean(v: &[f64]) -> f64 {
    if v.is_empty() {
        f64::NAN
    } else {
        v.iter().sum::<f64>() / v.len() as f64
    }
}

fn pct(x: f64) -> String {
    if x.is_nan() {
        "  –".into()
    } else {
        format!("{:3.0}", x * 100.0)
    }
}

/// The truth with a known fault, for `--calibrate`.
fn corrupt(t: &TruthTrack, kind: &str) -> Vec<PredSection> {
    let mut p = truth_as_pred(t);
    let bar = |x: f64| 4.0 * beat_ms_at(&t.bars_ms, x, t.grid.bpm);
    match kind {
        // every boundary one bar late (the Tunes Since '89 fault)
        "late1bar" => {
            for i in 1..p.len() {
                let d = bar(p[i].start_ms);
                p[i].start_ms += d;
                p[i - 1].end_ms += d;
            }
        }
        // every build runs two bars into the peak after it (the Don't You Want Me fault)
        "build+2" => {
            for i in 1..p.len() {
                if p[i].lclass == LClass::Peak && p[i - 1].lclass == LClass::Build {
                    let d = 2.0 * bar(p[i].start_ms);
                    p[i].start_ms += d;
                    p[i - 1].end_ms += d;
                }
            }
        }
        // peaks and grooves swapped (a verse lit as a chorus and the reverse)
        "swap" => {
            for s in p.iter_mut() {
                s.lclass = match s.lclass {
                    LClass::Peak => LClass::Groove,
                    LClass::Groove => LClass::Peak,
                    c => c,
                };
            }
        }
        // half the boundaries missing (every second section merged into the one before)
        "merge" => {
            let mut out: Vec<PredSection> = Vec::new();
            for (i, s) in p.iter().enumerate() {
                if i % 2 == 1 {
                    if let Some(l) = out.last_mut() {
                        l.end_ms = s.end_ms;
                        continue;
                    }
                }
                out.push(s.clone());
            }
            p = out;
        }
        _ => {}
    }
    p
}

struct Loaded {
    truth: TruthTrack,
    raw: Value,
}

struct Done {
    idx: usize,
    pred: Vec<PredSection>,
    score: TrackScore,
    form: Check,
    energy: Check,
    repetition: Check,
    vocals: Check,
    vocal_source: &'static str,
    stability: Option<BTreeMap<String, Agreement>>,
    agree: Option<Agreement>,
    features: BarFeatures,
    calib: BTreeMap<String, [f64; 4]>, // variant → [form, energy, repetition, vocals]
    secs: f64,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let algo = arg(&args, "--algo").unwrap_or_else(|| "v3".into());
    let dir = arg(&args, "--truth").map(PathBuf::from).unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("eval/sections_truth"));
    let set = arg(&args, "--set");
    let dir = match &set {
        Some(n) => dir.join("sets").join(n),
        None => dir,
    };
    let set_name = set.map(|n| format!("set {n}")).unwrap_or_else(|| "labelled anchor set".into());
    let threads: usize = arg(&args, "--threads").and_then(|s| s.parse().ok()).unwrap_or(4);
    let only: Option<Vec<String>> = arg(&args, "--only").map(|s| s.split(',').map(|x| x.to_string()).collect());
    let (stab, vers, calibrate) = (args.iter().any(|a| a == "--stability"), args.iter().any(|a| a == "--versions"), args.iter().any(|a| a == "--calibrate"));
    let agree_with = arg(&args, "--agree");
    if let Some(f) = arg(&args, "--frames") {
        let _ = FRAMES.set(PathBuf::from(f));
    }
    if let Some(ps) = arg(&args, "--params") {
        // lab: "song=2.5,1,0.6;club=1,1,1;dsp=1,0.6;join=2;nodrums=0.2"
        let p = sections::fuse::Params::parse(&ps);
        let _ = PARAMS.set(p);
    }
    if let Some(d) = arg(&args, "--dump") {
        std::fs::create_dir_all(&d).expect("dump dir");
        let _ = DUMP.set(PathBuf::from(d));
    }

    // truth: every <uid>.json in the directory; a file in overrides/ (the review page's export) wins
    let mut tracks: Vec<Loaded> = Vec::new();
    let mut names: Vec<PathBuf> = std::fs::read_dir(&dir).expect("truth dir").filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().map(|e| e == "json").unwrap_or(false) && p.file_name().map(|n| n != "index.json").unwrap_or(false)).collect();
    names.sort();
    for p in names {
        let over = dir.join("overrides").join(p.file_name().unwrap());
        let src = if over.exists() { over } else { p };
        let s = std::fs::read_to_string(&src).expect("read truth");
        let raw: Value = serde_json::from_str(&s).expect("truth json");
        let truth: TruthTrack = match serde_json::from_value(raw.clone()) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("skip {}: {e}", src.display());
                continue;
            }
        };
        if let Some(o) = &only {
            if !o.iter().any(|x| *x == truth.uid || *x == truth.id.to_string()) {
                continue;
            }
        }
        tracks.push(Loaded { truth, raw });
    }
    eprintln!("{} labelled tracks, algorithm {algo}", tracks.len());

    let next = AtomicUsize::new(0);
    let done: Mutex<Vec<Done>> = Mutex::new(Vec::new());
    std::thread::scope(|sc| {
        for _ in 0..threads.max(1) {
            sc.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                if i >= tracks.len() {
                    break;
                }
                let t = &tracks[i].truth;
                let t0 = std::time::Instant::now();
                let pcm = match decode_file(Path::new(&t.path), None) {
                    Ok(p) => p,
                    Err(e) => {
                        eprintln!("{} {}: decode {e:?}", t.id, t.title);
                        continue;
                    }
                };
                let ch = pcm.channels.max(1) as usize;
                let grid = truth_grid(t, algo.ends_with("own"), &tracks[i].raw);
                let input = AlgoInput { samples: &pcm.samples, channels: ch, sample_rate: pcm.sample_rate, grid: &grid, truth: t };
                let pred = match run_algo(&algo, &input) {
                    Ok(p) => p,
                    Err(e) => {
                        eprintln!("{} {}: {e}", t.id, t.title);
                        continue;
                    }
                };
                let f = bar_features(&pcm.samples, ch, pcm.sample_rate, &t.bars_ms);
                let (spans, vocal_source): (Vec<(f64, f64)>, &'static str) = if !t.vocal_spans_ms.is_empty() {
                    (t.vocal_spans_ms.clone(), "stem")
                } else {
                    let v = summit_analysis::vocals::detect_mix(summit_analysis::PcmView { sample_rate: pcm.sample_rate, channels: pcm.channels, samples: &pcm.samples }, false);
                    (v.spans.iter().filter(|s| s.confidence >= 0.5).map(|s| (s.start_ms, s.end_ms)).collect(), "mix")
                };
                let checks = |p: &[PredSection]| (check_form(p, &t.bars_ms, t.grid.bpm), check_energy(p, &f), check_repetition(p, &f), check_vocals(p, &spans, &t.bars_ms, t.grid.bpm));
                let (form, energy, repetition, vocals) = checks(&pred);
                let beat = 60_000.0 / grid.bpm;
                let stability = stab.then(|| {
                    let mut m = BTreeMap::new();
                    for (name, k) in [("gain", Perturb::Gain), ("eq", Perturb::Eq), ("trim", Perturb::TrimBar), ("speed", Perturb::Speed)] {
                        let p = perturb(k, &pcm.samples, ch, pcm.sample_rate, grid.bpm, grid.first_downbeat * 1000.0);
                        // perturbed audio gets a constant grid (tempo-mapped tracks: their main tempo)
                        let g2 = if grid.markers.len() > 1 && matches!(k, Perturb::Gain | Perturb::Eq) { grid.clone() } else { BeatGrid::constant(p.bpm, p.first_downbeat_ms / 1000.0, 1) };
                        let inp = AlgoInput { samples: &p.samples, channels: ch, sample_rate: pcm.sample_rate, grid: &g2, truth: t };
                        if let Ok(q) = run_algo(&algo, &inp) {
                            m.insert(name.to_string(), agreement(&pred, &map_times(&q, p.scale, p.shift_ms), beat));
                        }
                    }
                    m
                });
                let agree = agree_with.as_ref().and_then(|other| run_algo(other, &input).ok()).map(|q| agreement(&pred, &q, beat));
                let mut calib = BTreeMap::new();
                if calibrate {
                    for v in ["truth", "late1bar", "build+2", "swap", "merge"] {
                        let p = if v == "truth" { truth_as_pred(t) } else { corrupt(t, v) };
                        let c = checks(&p);
                        calib.insert(v.to_string(), [c.0.score, c.1.score, c.2.score, c.3.score]);
                    }
                }
                let score = score_track(t, &pred);
                done.lock().unwrap().push(Done { idx: i, pred, score, form, energy, repetition, vocals, vocal_source, stability, agree, features: f, calib, secs: t0.elapsed().as_secs_f64() });
            });
        }
    });
    let mut done = done.into_inner().unwrap();
    done.sort_by_key(|d| d.idx);

    // ── per track, worst first ──
    let mut order: Vec<usize> = (0..done.len()).collect();
    order.sort_by(|&a, &b| done[b].score.cost_per_min.total_cmp(&done[a].score.cost_per_min));
    println!("\n# {algo}: per track, worst lighting cost first");
    println!("{:>5} {:<7} {:<34} {:>5} {:>4} {:>4} {:>4} {:>5} {:>6} {:>5} {:>5} {:>6} {:>6} {:>6} {:>5} {:>5}", "id", "group", "title", "cost", "±1bt", "±½b", "±1b", "peak1", "off bt", "acc3", "wrong", "bld>pk", "pk>low", "pk miss", "over", "under");
    for &k in &order {
        let (d, t) = (&done[k], &tracks[done[k].idx].truth);
        let s = &d.score;
        let title: String = t.title.chars().take(34).collect();
        println!(
            "{:>5} {:<7} {:<34} {:>5.1} {} {} {} {:>5} {:>+6.1} {:>5} {:>4.0}s {:>5.1}s {:>5.1}s {:>5.1}s {:>5} {:>5}",
            t.id, t.group, title, s.cost_per_min, pct(s.hit_1beat.f1), pct(s.hit_half_bar.f1), pct(s.hit_1bar.f1), pct(s.peak_hit_1beat), s.mean_offset_beats, pct(s.acc3), s.wrong_s, s.build_in_peak_s, s.peak_in_low_s + s.peak_in_build_s, s.peak_missed_s, pct(s.over_seg), pct(s.under_seg)
        );
    }

    // ── aggregates per group ──
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (k, d) in done.iter().enumerate() {
        groups.entry(tracks[d.idx].truth.group.clone()).or_default().push(k);
        groups.entry("ALL".into()).or_default().push(k);
    }
    println!("\n# {algo}: {set_name}, per genre group (means over tracks; F1 / recall in %)");
    println!("{:<8} {:>3} {:>6} {:>6} {:>6} {:>7} {:>7} {:>7} {:>6} {:>6} {:>6} {:>6} {:>6} {:>7} {:>7} {:>7} {:>6} {:>6} {:>5}", "group", "n", "F±1bt", "F±½b", "F±1b", "R±1bt", "P±1bt", "peak±1bt", "pk±1b", "off bt", "acc4", "acc3", "cost/m", "bld>pk s", "pk>low s", "pkmiss s", "over", "under", "ratio");
    let mut agg_json = serde_json::Map::new();
    for (g, ks) in &groups {
        let m = |f: &dyn Fn(&TrackScore) -> f64| mean(&ks.iter().map(|&k| f(&done[k].score)).collect::<Vec<_>>());
        let offs: Vec<f64> = ks.iter().flat_map(|&k| done[k].score.offsets_beats.clone()).collect();
        let sum = |f: &dyn Fn(&TrackScore) -> f64| ks.iter().map(|&k| f(&done[k].score)).sum::<f64>();
        println!(
            "{:<8} {:>3} {:>6} {:>6} {:>6} {:>7} {:>7} {:>8} {:>6} {:>+6.2} {:>6} {:>6} {:>6.2} {:>8.1} {:>8.1} {:>8.1} {:>6} {:>6} {:>5.2}",
            g, ks.len(), pct(m(&|s| s.hit_1beat.f1)), pct(m(&|s| s.hit_half_bar.f1)), pct(m(&|s| s.hit_1bar.f1)), pct(m(&|s| s.hit_1beat.recall)), pct(m(&|s| s.hit_1beat.precision)), pct(m(&|s| s.peak_hit_1beat)), pct(m(&|s| s.peak_hit_1bar)), mean(&offs),
            pct(m(&|s| s.acc4)), pct(m(&|s| s.acc3)), m(&|s| s.cost_per_min), sum(&|s| s.build_in_peak_s), sum(&|s| s.peak_in_low_s + s.peak_in_build_s), sum(&|s| s.peak_missed_s), pct(m(&|s| s.over_seg)), pct(m(&|s| s.under_seg)), m(&|s| s.seg_ratio)
        );
        agg_json.insert(
            g.clone(),
            json!({"n": ks.len(), "f1_1beat": m(&|s| s.hit_1beat.f1), "f1_half_bar": m(&|s| s.hit_half_bar.f1), "f1_1bar": m(&|s| s.hit_1bar.f1), "recall_1beat": m(&|s| s.hit_1beat.recall), "precision_1beat": m(&|s| s.hit_1beat.precision),
                "peak_hit_1beat": m(&|s| s.peak_hit_1beat), "peak_hit_1bar": m(&|s| s.peak_hit_1bar), "mean_offset_beats": mean(&offs), "acc4": m(&|s| s.acc4), "acc3": m(&|s| s.acc3), "cost_per_min": m(&|s| s.cost_per_min),
                "build_in_peak_s": sum(&|s| s.build_in_peak_s), "peak_in_low_or_build_s": sum(&|s| s.peak_in_low_s + s.peak_in_build_s), "peak_missed_s": sum(&|s| s.peak_missed_s), "over_seg": m(&|s| s.over_seg), "under_seg": m(&|s| s.under_seg), "seg_ratio": m(&|s| s.seg_ratio)}),
        );
    }
    // ── the drop-like entries the lights must hit ──
    println!("\n# {algo}: {set_name}, the entries the lights must hit (chorus / drop entries; counts pooled over the group's tracks)");
    println!("# 'lit' = a predicted peak STARTS there (after a non-peak); 'bound' = any predicted boundary there. Peak recall / precision per frame, pooled.");
    println!("{:<8} {:>3} {:>7} {:>9} {:>8} {:>10} {:>9} {:>8} {:>8} {:>7}", "group", "n", "entries", "lit ±1bt", "lit ±1b", "bound ±1bt", "bound ±1b", "pk rec", "pk prec", "acc3");
    for (g, ks) in &groups {
        let cnt = |f: &dyn Fn(&TrackScore) -> usize| ks.iter().map(|&k| f(&done[k].score)).sum::<usize>();
        let sum = |f: &dyn Fn(&TrackScore) -> f64| ks.iter().map(|&k| f(&done[k].score)).sum::<f64>();
        let m = |f: &dyn Fn(&TrackScore) -> f64| mean(&ks.iter().map(|&k| f(&done[k].score)).collect::<Vec<_>>());
        let n = cnt(&|s| s.must_entries).max(1) as f64;
        let (tp, lp) = (sum(&|s| s.truth_peak_s), sum(&|s| s.lit_peak_s));
        let rec = if tp > 0.0 { sum(&|s| s.recall_peak * s.truth_peak_s) / tp } else { 1.0 };
        let prec = if lp > 0.0 { sum(&|s| s.precision_peak * s.lit_peak_s) / lp } else { 1.0 };
        println!(
            "{:<8} {:>3} {:>7} {:>9} {:>8} {:>10} {:>9} {:>8} {:>8} {:>7}",
            g, ks.len(), cnt(&|s| s.must_entries), pct(cnt(&|s| s.must_lit_1beat) as f64 / n), pct(cnt(&|s| s.must_lit_1bar) as f64 / n), pct(cnt(&|s| s.must_bound_1beat) as f64 / n), pct(cnt(&|s| s.must_bound_1bar) as f64 / n), pct(rec), pct(prec), pct(m(&|s| s.acc3))
        );
        if let Some(Value::Object(o)) = agg_json.get_mut(g) {
            o.insert("must".into(), json!({"entries": cnt(&|s| s.must_entries), "lit_1beat": cnt(&|s| s.must_lit_1beat), "lit_1bar": cnt(&|s| s.must_lit_1bar), "bound_1beat": cnt(&|s| s.must_bound_1beat), "bound_1bar": cnt(&|s| s.must_bound_1bar), "peak_recall": rec, "peak_precision": prec}));
        }
    }
    // signed offsets: where the misses are
    let all_off: Vec<f64> = done.iter().flat_map(|d| d.score.offsets_beats.clone()).collect();
    let peak_off: Vec<f64> = done.iter().flat_map(|d| d.score.peak_offsets_beats.clone()).collect();
    let hist = |v: &[f64]| {
        let mut h: BTreeMap<i64, usize> = BTreeMap::new();
        for &x in v {
            *h.entry(x.round() as i64).or_default() += 1;
        }
        h.iter().map(|(k, n)| format!("{k:+}:{n}")).collect::<Vec<_>>().join(" ")
    };
    println!("\nsigned offset, predicted − truth, beats (truth boundaries with a prediction within 2 bars): mean {:+.2}\n  all   {}\n  into a chorus/drop (mean {:+.2})  {}", mean(&all_off), hist(&all_off), mean(&peak_off), hist(&peak_off));

    // ── label-free checks ──
    println!("\n# {algo}: label-free checks, per genre group (mean score in %, 100 = nothing suspicious; n = tracks the check could judge)");
    println!("{:<8} {:>10} {:>10} {:>12} {:>10}{}{}", "group", "form", "energy", "repetition", "vocals", if stab { "   stab gain   eq  trim speed (F1 ±1 beat)" } else { "" }, if agree_with.is_some() { "   agree F±1bt F±1b class" } else { "" });
    let mut checks_json = serde_json::Map::new();
    for (g, ks) in &groups {
        let col = |f: &dyn Fn(&Done) -> &Check| {
            let v: Vec<f64> = ks.iter().filter(|&&k| f(&done[k]).n > 0).map(|&k| f(&done[k]).score).collect();
            (mean(&v), v.len())
        };
        let (fo, en, re, vo) = (col(&|d| &d.form), col(&|d| &d.energy), col(&|d| &d.repetition), col(&|d| &d.vocals));
        let mut line = format!("{:<8} {:>6} n{:<3} {:>6} n{:<3} {:>8} n{:<3} {:>6} n{:<3}", g, pct(fo.0), fo.1, pct(en.0), en.1, pct(re.0), re.1, pct(vo.0), vo.1);
        let mut st_json = json!({});
        if stab {
            line.push_str("       ");
            for name in ["gain", "eq", "trim", "speed"] {
                let v: Vec<f64> = ks.iter().filter_map(|&k| done[k].stability.as_ref().and_then(|m| m.get(name)).map(|a| a.f1_1beat)).collect();
                line.push_str(&format!(" {:>5}", pct(mean(&v))));
                st_json[name] = json!(mean(&v));
            }
        }
        if agree_with.is_some() {
            let v = |f: &dyn Fn(&Agreement) -> f64| mean(&ks.iter().filter_map(|&k| done[k].agree.as_ref().map(f)).collect::<Vec<_>>());
            line.push_str(&format!("          {:>5} {:>4} {:>5}", pct(v(&|a| a.f1_1beat)), pct(v(&|a| a.f1_1bar)), pct(v(&|a| a.same_class))));
        }
        println!("{line}");
        checks_json.insert(g.clone(), json!({"form": fo.0, "energy": en.0, "repetition": re.0, "vocals": vo.0, "stability": st_json}));
    }

    // ── versions of the same song ──
    let mut versions_json = Vec::new();
    if vers {
        println!("\n# {algo}: versions of the same song (label-free: the same music should get the same sections)");
        println!("{:<22} {:>5} {:>5} {:>8} {:>6} {:>9} {:>4} {:>7}   flags", "group", "A", "B", "matched", "sim", "bound.agr", "n", "class");
        let mut by: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (k, d) in done.iter().enumerate() {
            let vg = &tracks[d.idx].truth.version_group;
            if !vg.is_empty() {
                by.entry(vg.clone()).or_default().push(k);
            }
        }
        for (vg, ks) in &by {
            for a in 0..ks.len() {
                for b in (a + 1)..ks.len() {
                    let (da, db) = (&done[ks[a]], &done[ks[b]]);
                    let (ta, tb) = (&tracks[da.idx].truth, &tracks[db.idx].truth);
                    let v = check_versions(&da.pred, &da.features, &db.pred, &db.features, 0.55);
                    // the same check on the truth labels of both: how far this pair can be trusted
                    let vt = check_versions(&truth_as_pred(ta), &da.features, &truth_as_pred(tb), &db.features, 0.55);
                    println!("{:<22} {:>5} {:>5} {:>7}% {:>6.2} {:>8}% {:>4} {:>6}%   {}", vg, ta.id, tb.id, pct(v.coverage), v.confidence, pct(v.boundary_agree), v.n_boundaries, pct(v.class_agree), v.flags.first().cloned().unwrap_or_default());
                    println!("{:<22} {:>5} {:>5} {:>8} {:>6} {:>8}% {:>4} {:>6}%   (the truth labels of the two, through the same alignment)", "", "", "", "", "", pct(vt.boundary_agree), vt.n_boundaries, pct(vt.class_agree));
                    versions_json.push(json!({"group": vg, "a": ta.id, "b": tb.id, "check": v, "truth_check": vt}));
                }
            }
        }
    }

    // ── calibration of the label-free checks ──
    let mut calib_json = serde_json::Map::new();
    if calibrate {
        println!("\n# label-free checks, calibration: share of tracks (%) where the check scores the TRUTH above a corrupted truth");
        println!("# (ties count half; 50 = the check cannot see this fault in this genre group). Columns: form / energy / repetition / vocals");
        println!("{:<8} {:>3}   {:<19} {:<19} {:<19} {:<19}", "group", "n", "late1bar", "build+2", "swap", "merge");
        for (g, ks) in &groups {
            let mut line = format!("{:<8} {:>3}  ", g, ks.len());
            let mut gj = serde_json::Map::new();
            for v in ["late1bar", "build+2", "swap", "merge"] {
                let mut cell = Vec::new();
                for c in 0..4 {
                    let mut wins = Vec::new();
                    for &k in ks {
                        if let (Some(t), Some(x)) = (done[k].calib.get("truth"), done[k].calib.get(v)) {
                            // build+2 only says something where the track has a build → peak
                            if v == "build+2" && !tracks[done[k].idx].truth.sections.windows(2).any(|w| w[0].lclass == LClass::Build && w[1].lclass == LClass::Peak) {
                                continue;
                            }
                            wins.push(if t[c] > x[c] + 1e-9 { 1.0 } else if (t[c] - x[c]).abs() <= 1e-9 { 0.5 } else { 0.0 });
                        }
                    }
                    cell.push(mean(&wins));
                }
                line.push_str(&format!(" {} {} {} {}    ", pct(cell[0]), pct(cell[1]), pct(cell[2]), pct(cell[3])));
                gj.insert(v.into(), json!({"form": cell[0], "energy": cell[1], "repetition": cell[2], "vocals": cell[3]}));
            }
            println!("{line}");
            calib_json.insert(g.clone(), Value::Object(gj));
        }
    }

    // ── flags of the worst offenders ──
    println!("\n# {algo}: what the label-free checks flag on the 8 worst tracks");
    for &k in order.iter().take(8) {
        let (d, t) = (&done[k], &tracks[done[k].idx].truth);
        println!("{} {} — {}", t.id, t.artist, t.title);
        for (name, c) in [("form", &d.form), ("energy", &d.energy), ("repetition", &d.repetition), ("vocals", &d.vocals)] {
            for f in c.flags.iter().take(3) {
                println!("    {name}: {f}");
            }
        }
    }

    if let Some(out) = arg(&args, "--out") {
        let per: Vec<Value> = done
            .iter()
            .map(|d| {
                let t = &tracks[d.idx].truth;
                json!({"id": t.id, "uid": t.uid, "title": t.title, "artist": t.artist, "group": t.group, "score": d.score, "pred": d.pred,
                    "checks": {"form": d.form, "energy": d.energy, "repetition": d.repetition, "vocals": d.vocals, "vocal_source": d.vocal_source},
                    "stability": d.stability, "agree": d.agree, "seconds": d.secs})
            })
            .collect();
        let v = json!({"algo": algo, "groups": agg_json, "checks": checks_json, "versions": versions_json, "calibration": calib_json, "tracks": per});
        std::fs::write(&out, serde_json::to_string_pretty(&v).unwrap()).expect("write out");
        eprintln!("wrote {out}");
    }
}
