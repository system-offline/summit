//! Small DSP helpers: biquads, decimation, the waveform band split.

use std::f64::consts::PI;

/// Transposed direct form II biquad (f64 state: stable for low cut-offs at high rates).
#[derive(Clone, Copy, Debug, Default)]
pub struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Biquad {
    pub fn new(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        Biquad { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0, z1: 0.0, z2: 0.0 }
    }
    /// RBJ cookbook low-pass.
    pub fn lowpass(fc: f64, q: f64, fs: f64) -> Self {
        let w = 2.0 * PI * fc / fs;
        let (s, c) = w.sin_cos();
        let alpha = s / (2.0 * q);
        Biquad::new((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0, 1.0 + alpha, -2.0 * c, 1.0 - alpha)
    }
    /// RBJ cookbook high-pass.
    pub fn highpass(fc: f64, q: f64, fs: f64) -> Self {
        let w = 2.0 * PI * fc / fs;
        let (s, c) = w.sin_cos();
        let alpha = s / (2.0 * q);
        Biquad::new((1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0, 1.0 + alpha, -2.0 * c, 1.0 - alpha)
    }
    #[inline(always)]
    pub fn tick(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// Fast f32 biquad for the analysis paths where f64 isn't needed.
#[derive(Clone, Copy, Debug, Default)]
pub struct Biquad32 {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl From<Biquad> for Biquad32 {
    fn from(b: Biquad) -> Self {
        Biquad32 { b0: b.b0 as f32, b1: b.b1 as f32, b2: b.b2 as f32, a1: b.a1 as f32, a2: b.a2 as f32, z1: 0.0, z2: 0.0 }
    }
}

impl Biquad32 {
    #[inline(always)]
    pub fn tick(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// Butterworth Q values for an order-2n filter built from n biquads.
fn butter_qs(n: usize) -> Vec<f64> {
    (0..n).map(|k| 1.0 / (2.0 * ((2 * k + 1) as f64 * PI / (4 * n) as f64).cos())).collect()
}

/// Mono mix of interleaved audio.
pub fn mono(samples: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return samples.to_vec();
    }
    let inv = 1.0 / channels as f32;
    samples.chunks_exact(channels).map(|f| f.iter().sum::<f32>() * inv).collect()
}

/// Low-pass (6th-order Butterworth at 0.42 × the new rate) and keep every `factor`-th sample.
pub fn decimate(x: &[f32], fs: f64, factor: usize) -> Vec<f32> {
    if factor <= 1 {
        return x.to_vec();
    }
    let fc = 0.42 * fs / factor as f64;
    let mut f: Vec<Biquad32> = butter_qs(3).into_iter().map(|q| Biquad::lowpass(fc, q, fs).into()).collect();
    let mut out = Vec::with_capacity(x.len() / factor + 1);
    for (i, &s) in x.iter().enumerate() {
        let mut y = s;
        for b in f.iter_mut() {
            y = b.tick(y);
        }
        if i % factor == 0 {
            out.push(y);
        }
    }
    out
}

/// Linkwitz-Riley 3-band split at the engine's EQ crossovers (220 Hz / 2.8 kHz), for waveforms.
pub struct BandSplit {
    lo1: Biquad32,
    lo2: Biquad32,
    hi1: Biquad32,
    hi2: Biquad32,
    mlo1: Biquad32,
    mlo2: Biquad32,
    hhi1: Biquad32,
    hhi2: Biquad32,
}

pub const SPLIT_LOW_HZ: f64 = 220.0;
pub const SPLIT_HIGH_HZ: f64 = 2800.0;

impl BandSplit {
    pub fn new(fs: f64) -> Self {
        let q = std::f64::consts::FRAC_1_SQRT_2;
        let lp_a = Biquad::lowpass(SPLIT_LOW_HZ, q, fs).into();
        let hp_a = Biquad::highpass(SPLIT_LOW_HZ, q, fs).into();
        let lp_b = Biquad::lowpass(SPLIT_HIGH_HZ, q, fs).into();
        let hp_b = Biquad::highpass(SPLIT_HIGH_HZ, q, fs).into();
        BandSplit { lo1: lp_a, lo2: lp_a, hi1: hp_a, hi2: hp_a, mlo1: lp_b, mlo2: lp_b, hhi1: hp_b, hhi2: hp_b }
    }
    #[inline(always)]
    pub fn split(&mut self, x: f32) -> (f32, f32, f32) {
        let low = self.lo2.tick(self.lo1.tick(x));
        let rest = self.hi2.tick(self.hi1.tick(x));
        let mid = self.mlo2.tick(self.mlo1.tick(rest));
        let high = self.hhi2.tick(self.hhi1.tick(rest));
        (low, mid, high)
    }
}

pub fn percentile(v: &[f32], p: f32) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s: Vec<f32> = v.iter().copied().filter(|x| x.is_finite()).collect();
    if s.is_empty() {
        return 0.0;
    }
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let i = ((s.len() - 1) as f32 * p.clamp(0.0, 1.0)).round() as usize;
    s[i]
}

/// Parabolic peak offset (−0.5..0.5) from three neighbouring values.
pub fn parabolic(l: f32, c: f32, r: f32) -> f32 {
    let den = l - 2.0 * c + r;
    if den.abs() > 1e-12 {
        (0.5 * (l - r) / den).clamp(-0.5, 0.5)
    } else {
        0.0
    }
}
