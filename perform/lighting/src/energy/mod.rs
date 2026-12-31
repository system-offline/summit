//! [energy] Energy levels: the same show at High (the show as generated until now) and at Low
//! (the same show turned down, for earlier in the night). perform/LIGHTING_ENERGY.md.
//!
//! - [`Energy`] is the profile: a handful of numbers that say how far each part of a show is
//!   turned down. [`Energy::HIGH`] is the identity (every factor 1, every switch on), so the
//!   generator with it is the generator as it was; [`Energy::LOW`] is the low-energy variant.
//! - The generator plans once per track (scheme, palette, motif, variations, motion kit: all from
//!   the parameters as given) and *emits* with the profile (`generate.rs`, `motion/gen.rs`), then
//!   [`soften::apply`] tames what the later passes (blocks, pixels, accents) wrote.
//! - [`soften::derive`] makes a Low from any High show without its analysis (user-edited shows,
//!   SoundSwitch imports, autoloops): the fallback, always aligned with the show it came from.
//! - [`store`] keeps the Low beside the High (`shows-low/<id>.json`, stamped with the High's
//!   fingerprint) and resolves the Low of a show in hand; [`live`] is the renderer's side (the
//!   global level, the crossfade between the variants); [`measure`] is the test's ruler.

pub mod boost;
pub mod live;
pub mod measure;
pub mod soften;
pub mod store;

use serde::{Deserialize, Serialize};

use crate::generate::GenParams;

/// Which variant: `GenParams.energy` (never stored for High, so High shows are byte-identical to
/// the ones made before levels existed) and the global level the renderer plays.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EnergyLevel {
    #[default]
    High,
    Low,
}

impl EnergyLevel {
    pub fn is_high(&self) -> bool {
        *self == EnergyLevel::High
    }
    pub fn profile(self) -> Energy {
        match self {
            EnergyLevel::High => Energy::HIGH,
            EnergyLevel::Low => Energy::LOW,
        }
    }
    pub fn id(self) -> &'static str {
        match self {
            EnergyLevel::High => "high",
            EnergyLevel::Low => "low",
        }
    }
    pub fn from_id(s: &str) -> Option<EnergyLevel> {
        match s {
            "high" => Some(EnergyLevel::High),
            "low" => Some(EnergyLevel::Low),
            _ => None,
        }
    }
}

/// What a Low show says about itself (`Show::energy`; absent on High shows).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct EnergyInfo {
    /// "low".
    pub level: String,
    /// Fingerprint of the High show this is the Low of ([`store::fingerprint`]).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub of: String,
    /// true = softened from the High show's cues ([`soften::derive`]); false = generated with
    /// the Low profile from the track's analysis.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub derived: bool,
}

/// The energy profile. Every field is a factor on (or a switch for) one part of a show; `HIGH`
/// leaves everything as it is. The reasoning for each number is in LIGHTING_ENERGY.md.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Energy {
    pub low: bool,
    /// × every section level (the generator's master).
    pub level: f32,
    /// No cue above this.
    pub ceiling: f32,
    /// × the strobe amount (0 = no strobe anywhere: drop hits, build ramps, impacts, stutters).
    pub strobe: f32,
    /// × the level of white punctuation that survives (white flashes read as hits at any level).
    pub white: f32,
    /// × build drama (0 = no Build effect: no accelerating chase, strobe ramp or wash to white;
    /// the motif's own swell carries the build).
    pub build: f32,
    /// The black beat before a drop and the hit on it (false = a breath: the last beat of the
    /// build eases down, the drop blooms up over `bloom` beats).
    pub hits: bool,
    /// Beats the drop takes to bloom up (and the build's last beat to ease down) when `!hits`.
    pub bloom: f64,
    /// Phrase-end fills (the motif doubled on the last bar of a phrase).
    pub fills: bool,
    /// × the share of phrases that get a move across the rig.
    pub motion_share: f32,
    /// × every period (chase steps, pulse periods, a move's cycle): 2 = half speed.
    pub period: f32,
    /// Peak sections play the track's groove / calm move instead of the drop move, never doubled.
    pub calm_peaks: bool,
    /// × the share of the stage a move uses (narrower around the centre).
    pub spread: f32,
    /// + the level under / between a moving light (less contrast = calmer).
    pub floor: f32,
    /// × how deep a pulse dips (1 = as written, 0.5 = half the depth).
    pub depth: f32,
    /// × the pixel patterns' amount and variety.
    pub pixels: f32,
    /// Share of the accent cues kept (the strongest of each kind), and × their peak.
    pub accents_kept: f32,
    pub accent_peak: f32,
    /// × existing fades; hard cuts between colours cross-fade at least `min_fade` of a step.
    pub fade: f64,
    pub min_fade: f32,
}

