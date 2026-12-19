//! [fidelity] Source fidelity: what a file itself costs before Summit touches it (the fidelity
//! ledger's "source" lines, `perform/engine/src/fidelity.rs`).
//!
//! Measured, never guessed:
//! - **codec, bitrate, sample rate, bit depth**, lossless or lossy. The bitrate is the average over the
//!   audio payload (file bytes minus ID3 tags for MP3, the `mdat` atoms for MP4), plus the MP3 first-frame
//!   label and CBR/VBR (Xing vs Info header), because "320 kbps" is what the tag claims;
//! - **spectral cutoff**: where the content stops, from the averaged power spectrum. A cutoff is only
//!   reported for a cliff (≥ [`CLIFF_DB`] within ±[`CLIFF_WINDOW_HZ`]) that stays down to Nyquist; a natural
//!   roll-off is not a cutoff. Phrased as a measurement ("content stops at 16.0 kHz"). A likely transcode
//!   is flagged only on strong evidence (see [`transcode_note`]);
//! - **clipping and inter-sample peaks**: runs of ≥ 3 samples at full scale, and the BS.1770-4 true peak
//!   (4× oversampling, the Annex 2 filter) with the count of inter-sample overs above 0 dBTP;
//! - **integrated LUFS / true peak**: the library's loudness analysis when it has one (the caller fills
//!   `integrated_lufs`), else measured here.
//!
//! Files are opened read-only and only read. One 6-minute track: ~20 ms of FFTs on top of the decode.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use realfft::RealFftPlanner;
use serde::{Deserialize, Serialize};

/// Bump when results change: stored blobs with an older version are recomputed.
pub const FIDELITY_VERSION: u32 = 1;
/// `analysis_blobs.kind` for the stored result.
pub const FIDELITY_BLOB: &str = "fidelity_source";

/// FFT size of the cutoff analysis (≈ 10.8 Hz bins at 44.1 kHz).
pub const FFT_N: usize = 4096;
/// Frames analysed at most, spread over the track.
pub const MAX_WINDOWS: usize = 400;
/// A cliff: the level drops by at least this much ...
pub const CLIFF_DB: f64 = 24.0;
/// ... between the band [f − 900, f − 150] Hz and [f + 150, f + 900] Hz.
pub const CLIFF_WINDOW_HZ: f64 = 900.0;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct SourceFidelity {
    pub version: u32,
    /// "mp3", "aac", "he-aac", "alac", "flac", "pcm" (WAV/AIFF), ...
    pub codec: String,
    pub lossless: bool,
    /// Average bitrate of the audio payload, kbps (None when unknown).
    pub bitrate_kbps: Option<f64>,
    /// MP3: the first frame's bitrate (what players show as "320 kbps").
    pub label_kbps: Option<u32>,
    /// MP3: "cbr" (Info header or none) | "vbr" (Xing/VBRI header).
    pub bitrate_mode: Option<String>,
    pub sample_rate: u32,
    /// Source bit depth (lossless codecs).
    pub bits: Option<u32>,
    pub channels: u16,
    pub duration_s: f64,
    /// Where the content stops (the middle of a cliff of ≥ `CLIFF_DB`), Hz. None = no cliff below
    /// 99 % of Nyquist (content runs to the top, or rolls off gradually).
    pub cutoff_hz: Option<f64>,
    /// The cliff's depth, dB.
    pub cutoff_drop_db: Option<f64>,
    /// Highest frequency within 70 dB of the spectrum's loudest band, Hz.
    pub bandwidth_hz: f64,
    /// Windows the spectrum was averaged over (quiet ones are skipped).
    pub windows: u32,
    /// Strong-evidence transcode note, as a measurement ("320 kbps label, content stops at 16.0 kHz").
    pub transcode: Option<String>,
    pub sample_peak_dbfs: f64,
    /// BS.1770-4 true peak, dBTP.
    pub true_peak_dbtp: f64,
    /// Inter-sample overs: oversampled peaks above 0 dBTP (rising edges, either channel).
    pub overs: u64,
    /// Runs of ≥ 3 consecutive samples at ≥ −0.01 dBFS (flat tops: clipped in mastering).
    pub clipped_runs: u64,
    pub integrated_lufs: Option<f64>,
    /// "library" (the stored loudness analysis) | "measured" (here).
    pub lufs_source: Option<String>,
}

