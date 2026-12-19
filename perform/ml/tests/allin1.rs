//! The structure model (All-In-One) against the published pipeline: `tests/fixtures/allin1_reference.json`
//! holds what madmom's spectrogram and the original model code (NATTEN's C++ attention, 8-fold ensemble) give
//! for two inputs built from a formula (`tools/sections/make_fixture.py`). The front-end test needs no model;
//! the model test needs all eight `allin1/harmonix-fold<N>.onnx` in ~/summit/models (or $SUMMIT_MODELS) and
//! prints a note and passes without them.

use serde_json::Value;
use summit_ml::allin1::{self, BANDS, N_LABELS, STEMS};

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/allin1_reference.json")).expect("fixture")
}

fn rows(v: &Value) -> Vec<Vec<f32>> {
    v.as_array().unwrap().iter().map(|r| r.as_array().unwrap().iter().map(|x| x.as_f64().unwrap() as f32).collect()).collect()
}

#[test]
fn spectrogram_matches_madmom() {
    use std::f64::consts::PI;
    let fx = fixture();
    // 3 s of a rising tone plus a steady one, rounded to 16 bits like the reference's input
    let x: Vec<f32> = (0..3 * 44_100)
        .map(|n| {
            let t = n as f64 / 44_100.0;
            let v = (8000.0 * (2.0 * PI * (110.0 + 40.0 * t) * t).sin() + 4000.0 * (2.0 * PI * 1760.0 * t).sin()).round_ties_even();
            (v / 32768.0) as f32
        })
        .collect();
    let spec = allin1::spectrogram(&x);
    assert_eq!(spec.len(), 300 * BANDS);
    let mut worst = 0f32;
    for (f, want) in fx["spec_frames"].as_array().unwrap().iter().zip(rows(&fx["spec"])) {
        let f = f.as_u64().unwrap() as usize;
        for (b, w) in want.iter().enumerate() {
            worst = worst.max((spec[f * BANDS + b] - w).abs());
        }
    }
    eprintln!("spectrogram vs madmom: max abs diff {worst:.2e}");
    assert!(worst < 2e-3, "spectrogram differs from madmom by {worst}");
}

#[test]
fn model_matches_the_published_ensemble() {
    let folds = allin1::folds();
    if folds.len() < 8 {
        eprintln!("model missing ({} of 8 folds in {}): skipped (see perform/ml/SECTIONS_MODELS.md)", folds.len(), allin1::model_path().parent().unwrap().display());
        return;
    }
    let fx = fixture();
    let t = 1200usize;
    let mut spec = vec![0f32; STEMS * t * BANDS];
    for s in 0..STEMS {
        for f in 0..t {
            for b in 0..BANDS {
                let (sf, ff, bf) = (s as f64, f as f64, b as f64);
                spec[(s * t + f) * BANDS + b] = (1.2 + 0.8 * (0.013 * ff * (sf + 1.0) + 0.37 * bf).sin() + 0.4 * (0.0021 * ff * bf).sin()) as f32;
            }
        }
    }
    let a = allin1::run_spec(&spec, t).expect("model");
    let mut worst = 0f32;
    for (f, want) in fx["act_frames"].as_array().unwrap().iter().zip(rows(&fx["act"])) {
        let f = f.as_u64().unwrap() as usize;
        let mut got = vec![a.beat[f], a.downbeat[f], a.section[f]];
        got.extend_from_slice(&a.function[f * N_LABELS..(f + 1) * N_LABELS]);
        for (g, w) in got.iter().zip(&want) {
            worst = worst.max((g - w).abs());
        }
    }
    eprintln!("model vs published ensemble: max abs diff {worst:.2e}");
    assert!(worst < 5e-4, "activations differ from the reference by {worst}");
}
