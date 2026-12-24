//! The music structure model: All-In-One (Kim & Nam 2023, `mir-aidj/all-in-one`, MIT; the 8 Harmonix folds),
//! without Python. See perform/ml/SECTIONS_MODELS.md.
//!
//! four stems at 44.1 kHz mono (bass, drums, other, vocals: htdemucs, i.e. Summit's own stems) → per stem a
//! log-filtered spectrogram as madmom makes it (frames of 2048 every 441 samples = 100 fps, centred, symmetric
//! Hann, magnitude; 81 triangular bands, 12 per octave from 30 Hz to 17 kHz, area-normalised; `log10(1 + x)`)
//! → the model (ONNX, any number of frames) → per frame: beat, downbeat and section-boundary activations and a
//! distribution over ten functions (start, end, intro, outro, break, bridge, inst, solo, verse, chorus).
//!
//! [`reference_segments`] is the reference's own decoding (`allin1.postprocessing.functional`), kept for the
//! parity test. The app decodes on the beat grid instead (`summit_analysis`' section fusion), because the
//! reference keeps boundaries at least 12 s apart, which loses short builds.
//!
//! The model is `allin1/harmonix-fold<N>.onnx` in the models directory, one graph per cross-validation fold
//! (made by `perform/ml/tools/sections/export_allin1.py`); the folds found are averaged. When it is absent [`available`] is false and [`run`] returns
//! an error; the caller keeps the DSP sections and says so.

use std::time::Instant;

use realfft::RealFftPlanner;

use crate::models;

pub const SAMPLE_RATE: u32 = 44_100;
pub const FRAME: usize = 2048;
pub const HOP: usize = 441;
pub const FPS: f64 = 100.0;
pub const BANDS: usize = 81;
pub const STEMS: usize = 4;
/// The model's input order.
pub const STEM_NAMES: [&str; STEMS] = ["bass", "drums", "other", "vocals"];
pub const LABELS: [&str; 10] = ["start", "end", "intro", "outro", "break", "bridge", "inst", "solo", "verse", "chorus"];
pub const N_LABELS: usize = LABELS.len();
const F_MIN: f64 = 30.0;
const F_MAX: f64 = 17_000.0;
const F_REF: f64 = 440.0;

/// Folds run side by side, one thread each (measured: 8 single-threaded sessions in parallel finish in about
/// half the time of the 8 folds in one 4-thread session; SECTIONS_MODELS.md). `SUMMIT_ALLIN1_FOLDS=n` uses
/// only the first n installed folds (faster, a little less steady), `SUMMIT_ALLIN1_PARALLEL=n` caps how many
/// run at once.
pub const DEFAULT_PARALLEL: usize = 8;

/// The first fold's file (what "installed" means; the others sit next to it).
pub fn model_path() -> std::path::PathBuf {
    models::allin1_fold_path(0)
}

pub fn available() -> bool {
    !models::allin1_folds_present().is_empty()
}

/// The folds a run uses: the installed ones, cut to `SUMMIT_ALLIN1_FOLDS` when set.
pub fn folds() -> Vec<usize> {
    let mut f = models::allin1_folds_present();
    if let Some(n) = std::env::var("SUMMIT_ALLIN1_FOLDS").ok().and_then(|s| s.parse::<usize>().ok()) {
        f.truncate(n.max(1));
    }
    f
}

/// One triangular band: its first FFT bin and its weights.
#[derive(Clone, Debug)]
pub struct Band {
    pub start: usize,
    pub weights: Vec<f32>,
}

/// madmom's `LogarithmicFilterbank(fft_frequencies(1024, 44100), num_bands=12, fmin=30, fmax=17000,
/// norm_filters=True, unique_filters=True)`: 81 bands.
pub fn filterbank() -> Vec<Band> {
    let nbins = FRAME / 2;
    let binf = |i: usize| i as f64 * SAMPLE_RATE as f64 / FRAME as f64;
    let left = ((F_MIN / F_REF).log2() * 12.0).floor() as i64;
    let right = ((F_MAX / F_REF).log2() * 12.0).ceil() as i64;
    let mut bins: Vec<usize> = vec![];
    for k in left..right {
        let f = F_REF * 2f64.powf(k as f64 / 12.0);
        if f < F_MIN || f > F_MAX {
            continue;
        }
        // np.searchsorted (left), clipped to 1..nbins-1, then the nearer of the two neighbours (ties: the right one)
        let mut i = (0..nbins).find(|&i| binf(i) >= f).unwrap_or(nbins).clamp(1, nbins - 1);
        if f - binf(i - 1) < binf(i) - f {
            i -= 1;
        }
        if bins.last() != Some(&i) {
            bins.push(i);
        }
    }
    bins.windows(3)
        .map(|w| {
            let (start, mut center, mut stop) = (w[0], w[1], w[2]);
            if stop - start < 2 {
                center = start;
                stop = start + 1;
            }
            let (c, n) = (center - start, stop - start);
            let mut weights: Vec<f32> = (0..n)
                .map(|i| if i < c { i as f32 / c as f32 } else { 1.0 - (i - c) as f32 / (n - c) as f32 })
                .collect();
            let sum: f32 = weights.iter().sum();
            weights.iter_mut().for_each(|x| *x /= sum);
            Band { start, weights }
        })
        .collect()
}

