//! Timing: Summit's timeline vs. the Pioneer (rekordbox / CDJ) timeline, per file.
//!
//! Summit's grids, cues and waveforms are in **Summit's decode time** (`summit_codec`: Apple-exact gapless
//! trims). Pioneer never trims (measured against rekordbox.xml on 180 library files, 2026-12-18, perform/DESIGN.md
//! › Codecs › Other tools' timelines):
//!
//! - **AAC**: rekordbox includes the encoder priming: +2112 frames (47.9 ms at 44.1 kHz). ALAC / AIFF / WAV: 0.
//! - **MP3**: rekordbox is the untrimmed decode, so it sits Summit's whole trim later: 529 frames with no header,
//!   529 + iTunSMPB delay, or 529 + LAME delay (usually 1105 = 25.06 ms); files with a Xing/Info frame often by one
//!   more MPEG frame (the Info frame counted as audio). Which of those two classes a tagged file falls in is not
//!   predictable from its headers (encoder, LAME CRC, flags, ID3 size, bit reservoir were all checked), so:
//!   - with a rekordbox reference grid for the file (a `rekordbox.xml` the user exported), the class is measured;
//!   - otherwise the majority class (+1 frame) is used, and the "why" view says so.
//!
//! `Timing::offset_ms` is added to every Summit position to get the Pioneer position.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde::Serialize;

const BITRATES_V1: [u32; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
const BITRATES_V2: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];

/// What the first frames of an MP3 say.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Mp3Info {
    /// Byte offset of the first MPEG frame (after ID3v2 tags).
    pub audio_start: u64,
    pub sample_rate: u32,
    /// Samples per MPEG frame (1152 for MPEG-1 layer III, 576 for MPEG-2/2.5).
    pub frame_samples: u32,
    pub bitrate_kbps: u32,
    /// "Xing" | "Info" | "VBRI" | None.
    pub tag: Option<String>,
    /// Encoder string from the LAME extension ("LAME3.100", "Lavc58.35"…).
    pub encoder: Option<String>,
    /// Encoder delay from the LAME extension (samples, usually 576).
    pub enc_delay: Option<u32>,
    /// LAME tag CRC: Some(true) valid, Some(false) wrong, None absent.
    pub lame_crc_ok: Option<bool>,
    /// Samples symphonia trims at the start (529 + delay when it accepts the LAME extension, else 0).
    pub symphonia_trim: u32,
    /// Total MPEG frames from the Xing/Info tag, if present.
    pub num_frames: Option<u32>,
}

fn crc16_ansi(data: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for &b in data {
        crc ^= b as u16;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xA001 } else { crc >> 1 };
        }
    }
    crc
}

struct Header {
    mpeg1: bool,
    sample_rate: u32,
    bitrate: u32,
    size: usize,
    side_info: usize,
    crc: bool,
}

fn parse_header(h: u32) -> Option<Header> {
    if (h >> 21) & 0x7ff != 0x7ff {
        return None;
    }
    let ver = (h >> 19) & 3; // 3 = MPEG-1, 2 = MPEG-2, 0 = MPEG-2.5
    let layer = (h >> 17) & 3; // 1 = layer III
    if ver == 1 || layer != 1 {
        return None;
    }
    let bri = ((h >> 12) & 15) as usize;
    let sri = ((h >> 10) & 3) as usize;
    if bri == 0 || bri == 15 || sri == 3 {
        return None;
    }
    let mpeg1 = ver == 3;
    let base = [44100, 48000, 32000][sri];
    let sample_rate = match ver {
        3 => base,
        2 => base / 2,
        _ => base / 4,
    };
    let bitrate = if mpeg1 { BITRATES_V1[bri] } else { BITRATES_V2[bri] };
    let pad = ((h >> 9) & 1) as usize;
    let mono = (h >> 6) & 3 == 3;
    let size = (if mpeg1 { 144 } else { 72 }) * bitrate as usize * 1000 / sample_rate as usize + pad;
    let side_info = match (mpeg1, mono) {
        (true, false) => 32,
        (true, true) => 17,
        (false, false) => 17,
        (false, true) => 9,
    };
    Some(Header { mpeg1, sample_rate, bitrate, size, side_info, crc: (h >> 16) & 1 == 0 })
}

