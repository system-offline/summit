//! [accents] Accent punctuation: song-specific light cues on the track's **accent markers**
//! (off-beat synth stabs, vocal shouts, orchestral hits, snare-roll final hits, reverse swells,
//! riser peaks, impacts, sub drops, silence gaps, tape stops, glitch stutters, a recurring
//! "signature sound"). Design and evidence: `perform/LIGHTING_ACCENTS.md`.
//!
//! Accents are punctuation inside the track's one motif, not a new idea per hit:
//!
//! - `data`: the accent model and the adapter from the analysis layer's schema (the only file
//!   that knows its field names), plus the sidecar lookup.
//! - `select`: which accents get light. The top recurring group(s) become the track's "stab
//!   light" (one treatment, the same fixtures and colour every time); the strongest one-offs at
//!   structural moments get theirs; density, the flash-rate limit and the photosensitive-safe
//!   limit are applied here, before any cue exists.
//! - `gen`: the grammar (kind → treatment → cues), placed at the accent's exact time on the
//!   track timeline, on overlay tracks above everything else; the report for the timeline lane
//!   and the why line.
//! - `fx`: `Effect::Accent`, the overlay the renderer mixes into the look underneath.
//! - `fixture`: synthetic accent sets (tests, evidence, and a stand-in until the analysis lands).
//!
//! As an Idea it is `accent_punct` ("Accent punctuation"), a foundation (it does not use the
//! dramatic budget: it adds no movement language), picked by Auto when the track has a recurring
//! group or enough strong one-offs.

pub mod data;
pub mod fixture;
pub mod fx;
pub mod gen;
pub mod select;

use serde::{Deserialize, Serialize};

use crate::analysis::Analysis;
use crate::generate::GenParams;
use crate::ideas::compat::Rel;
use crate::ideas::{Fit, Idea};

pub use data::{Accent, AccentSet, Band, GroupInfo, Kind};
pub use fx::{AccentFx, Shape};
pub use gen::{AccentMark, AccentReport, GroupReport};

pub const IDEA_ID: &str = "accent_punct";

/// Flash-rate limits (onsets of instant-attack accents anywhere on the rig).
/// Normal: the 8 Hz cap the generator's strobes and Zoetrope already keep (`min_gap_ms` 125).
pub const MIN_FLASH_GAP_MS: f64 = 125.0;
/// Photosensitive-safe: at most 2.5 flashes a second (the video renderer's safe cap), softened
/// attack, half depth.
pub const SAFE_FLASH_GAP_MS: f64 = 400.0;

/// `GenParams.accents`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct AccentParams {
    /// "auto" (default): Auto (Ideas) decides, manual params need `on`; "on": always, when the
    /// track has accents; "off": never.
    pub mode: String,
    /// Manual mode / set by Auto's pick.
    pub on: bool,
    /// Photosensitive-safe: ≤ 2.5 flashes a second, softened edges, half depth, no stutter gate.
    pub safe: bool,
    /// Cues land this many ms before the accent (0 = on it: beat-locked cues get no lead either;
    /// the renderer follows the deck's latency-compensated position).
    pub lead_ms: f32,
    /// The track's accents, when the caller has them (tests, tools). None = looked up beside the
    /// analysis (`data::load_sidecar`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub set: Option<AccentSet>,
}

impl Default for AccentParams {
    fn default() -> Self {
        AccentParams { mode: "auto".into(), on: false, safe: false, lead_ms: 0.0, set: None }
    }
}

impl AccentParams {
    pub fn active(&self) -> bool {
        self.mode != "off" && (self.on || self.mode == "on")
    }
}

/// The accents for this analysis: the caller's set, else the sidecar. The one place that changes
/// when `Analysis` carries its accents itself.
pub fn resolve(a: &Analysis, p: &GenParams) -> Option<AccentSet> {
    if let Some(s) = &p.accents.set {
        return (!s.is_empty()).then(|| s.clone());
    }
    data::load_sidecar(&a.track_id)
}

