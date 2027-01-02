//! Tracks: whole-file decode to f32 stereo at the engine rate, plus analysis (waveform, beat phase).

use std::path::Path;

pub const WAVEFORM_BINS_PER_SECOND: u32 = 150;

/// A decoded track, immutable once built. Shared with the audio thread through an `Arc`.
pub struct Track {
    /// Interleaved stereo f32 at `sample_rate`.
    pub samples: Vec<f32>,
    pub frames: usize,
    pub sample_rate: u32,
    pub bpm: Option<f64>,
    /// Seconds to the first beat of the grid, in [0, 60/bpm).
    pub beat_offset: f64,
    /// Waveform summary: per bin [low, mid, high] peaks.
    pub waveform: Vec<u8>,
    /// [sync] Constant grid from `bpm` + `beat_offset` (frames at `sample_rate`), until the app
    /// sends the track's analysed grids (`Msg::Grids`).
    pub grid: Option<crate::grid::Grid>,
    /// [fidelity] The file's own sample rate before conversion to `sample_rate`.
    pub source_rate: u32,
    /// Automatic gain, dB (`limiter::auto_gain_db`; 0 until the loader sets it).
    pub gain_db: f64,
    /// More boost, dB, used only while the master limiter is there to take the peaks
    /// (`limiter::auto_gain_over_db`; 0 until the loader sets it).
    pub gain_over_db: f64,
    /// [sound] The largest sample value in `samples`: the ceiling of the key-lock peak stage (`peakshave`).
    pub peak: f32,
    /// Seconds of the file that are damaged: silence, or missing at its end.
    pub damaged: f64,
    /// First frame whose amplitude reaches −60 dBFS (0.001), for Auto-Cue on load.
    pub first_audio_frame: usize,
}

/// −60 dBFS amplitude threshold for Auto-Cue (`10^(-60/20)`).
pub const AUTO_CUE_THRESHOLD: f32 = 0.001;

/// First stereo frame at or above −60 dBFS (0 when silent or already audible at frame 0).
pub fn first_audio_frame(x: &[f32]) -> usize {
    for (i, lr) in x.chunks_exact(2).enumerate() {
        if lr[0].abs() >= AUTO_CUE_THRESHOLD || lr[1].abs() >= AUTO_CUE_THRESHOLD {
            return i;
        }
    }
    0
}

/// The largest sample value (four at a time: 25 million samples in a few milliseconds, on the loader's thread).
pub fn sample_peak(x: &[f32]) -> f32 {
    let mut m = [0f32; 8];
    let mut c = x.chunks_exact(8);
    for v in &mut c {
        for k in 0..8 {
            m[k] = m[k].max(v[k].abs());
        }
    }
    c.remainder().iter().chain(m.iter()).fold(0f32, |a, v| a.max(v.abs()))
}

fn est_grid(bpm: Option<f64>, offset: f64, sr: u32) -> Option<crate::grid::Grid> {
    bpm.map(|b| crate::grid::Grid::constant(b, offset, 1, 4, sr))
}

impl Track {
    /// Build from interleaved stereo samples (already at the engine rate). Runs the analysis.
    pub fn from_samples(samples: Vec<f32>, sample_rate: u32, bpm: Option<f64>) -> Track {
        let frames = samples.len() / 2;
        let bpm = bpm.filter(|b| b.is_finite() && *b > 20.0 && *b < 400.0);
        // The two analyses are independent: run them side by side.
        let (waveform, beat_offset) = std::thread::scope(|sc| {
            let grid = sc.spawn(|| bpm.map(|b| estimate_beat_offset(&samples, sample_rate, b)).unwrap_or(0.0));
            let w = waveform(&samples, sample_rate);
            (w, grid.join().unwrap_or(0.0))
        });
        let peak = sample_peak(&samples);
        let first_audio = first_audio_frame(&samples);
        Track { samples, frames, sample_rate, bpm, beat_offset, waveform, grid: est_grid(bpm, beat_offset, sample_rate), source_rate: sample_rate, gain_db: 0.0, gain_over_db: 0.0, peak, damaged: 0.0, first_audio_frame: first_audio }
    }

