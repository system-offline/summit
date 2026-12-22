//! The Summit Beat Tracker as the beat-grid analyzer: the stored grid format on synthetic click
//! tracks (through `sbt_grid` and through the core's job queue with a stand-in coarse tracker),
//! the DSP fallback, versions and cancellation.
#![cfg(feature = "core")]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use summit_analysis::core_adapter::{self, sbt_grid, sbt_to_core, SbtSkip, GRID_WHY_BLOB};
use summit_analysis::sbt::{Coarse, CoarseTracker};
use summit_analysis::{PcmView, ANALYSIS_VERSION, BEATGRID_VERSION};
use summit_core::library::{self, pack_markers, unpack_markers, Beatgrid, MARKER_ANCHOR, MARKER_UNSURE};
use summit_core::Core;

const SR: u32 = 44100;

/// Kick-like hits (a decaying 60 Hz sine plus a 2 ms noise click) at the given times, mono.
fn clicks_at(times: &[f64], secs: f64) -> Vec<f32> {
    let sr = SR as f64;
    let n = (sr * secs) as usize;
    let mut x = vec![0f32; n];
    for (k, &t) in times.iter().enumerate() {
        let i0 = (t * sr).round() as usize;
        let amp = if k % 4 == 0 { 1.0 } else { 0.6 };
        for i in 0..(0.15 * sr) as usize {
            if i0 + i < n {
                let tt = i as f64 / sr;
                x[i0 + i] += amp * ((2.0 * std::f64::consts::PI * 60.0 * tt).sin() * (-tt / 0.01).exp()) as f32
                    + 0.3 * amp * (((i * 7919) % 101) as f32 / 50.0 - 1.0) * (-tt / 0.002).exp() as f32;
            }
        }
    }
    x
}

/// A stand-in for the neural tracker: the true beats jittered by up to ±15 ms, every 4th a downbeat.
struct Fake {
    times: Vec<f64>,
    calls: AtomicUsize,
}

impl Fake {
    fn new(times: &[f64]) -> Arc<Fake> {
        Arc::new(Fake { times: times.to_vec(), calls: AtomicUsize::new(0) })
    }
}

impl CoarseTracker for Fake {
    fn track(&self, mono: &[f32], sample_rate: u32) -> Result<Coarse, String> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        assert_eq!(sample_rate, SR);
        assert!(!mono.is_empty());
        let mut s = 12345u64;
        let beats: Vec<f64> = self
            .times
            .iter()
            .map(|&t| {
                s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                t + (((s >> 33) as f64 / (1u64 << 31) as f64) * 2.0 - 1.0) * 0.015
            })
            .collect();
        Ok(Coarse { downbeats: beats.iter().step_by(4).cloned().collect(), beats })
    }
}

struct Failing;

impl CoarseTracker for Failing {
    fn track(&self, _: &[f32], _: u32) -> Result<Coarse, String> {
        Err("model not loaded".into())
    }
}

fn mono_view(x: &[f32]) -> PcmView<'_> {
    PcmView { sample_rate: SR, channels: 1, samples: x }
}

fn constant_times(bpm: f64, offset: f64, secs: f64) -> Vec<f64> {
    let p = 60.0 / bpm;
    (0..).map(|k| offset + k as f64 * p).take_while(|&t| t < secs - 0.3).collect()
}

#[test]
fn constant_track_is_a_constant_row() {
    let times = constant_times(128.0, 0.25, 60.0);
    let x = clicks_at(&times, 60.0);
    let (g, r) = sbt_grid(mono_view(&x), Fake::new(&times).as_ref(), &|| false).unwrap();
    assert_eq!(r.klass, "machine_tight");
    assert!(g.markers.is_empty() && g.static_grid.is_none(), "{g:?}");
    assert!((g.bpm - 128.0).abs() < 0.001, "bpm {}", g.bpm);
    assert_eq!(g.beats_per_bar, 4);
    assert_eq!(g.confidence, Some(1.0));
    // the first downbeat is a hit that starts a bar (the fake tracker's downbeats: hits 0, 4, 8...)
    let k = (g.first_beat_ms / 1000.0 - 0.25) / (60.0 / 128.0);
    assert!((k - k.round()).abs() < 0.002 && (k.round() as i64) % 4 == 0, "first beat {} ms", g.first_beat_ms);
    assert!((g.first_beat_ms - r.downbeats[0] * 1000.0).abs() < 1e-9);
    assert!(r.coarse_fix.is_some());
}

