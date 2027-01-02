//! The symphonia backend, with Apple-exact gapless trims.

use std::fs::File;
use std::path::Path;

use symphonia::core::codecs::audio::well_known::{CODEC_ID_AAC, CODEC_ID_ALAC, CODEC_ID_FLAC, CODEC_ID_MP3};
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;

use crate::mp4::Mp4Audio;
use crate::{push_frames, Backend, DecodeError, DecodeOptions, Info, Pcm};

/// MP3's synthesis filterbank delay. Apple (and LAME's own decoder) drop it; symphonia only does
/// when a LAME/Xing header says so.
pub const MP3_DECODER_DELAY: u64 = 529;

/// The gapless timeline of a file without decoding it: what [`decode`] will trim (same rules).
pub fn timeline(path: &Path, mp4: Option<&Mp4Audio>) -> Result<Info, DecodeError> {
    let file = File::open(path).map_err(|e| DecodeError::Io(format!("{}: {e}", path.display())))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(&ext.to_ascii_lowercase());
    }
    let format = symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| DecodeError::Unsupported(format!("format: {e}")))?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| DecodeError::Unsupported("no audio track symphonia can read".into()))?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| DecodeError::Unsupported("no audio codec parameters".into()))?
        .clone();
    let rate = params.sample_rate.or(mp4.and_then(|m| m.asc_rate)).unwrap_or(0);
    let smpb = if params.codec == CODEC_ID_MP3 { id3_smpb(path) } else { None };
    let lame = track.delay.is_some() && smpb.is_none();
    let (trim_start, valid_frames) = if let Some(m) = mp4 {
        m.trims(rate)
    } else if params.codec == CODEC_ID_MP3 {
        if lame {
            // symphonia's own trim from the LAME/Xing header: 529 + encoder delay
            (track.delay.unwrap_or(0) as u64, None)
        } else {
            (MP3_DECODER_DELAY + smpb.map(|s| s.0).unwrap_or(0), smpb.map(|s| s.2).filter(|&v| v > 0))
        }
    } else {
        (0, None)
    };
    Ok(Info {
        codec: codec_name(params.codec).into(),
        backend: Backend::Symphonia,
        bits: match params.codec {
            CODEC_ID_MP3 | CODEC_ID_AAC => None,
            _ => params
                .bits_per_sample
                .or(params.bits_per_coded_sample)
                .or(mp4.map(|m| m.bits as u32).filter(|&b| b > 0)),
        },
        source_channels: params.channels.as_ref().map(|c| c.count() as u16).unwrap_or(0),
        trim_start,
        valid_frames,
        sample_rate: rate,
        damaged_frames: 0,
        gapless_basis: basis(mp4, params.codec == CODEC_ID_MP3, lame, smpb.is_some()).into(),
    })
}

fn codec_name(c: symphonia::core::codecs::audio::AudioCodecId) -> &'static str {
    match c {
        CODEC_ID_MP3 => "mp3",
        CODEC_ID_AAC => "aac",
        CODEC_ID_ALAC => "alac",
        CODEC_ID_FLAC => "flac",
        _ => "pcm",
    }
}

/// Where the trim came from, for the "why" view.
fn basis(mp4: Option<&Mp4Audio>, mp3: bool, lame: bool, smpb: bool) -> &'static str {
    match (mp4, mp3) {
        (Some(m), _) if m.edit.is_some_and(|e| e.0 > 0) => "mp4 edit list",
        (Some(m), _) if m.smpb.is_some() => "iTunSMPB",
        (Some(_), _) => "none",
        (None, true) if smpb => "iTunSMPB + 529 decoder delay",
        (None, true) if lame => "LAME/Xing header",
        (None, true) => "529 decoder delay (no header)",
        _ => "none",
    }
}

pub fn decode(path: &Path, opts: &DecodeOptions, mp4: Option<&Mp4Audio>) -> Result<Pcm, DecodeError> {
    let file = File::open(path).map_err(|e| DecodeError::Io(format!("{}: {e}", path.display())))?;
    decode_source(path, Box::new(file), opts, mp4)
}

/// Hard ceiling on decoded track buffer (3 GiB of f32 = 768M samples, ~140 min @ 48 kHz stereo).
const MAX_DECODE_SAMPLES: usize = 768 * 1024 * 1024;
/// Initial pre-allocation ceiling (15 minutes at 48 kHz) so bogus headers never trigger huge reserves.
const MAX_PREALLOC_FRAMES: usize = 48_000 * 60 * 15;

