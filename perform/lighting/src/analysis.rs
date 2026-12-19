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
    // [fuse] the section choice (Settings › Sections): under "auto" / "model" the structure model's frames are
    // fused in when the track's stems are at hand (or, on a thread that may separate, made now: the show
    // generator); any failure leaves the analysis' own sections, with the reason in `a.fused`
    let algo = summit_analysis::sections::segment::algo();
    let view = summit_analysis::PcmView { sample_rate: sr, channels: 2, samples: &pcm };
    let fetched = if algo.fused() { Some(summit_analysis::sections_ml::fetch(algo, Some(Path::new(&req.path)), view)) } else { None };
    progress(0.8);
    let opts = summit_analysis::sections::segment::Options { algo: Some(algo), model: fetched.as_ref().and_then(|f| f.as_ref().ok()), ..Default::default() };
    let mut a = analyse_with(&pcm, 2, sr, req.bpm, offset, false, &opts);
    if let (Some(rep), Some(Err(u))) = (a.fused.as_mut(), &fetched) {
        rep.without_model(u);
    }
    // the section's "why" says who decided it and how sure (the timeline shows it)
    if let Some(rep) = a.fused.as_ref().filter(|r| r.sections.len() == a.sections.len()) {
        for (s, w) in a.sections.iter_mut().zip(&rep.sections) {
            s.reason = format!("{} · decided by {} ({:.0}%)", s.reason, w.method.label(), w.confidence * 100.0);
        }
    }
    drop(pcm);
    if cancelled() {
        return Err("cancelled".into());
    }
    a.track_id = req.track_id.clone();
    a.path = req.path.clone();
    progress(1.0);
    Ok(a)
}

/// Decode a whole file to interleaved stereo f32 at its own rate (read-only), with progress.
/// The engine's decoder (`summit_codec`), so the auto-scripter's beats sit where playback's do.
pub fn decode_file(path: &Path, progress: &dyn Fn(f32), cancel: &AtomicBool) -> Result<(Vec<f32>, u32), String> {
    let opts = summit_codec::DecodeOptions { stereo: true, cancel: Some(cancel), progress: Some(progress), ..Default::default() };
    let pcm = summit_codec::decode(path, &opts).map_err(|e| e.to_string())?;
    Ok((pcm.samples, pcm.sample_rate))
}


#[doc(hidden)]
/// The analysis with v3's own sections (no fusion): the fixed section list the generator's tests are written
/// against (they test what the lights do with a section list, not how the list is made).
pub fn analyse_pcm_v3(pcm: &[f32], sample_rate: u32, bpm: f64, beat_offset: f64) -> Analysis {
    use summit_analysis::sections::segment::{Algo, Options};
    analyse_with(pcm, 2, sample_rate, bpm, beat_offset, false, &Options { algo: Some(Algo::V3), ..Default::default() })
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