/// `np.hanning(n)`.
fn hanning(n: usize) -> Vec<f32> {
    (0..n).map(|i| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (n - 1) as f64).cos()) as f32).collect()
}

/// The log-filtered spectrogram of one stem (mono, 44.1 kHz, full scale ±1): `frames × 81`, row-major.
/// `frames = ceil(len / 441)`; frame i is centred on sample 441·i (zeros outside the signal).
pub fn spectrogram(x: &[f32]) -> Vec<f32> {
    let frames = x.len().div_ceil(HOP);
    let fb = filterbank();
    debug_assert_eq!(fb.len(), BANDS);
    let win = hanning(FRAME);
    let mut planner = RealFftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(FRAME);
    let mut buf = fft.make_input_vec();
    let mut spec = fft.make_output_vec();
    let mut scratch = fft.make_scratch_vec();
    let mut mag = vec![0f32; FRAME / 2];
    let mut out = vec![0f32; frames * BANDS];
    for f in 0..frames {
        let start = (f * HOP) as isize - (FRAME / 2) as isize;
        for (i, b) in buf.iter_mut().enumerate() {
            let s = start + i as isize;
            *b = if s >= 0 && (s as usize) < x.len() { x[s as usize] * win[i] } else { 0.0 };
        }
        fft.process_with_scratch(&mut buf, &mut spec, &mut scratch).expect("fft");
        for (m, c) in mag.iter_mut().zip(spec.iter()) {
            *m = (c.re * c.re + c.im * c.im).sqrt();
        }
        let row = &mut out[f * BANDS..(f + 1) * BANDS];
        for (o, band) in row.iter_mut().zip(fb.iter()) {
            let s: f32 = band.weights.iter().zip(&mag[band.start..]).map(|(w, m)| w * m).sum();
            *o = (1.0 + s).log10();
        }
    }
    out
}

