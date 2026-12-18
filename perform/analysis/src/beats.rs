//! Tempo, beatgrid (constant or dynamic) and downbeats.
//!
//! 1. **Onset novelty** at ~11 kHz: 512-point STFT, hop 64 (5.8 ms), log-magnitude spectral flux
//!    (broadband and < 150 Hz), local mean removed, half-wave rectified.
//! 2. **Tempo**: autocorrelation of the novelty, a harmonic comb salience per BPM, folded into the
//!    user's BPM range with a log-normal prior centred in the range.
//! 3. **Constant grid**: the novelty is folded onto one beat period for each candidate tempo
//!    (±2 %, 0.02 then 0.002 BPM steps); the sharpest fold wins, its peak is the phase. Tempos within
//!    a hair of a whole (or half) BPM snap to it, as DJ software grids do.
//! 4. **Dynamic check**: the phase of 16-beat windows against the constant grid; if a good share of
//!    windows drift, a dynamic-programming beat tracker (Ellis 2007) follows the tempo and the beats
//!    are fitted with piecewise-constant tempo markers (±10 ms).
//! 5. **Downbeat**: which of the 4 beat positions starts the bar, from where the band energies change
//!    most (sections change on bar starts) and where the low-band onsets are strongest.

use std::sync::Arc;

use realfft::{RealFftPlanner, RealToComplex};
use serde::{Deserialize, Serialize};

use crate::dsp::{parabolic, percentile};
use crate::grid::{BeatGrid, GridSource, TempoMarker};

pub const FFT: usize = 512;
pub const HOP: usize = 64;
/// Samples (at the analysis rate) from a frame's start to the attack whose flux peaks in it: the
/// attack is already a quarter window in (measured on clicks, see `tests::click_calibration`).
const ATTACK_POS: f64 = 0.75 * FFT as f64;
/// Beats sit this much before the measured attack (DJ-software convention: rekordbox's grids on the
/// same audio are 3.5 ms earlier than click-calibrated attacks; median over 250+ non-MP3 tracks).
const CONVENTION: f64 = 0.0035;
/// The grid goes dynamic when fewer than this share of the tempo-following beats sit on the
/// constant grid.
const DP_ON_GRID: f32 = 0.35;
/// …and the tempo-following beats' local tempo (16-beat windows, 10th–90th percentile) spreads by
/// more than this fraction.
const IBI_SPREAD: f32 = 0.012;
/// …and changes smoothly (lag-1 autocorrelation of the window tempos).
const IBI_SMOOTH: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GridMode {
    /// Constant unless the beats clearly drift (live drums, tempo changes).
    #[default]
    Auto,
    Constant,
    Dynamic,
}

/// Per-frame features shared with key/structure.
pub struct Novelty {
    /// Frames per second.
    pub rate: f64,
    /// Time of frame 0 (s); frame i is at `t0 + i / rate`.
    pub t0: f64,
    /// Broadband onset novelty (≥ 0, max 1).
    pub all: Vec<f32>,
    /// Low-band (< 150 Hz) onset novelty (≥ 0, max 1).
    pub low: Vec<f32>,
    /// Clap/snare band (1–5 kHz) onset novelty (≥ 0, max 1).
    pub mid: Vec<f32>,
    /// Per-frame band power: low (< 200 Hz), mid, high (> 2.5 kHz).
    pub bands: Vec<[f32; 3]>,
}

impl Novelty {
    pub fn time(&self, i: usize) -> f64 {
        self.t0 + i as f64 / self.rate
    }
    pub fn frame(&self, t: f64) -> f64 {
        (t - self.t0) * self.rate
    }
}

