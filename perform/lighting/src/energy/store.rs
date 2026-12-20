//! [energy] Where the Low variant lives and how the Low of a show in hand is found.
//!
//! `shows/<id>.json` stays exactly what it was (the High show: every existing reader, the
//! timeline editor, versions and undo are untouched). The Low sits beside the folder, in
//! `shows-low/<id>.json`, stamped with the fingerprint of the High it was generated with. A Low
//! whose stamp does not match the High in hand (a new variation, an undo, a restored version, an
//! edit, a show made before levels existed) is simply not used: [`low_for`] makes the right one.

use std::path::PathBuf;

use super::{EnergyInfo, EnergyLevel};
use crate::analysis::Analysis;
use crate::generate::{generate_with, GenParams, GENERATOR};
use crate::show::Show;

pub fn low_dir() -> PathBuf {
    crate::data_dir().join("shows-low")
}

pub fn low_path(track_id: &str) -> PathBuf {
    low_dir().join(format!("{}.json", crate::show::sanitize(track_id)))
}

/// FNV-1a of the show's JSON as a reload writes it (a show fresh from the generator and the same
/// show read back from its file have the same fingerprint): which exact High a Low belongs to.
pub fn fingerprint(show: &Show) -> String {
    let json = show.to_json();
    let json = Show::from_json(&json).map(|s| s.to_json()).unwrap_or(json);
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in json.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
    }
    format!("{h:016x}")
}

/// The Low of the same plan: `params` as the High was generated with, emitted with the Low profile.
pub fn generate_low(a: &Analysis, style_or_params: &str) -> Show {
    let (mut p, _) = GenParams::parse(style_or_params);
    p.energy = EnergyLevel::Low;
    generate_with(a, &p)
}

/// Make `low` the Low of `high` (stamp, the High's sync record and creation time) and save it.
pub fn save_low(high: &Show, low: &mut Show) -> Result<PathBuf, String> {
    stamp(high, low);
    let p = low_path(&high.meta.track_id);
    crate::write_atomic(&p, low.to_json().as_bytes())?;
    Ok(p)
}

fn stamp(high: &Show, low: &mut Show) {
    low.sync = high.sync.clone(); // the same audio ↔ show link: both variants warp alike
    low.meta.created = high.meta.created;
    low.meta.title = high.meta.title.clone();
    low.meta.venue = high.meta.venue.clone();
    let info = low.energy.get_or_insert_with(|| EnergyInfo { level: "low".into(), ..Default::default() });
    info.of = fingerprint(high);
}

/// The cue tracks as a reload writes them (a fresh show and the same show from its file agree).
fn cues_json(show: &Show) -> String {
    let once = serde_json::to_string(&show.tracks).unwrap_or_default();
    serde_json::from_str::<Vec<crate::show::GroupTrack>>(&once).ok().and_then(|t| serde_json::to_string(&t).ok()).unwrap_or(once)
}

/// Same timeline: the sections of both shows start and end on the same beats, with the same kinds.
pub fn lines_up(high: &Show, low: &Show) -> bool {
    high.timebase == low.timebase
        && (high.meta.bpm - low.meta.bpm).abs() < 1e-9
        && (high.meta.beat_offset_ms - low.meta.beat_offset_ms).abs() < 1e-6
        && high.sections.len() == low.sections.len()
        && high.sections.iter().zip(&low.sections).all(|(a, b)| a.kind == b.kind && (a.start - b.start).abs() < 1e-6 && (a.end - b.end).abs() < 1e-6)
}

/// How [`low_for`] got its show (the "why" for the UI and the tests).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LowSource {
    /// The show in hand is already a Low.
    Itself,
    /// The stored Low, generated together with this High.
    Stored,
    /// Generated now from the cached analysis and the High's own parameters (and stored): only when
    /// today's generator reproduces the High exactly from them.
    Generated,
    /// Softened from the High's cues (edited / imported / looped shows, or nothing to generate from).
    Derived,
}

/// The Low of `high`. Never fails: at worst the High's own cues, softened. Reads (and may write)
/// files: not for the render thread.
pub fn low_for(high: &Show) -> (Show, LowSource) {
    if high.energy.is_some() {
        return (high.clone(), LowSource::Itself);
    }
    // [colorsets] a themed variant: its own Low (stored with it, else softened from it)
    if high.theme.is_some() {
        let low = crate::colorsets::store::low_of(high);
        let src = if low.theme.is_some() && low.energy.as_ref().is_some_and(|e| !e.derived) { LowSource::Stored } else { LowSource::Derived };
        return (low, src);
    }
    let id = &high.meta.track_id;
    let machine = high.edit.is_none() && high.loop_beats.is_none() && high.meta.generator == GENERATOR && !id.is_empty();
    if machine {
        let fp = fingerprint(high);
        if let Some(low) = std::fs::read_to_string(low_path(id)).ok().and_then(|s| Show::from_json(&s).ok()) {
            if low.energy.as_ref().is_some_and(|e| e.of == fp) && lines_up(high, &low) {
                return (low, LowSource::Stored);
            }
        }
        // a show from before levels existed, another variation, a restored version: its analysis
        // and its own parameters give the Low it would have been generated with
        let params = high.params.as_ref().and_then(|v| serde_json::from_value::<GenParams>(v.clone()).ok());
        if let (Some(mut p), Some(mut a)) = (params, crate::edit::load_analysis(id)) {
            let _ = crate::dropsync::before_generate(&mut a);
            // only when this generator, from that analysis, makes this very High: a show from an
            // older build (or another analysis) has another plan, and its Low is its own cues softened
            p.energy = EnergyLevel::High;
            let again = generate_with(&a, &p);
            let same = lines_up(high, &again) && cues_json(&again) == cues_json(high);
            p.energy = EnergyLevel::Low;
            let mut low = if same { generate_with(&a, &p) } else { Show::new(Default::default()) };
            if same && lines_up(high, &low) && !low.tracks.is_empty() {
                let _ = save_low(high, &mut low);
                return (low, LowSource::Generated);
            }
        }
    }
    let mut low = super::soften::derive(high);
    stamp(high, &mut low);
    if let Some(e) = low.energy.as_mut() {
        e.derived = true;
    }
    (low, LowSource::Derived)
}

/// Remove a track's stored Low (with its show).
pub fn remove_low(track_id: &str) {
    let _ = std::fs::remove_file(low_path(track_id));
}
