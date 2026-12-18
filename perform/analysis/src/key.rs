//! Musical key: a spectral-peak pitch-class profile over the whole track, matched against major and
//! minor key profiles.
//!
//! Audio at ~5.5 kHz, 4096-point STFT (0.74 s), hop 2048. Per frame the spectral peaks between
//! C2 and B6 are refined (parabolic) and spread onto the nearest semitones with a cos² window
//! (HPCP-style, 4/3 semitone wide), each frame normalised to its own maximum and weighted by its
//! loudness, so quiet intros don't count as much as the body of the track. The 12-bin chroma is
//! bass and upper registers are scored for the 24 keys by a linear model trained on the library;
//! confidence is the margin to the best other key.

use std::sync::Arc;

use realfft::{RealFftPlanner, RealToComplex};
use serde::{Deserialize, Serialize};

const N: usize = 4096;
const HOP: usize = 2048;
const MIDI_LO: i32 = 36; // C2
const MIDI_HI: i32 = 96; // C7 (exclusive)
pub const NPITCH: usize = (MIDI_HI - MIDI_LO) as usize;

/// Semitones (from C2) below this count as the bass register.
const BASS_SPLIT: usize = 24;

/// Linear key model over [bass chroma, upper chroma] (each normalised to sum 1, square-rooted,
/// rotated to the candidate tonic, mean removed): `WEIGHTS[mode] · features`, mode 0 = major,
/// 1 = minor. Trained (averaged perceptron) on 1000 library tracks against rekordbox's keys:
/// 70.5 % exact in 5-fold cross-validation (vs 45 % for the EDMA profiles).
pub static WEIGHTS: [[f32; 24]; 2] = [
    [0.4124, -0.0739, 0.0331, -0.0953, 0.2851, 0.1270, -0.0672, 0.2959, -0.1037, -0.0012, -0.0857, 0.0256, 0.6460, -0.4372, 0.0702, -0.5698, 0.5547, -0.1813, -0.4091, 0.4852, -0.1356, -0.2226, -0.4920, -0.0604],
    [0.4845, -0.1031, -0.1565, -0.1196, 0.0144, -0.2955, -0.1107, 0.2682, -0.1489, -0.3494, -0.1623, -0.0731, 1.0000, -0.2013, 0.1044, 0.4746, -0.4705, 0.0863, -0.1352, 0.8720, -0.2303, -0.4665, 0.2819, -0.5632],
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Key {
    /// Pitch class of the tonic, 0 = C … 11 = B.
    pub tonic: u8,
    pub minor: bool,
    /// Camelot, e.g. "8A" (A minor), "8B" (C major).
    pub camelot: String,
    /// Open Key, e.g. "1m" (A minor), "1d" (C major).
    pub open_key: String,
    /// Musical notation, e.g. "Am", "C", "F#m", "Bb".
    pub name: String,
    /// 0..1: margin of the best key over the runner-up.
    pub confidence: f32,
    /// Model score of the best key.
    pub score: f32,
    pub runner_up: String,
    /// [shift-match] How far the track is tuned off A440, cents (−50…50); None if there was too little tonal
    /// material to tell. See [`tuning_cents`].
    #[serde(default)]
    pub tuning_cents: Option<f32>,
}

/// The key analyzer's version (bumped from 1 when the tuning estimate was added: re-queues old key results).
pub const KEY_VERSION: u32 = 2;

const NAMES: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];
const NAMES_MINOR: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "Bb", "B"];

/// Camelot number for a key.
pub fn camelot_number(tonic: u8, minor: bool) -> u8 {
    let major_pc = if minor { (tonic + 3) % 12 } else { tonic };
    ((7 * major_pc as u32 + 7) % 12 + 1) as u8
}

pub fn camelot(tonic: u8, minor: bool) -> String {
    format!("{}{}", camelot_number(tonic, minor), if minor { "A" } else { "B" })
}

pub fn open_key(tonic: u8, minor: bool) -> String {
    let n = (camelot_number(tonic, minor) as u32 + 4) % 12 + 1;
    format!("{}{}", n, if minor { "m" } else { "d" })
}

pub fn key_name(tonic: u8, minor: bool) -> String {
    if minor {
        format!("{}m", NAMES_MINOR[tonic as usize % 12])
    } else {
        NAMES[tonic as usize % 12].to_string()
    }
}

