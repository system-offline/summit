//! Frame features for the vocal detectors: one cheap pass at ~15 kHz.
//!
//! The track is box-decimated to ~15 kHz (3-sample mean at 44.1/48 kHz; the features never look
//! above 7 kHz, so the crude low-pass is enough), split into mid and side, and cut into 512-sample
//! frames with a 256 hop (17.4 ms at 44.1 kHz). Per frame: band energies, a short cepstrum, vocal-band
//! flatness / flux / stability, side-to-mid ratio, and the normalised autocorrelation peak (voicing)
//! with its pitch. Everything is computed on the mid signal except the side ratio.

use realfft::RealFftPlanner;

pub const N_FFT: usize = 512;
pub const HOP: usize = 256;
pub const BINS: usize = N_FFT / 2 + 1;
pub const N_BANDS: usize = 16;
pub const N_CEPS: usize = 8;
/// Per-frame base features (see [`Base::names`]).
pub const N_BASE: usize = 1 + N_BANDS + N_CEPS + 10;

/// The decimated mid / side signals.
pub struct Decimated {
    pub fs: f32,
    pub mid: Vec<f32>,
    pub side: Vec<f32>,
    /// Decimation factor (frames of the source per decimated sample).
    pub factor: usize,
}

/// Mean of `factor` frames (a crude low-pass, plenty for features below 7 kHz) into mid and side.
pub fn decimate(samples: &[f32], channels: usize, sample_rate: u32) -> Decimated {
    let ch = channels.max(1);
    let factor = ((sample_rate as f32 / 15_000.0).round() as usize).max(1);
    let frames = samples.len() / ch;
    let n = frames / factor;
    let mut mid = Vec::with_capacity(n);
    let mut side = Vec::with_capacity(n);
    let inv = 1.0 / factor as f32;
    for i in 0..n {
        let (mut m, mut s) = (0f32, 0f32);
        for f in 0..factor {
            let k = (i * factor + f) * ch;
            if ch >= 2 {
                let (l, r) = (samples[k], samples[k + 1]);
                m += 0.5 * (l + r);
                s += 0.5 * (l - r);
            } else {
                m += samples[k];
            }
        }
        mid.push(m * inv);
        side.push(s * inv);
    }
    Decimated { fs: sample_rate as f32 / factor as f32, mid, side, factor }
}

/// Power spectra (|X|², BINS per frame) of a signal, Hann window.
pub fn power_frames(x: &[f32]) -> Vec<f32> {
    let n = if x.len() >= N_FFT { (x.len() - N_FFT) / HOP + 1 } else { 0 };
    let mut out = vec![0f32; n * BINS];
    if n == 0 {
        return out;
    }
    let win: Vec<f32> = (0..N_FFT).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / N_FFT as f32).cos()).collect();
    let mut planner = RealFftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(N_FFT);
    let mut buf = fft.make_input_vec();
    let mut spec = fft.make_output_vec();
    let mut scratch = fft.make_scratch_vec();
    for t in 0..n {
        let s = &x[t * HOP..t * HOP + N_FFT];
        for i in 0..N_FFT {
            buf[i] = s[i] * win[i];
        }
        let _ = fft.process_with_scratch(&mut buf, &mut spec, &mut scratch);
        let o = &mut out[t * BINS..(t + 1) * BINS];
        for (k, c) in spec.iter().enumerate() {
            o[k] = c.re * c.re + c.im * c.im;
        }
    }
    out
}

/// Voicing per frame: the normalised autocorrelation peak for pitches 80–800 Hz (from the power
/// spectrum, so it costs one inverse FFT a frame) and that pitch in Hz (0 when unvoiced).
pub fn voicing(power: &[f32], fs: f32) -> (Vec<f32>, Vec<f32>) {
    let n = power.len() / BINS;
    let mut planner = RealFftPlanner::<f32>::new();
    let ifft = planner.plan_fft_inverse(N_FFT);
    let mut spec = ifft.make_input_vec();
    let mut acf = ifft.make_output_vec();
    let mut scratch = ifft.make_scratch_vec();
    let lag_min = (fs / 800.0).floor().max(2.0) as usize;
    let lag_max = ((fs / 80.0).ceil() as usize).min(N_FFT / 2 - 2);
    // the Hann window's own autocorrelation (Boersma 1993: r_x(l) ≈ r_xw(l) / r_w(l))
    let win: Vec<f32> = (0..N_FFT).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / N_FFT as f32).cos()).collect();
    let w0: f32 = win.iter().map(|w| w * w).sum();
    let wacf: Vec<f32> = (0..N_FFT / 2).map(|l| (0..N_FFT - l).map(|i| win[i] * win[i + l]).sum::<f32>() / w0).collect();
    let (mut v, mut f0) = (vec![0f32; n], vec![0f32; n]);
    for t in 0..n {
        let p = &power[t * BINS..(t + 1) * BINS];
        // below ~140 Hz out (kick and bass would own the ACF); the rest as is
        for (k, c) in spec.iter_mut().enumerate() {
            let w = if k < 5 { 0.0 } else { p[k] };
            *c = realfft::num_complex::Complex::new(w, 0.0);
        }
        let _ = ifft.process_with_scratch(&mut spec, &mut acf, &mut scratch);
        let a0 = acf[0];
        if a0 <= 1e-12 {
            continue;
        }
        let (mut best, mut lag) = (0f32, 0usize);
        for l in lag_min..=lag_max {
            let r = acf[l] / a0 / wacf[l].max(0.05);
            if r > best && acf[l] >= acf[l - 1] && acf[l] >= acf[l + 1] {
                best = r;
                lag = l;
            }
        }
        v[t] = best.clamp(0.0, 1.0);
        if lag > 0 {
            let d = crate::dsp::parabolic(acf[lag - 1], acf[lag], acf[lag + 1]);
            f0[t] = fs / (lag as f32 + d);
        }
    }
    (v, f0)
}

