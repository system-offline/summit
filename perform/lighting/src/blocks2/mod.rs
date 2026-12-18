//! Lighting building blocks, batch 2 (perform/LIGHTING_BLOCKS_2.md, blocks 11–20 of that list,
//! called B2-11 … B2-20 here to keep them apart from batch 1's `blocks/`):
//!
//! | # | block | primitive(s) |
//! |---|---|---|
//! | B2-11 | Leitmotif | analysis `motif` per section; show `marks[].motif` (generator policy) |
//! | B2-12 | Emotional Temperature | analysis `mode` / `tension`; `GenParams.emotion` (palette policy) |
//! | B2-13 | Listening Dark | analysis `lead_alone`; black / ember cue on `all` + a gentle return |
//! | B2-14 | Pianissimo Drop | show `marks[].level`: a section intensity scale applied after layering |
//! | B2-15 | Timbre Light | analysis timbre curves; effect `envelope` (a mask: intensity / grain / temperature) |
//! | B2-16 | Physics Body | effect `path`: physics baked at generation time driving batch 1's `wave` centre |
//! | B2-17 | Data Scroll | effect `scroll`: onsets as bits through a shift register (≤ 8 Hz guard) |
//! | B2-18 | Ganzfeld Drift | effect `drift` (OKLab colour fade) + renderer dithering + colour calibration |
//! | B2-19 | Simultaneous Contrast | generator recipe (fixed bars, complementary surround); opt-in |
//! | B2-20 | Afterimage | generator recipe (saturated hold → neutral release); opt-in |
//!
//! Everything evaluates as a pure function of time (seek / loop safe, no allocation per frame).
//! Shows without these fields render exactly as before (`tests/blocks2.rs` › parity).

pub mod gen;
pub mod output;
pub mod perception;

use serde::{Deserialize, Serialize};

use crate::blocks::{kelvin_look, Caps, WaveParams};
use crate::show::{Color, Cue, Look, Show};
pub use summit_analysis::dramaturgy::b64;

// ------------------------------------------------------------------ section marks (B2-11, B2-14)

fn one() -> f32 {
    1.0
}
fn is_one(x: &f32) -> bool {
    *x == 1.0
}

/// Per-section dramaturgy, keyed by time (show timebase) so the timeline editor's section edits
/// don't need to know about it: the motif a section belongs to (Leitmotif) and its level
/// (Pianissimo Drop: an intensity scale applied after all tracks are layered).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SectionMark {
    pub start: f64,
    pub end: f64,
    /// Motif number (0 = A …) and how many times it has been heard (1 = first).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motif: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occurrence: Option<u8>,
    /// Intensity scale for everything in [start, end) (1 = as generated).
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub level: f32,
}

impl SectionMark {
    /// "A", "B2" … for the UI.
    pub fn motif_label(&self) -> Option<String> {
        self.motif.map(|m| {
            let l = summit_analysis::dramaturgy::motif_letter(m);
            match self.occurrence {
                Some(o) if o > 1 => format!("{l}·{o}"),
                _ => l,
            }
        })
    }
}

/// Render-time extras of a show (built once when a show is prepared).
#[derive(Clone, Debug, Default)]
pub struct ShowExtras {
    /// (start ms, end ms, level) for marks with level ≠ 1.
    pub levels: Vec<(f64, f64, f32)>,
    /// Uses batch-2 smooth-fade primitives: the renderer dithers low levels for it.
    pub smooth: bool,
}

impl ShowExtras {
    pub fn of(show: &Show) -> ShowExtras {
        let mut levels: Vec<(f64, f64, f32)> =
            show.marks.iter().filter(|m| m.level != 1.0 && m.end > m.start).map(|m| (show.to_ms(m.start), show.to_ms(m.end), m.level.clamp(0.0, 1.0))).collect();
        levels.sort_by(|a, b| a.0.total_cmp(&b.0));
        let smooth = !levels.is_empty()
            || show.tracks.iter().any(|t| t.cues.iter().any(|c| matches!(c.effect, Some(crate::show::Effect::Drift(_)) | Some(crate::show::Effect::Envelope(_)))));
        ShowExtras { levels, smooth }
    }