/// Parse "8A"/"12B" (Camelot) → (tonic, minor).
pub fn parse_camelot(s: &str) -> Option<(u8, bool)> {
    let s = s.trim();
    let (num, letter) = s.split_at(s.len().checked_sub(1)?);
    let n: u8 = num.parse().ok()?;
    let minor = match letter {
        "A" | "a" => true,
        "B" | "b" => false,
        _ => return None,
    };
    (0..12u8).find(|&t| camelot_number(t, minor) == n).map(|t| (t, minor))
}

impl Key {
    pub fn new(tonic: u8, minor: bool, score: f32, confidence: f32, runner_up: String) -> Key {
        Key {
            tonic,
            minor,
            camelot: camelot(tonic, minor),
            open_key: open_key(tonic, minor),
            name: key_name(tonic, minor),
            confidence,
            score,
            runner_up,
            tuning_cents: None,
        }
    }
}

/// [shift-match] Tuning offset from A440 in cents (−50…50), for "Shift match" (pitch-shifted key matches care
/// about a quarter tone). Spectral peaks above G3 (where a bin is ≤ ~10 cents and parabolic refinement is good)
/// are placed on the semitone grid; their deviations are averaged on the circle (so −49 c and +49 c agree),
/// weighted by peak magnitude and frame loudness. Every other frame is used (it's a global average). None
/// when the result isn't clear (too few peaks or no dominant deviation).
pub fn tuning_cents(x: &[f32], sr: f64) -> Option<f32> {
    if x.len() < N {
        return None;
    }
    let n = (x.len() - N) / HOP + 1;
    let mut planner = RealFftPlanner::<f32>::new();
    let fft: Arc<dyn RealToComplex<f32>> = planner.plan_fft_forward(N);
    let window: Vec<f32> = (0..N).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / N as f32).cos()).collect();
    let mut buf = fft.make_input_vec();
    let mut spec = fft.make_output_vec();
    let mut scratch = fft.make_scratch_vec();
    let nbin = N / 2 + 1;
    let bin_hz = sr / N as f64;
    let k_lo = ((440.0 * 2f64.powf((55.0 - 69.0) / 12.0)) / bin_hz).floor().max(2.0) as usize; // G3
    let k_hi = (((440.0 * 2f64.powf((MIDI_HI as f64 - 69.0) / 12.0)) / bin_hz).ceil() as usize).min(nbin - 2);
    let mut mag = vec![0f32; nbin];
    let (mut sx, mut sy, mut sw, mut peaks) = (0f64, 0f64, 0f64, 0usize);
    for f in (0..n).step_by(2) {
        let s = &x[f * HOP..f * HOP + N];
        let mut e = 0f32;
        for i in 0..N {
            buf[i] = s[i] * window[i];
            e += s[i] * s[i];
        }
        let _ = fft.process_with_scratch(&mut buf, &mut spec, &mut scratch);
        for k in 0..nbin {
            mag[k] = (spec[k].re * spec[k].re + spec[k].im * spec[k].im).sqrt();
        }
        let mmax = mag[k_lo..k_hi].iter().fold(0f32, |m, &v| m.max(v));
        if mmax <= 0.0 {
            continue;
        }
        let rms = (e / N as f32).sqrt() as f64;
        // Strong, clearly isolated peaks only (≥ 10 % of the frame's loudest).
        let floor = mmax * 0.1;
        for k in k_lo.max(1)..k_hi {
            let c = mag[k];
            if c < floor || c < mag[k - 1] || c < mag[k + 1] {
                continue;
            }
            let (l, r) = ((mag[k - 1] + 1e-12).ln(), (mag[k + 1] + 1e-12).ln());
            let d = crate::dsp::parabolic(l, (c + 1e-12).ln(), r) as f64;
            let midi = 69.0 + 12.0 * (((k as f64 + d) * bin_hz) / 440.0).log2();
            let a = 2.0 * std::f64::consts::PI * (midi - midi.round());
            let w = (c / mmax) as f64 * rms;
            sx += w * a.cos();
            sy += w * a.sin();
            sw += w;
            peaks += 1;
        }
    }
    if peaks < 50 || sw <= 0.0 {
        return None;
    }
    // Resultant length: 1 = every peak agrees; random deviations → ~0.
    let r = (sx * sx + sy * sy).sqrt() / sw;
    if r < 0.15 {
        return None;
    }
    Some((sy.atan2(sx) / (2.0 * std::f64::consts::PI) * 100.0) as f32)
}