/// Band edges (bins) of the 16 log-spaced bands, 90 Hz – 7 kHz.
fn band_edges(fs: f32) -> [usize; N_BANDS + 1] {
    let mut e = [0usize; N_BANDS + 1];
    let (lo, hi) = (90f32.ln(), 7000f32.min(fs * 0.47).ln());
    for (i, x) in e.iter_mut().enumerate() {
        let f = (lo + (hi - lo) * i as f32 / N_BANDS as f32).exp();
        *x = ((f / fs * N_FFT as f32).round() as usize).clamp(1, BINS - 1);
    }
    for i in 1..=N_BANDS {
        if e[i] <= e[i - 1] {
            e[i] = (e[i - 1] + 1).min(BINS - 1);
        }
    }
    e
}

fn db(x: f32) -> f32 {
    10.0 * (x + 1e-10).log10()
}

/// The per-frame base features of a track (frame-major, N_BASE each), plus the frame energy (dB)
/// and voicing, which the stem detector uses directly.
pub struct Base {
    pub n: usize,
    pub hop_s: f64,
    pub x: Vec<f32>,
    pub energy_db: Vec<f32>,
    pub voicing: Vec<f32>,
    pub f0: Vec<f32>,
}

impl Base {
    pub fn names() -> Vec<String> {
        let mut v = vec!["energy".to_string()];
        v.extend((0..N_BANDS).map(|i| format!("band{i}")));
        v.extend((1..=N_CEPS).map(|i| format!("cep{i}")));
        v.extend(["flat", "vband", "side", "voicing", "logf0", "flux", "stab", "hf", "f0jump", "dcep"].map(String::from));
        v
    }
    pub fn row(&self, t: usize) -> &[f32] {
        &self.x[t * N_BASE..(t + 1) * N_BASE]
    }
}

