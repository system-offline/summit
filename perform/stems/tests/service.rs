//! Service tests. The end-to-end one runs the real worker (MLX on the GPU, ~5 s, needs the worker's
//! venv and the model weights), so it is ignored by default:
//!   cargo test -p perform_stems -- --ignored

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use perform_stems::{cache_key, Config, Service};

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
