//! Beat This! end to end (resampler → log-mel → model → peak picking) against the Python reference on a
//! deterministic signal. Needs `beat_this_small0.onnx` in ~/summit/models (or $SUMMIT_MODELS); without it the
//! tests print a note and pass. The model-free parts are unit-tested in `src/beat_this.rs`.

use summit_ml::beat_this;
use summit_ml::models::Ep;

fn have_model() -> bool {
    if !beat_this::available() {
        eprintln!("model missing: {}: skipped (see perform/ml/ML.md, \"Beat This\")", beat_this::model_path().display());
    }
    beat_this::available()
}

/// A kick every 0.5 s from 0.25 s on (120 BPM) with a noise hat every 0.25 s, 44.1 kHz. The same formula in
/// Python gave the reference beats below.
fn kicks(secs: f64) -> Vec<f32> {
    use std::f64::consts::PI;
    let sr = 44_100.0;
    let mut s: u32 = 12345;
    (0..(sr * secs) as usize)
        .map(|i| {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            let noise = s as f64 / 4294967296.0 - 0.5;
            let t = i as f64 / sr;
            let ph = (t - 0.25).rem_euclid(0.5);
            let kick = if t >= 0.25 { (2.0 * PI * (50.0 + 100.0 * (-ph * 30.0).exp()) * ph).sin() * (-ph * 12.0).exp() * 0.8 } else { 0.0 };
            let hat = noise * (-(t.rem_euclid(0.25)) * 60.0).exp() * 0.15;
            (kick + hat) as f32
        })
        .collect()
}

/// `Audio2Beats("small0", device="cpu", dbn=False)` on `kicks(secs)`: `n` beats at 0.26 + 0.5·k seconds.
fn check(secs: f64, n: usize, ep: Ep) {
    let out = beat_this::track_with(&kicks(secs), 44_100, ep, 2).expect("track");
    assert_eq!(out.frames, 1 + (secs * 50.0) as usize);
    assert_eq!(out.beats.len(), n, "{secs} s: beats {:?}", out.beats);
    for (k, b) in out.beats.iter().enumerate() {
        let want = 0.26 + 0.5 * k as f64;
        assert!((b - want).abs() < 0.0205, "{secs} s: beat {k} at {b}, Python {want}");
    }
    assert!(!out.downbeats.is_empty());
    assert!(out.downbeats.iter().all(|d| out.beats.contains(d)), "downbeats are beats");
}

#[test]
fn kicks_match_python_across_chunks() {
    if !have_model() {
        return;
    }
    check(70.0, 140, Ep::Cpu); // three chunks (30 s each, the last moved left)
}

#[test]
fn a_piece_shorter_than_one_chunk() {
    if !have_model() {
        return;
    }
    check(12.0, 24, Ep::Cpu); // padded with silence to the model's 1500 frames
}

#[test]
fn default_provider_and_empty_input() {
    if !have_model() {
        return;
    }
    let out = beat_this::track(&kicks(8.0), 44_100).expect("track");
    assert!(out.beats.len() >= 14 && out.beats.len() <= 17, "{:?}", out.beats);
    // nothing to analyse is not an error
    let none = beat_this::track(&[], 44_100).expect("empty");
    assert!(none.beats.is_empty() && none.downbeats.is_empty() && none.frames == 0);
    assert!(beat_this::track(&[0.0; 10], 0).is_err());
}

/// Called off (a deck started playing): the run ends before its next 30 s chunk, not at the end of the track.
#[test]
fn called_off_between_chunks() {
    if !have_model() {
        return;
    }
    let x = kicks(300.0); // eleven chunks
    let whole = std::time::Instant::now();
    beat_this::track(&x, 44_100).expect("track");
    let whole = whole.elapsed();
    let asked = std::cell::Cell::new(0);
    let t = std::time::Instant::now();
    let r = beat_this::track_until(&x, 44_100, &|| {
        asked.set(asked.get() + 1);
        asked.get() > 3 // before the front end, before chunk 1, before chunk 2, stop before chunk 3
    });
    assert_eq!(r.unwrap_err(), beat_this::CANCELLED);
    assert_eq!(asked.get(), 4);
    eprintln!("whole 5-minute track {whole:?}, called off before its third chunk {:?}", t.elapsed());
}