    /// Section level at track time `t_ms` (1 outside marks).
    pub fn level_at(&self, t_ms: f64) -> f32 {
        if self.levels.is_empty() {
            return 1.0;
        }
        let i = self.levels.partition_point(|l| l.0 <= t_ms);
        if i > 0 && t_ms < self.levels[i - 1].1 {
            self.levels[i - 1].2
        } else {
            1.0
        }
    }

    /// Scale evaluated looks by the section level (no-op for shows without levels).
    pub fn apply(&self, t_ms: f64, out: &mut [Look]) {
        let l = self.level_at(t_ms);
        if l != 1.0 {
            for x in out.iter_mut() {
                x.intensity *= l;
            }
        }
    }
}

// ------------------------------------------------------------------ helpers

/// Deterministic hash → 0..1 (same mixer as show.rs).
pub(crate) fn hash01(a: u64, b: u64) -> f32 {
    let mut x = a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

/// Linear interpolation into a byte curve sampled every `rate` beats from `origin`, 0..1.
fn curve_at(v: &[u8], origin: f64, rate: f32, gb: f64) -> Option<f32> {
    if v.is_empty() || rate <= 0.0 {
        return None;
    }
    let x = (gb - origin) / rate as f64;
    if x < 0.0 || x > (v.len() - 1) as f64 {
        return None;
    }
    let i = x.floor() as usize;
    let f = (x - i as f64) as f32;
    let a = v[i] as f32;
    let b = v[(i + 1).min(v.len() - 1)] as f32;
    Some((a + (b - a) * f) / 255.0)
}

// ------------------------------------------------------------------ B2-17 scroll

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ScrollDirection {
    #[default]
    Forward,
    Backward,
    CentreOut,
}

/// Data Scroll: the group as a shift register. Bit k (LSB-first in `bits`) belongs to step k
/// counted from grid beat `origin`; at step s, the fixture at register position p shows bit
/// s − p, decaying by `decay` across the step. JSON bits are base64.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct ScrollParams {
    pub step_beats: f32,
    pub origin: f64,
    #[serde(with = "b64::serde_bytes")]
    pub bits: Vec<u8>,
    pub direction: ScrollDirection,
    pub decay: f32,
    pub floor: f32,
}

impl Default for ScrollParams {
    fn default() -> Self {
        ScrollParams { step_beats: 0.25, origin: 0.0, bits: vec![], direction: ScrollDirection::Forward, decay: 0.5, floor: 0.0 }
    }
}

impl ScrollParams {
    pub fn bit(&self, k: i64) -> bool {
        if k < 0 {
            return false;
        }
        let (byte, b) = ((k / 8) as usize, (k % 8) as u32);
        self.bits.get(byte).is_some_and(|x| x >> b & 1 == 1)
    }

    pub fn set_bits(steps: &[bool]) -> Vec<u8> {
        let mut v = vec![0u8; steps.len().div_ceil(8)];
        for (k, &on) in steps.iter().enumerate() {
            if on {
                v[k / 8] |= 1 << (k % 8);
            }
        }
        v
    }
}

/// Register position of fixture `idx` of `n`.
fn scroll_pos(d: ScrollDirection, idx: usize, n: usize) -> i64 {
    match d {
        ScrollDirection::Forward => idx as i64,
        ScrollDirection::Backward => (n.saturating_sub(1) - idx.min(n.saturating_sub(1))) as i64,
        // distance from the centre, both halves mirrored
        ScrollDirection::CentreOut => ((2 * idx as i64 - (n as i64 - 1)).abs()) / 2,
    }
}

/// Intensity factor for fixture `idx` at grid beat `gb`.
pub fn scroll_level(p: &ScrollParams, gb: f64, idx: usize, n: usize) -> f32 {
    if p.step_beats <= 0.0 {
        return p.floor;
    }
    let x = (gb - p.origin) / p.step_beats as f64;
    let s = x.floor();
    let frac = (x - s) as f32;
    if p.bit(s as i64 - scroll_pos(p.direction, idx, n)) {
        (1.0 - p.decay.clamp(0.0, 1.0) * frac).max(p.floor)
    } else {
        p.floor
    }
}

