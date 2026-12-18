//! Whole-file decode with symphonia. Files are opened read-only and only read (Summit rule: music
//! files are never written).

use std::fs::File;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

use crate::{AnalysisError, Pcm};

/// Decode `path` to interleaved f32 at the file's own rate, keeping mono as mono (loudness counts
/// channels) and anything wider as its first two channels.
pub fn decode_file(path: &Path, cancel: Option<&AtomicBool>) -> Result<Pcm, AnalysisError> {
    let err = |m: String| AnalysisError::Decode(m);
    let file = File::open(path).map_err(|e| AnalysisError::Io(format!("{}: {e}", path.display())))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(&ext.to_ascii_lowercase());
    }
    let mut format = symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| err(format!("unsupported format: {e}")))?;
    let track = format.default_track(TrackType::Audio).ok_or_else(|| err("no audio track".into()))?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| err("no audio codec parameters".into()))?
        .clone();
    let mut rate = params.sample_rate.unwrap_or(0);
    let est_frames = track.num_frames.unwrap_or(0) as usize;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(|e| err(format!("unsupported codec: {e}")))?;

    let mut out: Vec<f32> = Vec::new();
    let mut channels: usize = 0;
    let mut buf: Vec<f32> = Vec::new();
    let mut errors = 0usize;
    let mut packets = 0usize;
    loop {
        packets += 1;
        if packets % 256 == 0 && cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err(AnalysisError::Cancelled);
        }
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(SymError::ResetRequired) => break,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => {
                if out.is_empty() {
                    return Err(err(format!("read: {e}")));
                }
                break;
            }
        };
        if packet.track_id != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(audio) => {
                let ch = audio.spec().channels().count().max(1);
                if rate == 0 {
                    rate = audio.spec().rate();
                }
                if channels == 0 {
                    channels = ch.min(2);
                    out.reserve(est_frames * channels + 4096);
                }
                let n = audio.samples_interleaved();
                if n == 0 {
                    continue;
                }
                buf.resize(n, 0.0);
                audio.copy_to_slice_interleaved(&mut buf[..]);
                let frames = n / ch;
                if ch == channels {
                    out.extend_from_slice(&buf[..frames * ch]);
                } else {
                    // channel count changed mid-stream or > 2: keep the layout we started with
                    for f in 0..frames {
                        let l = buf[f * ch];
                        let r = if ch > 1 { buf[f * ch + 1] } else { l };
                        out.push(l);
                        if channels == 2 {
                            out.push(r);
                        }
                    }
                }
            }
            Err(SymError::DecodeError(_)) | Err(SymError::IoError(_)) => {
                errors += 1;
                if errors > 1000 {
                    return Err(err("too many decode errors".into()));
                }
            }
            Err(e) => return Err(err(format!("decode: {e}"))),
        }
    }
    if out.is_empty() || rate == 0 || channels == 0 {
        return Err(err("no audio decoded".into()));
    }
    Ok(Pcm { sample_rate: rate, channels: channels as u16, samples: out })
}
