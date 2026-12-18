//! Renderer-wide output tuning (B2-18 Ganzfeld Drift, also batch 1's bar whites):
//!
//! - **Colour calibration per fixture type.** A show colour is one target for every fixture. A
//!   fixture without a white (or amber) emitter used to drop those channels, so a white cue left
//!   the RGB bars dark; now W and A fold into RGB on such fixtures (white ≈ 5600 K, amber ≈ 590 nm).
//!   An optional per-profile 3×3 matrix (`<data>/lighting/calibration.json`, measured in the room)
//!   corrects each type's RGB primaries so wedges and bars show the *same* colour. Identity by
//!   default: shows that never send W/A to RGB-only fixtures render byte-identically.
//! - **Temporal dithering at low levels.** At 8 bits a slow fade near the bottom moves one DMX step
//!   every few seconds and each step can be visible. Below level 48 the output alternates the two
//!   neighbouring values over a 4-frame ordered pattern (11 Hz at 44 fps), offset per channel, so
//!   the average is the fractional value. On for shows that use smooth-fade primitives (`drift`,
//!   `envelope`, section levels) or when the user turns it on; old shows stay byte-identical.

use serde::{Deserialize, Serialize};

use crate::venue::{ChannelKind, Fixture, Venue};

/// Dithering policy.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DitherMode {
    Off,
    /// Only while a show that asks for smooth fades contributes (the default).
    #[default]
    Auto,
    On,
}

/// One fixture type's correction (from `calibration.json`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct ProfileCal {
    /// Row-major 3×3: output rgb = M · target rgb.
    pub matrix: [[f32; 3]; 3],
    /// What a full white / amber channel becomes on a fixture without that emitter (0..1 rgb).
    pub white: [f32; 3],
    pub amber: [f32; 3],
}

const WHITE_FOLD: [f32; 3] = [1.0, 0.93, 0.89]; // ≈ 5600 K black body
const AMBER_FOLD: [f32; 3] = [1.0, 0.55, 0.0];

impl Default for ProfileCal {
    fn default() -> Self {
        ProfileCal { matrix: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], white: WHITE_FOLD, amber: AMBER_FOLD }
    }
}

impl ProfileCal {
    fn is_identity(&self) -> bool {
        self.matrix == ProfileCal::default().matrix
    }
}

/// `<data>/lighting/calibration.json`: `{"profiles": {"<profile name>": {"matrix": [[…]], …}}}`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct CalibrationFile {
    pub profiles: std::collections::BTreeMap<String, ProfileCal>,
}

impl CalibrationFile {
    pub fn path() -> std::path::PathBuf {
        crate::data_dir().join("calibration.json")
    }
    pub fn load() -> CalibrationFile {
        std::fs::read_to_string(Self::path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }
}

#[derive(Clone, Debug)]
struct FixtureCal {
    fold_w: Option<[f32; 3]>,
    fold_a: Option<[f32; 3]>,
    matrix: Option<[[f32; 3]; 3]>,
}

impl FixtureCal {
    fn of(f: &Fixture, file: &CalibrationFile) -> FixtureCal {
        let rgb = f.has(ChannelKind::Red) && f.has(ChannelKind::Green) && f.has(ChannelKind::Blue);
        let pc = file.profiles.get(&f.profile).cloned().unwrap_or_default();
        FixtureCal {
            fold_w: (rgb && !f.has(ChannelKind::White)).then_some(pc.white),
            fold_a: (rgb && !f.has(ChannelKind::Amber)).then_some(pc.amber),
            matrix: (!pc.is_identity()).then_some(pc.matrix),
        }
    }
}

/// Per-renderer output state: calibration per fixture and the dither frame counter.
#[derive(Clone, Debug, Default)]
pub struct OutputTuning {
    cal: Vec<FixtureCal>,
    frame: u64,
    pub dither: DitherMode,
    /// Set by the renderer each frame: a contributing show asks for smooth fades.
    pub smooth_show: bool,
}

/// 4-frame ordered dither thresholds.
const BAYER4: [f32; 4] = [0.125, 0.625, 0.375, 0.875];
/// Values (0..255) below this are dithered.
const DITHER_BELOW: f32 = 48.0;

impl OutputTuning {
    pub fn new(venue: &Venue) -> OutputTuning {
        Self::with_calibration(venue, &CalibrationFile::load())
    }

    pub fn with_calibration(venue: &Venue, file: &CalibrationFile) -> OutputTuning {
        OutputTuning { cal: venue.fixtures.iter().map(|f| FixtureCal::of(f, file)).collect(), frame: 0, dither: DitherMode::Auto, smooth_show: false }
    }

    /// Call once per rendered frame.
    pub fn next_frame(&mut self) {
        self.frame = self.frame.wrapping_add(1);
    }

    pub fn dithering(&self) -> bool {
        match self.dither {
            DitherMode::Off => false,
            DitherMode::On => true,
            DitherMode::Auto => self.smooth_show,
        }
    }

    /// The colour fixture `fi` should emit for a show colour (W/A folded into RGB where the
    /// fixture lacks them, then the profile's matrix). Identity for everything else.
    pub fn colour(&self, fi: usize, c: [f32; 6]) -> [f32; 6] {
        let Some(cal) = self.cal.get(fi) else { return c };
        let mut o = c;
        if let Some(w) = cal.fold_w {
            if c[3] > 0.0 {
                for k in 0..3 {
                    o[k] += c[3] * w[k];
                }
            }
        }
        if let Some(a) = cal.fold_a {
            if c[4] > 0.0 {
                for k in 0..3 {
                    o[k] += c[4] * a[k];
                }
            }
        }
        if let Some(m) = cal.matrix {
            let v = [o[0], o[1], o[2]];
            for k in 0..3 {
                o[k] = m[k][0] * v[0] + m[k][1] * v[1] + m[k][2] * v[2];
            }
        }
        o
    }

    /// A channel value (0..255 float) → DMX byte, dithered at low levels when on.
    #[inline]
    pub fn byte(&self, fi: usize, ch: usize, v: f32) -> u8 {
        if self.dithering() && v > 0.0 && v < DITHER_BELOW {
            let th = BAYER4[((self.frame as usize).wrapping_add(fi * 3 + ch)) & 3];
            (v.floor() + if v.fract() >= th { 1.0 } else { 0.0 }).clamp(0.0, 255.0) as u8
        } else {
            v.round().clamp(0.0, 255.0) as u8
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dither_averages_to_the_fraction() {
        let mut t = OutputTuning { dither: DitherMode::On, ..Default::default() };
        for v in [3.25f32, 12.5, 12.75, 0.4, 47.0] {
            let mut s = 0.0;
            for _ in 0..400 {
                t.next_frame();
                s += t.byte(0, 1, v) as f32;
            }
            let mean = s / 400.0;
            assert!((mean - v).abs() <= 0.13, "{v} → {mean}");
        }
        // high levels and dither off: plain rounding
        assert_eq!(t.byte(0, 0, 100.4), 100);
        t.dither = DitherMode::Off;
        assert_eq!(t.byte(0, 0, 12.6), 13);
        t.dither = DitherMode::Auto;
        assert_eq!(t.byte(0, 0, 12.6), 13);
    }
}
