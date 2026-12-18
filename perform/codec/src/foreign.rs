//! Other tools' timelines vs Summit's (measured 2026-12-18; perform/DESIGN.md › Codecs › Other tools'
//! timelines). Summit's timeline is the gapless decode (Apple-exact trims, [`crate::timeline`]).
//!
//! - **rekordbox / CDJs (Pioneer)**: never trims. AAC sits `priming` (2112 frames, 47.9 ms) later than
//!   Summit; MP3 sits `Summit's trim` later (529 with no header, 529 + iTunSMPB delay, 529 + LAME delay),
//!   plus one more MPEG frame on most files with a Xing/Info frame (the Info frame counted as audio; the
//!   class isn't predictable from the headers: `perform_export::mp3` measures it against a rekordbox grid
//!   when it can, and assumes +1 frame otherwise). ALAC / AIFF / WAV: 0.
//! - **SoundSwitch**: AAC / ALAC / PCM agree with Summit (it decodes with Apple's frameworks); MP3 is the
//!   untrimmed decode plus the Info frame when there is one (one class, no split), less a further
//!   4.5 ms measured on every MP3 class (no header, LAME, iTunSMPB; 77 scripts) and on no other format.
//!
//! `Offset::ms` is added to a Summit position to get the tool's position (subtract it to import).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::DecodeError;

/// SoundSwitch's MP3 scripts sit this much earlier than "untrimmed + Info frame" predicts (median of
/// 77 library scripts against Summit's grid, relative to its AAC / ALAC / PCM scripts).
pub const SOUNDSWITCH_MP3_RESIDUAL_MS: f64 = 4.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// rekordbox and Pioneer players.
    Pioneer,
    SoundSwitch,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Offset {
    /// Tool position − Summit position, in frames at `sample_rate`.
    pub frames: i64,
    pub sample_rate: u32,
    pub ms: f64,
    /// Why: "aac priming", "mp3 trim + Info frame", "same timeline", …
    pub basis: String,
    /// The MP3 had a Xing/Info frame (Pioneer counts it on most files, SoundSwitch on all).
    pub info_frame: bool,
    /// MPEG samples per frame (1152 / 576), 0 for other codecs.
    pub frame_samples: u32,
}

/// How far `tool`'s timeline is from Summit's for this file (headers only, read-only).
pub fn offset(tool: Tool, path: &Path) -> Result<Offset, DecodeError> {
    let t = crate::timeline(path)?;
    let rate = t.sample_rate.max(1);
    let (frames, basis, info_frame, fs) = match t.codec.as_str() {
        "mp3" => {
            let (info, fs) = mp3_info_frame(path).unwrap_or((false, 1152));
            let mut extra = if info { fs as i64 } else { 0 };
            if tool == Tool::SoundSwitch {
                extra -= (SOUNDSWITCH_MP3_RESIDUAL_MS * rate as f64 / 1000.0).round() as i64;
            }
            let b = if info { format!("mp3 untrimmed ({}) + Info frame", t.gapless_basis) } else { format!("mp3 untrimmed ({})", t.gapless_basis) };
            (t.trim_start as i64 + extra, b, info, fs)
        }
        "aac" | "he-aac" | "he-aac v2" => match tool {
            Tool::Pioneer => (t.trim_start as i64, format!("aac priming ({})", t.gapless_basis), false, 0),
            Tool::SoundSwitch => (0, "same timeline (Apple decoder)".into(), false, 0),
        },
        _ => (0, "same timeline".into(), false, 0),
    };
    Ok(Offset { frames, sample_rate: rate, ms: frames as f64 * 1000.0 / rate as f64, basis, info_frame, frame_samples: fs })
}

/// Does the first MPEG frame carry a Xing/Info tag? (and samples per frame)
pub fn mp3_info_frame(path: &Path) -> std::io::Result<(bool, u32)> {
    let mut f = File::open(path)?;
    let mut pos = 0u64;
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
    let mut b = vec![0u8; 64 * 1024];
    let n = f.read(&mut b)?;
    b.truncate(n);
    let mut i = 0;
    while i + 4 <= b.len() {
        let h = u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        let ver = (h >> 19) & 3;
        let layer = (h >> 17) & 3;
        if (h >> 21) & 0x7ff == 0x7ff && ver != 1 && layer == 1 && (h >> 12) & 15 != 15 && (h >> 12) & 15 != 0 && (h >> 10) & 3 != 3 {
            let mpeg1 = ver == 3;
            let mono = (h >> 6) & 3 == 3;
            let side = match (mpeg1, mono) {
                (true, false) => 32,
                (true, true) => 17,
                (false, false) => 17,
                (false, true) => 9,
            };
            let at = i + 4 + side;
            let tag = b.get(at..at + 4).is_some_and(|t| t == b"Xing" || t == b"Info");
            return Ok((tag, if mpeg1 { 1152 } else { 576 }));
        }
        i += 1;
    }
    Ok((false, 1152))
}
