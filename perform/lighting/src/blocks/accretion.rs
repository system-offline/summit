//! Block 19 Slow Accretion: a set clock that grows the allowed lighting vocabulary over a DJ set.
//! Lives in the render thread (`Live`); armed / disarmed from the app. Disarmed = `LayerMask::ALL`
//! (no gating, no cost).

use serde::{Deserialize, Serialize};

use super::{Layer, LayerMask};

/// One step of the schedule: from `at_min` minutes into the set, `layer` is allowed too.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub layer: Layer,
    pub at_min: f32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct AccretionSettings {
    /// Washes are always allowed; these layers join at their minute marks.
    pub schedule: Vec<Step>,
    /// Start the clock at the first play (instead of when armed).
    pub start_on_play: bool,
}

impl Default for AccretionSettings {
    fn default() -> Self {
        AccretionSettings {
            schedule: vec![
                Step { layer: Layer::Pulse, at_min: 20.0 },
                Step { layer: Layer::Movement, at_min: 40.0 },
                Step { layer: Layer::Strobe, at_min: 70.0 },
                Step { layer: Layer::Colour, at_min: 90.0 },
            ],
            start_on_play: true,
        }
    }
}

/// The set clock.
#[derive(Clone, Debug, Default)]
pub struct SetClock {
    pub armed: bool,
    pub settings: AccretionSettings,
    /// Host time the set started (None = armed, waiting for the first play).
    pub started: Option<f64>,
    /// Minutes added by hand (skip ahead / back).
    pub offset_min: f32,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct AccretionStatus {
    pub armed: bool,
    /// Waiting for the first play.
    pub waiting: bool,
    pub minutes: f32,
    /// Allowed layers now.
    pub layers: Vec<String>,
    /// The next layer and minutes until it joins.
    pub next: Option<String>,
    pub next_in_min: Option<f32>,
    pub settings: AccretionSettings,
}

impl SetClock {
    pub fn arm(&mut self, settings: Option<AccretionSettings>, now: f64, playing: bool) {
        if let Some(s) = settings {
            self.settings = s;
        }
        self.armed = true;
        self.offset_min = 0.0;
        self.started = if self.settings.start_on_play && !playing { None } else { Some(now) };
    }

    pub fn disarm(&mut self) {
        self.armed = false;
        self.started = None;
        self.offset_min = 0.0;
    }

    /// Per frame: start on the first play.
    pub fn tick(&mut self, now: f64, playing: bool) {
        if self.armed && self.started.is_none() && playing {
            self.started = Some(now);
        }
    }

    pub fn minutes(&self, now: f64) -> f32 {
        match self.started {
            Some(t) => ((now - t) / 60.0) as f32 + self.offset_min,
            None => self.offset_min,
        }
    }

    pub fn mask(&self, now: f64) -> LayerMask {
        if !self.armed {
            return LayerMask::ALL;
        }
        let m = self.minutes(now);
        let allowed: Vec<Layer> = self.settings.schedule.iter().filter(|s| m >= s.at_min).map(|s| s.layer).collect();
        LayerMask::from_layers(&allowed)
    }

    pub fn status(&self, now: f64) -> AccretionStatus {
        let m = self.minutes(now);
        let next = self.settings.schedule.iter().filter(|s| s.at_min > m).min_by(|a, b| a.at_min.total_cmp(&b.at_min));
        AccretionStatus {
            armed: self.armed,
            waiting: self.armed && self.started.is_none(),
            minutes: if self.armed { m } else { 0.0 },
            layers: self.mask(now).names().into_iter().map(String::from).collect(),
            next: if self.armed { next.map(|s| s.layer.name().to_string()) } else { None },
            next_in_min: if self.armed { next.map(|s| s.at_min - m) } else { None },
            settings: self.settings.clone(),
        }
    }
}
