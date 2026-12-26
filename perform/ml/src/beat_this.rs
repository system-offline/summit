//! The neural coarse beat tracker: Beat This! (CPJKU, checkpoint `small0`, MIT), without Python.
//!
//! A port of `beat_this.inference.Audio2Beats(checkpoint_path="small0", dbn=False)`:
//!
//! mono → 22 050 Hz (windowed-sinc polyphase; the reference uses soxr HQ) → log-mel (torchaudio
//! `MelSpectrogram`: n_fft 1024, hop 441 = 50 fps, 30–11 000 Hz, 128 slaney-scale bands without area
//! normalisation, magnitude / √1024, then `ln(1 + 1000·x)`) → the model in chunks of 1500 frames (border 6,
//! overlaps resolved "keep first") → peak picking (maximum within ±3 frames, logit > 0, adjacent peaks merged,
//! downbeats moved onto the nearest beat) → times in seconds.
//!
//! The model is `beat_this_small0.onnx` in the models directory (see `models::beat_this_path`, ML.md). When it
//! is absent `available()` is false and `track` returns an error; the caller falls back to the DSP tracker.
//!
//! One deviation from the reference: the exported graph takes exactly 1500 frames, so a piece shorter than
//! 30 s is padded with silence to 1500 frames (the reference runs the shorter chunk as is).

use std::sync::{Arc, OnceLock};
use std::time::Instant;

use realfft::RealFftPlanner;

use crate::models::{self, Ep, BEAT_THIS_FRAMES, BEAT_THIS_MELS};

pub const SAMPLE_RATE: u32 = 22_050;
pub const N_FFT: usize = 1024;
pub const HOP: usize = 441;
pub const N_MELS: usize = BEAT_THIS_MELS;
pub const FPS: f64 = 50.0;
pub const CHUNK: usize = BEAT_THIS_FRAMES;
pub const BORDER: usize = 6;
const F_MIN: f64 = 30.0;
const F_MAX: f64 = 11_000.0;
const LOG_MULTIPLIER: f32 = 1000.0;
/// What frames no chunk covered hold (as the reference; never the case with these chunk starts).
const UNSET: f32 = -1000.0;

/// The default execution provider and intra-op threads, by measurement (ML.md, "Beat This"): the CPU provider
/// with 4 threads beat CoreML on 83 of 88 paired track runs, loads in ~0.5 s instead of 2–10 s, and leaves the
/// GPU to the other analyzers. `SUMMIT_ML_EP` / `SUMMIT_ML_THREADS` override.
pub const DEFAULT_EP: Ep = Ep::Cpu;
pub const DEFAULT_THREADS: usize = 4;

#[derive(Clone, Debug)]
pub struct BeatThisOut {
    /// Beat times in seconds (multiples of 10 ms: frames of 20 ms, or the middle of two adjacent peak frames).
    pub beats: Vec<f64>,
    /// Downbeat times in seconds; each is one of `beats` (when there are beats).
    pub downbeats: Vec<f64>,
    /// Log-mel frames (50 per second).
    pub frames: usize,
    pub ep: Ep,
    pub threads: usize,
    /// Resampling + log-mel, in milliseconds.
    pub front_ms: f64,
    /// The model (all chunks), in milliseconds. The first call also loads the model.
    pub model_ms: f64,
    pub total_ms: f64,
}

pub fn model_path() -> std::path::PathBuf {
    models::beat_this_path()
}

/// Whether the model file is present (the tracker can run).
pub fn available() -> bool {
    model_path().exists()
}

/// Load the model (or do nothing if it is loaded): whether it can be used now.
pub fn load() -> Result<(), String> {
    let (ep, threads) = models::resolve(DEFAULT_EP, DEFAULT_THREADS);
    models::beat_this(ep, threads.max(1)).map(|_| ())
}

/// Beats and downbeats of a mono signal, with the default execution provider.
pub fn track(mono: &[f32], sample_rate: u32) -> Result<BeatThisOut, String> {
    let (ep, threads) = models::resolve(DEFAULT_EP, DEFAULT_THREADS);
    track_with(mono, sample_rate, ep, threads)
}