#[test]
fn tempo_step_is_two_anchored_markers_and_a_static_grid() {
    let (p1, p2) = (60.0 / 120.0, 60.0 / 132.0);
    let mut times: Vec<f64> = (0..64).map(|k| 0.5 + k as f64 * p1).collect();
    let t1 = 0.5 + 64.0 * p1;
    times.extend((0..64).map(|k| t1 + k as f64 * p2));
    let secs = times[times.len() - 1] + 1.0;
    let x = clicks_at(&times, secs);
    let (g, r) = sbt_grid(mono_view(&x), Fake::new(&times).as_ref(), &|| false).unwrap();
    assert_eq!(r.klass, "machine_tight");
    assert_eq!(g.markers.len(), 2, "{:?}", g.markers);
    assert!(g.markers.iter().all(|m| m.flags == MARKER_ANCHOR));
    assert!((g.markers[0].bpm - 120.0).abs() < 0.01 && (g.markers[1].bpm - 132.0).abs() < 0.01, "{:?}", g.markers);
    assert!((g.markers[1].position_ms - t1 * 1000.0).abs() < 2.0, "step at {} ms", g.markers[1].position_ms);
    assert_eq!(g.markers[0].position_ms, r.beats[0] * 1000.0);
    assert_eq!(g.bpm, r.bpm);
    assert_eq!(g.first_beat_ms, r.downbeats[0] * 1000.0);
    // the static grid: one of the two tempos, from a lattice beat that is a downbeat near the first one
    let s = g.static_grid.expect("static grid");
    assert!((s.bpm - 120.0).abs() < 0.01 || (s.bpm - 132.0).abs() < 0.01, "static bpm {}", s.bpm);
    assert_eq!(s.bpm, r.static_grid.bpm);
    let p = 60000.0 / s.bpm;
    let k = (s.first_beat_ms - r.static_grid.anchor * 1000.0) / p;
    assert!((k - k.round()).abs() < 1e-6, "static first beat off the lattice: {k}");
    // (the nearest lattice downbeat is within two beats, or one bar later when that one is before 0)
    assert!(s.first_beat_ms >= 0.0 && (s.first_beat_ms - g.first_beat_ms).abs() <= 4.0 * p + 1e-6, "{s:?} vs first beat {}", g.first_beat_ms);
    // about half of the beats are on it
    let c = s.confidence.unwrap();
    assert!(c > 0.3 && c < 0.7, "static confidence {c}");
    assert_eq!(unpack_markers(&pack_markers(&g.markers)), g.markers);
}

/// A played track: the tempo wanders between about 116 and 124 BPM, hits scatter by ±2 ms, and
/// 16 beats in the middle have no hits at all.
fn drifting() -> (Vec<f64>, Vec<f32>, f64, (f64, f64)) {
    let mut times = vec![0.5];
    let mut s = 99u64;
    for k in 0..199 {
        let bpm = 120.0 + 4.0 * (k as f64 / 23.0).sin();
        times.push(times[k] + 60.0 / bpm);
    }
    let hits: Vec<f64> = times
        .iter()
        .enumerate()
        .filter(|(k, _)| !(100..116).contains(k))
        .map(|(_, &t)| {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            t + (((s >> 33) as f64 / (1u64 << 31) as f64) * 2.0 - 1.0) * 0.002
        })
        .collect();
    let secs = times[times.len() - 1] + 1.0;
    let gap = (times[99], times[116]);
    (times, clicks_at(&hits, secs), secs, gap)
}