/// Max on/off changes per second a fixture can make (the ≤ 8 Hz rule: one toggle per step).
pub fn scroll_toggle_hz(step_beats: f32, bpm: f64) -> f64 {
    if step_beats <= 0.0 {
        return 0.0;
    }
    bpm / 60.0 / step_beats as f64
}

// ------------------------------------------------------------------ B2-16 path

/// Physics Body: keyframed positions (0..255 → 0..1, every `rate_beats` from grid beat `origin`)
/// drive the centre of a batch-1 `wave` band (period ignored). Positions are simulated at
/// generation time (`gen::simulate_body`), so evaluation stays a pure function of time.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct PathParams {
    pub rate_beats: f32,
    pub origin: f64,
    #[serde(with = "b64::serde_bytes")]
    pub x: Vec<u8>,
    /// Shape of the body (width, softness, floor); `period_beats` / `centre` are ignored.
    pub wave: WaveParams,
}

impl Default for PathParams {
    fn default() -> Self {
        PathParams { rate_beats: 0.0625, origin: 0.0, x: vec![], wave: WaveParams { period_beats: 0.0, width: 0.22, softness: 0.9, floor: 0.0, ..WaveParams::default() } }
    }
}

pub fn path_centre(p: &PathParams, gb: f64) -> f32 {
    match curve_at(&p.x, p.origin, p.rate_beats, gb) {
        Some(x) => x,
        None => {
            // before the first / after the last key: hold the ends
            if p.x.is_empty() {
                0.5
            } else if gb < p.origin {
                p.x[0] as f32 / 255.0
            } else {
                p.x[p.x.len() - 1] as f32 / 255.0
            }
        }
    }
}

pub fn path_level(p: &PathParams, gb: f64, idx: usize, n: usize) -> f32 {
    let w = WaveParams { period_beats: 0.0, centre: path_centre(p, gb), ..p.wave.clone() };
    crate::blocks::wave_level(&w, gb, idx, n)
}

// ------------------------------------------------------------------ B2-15 envelope (mask)

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EnvTarget {
    /// Scales the intensity underneath.
    #[default]
    Intensity,
    /// Per-fixture pseudo-random flicker of this depth (≤ 8 Hz per fixture).
    Grain,
    /// Colour temperature in kelvin (warm … icy), mixed over the colour underneath.
    Temperature,
}

/// One sampled control curve: value v (0..1) → `range[0] + (range[1] − range[0]) · v`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Envelope {
    pub target: EnvTarget,
    #[serde(with = "b64::serde_bytes")]
    pub values: Vec<u8>,
    pub range: [f32; 2],
    /// Temperature: how much of the kelvin colour replaces the colour underneath (0..1).
    pub mix: f32,
}

impl Default for Envelope {
    fn default() -> Self {
        Envelope { target: EnvTarget::Intensity, values: vec![], range: [0.0, 1.0], mix: 0.6 }
    }
}

/// Timbre Light: sampled control curves (every `rate_beats` from grid beat `origin`) applied as a
/// mask to the look underneath: the light takes on the sound's surface.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct EnvelopeParams {
    pub rate_beats: f32,
    pub origin: f64,
    pub envelopes: Vec<Envelope>,
}

impl Default for EnvelopeParams {
    fn default() -> Self {
        EnvelopeParams { rate_beats: 0.0625, origin: 0.0, envelopes: vec![] }
    }
}

/// Grain changes per second per fixture (the ≤ 8 Hz rule).
pub const GRAIN_HZ: f64 = 8.0;

