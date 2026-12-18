//! Service tests. The ones that separate audio need the GPU and the model weights
//! (~/summit/models/stems), so they are ignored by default:
//!   cargo test --release -p perform_stems -- --ignored
//! `native_matches_python_worker` also needs the dev-only Python worker's venv (perform/stems/worker).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use perform_stems::{cache_key, Config, Service, Status};

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("summit-stems-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// 16-bit stereo WAV.
fn write_wav(path: &Path, rate: u32, frames: &[[f32; 2]]) {
    let mut b = Vec::new();
    let data_len = (frames.len() * 4) as u32;
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 4).to_le_bytes());
    b.extend_from_slice(&4u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for f in frames {
        for c in f {
            b.extend_from_slice(&((c.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        }
    }
    std::fs::write(path, b).unwrap();
}

/// A little "song": kick on the beat, bass line, a sung-ish vibrato tone, hats.
fn song(rate: u32, secs: f64) -> Vec<[f32; 2]> {
    let n = (rate as f64 * secs) as usize;
    let mut seed = 7u32;
    (0..n)
        .map(|i| {
            let t = i as f64 / rate as f64;
            let beat = (t * 2.0).fract();
            let kick = (-beat * 18.0).exp() * (2.0 * std::f64::consts::PI * (50.0 + 80.0 * (-beat * 30.0).exp()) * t).sin();
            let bass = 0.3 * (2.0 * std::f64::consts::PI * 55.0 * t).sin();
            let vox = 0.25 * (2.0 * std::f64::consts::PI * (440.0 + 8.0 * (t * 6.0).sin()) * t).sin() * ((t * 0.5).sin().abs());
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let noise = (seed >> 9) as f64 / (1u32 << 23) as f64 - 0.5;
            let hat = 0.15 * noise * (-((t * 4.0).fract()) * 40.0).exp();
            let x = (0.5 * kick + bass + vox + hat) as f32 * 0.6;
            [x, x * 0.98]
        })
        .collect()
}

#[test]
fn cache_key_changes_with_the_file() {
    let d = scratch("key");
    let f = d.join("a.wav");
    write_wav(&f, 44100, &song(44100, 0.5));
    let k1 = cache_key(&f).unwrap();
    assert_eq!(k1, cache_key(&f).unwrap());
    std::thread::sleep(Duration::from_millis(20));
    write_wav(&f, 44100, &song(44100, 0.6));
    assert_ne!(k1, cache_key(&f).unwrap());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn status_without_jobs() {
    let d = scratch("status");
    let svc = Service::start(Config { cache_dir: d.join("cache"), ..Config::default() });
    let f = d.join("b.wav");
    write_wav(&f, 44100, &song(44100, 0.5));
    assert_eq!(svc.track_status(&f).state, "none");
    assert!(svc.prepare(&d.join("missing.wav"), true).is_err());
    let st = svc.status();
    assert!(st.running.is_none() && st.queue.is_empty());
    assert_eq!(st.cache.tracks, 0);
    let _ = std::fs::remove_dir_all(&d);
}

/// Separate a generated 48 kHz track with the real worker, then check the stems line up with the
/// engine's own decode of the file: inst (mix − vocals − drums − bass) carries only what Demucs
/// called "other" plus its residual, never the large error a misalignment would leave.
#[test]
#[ignore]
fn end_to_end_separation() {
    let d = scratch("e2e");
    let f = d.join("song.wav");
    write_wav(&f, 48000, &song(48000, 20.0));
    let svc = Service::start(Config { cache_dir: d.join("cache"), ..Config::default() });
    svc.prepare(&f, true).unwrap();
    let t0 = Instant::now();
    let mut saw_progress = false;
    loop {
        let s = svc.track_status(&f);
        if s.state == "running" {
            saw_progress = true;
        }
        if s.state == "ready" {
            break;
        }
        assert_ne!(s.state, "error", "{:?}", s.error);
        assert!(t0.elapsed() < Duration::from_secs(300), "timed out");
        std::thread::sleep(Duration::from_millis(20));
    }
    let meta = svc.cached(&f).unwrap();
    eprintln!("meta: {meta:?}");
    assert!(saw_progress);
    assert_eq!(meta.source_rate, 48000);
    let rate = 48000;
    let track = perform_engine::track::load_track(&f, rate, None).unwrap();
    let set = svc.load_set(&f, rate).unwrap();
    assert!(track.frames.abs_diff(set.frames) <= 2, "{} vs {}", track.frames, set.frames);
    let (mut em, mut ei) = (0f64, 0f64);
    for i in 0..2 * track.frames.min(set.frames) {
        let m = track.samples[i] as f64;
        let inst = m - (0..3).map(|k| set.data[k][i] as f64 * set.unit as f64).sum::<f64>();
        em += m * m;
        ei += inst * inst;
    }
    let inst_db = 10.0 * (ei / em).log10();
    let other_db = meta.levels_db["inst"];
    eprintln!("inst (derived) {inst_db:.1} dB vs demucs other {other_db:.1} dB, residual {} dB", meta.residual_db);
    assert!(inst_db < other_db.max(meta.residual_db) + 3.0, "stems misaligned: inst {inst_db:.1} dB");
    let _ = std::fs::remove_dir_all(&d);
}

/// A PATH whose python / python3 / uv each write `marker` and fail: anything that tries to start
/// Python leaves the marker behind.
fn fake_python_path(d: &Path) -> (PathBuf, PathBuf) {
    let bin = d.join("fakebin");
    std::fs::create_dir_all(&bin).unwrap();
    let marker = d.join("python-was-started");
    for name in ["python", "python3", "uv"] {
        let p = bin.join(name);
        std::fs::write(&p, format!("#!/bin/sh\necho \"$0 $@\" >> '{}'\nexit 1\n", marker.display())).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    (bin, marker)
}

fn wait_done(svc: &Service, f: &Path, secs: u64) -> perform_stems::TrackStatus {
    let t0 = Instant::now();
    loop {
        let s = svc.track_status(f);
        if s.state == "ready" || s.state == "error" {
            return s;
        }
        assert!(t0.elapsed() < Duration::from_secs(secs), "timed out ({})", s.state);
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn wait_idle(svc: &Service, secs: u64) -> Status {
    let t0 = Instant::now();
    loop {
        let s = svc.status();
        if s.running.is_none() && s.queue.is_empty() {
            return s;
        }
        assert!(t0.elapsed() < Duration::from_secs(secs), "timed out");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The default backend is native: with Python unavailable (a PATH of fakes) and no weights (and
/// downloads off), a job fails on the weights, and nothing ever tries to start Python or uv.
/// No GPU needed: runs by default.
#[test]
fn default_backend_never_starts_python() {
    let d = scratch("nopy-fast");
    let (bin, marker) = fake_python_path(&d);
    std::env::set_var("PATH", format!("{}:/usr/bin:/bin", bin.display()));
    std::env::set_var("SUMMIT_STEMS_NO_DOWNLOAD", "1");
    let cfg = Config { cache_dir: d.join("cache"), models_dir: d.join("models"), backend: "native".into(), ..Config::default() };
    let svc = Service::start(cfg);
    assert_eq!(svc.status().worker.runtime, "native");
    let f = d.join("c.wav");
    write_wav(&f, 44100, &song(44100, 1.0));
    svc.prepare(&f, true).unwrap();
    let s = wait_done(&svc, &f, 60);
    assert_eq!(s.state, "error");
    assert!(s.error.as_deref().unwrap_or("").contains("weights"), "{:?}", s.error);
    let st = svc.status();
    assert_eq!(st.worker.state, "error");
    assert!(st.worker.pid.is_none());
    assert!(!marker.exists(), "python was started: {}", std::fs::read_to_string(&marker).unwrap_or_default());
    let _ = std::fs::remove_dir_all(&d);
}

/// Live mode: while paused, batch jobs stay queued; on-demand jobs still run; resuming runs the
/// rest. (Jobs fail fast here, on missing weights: the scheduling is what is tested.)
#[test]
fn pause_holds_batch_jobs_but_not_on_demand() {
    let d = scratch("pause");
    std::env::set_var("SUMMIT_STEMS_NO_DOWNLOAD", "1");
    let cfg = Config { cache_dir: d.join("cache"), models_dir: d.join("models"), backend: "native".into(), ..Config::default() };
    let svc = Service::start(cfg);
    svc.set_paused(true);
    assert!(svc.status().paused);
    let files: Vec<PathBuf> = (0..3)
        .map(|i| {
            let f = d.join(format!("b{i}.wav"));
            write_wav(&f, 44100, &song(44100, 0.3));
            f
        })
        .collect();
    assert_eq!(svc.prepare_batch(&files), 3);
    std::thread::sleep(Duration::from_millis(700));
    let st = svc.status();
    assert!(st.running.is_none());
    assert_eq!(st.queue.len(), 3, "batch jobs must wait while paused");
    // On demand: runs now, ahead of and despite the paused batch.
    let f = d.join("now.wav");
    write_wav(&f, 44100, &song(44100, 0.3));
    svc.prepare(&f, true).unwrap();
    assert_eq!(wait_done(&svc, &f, 60).state, "error"); // ran (no weights here)
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(svc.status().queue.len(), 3);
    // A batch track asked for on demand is promoted and runs.
    svc.prepare(&files[2], true).unwrap();
    assert_eq!(wait_done(&svc, &files[2], 60).state, "error");
    assert_eq!(svc.status().queue.len(), 2);
    svc.set_paused(false);
    let st = wait_idle(&svc, 60);
    assert!(!st.paused);
    assert_eq!(st.recent.len(), 4);
    let _ = std::fs::remove_dir_all(&d);
}

/// A real separation with Python unavailable: PATH holds fake python / python3 / uv that would
/// leave a marker. The native separator must do the whole job in process.
#[test]
#[ignore]
fn separates_without_python() {
    let d = scratch("nopy");
    let (bin, marker) = fake_python_path(&d);
    std::env::set_var("PATH", format!("{}:/usr/bin:/bin", bin.display()));
    std::env::remove_var("SUMMIT_STEMS_BACKEND");
    let f = d.join("song.wav");
    write_wav(&f, 44100, &song(44100, 12.0));
    let svc = Service::start(Config { cache_dir: d.join("cache"), ..Config::default() });
    svc.prepare(&f, true).unwrap();
    let s = wait_done(&svc, &f, 300);
    assert_eq!(s.state, "ready", "{:?}", s.error);
    let st = svc.status();
    eprintln!("worker: {:?}\nmeta: {:?}", st.worker, s.meta);
    assert_eq!(st.worker.runtime, "native");
    assert!(st.worker.pid.is_none());
    assert!(!marker.exists(), "python was started: {}", std::fs::read_to_string(&marker).unwrap_or_default());
    let _ = std::fs::remove_dir_all(&d);
}

/// Native vs the demucs-mlx Python worker (the reference implementation) on the same file: the
/// cached 16-bit stems must be essentially identical (per-stem residual far below −40 dB).
#[test]
#[ignore]
fn native_matches_python_worker() {
    let d = scratch("parity");
    let f = d.join("song.wav");
    write_wav(&f, 44100, &song(44100, 20.0));
    let mut sets = Vec::new();
    for backend in ["native", "python"] {
        let svc = Service::start(Config { cache_dir: d.join(format!("cache-{backend}")), backend: backend.into(), ..Config::default() });
        svc.prepare(&f, true).unwrap();
        let s = wait_done(&svc, &f, 600);
        assert_eq!(s.state, "ready", "{backend}: {:?}", s.error);
        let m = s.meta.unwrap();
        eprintln!("{backend}: separate {:.0} ms, levels {:?}, residual {} dB, scale {}", m.separate_ms, m.levels_db, m.residual_db, m.scale);
        sets.push((svc.load_set(&f, 44100).unwrap(), m));
    }
    let (a, ma) = &sets[0];
    let (b, mb) = &sets[1];
    assert_eq!(a.frames, b.frames);
    for (k, name) in ["vocals", "drums", "bass"].iter().enumerate() {
        let (mut e, mut r) = (0f64, 0f64);
        for i in 0..2 * a.frames {
            let x = b.data[k][i] as f64 * b.unit as f64;
            let y = a.data[k][i] as f64 * a.unit as f64;
            e += x * x;
            r += (x - y) * (x - y);
        }
        let db = 10.0 * (r / e.max(1e-30)).max(1e-30).log10();
        eprintln!("{name}: native vs python residual {db:.1} dB");
        assert!(db < -40.0, "{name}: {db:.1} dB");
    }
    for k in ["vocals", "drums", "bass", "inst"] {
        assert!((ma.levels_db[k] - mb.levels_db[k]).abs() <= 0.2, "{k}: {} vs {}", ma.levels_db[k], mb.levels_db[k]);
    }
    assert!((ma.residual_db - mb.residual_db).abs() <= 0.5);
    let _ = std::fs::remove_dir_all(&d);
}

/// Cancel-all stops a running native separation at the next segment batch (the model stays
/// loaded; the next job runs).
#[test]
#[ignore]
fn cancel_stops_native_separation() {
    let d = scratch("cancel");
    let f = d.join("long.wav");
    write_wav(&f, 44100, &song(44100, 90.0));
    let svc = Service::start(Config { cache_dir: d.join("cache"), backend: "native".into(), ..Config::default() });
    svc.prepare(&f, true).unwrap();
    let t0 = Instant::now();
    while svc.track_status(&f).stage.as_deref() != Some("separate") || svc.track_status(&f).progress < 0.1 {
        assert!(t0.elapsed() < Duration::from_secs(120), "never started separating");
        std::thread::sleep(Duration::from_millis(5));
    }
    let tc = Instant::now();
    svc.cancel(None);
    let s = wait_done(&svc, &f, 30);
    eprintln!("stopped {:.0} ms after cancel", tc.elapsed().as_secs_f64() * 1e3);
    assert_eq!(s.state, "error");
    assert_eq!(s.error.as_deref(), Some("cancelled"));
    assert!(tc.elapsed() < Duration::from_secs(3));
    assert_eq!(svc.status().worker.state, "ready");
    let _ = std::fs::remove_dir_all(&d);
}