/// Silence as long as a damaged packet: what follows stays where it was, on the beat grid. (Before the first sound there is
/// nothing to keep in place, `frames` is 0: an MP3 cut from a longer one starts like that.)
fn gap(out: &mut Vec<f32>, skip: &mut u64, frames: u64, ch: usize) -> Result<u64, DecodeError> {
    let drop = (*skip).min(frames);
    *skip -= drop;
    let add_frames = frames - drop;
    let add = (add_frames as usize)
        .checked_mul(ch)
        .ok_or_else(|| DecodeError::Decode("audio gap exceeds memory limit".into()))?;
    let new_len = out
        .len()
        .checked_add(add)
        .filter(|&n| n <= MAX_DECODE_SAMPLES)
        .ok_or_else(|| DecodeError::Decode("audio exceeds memory limit".into()))?;
    out.try_reserve(add)
        .map_err(|_| DecodeError::Decode("audio exceeds memory limit".into()))?;
    out.resize(new_len, 0.0);
    Ok(frames)
}

fn decode_source(path: &Path, file: Box<dyn MediaSource>, opts: &DecodeOptions, mp4: Option<&Mp4Audio>) -> Result<Pcm, DecodeError> {
    let mss = MediaSourceStream::new(file, Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(&ext.to_ascii_lowercase());
    }
    let mut format = symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| DecodeError::Unsupported(format!("format: {e}")))?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| DecodeError::Unsupported("no audio track symphonia can read".into()))?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| DecodeError::Unsupported("no audio codec parameters".into()))?
        .clone();
    let est_frames = track.num_frames.unwrap_or(0);
    let est_secs = track.time_base.map(|t| est_frames as f64 * t.numer.get() as f64 / t.denom.get() as f64).unwrap_or(0.0);
    // iTunSMPB (iTunes / Apple encoders) wins over a LAME/Xing header, as in Apple's AudioFile
    let smpb = if params.codec == CODEC_ID_MP3 { id3_smpb(path) } else { None };
    let lame_delay = track.delay.is_some() && smpb.is_none();
    let track_delay = track.delay.unwrap_or(0);
    let mut rate = params.sample_rate.unwrap_or(0);
    let source_channels = params.channels.as_ref().map(|c| c.count() as u16).unwrap_or(0);
    let codec = codec_name(params.codec);
    // when we trim an MP3 ourselves (iTunSMPB / no header), symphonia must not trim too
    let mut dec_opts = AudioDecoderOptions::default();
    dec_opts.gapless = lame_delay || params.codec != CODEC_ID_MP3;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &dec_opts)
        .map_err(|e| DecodeError::Unsupported(format!("codec: {e}")))?;

    // Gapless: what symphonia leaves for us to trim (frames at the start, valid length).
    let trims = |rate: u32| -> (u64, Option<u64>) {
        if let Some(m) = mp4 {
            return m.trims(rate);
        }
        if params.codec == CODEC_ID_MP3 && !lame_delay {
            let start = MP3_DECODER_DELAY + smpb.map(|s| s.0).unwrap_or(0);
            return (start, smpb.map(|s| s.2).filter(|&v| v > 0));
        }
        (0, None)
    };

    let mut out: Vec<f32> = Vec::new();
    let mut out_ch = 0usize;
    let mut buf: Vec<f32> = Vec::new();
    let mut skip = 0u64;
    let mut valid: Option<u64> = None;
    let mut errors = 0usize;
    let mut per_packet = 0u64;
    let mut damaged = 0u64;
    let mut packets = 0usize;
    loop {
        packets += 1;
        if packets % 256 == 0 {
            if opts.cancelled() {
                return Err(DecodeError::Cancelled);
            }
            if est_frames > 0 && out_ch > 0 {
                opts.progress((out.len() / out_ch) as f32 / est_frames as f32);
            }
        }
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) | Err(SymError::ResetRequired) => break,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) if out.is_empty() => return Err(DecodeError::Decode(format!("read: {e}"))),
            Err(SymError::IoError(e)) => return Err(DecodeError::Read(e.to_string())),
            Err(_) => break,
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
                if out_ch == 0 {
                    if !(8_000..=384_000).contains(&rate) {
                        return Err(DecodeError::Decode(format!("invalid sample rate: {rate}")));
                    }
                    out_ch = if opts.stereo { 2 } else { ch.min(2) };
                    let pre_frames = (est_frames as usize).saturating_add(4096).min(MAX_PREALLOC_FRAMES);
                    let pre_samples = pre_frames
                        .checked_mul(out_ch)
                        .ok_or_else(|| DecodeError::Decode("audio header exceeds memory limit".into()))?;
                    out.try_reserve(pre_samples)
                        .map_err(|_| DecodeError::Decode("audio header exceeds memory limit".into()))?;
                    let (s, v) = trims(rate);
                    skip = s;
                    valid = v;
                }
                let n = audio.samples_interleaved();
                if n == 0 {
                    // (A lossless decoder gives nothing for some damaged packets instead of an error. An MP3's empty ones
                    // are its trimmed ends.)
                    if packet.dur.get() > 0 && params.codec != CODEC_ID_MP3 {
                        damaged += gap(&mut out, &mut skip, per_packet, out_ch)?;
                    }
                    continue;
                }
                if n > MAX_DECODE_SAMPLES {
                    return Err(DecodeError::Decode("audio packet exceeds memory limit".into()));
                }
                if n > buf.len() {
                    buf.try_reserve(n - buf.len())
                        .map_err(|_| DecodeError::Decode("audio packet exceeds memory limit".into()))?;
                }
                buf.resize(n, 0.0);
                audio.copy_to_slice_interleaved(&mut buf[..]);
                let frames = (n / ch) as u64;
                per_packet = frames;
                let drop = skip.min(frames);
                skip -= drop;
                let keep_frames = frames - drop;
                let add = (keep_frames as usize)
                    .checked_mul(out_ch)
                    .ok_or_else(|| DecodeError::Decode("audio exceeds memory limit".into()))?;
                if out.len().checked_add(add).is_none_or(|t| t > MAX_DECODE_SAMPLES) {
                    return Err(DecodeError::Decode("audio exceeds memory limit".into()));
                }
                push_frames(&mut out, &buf[drop as usize * ch..frames as usize * ch], ch, out_ch)?;
            }
            Err(SymError::DecodeError(_)) | Err(SymError::IoError(_)) => {
                errors += 1;
                if errors > 1000 {
                    return Err(DecodeError::Decode("too many decode errors".into()));
                }
                damaged += gap(&mut out, &mut skip, per_packet, out_ch)?;
            }
            Err(e) => return Err(DecodeError::Decode(format!("{e}"))),
        }
    }
    if out.is_empty() || rate == 0 || out_ch == 0 {
        return Err(DecodeError::Decode("no audio decoded".into()));
    }
    // The file says how long it is and ends well before that: a copy that was cut off. (An MP3's or WAV's own figure is
    // often only a guess.)
    if mp4.is_some() || params.codec == CODEC_ID_FLAC {
        let missing = est_secs - (out.len() / out_ch) as f64 / rate as f64;
        if missing > 2.0 {
            damaged += (missing * rate as f64) as u64;
        }
    }
    if let Some(v) = valid {
        let keep = v.saturating_mul(out_ch as u64).min(usize::MAX as u64) as usize;
        if keep < out.len() {
            out.truncate(keep);
        }
    } else if params.codec == CODEC_ID_MP3 && !lame_delay {
        // Apple flushes the filterbank's last 529 frames; symphonia can't. Keep the same length
        // (the tail of the last frame, ~12 ms; near-silent at the end of a track).
        out.resize(out.len() + MP3_DECODER_DELAY as usize * out_ch, 0.0);
    }
    opts.progress(1.0);
    let (mut trim_start, valid_frames) = trims(rate);
    if params.codec == CODEC_ID_MP3 && lame_delay {
        trim_start = track_delay as u64; // trimmed by symphonia itself
    }
    let bits = match codec {
        "mp3" | "aac" => None,
        _ => params
            .bits_per_sample
            .or(params.bits_per_coded_sample)
            .or(mp4.map(|m| m.bits as u32).filter(|&b| b > 0)),
    };
    Ok(Pcm {
        samples: out,
        sample_rate: rate,
        channels: out_ch as u16,
        info: Info {
            codec: codec.into(),
            backend: Backend::Symphonia,
            bits,
            source_channels,
            trim_start,
            valid_frames,
            sample_rate: rate,
            damaged_frames: damaged,
            gapless_basis: basis(mp4, params.codec == CODEC_ID_MP3, lame_delay, smpb.is_some()).into(),
        },
    })
}