pub fn novelty(x: &[f32], sr: f64) -> Novelty {
    let n = if x.len() >= FFT { (x.len() - FFT) / HOP + 1 } else { 0 };
    let mut planner = RealFftPlanner::<f32>::new();
    let fft: Arc<dyn RealToComplex<f32>> = planner.plan_fft_forward(FFT);
    let window: Vec<f32> =
        (0..FFT).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / FFT as f32).cos()).collect();
    let nbin = FFT / 2 + 1;
    let bin_hz = sr as f32 / FFT as f32;
    let low_end = ((150.0 / bin_hz).round() as usize).max(2);
    let (mid_a, mid_z) = ((1000.0 / bin_hz).round() as usize, (5000.0 / bin_hz).round() as usize);
    let b_low = ((200.0 / bin_hz).round() as usize).max(2);
    let b_high = (2500.0 / bin_hz).round() as usize;
    let mut buf = fft.make_input_vec();
    let mut spec = fft.make_output_vec();
    let mut scratch = fft.make_scratch_vec();
    let mut prev = vec![0f32; nbin];
    let mut cur = vec![0f32; nbin];
    let mut all = vec![0f32; n];
    let mut low = vec![0f32; n];
    let mut mid = vec![0f32; n];
    let mut bands = vec![[0f32; 3]; n];
    let norm = 1.0 / (FFT as f32 * FFT as f32 / 4.0);
    for f in 0..n {
        let s = &x[f * HOP..f * HOP + FFT];
        for i in 0..FFT {
            buf[i] = s[i] * window[i];
        }
        let _ = fft.process_with_scratch(&mut buf, &mut spec, &mut scratch);
        let (mut fa, mut fl, mut fm) = (0f32, 0f32, 0f32);
        let mut e = [0f32; 3];
        for k in 1..nbin {
            let c = spec[k];
            let p = (c.re * c.re + c.im * c.im) * norm;
            e[if k < b_low { 0 } else if k < b_high { 1 } else { 2 }] += p;
            let lg = (1.0 + 1000.0 * p.sqrt()).ln();
            cur[k] = lg;
            let d = lg - prev[k];
            if d > 0.0 {
                fa += d;
                if k < low_end {
                    fl += d;
                } else if k >= mid_a && k < mid_z {
                    fm += d;
                }
            }
        }
        std::mem::swap(&mut prev, &mut cur);
        if f > 0 {
            all[f] = fa;
            low[f] = fl;
            mid[f] = fm;
        }
        bands[f] = e;
    }
    let rate = sr / HOP as f64;
    let t0 = ATTACK_POS / sr - CONVENTION;
    Novelty { rate, t0, all: detrend(&all, 16), low: detrend(&low, 16), mid: detrend(&mid, 16), bands }
}

/// Subtract a running mean over ±w frames, half-wave rectify, normalise to max 1.
fn detrend(v: &[f32], w: usize) -> Vec<f32> {
    let n = v.len();
    let mut out = vec![0f32; n];
    let mut prefix = vec![0f64; n + 1];
    for i in 0..n {
        prefix[i + 1] = prefix[i] + v[i] as f64;
    }
    for i in 0..n {
        let a = i.saturating_sub(w);
        let z = (i + w + 1).min(n);
        let m = (prefix[z] - prefix[a]) / (z - a) as f64;
        out[i] = (v[i] - m as f32).max(0.0);
    }
    let mx = out.iter().fold(0f32, |m, &x| m.max(x));
    if mx > 0.0 {
        for x in out.iter_mut() {
            *x /= mx;
        }
    }
    out
}

fn interp(v: &[f32], x: f64) -> f32 {
    if x < 0.0 {
        return 0.0;
    }
    let i = x as usize;
    if i + 1 >= v.len() {
        return 0.0;
    }
    let f = (x - i as f64) as f32;
    v[i] * (1.0 - f) + v[i + 1] * f
}

// ------------------------------------------------------------------ tempo

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct TempoCandidate {
    pub bpm: f64,
    pub score: f32,
}

/// Octave-agnostic tempo salience (harmonic comb on the autocorrelation) for 40..250 BPM.
fn salience(env: &[f32], rate: f64) -> Vec<(f64, f32)> {
    let n = env.len();
    let max_lag = (60.0 / 40.0 * rate * 4.0).ceil() as usize + 2;
    let min_lag = (60.0 / 260.0 * rate).floor() as usize;
    if n < max_lag * 2 {
        return vec![];
    }
    let mut r = vec![0f32; max_lag + 1];
    // Mean-removed autocorrelation.
    let mean = env.iter().sum::<f32>() / n as f32;
    let e: Vec<f32> = env.iter().map(|x| x - mean).collect();
    for lag in min_lag..=max_lag {
        let mut s = 0f32;
        for i in 0..n - lag {
            s += e[i] * e[i + lag];
        }
        r[lag] = s / (n - lag) as f32;
    }
    let mut out = vec![];
    let mut b = 40.0;
    while b <= 250.0 {
        let lag = 60.0 * rate / b;
        let mut s = 0f32;
        for (k, w) in [(1.0, 1.0f32), (2.0, 0.5), (3.0, 0.33), (4.0, 0.25)] {
            let l = lag * k;
            if l < max_lag as f64 {
                s += w * interp(&r, l).max(interp(&r, l - 0.5)).max(interp(&r, l + 0.5));
            }
        }
        out.push((b, s));
        b += 0.25;
    }
    out
}