impl Energy {
    /// The show as generated: the identity.
    pub const HIGH: Energy = Energy {
        low: false,
        level: 1.0,
        ceiling: 1.0,
        strobe: 1.0,
        white: 1.0,
        build: 1.0,
        hits: true,
        bloom: 0.0,
        fills: true,
        motion_share: 1.0,
        period: 1.0,
        calm_peaks: false,
        spread: 1.0,
        floor: 0.0,
        depth: 1.0,
        pixels: 1.0,
        accents_kept: 1.0,
        accent_peak: 1.0,
        fade: 1.0,
        min_fade: 0.0,
    };

    /// Lounge (cocktail-hour / early-night): designed calm architectural show from the same song
    /// analysis, 1+1 colour pair, and section arc (LIGHTING_ENERGY.md › The Low profile).
    pub const LOW: Energy = Energy {
        low: true,
        level: 0.55,
        ceiling: 0.55,
        strobe: 0.0,
        white: 0.35,
        build: 0.0,
        hits: false,
        bloom: 4.0,
        fills: false,
        motion_share: 0.45,
        period: 2.0,
        calm_peaks: true,
        spread: 0.85,
        floor: 0.12,
        depth: 0.45,
        pixels: 0.35,
        accents_kept: 0.25,
        accent_peak: 0.45,
        fade: 2.0,
        min_fade: 0.75,
    };

    /// Peak-only high-energy / industrial / shutter / stepped moves excluded from Lounge so
    /// Lounge draws from calm atmospheric architectural moves (`BoothCore`, `LowFloor`, `Wave`,
    /// `Fill`, `PingPong`, `Mirror`, `CentreOut`, `OutsideIn`, `ColourSweep`, `Comet`, `Answer`).
    pub const LOUNGE_OFF_MOVES: &'static [&'static str] = &[
        "side_columns",
        "upper_wall",
        "split_wall",
        "frame_pulse",
        "diamond",
        "chevron_3",
        "quartet",
        "pair_ladder",
        "pair_drop",
        "cross_x",
        "shutter",
        "diagonal_slash",
        "vertical_jets",
        "matrix_grid",
        "double_tap",
        "stutter_gate",
        "half_time_hammer",
        "odd_even_columns",
        "corner_stab",
        "triad_step",
        "scan_beam",
        "pulse_burst",
        "backbeat_snap",
        "converge_flash",
        "expand_cut",
        "bounce",
        "roll",
        "groove",
    ];

    /// Motion parameters for the director: unchanged at Peak (`HIGH`); at Lounge (`LOW`), filters
    /// out harsh shutter/stutter/industrial moves so the motion kit is built from smooth
    /// architectural looks. Preserves the user's own `motion.off` choices (and falls back to them
    /// untouched if the user already turned off every calm move).
    pub fn motion_params(&self, p: &GenParams) -> GenParams {
        if !self.low {
            return p.clone();
        }
        let mut q = p.clone();
        let mut off = q.motion.off.clone();
        for &id in Self::LOUNGE_OFF_MOVES {
            if !off.iter().any(|x| x == id) {
                off.push(id.to_string());
            }
        }
        let any_left = crate::motion::gen::Move::ALL.iter().any(|m| !off.iter().any(|x| x == m.id()));
        if any_left {
            q.motion.off = off;
        }
        q
    }

    /// The parameters the passes after the plan see (blocks, pixels, accents, scheme finish): the
    /// plan itself (scheme, motif, kit, ideas) was made from the parameters as given, so the
    /// theming is the High show's. Only called for Low.
    pub fn late_params(&self, p: &GenParams) -> GenParams {
        let mut q = p.clone();
        q.intensity = (p.intensity.clamp(0.05, 1.0) * self.level).max(0.05);
        q.strobe = p.strobe * self.strobe;
        q.build_drama = p.build_drama * self.build;
        q.movement = p.movement * self.motion_share;
        q.chase_speed = (p.chase_speed / self.period).max(0.25);
        if !self.hits {
            q.blackout_before_drop = false;
            // the blocks that are hits by nature: zoetrope flashes, freeze frames
            q.blocks.zoetrope.on = false;
            q.blocks.freeze.on = false;
        }
        let (amount, variety) = p.pixels.resolved(&p.style);
        q.pixels.amount = amount * self.pixels;
        q.pixels.variety = variety * self.pixels;
        if self.accent_peak < 1.0 {
            q.accents.safe = true; // ≤ 2.5 flashes a second, softened edges, half depth, no stutter gate
        }
        q
    }
}
