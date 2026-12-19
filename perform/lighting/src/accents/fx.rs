//! [accents] `Effect::Accent`: a short overlay on top of the look underneath (the motif keeps
//! playing: the accent mixes into it and ducks around it, it never replaces the cue below).
//!
//! Everything is a pure function of the cue's own progress `x` (0 at the accent's exact time,
//! 1 at the cue's end), the fixture's place in its group and, on pixel bars, the cell's height.
//! For a fixture the result is a pair: `lit` (how much of the accent colour is mixed in) and
//! `duck` (how far the look underneath is pulled down).

use serde::{Deserialize, Serialize};

use crate::show::Look;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    /// Instant attack, short hold, squared decay, on the zone; the rest of the group ducks.
    #[default]
    Ping,
    /// Black: the look underneath is gated off for the whole cue (silence gaps, after an impact).
    Black,
    /// Rises (squared) into the cue's end; on pixel bars the fill climbs. Cuts at the end.
    Swell,
    /// The look underneath runs down to black across the cue (tape stop).
    Fade,
    /// The look underneath gated on/off every `period` beats (glitch stutter).
    Stutter,
    /// Starts full and drains downwards (sub drop): pixel bars empty from the top.
    Fall,
}

/// `{"type":"accent","shape":"ping","lo":0,"hi":0.2,"peak":0.9,…}`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct AccentFx {
    pub shape: Shape,
    /// The lit zone, as mirrored distance from the group's centre (0 = centre … 1 = the ends):
    /// fixtures with `lo ≤ d ≤ hi`. 0..1 = the whole group.
    pub lo: f32,
    pub hi: f32,
    /// Level of the accent colour at its peak (× the cue's intensity).
    pub peak: f32,
    /// Share of the cue held at full before the decay (ping).
    pub hold: f32,
    /// Share of the cue the attack takes (0 = instant; photosensitive-safe softens it).
    pub attack: f32,
    /// How far the rest of the look is pulled down while the accent is up (0..1).
    pub duck: f32,
    /// Pixel bars: the lit band along the bar (0 bottom … 1 top). 0..1 = the whole bar.
    pub y0: f32,
    pub y1: f32,
    /// Stutter gate period, beats.
    pub period: f32,
    /// What it is, for the timeline and the editor (`Kind::id`), and its recurring group (-1 none).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub kind: String,
    #[serde(skip_serializing_if = "neg")]
    pub group: i32,
}

fn neg(x: &i32) -> bool {
    *x < 0
}

impl Default for AccentFx {
    fn default() -> Self {
        AccentFx { shape: Shape::Ping, lo: 0.0, hi: 1.0, peak: 1.0, hold: 0.3, attack: 0.0, duck: 0.0, y0: 0.0, y1: 1.0, period: 0.5, kind: String::new(), group: -1 }
    }
}

/// Mirrored distance of fixture `j` of `n` from the centre of its group, 0..1.
pub fn dist(j: usize, n: usize) -> f32 {
    if n <= 1 {
        return 0.0;
    }
    (((j as f32 + 0.5) / n as f32) - 0.5).abs() * 2.0
}

impl AccentFx {
    pub fn in_zone(&self, j: usize, n: usize) -> bool {
        let d = dist(j, n);
        d >= self.lo - 1e-4 && d <= self.hi + 1e-4
    }

    /// The ping envelope at progress x.
    fn env(&self, x: f32) -> f32 {
        let a = self.attack.clamp(0.0, 0.9);
        let h = (a + self.hold.max(0.0)).min(0.98);
        if x < a {
            x / a.max(1e-6)
        } else if x < h {
            1.0
        } else {
            let r = ((1.0 - x) / (1.0 - h)).clamp(0.0, 1.0);
            r * r
        }
    }