/// Fold the novelty onto one beat period. Returns (sharpness, phase seconds in [0, period)).
/// Returns (sharpness = peak − mean, phase, peak).
fn fold(env: &[f32], nov: &Novelty, period: f64, range: std::ops::Range<usize>) -> (f32, f64, f32) {
    let nb = ((period * nov.rate).round() as usize).max(8);
    let mut sum = vec![0f32; nb];
    let mut cnt = vec![0f32; nb];
    let scale = nb as f64 / period;
    let nbf = nb as f64;
    let dx = scale / nov.rate;
    let mut x = nov.time(range.start).rem_euclid(period) * scale;
    for i in range {
        // incremental phase (no fmod per frame)
        if x >= nbf {
            x -= nbf;
        }
        let b = (x as usize).min(nb - 1);
        let fr = (x - b as f64) as f32;
        x += dx;
        let v = env[i];
        sum[b] += v * (1.0 - fr);
        cnt[b] += 1.0 - fr;
        let b2 = (b + 1) % nb;
        sum[b2] += v * fr;
        cnt[b2] += fr;
    }
    let m: Vec<f32> = (0..nb).map(|b| if cnt[b] > 0.0 { sum[b] / cnt[b] } else { 0.0 }).collect();
    let sm: Vec<f32> =
        (0..nb).map(|b| 0.25 * m[(b + nb - 1) % nb] + 0.5 * m[b] + 0.25 * m[(b + 1) % nb]).collect();
    let mean = sm.iter().sum::<f32>() / nb as f32;
    let (bi, &mx) = sm.iter().enumerate().fold((0, &f32::MIN), |a, (i, v)| if *v > *a.1 { (i, v) } else { a });
    let d = parabolic(sm[(bi + nb - 1) % nb], mx, sm[(bi + 1) % nb]);
    let phase = ((bi as f64 + d as f64) / scale).rem_euclid(period);
    (mx - mean, phase, mx)
}

/// Mean of `env` on the grid points `phase + k·period` (linear interpolation).
fn comb(env: &[f32], nov: &Novelty, period: f64, phase: f64) -> f32 {
    let mut t = phase.rem_euclid(period);
    let (mut s, mut k) = (0f32, 0usize);
    let end = nov.time(env.len().saturating_sub(2));
    while t < end {
        let x = nov.frame(t);
        // max over ±1 frame of the interpolated value: tolerant to a frame of jitter
        s += interp(env, x).max(interp(env, x - 1.0)).max(interp(env, x + 1.0));
        k += 1;
        t += period;
    }
    if k == 0 {
        0.0
    } else {
        s / k as f32
    }
}

/// Best phase within ±`w` s of `around` by the comb on `env` (0.5 ms steps).
fn refine_phase(env: &[f32], nov: &Novelty, period: f64, around: f64, w: f64) -> f64 {
    let mut best = (around, f32::MIN);
    let mut d = -w;
    while d <= w {
        let s = comb(env, nov, period, around + d);
        if s > best.1 {
            best = (around + d, s);
        }
        d += 0.0005;
    }
    best.0.rem_euclid(period)
}

