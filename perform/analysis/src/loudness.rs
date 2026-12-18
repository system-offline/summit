//! EBU R128 / ITU-R BS.1770-4: integrated loudness (K-weighting, 400 ms blocks with 75 % overlap,
//! −70 LUFS absolute and −10 LU relative gates), loudness range (EBU Tech 3342: 3 s short-term
//! windows every 100 ms, −20 LU relative gate, 10th–95th percentile), sample peak and true peak
//! (4× oversampled, only around the loudest blocks).

use serde::{Deserialize, Serialize};

use crate::dsp::{Biquad, Biquad32};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Loudness {
    /// Integrated loudness, LUFS (−70 for silence).
    pub integrated_lufs: f64,
    /// True peak, dBTP.
    pub true_peak_db: f64,
    /// Sample peak, dBFS.
    pub sample_peak_db: f64,
    /// Loudness range, LU.
    pub lra: f64,
}

impl Loudness {
    /// Gain (dB) to bring this track to `target_lufs`, limited so the true peak stays at or under
    /// `ceiling_dbtp` (auto-gain).
    pub fn gain_to(&self, target_lufs: f64, ceiling_dbtp: f64) -> f64 {
        let g = target_lufs - self.integrated_lufs;
        g.min(ceiling_dbtp - self.true_peak_db)
    }
}

/// K-weighting filters for any rate (the BS.1770 analog prototypes, as in libebur128).
fn k_weighting(fs: f64) -> (Biquad, Biquad) {
    // stage 1: high shelf
    let f0 = 1681.974450955533;
    let g = 3.999843853973347;
    let q = 0.7071752369554196;
    let k = (std::f64::consts::PI * f0 / fs).tan();
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    let shelf = Biquad::new(
        (vh + vb * k / q + k * k) / a0,
        2.0 * (k * k - vh) / a0,
        (vh - vb * k / q + k * k) / a0,
        1.0,
        2.0 * (k * k - 1.0) / a0,
        (1.0 - k / q + k * k) / a0,
    );
    // stage 2: high pass
    let f0 = 38.13547087602444;
    let q = 0.5003270373238773;
    let k = (std::f64::consts::PI * f0 / fs).tan();
    let hp = Biquad::new(1.0, -2.0, 1.0, 1.0, 2.0 * (k * k - 1.0) / (1.0 + k / q + k * k), (1.0 - k / q + k * k) / (1.0 + k / q + k * k));
    (shelf, hp)
}

fn lufs(power: f64) -> f64 {
    -0.691 + 10.0 * power.max(1e-20).log10()
}

pub fn loudness(samples: &[f32], channels: usize, fs: u32) -> Loudness {
    let ch = channels.max(1);
    let frames = samples.len() / ch;
    let fsf = fs as f64;
    // 100 ms sub-blocks of K-weighted energy, summed over channels (weights 1.0 for L/R/mono).
    let sub = (fsf / 10.0).round() as usize;
    let nsub = frames / sub.max(1);
    let mut sub_e = vec![0f64; nsub];
    let mut sample_peak = 0f32;
    for c in 0..ch {
        let (s1, s2) = k_weighting(fsf);
        // f32 filtering (energy accumulates in f64): ~2× faster, < 0.01 LU from the f64 path
        let (mut s1, mut s2): (Biquad32, Biquad32) = (s1.into(), s2.into());
        let mut acc = 0f64;
        let mut j = 0usize;
        let mut k = 0usize;
        for f in 0..nsub * sub {
            let x = samples[f * ch + c];
            sample_peak = sample_peak.max(x.abs());
            let y = s2.tick(s1.tick(x)) as f64;
            acc += y * y;
            k += 1;
            if k == sub {
                sub_e[j] += acc / sub as f64;
                acc = 0.0;
                k = 0;
                j += 1;
            }
        }
        for f in nsub * sub..frames {
            sample_peak = sample_peak.max(samples[f * ch + c].abs());
        }
    }
    // 400 ms momentary blocks (4 sub-blocks, step 1).
    let blocks: Vec<f64> = if nsub >= 4 { (0..=nsub - 4).map(|i| sub_e[i..i + 4].iter().sum::<f64>() / 4.0).collect() } else { vec![] };
    let integrated = gated_mean(&blocks, -10.0);
    // short-term 3 s windows (30 sub-blocks) every 100 ms for LRA
    let st: Vec<f64> = if nsub >= 30 { (0..=nsub - 30).map(|i| sub_e[i..i + 30].iter().sum::<f64>() / 30.0).collect() } else { vec![] };
    let lra = loudness_range(&st);
    let tp = true_peak(samples, ch, sample_peak);
    let db = |x: f32| 20.0 * (x.max(1e-10) as f64).log10();
    Loudness { integrated_lufs: integrated, true_peak_db: db(tp), sample_peak_db: db(sample_peak), lra }
}