/// Base features from decimated audio. `with_side` = false skips the side spectrum (stems).
pub fn base(d: &Decimated, with_side: bool) -> Base {
    let (pm, ps) = if with_side {
        let q = crate::qos::current(); // [r35] not inherited: ran beside the UI while the analysis was in the background
        std::thread::scope(|sc| {
            let h = sc.spawn(|| {
                crate::qos::set(q);
                power_frames(&d.side)
            });
            let pm = power_frames(&d.mid);
            (pm, h.join().unwrap_or_default())
        })
    } else {
        (power_frames(&d.mid), Vec::new())
    };
    let n = pm.len() / BINS;
    let (voi, f0) = voicing(&pm, d.fs);
    let fs = d.fs;
    let edges = band_edges(fs);
    let bin = |hz: f32| ((hz / fs * N_FFT as f32).round() as usize).clamp(1, BINS - 1);
    let (v0, v1, h1) = (bin(300.0), bin(3400.0), bin(7000.0f32.min(fs * 0.47)));
    let mut x = vec![0f32; n * N_BASE];
    let mut energy = vec![0f32; n];
    let mut bands = [0f32; N_BANDS];
    let mut prev_log: Vec<Vec<f32>> = vec![vec![0f32; v1 - v0]; 3];
    let mut prev_pow = vec![0f32; v1 - v0];
    let mut prev_cep = [0f32; N_CEPS];
    // DCT-II basis for the cepstrum
    let dct: Vec<f32> = (1..=N_CEPS)
        .flat_map(|c| (0..N_BANDS).map(move |b| (std::f32::consts::PI * c as f32 * (b as f32 + 0.5) / N_BANDS as f32).cos()))
        .collect();
    for t in 0..n {
        let p = &pm[t * BINS..(t + 1) * BINS];
        let tot: f32 = p[edges[0]..edges[N_BANDS]].iter().sum();
        let e = db(tot);
        energy[t] = e;
        for b in 0..N_BANDS {
            let s: f32 = p[edges[b]..edges[b + 1]].iter().sum();
            bands[b] = db(s / (edges[b + 1] - edges[b]) as f32);
        }
        let mean_b = bands.iter().sum::<f32>() / N_BANDS as f32;
        let o = &mut x[t * N_BASE..(t + 1) * N_BASE];
        o[0] = e;
        for b in 0..N_BANDS {
            o[1 + b] = bands[b] - mean_b;
        }
        for c in 0..N_CEPS {
            let mut s = 0f32;
            for b in 0..N_BANDS {
                s += dct[c * N_BANDS + b] * bands[b];
            }
            o[1 + N_BANDS + c] = s / N_BANDS as f32;
        }
        let k = 1 + N_BANDS + N_CEPS;
        // formant motion: how fast the spectral envelope changes (syllables), from the cepstrum
        let mut dc = 0f32;
        for c in 0..N_CEPS {
            dc += (o[1 + N_BANDS + c] - prev_cep[c]).abs();
            prev_cep[c] = o[1 + N_BANDS + c];
        }
        o[k + 9] = if t > 0 { dc.min(30.0) } else { 0.0 };
        // vocal band (300–3400 Hz): flatness, share of the energy, side/mid, flux, stability
        let vb = &p[v0..v1];
        let vsum: f32 = vb.iter().sum::<f32>() + 1e-10;
        let lmean = vb.iter().map(|&v| (v + 1e-10).ln()).sum::<f32>() / vb.len() as f32;
        o[k] = db(lmean.exp() / (vsum / vb.len() as f32)); // flatness, dB (0 = noise, very negative = tonal)
        o[k + 1] = db(vsum) - e;
        o[k + 2] = if with_side {
            let s: f32 = ps[t * BINS + v0..t * BINS + v1].iter().sum();
            (db(s) - db(vsum)).clamp(-40.0, 10.0)
        } else {
            0.0
        };
        o[k + 3] = voi[t];
        o[k + 4] = if f0[t] > 0.0 { (f0[t] / 200.0).log2() } else { 0.0 };
        let mut flux = 0f32;
        for (i, &v) in vb.iter().enumerate() {
            let d = v - prev_pow[i];
            if d > 0.0 {
                flux += d;
            }
            prev_pow[i] = v;
        }
        o[k + 5] = (flux / vsum).min(4.0);
        // stability: correlation of the log spectrum with 3 frames ago (sustained tones ≈ 1, hits ≈ 0)
        let cur: Vec<f32> = vb.iter().map(|&v| db(v)).collect();
        let old = &prev_log[t % 3];
        let (ma, mb) = (cur.iter().sum::<f32>() / cur.len() as f32, old.iter().sum::<f32>() / old.len() as f32);
        let (mut sab, mut saa, mut sbb) = (0f32, 0f32, 0f32);
        for i in 0..cur.len() {
            let (a, b) = (cur[i] - ma, old[i] - mb);
            sab += a * b;
            saa += a * a;
            sbb += b * b;
        }
        o[k + 6] = if t >= 3 && saa > 0.0 && sbb > 0.0 { sab / (saa * sbb).sqrt() } else { 0.0 };
        prev_log[t % 3] = cur;
        let hs: f32 = p[v1..h1].iter().sum();
        o[k + 7] = db(hs) - e;
        // pitch movement: semitones between voiced neighbours (vibrato / glides vs. steady synths)
        o[k + 8] = if t > 0 && f0[t] > 0.0 && f0[t - 1] > 0.0 && voi[t] > 0.6 && voi[t - 1] > 0.6 {
            (12.0 * (f0[t] / f0[t - 1]).log2()).abs().min(3.0)
        } else {
            0.0
        };
    }
    // energy relative to the track's loud frames (so a quiet master and a loud one look alike)
    let p90 = crate::dsp::percentile(&energy, 0.9);
    for t in 0..n {
        x[t * N_BASE] = (energy[t] - p90).max(-60.0);
    }
    let hop_s = HOP as f64 * d.factor as f64 / (d.fs as f64 * d.factor as f64);
    Base { n, hop_s, x, energy_db: energy, voicing: voi, f0 }
}

/// Context window, frames each side (±0.4 s).
pub const CTX: usize = 23;
/// Model input per frame: mean and standard deviation of every base feature over the context window.
pub const N_IN: usize = 2 * N_BASE;

/// Mean and std of each base feature over ±CTX frames (prefix sums: O(frames × features)).
pub fn context(b: &Base) -> Vec<f32> {
    let n = b.n;
    let mut out = vec![0f32; n * N_IN];
    if n == 0 {
        return out;
    }
    let mut s1 = vec![0f64; (n + 1) * N_BASE];
    let mut s2 = vec![0f64; (n + 1) * N_BASE];
    for t in 0..n {
        for j in 0..N_BASE {
            let v = b.x[t * N_BASE + j] as f64;
            s1[(t + 1) * N_BASE + j] = s1[t * N_BASE + j] + v;
            s2[(t + 1) * N_BASE + j] = s2[t * N_BASE + j] + v * v;
        }
    }
    for t in 0..n {
        let a = t.saturating_sub(CTX);
        let e = (t + CTX + 1).min(n);
        let c = (e - a) as f64;
        for j in 0..N_BASE {
            let m = (s1[e * N_BASE + j] - s1[a * N_BASE + j]) / c;
            let v = ((s2[e * N_BASE + j] - s2[a * N_BASE + j]) / c - m * m).max(0.0);
            out[t * N_IN + j] = m as f32;
            out[t * N_IN + N_BASE + j] = v.sqrt() as f32;
        }
    }
    out
}
