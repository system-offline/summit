//! Glue to `summit_core` (feature `core`): conversions between this crate's grid and the
//! database's `Beatgrid`, and the analyzers to register on the core's job queue.
//!
//! ```ignore
//! summit_analysis::core_adapter::register_all(&queue);   // beatgrid (+ structure), key, loudness, waveform
//! ```

use std::sync::Arc;

use summit_core::jobs::{Analyzer, Context, Input, Output, SegmentOut, WaveformOut};
use summit_core::library::Cue as CoreCue;
use summit_core::library::{Beatgrid as CoreGrid, KeyResult, TempoMarker as CoreMarker, MARKER_USER};

use crate::cues::{self, AutoCue, CueKind, CueOptions, ExistingCue};
use crate::{sections, AnalysisOptions, BeatGrid, GridSource, PcmView, TempoMarker, ANALYSIS_VERSION};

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
        // [sync] The beat lab's port fills this for analysed dynamic grids (SCHEMA.md).
        static_grid: None,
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
        // Phrases and sections (with intro/outro) come from the "structure" analyzer, which also places auto cues.
        let _ = a.structure;
        let out = vec![Output::Beatgrid(to_core(&g))];
        Ok(Output::Many(out))
    }
}

pub struct KeyAnalyzer;

impl Analyzer for KeyAnalyzer {
    fn kind(&self) -> &str {
        "key"
    }
    fn version(&self) -> u32 {
        crate::key::KEY_VERSION // [shift-match] 2: + tuning estimate
    }
    fn run(&self, input: Input<'_>, _cx: &Context<'_>) -> Result<Output, String> {
        Ok(match with_pcm(input, crate::analyze_key)? {
            Some(k) => Output::Key(KeyResult {
                source: "analyzed".into(),
                key: k.camelot.clone(),
                confidence: Some(k.confidence as f64),
                alternatives: Some(serde_json::json!({"runner_up": k.runner_up, "name": k.name, "open_key": k.open_key,
                                                      "tuning_cents": k.tuning_cents})),
                analyzer_version: Some(crate::key::KEY_VERSION as i64),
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

/// Sections (the analysis shared with lighting), 8-bar phrases and auto cues, kind "structure". Runs after
/// "beatgrid" (registered after it) and snaps to the grid the user sees: their own grid if they made one,
/// else Summit's analysed grid (imported grids only carry a BPM), else one computed here.
pub struct StructureAnalyzer {
    pub opts: AnalysisOptions,
    pub cues: CueOptions,
}

/// The `segments` rows and the auto cues for a track, from its decoded audio and grid.
pub fn structure_outputs(p: PcmView<'_>, grid: &BeatGrid, existing: &[ExistingCue], opts: &CueOptions) -> (Vec<SegmentOut>, Vec<AutoCue>) {
    let dur = p.duration();
    let a = sections::analyse_channels(p.samples, p.channels.max(1) as usize, p.sample_rate, grid.bpm, grid.first_downbeat);
    let bars = cues::Bars::new(grid, dur, &a);
    let mut segs: Vec<SegmentOut> = vec![];
    let ph = bars.phrases();
    for (i, &b) in ph.iter().enumerate() {
        let end = ph.get(i + 1).map(|&e| bars.time(e)).unwrap_or(dur);
        segs.push(SegmentOut { level: "phrase".into(), start_ms: bars.time(b) * 1000.0, end_ms: end * 1000.0, kind: None, label: None, energy: None, confidence: None });
    }
    for s in &a.sections {
        segs.push(SegmentOut {
            level: "section".into(),
            start_ms: s.start * 1000.0,
            end_ms: s.end * 1000.0,
            kind: Some(s.kind.as_str().into()),
            label: Some(s.reason.clone()),
            energy: Some(s.energy as f64),
            confidence: None,
        });
    }
    let planned = cues::plan(grid, dur, &a, opts);
    // why Drop 1 sits where it is (the editor shows it on the cue and the section): appended to the
    // label of the section it falls in
    for c in planned.iter().filter(|c| !c.why.is_empty()) {
        let t = c.start * 1000.0;
        if let Some(sg) = segs.iter_mut().filter(|s| s.level == "section").find(|s| s.start_ms - 1.0 <= t && t < s.end_ms) {
            let l = sg.label.get_or_insert_with(String::new);
            if !l.is_empty() {
                l.push_str(" · ");
            }
            l.push_str(&c.why);
        }
    }
    (segs, cues::merge(planned, existing))
}

pub fn to_core_cue(c: &AutoCue) -> CoreCue {
    CoreCue {
        id: 0,
        kind: c.kind.as_str().into(),
        slot: c.slot.map(|s| s as i64),
        start_ms: c.start * 1000.0,
        end_ms: c.end.map(|e| e * 1000.0),
        name: Some(c.name.clone()),
        color: Some(c.color.clone()),
        source: "analyzed".into(),
    }
}

pub fn existing_from_core(cues: &[CoreCue]) -> Vec<ExistingCue> {
    cues.iter()
        .filter(|c| c.source != "analyzed")
        .map(|c| ExistingCue {
            kind: match c.kind.as_str() {
                "load" => CueKind::Load,
                "hot" => CueKind::Hot,
                _ => CueKind::Memory,
            },
            slot: c.slot.map(|s| s as u8),
            start: c.start_ms / 1000.0,
            end: c.end_ms.map(|e| e / 1000.0),
        })
        .collect()
}

impl Analyzer for StructureAnalyzer {
    fn kind(&self) -> &str {
        "structure"
    }
    fn version(&self) -> u32 {
        cues::CUES_VERSION
    }
    fn run(&self, input: Input<'_>, cx: &Context<'_>) -> Result<Output, String> {
        if cx.cancelled() {
            return Err("cancelled".into());
        }
        let id = cx.track.id;
        let (stored, locked, existing) = cx
            .db
            .read(|c| {
                let grids = summit_core::library::grids(c, id)?;
                let locked: bool = c.query_row("SELECT grid_locked FROM tracks WHERE id = ?", [id], |r| r.get(0)).unwrap_or(false);
                Ok((grids, locked, summit_core::library::cues(c, id)?))
            })
            .map_err(|e| e.to_string())?;
        let pick = stored
            .iter()
            .find(|g| g.is_active && g.source == "user")
            .or_else(|| stored.iter().find(|g| g.source == "analyzed"));
        let existing = existing_from_core(&existing);
        let opts = self.cues.clone();
        let grid_opts = self.opts.clone();
        let (segs, auto) = with_pcm(input, |p| {
            let grid = match pick {
                Some(g) => Some(from_core(g, locked)),
                None => crate::analyze_grid(p, &grid_opts),
            };
            grid.map(|g| structure_outputs(p, &g, &existing, &opts))
        })?
        .ok_or_else(|| "no beatgrid".to_string())?;
        Ok(Output::Many(vec![Output::Segments(segs), Output::Cues(auto.iter().map(to_core_cue).collect())]))
    }
}

/// Register all of this crate's analyzers on the core's queue.
pub fn register_all(q: &summit_core::jobs::Queue, opts: AnalysisOptions) {
    q.register(Arc::new(GridAnalyzer { opts: opts.clone() }));
    q.register(Arc::new(StructureAnalyzer { opts: opts.clone(), cues: CueOptions::default() }));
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


// ------------------------------------------------------------------ grid editor methods (via `sc_call`)

/// Methods this crate answers for the app's grid editor (`perform_ffi` routes them here): pure
/// computations, nothing is saved — the editor saves with `grid.set` and keeps its own undo stack.
///
/// - `grid.edit {grid, op, …}` → `{grid, beats}`: `op` = `shift {seconds}`, `set_bpm {bpm, anchor_s}`,
///   `halve`, `double`, `set_downbeat {at_s}`, `relabel_downbeat {at_s}`, `add_marker {at_s, bpm?}`,
///   `move_marker {index, at_s}`, `remove_marker {index}`, `set_marker_bpm {index, bpm}`, `make_constant`,
///   `none` (just the beats). `grid` is a database row (`grid.list`); the result is a `user` row.
/// - `grid.tap {taps: [seconds]}` → BPM or null.
/// - `cues.plan_info` → the auto-cue roles, names and colours (for the editor's legend).
pub fn handles(method: &str) -> bool {
    matches!(method, "grid.edit" | "grid.tap" | "cues.plan_info")
}

#[derive(serde::Serialize)]
struct BeatOut {
    t: f64,
    b: u8,
}

pub fn call(method: &str, p: &serde_json::Value) -> Result<serde_json::Value, String> {
    use serde_json::json;
    let f = |k: &str| p.get(k).and_then(|v| v.as_f64());
    match method {
        "grid.edit" => {
            let row: CoreGrid = serde_json::from_value(p.get("grid").cloned().unwrap_or_default()).map_err(|e| format!("grid: {e}"))?;
            let duration = f("duration_s").unwrap_or(600.0);
            let g = from_core(&row, false);
            let op = p.get("op").and_then(|v| v.as_str()).unwrap_or("none");
            let idx = p.get("index").and_then(|v| v.as_u64()).map(|i| i as usize);
            let need = |k: &str| f(k).ok_or_else(|| format!("{op}: missing {k}"));
            let e = match op {
                "none" => g.clone(),
                "shift" => crate::grid_shift(&g, need("seconds")?),
                "set_bpm" => crate::grid_set_bpm(&g, need("bpm")?, f("anchor_s").unwrap_or(g.first_downbeat)),
                "halve" => crate::grid_halve(&g),
                "double" => crate::grid_double(&g),
                "set_downbeat" => crate::grid_set_downbeat(&g, need("at_s")?),
                "relabel_downbeat" => crate::grid_relabel_downbeat(&g, need("at_s")?),
                "add_marker" => crate::grid_add_marker(&g, need("at_s")?, f("bpm"), true),
                "move_marker" => crate::grid_move_marker(&g, idx.ok_or("move_marker: index")?, need("at_s")?),
                "remove_marker" => crate::grid_remove_marker(&g, idx.ok_or("remove_marker: index")?),
                "set_marker_bpm" => crate::grid_set_marker_bpm(&g, idx.ok_or("set_marker_bpm: index")?, need("bpm")?),
                "make_constant" => crate::grid_make_constant(&g),
                other => return Err(format!("grid.edit: unknown op {other}")),
            };
            let out = if op == "none" { row.clone() } else { to_core(&BeatGrid { source: GridSource::User, ..e.clone() }) };
            let beats: Vec<BeatOut> = e.beats(duration).iter().map(|b| BeatOut { t: b.time, b: b.in_bar }).collect();
            let markers: Vec<serde_json::Value> = e.markers.iter().map(|m| json!({"t": m.time, "bpm": m.bpm, "beat_in_bar": m.beat_in_bar})).collect();
            Ok(json!({"grid": out, "beats": beats, "markers": markers, "bpm": e.bpm, "first_downbeat_s": e.first_downbeat}))
        }
        "grid.tap" => {
            let taps: Vec<f64> = serde_json::from_value(p.get("taps").cloned().unwrap_or_default()).map_err(|e| format!("taps: {e}"))?;
            Ok(json!(crate::tap_tempo(&taps)))
        }
        "cues.plan_info" => Ok(json!([
            {"role": "mix_in", "slot": 0, "name": "Mix in", "color": cues::GREEN},
            {"role": "phrase", "slot": 1, "name": "Lead-in", "color": cues::PURPLE},
            {"role": "build", "slot": 2, "name": "Build", "color": cues::YELLOW},
            {"role": "drop1", "slot": 3, "name": "Drop 1", "color": cues::RED},
            {"role": "mix_out", "slot": 4, "name": "Mix out", "color": cues::ORANGE},
            {"role": "break", "slot": 5, "name": "Break", "color": cues::BLUE},
            {"role": "drop2", "slot": 6, "name": "Drop 2", "color": cues::RED},
        ])),
        other => Err(format!("unknown method {other}")),
    }
}

/// `call` with JSON text in / out: `{"ok": …}` or `{"error": "…"}` (the `sc_call` envelope).
pub fn call_json(method: &str, params: &str) -> String {
    let p: serde_json::Value = if params.trim().is_empty() { serde_json::json!({}) } else {
        match serde_json::from_str(params) {
            Ok(v) => v,
            Err(e) => return serde_json::json!({"error": format!("params: {e}")}).to_string(),
        }
    };
    match call(method, &p) {
        Ok(v) => serde_json::json!({"ok": v}).to_string(),
        Err(e) => serde_json::json!({"error": e}).to_string(),
    }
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
