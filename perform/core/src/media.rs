//! Reading music files. Everything here opens files read-only: Summit never writes to a watch folder.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use lofty::prelude::*;
use lofty::tag::ItemKey;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use unicode_normalization::UnicodeNormalization;

pub const AUDIO_EXTS: &[&str] = &[
    "mp3", "m4a", "aac", "mp4", "aif", "aiff", "wav", "flac", "alac", "ogg",
];

pub fn is_audio(path: &Path) -> bool {
    let hidden = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.starts_with('.'))
        .unwrap_or(true);
    !hidden
        && path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| AUDIO_EXTS.contains(&e.to_ascii_lowercase().as_str()))
            .unwrap_or(false)
}

/// The matching key for a path: NFC and case-folded (APFS ignores case; Music.app recases folders).
pub fn path_key(path: &str) -> String {
    path.nfc().collect::<String>().to_lowercase()
}

/// sha1 of the 256 KiB around the middle of the file, first 20 hex chars. Identical to the legacy Python
/// scanner's `content_hash`, so imported files keep matching. Insensitive to tag edits that don't change the size.
pub fn content_hash(path: &Path, size: u64) -> std::io::Result<String> {
    let mut f = File::open(path)?;
    let start = (size / 2).saturating_sub(131072);
    f.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::with_capacity(262144);
    f.take(262144).read_to_end(&mut buf)?;
    let d = Sha1::digest(&buf);
    Ok(d.iter().map(|b| format!("{b:02x}")).collect::<String>()[..20].to_string())
}

/// Tags and audio properties as read from a file.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct FileInfo {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album_artist: Option<String>,
    pub album: Option<String>,
    pub remixer: Option<String>,
    pub composer: Option<String>,
    pub genre: Option<String>,
    pub label: Option<String>,
    pub year: Option<i64>,
    pub track_no: Option<i64>,
    pub disc_no: Option<i64>,
    pub grouping: Option<String>,
    pub comment: Option<String>,
    pub bpm: Option<f64>,
    pub key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub isrc: Option<String>,
    pub duration_ms: i64,
    pub sample_rate: Option<u32>,
    pub channels: Option<u8>,
    pub bit_depth: Option<u8>,
    pub bitrate: Option<u32>,
    #[serde(skip)]
    pub picture: Option<(Vec<u8>, String)>,
}

fn clean(s: Option<&str>) -> Option<String> {
    s.map(|v| v.trim().trim_matches('\0').to_string())
        .filter(|v| !v.is_empty())
}

fn year_of(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    (0..b.len().saturating_sub(3)).find_map(|i| {
        let w = &s[i..i + 4];
        let ok = w.bytes().all(|c| c.is_ascii_digit())
            && (i == 0 || !b[i - 1].is_ascii_digit())
            && (i + 4 == b.len() || !b[i + 4].is_ascii_digit());
        w.parse::<i64>()
            .ok()
            .filter(|y| ok && (1900..=2100).contains(y))
    })
}