/// Apply an `envelope` mask to `under` (fixture `idx`, track time `t_ms`, grid beat `gb`). `depth`
/// is the cue's own envelope / intensity (fades the texture in and out).
pub fn envelope_mask(p: &EnvelopeParams, under: Look, depth: f32, t_ms: f64, gb: f64, idx: usize, caps: Caps) -> Look {
    if under.intensity <= 0.0 || depth <= 0.0 {
        return under;
    }
    let mut out = under;
    let depth = depth.clamp(0.0, 1.0);
    for e in &p.envelopes {
        let Some(v) = curve_at(&e.values, p.origin, p.rate_beats, gb) else { continue };
        let m = e.range[0] + (e.range[1] - e.range[0]) * v;
        match e.target {
            EnvTarget::Intensity => out.intensity *= 1.0 - depth + depth * m.clamp(0.0, 1.0),
            EnvTarget::Grain => {
                // each fixture re-rolls GRAIN_HZ times a second, phase-shifted per fixture so the
                // group fizzes while no single fixture flickers faster than the strobe rule
                let ph = hash01(idx as u64, 0x6A11) as f64;
                let bucket = (t_ms / 1000.0 * GRAIN_HZ + ph).floor() as i64;
                let h = hash01(bucket as u64, idx as u64 + 0x51);
                out.intensity *= 1.0 - depth * m.clamp(0.0, 1.0) * h;
            }
            EnvTarget::Temperature => {
                let k = kelvin_look(m, caps);
                let w = (e.mix * depth).clamp(0.0, 1.0);
                for c in 0..6 {
                    out.color[c] += (k[c] - out.color[c]) * w;
                }
            }
        }
    }
    out
}

// ------------------------------------------------------------------ B2-18 drift (OKLab)

/// Ganzfeld Drift: the cue's `color` → `color_to` fade interpolated in OKLab, so equal time steps
/// are equal perceived steps (linear RGB fades lurch through muddy midpoints).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct DriftParams {
    /// "oklab" (default) or "rgb".
    pub space: String,
}

/// DMX levels (treated as linear light, 0..255) → OKLab.
pub fn oklab(rgb: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = [rgb[0] / 255.0, rgb[1] / 255.0, rgb[2] / 255.0];
    let l = 0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b;
    let m = 0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b;
    let s = 0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b;
    let (l, m, s) = (l.max(0.0).cbrt(), m.max(0.0).cbrt(), s.max(0.0).cbrt());
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// OKLab → linear 0..255 (clamped).
pub fn oklab_to_rgb(lab: [f32; 3]) -> [f32; 3] {
    let [ll, a, b] = lab;
    let l = ll + 0.396_337_78 * a + 0.215_803_76 * b;
    let m = ll - 0.105_561_346 * a - 0.063_854_17 * b;
    let s = ll - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l, m, s) = (l * l * l, m * m * m, s * s * s);
    [
        (4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s).clamp(0.0, 1.0) * 255.0,
        (-1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s).clamp(0.0, 1.0) * 255.0,
        (-0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s).clamp(0.0, 1.0) * 255.0,
    ]
}

/// Perceptual distance (ΔE in OKLab units; ~0.02 is just noticeable).
pub fn delta_e(a: Color, b: Color) -> f32 {
    let (x, y) = (oklab([a.r as f32, a.g as f32, a.b as f32]), oklab([b.r as f32, b.g as f32, b.b as f32]));
    ((x[0] - y[0]).powi(2) + (x[1] - y[1]).powi(2) + (x[2] - y[2]).powi(2)).sqrt()
}

pub fn oklab_lerp(a: [f32; 6], b: [f32; 6], x: f32) -> [f32; 6] {
    let (la, lb) = (oklab([a[0], a[1], a[2]]), oklab([b[0], b[1], b[2]]));
    let l = [la[0] + (lb[0] - la[0]) * x, la[1] + (lb[1] - la[1]) * x, la[2] + (lb[2] - la[2]) * x];
    let rgb = oklab_to_rgb(l);
    let mut o = [rgb[0], rgb[1], rgb[2], 0.0, 0.0, 0.0];
    for i in 3..6 {
        o[i] = a[i] + (b[i] - a[i]) * x;
    }
    o
}

/// The colour of a `drift` cue at progress x (0..1).
pub fn drift_color(p: &DriftParams, cue: &Cue, x: f32) -> [f32; 6] {
    let a = cue.color.to_f();
    let b = cue.color_to.unwrap_or(cue.color).to_f();
    if p.space == "rgb" {
        let mut o = [0.0; 6];
        for i in 0..6 {
            o[i] = a[i] + (b[i] - a[i]) * x;
        }
        o
    } else {
        oklab_lerp(a, b, x)
    }
}

