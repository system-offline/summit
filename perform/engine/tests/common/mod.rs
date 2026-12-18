#![allow(dead_code)]
use std::sync::Arc;

use perform_engine::core::{Core, CoreHandle, Msg};
use perform_engine::state::Snapshot;
use perform_engine::{Command, Track};

pub const SR: u32 = 48000;

pub fn core() -> (Core, CoreHandle) {
    let (mut c, h) = Core::new(SR);
    c.set_measure(false);
    (c, h)
}

/// Neutral mixer: unity master and headphones, master only in the headphones.
pub fn unity_mixer(h: &mut CoreHandle) {
    for c in [
        Command::MasterVolume { value: 1.0 },
        Command::HeadphoneVolume { value: 1.0 },
        Command::CueMix { value: 1.0 },
        Command::Crossfader { value: 0.5 },
    ] {
        h.command(c).unwrap();
    }
}

pub fn sine(freq: f64, secs: f64, amp: f32) -> Vec<f32> {
    let n = (secs * SR as f64) as usize;
    let mut v = Vec::with_capacity(2 * n);
    for i in 0..n {
        let s = (2.0 * std::f64::consts::PI * freq * i as f64 / SR as f64).sin() as f32 * amp;
        v.push(s);
        v.push(s);
    }
    v
}

/// Short clicks on every beat starting at `offset` seconds.
pub fn clicks(bpm: f64, offset: f64, secs: f64) -> Vec<f32> {
    let n = (secs * SR as f64) as usize;
    let mut v = vec![0f32; 2 * n];
    let beat = 60.0 / bpm;
    let mut t = offset;
    while t < secs {
        let i0 = (t * SR as f64) as usize;
        for k in 0..240 {
            let i = i0 + k;
            if i >= n {
                break;
            }
            let env = (-(k as f32) / 40.0).exp();
            let s = 0.8 * env * (2.0 * std::f32::consts::PI * 80.0 * k as f32 / SR as f32).sin().signum();
            v[2 * i] = s;
            v[2 * i + 1] = s;
        }
        t += beat;
    }
    v
}

pub fn load(h: &mut CoreHandle, deck: u8, samples: Vec<f32>, bpm: Option<f64>) -> Arc<Track> {
    let t = Arc::new(Track::from_samples(samples, SR, bpm));
    h.send(Msg::Load { deck, track: t.clone(), gen: deck as u64 + 1 }).unwrap();
    t
}

pub fn render(core: &mut Core, frames: usize) -> Vec<f32> {
    let mut out = vec![0f32; 2 * frames];
    // Render in device-sized chunks so command timing resembles real use.
    for chunk in out.chunks_mut(2 * 256) {
        core.render(chunk);
    }
    out
}

pub fn secs(s: f64) -> usize {
    (s * SR as f64) as usize
}

pub fn snap(h: &mut CoreHandle) -> Snapshot {
    h.snapshot()
}

pub fn left(v: &[f32]) -> Vec<f32> {
    v.chunks(2).map(|c| c[0]).collect()
}

pub fn max_delta(v: &[f32]) -> f32 {
    v.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

pub fn rms(v: &[f32]) -> f32 {
    (v.iter().map(|x| x * x).sum::<f32>() / v.len().max(1) as f32).sqrt()
}

/// Dominant frequency by scanning a Goertzel filter over [lo, hi] Hz.
pub fn dominant_freq(x: &[f32], lo: f64, hi: f64, step: f64) -> f64 {
    let mut best = (lo, 0.0f64);
    let mut f = lo;
    while f <= hi {
        let w = 2.0 * std::f64::consts::PI * f / SR as f64;
        let coeff = 2.0 * w.cos();
        let (mut s1, mut s2) = (0.0f64, 0.0f64);
        for (i, &v) in x.iter().enumerate() {
            // Hann window
            let win = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / x.len() as f64).cos();
            let s = v as f64 * win + coeff * s1 - s2;
            s2 = s1;
            s1 = s;
        }
        let p = s1 * s1 + s2 * s2 - coeff * s1 * s2;
        if p > best.1 {
            best = (f, p);
        }
        f += step;
    }
    best.0
}