/// Combined envelope for the grid: broadband plus kick band.
fn grid_env(nov: &Novelty) -> Vec<f32> {
    nov.all.iter().zip(&nov.low).map(|(a, l)| a + 0.7 * l).collect()
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct GridDebug {
    pub candidates: Vec<TempoCandidate>,
    pub raw_bpm: f64,
    pub snapped: bool,
    pub drift_share: f32,
    pub window_dev_ms: Vec<f32>,
    pub downbeat_scores: [f32; 4],
    /// Per beat position (0..4) the downbeat features (see `DB_WEIGHTS`).
    pub downbeat_feats: Vec<Vec<f32>>,
    /// On-beat vs off-beat comb values: [low_on, low_off, all_on, all_off, mid_on, mid_off].
    /// …then the mid (clap) band and low band at half-beat steps over two beats:
    /// [mid φ, mid φ+P, mid φ+P/2, mid φ+3P/2, low φ, low φ+P, low φ+P/2, low φ+3P/2].
    pub onoff: Vec<f32>,
    /// Share of the tempo-following beats on the constant grid (0 = not computed).
    pub dp_ratio: f32,
    /// Local tempo spread of the tempo-following beats (0 = not computed).
    pub ibi_spread: f32,
    /// Lag-1 autocorrelation of the windows' tempos (smooth drift ≈ 1).
    pub ibi_smooth: f32,
    /// The fold peak was judged an off-beat and the grid moved by half a beat.
    pub flipped: bool,
}

pub struct GridResult {
    pub grid: BeatGrid,
    pub debug: GridDebug,
}

/// Prior over tempo inside the allowed range (log-normal, centred at the range's geometric mean
/// pulled toward 125 BPM, the library's mode).
fn prior(b: f64, lo: f64, hi: f64) -> f32 {
    let centre = ((lo * hi).sqrt() * 125.0).sqrt();
    let z = (b / centre).log2() / 0.55;
    (-0.5 * z * z).exp() as f32
}

pub fn estimate_grid(nov: &Novelty, duration: f64, bpm_min: f64, bpm_max: f64, mode: GridMode) -> Option<GridResult> {
    let env = grid_env(nov);
    let n = env.len();
    if n < (8.0 * nov.rate) as usize {
        return None;
    }
    let (lo, hi) = (bpm_min.max(30.0), bpm_max.max(bpm_min.max(30.0) * 1.5));
    let sal = salience(&env, nov.rate);
    if sal.is_empty() {
        return None;
    }
    // Octave-folded salience inside the range.
    let sal_at = |b: f64| -> f32 {
        let i = ((b - 40.0) / 0.25).round();
        if i < 0.0 || i as usize >= sal.len() {
            0.0
        } else {
            sal[i as usize].1
        }
    };
    let mut cands: Vec<TempoCandidate> = vec![];
    let mut b = lo;
    while b <= hi {
        let s = sal_at(b).max(0.0) * prior(b, lo, hi);
        cands.push(TempoCandidate { bpm: b, score: s });
        b += 0.25;
    }
    // local maxima, best first
    let mut peaks: Vec<TempoCandidate> = (0..cands.len())
        .filter(|&i| {
            let l = if i > 0 { cands[i - 1].score } else { f32::MIN };
            let r = if i + 1 < cands.len() { cands[i + 1].score } else { f32::MIN };
            cands[i].score >= l && cands[i].score >= r && cands[i].score > 0.0
        })
        .map(|i| cands[i].clone())
        .collect();
    peaks.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap());
    peaks.truncate(5);
    let coarse = peaks.first().map(|c| c.bpm).unwrap_or(120.0);

    // Fine search by fold sharpness.
    let full = 0..n;
    let score_at = |b: f64| fold(&env, nov, 60.0 / b, full.clone());
    let mut best = (coarse, f32::MIN, 0.0);
    let mut b = coarse * 0.985;
    while b <= coarse * 1.015 {
        let (s, ph, _) = score_at(b);
        if s > best.1 {
            best = (b, s, ph);
        }
        b += 0.02;
    }
    let c = best.0;
    let mut b = c - 0.03;
    while b <= c + 0.03 {
        let (s, ph, _) = score_at(b);
        if s > best.1 {
            best = (b, s, ph);
        }
        b += 0.002;
    }
    let raw_bpm = best.0;
    // Snap to whole / half BPM when it costs (almost) nothing.
    let mut bpm = raw_bpm;
    let mut phase = best.2;
    let mut snapped = false;
    for step in [1.0, 0.5] {
        let r = (raw_bpm / step).round() * step;
        if (r - raw_bpm).abs() <= 0.06 {
            let (s, ph, _) = score_at(r);
            if s >= 0.97 * best.1 {
                bpm = r;
                phase = ph;
                snapped = true;
                break;
            }
        }
    }
    let period = 60.0 / bpm;
    let half = |p: f64| p + period / 2.0;
    let mut onoff = vec![
        comb(&nov.low, nov, period, phase),
        comb(&nov.low, nov, period, half(phase)),
        comb(&nov.all, nov, period, phase),
        comb(&nov.all, nov, period, half(phase)),
        comb(&nov.mid, nov, period, phase),
        comb(&nov.mid, nov, period, half(phase)),
    ];
    for e in [&nov.mid, &nov.low] {
        for k in [0.0, 1.0, 0.5, 1.5] {
            onoff.push(comb(e, nov, 2.0 * period, phase + k * period));
        }
    }

    // On-beat or off-beat? The fold peak can be the off-beat (hats, offbeat bass). Fitted on the
    // library against rekordbox (fixes about a third of the off-beat grids, cross-validated).
    let lr = |a: f32, b: f32| ((a + 1e-4) / (b + 1e-4)).ln();
    let o = &onoff;
    let keep = 0.5 * lr(o[0], o[1])
        + 2.0 * lr(o[2], o[3])
        + 0.5 * lr(o[10].max(o[11]), o[12].max(o[13]))
        + 0.25 * lr((o[6] - o[7]).abs(), (o[8] - o[9]).abs() + 1e-3);
    let flipped = keep < 0.0;
    if flipped {
        phase = refine_phase(&env, nov, period, phase + period / 2.0, 0.015);
    }

    // Dynamic check: phase of 16-beat windows against the constant grid.
    let win = (16.0 * period * nov.rate) as usize;
    let hop = win / 2;
    let mut devs = vec![];
    let mut strong = 0usize;
    let mut drifting = 0usize;
    if win > 0 {
        let mut a = 0;
        let global_strength = best.1;
        while a + win <= n {
            let (s, ph, _) = fold(&env, nov, period, a..a + win);
            let mut d = ph - phase;
            if d > period / 2.0 {
                d -= period;
            }
            if d < -period / 2.0 {
                d += period;
            }
            if s > 0.5 * global_strength {
                strong += 1;
                if d.abs() > 0.025 {
                    drifting += 1;
                }
                devs.push((d * 1000.0) as f32);
            }
            a += hop;
        }
    }
    let drift_share = if strong > 0 { drifting as f32 / strong as f32 } else { 0.0 };
    let constant_beats = || {
        let mut v = vec![];
        let mut t = phase;
        while t < duration {
            v.push(t);
            t += period;
        }
        v
    };
    // Dynamic only when a tempo-following beat track explains the onsets clearly better than the
    // constant grid (most "drift" in constant tracks is breakdowns with off-grid onsets).
    let mut dp_ratio = 0f32;
    let mut ibi_spread = 0f32;
    let mut ibi_smooth = 0f32;
    let mut dynamic = false;
    let mut beats: Vec<f64> = match mode {
        GridMode::Constant => constant_beats(),
        GridMode::Dynamic => {
            dynamic = true;
            dp_beats(&env, nov, period)
        }
        GridMode::Auto => {
            if strong >= 4 && drift_share > 0.25 {
                let dp = dp_beats(&env, nov, period);
                let cb = constant_beats();
                // share of the tempo-following beats that sit on the constant grid (±20 ms)
                let on_grid = dp
                    .iter()
                    .filter(|&&t| {
                        let d = (t - phase).rem_euclid(period);
                        d.min(period - d) <= 0.020
                    })
                    .count() as f32
                    / dp.len().max(1) as f32;
                dp_ratio = on_grid;
                // does the tempo itself move? median inter-beat interval of 16-beat windows
                let ibi: Vec<f64> = dp.windows(2).map(|w| w[1] - w[0]).collect();
                let meds: Vec<f64> = ibi
                    .chunks(16)
                    .filter(|c| c.len() >= 8)
                    .map(|c| {
                        let mut v = c.to_vec();
                        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
                        v[v.len() / 2]
                    })
                    .collect();
                if meds.len() >= 4 {
                    let mut sorted = meds.clone();
                    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
                    let q = |p: f64| sorted[((sorted.len() - 1) as f64 * p).round() as usize];
                    ibi_spread = ((q(0.9) - q(0.1)) / q(0.5)) as f32;
                    // smooth drift (live playing, ramps) vs a tracker hopping between patterns:
                    // lag-1 autocorrelation of the window tempos
                    let m = meds.iter().sum::<f64>() / meds.len() as f64;
                    let var: f64 = meds.iter().map(|x| (x - m).powi(2)).sum();
                    let cov: f64 = meds.windows(2).map(|w| (w[0] - m) * (w[1] - m)).sum();
                    ibi_smooth = if var > 0.0 { (cov / var) as f32 } else { 0.0 };
                }
                if on_grid < DP_ON_GRID && ibi_spread > IBI_SPREAD && ibi_smooth > IBI_SMOOTH {
                    dynamic = true;
                    dp
                } else {
                    cb
                }
            } else {
                constant_beats()
            }
        }
    };
    if beats.len() < 8 {
        return None;
    }
    // Downbeat phase on the beat list.
    let (db_phase, db_scores, db_feats) = downbeat_phase(nov, &beats);
    let markers = if dynamic {
        fit_markers(&beats, db_phase, 0.010)
    } else {
        let first = phase.rem_euclid(period);
        // beat index of `first` relative to the beat list (beats[0] == first here)
        vec![TempoMarker { time: first, bpm, beat_in_bar: bar_pos(0, db_phase), flags: 0 }]
    };
    if dynamic {
        beats.retain(|&t| t >= 0.0);
    }
    let first_downbeat = beats.get(db_phase).copied().unwrap_or(phase);
    let confidence = {
        let ratio = (best.1 / (env.iter().sum::<f32>() / n as f32 + 1e-6)).min(4.0) / 4.0;
        (ratio * (1.0 - 0.5 * drift_share)).clamp(0.0, 1.0)
    };
    let main_bpm = if dynamic { median_bpm(&markers, duration) } else { bpm };
    let grid = BeatGrid {
        bpm: main_bpm,
        markers,
        dynamic,
        first_downbeat,
        beats_per_bar: 4,
        confidence,
        source: GridSource::Analyzed,
        locked: false,
    };
    Some(GridResult {
        grid,
        debug: GridDebug {
            candidates: peaks,
            raw_bpm,
            snapped,
            drift_share,
            window_dev_ms: devs,
            downbeat_scores: db_scores,
            downbeat_feats: db_feats.iter().map(|r| r.to_vec()).collect(),
            onoff,
            dp_ratio,
            ibi_spread,
            ibi_smooth,
            flipped,
        },
    })
}

