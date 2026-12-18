//! Front ends of the models, ported from the Python pipeline so the stored embeddings stay valid:
//!
//! - CLAP: Hugging Face `ClapFeatureExtractor` (laion/larger_clap_music_and_speech, `rand_trunc`): 48 kHz, periodic
//!   Hann 1024, hop 480, centred with reflect padding, power spectrum, 64 Slaney mel bands 50 Hz–14 kHz with Slaney
//!   area norm, 10·log10(max(x, 1e-10)) → (1001, 64) per 10 s window. Computed in f64 like numpy.
//! - Discogs-EffNet: essentia `TensorflowInputMusiCNN` over `FrameGenerator(512, 256, startFromZero)`: 16 kHz,
//!   symmetric Hann 512 (not normalised), magnitude spectrum, 96 Slaney-mel triangles 0–8 kHz with linear weighting
//!   and `unit_tri` norm on the *power* spectrum, then log10(1 + 10000·x) → frames × 96; patches of 128 frames, hop 62.
//! - Windows: `analyze.windows`: up to 6 windows of 10 s spread over 15–85 % of the track.

use std::sync::{Arc, OnceLock};

use realfft::{RealFftPlanner, RealToComplex};

pub const CLAP_SR: u32 = 48_000;
pub const EFFNET_SR: u32 = 16_000;
pub const WINDOW_S: usize = 10;
pub const N_WINDOWS: usize = 6;
pub const SPAN: (f64, f64) = (0.15, 0.85);
pub const CLAP_FRAMES: usize = 1001;
pub const CLAP_MELS: usize = 64;
pub const EFFNET_MELS: usize = 96;
pub const EFFNET_PATCH: usize = 128;
pub const EFFNET_PATCH_HOP: usize = 62;

/// Interleaved PCM → mono the way the Python pipeline's `ffmpeg -ac 1` did it: stereo is (L + R)/√2 (libswresample's
/// default downmix), not the mean. The level matters: both front ends are log-compressed.
pub fn mono(samples: &[f32], channels: u16) -> Vec<f32> {
    let ch = channels.max(1) as usize;
    if ch == 1 {
        return samples.to_vec();
    }
    let inv = if ch == 2 { std::f32::consts::FRAC_1_SQRT_2 } else { 1.0 / ch as f32 };
    samples.chunks_exact(ch).map(|f| f.iter().sum::<f32>() * inv).collect()
}

/// Mono resample with rubato's FFT resampler (the engine's choice), delay-compensated, same length ratio.
pub fn resample(x: &[f32], from: u32, to: u32) -> Result<Vec<f32>, String> {
    if from == to || x.is_empty() {
        return Ok(x.to_vec());
    }
    use rubato::audioadapter_buffers::owned::InterleavedOwned;
    use rubato::{Fft, FixedSync, Resampler};
    let frames = x.len();
    let input = InterleavedOwned::new_from(x.to_vec(), 1, frames).map_err(|e| format!("resample: {e:?}"))?;
    let mut r = Fft::<f32>::new(from as usize, to as usize, 1024, 1, FixedSync::Both).map_err(|e| format!("resample: {e}"))?;
    Ok(r.process_all(&input, frames, None).map_err(|e| format!("resample: {e}"))?.take_data())
}

/// `analyze.windows`: (start sample, padded window) pairs. Short tracks: one zero-padded window at 0.
pub fn window_starts(n: usize) -> Vec<usize> {
    let w = WINDOW_S * CLAP_SR as usize;
    if n <= w {
        return vec![0];
    }
    let k = ((n as f64 * (SPAN.1 - SPAN.0)) / w as f64).floor() as usize;
    let k = k.clamp(1, N_WINDOWS);
    let (a, b) = (n as f64 * SPAN.0, n as f64 * SPAN.1 - w as f64);
    // np.linspace(a, b, k) then int() (truncation toward zero)
    (0..k)
        .map(|i| {
            let s = if k == 1 { a } else { a + (b - a) * i as f64 / (k - 1) as f64 };
            s as usize
        })
        .collect()
}