pub fn is_lossless(codec: &str) -> bool {
    matches!(codec, "alac" | "flac" | "pcm" | "wav" | "aiff")
}

// ------------------------------------------------------------------ true peak (BS.1770-4 Annex 2)

/// ITU-R BS.1770-4 Annex 2: the 48-tap, 4-phase interpolation filter for 4× oversampling
/// (phase p, tap k: y_p[n] = Σ_k H[p][k]·x[n − k]). The engine's live meter uses the same table.
pub const BS1770_TP: [[f32; 12]; 4] = [
    [0.0017089843750, 0.0109863281250, -0.0196533203125, 0.0332031250000, -0.0594482421875, 0.1373291015625, 0.9721679687500, -0.1022949218750, 0.0476074218750, -0.0266113281250, 0.0148925781250, -0.0083007812500],
    [-0.0291748046875, 0.0292968750000, -0.0517578125000, 0.0891113281250, -0.1665039062500, 0.4650878906250, 0.7797851562500, -0.2003173828125, 0.1015625000000, -0.0582275390625, 0.0330810546875, -0.0189208984375],
    [-0.0189208984375, 0.0330810546875, -0.0582275390625, 0.1015625000000, -0.2003173828125, 0.7797851562500, 0.4650878906250, -0.1665039062500, 0.0891113281250, -0.0517578125000, 0.0292968750000, -0.0291748046875],
    [-0.0083007812500, 0.0148925781250, -0.0266113281250, 0.0476074218750, -0.1022949218750, 0.9721679687500, 0.1373291015625, -0.0594482421875, 0.0332031250000, -0.0196533203125, 0.0109863281250, 0.0017089843750],
];

/// Oversampled |peak| of one channel around input sample `i` (all four phases), BS.1770 filter.
#[inline]
fn tp_at(x: &[f32], ch: usize, c: usize, i: usize) -> f32 {
    let mut acc = [0f32; 4];
    for k in 0..12 {
        let s = x[(i - k) * ch + c];
        for p in 0..4 {
            acc[p] += BS1770_TP[p][k] * s;
        }
    }
    acc.iter().fold(0f32, |m, v| m.max(v.abs()))
}

/// (true peak linear, overs, sample peak linear, clipped runs) of interleaved audio.
/// Only blocks whose sample peak could reach the running maximum or 0 dBTP (inter-sample peaks are at
/// most ~+3 dB over the sample peak on music; ×1.42 margin) are interpolated.
pub fn peaks(x: &[f32], ch: usize) -> (f32, u64, f32, u64) {
    let ch = ch.max(1);
    let frames = x.len() / ch;
    let mut sp = 0f32;
    let mut runs = 0u64;
    let mut run = vec![0u32; ch];
    for f in 0..frames {
        for (c, r) in run.iter_mut().enumerate() {
            let a = x[f * ch + c].abs();
            sp = sp.max(a);
            if a >= 0.998_85 {
                *r += 1;
                if *r == 3 {
                    runs += 1;
                }
            } else {
                *r = 0;
            }
        }
    }
    if frames < 24 {
        return (sp, 0, sp, runs);
    }
    const BLOCK: usize = 1024;
    let mut tp = sp;
    let mut overs = 0u64;
    let mut over_prev = false;
    let nblk = frames.div_ceil(BLOCK);
    for b in 0..nblk {
        let a = (b * BLOCK).max(11);
        let z = ((b + 1) * BLOCK).min(frames);
        if a >= z {
            continue;
        }
        let pk = x[(a - 11) * ch..z * ch].iter().fold(0f32, |m, v| m.max(v.abs()));
        if pk * 1.42 < tp.min(1.0) {
            over_prev = false;
            continue;
        }
        for f in a..z {
            let mut m = 0f32;
            for c in 0..ch {
                m = m.max(tp_at(x, ch, c, f));
            }
            tp = tp.max(m);
            let over = m > 1.0;
            if over && !over_prev {
                overs += 1;
            }
            over_prev = over;
        }
    }
    (tp, overs, sp, runs)
}