    /// Build from decoded audio at its own rate: resampling (both channels in parallel) and the
    /// analyses (on the native-rate audio; both are rate-independent) all run side by side.
    pub fn from_decoded(d: Decoded, sample_rate: u32, bpm: Option<f64>) -> Result<Track, String> {
        Self::from_decoded_cancel(d, sample_rate, bpm, None)
    }

    /// Like [`Track::from_decoded`], forwarding `cancel` into parallel resampling so superseded loads abort quickly.
    pub fn from_decoded_cancel(
        d: Decoded,
        sample_rate: u32,
        bpm: Option<f64>,
        cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> Result<Track, String> {
        Self::from_decoded_opts(d, sample_rate, bpm, false, cancel)
    }

    /// Like [`Track::from_decoded_cancel`], optionally skipping the beat-offset comb search when
    /// an authoritative library grid is already known, and capping total worker threads to 4.
    pub fn from_decoded_opts(
        mut d: Decoded,
        sample_rate: u32,
        bpm: Option<f64>,
        skip_beat_offset: bool,
        cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> Result<Track, String> {
        let bpm = bpm.filter(|b| b.is_finite() && *b > 20.0 && *b < 400.0);
        let src = d.sample_rate;
        let run_grid = bpm.filter(|_| !skip_beat_offset);
        let src_samples: &[f32] = &d.samples;
        let (samples, waveform, beat_offset) = std::thread::scope(|sc| {
            let grid = run_grid.map(|b| sc.spawn(move || estimate_beat_offset_cancel(src_samples, src, b, cancel)));
            let wave = sc.spawn(move || waveform_cancel(src_samples, src, cancel));
            // [perf] Already at the engine rate: keep the decoded buffer (no 100 MB copy per track).
            let samples = (src != sample_rate).then(|| resample_stereo_parallel_cancel(src_samples, src, sample_rate, cancel));
            let offset = grid.and_then(|g| g.join().ok()).unwrap_or(0.0);
            (samples, wave.join().unwrap_or_default(), offset)
        });
        if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
            return Err("cancelled".into());
        }
        let samples = match samples {
            Some(s) => {
                drop(d.samples); // release native-rate decode buffer before peak/first-audio scan
                s?
            }
            None => std::mem::take(&mut d.samples),
        };
        let frames = samples.len() / 2;
        let peak = sample_peak(&samples);
        let first_audio = first_audio_frame(&samples);
        Ok(Track { samples, frames, sample_rate, bpm, beat_offset, waveform, grid: est_grid(bpm, beat_offset, sample_rate), source_rate: src, gain_db: 0.0, gain_over_db: 0.0, peak, damaged: d.damaged, first_audio_frame: first_audio })
    }

    pub fn duration(&self) -> f64 {
        self.frames as f64 / self.sample_rate as f64
    }

    /// Waveform bytes in the contract format: u32 LE bins/second, then 3 × u8 per bin.
    pub fn waveform_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(4 + self.waveform.len());
        out.extend_from_slice(&WAVEFORM_BINS_PER_SECOND.to_le_bytes());
        out.extend_from_slice(&self.waveform);
        out
    }
}

/// Decoded audio as it came out of the file.
pub struct Decoded {
    pub samples: Vec<f32>, // interleaved stereo
    pub sample_rate: u32,
    /// Seconds that couldn't be decoded (`summit_codec::Info::damaged_frames`).
    pub damaged: f64,
}

/// Decode a whole file to interleaved stereo f32 at its own rate, through Summit's one decoder
/// (`summit_codec`: symphonia with Apple-exact gapless trims, AudioToolbox for HE-AAC on the Mac),
/// so the analysis, stems and lighting crates see the same samples as playback. Read-only.
pub fn decode_file(path: &Path) -> Result<Decoded, String> {
    decode_file_cancel(path, None)
}

/// Like [`decode_file`], aborting promptly if `cancel` is set by a superseding deck load.
pub fn decode_file_cancel(path: &Path, cancel: Option<&std::sync::atomic::AtomicBool>) -> Result<Decoded, String> {
    let opts = summit_codec::DecodeOptions { stereo: true, cancel, ..Default::default() };
    let mut pcm = summit_codec::decode(path, &opts).map_err(|e| e.to_string())?;
    if !(8_000..=384_000).contains(&pcm.sample_rate) {
        return Err(format!("invalid sample rate: {}", pcm.sample_rate));
    }
    drop_damage(&mut pcm.samples);
    let damaged = pcm.info.damaged_frames as f64 / pcm.sample_rate.max(1) as f64;
    Ok(Decoded { samples: pcm.samples, sample_rate: pcm.sample_rate, damaged })
}