/// iTunes-encoded MP3s carry their gapless info as an ID3v2 comment `iTunSMPB`.
fn id3_smpb(path: &Path) -> Option<(u64, u64, u64)> {
    use std::io::Read;
    let mut f = File::open(path).ok()?;
    let mut h = [0u8; 10];
    f.read_exact(&mut h).ok()?;
    if &h[..3] != b"ID3" {
        return None;
    }
    let size = ((h[6] as usize & 0x7f) << 21) | ((h[7] as usize & 0x7f) << 14) | ((h[8] as usize & 0x7f) << 7) | (h[9] as usize & 0x7f);
    // the comment frames sit before the cover art in iTunes files; don't read megabytes of art
    let mut tag = vec![0u8; size.min(4 << 20)];
    f.read_exact(&mut tag).ok()?;
    let i = tag.windows(8).position(|w| w == b"iTunSMPB")?;
    // latin-1 or UTF-16: drop NULs and BOMs, then skip to the first space / hex digit
    let text: Vec<u8> = tag[i + 8..(i + 8 + 300).min(tag.len())].iter().copied().filter(|&c| c != 0 && c != 0xff && c != 0xfe).collect();
    let start = text.iter().position(|&c| c == b' ' || c.is_ascii_hexdigit())?;
    crate::mp4::parse_smpb(&text[start..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Error, Read, Result as Io, Seek, SeekFrom};

    fn fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
    }

    /// A drive that stops answering after `good` bytes.
    struct Drive {
        c: Cursor<Vec<u8>>,
        good: u64,
    }
    impl Read for Drive {
        fn read(&mut self, b: &mut [u8]) -> Io<usize> {
            let left = self.good.saturating_sub(self.c.position()) as usize;
            if left == 0 && self.c.position() < self.c.get_ref().len() as u64 {
                return Err(Error::other("input/output error"));
            }
            let n = b.len().min(left);
            self.c.read(&mut b[..n])
        }
    }
    impl Seek for Drive {
        fn seek(&mut self, p: SeekFrom) -> Io<u64> {
            self.c.seek(p)
        }
    }
    impl MediaSource for Drive {
        fn is_seekable(&self) -> bool {
            true
        }
        fn byte_len(&self) -> Option<u64> {
            Some(self.c.get_ref().len() as u64)
        }
    }

    #[test]
    fn a_drive_that_stops_answering_is_an_error_not_a_short_track() {
        let p = fixture("lame.mp3");
        let b = std::fs::read(&p).unwrap();
        let n = b.len() as u64;
        let read = |good: u64| decode_source(&p, Box::new(Drive { c: Cursor::new(b.clone()), good }), &DecodeOptions::default(), None);
        assert!(read(n).is_ok());
        assert!(matches!(read(n * 2 / 3), Err(DecodeError::Read(_))), "{:?}", read(n * 2 / 3).map(|p| p.frames()));
    }

    #[test]
    fn a_damaged_spot_moves_nothing_and_is_reported() {
        let p = fixture("alac16_44k.m4a");
        let good = super::decode(&p, &DecodeOptions::default(), crate::mp4::parse(&p).unwrap().as_ref()).unwrap();
        assert_eq!(good.info.damaged_frames, 0);
        // Spoil bytes inside one packet, in the middle of the audio data.
        let mut b = std::fs::read(&p).unwrap();
        let mdat = b.windows(4).position(|w| w == b"mdat").unwrap();
        let len = u32::from_be_bytes(b[mdat - 4..mdat].try_into().unwrap()) as usize;
        let at = mdat + len / 2;
        b[at..at + 6000].fill(0xFF);
        let bad = decode_source(&p, Box::new(Cursor::new(b)), &DecodeOptions::default(), crate::mp4::parse(&p).unwrap().as_ref()).unwrap();
        assert!(bad.info.damaged_frames > 0);
        assert_eq!(bad.frames(), good.frames(), "nothing after it moves");
        let tail = good.samples.len() - 4096;
        assert_eq!(bad.samples[tail..], good.samples[tail..]);
    }

    #[test]
    fn huge_gap_returns_decode_error_without_oom() {
        let mut out = vec![0.0f32; 16];
        let mut skip = 0u64;
        let res = gap(&mut out, &mut skip, u64::MAX / 2, 2);
        assert!(matches!(res, Err(DecodeError::Decode(_))));
        assert_eq!(out.len(), 16);
    }

    #[test]
    fn huge_wav_header_fails_cleanly_without_oom() {
        // Minimal RIFF/WAVE PCM header claiming 0xFFFF_FFFF data bytes.
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&2u16.to_le_bytes()); // stereo
        wav.extend_from_slice(&48_000u32.to_le_bytes());
        wav.extend_from_slice(&(48_000u32 * 4).to_le_bytes());
        wav.extend_from_slice(&4u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        wav.extend_from_slice(&[0u8; 64]);
        let path = Path::new("/tmp/huge_header_test.wav");
        let res = decode_source(path, Box::new(Cursor::new(wav)), &DecodeOptions { stereo: true, ..Default::default() }, None);
        assert!(res.is_ok() || matches!(res, Err(DecodeError::Decode(_)) | Err(DecodeError::Unsupported(_))));
    }
}