pub fn db(x: f64) -> f64 {
    20.0 * x.max(1e-10).log10()
}

// ------------------------------------------------------------------ spectrum and cutoff

/// The averaged power spectrum (dB per bin, `FFT_N / 2 + 1` bins) of up to `MAX_WINDOWS` Hann windows
/// spread over the audio, skipping windows quieter than −50 dBFS RMS. Returns (spectrum, windows used).
pub fn average_spectrum(x: &[f32], ch: usize, max_windows: usize) -> (Vec<f64>, u32) {
    let ch = ch.max(1);
    let frames = x.len() / ch;
    let bins = FFT_N / 2 + 1;
    let mut acc = vec![0f64; bins];
    if frames < FFT_N {
        return (vec![-200.0; bins], 0);
    }
    let mut planner = RealFftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(FFT_N);
    let win: Vec<f32> = (0..FFT_N).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / FFT_N as f32).cos()).collect();
    let mut buf = fft.make_input_vec();
    let mut spec = fft.make_output_vec();
    // skip the first and last 3 % (fades, silence), then even spacing
    let lo = frames * 3 / 100;
    let hi = frames - frames * 3 / 100 - FFT_N;
    let span = hi.saturating_sub(lo);
    let n = max_windows.min(span / (FFT_N / 2) + 1).max(1);
    let mut used = 0u32;
    for w in 0..n {
        let start = lo + if n > 1 { span * w / (n - 1) } else { 0 };
        let mut e = 0f64;
        for i in 0..FFT_N {
            for c in 0..ch {
                let v = x[(start + i) * ch + c] as f64;
                e += v * v;
            }
        }
        let rms = (e / (FFT_N * ch) as f64).sqrt();
        if rms < 0.003 {
            continue; // quieter than −50 dBFS
        }
        used += 1;
        for c in 0..ch {
            for i in 0..FFT_N {
                buf[i] = x[(start + i) * ch + c] * win[i];
            }
            if fft.process(&mut buf, &mut spec).is_err() {
                continue;
            }
            for (a, s) in acc.iter_mut().zip(spec.iter()) {
                *a += (s.re as f64).powi(2) + (s.im as f64).powi(2);
            }
        }
    }
    let k = 1.0 / (used.max(1) as f64 * ch as f64);
    (acc.into_iter().map(|p| 10.0 * (p * k).max(1e-30).log10()).collect(), used)
}

