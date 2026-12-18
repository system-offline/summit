//! Glue to `summit_core` (feature `core`): conversions between this crate's grid and the
//! database's `Beatgrid`, and the analyzers to register on the core's job queue.
//!
//! ```ignore
//! summit_analysis::core_adapter::register_all(&queue);   // beatgrid (+ structure), key, loudness, waveform
//! ```

use std::sync::Arc;

use summit_core::jobs::{Analyzer, Context, Input, Output, SegmentOut, WaveformOut};
use summit_core::library::{Beatgrid as CoreGrid, KeyResult, TempoMarker as CoreMarker, MARKER_USER};

use crate::{AnalysisOptions, BeatGrid, GridSource, PcmView, TempoMarker, ANALYSIS_VERSION};

/// This crate's grid → the database row (source/active are set by `library::put_grid`).
pub fn to_core(g: &BeatGrid) -> CoreGrid {
    let user = g.source == GridSource::User;
    CoreGrid {
        id: 0,
        source: match g.source {
            GridSource::Analyzed => "analyzed",
            GridSource::User => "user",
            GridSource::Imported => "imported",
        }
        .into(),
        imported_from: None,
        analyzer_version: (g.source == GridSource::Analyzed).then_some(ANALYSIS_VERSION as i64),
        is_active: false,
        bpm: g.bpm,
        first_beat_ms: g.first_downbeat * 1000.0,
        beats_per_bar: g.beats_per_bar as i64,
        markers: if g.dynamic {
            g.markers
                .iter()
                .map(|m| CoreMarker {
                    position_ms: m.time * 1000.0,
                    bpm: m.bpm as f32,
                    beat_in_bar: m.beat_in_bar,
                    flags: if user { MARKER_USER } else { 0 },
                })
                .collect()
        } else {
            vec![]
        },
        confidence: Some(g.confidence as f64),
    }
}

/// A database row → this crate's grid (for hand edits: edit, then `to_core` + `put_grid(.., "user", ..)`).
pub fn from_core(c: &CoreGrid, locked: bool) -> BeatGrid {
    let source = match c.source.as_str() {
        "user" => GridSource::User,
        "imported" => GridSource::Imported,
        _ => GridSource::Analyzed,
    };
    let mut g = if c.markers.is_empty() {
        BeatGrid::constant(c.bpm, c.first_beat_ms / 1000.0, 1)
    } else {
        let mut g = BeatGrid::constant(c.bpm, c.first_beat_ms / 1000.0, 1);
        g.markers = c
            .markers
            .iter()
            .map(|m| TempoMarker { time: m.position_ms / 1000.0, bpm: m.bpm as f64, beat_in_bar: m.beat_in_bar })
            .collect();
        g.normalize();
        g.bpm = c.bpm;
        g
    };
    g.beats_per_bar = c.beats_per_bar.clamp(1, 16) as u32;
    g.confidence = c.confidence.unwrap_or(1.0) as f32;
    g.source = source;
    g.locked = locked;
    g
}

/// Run `f` on the input's audio (borrowed when the queue decoded it; decoded here otherwise).
fn with_pcm<T>(input: Input<'_>, f: impl FnOnce(PcmView<'_>) -> T) -> Result<T, String> {
    match input {
        Input::Pcm(p) => Ok(f(PcmView { sample_rate: p.sample_rate, channels: p.channels, samples: &p.samples })),
        Input::Path(path) => {
            let p = crate::decode_file(path, None).map_err(|e| e.to_string())?;
            Ok(f(p.view()))
        }
    }
}

pub struct GridAnalyzer {
    pub opts: AnalysisOptions,
}

impl Analyzer for GridAnalyzer {
    fn kind(&self) -> &str {
        "beatgrid"
    }
    fn version(&self) -> u32 {
        ANALYSIS_VERSION
    }
    fn run(&self, input: Input<'_>, cx: &Context<'_>) -> Result<Output, String> {
        if cx.cancelled() {
            return Err("cancelled".into());
        }
        let opts = AnalysisOptions { kinds: crate::Kinds { grid: true, structure: true, key: false, waveform: false, loudness: false }, ..self.opts.clone() };
        let a = with_pcm(input, |p| crate::analyze_view(p, &opts))?.map_err(|e| e.to_string())?;
        let Some(g) = a.grid else { return Ok(Output::Nothing) };
        let mut out = vec![Output::Beatgrid(to_core(&g))];
        if let Some(s) = a.structure {
            let mut segs = vec![];
            for (i, &t) in s.phrases.iter().enumerate() {
                let end = s.phrases.get(i + 1).copied().unwrap_or(a.duration);
                segs.push(SegmentOut { level: "phrase".into(), start_ms: t * 1000.0, end_ms: end * 1000.0, kind: None, label: None, energy: None, confidence: None });
            }
            let intro = s.intro_end.unwrap_or(0.0);
            let outro = s.outro_start.unwrap_or(a.duration);
            if intro > 0.0 {
                segs.push(SegmentOut { level: "section".into(), start_ms: 0.0, end_ms: intro * 1000.0, kind: Some("intro".into()), label: None, energy: None, confidence: None });
            }
            if outro < a.duration {
                segs.push(SegmentOut { level: "section".into(), start_ms: outro * 1000.0, end_ms: a.duration * 1000.0, kind: Some("outro".into()), label: None, energy: None, confidence: None });
            }
            out.push(Output::Segments(segs));
        }
        Ok(Output::Many(out))
    }
}

