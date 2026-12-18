//! Summit's one audio decoder. Every crate that turns a file into samples (the engine's deck load,
//! stems, analysis / BPM / grid, the lighting auto-scripter, core's jobs) calls [`decode`], so a
//! beat at sample N in playback is at sample N in every analysis.
//!
//! - **symphonia** everywhere (Mac and Android): MP3, AAC-LC, ALAC, FLAC, AIFF, WAV.
//!   The gapless trims are made to match Apple's AudioFile exactly (measured against `afconvert`,
//!   see `perform/DESIGN.md` › Codecs): MP4 edit lists / iTunSMPB (symphonia ignores them: AAC was
//!   2112 frames late), and MP3s without a LAME/Xing header (529-frame decoder delay + iTunSMPB).
//! - **AudioToolbox** (ExtAudioFile, macOS only) for what symphonia can't decode: HE-AAC (SBR/PS),
//!   and any other file symphonia rejects that Core Audio can read.
//! - FairPlay-protected iTunes / Apple Music files are detected and refused with a clear message.
//!
//! Files are opened read-only and only read.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

pub mod mp4;
mod sym;
#[cfg(target_os = "macos")]
mod at;

/// Decoded audio at the file's own rate, interleaved. `channels` is 1 or 2 (wider files keep their
/// first two channels), unless [`DecodeOptions::stereo`] asked for 2 always.
#[derive(Clone, Debug, Default)]
pub struct Pcm {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub channels: u16,
    pub info: Info,
}

impl Pcm {
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1) as usize
    }
}

/// Which decoder produced the audio.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backend {
    #[default]
    Symphonia,
    /// macOS AudioToolbox (ExtAudioFile).
    AudioToolbox,
}

/// What was decoded and how (for the "why" views and the logs).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    /// "mp3", "aac", "he-aac", "alac", "flac", "pcm", …
    pub codec: String,
    pub backend: Backend,
    /// Source bit depth when the codec has one (ALAC / PCM / FLAC).
    pub bits: Option<u32>,
    /// Source channel count.
    pub source_channels: u16,
    /// Frames dropped from the start (encoder delay / priming) and the gapless length, if known.
    pub trim_start: u64,
    pub valid_frames: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DecodeError {
    Io(String),
    /// FairPlay DRM (old iTunes Store purchases, Apple Music downloads): nothing outside Music.app
    /// can decode these.
    Protected,
    Unsupported(String),
    Decode(String),
    Cancelled,
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DecodeError::Io(m) => write!(f, "can't open: {m}"),
            DecodeError::Protected => write!(
                f,
                "protected by Apple DRM (an Apple Music download or an old iTunes Store purchase): only Music can play it"
            ),
            DecodeError::Unsupported(m) => write!(f, "unsupported: {m}"),
            DecodeError::Decode(m) => write!(f, "can't decode: {m}"),
            DecodeError::Cancelled => write!(f, "cancelled"),
        }
    }
}
impl std::error::Error for DecodeError {}

#[derive(Default)]
pub struct DecodeOptions<'a> {
    /// Always return stereo (mono duplicated). The engine wants this; loudness wants mono kept.
    pub stereo: bool,
    /// Polled every few hundred packets.
    pub cancel: Option<&'a AtomicBool>,
    /// 0..1, called from the decoding thread.
    pub progress: Option<&'a dyn Fn(f32)>,
    /// Testing / comparison: force a backend (AudioToolbox is macOS only).
    pub force: Option<Backend>,
}

impl DecodeOptions<'_> {
    fn cancelled(&self) -> bool {
        self.cancel.is_some_and(|c| c.load(Ordering::Relaxed))
    }
    fn progress(&self, p: f32) {
        if let Some(f) = self.progress {
            f(p.clamp(0.0, 1.0));
        }
    }
}