/// The error of a run that was called off.
pub const CANCELLED: &str = "cancelled";

/// As `track`; `cancelled` is asked between the stages and before each 30 s chunk of the model, so a deck that
/// starts playing gets the CPU back within one chunk, not at the end of the track.
pub fn track_until(mono: &[f32], sample_rate: u32, cancelled: &dyn Fn() -> bool) -> Result<BeatThisOut, String> {
    let (ep, threads) = models::resolve(DEFAULT_EP, DEFAULT_THREADS);
    run(mono, sample_rate, ep, threads, cancelled)
}

/// As `track`, on a given execution provider and intra-op thread count (measurements, tests).
pub fn track_with(mono: &[f32], sample_rate: u32, ep: Ep, threads: usize) -> Result<BeatThisOut, String> {
    run(mono, sample_rate, ep, threads, &|| false)
}

fn run(mono: &[f32], sample_rate: u32, ep: Ep, threads: usize, cancelled: &dyn Fn() -> bool) -> Result<BeatThisOut, String> {
    if sample_rate == 0 {
        return Err("beat_this: sample rate 0".into());
    }
    let t0 = Instant::now();
    let model = models::beat_this(ep, threads.max(1))?; // before the front end: no work when the model is missing
    let load_ms = t0.elapsed().as_secs_f64() * 1e3;
    if cancelled() {
        return Err(CANCELLED.into());
    }
    let t1 = Instant::now();
    let spect = if sample_rate == SAMPLE_RATE {
        log_mel(mono)
    } else {
        log_mel(&resample(mono, sample_rate, SAMPLE_RATE))
    };
    let front_ms = t1.elapsed().as_secs_f64() * 1e3;
    let t2 = Instant::now();
    let (beat, downbeat) = logits_until(&spect, &model, cancelled)?;
    let model_ms = t2.elapsed().as_secs_f64() * 1e3 + load_ms;
    let (beats, downbeats) = postprocess(&beat, &downbeat);
    Ok(BeatThisOut {
        beats,
        downbeats,
        frames: beat.len(),
        ep,
        threads: threads.max(1),
        front_ms,
        model_ms,
        total_ms: t0.elapsed().as_secs_f64() * 1e3,
    })
}

// ------------------------------------------------------------------------------------------------ resampler

fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term, q) = (1.0, 1.0, x * x / 4.0);
    for k in 1..200 {
        term *= q / (k * k) as f64;
        sum += term;
        if term < 1e-18 * sum {
            break;
        }
    }
    sum
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// Band-limited resampling by a rational factor: zero-phase Kaiser-windowed sinc, one filter per output
/// phase, shaped like soxr "HQ" (what the reference pipeline uses): flat to 0.913 of the lower Nyquist, stopband
/// from that Nyquist. Output length `round(n · to / from)`.
pub fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || x.is_empty() {
        return x.to_vec();
    }
    let g = gcd(from as u64, to as u64);
    let (l, m) = ((to as u64 / g) as usize, (from as u64 / g) as usize); // up by l, down by m
    // prototype at rate from·l; frequencies in cycles per prototype sample
    // The window is fitted to soxr's own 44.1 → 22.05 kHz filter (measured impulse response): −6 dB at
    // 0.9569 of the lower Nyquist, Kaiser β 13.7 over ±100 periods of that Nyquist rate; the response then
    // follows soxr's within 0.03 dB through the transition band (−0.02 dB at 0.925, −32 dB at 0.98, −96 dB at 0.998).
    let nyq = 0.5 / l.max(m) as f64;
    let fc = 0.956_916 * nyq;
    let beta = 13.7;
    let half = (100 * l.max(m)) as isize; // prototype taps: 2·half + 1
    let i0b = bessel_i0(beta);
    let proto = |j: isize| -> f64 {
        // gain l (zero-stuffing) × 2·fc sinc × Kaiser
        let r = j as f64 / half as f64;
        if r.abs() > 1.0 {
            return 0.0;
        }
        let w = bessel_i0(beta * (1.0 - r * r).sqrt()) / i0b;
        let a = 2.0 * std::f64::consts::PI * fc * j as f64;
        let s = if j == 0 { 1.0 } else { a.sin() / a };
        l as f64 * 2.0 * fc * s * w
    };
    // y[n] = Σ_k x[k] · proto(n·m − k·l). With n·m = base·l + phase: k = base − i, j = phase + i·l.
    // Per phase: taps over k ascending from base − i_max to base − i_min.
    struct Phase {
        back: isize, // i_max: the first input sample is base − back
        taps: Vec<f32>,
    }
    let phases: Vec<Phase> = (0..l as isize)
        .map(|ph| {
            let i_min = (-half - ph).div_euclid(l as isize) + if (-half - ph).rem_euclid(l as isize) != 0 { 1 } else { 0 };
            let i_max = (half - ph).div_euclid(l as isize);
            let mut taps: Vec<f64> = (i_min..=i_max).rev().map(|i| proto(ph + i * l as isize)).collect();
            // unity DC gain per phase (removes the tiny phase-to-phase ripple of the truncated window)
            let s: f64 = taps.iter().sum();
            if s.abs() > 1e-9 {
                taps.iter_mut().for_each(|t| *t /= s);
            }
            Phase { back: i_max, taps: taps.into_iter().map(|t| t as f32).collect() }
        })
        .collect();
    let n_out = ((x.len() as u64 * l as u64 + m as u64 / 2) / m as u64) as usize;
    let mut y = vec![0f32; n_out];
    let run = |n0: usize, out: &mut [f32]| {
        for (o, v) in out.iter_mut().enumerate() {
            let pos = (n0 + o) as u64 * m as u64;
            let (base, ph) = ((pos / l as u64) as isize, (pos % l as u64) as usize);
            let p = &phases[ph];
            let start = base - p.back;
            let (a, b) = (start.max(0) as usize, ((start + p.taps.len() as isize).min(x.len() as isize)).max(0) as usize);
            if a >= b {
                continue;
            }
            *v = dot(&x[a..b], &p.taps[(a as isize - start) as usize..(b as isize - start) as usize]);
        }
    };
    // a 4-minute track is ~2·10⁹ multiply-adds: split over up to 4 threads
    let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).min(4);
    if workers <= 1 || n_out < 1 << 16 {
        run(0, &mut y);
    } else {
        let per = n_out.div_ceil(workers);
        let q = crate::qos::current(); // [perflib] at the caller's QoS (new threads don't inherit it on macOS)
        std::thread::scope(|s| {
            for (i, part) in y.chunks_mut(per).enumerate() {
                let run = &run;
                s.spawn(move || {
                    crate::qos::set(q);
                    run(i * per, part)
                });
            }
        });
    }
    y
}

/// Dot product with 16 independent partial sums (vectorises; also keeps the float32 rounding error small).
#[inline]
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len().min(b.len());
    let mut acc = [0f32; 16];
    let (ca, cb) = (a[..n].chunks_exact(16), b[..n].chunks_exact(16));
    let (ra, rb) = (ca.remainder(), cb.remainder());
    for (x, y) in ca.zip(cb) {
        for i in 0..16 {
            acc[i] += x[i] * y[i];
        }
    }
    let mut s: f32 = acc.iter().sum();
    for (x, y) in ra.iter().zip(rb) {
        s += x * y;
    }
    s
}

// -------------------------------------------------------------------------------------------------- log-mel

fn hz_to_mel(f: f64) -> f64 {
    // slaney: linear below 1 kHz, logarithmic above
    let (f_sp, min_log_hz) = (200.0 / 3.0, 1000.0);
    if f >= min_log_hz {
        min_log_hz / f_sp + (f / min_log_hz).ln() / (6.4f64.ln() / 27.0)
    } else {
        f / f_sp
    }
}