/// The whole-track pitch profile: `NPITCH` semitones from C2.
pub fn pitch_profile(x: &[f32], sr: f64) -> Vec<f32> {
    let mut prof = vec![0f32; NPITCH];
    if x.len() < N {
        return prof;
    }
    let n = (x.len() - N) / HOP + 1;
    let mut planner = RealFftPlanner::<f32>::new();
    let fft: Arc<dyn RealToComplex<f32>> = planner.plan_fft_forward(N);
    let window: Vec<f32> = (0..N).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / N as f32).cos()).collect();
    let mut buf = fft.make_input_vec();
    let mut spec = fft.make_output_vec();
    let mut scratch = fft.make_scratch_vec();
    let nbin = N / 2 + 1;
    let bin_hz = sr / N as f64;
    let k_lo = ((440.0 * 2f64.powf((MIDI_LO as f64 - 69.5) / 12.0)) / bin_hz).floor().max(2.0) as usize;
    let k_hi = (((440.0 * 2f64.powf((MIDI_HI as f64 - 69.0) / 12.0)) / bin_hz).ceil() as usize).min(nbin - 2);
    let mut mag = vec![0f32; nbin];
    let mut frames: Vec<(Vec<f32>, f32)> = Vec::with_capacity(n);
    for f in 0..n {
        let s = &x[f * HOP..f * HOP + N];
        let mut e = 0f32;
        for i in 0..N {
            buf[i] = s[i] * window[i];
            e += s[i] * s[i];
        }
        let _ = fft.process_with_scratch(&mut buf, &mut spec, &mut scratch);
        for k in 0..nbin {
            mag[k] = (spec[k].re * spec[k].re + spec[k].im * spec[k].im).sqrt();
        }
        let mmax = mag[k_lo..k_hi].iter().fold(0f32, |m, &v| m.max(v));
        if mmax <= 0.0 {
            continue;
        }
        let floor = mmax * 0.01;
        let mut pv = vec![0f32; NPITCH];
        for k in k_lo.max(1)..k_hi {
            let c = mag[k];
            if c < floor || c < mag[k - 1] || c < mag[k + 1] {
                continue;
            }
            let (l, r) = ((mag[k - 1] + 1e-12).ln(), (mag[k + 1] + 1e-12).ln());
            let cl = (c + 1e-12).ln();
            let d = crate::dsp::parabolic(l, cl, r) as f64;
            let hz = (k as f64 + d) * bin_hz;
            let midi = 69.0 + 12.0 * (hz / 440.0).log2();
            let s0 = midi.floor() as i32;
            for s in [s0, s0 + 1] {
                let dist = (midi - s as f64).abs();
                if dist >= 2.0 / 3.0 || s < MIDI_LO || s >= MIDI_HI {
                    continue;
                }
                let w = (std::f64::consts::PI * dist / (4.0 / 3.0)).cos().powi(2) as f32;
                pv[(s - MIDI_LO) as usize] += w * c;
            }
        }
        let rms = (e / N as f32).sqrt();
        frames.push((pv, rms));
    }
    // loudness weighting relative to the track's loud part
    let mut r: Vec<f32> = frames.iter().map(|f| f.1).collect();
    r.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let ref_rms = r.get(r.len() * 9 / 10).copied().unwrap_or(1.0).max(1e-6);
    for (pv, rms) in frames {
        let mx = pv.iter().fold(0f32, |m, &v| m.max(v));
        if mx <= 0.0 {
            continue;
        }
        let w = (rms / ref_rms).min(1.0).powi(2);
        if w < 0.01 {
            continue;
        }
        for i in 0..NPITCH {
            prof[i] += w * pv[i] / mx;
        }
    }
    prof
}

/// Fold a pitch profile to 12 pitch classes (0 = C).
pub fn chroma(profile: &[f32]) -> [f32; 12] {
    let mut c = [0f32; 12];
    for (i, v) in profile.iter().enumerate() {
        c[((MIDI_LO as usize) + i) % 12] += v;
    }
    c
}

/// [bass chroma, upper chroma], each normalised to sum 1 and square-rooted.
pub fn features(profile: &[f32]) -> [[f32; 12]; 2] {
    let mut f = [[0f32; 12]; 2];
    for (i, v) in profile.iter().enumerate() {
        f[usize::from(i >= BASS_SPLIT)][((MIDI_LO as usize) + i) % 12] += v;
    }
    for band in f.iter_mut() {
        let s: f32 = band.iter().sum();
        for x in band.iter_mut() {
            *x = if s > 0.0 { (*x / s).sqrt() } else { 0.0 };
        }
    }
    f
}