/// A colour at OKLab distance ≤ `max_de` from `from` along the way to `to` (Ganzfeld's rate limit).
pub fn step_towards(from: Color, to: Color, max_de: f32) -> Color {
    let d = delta_e(from, to);
    if d <= max_de || d <= 1e-6 {
        return to;
    }
    let o = oklab_lerp(from.to_f(), to.to_f(), max_de / d);
    Color::rgb(o[0].round() as u8, o[1].round() as u8, o[2].round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scroll_shifts_one_fixture_per_step() {
        let bits = ScrollParams::set_bits(&[true, false, false, true]);
        let p = ScrollParams { bits, decay: 0.0, ..Default::default() };
        // step 0: fixture 0 shows bit 0 (on); step 1: fixture 1 shows bit 0
        assert_eq!(scroll_level(&p, 0.1, 0, 10), 1.0);
        assert_eq!(scroll_level(&p, 0.1, 1, 10), 0.0);
        assert_eq!(scroll_level(&p, 0.3, 1, 10), 1.0);
        assert_eq!(scroll_level(&p, 0.3, 0, 10), 0.0);
        // step 3: fixture 0 = bit 3 (on), fixture 3 = bit 0 (on)
        assert_eq!(scroll_level(&p, 0.8, 0, 10), 1.0);
        assert_eq!(scroll_level(&p, 0.8, 3, 10), 1.0);
        assert_eq!(scroll_level(&p, 0.8, 2, 10), 0.0);
        // centre out: both middle fixtures share position 0
        let c = ScrollParams { direction: ScrollDirection::CentreOut, ..p.clone() };
        assert_eq!(scroll_level(&c, 0.1, 4, 10), 1.0);
        assert_eq!(scroll_level(&c, 0.1, 5, 10), 1.0);
        assert_eq!(scroll_level(&c, 0.1, 0, 10), 0.0);
        assert!((scroll_toggle_hz(0.25, 128.0) - 8.533).abs() < 0.01);
    }

    #[test]
    fn oklab_roundtrip_and_midpoint() {
        for c in [[255.0, 0.0, 0.0], [10.0, 200.0, 40.0], [255.0, 255.0, 255.0], [0.0, 0.0, 0.0]] {
            let back = oklab_to_rgb(oklab(c));
            for i in 0..3 {
                assert!((back[i] - c[i]).abs() < 0.6, "{c:?} → {back:?}");
            }
        }
        // red → blue: the OKLab midpoint keeps its lightness (no dark muddy dip)
        let m = oklab_lerp([255.0, 0.0, 0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 255.0, 0.0, 0.0, 0.0], 0.5);
        let lm = oklab([m[0], m[1], m[2]])[0];
        let (lr, lb) = (oklab([255.0, 0.0, 0.0])[0], oklab([0.0, 0.0, 255.0])[0]);
        assert!((lm - (lr + lb) / 2.0).abs() < 0.02, "{lm} {lr} {lb}");
        let step = step_towards(Color::rgb(255, 120, 160), Color::rgb(40, 60, 255), 0.05);
        assert!((delta_e(Color::rgb(255, 120, 160), step) - 0.05).abs() < 0.01);
    }

    #[test]
    fn grain_respects_the_flash_rule() {
        let p = EnvelopeParams { rate_beats: 1.0, origin: 0.0, envelopes: vec![Envelope { target: EnvTarget::Grain, values: vec![255; 64], range: [0.0, 1.0], mix: 0.0 }] };
        let under = Look { color: [255.0; 6], intensity: 1.0 };
        // count level changes of one fixture over 10 s at 44 Hz
        let mut changes = 0;
        let mut last = -1.0;
        let mut f = 0.0;
        while f < 10_000.0 {
            let l = envelope_mask(&p, under, 1.0, f, f / 500.0, 3, Caps::RGB).intensity;
            if (l - last).abs() > 1e-6 {
                changes += 1;
                last = l;
            }
            f += 1000.0 / 44.0;
        }
        assert!(changes <= 81, "{changes} changes in 10 s");
        assert!(changes > 40, "grain too static: {changes}");
    }
}