#[test]
fn drifting_track_is_one_marker_per_beat_with_unsure_spans() {
    let (times, x, _secs, gap) = drifting();
    let (g, r) = sbt_grid(mono_view(&x), Fake::new(&times).as_ref(), &|| false).unwrap();
    assert_ne!(r.klass, "machine_tight", "tight coverage {}", r.tight_coverage);
    let n = r.beats.len();
    assert_eq!(g.markers.len(), n);
    for i in 0..n {
        let m = &g.markers[i];
        assert_eq!(m.position_ms, r.beats[i] * 1000.0);
        assert_eq!(m.beat_in_bar as i64, r.beat_in_bar[i]);
        if i + 1 < n {
            let want = 60.0 / (r.beats[i + 1] - r.beats[i]);
            assert!((m.bpm as f64 - want).abs() < 1e-4 * want, "marker {i}: {} vs {want}", m.bpm);
        }
    }
    assert_eq!(g.markers[n - 1].bpm, g.markers[n - 2].bpm);
    // unsure: only where the tracker saw no clear hits (its bridged / sparse sections), and all
    // of the hitless stretch
    let flagged: Vec<usize> = (0..n).filter(|&i| g.markers[i].flags & MARKER_UNSURE != 0).collect();
    assert!(!flagged.is_empty());
    for &i in &flagged {
        let t = r.beats[i];
        assert!(r.beat_conf[i] < 0.9, "beat {i} has a hit");
        assert!(
            r.confidence_sections.iter().any(|s| (s.kind == "bridged" || s.kind == "sparse") && s.t0 <= t && t <= s.t1),
            "unsure marker at {t} s outside the bridged/sparse sections {:?}",
            r.confidence_sections
        );
    }
    for i in 0..n {
        let t = r.beats[i];
        if t > gap.0 + 0.25 && t < gap.1 - 0.25 {
            assert!(g.markers[i].flags & MARKER_UNSURE != 0, "beat at {t} s in the hitless stretch is not flagged");
        }
        if r.beat_conf[i] < 0.5 {
            assert!(g.markers[i].flags & MARKER_UNSURE != 0);
        }
        if t < gap.0 - 2.0 || t > gap.1 + 2.0 {
            assert!(r.beat_conf[i] < 0.9 || g.markers[i].flags & MARKER_UNSURE == 0, "beat with a hit at {t} s is flagged");
        }
    }
    assert_eq!(g.bpm, r.bpm);
    assert_eq!(g.first_beat_ms, r.downbeats[0] * 1000.0);
    let c = g.confidence.unwrap();
    assert!(c > 0.5 && c < 1.0, "confidence {c}");
    let s = g.static_grid.expect("static grid");
    assert!((s.bpm - 120.0).abs() < 3.0, "static bpm {}", s.bpm);
    assert!(s.confidence.unwrap() < 0.9);
    // the stored form
    let back = unpack_markers(&pack_markers(&g.markers));
    assert_eq!(back, g.markers);
    // and this crate's grid expands the row to the same beats
    let grid = core_adapter::from_core(&Beatgrid { source: "analyzed".into(), ..g.clone() }, false);
    let beats = grid.beats(r.duration);
    let worst = r.beats.iter().map(|&t| beats.iter().map(|b| (b.time - t).abs()).fold(f64::INFINITY, f64::min)).fold(0.0, f64::max);
    assert!(worst < 1.5e-3, "a tracker beat is {worst} s from the expanded grid");
}

#[test]
fn too_few_beats_and_errors_fall_back_and_cancel_is_prompt() {
    let times = constant_times(128.0, 0.25, 20.0);
    let x = clicks_at(&times, 20.0);
    // tracker error
    assert_eq!(sbt_grid(mono_view(&x), &Failing, &|| false).unwrap_err(), SbtSkip::Fallback("coarse tracker: model not loaded".into()));
    // fewer than 8 beats
    let few = Fake::new(&times[..5]);
    match sbt_grid(mono_view(&x), few.as_ref(), &|| false) {
        Err(SbtSkip::Fallback(why)) => assert!(why.starts_with("sbt: 0 beats"), "{why}"),
        other => panic!("{:?}", other.map(|(g, _)| g)),
    }
    // cancelled before the tracker runs: it is never called
    let fake = Fake::new(&times);
    assert_eq!(sbt_grid(mono_view(&x), fake.as_ref(), &|| true).unwrap_err(), SbtSkip::Cancelled);
    assert_eq!(fake.calls.load(Ordering::Relaxed), 0);
    // cancelled while the tracker runs: no fine stage, no grid
    let polls = AtomicUsize::new(0);
    let t0 = std::time::Instant::now();
    let r = sbt_grid(mono_view(&x), fake.as_ref(), &|| polls.fetch_add(1, Ordering::Relaxed) >= 1);
    assert_eq!(r.unwrap_err(), SbtSkip::Cancelled);
    assert_eq!((fake.calls.load(Ordering::Relaxed), polls.load(Ordering::Relaxed)), (1, 2));
    assert!(t0.elapsed().as_secs_f64() < 1.0);
    // an unusable result maps to nothing
    assert!(sbt_to_core(&Default::default()).is_none());
}

/// A tracker like the neural one: it works in chunks, asks before each whether to go on, and ends with an error
/// when called off.
struct Chunked {
    chunks: AtomicUsize,
}