fn gated_mean(blocks: &[f64], rel: f64) -> f64 {
    let abs: Vec<f64> = blocks.iter().copied().filter(|&p| lufs(p) > -70.0).collect();
    if abs.is_empty() {
        return -70.0;
    }
    let m = abs.iter().sum::<f64>() / abs.len() as f64;
    let gate = lufs(m) + rel;
    let kept: Vec<f64> = abs.into_iter().filter(|&p| lufs(p) > gate).collect();
    if kept.is_empty() {
        return lufs(m);
    }
    lufs(kept.iter().sum::<f64>() / kept.len() as f64)
}

fn loudness_range(st: &[f64]) -> f64 {
    let abs: Vec<f64> = st.iter().copied().filter(|&p| lufs(p) > -70.0).collect();
    if abs.len() < 2 {
        return 0.0;
    }
    let m = abs.iter().sum::<f64>() / abs.len() as f64;
    let gate = lufs(m) - 20.0;
    let mut l: Vec<f64> = abs.into_iter().map(lufs).filter(|&x| x > gate).collect();
    if l.len() < 2 {
        return 0.0;
    }
    l.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let q = |p: f64| l[((l.len() - 1) as f64 * p).round() as usize];
    q(0.95) - q(0.10)
}

/// 4× oversampled peak (windowed-sinc polyphase FIR, 12 taps per phase). Only blocks whose sample
/// peak could still beat the running maximum (inter-sample overs are under ~+3 dB in practice) are
/// interpolated, loudest first.
fn true_peak(samples: &[f32], ch: usize, sample_peak: f32) -> f32 {
    const UP: usize = 4;
    const TAPS: usize = 12;
    let frames = samples.len() / ch;
    if frames < TAPS * 2 {
        return sample_peak;
    }
    // polyphase coefficients: phase p (1..UP-1) at fractional offset p/UP
    let mut coef = [[0f32; TAPS]; UP];
    for (p, row) in coef.iter_mut().enumerate() {
        for (t, c) in row.iter_mut().enumerate() {
            let x = (t as f64 - (TAPS / 2 - 1) as f64) - p as f64 / UP as f64;
            let sinc = if x.abs() < 1e-9 { 1.0 } else { (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x) };
            let w = 0.5 + 0.5 * (std::f64::consts::PI * x / (TAPS / 2) as f64).cos();
            *c = (sinc * w) as f32;
        }
    }
    const BLOCK: usize = 1024;
    let nblk = frames.div_ceil(BLOCK);
    let mut blk_peak: Vec<(f32, usize)> = (0..nblk)
        .map(|b| {
            let a = b * BLOCK * ch;
            let z = ((b + 1) * BLOCK * ch).min(samples.len());
            (samples[a..z].iter().fold(0f32, |m, x| m.max(x.abs())), b)
        })
        .collect();
    blk_peak.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
    let mut tp = sample_peak;
    for &(pk, b) in &blk_peak {
        if pk * 1.42 < tp {
            break;
        }
        let a = (b * BLOCK).max(TAPS);
        let z = ((b + 1) * BLOCK).min(frames - TAPS);
        for c in 0..ch {
            for f in a..z {
                for row in coef.iter().skip(1) {
                    let mut s = 0f32;
                    for (t, &k) in row.iter().enumerate() {
                        s += k * samples[(f + t + 1 - TAPS / 2) * ch + c];
                    }
                    tp = tp.max(s.abs());
                }
            }
        }
    }
    tp
}