/// Scores for all 24 keys: index tonic (0..12) major, 12 + tonic minor.
pub fn key_scores(profile: &[f32]) -> [f32; 24] {
    let f = features(profile);
    let mut out = [0f32; 24];
    for t in 0..12 {
        let mut r = [0f32; 24];
        for b in 0..2 {
            for i in 0..12 {
                r[b * 12 + i] = f[b][(t + i) % 12];
            }
        }
        let mean = r.iter().sum::<f32>() / 24.0;
        for (m, w) in WEIGHTS.iter().enumerate() {
            out[m * 12 + t] = r.iter().zip(w).map(|(x, w)| (x - mean) * w).sum();
        }
    }
    out
}

pub fn key_from_profile(profile: &[f32]) -> Option<Key> {
    if profile.iter().all(|&v| v <= 0.0) {
        return None;
    }
    let s = key_scores(profile);
    let mut idx: Vec<usize> = (0..24).collect();
    idx.sort_by(|a, b| s[*b].partial_cmp(&s[*a]).unwrap());
    let (b, r) = (idx[0], idx[1]);
    let conf = ((s[b] - s[r]) / CONF_SCALE).clamp(0.0, 1.0);
    let k = |i: usize| ((i % 12) as u8, i >= 12);
    let (rt, rm) = k(r);
    let (t, m) = k(b);
    Some(Key::new(t, m, s[b], conf, camelot(rt, rm)))
}

/// Score margin (best − runner-up) that counts as full confidence.
const CONF_SCALE: f32 = 0.3;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camelot_table() {
        assert_eq!(camelot(0, false), "8B");
        assert_eq!(camelot(9, true), "8A");
        assert_eq!(camelot(7, false), "9B");
        assert_eq!(camelot(4, true), "9A");
        assert_eq!(camelot(11, false), "1B");
        assert_eq!(camelot(5, false), "7B");
        assert_eq!(open_key(0, false), "1d");
        assert_eq!(open_key(9, true), "1m");
        assert_eq!(key_name(6, true), "F#m");
        for t in 0..12 {
            for m in [false, true] {
                assert_eq!(parse_camelot(&camelot(t, m)), Some((t, m)));
            }
        }
    }

    fn chord(cents: f64, secs: f64) -> (Vec<f32>, f64) {
        let sr = 5512.5;
        let n = (sr * secs) as usize;
        // A minor material with a few harmonics, tuned `cents` off A440, changing chords every 2 s.
        let chords = [[57.0, 60.0, 64.0, 45.0], [52.0, 55.0, 59.0, 40.0], [53.0, 57.0, 60.0, 41.0], [55.0, 59.0, 62.0, 43.0]];
        let x = (0..n)
            .map(|i| {
                let t = i as f64 / sr;
                let notes = chords[(t / 2.0) as usize % 4];
                let mut v = 0.0;
                for m in notes {
                    let f0 = 440.0 * 2f64.powf((m - 69.0 + cents / 100.0) / 12.0);
                    for h in 1..=4 {
                        v += (2.0 * std::f64::consts::PI * f0 * h as f64 * t).sin() / h as f64;
                    }
                }
                (v * 0.05) as f32
            })
            .collect();
        (x, sr)
    }

    #[test]
    fn tuning_estimate() {
        for want in [0.0, 12.0, -20.0, 35.0, -45.0] {
            let (x, sr) = chord(want, 16.0);
            let got = tuning_cents(&x, sr).expect("tonal") as f64;
            // On the circle: 45 and −55 are the same tuning.
            let err = ((got - want + 50.0).rem_euclid(100.0) - 50.0).abs();
            assert!(err < 4.0, "want {want} got {got}");
        }
    }

    #[test]
    fn tuning_needs_tonal_material() {
        // White-ish noise: no clear tuning.
        let mut s = 12345u32;
        let x: Vec<f32> = (0..5512 * 10)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                (s as f32 / u32::MAX as f32 - 0.5) * 0.2
            })
            .collect();
        assert_eq!(tuning_cents(&x, 5512.5), None);
        assert_eq!(tuning_cents(&[0.0; 100], 5512.5), None);
    }

    #[test]
    fn a_minor_chord_track() {
        let sr = 5512.5;
        let secs = 20.0;
        let n = (sr * secs) as usize;
        // A minor triad + bass A, then E minor-ish (v): mostly A minor material
        let notes = [57.0, 60.0, 64.0, 45.0, 69.0];
        let x: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f64 / sr;
                notes.iter().map(|m| (2.0 * std::f64::consts::PI * 440.0 * 2f64.powf((m - 69.0) / 12.0) * t).sin() as f32).sum::<f32>() * 0.1
            })
            .collect();
        let k = key_from_profile(&pitch_profile(&x, sr)).unwrap();
        assert_eq!(k.camelot, "8A", "{k:?}");
    }
}