impl CoarseTracker for Chunked {
    fn track(&self, mono: &[f32], sample_rate: u32) -> Result<Coarse, String> {
        self.track_until(mono, sample_rate, &|| false)
    }
    fn track_until(&self, _: &[f32], _: u32, cancelled: &dyn Fn() -> bool) -> Result<Coarse, String> {
        for _ in 0..12 {
            if cancelled() {
                return Err("cancelled".into());
            }
            self.chunks.fetch_add(1, Ordering::Relaxed);
        }
        Ok(Coarse::default())
    }
}

/// A deck starts playing while the neural tracker runs: it stops at the next chunk instead of finishing the
/// track beside the audio, and being called off is a cancellation, not a reason to run the DSP tracker instead.
#[test]
fn a_running_tracker_is_called_off_at_its_next_chunk() {
    let x = clicks_at(&constant_times(128.0, 0.25, 20.0), 20.0);
    let t = Chunked { chunks: AtomicUsize::new(0) };
    let r = sbt_grid(mono_view(&x), &t, &|| t.chunks.load(Ordering::Relaxed) >= 3);
    assert_eq!(r.unwrap_err(), SbtSkip::Cancelled);
    assert_eq!(t.chunks.load(Ordering::Relaxed), 3);
}

// ------------------------------------------------------------------ through the job queue

fn write_wav(path: &std::path::Path, mono: &[f32]) {
    let n = mono.len() as u32 * 2; // interleaved stereo samples
    let mut b = Vec::with_capacity(44 + n as usize * 2);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + n * 2).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&SR.to_le_bytes());
    b.extend_from_slice(&(SR * 4).to_le_bytes());
    b.extend_from_slice(&4u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(n * 2).to_le_bytes());
    for s in mono {
        let v = ((s.clamp(-1.0, 1.0) * 30000.0) as i16).to_le_bytes();
        b.extend_from_slice(&v);
        b.extend_from_slice(&v);
    }
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b).unwrap();
}

/// A library with one track: a 128 BPM click track of 64 s (the scanner skips files under a minute).
fn setup() -> (tempfile::TempDir, Core, i64, Vec<f64>) {
    let dir = tempfile::tempdir().unwrap();
    let times = constant_times(128.0, 0.25, 64.0);
    write_wav(&dir.path().join("m/Synth/Clicks.wav"), &clicks_at(&times, 64.0));
    let core = Core::open(dir.path().join("core.db")).unwrap();
    let f = core.db.write(|c| library::add_watch_folder(c, dir.path().join("m").to_str().unwrap())).unwrap();
    core.scanner.scan_folder(f).unwrap();
    (dir, core, 1, times)
}

fn analyzed(core: &Core, t: i64) -> Beatgrid {
    core.db.read(|c| library::grids(c, t)).unwrap().into_iter().find(|g| g.source == "analyzed").expect("analyzed grid")
}

fn why(core: &Core, t: i64) -> serde_json::Value {
    let data: Vec<u8> = core
        .db
        .read(|c| Ok(c.query_row("SELECT data FROM analysis_blobs WHERE track_id = ? AND kind = ?", (t, GRID_WHY_BLOB), |r| r.get(0))?))
        .expect("why blob");
    serde_json::from_slice(&data).unwrap()
}

fn grids_only() -> Vec<String> {
    vec!["beatgrid".to_string()]
}