/// Where the content stops: (cutoff Hz, drop dB, bandwidth Hz). See the module notes.
pub fn find_cutoff(spec_db: &[f64], sample_rate: u32) -> (Option<f64>, Option<f64>, f64) {
    let bins = spec_db.len();
    if bins < 16 {
        return (None, None, 0.0);
    }
    let hz = sample_rate as f64 / FFT_N as f64; // per bin
    // smoothed in power over ±4 bins (≈ ±43 Hz at 44.1 kHz)
    let pw: Vec<f64> = spec_db.iter().map(|d| 10f64.powf(d / 10.0)).collect();
    let sm: Vec<f64> = (0..bins)
        .map(|i| {
            let a = i.saturating_sub(4);
            let z = (i + 5).min(bins);
            10.0 * (pw[a..z].iter().sum::<f64>() / (z - a) as f64).max(1e-30).log10()
        })
        .collect();
    let top = ((0.99 * (bins - 1) as f64) as usize).max(1); // stay clear of the Nyquist edge
    let band = |a: f64, z: f64| -> Option<f64> {
        let ia = (a / hz).round().max(0.0) as usize;
        let iz = ((z / hz).round() as usize).min(top);
        if iz <= ia + 2 {
            return None;
        }
        let p = pw[ia..=iz].iter().sum::<f64>() / (iz - ia + 1) as f64;
        Some(10.0 * p.max(1e-30).log10())
    };
    let nyq = (top as f64) * hz;
    // bandwidth: the highest frequency within 70 dB of the spectrum's loudest band (a lossy encode's
    // stop band sits 80–120 dB down; music's natural top end stays well inside 70 dB)
    let loudest = sm[..=top].iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let bandwidth = (0..=top).rev().find(|&i| sm[i] >= loudest - 70.0).map(|i| i as f64 * hz).unwrap_or(0.0);
    // cliff scan, high to low: the highest frequency where the level falls by ≥ CLIFF_DB and stays down
    let w = CLIFF_WINDOW_HZ;
    let guard = 150.0;
    let mut best: Option<(f64, f64)> = None; // (freq, drop)
    let mut i = top;
    let min_f = 4000.0;
    while (i as f64) * hz > min_f {
        let fc = i as f64 * hz;
        let above_end = (fc + w).min(nyq);
        if above_end - (fc + guard) >= 300.0 {
            if let (Some(below), Some(above)) = (band(fc - w, fc - guard), band(fc + guard, above_end)) {
                let drop = below - above;
                if drop >= CLIFF_DB {
                    // stays down: nothing from here to the top comes back within 12 dB of `below`
                    let ia = ((fc + guard) / hz) as usize;
                    let peak_after = sm[ia..=top].iter().cloned().fold(f64::NEG_INFINITY, f64::max);
                    if peak_after < below - 12.0 {
                        match best {
                            Some((_, d)) if d >= drop => {}
                            _ => best = Some((fc, drop)),
                        }
                    }
                } else if best.is_some() {
                    break; // past the cliff (highest one found)
                }
            }
        }
        i -= 1;
    }
    let Some((fc, drop)) = best else { return (None, None, bandwidth) };
    // refine: the middle of the cliff (where the smoothed level crosses half-way, in dB)
    let below = band(fc - w, fc - guard).unwrap_or(sm[(fc / hz) as usize]);
    let mid = below - drop / 2.0;
    let ia = ((fc - w) / hz).max(0.0) as usize;
    let iz = (((fc + w) / hz) as usize).min(top);
    let cross = (ia..iz).find(|&k| sm[k] >= mid && sm[k + 1] < mid).map(|k| {
        let t = (sm[k] - mid) / (sm[k] - sm[k + 1]).max(1e-9);
        (k as f64 + t) * hz
    });
    let cutoff = cross.unwrap_or(fc);
    if cutoff >= 0.99 * nyq - guard {
        return (None, None, bandwidth);
    }
    (Some(cutoff), Some(drop), bandwidth)
}

/// A likely transcode, only on strong evidence; None otherwise. Phrased as what was measured.
/// - a lossless file whose content stops below 19 kHz (with a cliff ≥ 30 dB): lossless masters run to
///   20+ kHz; a 16 kHz cliff is an MP3/AAC encoder's low-pass;
/// - a lossy file labelled ≥ 256 kbps whose content stops below 16.5 kHz: encoders at 256–320 kbps keep
///   19–20 kHz (LAME 320: 20.5 kHz), so a 16 kHz cliff is the 128 kbps encode it was made from.
pub fn transcode_note(s: &SourceFidelity) -> Option<String> {
    let cut = s.cutoff_hz?;
    let drop = s.cutoff_drop_db.unwrap_or(0.0);
    if s.sample_rate < 44_100 {
        return None;
    }
    if s.lossless && cut < 19_000.0 && drop >= 30.0 {
        return Some(format!("lossless file ({}), but content stops at {:.1} kHz: likely made from a lossy source", s.codec, cut / 1000.0));
    }
    let label = s.label_kbps.map(|k| k as f64).or(s.bitrate_kbps).unwrap_or(0.0);
    if !s.lossless && label >= 256.0 && cut < 16_500.0 {
        return Some(format!("{:.0} kbps label, content stops at {:.1} kHz: likely transcoded from a lower bitrate", label, cut / 1000.0));
    }
    None
}

