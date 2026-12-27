//! [perf] Zipper noise: stepping a control (EQ, filter, volume, crossfader, FX wet) under a steady
//! 1 kHz tone must glide, not step per block. Metric: the high-frequency energy (4th difference,
//! −70 dB at 1 kHz, +12 dB at 12 kHz) of the residual between the output and a reference: the same
//! tone with a smooth ramp between the before/after levels. A per-block or instant change is a
//! broadband click there; a per-sample smoother is not. Hard thresholds, measured with headroom.
mod common;
use common::*;
use perform_engine::fx::{FxKind, MASTER};
use perform_engine::{Command, EqBand};

const N: usize = 128; // device buffer
const F: f64 = 1000.0;

fn d4(x: &[f32]) -> Vec<f64> {
    x.windows(5).map(|w| (w[0] as f64) - 4.0 * w[1] as f64 + 6.0 * w[2] as f64 - 4.0 * w[3] as f64 + w[4] as f64).collect()
}

/// Peak HF (dB re the tone's peak) of (output − smooth reference) around the step, and the
/// same measure for steady state before it.
fn zipper(setup: &[Command], step: Command) -> (f64, f64) {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(F, 6.0, 0.5), None);
    for s in setup {
        h.command(*s).unwrap();
    }
    h.command(Command::Play { deck: 0 }).unwrap();
    let mut buf = vec![0f32; 2 * N];
    let mut y = Vec::new();
    let pre = 375 * 1; // 1 s of 128-frame buffers to settle
    for k in 0..pre + 150 {
        if k == pre {
            h.command(step).unwrap();
        }
        c.render(&mut buf);
        y.extend(buf.chunks(2).map(|f| f[0]));
    }
    let s0 = pre * N;
    // Reference: the tone's own envelope, smoothed (a 2 ms moving RMS cannot follow a click),
    // times a clean sine locked to the output's phase via least squares per 2 ms window.
    let w = 96;
    let mut res = vec![0f32; y.len()];
    for b in (0..y.len() - w).step_by(w) {
        let (mut ss, mut cc, mut sc, mut ys, mut yc) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for i in b..b + w {
            let ph = 2.0 * std::f64::consts::PI * F * i as f64 / SR as f64;
            let (s, co) = (ph.sin(), ph.cos());
            ss += s * s;
            cc += co * co;
            sc += s * co;
            ys += y[i] as f64 * s;
            yc += y[i] as f64 * co;
        }
        let det = ss * cc - sc * sc;
        let (a, bb) = ((ys * cc - yc * sc) / det, (yc * ss - ys * sc) / det);
        for i in b..b + w {
            let ph = 2.0 * std::f64::consts::PI * F * i as f64 / SR as f64;
            res[i] = y[i] - (a * ph.sin() + bb * ph.cos()) as f32;
        }
    }
    // Window edges of the per-window fit are themselves small steps: measure the HF of the
    // residual away from them (the centre half of each window).
    let hf = d4(&res);
    let peak = |lo: usize, hi: usize| {
        let mut m = 0f64;
        for i in lo..hi.min(hf.len()) {
            let p = i % w;
            if p > w / 4 && p < 3 * w / 4 {
                m = m.max(hf[i].abs());
            }
        }
        20.0 * (m / 0.5).max(1e-12).log10()
    };
    if std::env::var("ZIP_DEBUG").is_ok() {
        for ms in (0..100).step_by(5) {
            let a = s0 + ms * 48;
            println!("   +{ms} ms: {:.1} dB", peak(a, a + 240));
        }
    }
    (peak(s0 - 2 * 4800, s0 - 4800), peak(s0, s0 + 4800))
}

