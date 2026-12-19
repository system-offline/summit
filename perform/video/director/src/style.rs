//! Style presets: the same show filmed two ways, both from in front of the rig.

use crate::shots::ShotKind;

/// Preset ids for the options sheet, with their display names. The first is the default.
pub const STYLES: &[(&str, &str)] = &[("showcase", "Showcase"), ("minimal", "Minimal")];

#[derive(Clone, Debug)]
pub struct Style {
    pub id: &'static str,
    /// Shot length multiplier (2 = shots twice as long).
    pub pace: f64,
    /// Camera travel multiplier.
    pub motion: f64,
    /// Shortest shot the tiling aims for, seconds.
    pub min_shot: f64,
    /// Longest hold at energy 0 and at energy 1, seconds.
    pub hold_low: f64,
    pub hold_high: f64,
    /// Longest the push-in through a build may run, seconds.
    pub push_max: f64,
    /// Dissolves between all shots except into a drop (else only in quiet parts).
    pub dissolves: bool,
    /// Renderer look: haze, exposure (stops), wet floor.
    pub look: [f64; 3],
}

impl Style {
    /// Unknown ids give the default (Showcase).
    pub fn preset(id: &str) -> Style {
        match id {
            "minimal" | "architectural" => Style { id: "minimal", pace: 2.0, motion: 0.45, min_shot: 10.0, hold_low: 48.0, hold_high: 22.0, push_max: 32.0, dissolves: true, look: [0.7, 0.0, 0.85] },
            _ => Style { id: "showcase", pace: 1.0, motion: 1.0, min_shot: 6.0, hold_low: 28.0, hold_high: 13.0, push_max: 22.0, dissolves: false, look: [1.0, 0.0, 0.6] },
        }
    }

    /// Longest a shot may hold at this energy, seconds.
    pub fn max_hold(&self, energy: f64) -> f64 {
        self.hold_low + (self.hold_high - self.hold_low) * energy.clamp(0.0, 1.0)
    }

    /// This style's taste for a shot (multiplies the grammar's weight).
    pub fn taste(&self, k: ShotKind) -> f64 {
        use ShotKind::*;
        match self.id {
            // the tripod look: locked-off wides, pull-backs and cranes; little sideways travel
            "minimal" => match k {
                WideHold | PullBack | CraneDown | CraneUp => 1.6,
                Truck => 0.5,
                _ => 1.0,
            },
            _ => 1.0,
        }
    }
}