/// Bar position (1..=4) of beat `i` when beat `db_phase` is a downbeat.
fn bar_pos(i: usize, db_phase: usize) -> u8 {
    (((i as i64 - db_phase as i64).rem_euclid(4)) + 1) as u8
}

fn median_bpm(markers: &[TempoMarker], duration: f64) -> f64 {
    // duration-weighted median
    let mut v: Vec<(f64, f64)> = markers
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let end = markers.get(i + 1).map(|n| n.time).unwrap_or(duration);
            (m.bpm, (end - m.time).max(0.0))
        })
        .collect();
    v.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    let total: f64 = v.iter().map(|x| x.1).sum();
    let mut acc = 0.0;
    for (b, w) in &v {
        acc += w;
        if acc >= total / 2.0 {
            return *b;
        }
    }
    v.last().map(|x| x.0).unwrap_or(120.0)
}

/// Ellis (2007) dynamic-programming beat tracker on the novelty, tempo prior `period` (s).
fn dp_beats(env: &[f32], nov: &Novelty, period: f64) -> Vec<f64> {
    let n = env.len();
    let p = period * nov.rate;
    let mean = env.iter().sum::<f32>() / n as f32;
    let sd = (env.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / n as f32).sqrt().max(1e-6);
    let o: Vec<f32> = env.iter().map(|x| x / sd).collect();
    let tight = 100f32;
    let lo = (p * 0.5).round() as usize;
    let hi = (p * 2.0).round() as usize;
    let pen: Vec<f32> = (0..=hi).map(|d| if d < lo { f32::MIN } else { -tight * ((d as f64 / p).ln() as f32).powi(2) }).collect();
    let mut score = vec![0f32; n];
    let mut back = vec![usize::MAX; n];
    for i in 0..n {
        let mut best = (0f32, usize::MAX);
        if i >= lo {
            let a = i.saturating_sub(hi);
            for j in a..=i - lo {
                let s = score[j] + pen[i - j];
                if s > best.0 {
                    best = (s, j);
                }
            }
        }
        score[i] = o[i] + best.0;
        back[i] = best.1;
    }
    // end: best score in the last period
    let tail = n.saturating_sub(p.ceil() as usize);
    let mut end = tail;
    for i in tail..n {
        if score[i] > score[end] {
            end = i;
        }
    }
    let mut idx = vec![end];
    while let Some(&b) = idx.last() {
        let prev = back[b];
        if prev == usize::MAX {
            break;
        }
        idx.push(prev);
    }
    idx.reverse();
    // sub-frame refinement
    let mut beats: Vec<f64> = idx
        .iter()
        .map(|&i| {
            let l = if i > 0 { env[i - 1] } else { env[i] };
            let r = if i + 1 < n { env[i + 1] } else { env[i] };
            nov.time(i) + parabolic(l, env[i], r) as f64 / nov.rate
        })
        .collect();
    // extend backwards to the start with the first interval
    if beats.len() >= 2 {
        let d = beats[1] - beats[0];
        while beats[0] - d > -d * 0.5 && beats[0] - d >= 0.0 {
            beats.insert(0, beats[0] - d);
        }
    }
    beats
}