pub fn window(pcm48: &[f32], start: usize) -> Vec<f32> {
    let w = WINDOW_S * CLAP_SR as usize;
    let mut out = vec![0f32; w];
    let end = (start + w).min(pcm48.len());
    if end > start {
        out[..end - start].copy_from_slice(&pcm48[start..end]);
    }
    out
}

// ------------------------------------------------------------------------------------------------ mel scales
fn hz_to_mel_slaney(f: f64) -> f64 {
    let (f_sp, min_log_hz, min_log_mel) = (200.0 / 3.0, 1000.0, 15.0);
    let logstep = 27.0 / 6.4f64.ln();
    if f >= min_log_hz {
        min_log_mel + (f / min_log_hz).ln() * logstep
    } else {
        f / f_sp
    }
}

fn mel_to_hz_slaney(m: f64) -> f64 {
    let (f_sp, min_log_hz, min_log_mel) = (200.0 / 3.0, 1000.0, 15.0);
    let logstep = 6.4f64.ln() / 27.0;
    if m >= min_log_mel {
        min_log_hz * (logstep * (m - min_log_mel)).exp()
    } else {
        f_sp * m
    }
}

// ------------------------------------------------------------------------------------------------ CLAP
struct ClapFront {
    window: Vec<f64>,
    /// [mel][bin] (sparse would be faster; 64×513 is small)
    filters: Vec<[f64; 513]>,
    fft: Arc<dyn RealToComplex<f64>>,
}

fn clap_front() -> &'static ClapFront {
    static F: OnceLock<ClapFront> = OnceLock::new();
    F.get_or_init(|| {
        let n_fft = 1024usize;
        let window = (0..n_fft).map(|n| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * n as f64 / n_fft as f64).cos()).collect();
        // transformers.audio_utils.mel_filter_bank(513, 64, 50, 14000, 48000, norm="slaney", mel_scale="slaney")
        let nb = 513usize;
        let (mmin, mmax) = (hz_to_mel_slaney(50.0), hz_to_mel_slaney(14_000.0));
        let filter_freqs: Vec<f64> =
            (0..CLAP_MELS + 2).map(|i| mel_to_hz_slaney(mmin + (mmax - mmin) * i as f64 / (CLAP_MELS + 1) as f64)).collect();
        let fft_freqs: Vec<f64> = (0..nb).map(|i| (CLAP_SR as f64 / 2.0) * i as f64 / (nb - 1) as f64).collect();
        let mut filters = vec![[0f64; 513]; CLAP_MELS];
        for (m, row) in filters.iter_mut().enumerate() {
            let enorm = 2.0 / (filter_freqs[m + 2] - filter_freqs[m]);
            for (b, &f) in fft_freqs.iter().enumerate() {
                let down = -(filter_freqs[m] - f) / (filter_freqs[m + 1] - filter_freqs[m]);
                let up = (filter_freqs[m + 2] - f) / (filter_freqs[m + 2] - filter_freqs[m + 1]);
                row[b] = down.min(up).max(0.0) * enorm;
            }
        }
        let fft = RealFftPlanner::<f64>::new().plan_fft_forward(n_fft);
        ClapFront { window, filters, fft }
    })
}