fn mel_to_hz(m: f64) -> f64 {
    let (f_sp, min_log_hz) = (200.0 / 3.0, 1000.0);
    let min_log_mel = min_log_hz / f_sp;
    if m >= min_log_mel {
        min_log_hz * ((6.4f64.ln() / 27.0) * (m - min_log_mel)).exp()
    } else {
        f_sp * m
    }
}

/// torchaudio's `melscale_fbanks(513, 30, 11000, 128, 22050, norm=None, mel_scale="slaney")`:
/// row-major [bin][mel], 513 × 128 triangles of height 1.
pub fn mel_filterbank() -> Vec<f32> {
    let n_freqs = N_FFT / 2 + 1;
    let (m_min, m_max) = (hz_to_mel(F_MIN), hz_to_mel(F_MAX));
    let f_pts: Vec<f64> = (0..N_MELS + 2).map(|i| mel_to_hz(m_min + (m_max - m_min) * i as f64 / (N_MELS + 1) as f64)).collect();
    let mut fb = vec![0f32; n_freqs * N_MELS];
    for k in 0..n_freqs {
        let f = (SAMPLE_RATE / 2) as f64 * k as f64 / (n_freqs - 1) as f64;
        for m in 0..N_MELS {
            let down = (f - f_pts[m]) / (f_pts[m + 1] - f_pts[m]);
            let up = (f_pts[m + 2] - f) / (f_pts[m + 2] - f_pts[m + 1]);
            fb[k * N_MELS + m] = down.min(up).max(0.0) as f32;
        }
    }
    fb
}

/// The filterbank per mel band as (first bin, weights).
fn sparse_filterbank() -> &'static Vec<(usize, Vec<f32>)> {
    static FB: OnceLock<Vec<(usize, Vec<f32>)>> = OnceLock::new();
    FB.get_or_init(|| {
        let fb = mel_filterbank();
        let n_freqs = N_FFT / 2 + 1;
        (0..N_MELS)
            .map(|m| {
                let nz: Vec<usize> = (0..n_freqs).filter(|k| fb[k * N_MELS + m] != 0.0).collect();
                match (nz.first(), nz.last()) {
                    (Some(&a), Some(&b)) => (a, (a..=b).map(|k| fb[k * N_MELS + m]).collect()),
                    _ => (0, Vec::new()),
                }
            })
            .collect()
    })
}

/// Log-mel spectrogram of a 22 050 Hz signal: row-major [frame][mel], `1 + len / 441` frames of 128.
/// (STFT as `torch.stft`: periodic Hann 1024, centred with reflect padding, scaled by 1/√1024.)
pub fn log_mel(x: &[f32]) -> Vec<f32> {
    let pad = N_FFT / 2;
    if x.len() <= pad {
        return Vec::new(); // reflect padding needs more than n_fft/2 samples (torch raises here)
    }
    let frames = 1 + x.len() / HOP;
    let n = x.len() as isize;
    let fb = sparse_filterbank();
    let window: Vec<f32> = (0..N_FFT).map(|i| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / N_FFT as f64).cos()) as f32).collect();
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(N_FFT);
    let (mut buf, mut spec, mut scratch) = (fft.make_input_vec(), fft.make_output_vec(), fft.make_scratch_vec());
    let mut mag = vec![0f32; N_FFT / 2 + 1];
    let scale = 1.0 / (N_FFT as f32).sqrt();
    let mut out = vec![0f32; frames * N_MELS];
    for t in 0..frames {
        let start = (t * HOP) as isize - pad as isize;
        if start >= 0 && start + N_FFT as isize <= n {
            let s = &x[start as usize..start as usize + N_FFT];
            for i in 0..N_FFT {
                buf[i] = s[i] * window[i];
            }
        } else {
            for i in 0..N_FFT {
                let mut j = start + i as isize;
                if j < 0 {
                    j = -j;
                }
                if j >= n {
                    j = 2 * (n - 1) - j;
                }
                buf[i] = x[j.clamp(0, n - 1) as usize] * window[i];
            }
        }
        fft.process_with_scratch(&mut buf, &mut spec, &mut scratch).expect("fft sizes");
        for (m, c) in mag.iter_mut().zip(&spec) {
            *m = (c.re * c.re + c.im * c.im).sqrt() * scale;
        }
        let row = &mut out[t * N_MELS..(t + 1) * N_MELS];
        for (r, (first, w)) in row.iter_mut().zip(fb) {
            let e = dot_small(&mag[*first..*first + w.len()], w);
            *r = (LOG_MULTIPLIER * e).ln_1p();
        }
    }
    out
}