/// Greedy piecewise-constant tempo fit: each marker sits on a beat and its tempo (least squares,
/// anchored at the marker) predicts every beat of its segment within `tol`.
fn fit_markers(beats: &[f64], db_phase: usize, tol: f64) -> Vec<TempoMarker> {
    let anchored = |b: &[f64]| -> f64 {
        let (mut num, mut den) = (0.0, 0.0);
        for (k, &t) in b.iter().enumerate() {
            num += k as f64 * (t - b[0]);
            den += (k * k) as f64;
        }
        if den > 0.0 {
            num / den
        } else {
            0.5
        }
    };
    let mut markers = vec![];
    let mut s = 0usize;
    let n = beats.len();
    while s + 1 < n {
        let mut good = s + 1;
        let mut e = s + 2;
        while e < n {
            let p = anchored(&beats[s..=e]);
            if !(s..=e).all(|i| (beats[s] + (i - s) as f64 * p - beats[i]).abs() <= tol) {
                break;
            }
            good = e;
            e += 1;
        }
        let p = anchored(&beats[s..=good]);
        markers.push(TempoMarker { time: beats[s], bpm: 60.0 / p, beat_in_bar: bar_pos(s, db_phase), flags: 0 });
        if good >= n - 1 {
            break;
        }
        s = good;
    }
    if markers.is_empty() && !beats.is_empty() {
        markers.push(TempoMarker { time: beats[0], bpm: 120.0, beat_in_bar: bar_pos(0, db_phase), flags: 0 });
    }
    markers
}

/// Per-beat audio evidence for the bar line (shared by [`downbeat_phase`] and SBT's fused bar
/// phase, `sbt::downbeats`).
pub(crate) struct BeatFeats {
    /// Change of the three band energies (dB) across the beat: the 4 beats before vs the 4 from it.
    pub change: Vec<f32>,
    /// Low-band (kick) onset strength on the beat.
    pub lowon: Vec<f32>,
    /// Clap/snare-band onset strength on the beat.
    pub midon: Vec<f32>,
    /// Loudness of the beat (dB, sum of the bands).
    pub loud: Vec<f32>,
}