/// Samples no sound has (not a number, infinite, or 36 dB past full scale, in a damaged float file) become silence: one
/// of them in an EQ or an echo stays there, and the whole mix was silent until the next start.
fn drop_damage(samples: &mut [f32]) {
    for x in samples {
        *x = if x.abs() < 64.0 { *x } else { 0.0 };
    }
}

/// Resample interleaved stereo with rubato's FFT resampler (fixed ratio).
pub fn resample(samples: Vec<f32>, from: u32, to: u32) -> Result<Vec<f32>, String> {
    if from == to {
        return Ok(samples);
    }
    use rubato::audioadapter_buffers::owned::InterleavedOwned;
    use rubato::{Fft, FixedSync, Resampler};
    let frames = samples.len() / 2;
    let input = InterleavedOwned::new_from(samples, 2, frames).map_err(|e| format!("resample: {e:?}"))?;
    let mut r = Fft::<f32>::new(from as usize, to as usize, 1024, 2, FixedSync::Both)
        .map_err(|e| format!("resample: {e}"))?;
    let out = r.process_all(&input, frames, None).map_err(|e| format!("resample: {e}"))?;
    Ok(out.take_data())
}

/// Resample interleaved stereo, one thread per channel.
pub fn resample_stereo_parallel(samples: &[f32], from: u32, to: u32) -> Result<Vec<f32>, String> {
    resample_stereo_parallel_cancel(samples, from, to, None)
}

/// Like [`resample_stereo_parallel`], resampling interleaved stereo in bounded chunks directly into a single
/// fallibly-reserved output buffer so sample-rate mismatches never allocate 2×–4× full-track copies and `cancel`
/// aborts within a single FFT chunk. For common rational rate pairs (44.1/48/88.2/96/192 kHz) and tracks longer
/// than ~6 s, partitions the output across P-cores using exact reduced-ratio phase alignment and overlap pre-roll.
pub fn resample_stereo_parallel_cancel(
    samples: &[f32],
    from: u32,
    to: u32,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<Vec<f32>, String> {
    use std::sync::atomic::Ordering;
    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
        return Err("cancelled".into());
    }
    if from == 0 || to == 0 {
        return Err(format!("invalid sample rate conversion: {from} -> {to}"));
    }
    if from == to {
        let mut out = Vec::new();
        out.try_reserve_exact(samples.len()).map_err(|_| "out of memory".to_string())?;
        out.extend_from_slice(samples);
        return Ok(out);
    }
    let frames = samples.len() / 2;
    if frames == 0 {
        return Ok(Vec::new());
    }
    let expected_out_frames = ((frames as f64) * (to as f64) / (from as f64)).round() as usize;
    let out_samples = expected_out_frames.checked_mul(2).ok_or_else(|| "out of memory".to_string())?;
    let mut out = Vec::new();
    out.try_reserve_exact(out_samples).map_err(|_| "out of memory".to_string())?;
    out.resize(out_samples, 0.0);

    let g = gcd_u64(from as u64, to as u64);
    let from_r = (from as u64 / g) as usize;
    let to_r = (to as u64 / g) as usize;
    let total_groups = expected_out_frames / to_r;
    let workers = std::thread::available_parallelism()
        .map(|n| n.get().clamp(1, 2))
        .unwrap_or(2);

    if workers == 1 || frames < 262_144 || from_r > 4096 || to_r > 4096 || total_groups < workers * 4 {
        resample_slice_into(samples, from, to, 0, expected_out_frames, &mut out, cancel)?;
        return Ok(out);
    }

    let groups_per_worker = total_groups.div_ceil(workers);
    let pre_blocks = 4096usize.div_ceil(from_r);
    let pre_in_frames = pre_blocks * from_r;
    let pre_out_frames = pre_blocks * to_r;

    let res: Result<(), String> = std::thread::scope(|sc| {
        let mut handles = Vec::with_capacity(workers);
        let mut rest = &mut out[..];
        let mut out_start = 0usize;
        let mut g_start = 0usize;
        while out_start < expected_out_frames {
            let is_last = g_start + groups_per_worker >= total_groups;
            let out_len = if is_last {
                expected_out_frames - out_start
            } else {
                (groups_per_worker * to_r).min(expected_out_frames - out_start)
            };
            let (slice, tail) = rest.split_at_mut(out_len * 2);
            rest = tail;
            let my_out_start = out_start;
            let my_in_start = g_start * from_r;
            let (in_begin, skip_pre_out) = if my_in_start >= pre_in_frames {
                (my_in_start - pre_in_frames, pre_out_frames)
            } else {
                (0, my_out_start)
            };
            handles.push(sc.spawn(move || {
                resample_slice_into(
                    &samples[in_begin * 2..],
                    from,
                    to,
                    skip_pre_out,
                    out_len,
                    slice,
                    cancel,
                )
            }));
            out_start += out_len;
            g_start += groups_per_worker;
        }
        let mut first_err = None;
        for h in handles {
            match h.join() {
                Ok(Ok(())) => {}
                Ok(Err(e)) if first_err.is_none() => first_err = Some(e),
                Err(_) if first_err.is_none() => first_err = Some("resample worker panicked".into()),
                _ => {}
            }
        }
        match first_err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    });
    res?;
    Ok(out)
}