#[inline]
fn dot_small(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

// ------------------------------------------------------------------------------------------------- chunking

/// Chunk start frames for a piece of `n` frames (`split_piece` with `avoid_short_end`): the first starts at
/// −border, consecutive chunks overlap by 2·border, the last is moved left to end `border` past the piece.
pub fn chunk_starts(n: usize, chunk: usize, border: usize) -> Vec<isize> {
    let (n, chunk, border) = (n as isize, chunk as isize, border as isize);
    let step = chunk - 2 * border;
    let mut starts = Vec::new();
    let mut s = -border;
    while s < n - border {
        starts.push(s);
        s += step;
    }
    if n > step {
        if let Some(last) = starts.last_mut() {
            *last = n - (chunk - border);
        }
    }
    starts
}

/// One chunk's input: frames `start .. start + chunk` of the piece, zeros outside it. `width` values per frame.
pub fn chunk_input(spect: &[f32], width: usize, start: isize, chunk: usize) -> Vec<f32> {
    let n = (spect.len() / width) as isize;
    let mut out = vec![0f32; chunk * width];
    let (a, b) = (start.max(0), (start + chunk as isize).min(n));
    if a < b {
        let off = (a - start) as usize;
        out[off * width..(off + (b - a) as usize) * width].copy_from_slice(&spect[a as usize * width..b as usize * width]);
    }
    out
}

/// Puts the chunks' predictions together (`aggregate_prediction`, "keep first"): each chunk contributes its
/// frames `border .. chunk − border`, written to `start + border ..`; where chunks overlap the earlier wins.
pub fn stitch(preds: &[Vec<f32>], starts: &[isize], n: usize, chunk: usize, border: usize) -> Vec<f32> {
    let mut out = vec![UNSET; n];
    for (pred, &start) in preds.iter().zip(starts).rev() {
        for i in border..chunk.saturating_sub(border).min(pred.len()) {
            let at = start + i as isize;
            if at >= 0 && (at as usize) < n {
                out[at as usize] = pred[i];
            }
        }
    }
    out
}

/// Beat and downbeat logits per frame for a log-mel spectrogram ([frame][128]).
pub fn logits(spect: &[f32], model: &Arc<models::Model>) -> Result<(Vec<f32>, Vec<f32>), String> {
    logits_until(spect, model, &|| false)
}

/// [`logits`], giving up with [`CANCELLED`] before the next chunk (30 s of audio) once `cancelled` says so.
pub fn logits_until(spect: &[f32], model: &Arc<models::Model>, cancelled: &dyn Fn() -> bool) -> Result<(Vec<f32>, Vec<f32>), String> {
    let n = spect.len() / N_MELS;
    if n == 0 {
        return Ok((Vec::new(), Vec::new()));
    }
    let starts = chunk_starts(n, CHUNK, BORDER);
    let (mut pb, mut pd) = (Vec::with_capacity(starts.len()), Vec::with_capacity(starts.len()));
    for &s in &starts {
        if cancelled() {
            return Err(CANCELLED.into());
        }
        let (b, d) = models::run_beat_this(model, &chunk_input(spect, N_MELS, s, CHUNK))?;
        pb.push(b);
        pd.push(d);
    }
    Ok((stitch(&pb, &starts, n, CHUNK, BORDER), stitch(&pd, &starts, n, CHUNK, BORDER)))
}

// ------------------------------------------------------------------------------------------ post-processing

/// Peak frames of a logit curve: the maximum within ±3 frames and above 0 (probability over one half);
/// runs of adjacent peak frames become their mean (`deduplicate_peaks`, width 1).
pub fn pick_peaks(logit: &[f32]) -> Vec<f64> {
    let n = logit.len();
    let mut out: Vec<f64> = Vec::new();
    let (mut p, mut c, mut have) = (0f64, 1usize, false);
    for i in 0..n {
        let v = logit[i];
        if !(v > 0.0) {
            continue;
        }
        let (a, b) = (i.saturating_sub(3), (i + 4).min(n));
        if logit[a..b].iter().any(|&w| w > v) {
            continue;
        }
        let f = i as f64;
        if have && f - p <= 1.0 {
            c += 1;
            p += (f - p) / c as f64;
        } else {
            if have {
                out.push(p);
            }
            p = f;
            c = 1;
            have = true;
        }
    }
    if have {
        out.push(p);
    }
    out
}

/// The reference's "minimal" post-processor: beat and downbeat times in seconds; every downbeat is moved onto
/// the nearest beat (the earlier one on a tie) and duplicates are dropped.
pub fn postprocess(beat: &[f32], downbeat: &[f32]) -> (Vec<f64>, Vec<f64>) {
    let beats: Vec<f64> = pick_peaks(beat).into_iter().map(|f| f / FPS).collect();
    let mut downs: Vec<f64> = pick_peaks(downbeat).into_iter().map(|f| f / FPS).collect();
    if !beats.is_empty() {
        for d in downs.iter_mut() {
            let j = beats.partition_point(|&b| b < *d);
            let mut best = j.min(beats.len() - 1);
            if j > 0 && (*d - beats[j - 1]).abs() <= (beats[best] - *d).abs() {
                best = j - 1;
            }
            *d = beats[best];
        }
    }
    downs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    downs.dedup();
    (beats, downs)
}

// ---------------------------------------------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mel_filterbank_matches_torchaudio() {
        // beat_this.preprocessing.LogMelSpect().spect_class.mel_scale.fb (torchaudio 2.x), [bin, mel, value]
        let want: [(usize, usize, f32); 13] = [
            (2, 0, 0.5115263),
            (3, 0, 0.6454878),
            (3, 1, 0.3545122),
            (10, 5, 0.0),
            (40, 20, 0.0),
            (100, 60, 0.0),
            (200, 90, 0.0),
            (300, 105, 0.0),
            (400, 118, 0.28753713),
            (480, 125, 0.3668104),
            (505, 127, 0.43963504),
            (510, 127, 0.06316501),
            (511, 127, 0.0),
        ];
        let fb = mel_filterbank();
        assert_eq!(fb.len(), 513 * 128);
        for (k, m, v) in want {
            let got = fb[k * N_MELS + m];
            assert!((got - v).abs() < 2e-5, "fb[{k}, {m}] = {got}, torchaudio {v}");
        }
        let sum: f64 = fb.iter().map(|v| *v as f64).sum();
        assert!((sum - 502.20560402882984).abs() < 1e-2, "sum {sum}");
        // first and last non-zero bin of bands 0, 1, 64, 127
        let sp = sparse_filterbank();
        for (m, a, b) in [(0usize, 2usize, 3usize), (1, 3, 4), (64, 93, 97), (127, 485, 510)] {
            assert_eq!((sp[m].0, sp[m].0 + sp[m].1.len() - 1), (a, b), "band {m}");
        }
    }

    /// The signal the reference numbers below were computed on (perform/ml/ML.md, "Beat This").
    fn det_signal(n: usize) -> Vec<f32> {
        use std::f64::consts::PI;
        let mut s: u32 = 12345;
        (0..n)
            .map(|i| {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = s as f64 / 4294967296.0 - 0.5;
                let t = i as f64 / 22050.0;
                (0.4 * (2.0 * PI * 220.0 * t).sin() + 0.3 * (2.0 * PI * 3520.5 * t).sin() + 0.2 * noise) as f32
            })
            .collect()
    }

    #[test]
    fn log_mel_matches_python() {
        // LogMelSpect(device="cpu")(signal): [frame, mel, value]; shape (101, 128), sum 59483.100
        let want: [(usize, usize, f32); 11] = [
            (0, 0, 6.343384),
            (0, 10, 6.04919),
            (1, 25, 2.4381683),
            (50, 0, 3.474732),
            (50, 25, 2.5634549),
            (50, 64, 4.6130767),
            (50, 95, 5.2413435),
            (50, 127, 6.1558976),
            (99, 3, 4.006043),
            (100, 26, 3.2743847),
            (100, 100, 5.73946),
        ];
        let mel = log_mel(&det_signal(44100));
        assert_eq!(mel.len(), 101 * 128);
        for (t, m, v) in want {
            let got = mel[t * N_MELS + m];
            assert!((got - v).abs() < 2e-3, "log-mel[{t}, {m}] = {got}, Python {v}");
        }
        let sum: f64 = mel.iter().map(|v| *v as f64).sum();
        assert!((sum - 59483.100063622).abs() < 1.0, "sum {sum}");
        assert!(log_mel(&[0.0; 100]).is_empty());
    }

    fn sine(f: f64, sr: u32, n: usize) -> Vec<f32> {
        (0..n).map(|i| (2.0 * std::f64::consts::PI * f * i as f64 / sr as f64).sin() as f32).collect()
    }

    #[test]
    fn resampler_keeps_the_band_and_rejects_above() {
        for sr in [44_100u32, 48_000, 96_000, 16_000, 32_000] {
            let n = sr as usize; // one second
            for f in [100.0, 1000.0, 5000.0] {
                let y = resample(&sine(f, sr, n), sr, SAMPLE_RATE);
                assert_eq!(y.len(), 22050, "{sr}");
                let want = sine(f, SAMPLE_RATE, 22050);
                // away from the ends (the filter sees zeros beyond them)
                let err = (2000..20000).map(|i| (y[i] - want[i]).abs()).fold(0f32, f32::max);
                assert!(err < 2e-4, "{sr} Hz → 22 050 Hz, {f} Hz tone: error {err}");
            }
            if sr > 30_000 {
                // above the new Nyquist: gone (not aliased)
                let y = resample(&sine(13_000.0, sr, n), sr, SAMPLE_RATE);
                let peak = (2000..20000).map(|i| y[i].abs()).fold(0f32, f32::max);
                assert!(peak < 1e-4, "{sr}: 13 kHz leaks {peak}");
            }
        }
        assert_eq!(resample(&[0.5; 10], 22_050, 22_050), vec![0.5; 10]);
        assert!(resample(&[], 44_100, 22_050).is_empty());
        // constant in, constant out
        let y = resample(&vec![0.25f32; 44_100], 44_100, 22_050);
        assert!((y[11_000] - 0.25).abs() < 1e-6);
    }

    #[test]
    fn chunk_starts_as_the_reference() {
        // numpy: split_piece(spect, 1500, 6)[1] for these lengths
        assert_eq!(chunk_starts(100, 1500, 6), vec![-6]);
        assert_eq!(chunk_starts(1488, 1500, 6), vec![-6]);
        assert_eq!(chunk_starts(1490, 1500, 6), vec![-6, -4]);
        assert_eq!(chunk_starts(1500, 1500, 6), vec![-6, 6]);
        assert_eq!(chunk_starts(3000, 1500, 6), vec![-6, 1482, 1506]);
        assert_eq!(chunk_starts(12001, 1500, 6), vec![-6, 1482, 2970, 4458, 5946, 7434, 8922, 10410, 10507]);
        // every frame is covered by the kept part of some chunk
        for n in [1usize, 7, 1487, 1488, 1489, 1494, 1500, 2976, 2977, 5000, 17132] {
            let starts = chunk_starts(n, 1500, 6);
            let preds: Vec<Vec<f32>> = starts.iter().map(|_| vec![1.0; 1500]).collect();
            let out = stitch(&preds, &starts, n, 1500, 6);
            assert!(out.iter().all(|&v| v == 1.0), "n = {n}");
        }
    }

    #[test]
    fn chunks_are_cut_padded_and_stitched_keep_first() {
        // a "spectrogram" of width 2 whose values name their frame; chunk 10, border 2
        let n = 23usize;
        let spect: Vec<f32> = (0..n).flat_map(|t| [t as f32 + 1.0, -(t as f32 + 1.0)]).collect();
        let starts = chunk_starts(n, 10, 2);
        assert_eq!(starts, vec![-2, 4, 10, 15]);
        let c0 = chunk_input(&spect, 2, starts[0], 10);
        assert_eq!(&c0[..6], &[0.0, 0.0, 0.0, 0.0, 1.0, -1.0]);
        let c3 = chunk_input(&spect, 2, starts[3], 10);
        assert_eq!(&c3[14..], &[23.0, -23.0, 0.0, 0.0, 0.0, 0.0]);
        // a "model" that returns chunk index·100 + the frame it saw
        let preds: Vec<Vec<f32>> = starts
            .iter()
            .enumerate()
            .map(|(i, &s)| chunk_input(&spect, 2, s, 10).chunks(2).map(|f| i as f32 * 100.0 + f[0]).collect())
            .collect();
        let out = stitch(&preds, &starts, n, 10, 2);
        for (t, v) in out.iter().enumerate() {
            let chunk = (v / 100.0).floor() as usize;
            assert_eq!(v - chunk as f32 * 100.0, t as f32 + 1.0, "frame {t}");
            // the earliest chunk whose kept part covers the frame
            let first = starts.iter().position(|&s| t as isize >= s + 2 && (t as isize) < s + 8).unwrap();
            assert_eq!(chunk, first, "frame {t}");
        }
        // frames no chunk covers stay at −1000
        assert_eq!(stitch(&[vec![5.0; 10]], &[-2], 12, 10, 2)[6..], [-1000.0; 6]);
    }

    #[test]
    fn peak_picking_as_the_reference() {
        let mut l = vec![-5.0f32; 60];
        l[0] = 1.0; // a peak at the very start
        l[10] = 2.0;
        l[12] = 3.0; // within ±3 of 10: only the larger stays
        l[20] = 4.0;
        l[21] = 4.0; // equal neighbours: both are maxima, merged to 20.5
        l[30] = -0.5; // a maximum, but under 0
        l[40] = 1.0;
        l[44] = 1.0; // 4 apart: both stay
        l[50] = 2.0;
        l[51] = 2.0;
        l[52] = 2.0; // three adjacent: the reference compares with the running mean (50.5), so 52 stands alone
        l[59] = 0.1; // a peak at the very end
        assert_eq!(pick_peaks(&l), vec![0.0, 12.0, 20.5, 40.0, 44.0, 50.5, 52.0, 59.0]);
        assert!(pick_peaks(&[]).is_empty());
        assert!(pick_peaks(&[-1000.0; 20]).is_empty());
        assert!(pick_peaks(&[0.0; 20]).is_empty()); // logit > 0, strictly
    }

    #[test]
    fn downbeats_snap_to_beats() {
        let mut b = vec![-5.0f32; 200];
        let mut d = vec![-5.0f32; 200];
        for i in [10, 35, 60, 85, 110] {
            b[i] = 3.0;
        }
        d[12] = 2.0; // → beat at 10
        d[58] = 2.0; // → 60
        d[64] = 1.0; // → 60 again: one downbeat
        d[150] = 1.0; // → the last beat
        let (beats, downs) = postprocess(&b, &d);
        assert_eq!(beats, vec![0.2, 0.7, 1.2, 1.7, 2.2]);
        assert_eq!(downs, vec![0.2, 1.2, 2.2]);
        // no beats: downbeats stay where they are
        let (beats, downs) = postprocess(&[-5.0; 200], &d);
        assert!(beats.is_empty());
        assert_eq!(downs, vec![0.24, 1.16, 1.28, 3.0]);
    }

    #[test]
    fn missing_model_is_an_error_not_a_panic() {
        if available() {
            return;
        }
        assert!(track(&vec![0.0; 44_100], 44_100).is_err());
    }
}