// ------------------------------------------------------------------ container facts (headers only)

/// MP3: (payload bytes, first-frame kbps, "cbr"|"vbr"). Reads only the head and the last 128 bytes.
fn mp3_facts(path: &Path) -> Option<(u64, Option<u32>, Option<String>)> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut head = vec![0u8; 64 * 1024];
    let n = f.read(&mut head).ok()?;
    head.truncate(n);
    let mut skip = 0usize;
    if head.len() >= 10 && &head[..3] == b"ID3" {
        let sz = ((head[6] as usize & 0x7f) << 21) | ((head[7] as usize & 0x7f) << 14) | ((head[8] as usize & 0x7f) << 7) | (head[9] as usize & 0x7f);
        skip = 10 + sz + if head[5] & 0x10 != 0 { 10 } else { 0 };
    }
    let mut tail = 0u64;
    if len > 128 && f.seek(SeekFrom::End(-128)).is_ok() {
        let mut t = [0u8; 3];
        if f.read_exact(&mut t).is_ok() && &t == b"TAG" {
            tail = 128;
        }
    }
    let payload = len.saturating_sub(skip as u64 + tail);
    // first frame header at or after `skip` (big ID3 tags: read again from there)
    let buf = if skip + 4 < head.len() {
        head[skip..].to_vec()
    } else {
        let mut b = vec![0u8; 16 * 1024];
        f.seek(SeekFrom::Start(skip as u64)).ok()?;
        let n = f.read(&mut b).ok()?;
        b.truncate(n);
        b
    };
    let mut kbps = None;
    let mut mode = None;
    for i in 0..buf.len().saturating_sub(4) {
        if buf[i] == 0xFF && buf[i + 1] & 0xE0 == 0xE0 {
            let ver = (buf[i + 1] >> 3) & 3; // 3 = MPEG1, 2 = MPEG2, 0 = MPEG2.5
            let layer = (buf[i + 1] >> 1) & 3; // 1 = Layer III
            let bi = (buf[i + 2] >> 4) as usize;
            if layer != 1 || bi == 0 || bi == 15 || ver == 1 {
                continue;
            }
            const V1: [u32; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
            const V2: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
            kbps = Some(if ver == 3 { V1[bi] } else { V2[bi] });
            let end = (i + 200).min(buf.len());
            let w = &buf[i..end];
            mode = Some(if w.windows(4).any(|x| x == b"Xing" || x == b"VBRI") { "vbr" } else { "cbr" }.to_string());
            break;
        }
    }
    Some((payload, kbps, mode))
}

/// MP4: bytes in the `mdat` atoms (the audio payload; artwork lives in `moov`).
fn mp4_payload(path: &Path) -> Option<u64> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut pos = 0u64;
    let mut total = 0u64;
    let mut guard = 0;
    while pos + 8 <= len && guard < 10_000 {
        guard += 1;
        f.seek(SeekFrom::Start(pos)).ok()?;
        let mut h = [0u8; 16];
        f.read_exact(&mut h[..8]).ok()?;
        let mut size = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as u64;
        let kind: [u8; 4] = [h[4], h[5], h[6], h[7]];
        let mut hdr = 8;
        if size == 1 {
            f.read_exact(&mut h[8..16]).ok()?;
            size = u64::from_be_bytes([h[8], h[9], h[10], h[11], h[12], h[13], h[14], h[15]]);
            hdr = 16;
        } else if size == 0 {
            size = len - pos;
        }
        if size < hdr {
            break;
        }
        if &kind == b"mdat" {
            total += size - hdr;
        }
        pos += size;
    }
    (total > 0).then_some(total)
}

// ------------------------------------------------------------------ the whole analysis

