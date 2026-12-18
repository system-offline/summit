//! Style presets: how the same song is filmed for four different pitches.

use crate::shots::ShotKind;

/// Preset ids for the options sheet, with their display names.
pub const STYLES: &[(&str, &str)] = &[("festival", "Festival"), ("club", "Intimate club"), ("architectural", "Architectural / minimal"), ("hype", "Hype reel")];

#[derive(Clone, Debug)]
pub struct Style {
    pub id: &'static str,
    /// Shot length multiplier (below 1 cuts faster).
    pub pace: f64,
    /// Camera travel multiplier.
    pub motion: f64,
    /// Handheld shake multiplier (0 = locked off).
    pub shake: f64,
    /// How strongly moves surge on each beat, 0..0.5.
    pub beat_pulse: f64,
    /// Longest hold at energy 0 and at energy 1, seconds.
    pub hold_low: f64,
    pub hold_high: f64,
    /// White flash on drop downbeats.
    pub flash: bool,
    /// The hang: the show slows over the last beat before a drop and snaps back on the downbeat.
    pub hang: bool,
    /// One-beat cuts at the top of a build (else half-bar cuts are the fastest).
    pub beat_cuts: bool,
    /// Builds accelerate (else one long push-in).
    pub accelerate: bool,
    /// Dissolves between long shots everywhere (else only into calm sections).
    pub dissolves: bool,
    /// Whip into choruses and across highlight splices.
    pub whips: bool,
    /// Renderer look: haze, exposure (stops), crowd, wet floor.
    pub look: [f64; 4],
}

impl Style {
    pub fn preset(id: &str) -> Style {
        match id {
            "club" | "intimate" | "intimate_club" => Style { id: "club", pace: 1.15, motion: 0.7, shake: 1.3, beat_pulse: 0.25, hold_low: 16.0, hold_high: 6.0, flash: false, hang: false, beat_cuts: false, accelerate: true, dissolves: false, whips: false, look: [1.3, -0.2, 1.0, 0.5] },
            "architectural" | "minimal" => Style { id: "architectural", pace: 2.0, motion: 0.35, shake: 0.0, beat_pulse: 0.0, hold_low: 24.0, hold_high: 12.0, flash: false, hang: false, beat_cuts: false, accelerate: false, dissolves: true, whips: false, look: [0.6, 0.0, 0.0, 0.85] },
            "hype" | "hype_reel" => Style { id: "hype", pace: 0.6, motion: 1.4, shake: 1.0, beat_pulse: 0.45, hold_low: 8.0, hold_high: 3.0, flash: true, hang: true, beat_cuts: true, accelerate: true, dissolves: false, whips: true, look: [1.2, 0.1, 1.0, 0.6] },
            _ => Style { id: "festival", pace: 1.0, motion: 1.0, shake: 0.7, beat_pulse: 0.3, hold_low: 16.0, hold_high: 5.0, flash: true, hang: true, beat_cuts: false, accelerate: true, dissolves: false, whips: true, look: [1.0, 0.0, 1.0, 0.6] },
        }
    }

    /// Longest a shot may hold at this energy, seconds.
    pub fn max_hold(&self, energy: f64) -> f64 {
        self.hold_low + (self.hold_high - self.hold_low) * energy.clamp(0.0, 1.0)
    }

    /// This style's taste for a shot (multiplies the grammar's weight; 0 = never).
    pub fn taste(&self, k: ShotKind) -> f64 {
        use ShotKind::*;
        match self.id {
            "club" => match k {
                CrowdPov | Silhouette | LowBeam | MacroLens | RackFocus => 1.6,
                DroneFlyover => 0.3,
                TopDown | CraneRise => 0.6,
                _ => 1.0,
            },
            "architectural" => match k {
                WideEstablishing | TopDown | SideProfile | RackFocus | CraneRise => 1.8,
                CrowdPov | DutchDrop => 0.0,
                BeamRide | MacroLens => 0.7,
                _ => 1.0,
            },
            "hype" => match k {
                DutchDrop | LowBeam | CrowdPov | BeamRide | OrbitArc => 1.6,
                WideEstablishing | RackFocus => 0.6,
                _ => 1.0,
            },
            _ => match k {
                DroneFlyover | CraneRise | TopDown | OrbitArc => 1.5,
                _ => 1.0,
            },
        }
    }
}
