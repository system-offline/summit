//! Tracks: whole-file decode to f32 stereo at the engine rate, plus analysis (waveform, beat phase).

use std::path::Path;

use crate::dsp::Svf;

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
        mut d: Decoded,
        sample_rate: u32,
        bpm: Option<f64>,
        cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> Result<Track, String> {
        let bpm = bpm.filter(|b| b.is_finite() && *b > 20.0 && *b < 400.0);
        let src = d.sample_rate;
        let (samples, waveform, beat_offset) = std::thread::scope(|sc| {
            let grid = sc.spawn(|| bpm.map(|b| estimate_beat_offset_cancel(&d.samples, src, b, cancel)).unwrap_or(0.0));
            let wave = sc.spawn(|| waveform_cancel(&d.samples, src, cancel));
            // [perf] Already at the engine rate: keep the decoded buffer (no 100 MB copy per track).
            let samples = (src != sample_rate).then(|| resample_stereo_parallel_cancel(&d.samples, src, sample_rate, cancel));
            (samples, wave.join().unwrap_or_default(), grid.join().unwrap_or(0.0))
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
/// aborts within a single FFT chunk.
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
    use rubato::audioadapter_buffers::direct::InterleavedSlice;
    use rubato::{Fft, FixedSync, Indexing, Resampler};
    let expected_out_frames = ((frames as f64) * (to as f64) / (from as f64)).round() as usize;
    let out_samples = expected_out_frames.checked_mul(2).ok_or_else(|| "out of memory".to_string())?;
    let mut out = Vec::new();
    out.try_reserve_exact(out_samples).map_err(|_| "out of memory".to_string())?;

    let mut r = Fft::<f32>::new(from as usize, to as usize, 1024, 2, FixedSync::Both)
        .map_err(|e| format!("resample: {e}"))?;
    let out_max = r.output_frames_max();
    let mut chunk_out = vec![0f32; out_max.checked_mul(2).ok_or_else(|| "out of memory".to_string())?];
    let mut zeros: Vec<f32> = Vec::new();
    let mut skip_remaining = r.output_delay();
    let mut in_pos = 0usize;
    let mut out_written = 0usize;

    while out_written < expected_out_frames {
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
        let keep = (produced - skip).min(expected_out_frames - out_written);
        if keep > 0 {
            out.extend_from_slice(&out_slice[skip * 2..(skip + keep) * 2]);
            out_written += keep;
        }
    }
    Ok(out)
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
    Track::from_decoded_cancel(decode_file_cancel(path, cancel)?, sample_rate, bpm, cancel)
}

/// Per-bin [low, mid, high] peak magnitudes, 150 bins per second, as u8.
pub fn waveform(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    waveform_cancel(samples, sample_rate, None)
}

/// Like [`waveform`], stopping early when `cancel` is set.
pub fn waveform_cancel(
    samples: &[f32],
    sample_rate: u32,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Vec<u8> {
    let sr = sample_rate as f32;
    let frames = samples.len() / 2;
    let bin = (sample_rate as f64 / WAVEFORM_BINS_PER_SECOND as f64).max(1.0);
    let nbins = ((frames as f64) / bin).ceil() as usize;
    let mut out = Vec::new();
    if out.try_reserve_exact(nbins.saturating_mul(3)).is_err() {
        return out;
    }
    let mut eq = crate::dsp::Isolator::new(sr);
    let mut peaks = [0f32; 3];
    let mut next_edge = bin;
    let mut b = 0usize;
    for f in 0..frames {
        if (f & 16_383) == 0 && cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
            return Vec::new();
        }
        let m = 0.5 * (samples[2 * f] + samples[2 * f + 1]);
        let (l, mi, h) = eq.split(0, m);
        peaks[0] = peaks[0].max(l.abs());
        peaks[1] = peaks[1].max(mi.abs());
        peaks[2] = peaks[2].max(h.abs());
        if (f + 1) as f64 >= next_edge || f + 1 == frames {
            for p in peaks.iter_mut() {
                out.push((p.min(1.0) * 255.0).round() as u8);
                *p = 0.0;
            }
            b += 1;
            next_edge = bin * (b + 1) as f64;
        }
    }
    out
}

/// Estimate the beat-grid phase (seconds to the first beat) for a known BPM: build an onset
/// envelope (low-band energy rise + broadband flux) and pick the phase whose comb of beat
/// positions collects the most onset energy.
pub fn estimate_beat_offset(samples: &[f32], sample_rate: u32, bpm: f64) -> f64 {
    estimate_beat_offset_cancel(samples, sample_rate, bpm, None)
}

/// Like [`estimate_beat_offset`], stopping early when `cancel` is set.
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
    let mut lp1 = Svf::new(150.0, std::f32::consts::FRAC_1_SQRT_2, sr);
    let mut lp2 = Svf::new(150.0, std::f32::consts::FRAC_1_SQRT_2, sr);
    let mut low_e = vec![0f32; nh];
    let mut all_e = vec![0f32; nh];
    for h in 0..nh {
        if (h & 127) == 0 && cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
            return 0.0;
        }
        let (mut el, mut ea) = (0f32, 0f32);
        for f in h * hop..(h + 1) * hop {
            let m = 0.5 * (samples[2 * f] + samples[2 * f + 1]);
            let l = lp2.tick(0, lp1.tick(0, m).low).low;
            el += l * l;
            ea += m * m;
        }
        low_e[h] = el;
        all_e[h] = ea;
    }
    let mut onset = vec![0f32; nh];
    for h in 1..nh {
        let dl = (low_e[h] + 1e-6).ln() - (low_e[h - 1] + 1e-6).ln();
        let da = (all_e[h] + 1e-6).ln() - (all_e[h - 1] + 1e-6).ln();
        onset[h] = 2.0 * dl.max(0.0) + da.max(0.0);
    }
    // Light smoothing so a comb tooth landing one hop off still scores.
    let sm: Vec<f32> = (0..nh)
        .map(|h| {
            let a = if h > 0 { onset[h - 1] } else { 0.0 };
            let c = if h + 1 < nh { onset[h + 1] } else { 0.0 };
            0.25 * a + 0.5 * onset[h] + 0.25 * c
        })
        .collect();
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
    fn chunked_resample_honors_cancel() {
        let cancel = AtomicBool::new(true);
        let input = vec![0.1f32; 44_100 * 2];
        let err = resample_stereo_parallel_cancel(&input, 44_100, 48_000, Some(&cancel)).unwrap_err();
        assert_eq!(err, "cancelled");
    }
}
