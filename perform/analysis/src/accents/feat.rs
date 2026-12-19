//! Frame features for the accent detectors: one STFT pass (1024-point Hann, hop 256 at ~22 kHz:
//! 11.6 ms frames, 21.5 Hz bins) keeps the 150 Hz – 5 kHz bins in dB (for tonal onsets and motif
//! templates) and five band powers; a second, decimated pass (÷8, 5.4 Hz bins) tracks the
//! strongest partial under 200 Hz for sub drops and bass slides.

use std::sync::Arc;

use realfft::{RealFftPlanner, RealToComplex};

pub const FFT: usize = 1024;
pub const HOP: usize = 256;
/// dB range kept under the track's loudest bin.
pub const DB_RANGE: f32 = 70.0;
/// Band edges in Hz: sub | low | mid | high | air.
pub const BAND_EDGES: [f32; 4] = [60.0, 250.0, 2000.0, 6000.0];
/// Log-spaced bands (third octaves from 40 Hz) for timbre and flatness.
pub const NLOG: usize = 24;

pub struct Feat {
    pub sr: f32,
    /// Frames per second.
    pub rate: f64,
    pub n: usize,
    /// First kept bin and number of kept bins of `db`.
    pub klo: usize,
    pub nk: usize,
    /// n × nk, dB above (track peak − DB_RANGE), 0..DB_RANGE.
    pub db: Vec<f32>,
    /// Power per band per frame (linear, window-normalised).
    pub band: [Vec<f32>; 5],
    pub total: Vec<f32>,
    /// Power in 24 third-octave bands per frame.
    pub logb: Vec<[f32; NLOG]>,
    /// Positive dB flux summed over third-octave bands (broadband onset novelty).
    pub flux: Vec<f32>,
    /// Spectral centroid (Hz) of the frame, 0 when silent.
    pub centroid: Vec<f32>,
    /// Decimated pass: frequency (Hz) and power of the strongest partial in 25–200 Hz, per frame
    /// (same frame clock as the main pass).
    pub sub_hz: Vec<f32>,
    pub sub_pow: Vec<f32>,
}

impl Feat {
    /// Centre time (s) of frame `i`.
    #[inline]
    pub fn t(&self, i: usize) -> f64 {
        (i * HOP + FFT / 2) as f64 / self.sr as f64
    }
    #[inline]
    pub fn frame_at(&self, t: f64) -> usize {
        let f = (t * self.sr as f64 - (FFT / 2) as f64) / HOP as f64;
        (f.round().max(0.0) as usize).min(self.n.saturating_sub(1))
    }
    #[inline]
    pub fn row(&self, i: usize) -> &[f32] {
        &self.db[i * self.nk..(i + 1) * self.nk]
    }
    pub fn bin_hz(&self, k: usize) -> f32 {
        (self.klo + k) as f32 * self.sr / FFT as f32
    }
    /// Frames for a duration in seconds (at least 1).
    pub fn frames(&self, s: f64) -> usize {
        ((s * self.rate).round() as usize).max(1)
    }
}

/// Mono at ~22 kHz (÷2 from 44.1/48 kHz, as `sections` does).
pub fn downmix(pcm: &[f32], ch: usize, sr: u32) -> (Vec<f32>, f32) {
    let ch = ch.max(1);
    let n = pcm.len() / ch;
    let dec = if sr >= 64000 { 4 } else if sr >= 32000 { 2 } else { 1 };
    let mut out = Vec::with_capacity(n / dec + 1);
    let inv = 1.0 / (ch * dec) as f32;
    let mut i = 0;
    while i + dec <= n {
        let mut s = 0f32;
        for x in &pcm[i * ch..(i + dec) * ch] {
            s += *x;
        }
        out.push(s * inv);
        i += dec;
    }
    (out, sr as f32 / dec as f32)
}

fn hann(n: usize) -> Vec<f32> {
    (0..n).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / n as f32).cos()).collect()
}