    /// (lit, duck) for fixture `j` of `n` at cue progress `x` (0..1), grid beat `beat`; `y` = the
    /// cell's height on a pixel bar (None = the whole fixture).
    pub fn level(&self, x: f32, beat: f64, j: usize, n: usize, y: Option<f32>) -> (f32, f32) {
        let x = x.clamp(0.0, 1.0);
        let zone = self.in_zone(j, n);
        let in_band = |y: Option<f32>| y.is_none_or(|y| y >= self.y0 - 1e-4 && y <= self.y1 + 1e-4);
        match self.shape {
            Shape::Ping => {
                let e = self.env(x);
                if zone && in_band(y) {
                    (self.peak * e, 0.0)
                } else {
                    (0.0, self.duck * e)
                }
            }
            Shape::Black => (0.0, 1.0),
            Shape::Swell => {
                let e = x * x;
                if !zone {
                    return (0.0, self.duck * e);
                }
                match y {
                    // the fill climbs: cells below the level are lit, the meniscus is brightest
                    Some(y) => {
                        let top = self.y0 + (self.y1 - self.y0) * x;
                        if y <= top {
                            (self.peak * (0.35 + 0.65 * e), 0.0)
                        } else {
                            (0.0, self.duck * e)
                        }
                    }
                    None => (self.peak * e, 0.0),
                }
            }
            Shape::Fade => (0.0, 1.0 - (1.0 - x).powf(1.5)),
            Shape::Stutter => {
                let p = self.period.max(1e-3) as f64;
                let on = (beat / p).rem_euclid(1.0) < 0.5;
                (0.0, if on { 0.0 } else { self.duck.clamp(0.0, 1.0) })
            }
            Shape::Fall => {
                let e = (1.0 - x) * (1.0 - x);
                if !zone {
                    return (0.0, self.duck * e);
                }
                match y {
                    Some(y) => {
                        let top = self.y1 - (self.y1 - self.y0) * x;
                        if y <= top {
                            (self.peak * (0.3 + 0.7 * e), 0.0)
                        } else {
                            (0.0, self.duck * e)
                        }
                    }
                    None => (self.peak * e, 0.0),
                }
            }
        }
    }

    /// Mix the accent into the look underneath: `lit` of the accent colour at `intensity`, the
    /// rest pulled down by `duck`. Emitted light is what is mixed (so a dark under-look takes the
    /// accent's colour whole, and a bright one keeps its own hue in proportion).
    pub fn blend(under: Look, accent: [f32; 6], intensity: f32, lit: f32, duck: f32) -> Look {
        let l = (lit * intensity).clamp(0.0, 1.0);
        let d = (duck * intensity.min(1.0)).clamp(0.0, 1.0);
        let u = under.intensity * (1.0 - d) * (1.0 - l);
        if l <= 0.0 {
            return Look { color: under.color, intensity: u }; // only ducked: the hue underneath, exactly
        }
        let i = u + l;
        if i <= 1e-5 {
            return Look { color: under.color, intensity: 0.0 };
        }
        let mut col = [0.0f32; 6];
        for k in 0..6 {
            col[k] = (under.color[k] * u + accent[k] * l) / i;
        }
        Look { color: col, intensity: i.min(1.0) }
    }
}

/// The fixture-level look of an accent cue over `under` (the renderer's track loop calls this in
/// place of the plain overwrite). `x` = the cue's progress 0..1.
pub fn apply(fx: &AccentFx, cue: &crate::show::Cue, under: Look, x: f32, beat: f64, j: usize, n: usize, y: Option<f32>) -> Look {
    let (lit, duck) = fx.level(x, beat, j, n, y);
    AccentFx::blend(under, cue.color.to_f(), cue.intensity, lit, duck)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ping_is_instant_then_decays_and_ducks_the_rest() {
        let fx = AccentFx { lo: 0.0, hi: 0.2, peak: 0.9, hold: 0.3, duck: 0.5, ..Default::default() };
        // n = 10: fixtures 4 and 5 are the centre pair
        assert_eq!(fx.level(0.0, 0.0, 4, 10, None), (0.9, 0.0));
        assert_eq!(fx.level(0.0, 0.0, 5, 10, None), (0.9, 0.0));
        assert_eq!(fx.level(0.0, 0.0, 0, 10, None), (0.0, 0.5));
        let (l, _) = fx.level(0.65, 0.0, 4, 10, None);
        assert!(l > 0.0 && l < 0.9 * 0.3, "{l}");
        assert!(fx.level(1.0, 0.0, 4, 10, None).0 < 1e-6);
    }

    #[test]
    fn blend_keeps_the_look_underneath_in_proportion() {
        let under = Look { color: [255.0, 0.0, 0.0, 0.0, 0.0, 0.0], intensity: 0.8 };
        let amber = [255.0, 160.0, 0.0, 0.0, 0.0, 0.0];
        let o = AccentFx::blend(under, amber, 1.0, 0.0, 0.0);
        assert_eq!(o, under);
        let o = AccentFx::blend(under, amber, 1.0, 1.0, 0.0);
        assert!((o.intensity - 1.0).abs() < 1e-6 && (o.color[1] - 160.0).abs() < 1e-3);
        let o = AccentFx::blend(under, amber, 1.0, 0.0, 1.0);
        assert_eq!(o.intensity, 0.0);
        let dark = Look::DARK;
        let o = AccentFx::blend(dark, amber, 1.0, 0.5, 0.0);
        assert!((o.intensity - 0.5).abs() < 1e-6 && (o.color[1] - 160.0).abs() < 1e-3);
    }
}