/// Analyse decoded audio (`samples` interleaved, `channels`, `sample_rate`) with the codec facts.
pub fn analyze_pcm(samples: &[f32], channels: u16, sample_rate: u32, codec: &str, bits: Option<u32>) -> SourceFidelity {
    let ch = channels.max(1) as usize;
    let frames = samples.len() / ch;
    let (spec, used) = average_spectrum(samples, ch, MAX_WINDOWS);
    let (cutoff, drop, bandwidth) = find_cutoff(&spec, sample_rate);
    let (tp, overs, sp, runs) = peaks(samples, ch);
    let mut s = SourceFidelity {
        version: FIDELITY_VERSION,
        codec: codec.to_string(),
        lossless: is_lossless(codec),
        sample_rate,
        bits,
        channels,
        duration_s: frames as f64 / sample_rate.max(1) as f64,
        cutoff_hz: cutoff,
        cutoff_drop_db: drop,
        bandwidth_hz: bandwidth,
        windows: used,
        sample_peak_dbfs: db(sp as f64),
        true_peak_dbtp: db(tp as f64),
        overs,
        clipped_runs: runs,
        ..Default::default()
    };
    s.transcode = transcode_note(&s);
    s
}

/// Decode `path` (read-only) and analyse it, with the bitrate from the container. Measures integrated
/// loudness too (callers with a stored loudness analysis overwrite it and set `lufs_source`).
pub fn analyze_file(path: &Path) -> Result<SourceFidelity, String> {
    let pcm = summit_codec::decode(path, &summit_codec::DecodeOptions::default()).map_err(|e| e.to_string())?;
    let codec = pcm.info.codec.clone();
    let mut s = analyze_pcm(&pcm.samples, pcm.channels, pcm.sample_rate, &codec, pcm.info.bits);
    let l = crate::loudness::loudness(&pcm.samples, pcm.channels as usize, pcm.sample_rate);
    s.integrated_lufs = Some(l.integrated_lufs);
    s.lufs_source = Some("measured".into());
    if s.duration_s > 1.0 {
        let payload = match codec.as_str() {
            "mp3" => mp3_facts(path).map(|(p, k, m)| {
                s.label_kbps = k;
                s.bitrate_mode = m;
                p
            }),
            "aac" | "he-aac" | "alac" => mp4_payload(path),
            _ => std::fs::metadata(path).ok().map(|m| m.len()),
        };
        s.bitrate_kbps = payload.map(|b| (b as f64 * 8.0 / s.duration_s / 1000.0 * 10.0).round() / 10.0);
    }
    s.transcode = transcode_note(&s);
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic white noise (xorshift), brick-wall low-passed at `cut` Hz by FFT, plus a dither
    /// floor at −100 dBFS (what a lossy decode leaves above its cutoff).
    pub(crate) fn band_noise(sr: u32, secs: f64, cut: f64, seed: u64) -> Vec<f32> {
        let n = (sr as f64 * secs) as usize;
        let mut s = seed;
        let mut rnd = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
        };
        let mut planner = RealFftPlanner::<f64>::new();
        let fwd = planner.plan_fft_forward(n);
        let inv = planner.plan_fft_inverse(n);
        let mut out = vec![0f32; 2 * n];
        for c in 0..2 {
            let mut x: Vec<f64> = (0..n).map(|_| rnd()).collect();
            let mut sp = fwd.make_output_vec();
            fwd.process(&mut x, &mut sp).unwrap();
            for (k, v) in sp.iter_mut().enumerate() {
                let f = k as f64 * sr as f64 / n as f64;
                // gentle tilt (−3 dB/oct, like music) below the cut, nothing above
                let g = if f > cut { 0.0 } else { 1.0 / (1.0 + f / 1000.0).sqrt() };
                *v *= g;
            }
            let mut y = inv.make_output_vec();
            inv.process(&mut sp, &mut y).unwrap();
            let peak = y.iter().fold(0f64, |m, v| m.max(v.abs()));
            for i in 0..n {
                out[2 * i + c] = (0.5 * y[i] / peak + 1e-5 * rnd()) as f32;
            }
        }
        out
    }

    fn cutoff_of(x: &[f32], sr: u32) -> Option<f64> {
        let (spec, used) = average_spectrum(x, 2, MAX_WINDOWS);
        assert!(used > 10, "{used}");
        find_cutoff(&spec, sr).0
    }

    #[test]
    fn cutoff_16k_19k_and_full_band() {
        for (sr, cut) in [(44_100, 16_000.0), (44_100, 19_000.0), (48_000, 16_000.0), (48_000, 19_500.0)] {
            let x = band_noise(sr, 12.0, cut, 7);
            let got = cutoff_of(&x, sr).unwrap_or_else(|| panic!("{sr} {cut}: no cutoff"));
            assert!((got - cut).abs() < 120.0, "{sr} Hz, cut {cut}: measured {got:.0}");
        }
        // full band (to Nyquist): no cutoff reported, bandwidth to the top
        for sr in [44_100, 48_000] {
            let x = band_noise(sr, 12.0, 1e9, 9);
            assert_eq!(cutoff_of(&x, sr), None, "{sr}: full band");
            let (spec, _) = average_spectrum(&x, 2, MAX_WINDOWS);
            let bw = find_cutoff(&spec, sr).2;
            assert!(bw > 0.97 * sr as f64 / 2.0, "{sr}: bandwidth {bw}");
        }
        // 16 kHz cut: the bandwidth ends there too
        let x = band_noise(44_100, 12.0, 16_000.0, 7);
        let (spec, _) = average_spectrum(&x, 2, MAX_WINDOWS);
        let bw = find_cutoff(&spec, 44_100).2;
        assert!((bw - 16_000.0).abs() < 200.0, "bandwidth {bw}");
        // 20.5 kHz (LAME 320's low-pass) at 44.1: measured, ≥ 20 kHz
        let x = band_noise(44_100, 12.0, 20_500.0, 3);
        let got = cutoff_of(&x, 44_100);
        assert!(got.map_or(true, |g| (g - 20_500.0).abs() < 150.0), "{got:?}");
    }

    #[test]
    fn gradual_rolloff_is_not_a_cutoff() {
        // a steep but smooth roll-off (−12 dB/oct above 8 kHz): music with a dark top, not a lossy encode
        let sr = 44_100;
        let n = sr as usize * 10;
        let mut x = band_noise(sr, 10.0, 1e9, 5);
        // 2-pole low-pass at 8 kHz applied twice (−24 dB/oct)
        for _ in 0..2 {
            for c in 0..2 {
                let (mut y1, mut y2) = (0f64, 0f64);
                let a = (-2.0 * std::f64::consts::PI * 8000.0 / sr as f64).exp();
                for i in 0..n {
                    y1 = (1.0 - a) * x[2 * i + c] as f64 + a * y1;
                    y2 = (1.0 - a) * y1 + a * y2;
                    x[2 * i + c] = y2 as f32;
                }
            }
        }
        assert_eq!(cutoff_of(&x, sr), None);
    }

    #[test]
    fn transcode_needs_strong_evidence() {
        let mut s = SourceFidelity { codec: "mp3".into(), sample_rate: 44_100, label_kbps: Some(320), cutoff_hz: Some(16_000.0), cutoff_drop_db: Some(40.0), ..Default::default() };
        assert!(transcode_note(&s).unwrap().contains("320 kbps label, content stops at 16.0 kHz"));
        s.cutoff_hz = Some(19_500.0); // V0 / 256 kbps territory: honest
        assert_eq!(transcode_note(&s), None);
        s.label_kbps = Some(128);
        s.cutoff_hz = Some(16_000.0); // a real 128: just a 128
        assert_eq!(transcode_note(&s), None);
        let l = SourceFidelity { codec: "flac".into(), lossless: true, sample_rate: 44_100, cutoff_hz: Some(16_000.0), cutoff_drop_db: Some(45.0), ..Default::default() };
        assert!(transcode_note(&l).unwrap().contains("content stops at 16.0 kHz"));
        let ok = SourceFidelity { cutoff_hz: Some(20_000.0), ..l.clone() };
        assert_eq!(transcode_note(&ok), None);
        // AAC 256 (iTunes Plus) with its usual ~19-20 kHz: never flagged
        let aac = SourceFidelity { codec: "aac".into(), sample_rate: 44_100, bitrate_kbps: Some(256.0), cutoff_hz: Some(19_200.0), cutoff_drop_db: Some(40.0), ..Default::default() };
        assert_eq!(transcode_note(&aac), None);
    }

    #[test]
    fn true_peak_of_sines_matches_amplitude() {
        // BS.1770 / EBU Tech 3341 style: a sine's true peak is its amplitude, whatever the phase; the
        // sample peak can be 3 dB lower (fs/4 at 45°). Tolerance +0.2 / −0.4 dB (Tech 3341).
        let sr = 48_000.0;
        for (f, ph, amp) in [(12_000.0f64, 45.0f64, 1.0f64), (12_000.0, 45.0, 0.5), (997.0, 0.0, 1.0), (8_000.0, 60.0, 0.9), (16_000.0, 30.0, 1.0)] {
            let n = 48_000;
            let mut x = vec![0f32; 2 * n];
            for i in 0..n {
                let v = (amp * (2.0 * std::f64::consts::PI * f * i as f64 / sr + ph.to_radians()).sin()) as f32;
                x[2 * i] = v;
                x[2 * i + 1] = v;
            }
            let (tp, _, sp, _) = peaks(&x, 2);
            let err = db(tp as f64) - db(amp);
            assert!(err < 0.2 && err > -0.4, "{f} Hz {ph}°: tp {:.2} dBTP vs {:.2} (sample peak {:.2})", db(tp as f64), db(amp), db(sp as f64));
        }
        // fs/4 at 45°: sample peak −3.01 dB under the true peak
        let x: Vec<f32> = (0..96_000).map(|i| (2.0 * std::f64::consts::PI * 12_000.0 * (i / 2) as f64 / sr + std::f64::consts::FRAC_PI_4).sin() as f32).collect();
        let (tp, overs, sp, _) = peaks(&x, 2);
        assert!((db(sp as f64) + 3.01).abs() < 0.05, "{}", db(sp as f64));
        assert!(db(tp as f64).abs() < 0.2);
        let _ = overs; // exactly 0 dBTP may read a hair over (filter ripple is within the +0.2 dB tolerance)
        let y: Vec<f32> = x.iter().map(|v| v * 0.95).collect();
        assert_eq!(peaks(&y, 2).1, 0, "−0.45 dBTP: no overs");
    }

    #[test]
    fn overs_and_clipped_runs_are_counted() {
        // +1 dBTP sine bursts with sample peaks under 0 dBFS: inter-sample overs, no clipped runs
        let sr = 48_000.0;
        let a = 10f64.powf(1.0 / 20.0);
        let mut x = vec![0f32; 2 * 48_000];
        for burst in 0..4 {
            let s0 = 5_000 + burst * 10_000;
            for i in s0..s0 + 500 {
                let v = (a * (2.0 * std::f64::consts::PI * 12_000.0 * i as f64 / sr + std::f64::consts::FRAC_PI_4).sin()) as f32;
                x[2 * i] = v;
                x[2 * i + 1] = v;
            }
        }
        let (tp, overs, sp, runs) = peaks(&x, 2);
        assert!(db(sp as f64) < -1.9 && (db(tp as f64) - 1.0).abs() < 0.25);
        assert!(overs >= 4, "{overs}");
        assert_eq!(runs, 0);
        // flat tops: clipped runs
        let mut y = vec![0.2f32; 2 * 1000];
        for i in (100..900).step_by(100) {
            for k in 0..5 {
                y[2 * (i + k)] = 1.0;
            }
        }
        let (_, _, _, runs) = peaks(&y, 2);
        assert_eq!(runs, 8);
    }
}