/// Band powers only (for stems): returns per-frame total power on the same frame clock as `features`.
pub fn frame_power(x: &[f32], lo_hz: f32, hi_hz: f32, sr: f32) -> Vec<f32> {
    let n = if x.len() >= FFT { (x.len() - FFT) / HOP + 1 } else { 0 };
    let mut planner = RealFftPlanner::<f32>::new();
    let fft: Arc<dyn RealToComplex<f32>> = planner.plan_fft_forward(FFT);
    let w = hann(FFT);
    let mut buf = vec![0f32; FFT];
    let mut spec = fft.make_output_vec();
    let a = ((lo_hz / sr * FFT as f32).round() as usize).clamp(1, FFT / 2);
    let b = ((hi_hz / sr * FFT as f32).round() as usize).clamp(a + 1, FFT / 2 + 1);
    let norm = 4.0 / (FFT as f32 * FFT as f32);
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let s = &x[i * HOP..i * HOP + FFT];
        for j in 0..FFT {
            buf[j] = s[j] * w[j];
        }
        let _ = fft.process(&mut buf, &mut spec);
        let mut p = 0f32;
        for c in &spec[a..b] {
            p += c.norm_sqr();
        }
        out.push(p * norm);
    }
    out
}

pub fn features(x: &[f32], sr: f32) -> Feat {
    let n = if x.len() >= FFT { (x.len() - FFT) / HOP + 1 } else { 0 };
    let mut planner = RealFftPlanner::<f32>::new();
    let fft: Arc<dyn RealToComplex<f32>> = planner.plan_fft_forward(FFT);
    let w = hann(FFT);
    let mut buf = vec![0f32; FFT];
    let mut spec = fft.make_output_vec();
    let nb = FFT / 2 + 1;
    let hz2bin = |hz: f32| ((hz / sr * FFT as f32).round() as usize).min(nb - 1);
    let klo = hz2bin(150.0).max(1);
    let khi = hz2bin(5000.0).max(klo + 8);
    let nk = khi - klo;
    let edges: Vec<usize> = BAND_EDGES.iter().map(|&h| hz2bin(h).max(1)).collect();
    // third-octave band edges from 40 Hz
    let ledge: Vec<usize> = (0..=NLOG).map(|i| hz2bin(40.0 * 2f32.powf(i as f32 / 3.0)).max(1)).collect();
    let norm = 4.0 / (FFT as f32 * FFT as f32);

    let mut db = vec![0f32; n * nk];
    let mut band: [Vec<f32>; 5] = Default::default();
    for b in band.iter_mut() {
        b.reserve(n);
    }
    let mut total = Vec::with_capacity(n);
    let mut logb: Vec<[f32; NLOG]> = Vec::with_capacity(n);
    let mut centroid = Vec::with_capacity(n);
    let mut pw = vec![0f32; nb];
    let mut peak = 1e-12f32;
    for i in 0..n {
        let s = &x[i * HOP..i * HOP + FFT];
        for j in 0..FFT {
            buf[j] = s[j] * w[j];
        }
        let _ = fft.process(&mut buf, &mut spec);
        for k in 0..nb {
            pw[k] = spec[k].norm_sqr() * norm;
        }
        let row = &mut db[i * nk..(i + 1) * nk];
        for k in 0..nk {
            let p = pw[klo + k];
            row[k] = p;
            if p > peak {
                peak = p;
            }
        }
        let mut bp = [0f32; 5];
        let mut b = 0;
        let (mut tot, mut cen) = (0f32, 0f32);
        for k in 1..nb {
            while b < 4 && k >= edges[b] {
                b += 1;
            }
            bp[b] += pw[k];
            tot += pw[k];
            cen += pw[k] * k as f32;
        }
        for (v, p) in band.iter_mut().zip(bp) {
            v.push(p);
        }
        total.push(tot);
        centroid.push(if tot > 1e-12 { cen / tot * sr / FFT as f32 } else { 0.0 });
        let mut lb = [0f32; NLOG];
        for j in 0..NLOG {
            let (a, e) = (ledge[j], ledge[j + 1].max(ledge[j] + 1).min(nb));
            if a < nb {
                lb[j] = pw[a..e.max(a + 1).min(nb)].iter().sum();
            }
        }
        logb.push(lb);
    }
    // power → dB above the floor
    let floor = peak * 10f32.powf(-DB_RANGE / 10.0);
    for v in db.iter_mut() {
        *v = if *v > floor { 10.0 * (*v / floor).log10() } else { 0.0 };
    }
    // broadband flux on third-octave bands (dB, floored 60 dB under the loudest band frame)
    let lmax = logb.iter().flat_map(|l| l.iter().cloned()).fold(1e-12f32, f32::max);
    let lfloor = lmax * 1e-6;
    let ldb = |p: f32| 10.0 * (p.max(lfloor) / lfloor).log10();
    let mut flux = vec![0f32; n];
    for i in 1..n {
        let mut f = 0f32;
        for j in 0..NLOG {
            f += (ldb(logb[i][j]) - ldb(logb[i - 1][j])).max(0.0);
        }
        flux[i] = f;
    }
    let (sub_hz, sub_pow) = sub_track(x, sr, n);
    Feat { sr, rate: sr as f64 / HOP as f64, n, klo, nk, db, band, total, logb, flux, centroid, sub_hz, sub_pow }
}