fn gcd_u64(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

#[allow(clippy::too_many_arguments)]
fn resample_slice_into(
    samples: &[f32],
    from: u32,
    to: u32,
    extra_skip_out: usize,
    target_out_frames: usize,
    dst: &mut [f32],
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<(), String> {
    use rubato::audioadapter_buffers::direct::InterleavedSlice;
    use rubato::{Fft, FixedSync, Indexing, Resampler};
    use std::sync::atomic::Ordering;

    let frames = samples.len() / 2;
    let mut r = Fft::<f32>::new(from as usize, to as usize, 1024, 2, FixedSync::Both)
        .map_err(|e| format!("resample: {e}"))?;
    let out_max = r.output_frames_max();
    let mut chunk_out = vec![0f32; out_max.checked_mul(2).ok_or_else(|| "out of memory".to_string())?];
    let mut zeros: Vec<f32> = Vec::new();
    let mut skip_remaining = r.output_delay() + extra_skip_out;
    let mut in_pos = 0usize;
    let mut out_written = 0usize;

    while out_written < target_out_frames {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err("cancelled".into());
        }
        let in_need = r.input_frames_next();
        let out_need = r.output_frames_next();
        let out_slice = &mut chunk_out[..out_need * 2];
        let mut out_adapter = InterleavedSlice::new_mut(out_slice, 2, out_need)
            .map_err(|e| format!("resample: {e:?}"))?;
        let (consumed, produced) = if in_pos < frames {
            let avail = (frames - in_pos).min(in_need);
            let idx = if avail < in_need {
                Some(Indexing::new().partial_len(avail))
            } else {
                None
            };
            let in_adapter = InterleavedSlice::new(&samples[in_pos * 2..(in_pos + avail) * 2], 2, avail)
                .map_err(|e| format!("resample: {e:?}"))?;
            r.process_into_buffer(&in_adapter, &mut out_adapter, idx.as_ref())
                .map_err(|e| format!("resample: {e}"))?
        } else {
            if zeros.len() < in_need * 2 {
                zeros.resize(in_need * 2, 0.0);
            }
            let in_adapter = InterleavedSlice::new(&zeros[..in_need * 2], 2, in_need)
                .map_err(|e| format!("resample: {e:?}"))?;
            r.process_into_buffer(&in_adapter, &mut out_adapter, None)
                .map_err(|e| format!("resample: {e}"))?
        };
        in_pos = in_pos.saturating_add(consumed);
        let skip = skip_remaining.min(produced);
        skip_remaining -= skip;
        let keep = (produced - skip).min(target_out_frames - out_written);
        if keep > 0 {
            dst[out_written * 2..(out_written + keep) * 2]
                .copy_from_slice(&out_slice[skip * 2..(skip + keep) * 2]);
            out_written += keep;
        }
    }
    Ok(())
}

/// Scalar single-channel SVF for mono analysis passes (`waveform`, `estimate_beat_offset`).
#[derive(Clone, Copy)]
struct SvfMono {
    a1: f32,
    a2: f32,
    a3: f32,
    k: f32,
    ic1: f32,
    ic2: f32,
}

impl SvfMono {
    #[inline(always)]
    fn new(cutoff: f32, q: f32, sample_rate: f32) -> Self {
        let fc = cutoff.clamp(5.0, sample_rate * 0.49);
        let g = (std::f32::consts::PI * fc / sample_rate).tan();
        let k = 1.0 / q;
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        Self { a1, a2, a3, k, ic1: 0.0, ic2: 0.0 }
    }
    #[inline(always)]
    fn tick(&mut self, v0: f32) -> (f32, f32, f32) {
        let v3 = v0 - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = (v1 + v1) - self.ic1;
        self.ic2 = (v2 + v2) - self.ic2;
        let high = v0 - self.k * v1 - v2;
        (v2, v1, high)
    }
}

/// Scalar mono LR4 3-band isolator mirroring `dsp::Isolator` without stereo array indexing.
#[derive(Clone, Copy)]
struct IsolatorMono {
    x1: SvfMono,
    x1_lo: SvfMono,
    x1_hi: SvfMono,
    x2: SvfMono,
    x2_lo: SvfMono,
    x2_hi: SvfMono,
    ap2: SvfMono,
}

impl IsolatorMono {
    fn new(sample_rate: f32) -> Self {
        let q = std::f32::consts::FRAC_1_SQRT_2;
        let a = SvfMono::new(crate::dsp::EQ_LOW_HZ, q, sample_rate);
        let b = SvfMono::new(crate::dsp::EQ_HIGH_HZ, q, sample_rate);
        Self { x1: a, x1_lo: a, x1_hi: a, x2: b, x2_lo: b, x2_hi: b, ap2: b }
    }
    #[inline(always)]
    fn split(&mut self, x: f32) -> (f32, f32, f32) {
        let (l1, _, h1) = self.x1.tick(x);
        let (low4, _, _) = self.x1_lo.tick(l1);
        let (_, _, rest) = self.x1_hi.tick(h1);
        let (al, ab, ah) = self.ap2.tick(low4);
        let low = al - self.ap2.k * ab + ah;
        let (l2, _, h2) = self.x2.tick(rest);
        let (mid, _, _) = self.x2_lo.tick(l2);
        let (_, _, high) = self.x2_hi.tick(h2);
        (low, mid, high)
    }
}

/// Decode + resample to `sample_rate` + analyse.
pub fn load_track(path: &Path, sample_rate: u32, bpm: Option<f64>) -> Result<Track, String> {
    load_track_cancel(path, sample_rate, bpm, None)
}

/// Like [`load_track`], aborting decode if `cancel` becomes true.
pub fn load_track_cancel(
    path: &Path,
    sample_rate: u32,
    bpm: Option<f64>,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<Track, String> {
    load_track_opts(path, sample_rate, bpm, false, cancel)
}

/// Like [`load_track_cancel`], optionally skipping `estimate_beat_offset` when a library grid exists.
pub fn load_track_opts(
    path: &Path,
    sample_rate: u32,
    bpm: Option<f64>,
    skip_beat_offset: bool,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<Track, String> {
    Track::from_decoded_opts(decode_file_cancel(path, cancel)?, sample_rate, bpm, skip_beat_offset, cancel)
}

/// Per-bin [low, mid, high] peak magnitudes, 150 bins per second, as u8.
pub fn waveform(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    waveform_cancel(samples, sample_rate, None)
}

/// Like [`waveform`], stopping early when `cancel` is set. Uses scalar mono LR4 filters and
/// time-slices long tracks across P-cores directly into a single output buffer.
pub fn waveform_cancel(
    samples: &[f32],
    sample_rate: u32,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Vec<u8> {
    let sr = sample_rate as f32;
    let frames = samples.len() / 2;
    if frames == 0 {
        return Vec::new();
    }
    let bin = (sample_rate as f64 / WAVEFORM_BINS_PER_SECOND as f64).max(1.0);
    let nbins = ((frames as f64) / bin).ceil() as usize;
    let out_len = nbins.saturating_mul(3);
    let mut out = Vec::new();
    if out.try_reserve_exact(out_len).is_err() {
        return out;
    }
    out.resize(out_len, 0u8);

    let workers = std::thread::available_parallelism()
        .map(|n| n.get().clamp(1, 2))
        .unwrap_or(2);
    if workers == 1 || frames < 262_144 || nbins < workers * 16 {
        waveform_slice_into(samples, frames, sr, bin, 0, nbins, &mut out, cancel);
        if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
            return Vec::new();
        }
        return out;
    }

    let bins_per_worker = nbins.div_ceil(workers);
    std::thread::scope(|sc| {
        let mut rest = &mut out[..];
        let mut b0 = 0usize;
        while b0 < nbins {
            let bn = bins_per_worker.min(nbins - b0);
            let (slice, tail) = rest.split_at_mut(bn * 3);
            rest = tail;
            let start_b = b0;
            sc.spawn(move || waveform_slice_into(samples, frames, sr, bin, start_b, bn, slice, cancel));
            b0 += bn;
        }
    });
    if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
        return Vec::new();
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn waveform_slice_into(
    samples: &[f32],
    frames: usize,
    sr: f32,
    bin: f64,
    start_bin: usize,
    bin_count: usize,
    dst: &mut [u8],
    cancel: Option<&std::sync::atomic::AtomicBool>,
) {
    let mut eq = IsolatorMono::new(sr);
    let f_start = if start_bin == 0 {
        0
    } else {
        (bin * start_bin as f64).ceil() as usize
    }
    .min(frames);
    // Warm up the LR4 isolator so filter state settles across slice boundaries (> 100 dB @ 220 Hz).
    let warmup_start = f_start.saturating_sub(4096);
    for f in warmup_start..f_start {
        let m = 0.5 * (samples[2 * f] + samples[2 * f + 1]);
        let _ = eq.split(m);
    }

    let mut f = f_start;
    for i in 0..bin_count {
        if (i & 63) == 0 && cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
            return;
        }
        let b = start_bin + i;
        let f_end = ((bin * (b + 1) as f64).ceil() as usize).min(frames);
        let mut pl = 0f32;
        let mut pm = 0f32;
        let mut ph = 0f32;
        while f < f_end {
            let m = 0.5 * (samples[2 * f] + samples[2 * f + 1]);
            let (l, mi, h) = eq.split(m);
            let al = l.abs();
            let am = mi.abs();
            let ah = h.abs();
            if al > pl { pl = al; }
            if am > pm { pm = am; }
            if ah > ph { ph = ah; }
            f += 1;
        }
        dst[i * 3] = (pl.min(1.0) * 255.0).round() as u8;
        dst[i * 3 + 1] = (pm.min(1.0) * 255.0).round() as u8;
        dst[i * 3 + 2] = (ph.min(1.0) * 255.0).round() as u8;
    }
}

/// Estimate the beat-grid phase (seconds to the first beat) for a known BPM: build an onset
/// envelope (low-band energy rise + broadband flux) and pick the phase whose comb of beat
/// positions collects the most onset energy.
pub fn estimate_beat_offset(samples: &[f32], sample_rate: u32, bpm: f64) -> f64 {
    estimate_beat_offset_cancel(samples, sample_rate, bpm, None)
}

/// Like [`estimate_beat_offset`], stopping early when `cancel` is set. Uses scalar mono SVF
/// filters, time-slices hops across P-cores, and fuses onset + smoothing into a single pass.
pub fn estimate_beat_offset_cancel(
    samples: &[f32],
    sample_rate: u32,
    bpm: f64,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> f64 {
    let sr = sample_rate as f32;
    let frames = samples.len() / 2;
    let hop = 128usize;
    let nh = frames / hop;
    if nh < 16 {
        return 0.0;
    }
    let mut low_e = vec![0f32; nh];
    let mut all_e = vec![0f32; nh];
    let workers = std::thread::available_parallelism()
        .map(|n| n.get().clamp(1, 2))
        .unwrap_or(2);

    if workers == 1 || nh < 2048 {
        beat_energy_slice(samples, sr, hop, 0, &mut low_e, &mut all_e, cancel);
    } else {
        let hops_per_worker = nh.div_ceil(workers);
        std::thread::scope(|sc| {
            let mut lr = &mut low_e[..];
            let mut ar = &mut all_e[..];
            let mut h0 = 0usize;
            while h0 < nh {
                let hn = hops_per_worker.min(nh - h0);
                let (ls, ltail) = lr.split_at_mut(hn);
                let (as_, atail) = ar.split_at_mut(hn);
                lr = ltail;
                ar = atail;
                let start_h = h0;
                sc.spawn(move || beat_energy_slice(samples, sr, hop, start_h, ls, as_, cancel));
                h0 += hn;
            }
        });
    }
    if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
        return 0.0;
    }
    // Fused onset + 3-tap smoothing pass (drops the extra full-length `onset` Vec allocation).
    let onset_at = |h: usize| -> f32 {
        if h == 0 || h >= nh {
            return 0.0;
        }
        let dl = (low_e[h] + 1e-6).ln() - (low_e[h - 1] + 1e-6).ln();
        let da = (all_e[h] + 1e-6).ln() - (all_e[h - 1] + 1e-6).ln();
        2.0 * dl.max(0.0) + da.max(0.0)
    };
    let mut prev = 0.0f32;
    let mut cur = onset_at(0);
    let mut sm = vec![0f32; nh];
    for h in 0..nh {
        let next = if h + 1 < nh { onset_at(h + 1) } else { 0.0 };
        sm[h] = 0.25 * prev + 0.5 * cur + 0.25 * next;
        prev = cur;
        cur = next;
    }
    let period = 60.0 / bpm * sample_rate as f64 / hop as f64; // hops per beat
    let steps = period.ceil() as usize;
    let score = |phase: f64| -> f32 {
        let mut s = 0f32;
        let mut t = phase;
        while (t as usize) + 1 < nh {
            let i = t as usize;
            let fr = (t - i as f64) as f32;
            s += sm[i] * (1.0 - fr) + sm[i + 1] * fr;
            t += period;
        }
        s
    };
    let scores: Vec<f32> = (0..steps).map(|p| score(p as f64)).collect();
    let (best, _) = scores
        .iter()
        .enumerate()
        .fold((0usize, f32::MIN), |acc, (i, &v)| if v > acc.1 { (i, v) } else { acc });
    // Parabolic refinement around the best hop.
    let l = scores[(best + steps - 1) % steps];
    let c = scores[best];
    let r = scores[(best + 1) % steps];
    let denom = l - 2.0 * c + r;
    let delta = if denom.abs() > 1e-9 { (0.5 * (l - r) / denom).clamp(-0.5, 0.5) } else { 0.0 };
    // An onset at hop h means energy rose between hop h-1 and h: the attack sits around the
    // boundary at the start of hop h.
    let phase_hops = best as f64 + delta as f64;
    let secs = phase_hops * hop as f64 / sample_rate as f64;
    let beat = 60.0 / bpm;
    secs.rem_euclid(beat)
}

fn beat_energy_slice(
    samples: &[f32],
    sr: f32,
    hop: usize,
    start_h: usize,
    low_out: &mut [f32],
    all_out: &mut [f32],
    cancel: Option<&std::sync::atomic::AtomicBool>,
) {
    let q = std::f32::consts::FRAC_1_SQRT_2;
    let mut lp1 = SvfMono::new(150.0, q, sr);
    let mut lp2 = SvfMono::new(150.0, q, sr);
    let f_start = start_h * hop;
    let warmup_start = f_start.saturating_sub(4096);
    for f in warmup_start..f_start {
        let m = 0.5 * (samples[2 * f] + samples[2 * f + 1]);
        let (l1, _, _) = lp1.tick(m);
        let _ = lp2.tick(l1);
    }
    for (i, (lo, al)) in low_out.iter_mut().zip(all_out.iter_mut()).enumerate() {
        if (i & 127) == 0 && cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
            return;
        }
        let h = start_h + i;
        let (mut el, mut ea) = (0f32, 0f32);
        for f in h * hop..(h + 1) * hop {
            let m = 0.5 * (samples[2 * f] + samples[2 * f + 1]);
            let (l1, _, _) = lp1.tick(m);
            let (l, _, _) = lp2.tick(l1);
            el += l * l;
            ea += m * m;
        }
        *lo = el;
        *al = ea;
    }
}

#[cfg(test)]
mod resample_tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn chunked_resample_preserves_length_and_finite_audio() {
        let from = 44_100u32;
        let to = 48_000u32;
        let frames = from as usize; // 1 second
        let mut input = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let s = (2.0 * std::f32::consts::PI * 440.0 * i as f32 / from as f32).sin() * 0.5;
            input.push(s);
            input.push(-s);
        }
        let out = resample_stereo_parallel_cancel(&input, from, to, None).unwrap();
        let out_frames = out.len() / 2;
        assert!((out_frames as isize - to as isize).abs() <= 2, "expected ~{to} frames, got {out_frames}");
        assert!(out.iter().all(|v| v.is_finite()));
        let peak = out.iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.4 && peak < 0.65, "unexpected resampled peak {peak}");
    }

    #[test]
    fn parallel_resample_matches_reference_across_slice_boundaries() {
        let from = 44_100u32;
        let to = 48_000u32;
        let frames = 44_100 * 10; // 10 s -> triggers multi-core slicing (> 262_144 frames)
        let mut input = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let t = i as f32 / from as f32;
            let l = (2.0 * std::f32::consts::PI * 55.0 * t).sin() * 0.35
                + (2.0 * std::f32::consts::PI * 440.0 * t).sin() * 0.25
                + (2.0 * std::f32::consts::PI * 5200.0 * t).sin() * 0.1;
            let r = (2.0 * std::f32::consts::PI * 55.0 * t).cos() * 0.35
                + (2.0 * std::f32::consts::PI * 880.0 * t).sin() * 0.2;
            input.push(l);
            input.push(r);
        }
        let got = resample_stereo_parallel_cancel(&input, from, to, None).unwrap();
        let ref_out = resample(input, from, to).unwrap();
        let n = got.len().min(ref_out.len());
        let mut max_err = 0f32;
        let mut worst_idx = 0usize;
        // Skip very tail (last 512 frames) where partial_len zero-pad differs slightly.
        let check_end = n.saturating_sub(1024);
        for i in 0..check_end {
            let e = (got[i] - ref_out[i]).abs();
            if e > max_err {
                max_err = e;
                worst_idx = i;
            }
        }
        assert!(max_err < 1e-4, "slice boundary mismatch: max_err={max_err} at sample {worst_idx}");
    }

    #[test]
    fn parallel_waveform_matches_sequential_within_1_lsb() {
        let sr = 44_100u32;
        let frames = sr as usize * 8; // > 262_144 frames
        let mut input = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let t = i as f32 / sr as f32;
            let m = (2.0 * std::f32::consts::PI * 100.0 * t).sin() * 0.4
                + (2.0 * std::f32::consts::PI * 800.0 * t).sin() * 0.2
                + (2.0 * std::f32::consts::PI * 6000.0 * t).sin() * 0.15;
            input.push(m);
            input.push(m);
        }
        let got = waveform_cancel(&input, sr, None);
        // Sequential reference using Isolator.
        let bin = (sr as f64 / WAVEFORM_BINS_PER_SECOND as f64).max(1.0);
        let mut eq = crate::dsp::Isolator::new(sr as f32);
        let mut peaks = [0f32; 3];
        let mut next_edge = bin;
        let mut b = 0usize;
        let mut seq = Vec::with_capacity(got.len());
        for f in 0..frames {
            let m = 0.5 * (input[2 * f] + input[2 * f + 1]);
            let (l, mi, h) = eq.split(0, m);
            peaks[0] = peaks[0].max(l.abs());
            peaks[1] = peaks[1].max(mi.abs());
            peaks[2] = peaks[2].max(h.abs());
            if (f + 1) as f64 >= next_edge || f + 1 == frames {
                for p in peaks.iter_mut() {
                    seq.push((p.min(1.0) * 255.0).round() as u8);
                    *p = 0.0;
                }
                b += 1;
                next_edge = bin * (b + 1) as f64;
            }
        }
        assert_eq!(got.len(), seq.len());
        let max_diff = got.iter().zip(seq.iter()).map(|(&a, &b)| (a as i32 - b as i32).abs()).max().unwrap_or(0);
        assert!(max_diff <= 1, "waveform max LSB diff {max_diff} > 1");
    }

    #[test]
    fn chunked_resample_honors_cancel() {
        let cancel = AtomicBool::new(true);
        let input = vec![0.1f32; 44_100 * 2];
        let err = resample_stereo_parallel_cancel(&input, 44_100, 48_000, Some(&cancel)).unwrap_err();
        assert_eq!(err, "cancelled");
    }
}