/// Read the first frames of an MP3 (read-only; never more than a few hundred KB past the ID3 tag).
pub fn probe(path: &Path) -> std::io::Result<Option<Mp3Info>> {
    let mut f = File::open(path)?;
    let mut pos: u64 = 0;
    // Skip ID3v2 tags (there may be more than one).
    loop {
        let mut h = [0u8; 10];
        f.seek(SeekFrom::Start(pos))?;
        if f.read(&mut h)? < 10 || &h[..3] != b"ID3" {
            break;
        }
        let size = ((h[6] as u64 & 0x7f) << 21) | ((h[7] as u64 & 0x7f) << 14) | ((h[8] as u64 & 0x7f) << 7) | (h[9] as u64 & 0x7f);
        pos += 10 + size + if h[5] & 0x10 != 0 { 10 } else { 0 };
    }
    f.seek(SeekFrom::Start(pos))?;
    let mut buf = vec![0u8; 256 * 1024];
    let n = read_full(&mut f, &mut buf)?;
    buf.truncate(n);
    // First header followed by a second valid header at the computed distance.
    let mut i = 0usize;
    let first = loop {
        if i + 4 > buf.len() {
            return Ok(None);
        }
        let h = u32::from_be_bytes([buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]);
        if let Some(hd) = parse_header(h) {
            let j = i + hd.size;
            let ok = j + 4 > buf.len()
                || parse_header(u32::from_be_bytes([buf[j], buf[j + 1], buf[j + 2], buf[j + 3]])).is_some();
            if ok {
                break (i, hd);
            }
        }
        i += 1;
    };
    let (at, hd) = first;
    let frame = &buf[at..(at + hd.size).min(buf.len())];
    let mut info = Mp3Info {
        audio_start: pos + at as u64,
        sample_rate: hd.sample_rate,
        frame_samples: if hd.mpeg1 { 1152 } else { 576 },
        bitrate_kbps: hd.bitrate,
        ..Default::default()
    };
    // Xing/Info sits right after the side information (CRC not counted, as symphonia does).
    let off = 4 + hd.side_info;
    if frame.len() >= off + 8 && (&frame[off..off + 4] == b"Xing" || &frame[off..off + 4] == b"Info") {
        info.tag = Some(String::from_utf8_lossy(&frame[off..off + 4]).into());
        let flags = u32::from_be_bytes(frame[off + 4..off + 8].try_into().unwrap());
        let mut j = off + 8;
        if flags & 1 != 0 && frame.len() >= j + 4 {
            info.num_frames = Some(u32::from_be_bytes(frame[j..j + 4].try_into().unwrap()));
            j += 4;
        }
        if flags & 2 != 0 {
            j += 4;
        }
        if flags & 4 != 0 {
            j += 100;
        }
        if flags & 8 != 0 {
            j += 4;
        }
        if frame.len() >= j + 24 {
            let enc = &frame[j..j + 9];
            let encs = String::from_utf8_lossy(enc).trim_end_matches(['\0', ' ']).to_string();
            let t = &frame[j + 21..j + 24];
            let trim = ((t[0] as u32) << 16) | ((t[1] as u32) << 8) | t[2] as u32;
            let delay = trim >> 12;
            let known = matches!(&enc[..4], b"LAME" | b"Lavf" | b"Lavc");
            // CRC over everything before the CRC field (header + side info + tag up to byte 190 of the frame).
            let crc_at = j + 34;
            let has_crc_field = frame.len() >= crc_at + 2 && (hd.crc || &enc[..4] == b"LAME");
            let crc_ok = if has_crc_field {
                let written = u16::from_be_bytes([frame[crc_at], frame[crc_at + 1]]);
                Some(written == 0 || written == crc16_ansi(&frame[..crc_at]))
            } else {
                None
            };
            info.encoder = (!encs.is_empty()).then_some(encs);
            info.lame_crc_ok = crc_ok;
            if known {
                info.enc_delay = Some(delay);
                // symphonia accepts the extension when the CRC is absent, zero or right.
                if crc_ok != Some(false) {
                    info.symphonia_trim = 529 + delay;
                }
            }
        }
    } else if frame.len() >= 36 + 4 && &frame[36..40] == b"VBRI" {
        info.tag = Some("VBRI".into());
    }
    Ok(Some(info))
}

fn read_full(f: &mut File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        let k = f.read(&mut buf[n..])?;
        if k == 0 {
            break;
        }
        n += k;
    }
    Ok(n)
}

/// How Summit positions map to Pioneer positions for one file.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Timing {
    /// Add to a Summit position (ms) to get the Pioneer position (ms).
    pub offset_ms: f64,
    /// `none` (not an MP3 / no tag: timelines agree), `mp3_measured` (class measured against a rekordbox grid),
    /// `mp3_default` (majority class assumed), `mp3_no_tag`.
    pub basis: String,
    /// Extra MPEG frames counted by Pioneer beyond the untrimmed decode (0 or 1).
    pub extra_frames: Option<u32>,
    pub mp3: Option<Mp3Info>,
    /// User adjustment included in `offset_ms`.
    pub adjust_ms: f64,
}