#[test]
fn queue_stores_the_sbt_grid_and_requeues_old_grids() {
    let (_d, core, t, times) = setup();
    // today's analyzers: a DSP grid at the old version
    core_adapter::register_all(&core.analysis, Default::default());
    core.analysis.enqueue(&[], &grids_only(), 0, false).unwrap();
    core.analysis.run_until_empty().unwrap();
    let old = analyzed(&core, t);
    assert_eq!(old.analyzer_version, Some(ANALYSIS_VERSION as i64));
    assert!((old.bpm - 128.0).abs() < 0.1);
    assert_eq!(core.analysis.enqueue(&[], &grids_only(), 0, false).unwrap(), 0, "nothing is outdated");

    // with a coarse tracker the grid analyzer is newer: the old grid is re-queued (and only the grid)
    let fake = Fake::new(&times);
    core_adapter::register_all_with_coarse(&core.analysis, Default::default(), fake.clone());
    assert_eq!(core.analysis.enqueue(&[], &["beatgrid".to_string(), "key".to_string()], 0, false).unwrap(), 2, "grid re-queued, key new");
    core.db.write(|c| Ok(c.execute("DELETE FROM analysis_state WHERE kind = 'key'", [])?)).unwrap();
    core.analysis.run_until_empty().unwrap();
    assert_eq!(fake.calls.load(Ordering::Relaxed), 1);
    let g = analyzed(&core, t);
    assert_eq!(g.analyzer_version, Some(BEATGRID_VERSION as i64));
    assert!(g.is_active);
    assert!(g.markers.is_empty() && g.static_grid.is_none(), "{g:?}");
    assert!((g.bpm - 128.0).abs() < 0.002, "bpm {}", g.bpm);
    // sample-precise: on a hit that starts a bar (16-bit WAV, so allow a fraction of a ms)
    let k = (g.first_beat_ms / 1000.0 - 0.25) / (60.0 / 128.0);
    assert!((k - k.round()).abs() * (60000.0 / 128.0) < 0.5 && (k.round() as i64) % 4 == 0, "first beat {} ms", g.first_beat_ms);
    let w = why(&core, t);
    assert_eq!((w["path"].as_str(), w["klass"].as_str()), (Some("sbt"), Some("machine_tight")), "{w}");
    assert!(w["bar"]["doubtful"].is_boolean(), "how sure the bar line is, is stored: {w}");
    assert_eq!(core.analysis.enqueue(&[], &grids_only(), 0, false).unwrap(), 0, "done at the new version");
}

#[test]
fn queue_falls_back_to_the_dsp_grid_when_the_tracker_fails() {
    let (_d, core, t, _times) = setup();
    core_adapter::register_all_with_coarse(&core.analysis, Default::default(), Arc::new(Failing));
    core.analysis.enqueue(&[], &grids_only(), 0, false).unwrap();
    core.analysis.run_until_empty().unwrap();
    let g = analyzed(&core, t);
    assert!((g.bpm - 128.0).abs() < 0.1, "bpm {}", g.bpm);
    assert!(g.static_grid.is_none());
    assert_eq!(g.analyzer_version, Some(BEATGRID_VERSION as i64));
    let w = why(&core, t);
    assert_eq!(w["path"].as_str(), Some("dsp"));
    assert_eq!(w["fallback"].as_str(), Some("coarse tracker: model not loaded"));
    let failed: i64 = core.db.read(|c| Ok(c.query_row("SELECT COUNT(*) FROM analysis_state WHERE status = 'failed'", [], |r| r.get(0))?)).unwrap();
    assert_eq!(failed, 0);
}

#[test]
fn a_users_grid_still_wins() {
    let (_d, core, t, times) = setup();
    let user = Beatgrid { bpm: 100.0, first_beat_ms: 10.0, ..analyzed_stub() };
    core.db.write(|c| library::put_grid(c, t, "user", &user)).unwrap();
    core_adapter::register_all_with_coarse(&core.analysis, Default::default(), Fake::new(&times));
    core.analysis.enqueue(&[], &grids_only(), 0, false).unwrap();
    core.analysis.run_until_empty().unwrap();
    let gs = core.db.read(|c| library::grids(c, t)).unwrap();
    let active = gs.iter().find(|g| g.is_active).unwrap();
    assert_eq!((active.source.as_str(), active.bpm), ("user", 100.0));
    assert!(!analyzed(&core, t).is_active);
}

fn analyzed_stub() -> Beatgrid {
    serde_json::from_value(serde_json::json!({"bpm": 120.0, "first_beat_ms": 0.0})).unwrap()
}

// ------------------------------------------------------------------ real music (the parity fixtures)

struct FromFile(std::path::PathBuf);

impl CoarseTracker for FromFile {
    fn track(&self, _: &[f32], _: u32) -> Result<Coarse, String> {
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&self.0).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let f = |k: &str| v[k].as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).collect()).unwrap_or_default();
        Ok(Coarse { beats: f("beats"), downbeats: f("downbeats") })
    }
}

