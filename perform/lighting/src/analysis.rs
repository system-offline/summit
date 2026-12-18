//! Per-track lighting analysis.
//!
//! The section analysis itself (grid refinement, bars, novelty, phrases, sections intro / groove /
//! build / drop / breakdown / outro, kicks, onsets, risers, impacts) lives in
//! `summit_analysis::sections`, the one source shared with auto cues; it is re-exported here
//! unchanged, so `perform_lighting::analysis::{Analysis, Segment, analyse_pcm, …}` keep working.
//! This module adds the lighting job's entry point: decode a file (read-only) and analyse it.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

pub use summit_analysis::sections::*;

/// Input for an analysis job (what `pe_light_generate` receives).
#[derive(Clone, Debug, Default)]
pub struct AnalysisRequest {
    pub track_id: String,
    pub path: String,
    /// ≤ 0 / NaN = unknown (estimated from the audio).
    pub bpm: f64,
    /// The engine's / Summit's grid phase, ms (any beat, not necessarily a downbeat).
    pub beat_offset_ms: f64,
    pub duration_ms: f64,
}

/// Decode `req.path` (read-only) and analyse it. `progress(0..1)` is called from this thread;
/// `cancel` is polled during decode and between stages (returns `Err("cancelled")`).
pub fn analyze(req: &AnalysisRequest, progress: &dyn Fn(f32), cancel: &AtomicBool) -> Result<Analysis, String> {
    let cancelled = || cancel.load(Ordering::Relaxed);
    if cancelled() {
        return Err("cancelled".into());
    }
    progress(0.02);
    let (pcm, sr) = decode_file(Path::new(&req.path), &|p| progress(0.02 + 0.6 * p), cancel)?;
    if cancelled() {
        return Err("cancelled".into());
    }
    progress(0.65);
    let offset = if req.beat_offset_ms.is_finite() { req.beat_offset_ms / 1000.0 } else { 0.0 };
    let mut a = analyse_pcm(&pcm, sr, req.bpm, offset);
    drop(pcm);
    if cancelled() {
        return Err("cancelled".into());
    }
    a.track_id = req.track_id.clone();
    a.path = req.path.clone();
    progress(1.0);
    Ok(a)
}

/// Decode a whole file to interleaved stereo f32 at its own rate (read-only), with progress by
/// bytes read. Same symphonia setup as the engine.
pub fn decode_file(path: &Path, progress: &dyn Fn(f32), cancel: &AtomicBool) -> Result<(Vec<f32>, u32), String> {
    use symphonia::core::codecs::audio::AudioDecoderOptions;
    use symphonia::core::errors::Error as SymError;
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::formats::{FormatOptions, TrackType};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;

    let file = std::fs::File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let size = file.metadata().map(|m| m.len()).unwrap_or(0).max(1);
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(&ext.to_ascii_lowercase());
    }
    let mut format = symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| format!("unsupported format: {e}"))?;
    let track = format.default_track(TrackType::Audio).ok_or("no audio track")?;
    let track_id = track.id;
    let params = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or("no audio codec parameters")?.clone();
    let mut rate = params.sample_rate.unwrap_or(0);
    let est_frames = track.num_frames.unwrap_or(0) as usize;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(|e| format!("unsupported codec: {e}"))?;
    let mut out: Vec<f32> = Vec::with_capacity(est_frames * 2 + 4096);
    let mut buf: Vec<f32> = Vec::new();
    let mut errors = 0usize;
    let mut packets = 0usize;
    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(SymError::ResetRequired) => break,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => {
                if out.is_empty() {
                    return Err(format!("read: {e}"));
                }
                break;
            }
        };
        packets += 1;
        if packets % 256 == 0 {
            if cancel.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            if est_frames > 0 {
                progress((out.len() / 2) as f32 / est_frames as f32);
            } else {
                progress(((out.len() * 2) as f32 / size as f32).min(0.99));
            }
        }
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
                let frames = n / ch;
                if ch == 1 {
                    for &s in &buf[..frames] {
                        out.push(s);
                        out.push(s);
                    }
                } else {
                    for f in 0..frames {
                        out.push(buf[f * ch]);
                        out.push(buf[f * ch + 1]);
                    }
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
    progress(1.0);
    Ok((out, rate))
}


#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub(crate) use summit_analysis::sections::synth_track;

    /// The lighting generator sees the shared analysis: the synthetic track's build and drop.
    #[test]
    fn shared_section_analysis() {
        let sr = 44100;
        let (pcm, bpm, offset) = synth_track(sr);
        let a = analyse_pcm(&pcm, sr, bpm, offset + 0.01);
        let period = 60.0 / bpm;
        let kind_at = |bar: f64| a.section_at(offset + (bar * 4.0 + 1.0) * period).map(|s| s.kind);
        assert_eq!(kind_at(48.0), Some(SectionKind::Drop), "{:?}", a.sections);
        assert_eq!(kind_at(36.0), Some(SectionKind::Build), "{:?}", a.sections);
        // the Show format's names are unchanged
        assert_eq!(serde_json::to_string(&SectionKind::Break).unwrap(), "\"break\"");
        assert_eq!(crate::show::SectionKind::Drop, SectionKind::Drop);
    }
}