/// Decode a whole file. See the module docs for which decoder handles what.
pub fn decode(path: &Path, opts: &DecodeOptions) -> Result<Pcm, DecodeError> {
    let mut head = [0u8; 16];
    let n = File::open(path)
        .and_then(|mut f| f.read(&mut head))
        .map_err(|e| DecodeError::Io(format!("{}: {e}", path.display())))?;
    let mp4 = if mp4::sniff(&head[..n]) {
        // best effort: a moov we can't parse just means no trims / routing hints
        mp4::parse(path).unwrap_or(None)
    } else {
        None
    };
    if let Some(m) = &mp4 {
        if m.protected {
            return Err(DecodeError::Protected);
        }
    }
    let route = mp4.as_ref().map(route).unwrap_or(Route::Symphonia);
    let backend = opts.force.unwrap_or(match route {
        Route::Symphonia => Backend::Symphonia,
        Route::AudioToolbox if cfg!(target_os = "macos") => Backend::AudioToolbox,
        Route::AudioToolbox => Backend::Symphonia,
        Route::Required => Backend::AudioToolbox,
    });
    match backend {
        Backend::AudioToolbox => at_decode(path, opts),
        Backend::Symphonia => match sym::decode(path, opts, mp4.as_ref()) {
            // anything symphonia can't read, Core Audio may (macOS)
            Err(DecodeError::Unsupported(m)) if cfg!(target_os = "macos") && opts.force.is_none() => {
                at_decode(path, opts).map_err(|e| match e {
                    DecodeError::Cancelled => e,
                    _ => DecodeError::Unsupported(m),
                })
            }
            r => r,
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Route {
    Symphonia,
    /// Better on Core Audio (macOS); symphonia is the best effort elsewhere.
    AudioToolbox,
    /// Only Core Audio can decode it (macOS); an error elsewhere.
    Required,
}

/// HE-AAC: symphonia decodes only the AAC-LC core of it (half the rate, half the bandwidth).
/// Explicitly signalled SBR/PS → Core Audio. An AAC core at ≤ 24 kHz is usually implicitly
/// signalled HE-AAC (only the bitstream says so) → Core Audio too, which decodes plain
/// low-rate AAC-LC exactly as well. Codecs symphonia lacks (AC-3, …) → Core Audio.
fn route(m: &mp4::Mp4Audio) -> Route {
    if m.is_aac() {
        if m.sbr || matches!(m.aot, Some(5) | Some(29)) {
            Route::Required
        } else if m.asc_rate.is_some_and(|r| r <= 24000) {
            Route::AudioToolbox
        } else {
            Route::Symphonia
        }
    } else if matches!(&m.entry, b"alac" | b"fLaC" | b"mp4a" | b".mp3" | b"lpcm" | b"sowt" | b"twos") {
        Route::Symphonia
    } else {
        Route::Required
    }
}

/// Decode to interleaved stereo at the file's rate (what the engine and lighting use).
pub fn decode_stereo(path: &Path) -> Result<Pcm, DecodeError> {
    decode(path, &DecodeOptions { stereo: true, ..Default::default() })
}


#[cfg(target_os = "macos")]
fn at_decode(path: &Path, opts: &DecodeOptions) -> Result<Pcm, DecodeError> {
    at::decode(path, opts)
}

#[cfg(not(target_os = "macos"))]
fn at_decode(_path: &Path, _opts: &DecodeOptions) -> Result<Pcm, DecodeError> {
    Err(DecodeError::Unsupported("HE-AAC and this codec can only be decoded on the Mac (Core Audio)".into()))
}

/// Shared by both backends: fold `ch`-channel interleaved `src` into `out` as 1 or 2 channels.
pub(crate) fn push_frames(out: &mut Vec<f32>, src: &[f32], ch: usize, out_ch: usize) {
    if ch == out_ch {
        out.extend_from_slice(src);
    } else if out_ch == 2 {
        for f in src.chunks_exact(ch) {
            out.push(f[0]);
            out.push(if ch > 1 { f[1] } else { f[0] });
        }
    } else {
        out.extend(src.chunks_exact(ch).map(|f| f[0]));
    }
}