/// The analyzer's path (decode → mono → tracker → SBT → row) on the beat lab's parity fixtures,
/// against the Python prototype's results; prints what would be stored.
///
///   SBT_PARITY_DIR=perform/beatlab/algo/parity cargo test -p summit_analysis --features core --test sbt_grid -- --ignored --nocapture
#[test]
#[ignore = "needs SBT_PARITY_DIR (decoded fixtures, not in the repository)"]
fn parity_fixtures_map_to_rows() {
    let dir = std::path::PathBuf::from(std::env::var("SBT_PARITY_DIR").expect("SBT_PARITY_DIR"));
    let mut ids: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().to_str()?.strip_suffix(".rawcoarse.json").map(String::from))
        .collect();
    ids.sort();
    assert!(!ids.is_empty());
    println!("{:22} {:14} {:>5} {:>7} {:>6} {:>6} {:>8} {:>5} {:>9} {:>6} {:>9}", "id", "klass", "beats", "markers", "anchor", "unsure", "bpm", "conf", "staticbpm", "sconf", "max|d| ms");
    for id in ids {
        let pcm = summit_analysis::decode_file(&dir.join(format!("{id}.wav")), None).unwrap();
        let (g, r) = match sbt_grid(pcm.view(), &FromFile(dir.join(format!("{id}.rawcoarse.json"))), &|| false) {
            Ok(v) => v,
            Err(e) => panic!("{id}: {e:?}"),
        };
        let py: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join(format!("{id}.py.json"))).unwrap()).unwrap();
        let pb: Vec<f64> = py["beats"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
        assert_eq!(r.klass, py["klass"].as_str().unwrap(), "{id}");
        assert_eq!(r.beats.len(), pb.len(), "{id}");
        let d = r.beats.iter().zip(&pb).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max) * 1000.0;
        assert!(d < 0.1, "{id}: {d} ms");
        let count = |f: u8| g.markers.iter().filter(|m| m.flags & f != 0).count();
        let constant = g.markers.is_empty();
        assert_eq!(constant, g.static_grid.is_none(), "{id}");
        assert!(constant || g.markers.len() == r.markers.len() || g.markers.len() == r.beats.len(), "{id}");
        assert_eq!(unpack_markers(&pack_markers(&g.markers)), g.markers);
        assert!(g.markers.iter().all(|m| m.bpm.is_finite() && m.bpm > 20.0 && m.bpm < 500.0 && m.beat_in_bar >= 1), "{id}");
        // unsure markers: exactly the beats in the tracker's bridged / sparse sections, give or take
        // the short runs those sections absorb
        if g.markers.len() == r.beats.len() {
            for (i, m) in g.markers.iter().enumerate() {
                let t = r.beats[i];
                let low = r.confidence_sections.iter().any(|s| (s.kind == "bridged" || s.kind == "sparse") && s.t0 <= t && t <= s.t1);
                assert!(m.flags & MARKER_UNSURE == 0 || low, "{id}: unsure marker at {t} outside bridged/sparse");
            }
        }
        let s = g.static_grid;
        println!(
            "{id:22} {:14} {:5} {:7} {:6} {:6} {:8.3} {:5.2} {:>9} {:>6} {:9.5}",
            r.klass,
            r.beats.len(),
            g.markers.len(),
            count(MARKER_ANCHOR),
            count(MARKER_UNSURE),
            g.bpm,
            g.confidence.unwrap(),
            s.map_or("-".into(), |s| format!("{:.3}", s.bpm)),
            s.map_or("-".into(), |s| format!("{:.2}", s.confidence.unwrap())),
            d
        );
    }
}

/// The neural tracker runs once per audio: a grid made again (a newer grid stage) starts from its kept beats, and
/// other audio under the same track does not get them.
#[test]
fn the_trackers_beats_are_kept_for_the_next_grid_version() {
    let (dir, core, t, times) = setup();
    let fake = Fake::new(&times);
    core_adapter::register_all_with_coarse(&core.analysis, Default::default(), fake.clone());
    let again = || {
        core.analysis.enqueue(&[t], &grids_only(), 0, true).unwrap();
        core.analysis.run_until_empty().unwrap();
        analyzed(&core, t)
    };
    let first = again();
    assert_eq!(fake.calls.load(Ordering::Relaxed), 1);
    let second = again();
    assert_eq!(fake.calls.load(Ordering::Relaxed), 1, "the kept beats were used");
    assert_eq!((first.bpm, first.first_beat_ms, &first.markers), (second.bpm, second.first_beat_ms, &second.markers), "and give the same grid");
    write_wav(&dir.path().join("m/Synth/Clicks.wav"), &clicks_at(&constant_times(128.0, 0.4, 64.0), 64.0));
    again();
    assert_eq!(fake.calls.load(Ordering::Relaxed), 2, "other audio: the tracker listens again");
}