/// Top of `generate_with`: put the track's accents into the params (so Ideas can judge the fit
/// and the pass can run). None = nothing to change (off, already there, or no accents).
pub fn prepare(a: &Analysis, p: &GenParams) -> Option<GenParams> {
    let ap = &p.accents;
    if ap.mode == "off" || ap.set.is_some() || !(ap.active() || p.ideas.is_auto()) {
        return None;
    }
    let set = data::load_sidecar(&a.track_id)?;
    let mut q = p.clone();
    q.accents.set = Some(set);
    Some(q)
}

// ------------------------------------------------------------------ the Idea

pub const IDEAS: [Idea; 1] = [Idea { id: IDEA_ID, name: "Accent punctuation", name_ja: "アクセントの句読点", batch: 5, signature: false, intensity: 0.3, opt_in: true, effect: None }];   // off unless asked for (the user: default off); "+" in Ideas adds it

/// Compatibility rows (same shape as `ideas::compat::TABLE`).
pub const TABLE: &[(&str, &str, Rel, &str, &str)] = &[
    (IDEA_ID, "zoetrope", Rel::Conflict, "two flash languages: Zoetrope already freezes the hits, pings on top would be strobe soup", "二つのフラッシュ言語：ゾートロープが既にヒットを止めており、重ねるとストロボ過多になる"),
    (IDEA_ID, "note_lights", Rel::Redundant, "both light single notes on the wedges: the recurring sound is one of those notes", "どちらもウェッジで単音を光らせる：繰り返す音はその一つ"),
    (IDEA_ID, "listening_dark", Rel::Pair, "in the dark, a single ping on the sound is all the room sees", "暗闇の中では、その音に合わせた一点の光だけが見える"),
];

pub fn rel(a: &str, b: &str) -> Option<(Rel, &'static str, &'static str)> {
    TABLE.iter().find(|(x, y, ..)| (*x == a && *y == b) || (*x == b && *y == a)).map(|(_, _, r, en, ja)| (*r, *en, *ja))
}

/// `ideas::set_on` for this id (true = handled).
pub fn set_on(q: &mut GenParams, id: &str) -> bool {
    if id == IDEA_ID {
        q.accents.on = true;
        return true;
    }
    false
}

/// `ideas::clear_blocks`.
pub fn clear(q: &mut GenParams) {
    q.accents.on = false;
}

/// Does the track have accents worth lighting, and where do they start?
pub fn fit(id: &str, a: &Analysis, p: &GenParams) -> Option<Fit> {
    if id != IDEA_ID || p.accents.mode == "off" {
        return None;
    }
    let set = p.accents.set.as_ref()?;
    let plan = select::select(a, p, set, &[]);
    let n = plan.treated.len();
    if n == 0 {
        return None;
    }
    let first_s = plan.treated.iter().map(|t| t.ms).fold(f64::MAX, f64::min) / 1000.0;
    let (score, why, why_ja) = match plan.groups.first() {
        Some(g) => {
            let (en, ja) = g.kind.noun();
            let off = if g.offbeat_share >= 0.6 { ("off-beat ", "裏拍の") } else { ("", "") };
            (
                0.55 + 0.35 * g.score.clamp(0.0, 1.0),
                format!("{}{en} ×{} from {{at}}: one light for that sound every time it returns", off.0, g.treated),
                format!("{}{ja} ×{}（{{at}}から）：その音が戻るたびに同じ光", off.1, g.treated),
            )
        }
        None => {
            if n < 2 {
                return None;
            }
            (0.42 + 0.04 * n.min(6) as f32, format!("{n} strong one-off accents from {{at}}, each marked once"), format!("強い単発アクセント{n}個（{{at}}から）をそれぞれ一度だけ示す"))
        }
    };
    (score >= 0.45).then(|| Fit { score: score.clamp(0.0, 1.0), at: first_s, why, why_ja })
}