pub(crate) fn beat_feats(nov: &Novelty, beats: &[f64]) -> BeatFeats {
    let nb = beats.len();
    // per-beat band energies in dB and low onset strength
    let mut feat = vec![[0f32; 3]; nb];
    let mut lowon = vec![0f32; nb];
    for j in 0..nb {
        let a = nov.frame(beats[j]).max(0.0) as usize;
        let z = if j + 1 < nb { nov.frame(beats[j + 1]).max(0.0) as usize } else { a + 1 };
        let z = z.min(nov.bands.len());
        if a >= z {
            continue;
        }
        let mut e = [0f32; 3];
        for f in a..z {
            for c in 0..3 {
                e[c] += nov.bands[f][c];
            }
        }
        for c in 0..3 {
            feat[j][c] = 10.0 * (e[c] / (z - a) as f32 + 1e-10).log10();
        }
        let c = a.min(nov.low.len().saturating_sub(1));
        let lo = c.saturating_sub(2);
        let hi = (c + 3).min(nov.low.len());
        lowon[j] = nov.low[lo..hi].iter().fold(0f32, |m, &x| m.max(x));
    }
    let mut change = vec![0f32; nb];
    for j in 4..nb.saturating_sub(4) {
        let mut d2 = 0f32;
        for c in 0..3 {
            let before: f32 = (j - 4..j).map(|k| feat[k][c]).sum::<f32>() / 4.0;
            let after: f32 = (j..j + 4).map(|k| feat[k][c]).sum::<f32>() / 4.0;
            d2 += (after - before).powi(2);
        }
        change[j] = d2.sqrt();
    }
    // mid-band (clap/snare) onset on each beat
    let mut midon = vec![0f32; nb];
    let mut loud = vec![0f32; nb];
    for j in 0..nb {
        let c = (nov.frame(beats[j]).max(0.0) as usize).min(nov.mid.len().saturating_sub(1));
        let lo = c.saturating_sub(2);
        let hi = (c + 3).min(nov.mid.len());
        midon[j] = nov.mid[lo..hi].iter().fold(0f32, |m, &x| m.max(x));
        loud[j] = 10.0 * (feat[j].iter().map(|d| 10f32.powf(d / 10.0)).sum::<f32>() + 1e-10).log10();
    }
    BeatFeats { change, lowon, midon, loud }
}

/// Which beat (0..4) of `beats` is the first downbeat. Section changes land on bar starts: score
/// each of the 4 positions by how much the band energies change across it (4 beats before vs
/// after), plus how strong the low-band onset is on it.
fn downbeat_phase(nov: &Novelty, beats: &[f64]) -> (usize, [f32; 4], [[f32; DB_FEATS]; 4]) {
    let BeatFeats { change, lowon, midon, loud } = beat_feats(nov, beats);
    let pf = position_feats(&change, &lowon, &midon, &loud, 4);
    let mut f = [[0f32; DB_FEATS]; 4];
    f.copy_from_slice(&pf);
    let mut scores = [0f32; 4];
    for p in 0..4 {
        scores[p] = position_score(&f[p]);
    }
    let best = (0..4).fold(0, |b, p| if scores[p] > scores[b] { p } else { b });
    (best, scores, f)
}

/// The weighted downbeat score of one bar position's features.
pub(crate) fn position_score(f: &[f32; DB_FEATS]) -> f32 {
    (0..DB_FEATS).map(|k| DB_WEIGHTS[k] * f[k]).sum()
}

/// The downbeat features (see `DB_WEIGHTS`) of each of the `bpb` bar positions of a stretch of
/// beats: position p = the beats p, p + bpb, … of the slices. The clap-on-2-and-4 feature is only
/// defined for 4 beats per bar (0 otherwise).
pub(crate) fn position_feats(change: &[f32], lowon: &[f32], midon: &[f32], loud: &[f32], bpb: usize) -> Vec<[f32; DB_FEATS]> {
    let nb = change.len();
    let thr = percentile(change, 0.75);
    let low_mean = lowon.iter().sum::<f32>() / nb.max(1) as f32 + 1e-6;
    let mid_mean = midon.iter().sum::<f32>() / nb.max(1) as f32 + 1e-6;
    let change_mean = change.iter().sum::<f32>() / nb.max(1) as f32 + 1e-6;
    let mut f = vec![[0f32; DB_FEATS]; bpb];
    let mut counts = vec![0f32; bpb];
    for j in 0..nb {
        let p = j % bpb;
        f[p][0] += (change[j] - thr).max(0.0) / change_mean;
        f[p][1] += lowon[j] / low_mean;
        if bpb == 4 && j + 3 < nb {
            f[p][2] += (midon[j + 1] + midon[j + 3] - midon[j] - midon[j + 2]) / mid_mean;
        }
        counts[p] += 1.0;
    }
    for p in 0..bpb {
        for k in 0..3 {
            f[p][k] /= counts[p].max(1.0);
        }
    }
    // the track's first strong beat, and its biggest change, tend to be downbeats
    let loud_ref = percentile(loud, 0.9);
    if let Some(j) = loud.iter().position(|&l| l > loud_ref - 15.0) {
        f[j % bpb][3] = 1.0;
    }
    if let Some((j, _)) = change.iter().enumerate().max_by(|a, b| a.1.partial_cmp(b.1).unwrap()) {
        f[j % bpb][4] = 1.0;
    }
    if let Some(j) = loud.iter().position(|&l| l > loud_ref - 25.0) {
        f[j % bpb][5] = 1.0;
    }
    if let Some(j) = lowon.iter().position(|&l| l > low_mean) {
        f[j % bpb][6] = 1.0;
    }
    if let Some(j) = loud.iter().position(|&l| l > loud_ref - 8.0) {
        f[j % bpb][7] = 1.0;
    }
    f
}