/// The model's input for four stems (the order of [`STEM_NAMES`]): `4 × frames × 81`, and `frames`.
/// Stems of different lengths are cut to the shortest.
pub fn stem_spectrograms(stems: [&[f32]; STEMS]) -> (Vec<f32>, usize) {
    let n = stems.iter().map(|s| s.len()).min().unwrap_or(0);
    let q = crate::qos::current(); // [r35] not inherited on macOS
    let specs: Vec<Vec<f32>> = std::thread::scope(|sc| {
        let hs: Vec<_> = stems
            .iter()
            .map(|s| {
                sc.spawn(move || {
                    crate::qos::set(q);
                    spectrogram(&s[..n])
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().expect("spectrogram")).collect()
    });
    let frames = n.div_ceil(HOP);
    let mut out = Vec::with_capacity(STEMS * frames * BANDS);
    for s in &specs {
        out.extend_from_slice(s);
    }
    (out, frames)
}

/// Per frame and stem, a level in dB: `20·log10` of the summed band magnitudes (`frames × 4`, row-major, in
/// the order of [`STEM_NAMES`]). What the section decoder reads "drums in / bass out" from.
pub fn stem_levels_db(spec: &[f32], frames: usize) -> Vec<f32> {
    let mut out = vec![0f32; frames * STEMS];
    for k in 0..STEMS {
        for f in 0..frames {
            let row = &spec[(k * frames + f) * BANDS..(k * frames + f + 1) * BANDS];
            let lin: f32 = row.iter().map(|v| 10f32.powf(*v) - 1.0).sum();
            out[f * STEMS + k] = 20.0 * (lin + 1e-3).log10();
        }
    }
    out
}

/// What the model says per frame (100 per second).
#[derive(Clone, Debug)]
pub struct Activations {
    pub frames: usize,
    /// Sigmoid of the logits, 0..1.
    pub beat: Vec<f32>,
    pub downbeat: Vec<f32>,
    /// Section-boundary activation.
    pub section: Vec<f32>,
    /// `frames × 10` (softmax over [`LABELS`]), row-major.
    pub function: Vec<f32>,
    /// How many folds were averaged.
    pub folds: usize,
    /// The spectrograms / the model, in milliseconds (the first model call also loads it).
    pub front_ms: f64,
    pub model_ms: f64,
}

impl Activations {
    pub fn function_at(&self, frame: usize) -> &[f32] {
        &self.function[frame * N_LABELS..(frame + 1) * N_LABELS]
    }

    /// Mean function distribution over frames `[a, b)`.
    pub fn function_mean(&self, a: usize, b: usize) -> [f32; N_LABELS] {
        let (a, b) = (a.min(self.frames), b.min(self.frames));
        let mut m = [0f32; N_LABELS];
        if b <= a {
            return m;
        }
        for f in a..b {
            for (o, v) in m.iter_mut().zip(self.function_at(f)) {
                *o += v;
            }
        }
        m.iter_mut().for_each(|x| *x /= (b - a) as f32);
        m
    }
}

fn sigmoid(v: &[f32]) -> Vec<f32> {
    v.iter().map(|x| 1.0 / (1.0 + (-x).exp())).collect()
}

/// [memory] What one fold needs while it runs (measured: 0.80 GB for 36,000 frames, 6 minutes).
const BYTES_PER_FRAME: usize = 23_000;

/// Folds side by side for a song of `frames`: together they stay within a tenth of the Mac's memory (24 GB: 2 or 3
/// at a time for a 6-minute song instead of 8, which took 6 GB).
pub fn parallel_for(frames: usize, ram: usize) -> usize {
    (ram / 10 / (frames.max(1) * BYTES_PER_FRAME)).clamp(1, DEFAULT_PARALLEL)
}

fn ram() -> usize {
    extern "C" {
        fn sysconf(name: i32) -> isize;
    }
    #[cfg(target_os = "macos")]
    const NAMES: (i32, i32) = (200, 29); // _SC_PHYS_PAGES, _SC_PAGESIZE
    #[cfg(not(target_os = "macos"))]
    const NAMES: (i32, i32) = (85, 30);
    // SAFETY: two plain queries.
    let (pages, page) = unsafe { (sysconf(NAMES.0), sysconf(NAMES.1)) };
    if pages > 0 && page > 0 { pages as usize * page as usize } else { 8 << 30 }
}

#[cfg(test)]
mod memory_tests {
    use super::*;

    #[test]
    fn folds_side_by_side_fit_the_mac() {
        const GB: usize = 1 << 30;
        assert_eq!(parallel_for(36_000, 24 * GB), 3);
        assert_eq!(parallel_for(360_000, 8 * GB), 1, "an hour-long mix");
        assert_eq!(parallel_for(18_000, 128 * GB), 8);
        assert!((4 * GB..4096 * GB).contains(&ram()), "{}", ram());
    }
}

/// The model on ready spectrograms (`4 × frames × 81`), with the installed folds.
pub fn run_spec(spec: &[f32], frames: usize) -> Result<Activations, String> {
    let parallel = std::env::var("SUMMIT_ALLIN1_PARALLEL").ok().and_then(|s| s.parse().ok()).unwrap_or_else(|| parallel_for(frames, ram()));
    run_spec_with(spec, frames, &folds(), parallel)
}

pub fn run_spec_with(spec: &[f32], frames: usize, folds: &[usize], parallel: usize) -> Result<Activations, String> {
    if frames < 8 {
        return Err("allin1: too short".into());
    }
    let t = Instant::now();
    let o = models::run_allin1(folds, parallel, 1, spec, frames)?;
    let mut function = o.function;
    for row in function.chunks_exact_mut(N_LABELS) {
        let mx = row.iter().cloned().fold(f32::MIN, f32::max);
        let mut sum = 0.0;
        row.iter_mut().for_each(|x| {
            *x = (*x - mx).exp();
            sum += *x;
        });
        row.iter_mut().for_each(|x| *x /= sum);
    }
    Ok(Activations {
        frames,
        beat: sigmoid(&o.beat),
        downbeat: sigmoid(&o.downbeat),
        section: sigmoid(&o.section),
        function,
        folds: folds.len(),
        front_ms: 0.0,
        model_ms: t.elapsed().as_secs_f64() * 1000.0,
    })
}

/// Spectrograms + model for four stems (mono, 44.1 kHz, the order of [`STEM_NAMES`]).
pub fn run(stems: [&[f32]; STEMS]) -> Result<Activations, String> {
    if !available() {
        return Err(format!("model missing: {}", model_path().display()));
    }
    let t = Instant::now();
    let (spec, frames) = stem_spectrograms(stems);
    let front_ms = t.elapsed().as_secs_f64() * 1000.0;
    let mut a = run_spec(&spec, frames)?;
    a.front_ms = front_ms;
    Ok(a)
}

/// A segment as the reference reports it.
#[derive(Clone, Debug, PartialEq)]
pub struct RefSegment {
    pub start: f64,
    pub end: f64,
    pub label: &'static str,
}

/// `allin1.postprocessing.helpers.local_maxima(filter_size)`: values that are the maximum of their centred
/// window, zero elsewhere.
fn local_maxima(v: &[f32], filter: usize) -> Vec<f32> {
    let h = filter / 2;
    (0..v.len())
        .map(|i| {
            let (a, b) = (i.saturating_sub(h), (i + h + 1).min(v.len()));
            let mx = v[a..b].iter().cloned().fold(f32::MIN, f32::max);
            if v[i] == mx {
                v[i]
            } else {
                0.0
            }
        })
        .collect()
}

/// The reference's boundary frames: `local_maxima` (±48 frames), then `peak_picking` with 12 s on both sides
/// (the maximum of its window, above zero, and above the mean of the two sides' means).
pub fn reference_boundaries(section: &[f32]) -> Vec<usize> {
    let p = local_maxima(section, 4 * 24 + 1);
    let n = p.len();
    let w = 12 * FPS as usize;
    // prefix sums for the window means (zero padding outside)
    let mut pre = vec![0f64; n + 1];
    for i in 0..n {
        pre[i + 1] = pre[i] + p[i] as f64;
    }
    let sum = |a: isize, b: isize| -> f64 { pre[b.clamp(0, n as isize) as usize] - pre[a.clamp(0, n as isize) as usize] };
    let mut out = vec![];
    for i in 0..n {
        if p[i] <= 0.0 {
            continue;
        }
        let (a, b) = (i.saturating_sub(w), (i + w + 1).min(n));
        let mx = p[a..b].iter().cloned().fold(0f32, f32::max);
        if p[i] != mx {
            continue;
        }
        let i_ = i as isize;
        let past = sum(i_ - w as isize, i_) / w as f64;
        let future = sum(i_ + 1, i_ + 1 + w as isize) / w as f64;
        if p[i] as f64 - (past + future) / 2.0 > 0.0 {
            out.push(i);
        }
    }
    out
}

/// The reference's segments (`postprocess_functional_structure`): boundaries as above, each segment labelled
/// with the largest mean function probability.
pub fn reference_segments(a: &Activations) -> Vec<RefSegment> {
    let n = a.frames;
    let mut cuts: Vec<usize> = reference_boundaries(&a.section).into_iter().filter(|&f| f > 0).collect();
    cuts.insert(0, 0);
    cuts.push(n);
    cuts.windows(2)
        .filter(|w| w[1] > w[0])
        .map(|w| {
            let m = a.function_mean(w[0], w[1]);
            let best = (0..N_LABELS).max_by(|&x, &y| m[x].total_cmp(&m[y])).unwrap();
            RefSegment { start: w[0] as f64 / FPS, end: w[1] as f64 / FPS, label: LABELS[best] }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filterbank_shape() {
        let fb = filterbank();
        assert_eq!(fb.len(), BANDS);
        // area-normalised, inside the spectrum, centres rising
        for b in &fb {
            assert!((b.weights.iter().sum::<f32>() - 1.0).abs() < 1e-5);
            assert!(b.start + b.weights.len() <= FRAME / 2);
        }
        assert!(fb.windows(2).all(|w| w[0].start <= w[1].start));
        // the lowest band is bins 1..3 with its peak on bin 2 (madmom: [0, 1]); the top ones are wide
        assert_eq!((fb[0].start, fb[0].weights.clone()), (1, vec![0.0, 1.0]));
        assert!(fb[BANDS - 1].weights.len() > 60);
    }

    #[test]
    fn spectrogram_of_a_sine() {
        // 1 kHz at half scale: the peak band sits at 1 kHz, frames = ceil(len / hop)
        let x: Vec<f32> = (0..44_100).map(|i| 0.5 * (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / 44_100.0).sin()).collect();
        let s = spectrogram(&x);
        assert_eq!(s.len(), 100 * BANDS);
        let row = &s[50 * BANDS..51 * BANDS];
        let peak = (0..BANDS).max_by(|&a, &b| row[a].total_cmp(&row[b])).unwrap();
        let fb = filterbank();
        let centre = fb[peak].start + fb[peak].weights.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
        let hz = centre as f64 * 44_100.0 / 2048.0;
        assert!((hz - 1000.0).abs() < 40.0, "peak band at {hz} Hz");
        assert!(s.iter().all(|v| v.is_finite() && *v >= 0.0));
    }

    #[test]
    fn reference_peaks() {
        // two clear peaks 30 s apart and a smaller one 5 s after the first: the small one loses its 12 s window
        let mut v = vec![0f32; 6000];
        v[1000] = 0.9;
        v[1500] = 0.5;
        v[4000] = 0.8;
        assert_eq!(reference_boundaries(&v), vec![1000, 4000]);
    }
}