/// One 10 s window (480 000 samples at 48 kHz) → (1001 × 64) log-mel, row-major (frame, mel).
pub fn clap_logmel(win: &[f32]) -> Vec<f32> {
    let f = clap_front();
    let (n_fft, hop, pad) = (1024usize, 480usize, 512usize);
    let n = win.len();
    // reflect padding (numpy "reflect": no edge repeat)
    let x = |i: isize| -> f64 {
        let n = n as isize;
        let j = if i < 0 {
            -i
        } else if i >= n {
            2 * (n - 1) - i
        } else {
            i
        };
        win[j as usize] as f64
    };
    let frames = 1 + (n + 2 * pad - n_fft) / hop;
    let mut out = vec![0f32; frames * CLAP_MELS];
    let mut buf = vec![0f64; n_fft];
    let mut spec = f.fft.make_output_vec();
    let mut scratch = f.fft.make_scratch_vec();
    let mut power = vec![0f64; n_fft / 2 + 1];
    for t in 0..frames {
        let start = (t * hop) as isize - pad as isize;
        for k in 0..n_fft {
            buf[k] = x(start + k as isize) * f.window[k];
        }
        f.fft.process_with_scratch(&mut buf, &mut spec, &mut scratch).unwrap();
        for (p, c) in power.iter_mut().zip(&spec) {
            *p = c.re * c.re + c.im * c.im;
        }
        for (m, row) in f.filters.iter().enumerate() {
            let mut s = 0.0;
            for (w, p) in row.iter().zip(&power) {
                s += w * p;
            }
            out[t * CLAP_MELS + m] = (10.0 * s.max(1e-10).log10()) as f32;
        }
    }
    out
}

// ------------------------------------------------------------------------------------------------ EffNet
struct EffFront {
    window: Vec<f32>,
    /// per band: (first bin, weights)
    bands: Vec<(usize, Vec<f32>)>,
    fft: Arc<dyn RealToComplex<f32>>,
}

fn eff_front() -> &'static EffFront {
    static F: OnceLock<EffFront> = OnceLock::new();
    F.get_or_init(|| {
        let size = 512usize;
        let window = (0..size).map(|i| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (size as f64 - 1.0)).cos()) as f32).collect();
        // essentia MelBands(inputSize 257, 96 bands, 16 kHz, 0–8000 Hz, slaneyMel, linear weighting, unit_tri, power)
        // essentia computes in single precision (Real = float).
        let nbins = size / 2 + 1;
        let lo = hz_to_mel_slaney_f32(0.0);
        let hi = hz_to_mel_slaney_f32(8000.0);
        let inc = (hi - lo) / (EFFNET_MELS as f32 + 1.0);
        let mut freqs = Vec::with_capacity(EFFNET_MELS + 2);
        let mut m = lo;
        for _ in 0..EFFNET_MELS + 2 {
            freqs.push(mel_to_hz_slaney_f32(m));
            m += inc;
        }
        let scale = (EFFNET_SR as f32 / 2.0) / (nbins as f32 - 1.0);
        let mut bands = Vec::with_capacity(EFFNET_MELS);
        for i in 0..EFFNET_MELS {
            let fstep1 = freqs[i + 1] - freqs[i];
            let fstep2 = freqs[i + 2] - freqs[i + 1];
            let jb = (freqs[i] / scale).ceil() as usize;
            let je = ((freqs[i + 2] / scale).floor() as usize).min(nbins - 1);
            let norm = (fstep1 + fstep2) / 2.0;
            let mut w = Vec::with_capacity(je + 1 - jb);
            for j in jb..=je {
                let bf = j as f32 * scale;
                let c = if bf < freqs[i + 1] { (bf - freqs[i]) / fstep1 } else { (freqs[i + 2] - bf) / fstep2 };
                w.push(c / norm);
            }
            bands.push((jb, w));
        }
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(size);
        EffFront { window, bands, fft }
    })
}

// essentia's hz2melSlaney / mel2hzSlaney in float
fn hz_to_mel_slaney_f32(f: f32) -> f32 {
    let (f_sp, min_log_hz) = (200.0f32 / 3.0, 1000.0f32);
    let min_log_mel = min_log_hz / f_sp;
    let logstep = 6.4f32.ln() / 27.0;
    if f < min_log_hz {
        f / f_sp
    } else {
        min_log_mel + (f / min_log_hz).ln() / logstep
    }
}

fn mel_to_hz_slaney_f32(m: f32) -> f32 {
    let (f_sp, min_log_hz) = (200.0f32 / 3.0, 1000.0f32);
    let min_log_mel = min_log_hz / f_sp;
    let logstep = 6.4f32.ln() / 27.0;
    if m < min_log_mel {
        f_sp * m
    } else {
        min_log_hz * (logstep * (m - min_log_mel)).exp()
    }
}