pub struct KeyAnalyzer;

impl Analyzer for KeyAnalyzer {
    fn kind(&self) -> &str {
        "key"
    }
    fn version(&self) -> u32 {
        ANALYSIS_VERSION
    }
    fn run(&self, input: Input<'_>, _cx: &Context<'_>) -> Result<Output, String> {
        Ok(match with_pcm(input, crate::analyze_key)? {
            Some(k) => Output::Key(KeyResult {
                source: "analyzed".into(),
                key: k.camelot.clone(),
                confidence: Some(k.confidence as f64),
                alternatives: Some(serde_json::json!({"runner_up": k.runner_up, "name": k.name, "open_key": k.open_key})),
                analyzer_version: Some(ANALYSIS_VERSION as i64),
                is_active: false,
            }),
            None => Output::Nothing,
        })
    }
}

pub struct LoudnessAnalyzer;

impl Analyzer for LoudnessAnalyzer {
    fn kind(&self) -> &str {
        "loudness"
    }
    fn version(&self) -> u32 {
        ANALYSIS_VERSION
    }
    fn run(&self, input: Input<'_>, _cx: &Context<'_>) -> Result<Output, String> {
        let l = with_pcm(input, crate::analyze_loudness)?;
        Ok(Output::Loudness { integrated_lufs: l.integrated_lufs, true_peak_db: Some(l.true_peak_db), lra: Some(l.lra) })
    }
}

pub struct WaveformAnalyzer;

impl Analyzer for WaveformAnalyzer {
    fn kind(&self) -> &str {
        "waveform"
    }
    fn version(&self) -> u32 {
        ANALYSIS_VERSION
    }
    fn run(&self, input: Input<'_>, _cx: &Context<'_>) -> Result<Output, String> {
        let (w, dur) = with_pcm(input, |p| (crate::analyze_waveform(p), p.duration()))?;
        let overview_bps = if dur > 0.0 { crate::waveform::OVERVIEW_BINS as f64 / dur } else { 0.0 };
        Ok(Output::Waveforms(vec![
            WaveformOut { resolution: "detail".into(), format: "rgb3band_u8".into(), bins_per_second: w.bins_per_second as f64, data: w.detail },
            WaveformOut { resolution: "overview".into(), format: "rgb3band_u8".into(), bins_per_second: overview_bps, data: w.overview },
        ]))
    }
}

/// Register all of this crate's analyzers on the core's queue.
pub fn register_all(q: &summit_core::jobs::Queue, opts: AnalysisOptions) {
    q.register(Arc::new(GridAnalyzer { opts }));
    q.register(Arc::new(KeyAnalyzer));
    q.register(Arc::new(LoudnessAnalyzer));
    q.register(Arc::new(WaveformAnalyzer));
}

/// Apply a hand edit to a stored grid: `edit` gets this crate's grid and returns the edited one,
/// which comes back as a `user` row for `library::put_grid(track, "user", …)`.
pub fn edit_core_grid(stored: &CoreGrid, locked: bool, edit: impl FnOnce(&BeatGrid) -> BeatGrid) -> CoreGrid {
    let mut g = edit(&from_core(stored, locked));
    g.source = GridSource::User;
    to_core(&g)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::*;

    #[test]
    fn grid_round_trips_through_the_database_row() {
        let g = BeatGrid { source: GridSource::Analyzed, ..BeatGrid::constant(128.0, 0.31, 3) };
        let c = to_core(&g);
        assert!(c.markers.is_empty());
        assert!((c.first_beat_ms - g.first_downbeat * 1000.0).abs() < 1e-6);
        let back = from_core(&c, false);
        assert!((back.first_downbeat - g.first_downbeat).abs() < 1e-6);
        assert_eq!(back.bpm, 128.0);

        let d = grid_add_marker(&g, 30.0, Some(130.0), true);
        let c = to_core(&d);
        assert_eq!(c.source, "user");
        assert_eq!(c.markers.len(), 2);
        assert!(c.markers.iter().all(|m| m.flags & MARKER_USER != 0));
        let back = from_core(&c, true);
        assert!(back.dynamic && back.locked);
        assert_eq!(back.markers.len(), 2);
        assert!((back.markers[1].bpm - 130.0).abs() < 1e-3);

        let e = edit_core_grid(&to_core(&g), false, |x| grid_shift(x, 0.01));
        assert_eq!(e.source, "user");
        assert!((e.first_beat_ms - (g.first_downbeat + 0.01) * 1000.0).abs() < 1e-6);
    }
}