/// The strongest partial in 25–200 Hz per frame, on a ÷8 copy (512-point FFT, hop 32: the same
/// frame clock, 186 ms window, ~5.4 Hz bins, parabolic interpolation).
fn sub_track(x: &[f32], sr: f32, n: usize) -> (Vec<f32>, Vec<f32>) {
    const D: usize = 8;
    const N: usize = 512;
    let lo = crate::dsp::decimate(x, sr as f64, D);
    let lsr = sr / D as f32;
    let mut planner = RealFftPlanner::<f32>::new();
    let fft: Arc<dyn RealToComplex<f32>> = planner.plan_fft_forward(N);
    let w = hann(N);
    let mut buf = vec![0f32; N];
    let mut spec = fft.make_output_vec();
    let hop = HOP / D;
    let ka = ((25.0 / lsr * N as f32).round() as usize).max(2);
    let kb = ((200.0 / lsr * N as f32).round() as usize).min(N / 2 - 2);
    let mut hz = vec![0f32; n];
    let mut pow = vec![0f32; n];
    let norm = 4.0 / (N as f32 * N as f32);
    for i in 0..n {
        // centre this window where the main pass's frame i is centred
        let c = (i * HOP + FFT / 2) / D;
        if c < N / 2 || c + N / 2 > lo.len() {
            continue;
        }
        let s = &lo[c - N / 2..c + N / 2];
        for j in 0..N {
            buf[j] = s[j] * w[j];
        }
        let _ = fft.process(&mut buf, &mut spec);
        let (mut bk, mut bp) = (0usize, 0f32);
        for k in ka..=kb {
            let p = spec[k].norm_sqr();
            if p > bp {
                bp = p;
                bk = k;
            }
        }
        if bk > 0 {
            let (a, b, c2) = (spec[bk - 1].norm_sqr().max(1e-20).ln(), bp.max(1e-20).ln(), spec[bk + 1].norm_sqr().max(1e-20).ln());
            let den = a - 2.0 * b + c2;
            let d = if den.abs() > 1e-9 { (0.5 * (a - c2) / den).clamp(-0.5, 0.5) } else { 0.0 };
            hz[i] = (bk as f32 + d) * lsr / N as f32;
            pow[i] = bp * norm;
        }
        let _ = hop;
    }
    (hz, pow)
}

/// `p`-th percentile (0..1) of a slice (copy + select).
pub fn percentile(v: &[f32], p: f32) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let mut c: Vec<f32> = v.to_vec();
    let k = ((c.len() - 1) as f32 * p.clamp(0.0, 1.0)).round() as usize;
    c.select_nth_unstable_by(k, |a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    c[k]
}

pub fn to_db(p: f32) -> f32 {
    10.0 * (p + 1e-12).log10()
}