pub(crate) const DB_FEATS: usize = 8;
/// Weights of the downbeat features [section change, kick onset, clap on 2 & 4, first beat within
/// 15 dB of the loud part, biggest change, first beat within 25 dB, first kick, first beat within
/// 8 dB]. Fitted on 745 library tracks against rekordbox's downbeats (≈ 83 % of tracks right,
/// split-half holdout 81–83 %).
pub(crate) const DB_WEIGHTS: [f32; DB_FEATS] = [1.0, 1.0, 0.25, 0.5, 0.5, 0.5, 0.5, 0.0];

#[cfg(test)]
mod tests {
    use super::*;

    pub fn clicks(sr: f64, bpm: f64, offset: f64, secs: f64) -> Vec<f32> {
        let n = (sr * secs) as usize;
        let mut x = vec![0f32; n];
        let p = 60.0 / bpm;
        let mut t = offset;
        let mut k = 0;
        while t < secs {
            let i0 = (t * sr).round() as usize;
            let amp = if k % 4 == 0 { 1.0 } else { 0.6 };
            for i in 0..(0.03 * sr) as usize {
                if i0 + i < n {
                    let tt = i as f64 / sr;
                    x[i0 + i] += amp * ((2.0 * std::f64::consts::PI * 60.0 * tt).sin() * (-tt / 0.01).exp()) as f32
                        + 0.3 * amp * (((i * 7919) % 101) as f32 / 50.0 - 1.0) * (-tt / 0.002).exp() as f32;
                }
            }
            t += p;
            k += 1;
        }
        x
    }

    #[test]
    fn tempo_ramp_goes_dynamic() {
        let sr = 11025.0;
        let secs = 90.0;
        let n = (sr * secs) as usize;
        let mut x = vec![0f32; n];
        // 118 → 126 BPM linear ramp
        let mut t = 0.3;
        let mut k = 0;
        while t < secs - 0.1 {
            let i0 = (t * sr) as usize;
            for i in 0..(0.03 * sr) as usize {
                let tt = i as f64 / sr;
                if i0 + i < n {
                    x[i0 + i] += ((2.0 * std::f64::consts::PI * 60.0 * tt).sin() * (-tt / 0.01).exp()) as f32
                        * if k % 4 == 0 { 1.0 } else { 0.6 };
                }
            }
            let bpm = 116.0 + 10.0 * t / secs;
            t += 60.0 / bpm;
            k += 1;
        }
        let nov = novelty(&x, sr);
        let r = estimate_grid(&nov, secs, 70.0, 180.0, GridMode::Auto).unwrap();
        eprintln!("dynamic {} markers {} on-grid {} spread {} smooth {}", r.grid.dynamic, r.grid.markers.len(), r.debug.dp_ratio, r.debug.ibi_spread, r.debug.ibi_smooth);
        assert!(r.grid.dynamic);
        let b = r.grid.beats(secs);
        // the beat near 60 s is where the clicks are (within 10 ms)
        let mut t = 0.3;
        while t < 60.0 {
            t += 60.0 / (116.0 + 10.0 * t / secs);
        }
        let near = b.iter().map(|x| x.time - t).min_by(|a, c| a.abs().partial_cmp(&c.abs()).unwrap()).unwrap();
        eprintln!("markers {:?}", r.grid.markers);
        assert!(near.abs() < 0.015, "nearest beat to {t} is {near}");
    }

    #[test]
    fn click_calibration() {
        let sr = 11025.0;
        let x = clicks(sr, 128.0, 0.25, 60.0);
        let nov = novelty(&x, sr);
        let g = estimate_grid(&nov, 60.0, 70.0, 180.0, GridMode::Constant).unwrap().grid;
        let err = g.markers[0].time - (0.25 - CONVENTION);
        eprintln!("bpm {} first {} err {:.4}", g.bpm, g.markers[0].time, err);
        assert!((g.bpm - 128.0).abs() < 0.01);
        assert!(err.abs() < 0.004, "phase error {err}");
    }
}