#[test]
fn controls_glide_without_zipper_noise() {
    let cases: Vec<(&str, Vec<Command>, Command)> = vec![
        ("volume 1 → 0.3", vec![], Command::Volume { deck: 0, value: 0.3 }),
        ("crossfader centre → B", vec![], Command::Crossfader { value: 0.95 }),
        ("EQ mid 0.5 → 0", vec![], Command::Eq { deck: 0, band: EqBand::Mid, value: 0.0 }),
        ("EQ low 0.5 → 1", vec![], Command::Eq { deck: 0, band: EqBand::Low, value: 1.0 }),
        ("DJ EQ mid 0.5 → 0", vec![Command::EqIsolator { on: false }], Command::Eq { deck: 0, band: EqBand::Mid, value: 0.0 }),
        ("DJ EQ → isolator (mid down)", vec![Command::EqIsolator { on: false }, Command::Eq { deck: 0, band: EqBand::Mid, value: 0.0 }], Command::EqIsolator { on: true }),
        ("filter off → LPF", vec![], Command::Filter { deck: 0, value: 0.25 }),
        ("filter off → HPF", vec![], Command::Filter { deck: 0, value: 0.75 }),
        (
            "FX wet (delay, master) 0.2 → 0.6",
            vec![
                Command::FxSelect { unit: 0, kind: FxKind::Delay },
                Command::FxChannel { unit: 0, channel: MASTER },
                Command::FxDepth { unit: 0, value: 0.2 },
                Command::FxOn { unit: 0, on: true },
            ],
            Command::FxDepth { unit: 0, value: 0.6 },
        ),
    ];
    let mut fails = Vec::new();
    for (name, setup, step) in cases {
        let (steady, step_db) = zipper(&setup, step);
        println!("[perf] zipper {name:<32} HF residual: steady {steady:7.1} dB, at the step {step_db:7.1} dB");
        if step_db > LIMIT_DB {
            fails.push(format!("{name}: {step_db:.1} dB"));
        }
    }
    assert!(fails.is_empty(), "zipper noise above {LIMIT_DB} dB: {fails:?}");
}

/// Hard limit for the step window's HF residual, dB re the tone peak.
const LIMIT_DB: f64 = -60.0;

/// The metric sees a zipper: the same tone with its gain stepped once per 64-frame block.
#[test]
fn metric_detects_a_block_stepped_gain() {
    let n = 48000;
    let mut y = vec![0f32; n];
    for i in 0..n {
        let g = if i < 24000 { 1.0 } else { (1.0 - 0.7 * (((i - 24000) / 64) as f64 * 64.0 / 384.0).min(1.0)) as f32 };
        y[i] = 0.5 * g * (2.0 * std::f64::consts::PI * F * i as f64 / SR as f64).sin() as f32;
    }
    let hf = d4(&y);
    let m = hf[24000..30000].iter().fold(0f64, |m, v| m.max(v.abs()));
    let db = 20.0 * (m / 0.5).log10();
    println!("[perf] zipper metric on a 64-frame-stepped gain: {db:.1} dB");
    assert!(db > LIMIT_DB + 10.0);
}

/// Echo at full depth on a steady tone: the repeats add up in phase (feedback 0.8 → up to ~5×
/// the input), so with the master at unity the output soft clip saturates (−15 dB HF, sustained
/// from ~10 ms after the change). The feedback loop itself is linear: with the master at 0.1 the
/// same change has no HF (−138.6 dB measured). This pins that the loop never distorts.
#[test]
fn echo_feedback_loop_is_clean_at_full_depth() {
    let setup = vec![
        Command::FxSelect { unit: 0, kind: FxKind::Echo },
        Command::FxChannel { unit: 0, channel: MASTER },
        Command::FxDepth { unit: 0, value: 0.2 },
        Command::FxOn { unit: 0, on: true },
        Command::MasterVolume { value: 0.1 },
        Command::HeadphoneVolume { value: 0.1 },
    ];
    let (_, step) = zipper(&setup, Command::FxDepth { unit: 0, value: 1.0 });
    println!("[perf] echo depth 0.2 → 1, master 0.1: HF residual {step:.1} dB");
    // (What is left is the depth knob's own glide, and it goes with the level of the repeats: the width on them
    // makes one side 3 dB louder at this tone, -101.3 dB without it.)
    assert!(step < -96.0, "echo feedback loop distorts: {step:.1} dB");
}