/// Read tags + properties. `with_picture` also copies the front cover bytes.
pub fn read_file(path: &Path, with_picture: bool) -> Result<FileInfo, String> {
    let tagged = lofty::read_from_path(path).map_err(|e| e.to_string())?;
    let p = tagged.properties();
    let mut info = FileInfo {
        duration_ms: p.duration().as_millis() as i64,
        sample_rate: p.sample_rate(),
        channels: p.channels(),
        bit_depth: p.bit_depth(),
        bitrate: p.audio_bitrate().or(p.overall_bitrate()),
        ..Default::default()
    };
    let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) else {
        return Ok(info);
    };
    info.title = clean(tag.title().as_deref());
    info.artist = clean(tag.artist().as_deref());
    info.album = clean(tag.album().as_deref());
    info.genre = clean(tag.genre().as_deref());
    info.comment = clean(tag.comment().as_deref());
    info.album_artist = clean(tag.get_string(&ItemKey::AlbumArtist));
    info.remixer = clean(tag.get_string(&ItemKey::Remixer));
    info.composer = clean(tag.get_string(&ItemKey::Composer));
    info.label = clean(
        tag.get_string(&ItemKey::Label)
            .or_else(|| tag.get_string(&ItemKey::Publisher)),
    );
    info.grouping = clean(tag.get_string(&ItemKey::ContentGroup));
    info.isrc = clean(tag.get_string(&ItemKey::Isrc));
    info.key = clean(tag.get_string(&ItemKey::InitialKey));
    info.bpm = tag
        .get_string(&ItemKey::Bpm)
        .or_else(|| tag.get_string(&ItemKey::IntegerBpm))
        .and_then(|b| b.trim().parse::<f64>().ok())
        .filter(|b| *b > 0.0);
    info.year = [
        ItemKey::OriginalReleaseDate,
        ItemKey::RecordingDate,
        ItemKey::Year,
        ItemKey::ReleaseDate,
    ]
    .iter()
    .filter_map(|k| tag.get_string(k).and_then(year_of))
    .min();
    info.track_no = tag.track().map(i64::from);
    info.disc_no = tag.disk().map(i64::from);
    if with_picture {
        let pics = tag.pictures();
        let pic = pics
            .iter()
            .find(|p| p.pic_type() == lofty::picture::PictureType::CoverFront)
            .or_else(|| pics.first());
        if let Some(pic) = pic {
            let mime = pic
                .mime_type()
                .map(|m| m.as_str().to_string())
                .unwrap_or_else(|| "image/jpeg".into());
            info.picture = Some((pic.data().to_vec(), mime));
        }
    }
    Ok(info)
}

/// Decoded PCM: interleaved stereo f32 at the file's own rate.
pub struct Pcm {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub channels: u16,
}

impl Pcm {
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1) as usize
    }
    pub fn duration_s(&self) -> f64 {
        self.frames() as f64 / self.sample_rate.max(1) as f64
    }
    /// Mono mix-down (a new buffer).
    pub fn mono(&self) -> Vec<f32> {
        let ch = self.channels.max(1) as usize;
        self.samples
            .chunks_exact(ch)
            .map(|f| f.iter().sum::<f32>() / ch as f32)
            .collect()
    }
}

/// Decode a whole file (same decoder build as the engine: symphonia). Opens the file read-only.
pub fn decode(path: &Path) -> Result<Pcm, String> {
    use symphonia::core::codecs::audio::AudioDecoderOptions;
    use symphonia::core::errors::Error as SymError;
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::formats::{FormatOptions, TrackType};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;

    let file = File::open(path).map_err(|e| format!("open: {e}"))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(&ext.to_ascii_lowercase());
    }
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|e| format!("unsupported format: {e}"))?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or("no audio track")?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or("no audio codec parameters")?
        .clone();
    let mut rate = params.sample_rate.unwrap_or(0);
    let est = track.num_frames.unwrap_or(0) as usize;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(|e| format!("unsupported codec: {e}"))?;
    let mut out: Vec<f32> = Vec::with_capacity(est * 2 + 4096);
    let mut buf: Vec<f32> = Vec::new();
    let mut errors = 0;
    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) | Err(SymError::ResetRequired) => break,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) if out.is_empty() => return Err(format!("read: {e}")),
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
                let n = audio.samples_interleaved();
                if n == 0 {
                    continue;
                }
                buf.resize(n, 0.0);
                audio.copy_to_slice_interleaved(&mut buf[..]);
                for f in buf[..n].chunks_exact(ch) {
                    out.push(f[0]);
                    out.push(if ch > 1 { f[1] } else { f[0] });
                }
            }
            Err(SymError::DecodeError(_)) | Err(SymError::IoError(_)) => {
                errors += 1;
                if errors > 1000 {
                    return Err("too many decode errors".into());
                }
            }
            Err(e) => return Err(format!("decode: {e}")),
        }
    }
    if out.is_empty() || rate == 0 {
        return Err("no audio decoded".into());
    }
    Ok(Pcm {
        samples: out,
        sample_rate: rate,
        channels: 2,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn years() {
        assert_eq!(year_of("2019-05-01"), Some(2019));
        assert_eq!(year_of("12345"), None);
        assert_eq!(year_of("x 1999"), Some(1999));
    }
    #[test]
    fn keys() {
        assert_eq!(
            path_key("/Music/Deadmau5/Ä.mp3"),
            path_key("/music/deadmau5/A\u{308}.mp3")
        );
    }
}