/// 16 kHz mono → frames × 96 MusiCNN mel bands (row-major).
pub fn effnet_mel(x16: &[f32]) -> Vec<f32> {
    let f = eff_front();
    let (size, hop) = (512usize, 256usize);
    let n = x16.len();
    let mut out = Vec::new();
    if n == 0 {
        return out;
    }
    let mut buf = vec![0f32; size];
    let mut spec = f.fft.make_output_vec();
    let mut scratch = f.fft.make_scratch_vec();
    let mut power = vec![0f32; size / 2 + 1];
    let mut start = 0usize;
    // FrameCutter(startFromZero, lastFrameToEndOfFile=false, validFrameThresholdRatio=0): frames from 0 by `hop`,
    // the first frame reaching the end (zero-padded) is the last one.
    loop {
        let take = size.min(n - start);
        for k in 0..size {
            buf[k] = if k < take { x16[start + k] * f.window[k] } else { 0.0 };
        }
        f.fft.process_with_scratch(&mut buf, &mut spec, &mut scratch).unwrap();
        for (p, c) in power.iter_mut().zip(&spec) {
            *p = c.re * c.re + c.im * c.im; // |X|² (magnitude spectrum, squared by MelBands type=power)
        }
        for (jb, w) in &f.bands {
            let mut s = 0f32;
            for (k, wk) in w.iter().enumerate() {
                s += power[jb + k] * wk;
            }
            out.push((s * 10_000.0 + 1.0).log10());
        }
        if start + take >= n {
            break;
        }
        start += hop;
        if start >= n {
            break;
        }
    }
    out
}

/// Frames × 96 → patches of 128 frames with hop 62 (B × 128 × 96), zero-padding to one patch if shorter.
pub fn effnet_patches(mel: &[f32]) -> (usize, Vec<f32>) {
    let mut frames = mel.len() / EFFNET_MELS;
    let mut m = mel.to_vec();
    if frames < EFFNET_PATCH {
        m.resize(EFFNET_PATCH * EFFNET_MELS, 0.0);
        frames = EFFNET_PATCH;
    }
    let mut out = Vec::new();
    let mut b = 0;
    let mut i = 0;
    while i + EFFNET_PATCH <= frames {
        out.extend_from_slice(&m[i * EFFNET_MELS..(i + EFFNET_PATCH) * EFFNET_MELS]);
        b += 1;
        i += EFFNET_PATCH_HOP;
    }
    (b, out)
}

pub fn l2_normalize(v: &mut [f32]) {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-12);
    v.iter_mut().for_each(|x| *x /= n);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_like_python() {
        // 6 min at 48 kHz: 6 windows from 15 % to 85 % − 10 s
        let n = 360 * 48_000;
        let s = window_starts(n);
        assert_eq!(s.len(), 6);
        assert_eq!(s[0], (n as f64 * 0.15) as usize);
        assert_eq!(*s.last().unwrap(), (n as f64 * 0.85 - 480_000.0) as usize);
        assert_eq!(window_starts(5 * 48_000), vec![0]);
        // 70 s: floor(70·0.7/10) = 4 windows
        assert_eq!(window_starts(70 * 48_000).len(), 4);
    }

    #[test]
    fn clap_shape() {
        let x: Vec<f32> = (0..480_000).map(|i| (i as f32 * 0.01).sin() * 0.1).collect();
        let m = clap_logmel(&x);
        assert_eq!(m.len(), CLAP_FRAMES * CLAP_MELS);
        assert!(m.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn effnet_frames_like_framecutter() {
        // n = 16000: frames at 0, 256, … while the previous frame didn't reach the end
        let x = vec![0.1f32; 16_000];
        let m = effnet_mel(&x);
        let frames = m.len() / EFFNET_MELS;
        // ceil((16000 − 512) / 256) + 1 = 62
        assert_eq!(frames, 62);
        let (b, p) = effnet_patches(&m);
        assert_eq!((b, p.len()), (1, EFFNET_PATCH * EFFNET_MELS));
    }
}