impl Timing {
    pub fn zero() -> Timing {
        Timing { offset_ms: 0.0, basis: "none".into(), extra_frames: None, mp3: None, adjust_ms: 0.0 }
    }
}

/// The rekordbox grid for a file, for measuring its class (first beat in rekordbox seconds and its tempo).
#[derive(Debug, Clone, Copy)]
pub struct ReferenceGrid {
    pub first_beat_ms: f64,
    pub bpm: f64,
}

/// The analyzer's bias on MP3s (Summit beats sit this much later than rekordbox's once the timelines are aligned;
/// median residual of 26 no-header MP3s on the Apple-exact decode, 2026-12-18). Used only to pick the class,
/// never added to exported positions.
pub(crate) const ANALYZER_MP3_BIAS_MS: f64 = 1.3;

/// Decide the offset for one file.
/// `summit_grid`: Summit's (first beat ms, bpm) — needed only to measure against `reference`.
pub fn timing(
    path: &Path,
    format: Option<&str>,
    summit_grid: Option<(f64, f64)>,
    reference: Option<ReferenceGrid>,
    adjust_mp3_ms: f64,
) -> Timing {
    let is_mp3 = format.map(|f| f.eq_ignore_ascii_case("mp3")).unwrap_or(false)
        || path.extension().map(|e| e.eq_ignore_ascii_case("mp3")).unwrap_or(false);
    if !is_mp3 {
        // AAC: rekordbox keeps the encoder priming that Summit's decode drops
        return match summit_codec::foreign::offset(summit_codec::foreign::Tool::Pioneer, path) {
            Ok(o) if o.frames != 0 => Timing { offset_ms: o.ms, basis: "aac_priming".into(), extra_frames: None, mp3: None, adjust_ms: 0.0 },
            _ => Timing::zero(),
        };
    }
    let info = match probe(path) {
        Ok(Some(i)) => i,
        _ => {
            return Timing { offset_ms: adjust_mp3_ms, basis: "mp3_unreadable".into(), extra_frames: None, mp3: None, adjust_ms: adjust_mp3_ms };
        }
    };
    let sr = info.sample_rate.max(1) as f64;
    // Summit's whole trim (the decoder's own rules: LAME header, iTunSMPB, or the 529-frame decoder delay)
    let trim = summit_codec::timeline(path)
        .map(|t| t.trim_start)
        .unwrap_or(if info.symphonia_trim > 0 { info.symphonia_trim as u64 } else { 529 });
    let trim_ms = trim as f64 * 1000.0 / sr;
    let frame_ms = info.frame_samples as f64 * 1000.0 / sr;
    if info.tag.is_none() {
        return Timing { offset_ms: trim_ms + adjust_mp3_ms, basis: "mp3_no_tag".into(), extra_frames: Some(0), mp3: Some(info), adjust_ms: adjust_mp3_ms };
    }
    let mut extra = 1u32;
    let mut basis = "mp3_default";
    if let (Some(rf), Some((first, bpm))) = (reference, summit_grid) {
        if bpm > 0.0 && (rf.bpm - bpm).abs() < 0.05 {
            let beat = 60_000.0 / bpm;
            // rekordbox − Summit, wrapped to (−beat/2, beat/2].
            let mut d = (rf.first_beat_ms - first) % beat;
            if d > beat / 2.0 {
                d -= beat;
            }
            if d <= -beat / 2.0 {
                d += beat;
            }
            let d = d + ANALYZER_MP3_BIAS_MS;
            let best = (0..=1u32)
                .map(|k| (k, (d - (trim_ms + k as f64 * frame_ms)).abs()))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap();
            if best.1 < 9.0 {
                extra = best.0;
                basis = "mp3_measured";
            }
        }
    }
    Timing {
        offset_ms: trim_ms + extra as f64 * frame_ms + adjust_mp3_ms,
        basis: basis.into(),
        extra_frames: Some(extra),
        mp3: Some(info),
        adjust_ms: adjust_mp3_ms,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame_header(mpeg1: bool) -> [u8; 4] {
        // 128 kbps, 44.1 kHz (or 22.05 kHz for MPEG-2), joint stereo, no CRC.
        if mpeg1 {
            [0xFF, 0xFB, 0x90, 0x40]
        } else {
            [0xFF, 0xF3, 0x90, 0x40]
        }
    }

    fn write_mp3(dir: &Path, name: &str, info_tag: bool, lame: bool) -> std::path::PathBuf {
        let h = frame_header(true);
        let size = 144 * 128_000 / 44100; // 417
        let mut out = Vec::new();
        // ID3v2.4 with 20 bytes of padding.
        out.extend_from_slice(b"ID3\x04\x00\x00\x00\x00\x00\x14");
        out.extend(std::iter::repeat_n(0u8, 20));
        let mut first = vec![0u8; size];
        first[..4].copy_from_slice(&h);
        if info_tag {
            let off = 4 + 32;
            first[off..off + 4].copy_from_slice(b"Info");
            first[off + 4..off + 8].copy_from_slice(&3u32.to_be_bytes()); // frames + bytes
            first[off + 8..off + 12].copy_from_slice(&100u32.to_be_bytes());
            let j = off + 16;
            if lame {
                first[j..j + 9].copy_from_slice(b"LAME3.100");
                // delay 576, padding 1000
                let trim: u32 = (576 << 12) | 1000;
                first[j + 21] = (trim >> 16) as u8;
                first[j + 22] = (trim >> 8) as u8;
                first[j + 23] = trim as u8;
                let crc = crc16_ansi(&first[..j + 34]);
                first[j + 34..j + 36].copy_from_slice(&crc.to_be_bytes());
            }
        }
        out.extend_from_slice(&first);
        for _ in 0..5 {
            let mut fr = vec![0u8; size];
            fr[..4].copy_from_slice(&h);
            out.extend_from_slice(&fr);
        }
        let p = dir.join(name);
        std::fs::write(&p, out).unwrap();
        p
    }

    #[test]
    fn probes_lame_info_frame() {
        let d = tempfile::tempdir().unwrap();
        let p = write_mp3(d.path(), "a.mp3", true, true);
        let i = probe(&p).unwrap().unwrap();
        assert_eq!(i.audio_start, 30);
        assert_eq!(i.tag.as_deref(), Some("Info"));
        assert_eq!(i.encoder.as_deref(), Some("LAME3.100"));
        assert_eq!(i.enc_delay, Some(576));
        assert_eq!(i.lame_crc_ok, Some(true));
        assert_eq!(i.symphonia_trim, 1105);
        let t = timing(&p, Some("mp3"), None, None, 0.0);
        assert_eq!(t.basis, "mp3_default");
        assert!((t.offset_ms - (1105.0 + 1152.0) / 44.1).abs() < 1e-9);
    }

    #[test]
    fn no_tag_means_decoder_delay_only() {
        // Summit drops the 529-frame decoder delay (as Apple does); Pioneer doesn't
        let d = tempfile::tempdir().unwrap();
        let p = write_mp3(d.path(), "b.mp3", false, false);
        let t = timing(&p, Some("mp3"), None, None, 0.0);
        assert_eq!(t.basis, "mp3_no_tag");
        assert!((t.offset_ms - 529.0 / 44.1).abs() < 1e-9, "{}", t.offset_ms);
        assert_eq!(timing(Path::new("x.m4a"), Some("m4a"), None, None, 5.0).offset_ms, 0.0);
    }

    #[test]
    fn aac_priming_and_alac() {
        let fx = concat!(env!("CARGO_MANIFEST_DIR"), "/../codec/tests/fixtures/");
        let t = timing(Path::new(&format!("{fx}aac_44k.m4a")), Some("m4a"), None, None, 0.0);
        assert_eq!(t.basis, "aac_priming");
        assert!((t.offset_ms - 2112.0 / 44.1).abs() < 1e-9);
        assert_eq!(timing(Path::new(&format!("{fx}alac24_44k.m4a")), Some("m4a"), None, None, 0.0).offset_ms, 0.0);
    }

    #[test]
    fn measures_class_against_reference() {
        let d = tempfile::tempdir().unwrap();
        let p = write_mp3(d.path(), "c.mp3", true, true);
        let trim = 1105.0 / 44.1;
        // rekordbox grid sits trim − bias later than Summit's (class "+0 frames").
        let rf = ReferenceGrid { first_beat_ms: 100.0 + trim - ANALYZER_MP3_BIAS_MS + 500.0 * 3.0, bpm: 120.0 };
        let t = timing(&p, Some("mp3"), Some((100.0, 120.0)), Some(rf), 0.0);
        assert_eq!(t.basis, "mp3_measured");
        assert_eq!(t.extra_frames, Some(0));
        assert!((t.offset_ms - trim).abs() < 1e-9);
        let rf = ReferenceGrid { first_beat_ms: 100.0 + trim + 1152.0 / 44.1 - ANALYZER_MP3_BIAS_MS, bpm: 120.0 };
        let t = timing(&p, Some("mp3"), Some((100.0, 120.0)), Some(rf), 2.0);
        assert_eq!(t.extra_frames, Some(1));
        assert!((t.offset_ms - (trim + 1152.0 / 44.1 + 2.0)).abs() < 1e-9);
    }
}
