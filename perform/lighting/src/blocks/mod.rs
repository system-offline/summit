//! Lighting building blocks 11–20 (perform/LIGHTING_BLOCKS.md): the show-schema primitives they
//! add, how they evaluate, the generator pass that composes them, and the live set clock.
//!
//! | # | block | primitive(s) |
//! |---|---|---|
//! | 11 | Earned Colour | cue `kelvin` (palette rule: whites as colour temperature) + generator earn point |
//! | 12 | Slow Sheet | effect `wave` |
//! | 13 | Unfurl | effect `reveal` (a mask) |
//! | 14 | Compression | effect `aperture` (a mask), alternating with Build on successive builds |
//! | 15 | Zoetrope Accents | effect `hits` (+ analysis `hits` / `rolls`) |
//! | 16 | House Lights → Drop | kelvin cues (generator) + live override `house` released at the next drop |
//! | 17 | Single Source | static `aperture` + kelvin, breathing ramps, room reminders |
//! | 18 | Note Lights | effect `notes` (+ analysis `notes`) |
//! | 19 | Slow Accretion | cue `layer` tags + the render-time set clock ([`accretion`]) |
//! | 20 | Freeze Frame | effect `freeze` (+ analysis `gaps`), live override `freeze_frame` |
//!
//! All primitives are stateless pure functions of time (like every other effect), so seeking,
//! loops and the 44 Hz renderer need nothing special. Shows without these fields evaluate exactly
//! as before (see `tests/blocks.rs` › parity).

pub mod accretion;
pub mod compose;
pub mod eval;
#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};

use crate::show::Color;

// ------------------------------------------------------------------ colour temperature

/// RGB of a black body at `k` kelvin (Tanner Helland's fit), 0..255.
pub fn kelvin_rgb(k: f32) -> [f32; 3] {
    let t = k.clamp(1000.0, 12000.0) / 100.0;
    let r = if t <= 66.0 { 255.0 } else { 329.698_73 * (t - 60.0).powf(-0.133_204_76) };
    let g = if t <= 66.0 { 99.470_8 * t.ln() - 161.119_57 } else { 288.122_16 * (t - 60.0).powf(-0.075_514_85) };
    let b = if t >= 66.0 {
        255.0
    } else if t <= 19.0 {
        0.0
    } else {
        138.517_73 * (t - 10.0).ln() - 305.044_8
    };
    [r.clamp(0.0, 255.0), g.clamp(0.0, 255.0), b.clamp(0.0, 255.0)]
}

impl Color {
    /// A white at `k` kelvin as plain RGB (what an RGB-only fixture can do; JSON readers and the
    /// "why" view see this). Cues with `kelvin` set are rendered per fixture by [`kelvin_look`].
    pub fn kelvin(k: f32) -> Color {
        let [r, g, b] = kelvin_rgb(k);
        Color::rgb(r.round() as u8, g.round() as u8, b.round() as u8)
    }
}

/// What a fixture's emitters can do (for colour temperature).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Caps {
    pub white: bool,
    pub amber: bool,
    /// [restraint] Where it stands across the stage, 0 (left) to 9 (right); None = the rig gives no position.
    pub stage: Option<u8>,
}

impl Caps {
    pub const RGB: Caps = Caps { white: false, amber: false, stage: None };
    pub const RGBWA: Caps = Caps { white: true, amber: true, stage: None };
    pub fn of(f: &crate::venue::Fixture) -> Caps {
        Caps { white: f.has(crate::venue::ChannelKind::White), amber: f.has(crate::venue::ChannelKind::Amber), stage: None }
    }

    /// Every fixture of a rig, with its place across the stage. None when nothing that lights stands inside the
    /// outer fifths (a pair of side trees): a held-back build, which leaves those dark, would be a blackout there.
    pub fn of_rig(v: &crate::venue::Venue) -> Vec<Caps> {
        let x = |f: &crate::venue::Fixture| f.position.map(|p| p[0] as f64).filter(|x| x.is_finite());
        let (lo, hi) = v.fixtures.iter().filter_map(x).fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(x), b.max(x)));
        let last = (crate::build::STAGE - 1) as f64;
        let place = |f: &crate::venue::Fixture| x(f).filter(|_| hi > lo).map(|x| ((x - lo) / (hi - lo) * last).round() as u8);
        use crate::venue::ChannelKind as K;
        let lights = |f: &crate::venue::Fixture| !f.has(K::Fog) && [K::Intensity, K::Red, K::Green, K::Blue, K::White, K::Amber].iter().any(|k| f.has(*k));
        let out = crate::build::STAGE / 5;
        let inner = v.fixtures.iter().any(|f| lights(f) && place(f).is_some_and(|s| (out..crate::build::STAGE - out).contains(&(s as usize))));
        v.fixtures.iter().map(|f| Caps { stage: place(f).filter(|_| inner), ..Caps::of(f) }).collect()
    }
}

/// A white at `k` kelvin for a fixture: real white (+ amber for warm, + a touch of blue for cool)
/// on fixtures that have the emitters, a black-body RGB approximation on RGB-only fixtures.
pub fn kelvin_look(k: f32, caps: Caps) -> [f32; 6] {
    let k = k.clamp(1800.0, 10000.0);
    if caps.white {
        let warm = ((4800.0 - k) / 2100.0).clamp(0.0, 1.0); // 1 at 2700 K
        let cool = ((k - 5000.0) / 3000.0).clamp(0.0, 1.0); // 1 at 8000 K
        let amber = if caps.amber { 255.0 * warm } else { 0.0 };
        // without amber, warm comes from red/green under the white
        let (r, g) = if caps.amber { (0.0, 0.0) } else { (200.0 * warm, 90.0 * warm) };
        [r, g + 40.0 * cool, 140.0 * cool, 255.0 * (1.0 - 0.35 * warm), amber, 0.0]
    } else {
        let [r, g, b] = kelvin_rgb(k);
        [r, g, b, 0.0, 0.0, 0.0]
    }
}

/// How warm/cool a colour reads: -1 (red/orange/amber) .. +1 (blue/cyan).
pub fn coolness(c: &[f32; 6]) -> f32 {
    let warm = c[0] + 0.5 * c[4];
    let cool = c[2] + 0.3 * c[1];
    ((cool - warm) / (cool + warm + 1.0)).clamp(-1.0, 1.0)
}

// ------------------------------------------------------------------ layers (block 19)

/// Lighting vocabulary layers (Slow Accretion grows the allowed set over a set).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    /// Static / slowly fading light.
    Wash,
    /// Beat pulses and hits.
    Pulse,
    /// Chases, runs, waves, reveals: light that moves across the rig.
    Movement,
    /// Strobes and flash accents.
    Strobe,
    /// Hue (anything that isn't a white).
    Colour,
    /// One-off accents (drop hits, impacts): treated like strobe.
    Accent,
}

impl Layer {
    pub const ALL: [Layer; 6] = [Layer::Wash, Layer::Pulse, Layer::Movement, Layer::Strobe, Layer::Colour, Layer::Accent];
    pub fn bit(self) -> u8 {
        1 << (self as u8)
    }
    pub fn name(self) -> &'static str {
        match self {
            Layer::Wash => "wash",
            Layer::Pulse => "pulse",
            Layer::Movement => "movement",
            Layer::Strobe => "strobe",
            Layer::Colour => "colour",
            Layer::Accent => "accent",
        }
    }
}

/// Allowed layers (bitset). `ALL` = no gating (the default: zero cost).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayerMask(pub u8);

impl LayerMask {
    pub const ALL: LayerMask = LayerMask(0x3F);
    pub fn allows(self, l: Layer) -> bool {
        self.0 & l.bit() != 0
    }
    pub fn is_all(self) -> bool {
        self.0 & 0x3F == 0x3F
    }
    pub fn from_layers(ls: &[Layer]) -> LayerMask {
        let mut m = Layer::Wash.bit();
        for l in ls {
            m |= l.bit();
            if *l == Layer::Strobe {
                m |= Layer::Accent.bit();
            }
        }
        LayerMask(m)
    }
    pub fn names(self) -> Vec<&'static str> {
        Layer::ALL.iter().filter(|l| self.allows(**l)).map(|l| l.name()).collect()
    }
}

// ------------------------------------------------------------------ effect parameters

fn one() -> f32 {
    1.0
}

/// Direction of a travelling wave.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WaveDirection {
    #[default]
    Forward,
    Backward,
    PingPong,
}

/// Block 12 Slow Sheet: a soft raised-cosine band of light over fixture position (index / n),
/// drifting once per `period_beats` (0 = static at `centre`). Intensity mask: the cue's colour.
///
/// `centre` is the band's position 0..1 when static, and the start of the sweep otherwise, so
/// another primitive can drive it (batch 2's `path`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct WaveParams {
    /// Beats per pass (0 = static band at `centre`).
    pub period_beats: f32,
    /// Band width, fraction of the group (0.3 ≈ 3 of 10 wedges).
    pub width: f32,
    /// 0 = hard edges, 1 = fully raised-cosine.
    pub softness: f32,
    pub direction: WaveDirection,
    /// Level outside the band.
    pub floor: f32,
    /// Band position 0..1 (static), or where the sweep starts.
    pub centre: f32,
}

impl Default for WaveParams {
    fn default() -> Self {
        WaveParams { period_beats: 64.0, width: 0.3, softness: 0.7, direction: WaveDirection::Forward, floor: 0.05, centre: 0.0 }
    }
}

/// Order in which fixtures come on for `reveal`.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RevealOrder {
    /// Outermost pair first, meeting in the middle.
    #[default]
    EndsIn,
    CentreOut,
    Forward,
    Backward,
    Random,
}

/// Block 13 Unfurl: fixture i switches on at progress rank(i)/n across the cue, fading over
/// `fade` (fraction of the cue), then stays. `furl` reverses it (on → off one by one). A mask: it
/// scales the look underneath, or shows the cue's own colour where nothing is underneath.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct RevealParams {
    pub order: RevealOrder,
    pub fade: f32,
    pub furl: bool,
}

impl Default for RevealParams {
    fn default() -> Self {
        RevealParams { order: RevealOrder::EndsIn, fade: 0.12, furl: false }
    }
}

/// How an aperture ends.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ApertureRelease {
    /// Full width at the end of the cue (the next look takes over).
    #[default]
    Snap,
    /// Opens back up over the last beat.
    Fade,
}

/// Block 14 Compression (and 17 Single Source when static): the lit width closes from
/// `width_from` to `width_to` (fractions of the group) around `centre` across the cue, with soft
/// `edge`s; `brighten` lifts the fixtures still lit as it narrows. A mask, like `reveal`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct ApertureParams {
    pub width_from: f32,
    pub width_to: f32,
    pub centre: f32,
    pub edge: f32,
    pub brighten: bool,
    pub release: ApertureRelease,
}

impl Default for ApertureParams {
    fn default() -> Self {
        ApertureParams { width_from: 1.0, width_to: 0.2, centre: 0.5, edge: 0.1, brighten: true, release: ApertureRelease::Snap }
    }
}

/// Block 15 Zoetrope Accents: a flash on each listed time (beats of the track grid), decaying
/// over `decay_beats`, `floor` between flashes (0 = black). The cue colour is the flash colour.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct HitsParams {
    pub times: Vec<f64>,
    pub decay_beats: f32,
    pub floor: f32,
}

impl Default for HitsParams {
    fn default() -> Self {
        HitsParams { times: vec![], decay_beats: 0.15, floor: 0.0 }
    }
}

/// One melodic onset for `notes`: time (beats of the track grid), pitch class 0..11, strength.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct NoteEvent {
    pub t: f64,
    pub pc: u8,
    #[serde(default = "one")]
    pub s: f32,
}

/// How pitch classes map to fixtures.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NoteMap {
    /// C on the left … B on the right (12 classes folded onto the group).
    #[default]
    Pitch,
    /// Successive notes step across the group.
    Cycle,
}

/// Block 18 Note Lights: each note lights the fixture its pitch maps to, decaying over
/// `decay_beats`; `colour_by_pitch` colours notes on the circle of fifths, else the cue colour.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct NotesParams {
    pub events: Vec<NoteEvent>,
    pub map: NoteMap,
    pub decay_beats: f32,
    pub colour_by_pitch: bool,
    pub floor: f32,
}

impl Default for NotesParams {
    fn default() -> Self {
        NotesParams { events: vec![], map: NoteMap::Pitch, decay_beats: 0.75, colour_by_pitch: false, floor: 0.0 }
    }
}

/// What Freeze Frame does while the music is stopped.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FreezeMode {
    /// Everything underneath holds exactly where it was at `at`.
    #[default]
    Freeze,
    /// Black.
    Cut,
    /// Black except the centre fixture (holding its look, or a dim warm white).
    Single,
}

/// Block 20 Freeze Frame: while the cue runs, the tracks underneath are evaluated at `at` (beats of
/// the track grid) instead of now; `cut` / `single` go dark instead.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct FreezeParams {
    pub at: f64,
    pub mode: FreezeMode,
}

/// Block 11 palette rule (a mask): the looks underneath become whites at `kelvin`, warm hues
/// down to `kelvin - spread`, cool hues up to `kelvin + spread`, so chases still read as
/// temperature changes. Rendered per fixture ([`kelvin_look`]).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct WhitesParams {
    pub kelvin: f32,
    pub spread: f32,
    /// Snap to these temperatures (a palette of whites; empty = continuous).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<f32>,
}

impl Default for WhitesParams {
    fn default() -> Self {
        WhitesParams { kelvin: 4000.0, spread: 1200.0, steps: vec![] }
    }
}

impl WhitesParams {
    /// Temperature for a colour underneath.
    pub fn kelvin_for(&self, c: &[f32; 6]) -> f32 {
        let k = self.kelvin + self.spread * coolness(c);
        self.steps.iter().copied().min_by(|a, b| (a - k).abs().total_cmp(&(b - k).abs())).unwrap_or(k)
    }
}

/// A block used somewhere in a show: one lane segment in the timeline, with its reason.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct BlockSpan {
    /// Block id ("slow_sheet", …; see [`catalog`]).
    pub block: String,
    /// Show timebase (beats for generated shows).
    pub start: f64,
    pub end: f64,
    /// Why the generator chose it here.
    pub why: String,
}

// ------------------------------------------------------------------ evaluation helpers

/// Raised-cosine band level at position x (0..1) for a band centred at c.
fn band(x: f32, c: f32, width: f32, softness: f32) -> f32 {
    let half_w = (width * 0.5).max(1e-3);
    let d = (x - c).abs();
    let core = half_w * (1.0 - softness.clamp(0.0, 1.0));
    if d <= core {
        1.0
    } else if d >= half_w {
        0.0
    } else {
        let u = (d - core) / (half_w - core).max(1e-4);
        0.5 + 0.5 * (std::f32::consts::PI * u).cos()
    }
}

/// Fixture position 0..1 in a group of n.
fn pos(idx: usize, n: usize) -> f32 {
    if n <= 1 {
        0.5
    } else {
        idx as f32 / (n - 1) as f32
    }
}

pub fn wave_level(w: &WaveParams, beat: f64, idx: usize, n: usize) -> f32 {
    let x = pos(idx, n);
    let span = 1.0 + w.width; // the band enters and leaves fully
    let c = if w.period_beats > 0.0 {
        let ph = ((beat / w.period_beats as f64) as f32 + w.centre).rem_euclid(1.0);
        match w.direction {
            WaveDirection::Forward => -w.width * 0.5 + ph * span,
            WaveDirection::Backward => 1.0 + w.width * 0.5 - ph * span,
            WaveDirection::PingPong => {
                let tri = if ph < 0.5 { ph * 2.0 } else { 2.0 - ph * 2.0 };
                tri
            }
        }
    } else {
        w.centre
    };
    let f = w.floor.clamp(0.0, 1.0);
    f + (1.0 - f) * band(x, c, w.width, w.softness)
}

fn reveal_rank(order: RevealOrder, idx: usize, n: usize) -> f32 {
    if n <= 1 {
        return 0.0;
    }
    let m = (n - 1) as f32;
    match order {
        RevealOrder::Forward => idx as f32 / n as f32,
        RevealOrder::Backward => (m - idx as f32) / n as f32,
        RevealOrder::EndsIn => {
            // pairs from the outside: distance from the nearest end, in pairs
            let d = idx.min(n - 1 - idx) as f32;
            let pairs = (n as f32 / 2.0).ceil();
            d / pairs
        }
        RevealOrder::CentreOut => {
            let d = (idx as f32 - m / 2.0).abs();
            let pairs = (n as f32 / 2.0).ceil();
            d.floor() / pairs
        }
        RevealOrder::Random => {
            let mut x = (idx as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            x ^= x >> 29;
            // a permutation: rank by hash order
            let h = |i: usize| {
                let mut y = (i as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                y ^= y >> 29;
                y
            };
            (0..n).filter(|&j| h(j) < x).count() as f32 / n as f32
        }
    }
}

/// Reveal mask at progress p (0..1 through the cue).
pub fn reveal_level(r: &RevealParams, p: f32, idx: usize, n: usize) -> f32 {
    let rank = reveal_rank(r.order, idx, n);
    let fade = r.fade.clamp(0.001, 1.0);
    // spread the ranks over [0, 1 - fade] so the last fixture is fully on at the end
    let at = rank * (1.0 - fade);
    let on = ((p - at) / fade).clamp(0.0, 1.0);
    if r.furl {
        1.0 - on
    } else {
        on
    }
}

/// Aperture mask and brightening gain at progress p.
pub fn aperture_level(a: &ApertureParams, p: f32, beats_left: f64, idx: usize, n: usize) -> (f32, f32) {
    let mut w = a.width_from + (a.width_to - a.width_from) * p.clamp(0.0, 1.0);
    if a.release == ApertureRelease::Fade && beats_left < 1.0 {
        let x = (1.0 - beats_left.max(0.0)) as f32;
        w += (1.0 - w) * x;
    }
    let w = w.clamp(0.0, 1.5);
    let x = pos(idx, n);
    // the lit core covers fixtures within w/2 of the centre (+ one fixture's worth so width 1 = all)
    let step = if n > 1 { 1.0 / (n - 1) as f32 } else { 1.0 };
    let core = 0.5 * w + 0.5 * step;
    let d = (x - a.centre).abs();
    let edge = a.edge.max(1e-3);
    let m = if d <= core { 1.0 } else { (1.0 - (d - core) / edge).max(0.0) };
    let gain = if a.brighten { 1.0 + 0.6 * (1.0 - w).clamp(0.0, 1.0) } else { 1.0 };
    (m, gain)
}

/// Hits level at grid beat `beat` (binary search on sorted times).
pub fn hits_level(h: &HitsParams, beat: f64) -> f32 {
    let i = h.times.partition_point(|&t| t <= beat);
    let floor = h.floor.clamp(0.0, 1.0);
    if i == 0 {
        return floor;
    }
    let age = (beat - h.times[i - 1]) as f32;
    let d = h.decay_beats.max(0.02);
    if age >= d {
        floor
    } else {
        let x = 1.0 - age / d;
        floor + (1.0 - floor) * x * x
    }
}

fn note_fixture(map: NoteMap, pc: u8, k: usize, n: usize) -> usize {
    match map {
        NoteMap::Pitch => ((pc as usize % 12) * n) / 12,
        NoteMap::Cycle => k % n.max(1),
    }
}

/// Circle-of-fifths hue for a pitch class (C = red).
fn fifths_colour(pc: u8) -> [f32; 6] {
    let h = ((pc as usize * 7) % 12) as f32 / 12.0;
    let h6 = h * 6.0;
    let f = h6 - h6.floor();
    let (r, g, b) = match h6 as i32 {
        0 => (1.0, f, 0.0),
        1 => (1.0 - f, 1.0, 0.0),
        2 => (0.0, 1.0, f),
        3 => (0.0, 1.0 - f, 1.0),
        4 => (f, 0.0, 1.0),
        _ => (1.0, 0.0, 1.0 - f),
    };
    [r * 255.0, g * 255.0, b * 255.0, 0.0, 0.0, 0.0]
}

/// Notes: (level, colour override) for a fixture at grid beat `beat`.
pub fn notes_level(nt: &NotesParams, beat: f64, idx: usize, n: usize) -> (f32, Option<[f32; 6]>) {
    let i = nt.events.partition_point(|e| e.t <= beat);
    let d = nt.decay_beats.max(0.05) as f64;
    let floor = nt.floor.clamp(0.0, 1.0);
    // newest note on this fixture still decaying
    let mut k = i;
    let mut scanned = 0;
    while k > 0 && scanned < 64 {
        k -= 1;
        scanned += 1;
        let e = &nt.events[k];
        let age = beat - e.t;
        if age > d {
            break;
        }
        if note_fixture(nt.map, e.pc, k, n) == idx {
            let x = (1.0 - age / d) as f32;
            let lvl = floor + (1.0 - floor) * e.s.clamp(0.0, 1.0) * x * x.sqrt();
            return (lvl, if nt.colour_by_pitch { Some(fifths_colour(e.pc)) } else { None });
        }
    }
    (floor, None)
}

/// Infer a cue's layer from its content (shows without tags, SoundSwitch imports).
pub fn infer_layer(c: &crate::show::Cue) -> Layer {
    use crate::show::Effect;
    if let Some(l) = c.layer {
        return l;
    }
    match &c.effect {
        Some(Effect::Hits(_)) => Layer::Strobe,
        _ if c.strobe.is_some() => Layer::Strobe,
        Some(Effect::Pulse { .. }) | Some(Effect::Notes(_)) | Some(Effect::Sparkle { .. }) => Layer::Pulse,
        Some(Effect::Chase { .. }) | Some(Effect::Run { .. }) | Some(Effect::Rainbow { .. }) | Some(Effect::Alternate { .. }) | Some(Effect::Wave(_)) | Some(Effect::Reveal(_)) | Some(Effect::Aperture(_)) | Some(Effect::Build(_)) | Some(Effect::Motion(_)) => {
            Layer::Movement
        }
        Some(Effect::Motif(fx)) => {
            if fx.family == crate::motif::Family::Pulse { Layer::Pulse } else if fx.family == crate::motif::Family::Wash { Layer::Wash } else { Layer::Movement }
        }
        _ => Layer::Wash,
    }
}

// ------------------------------------------------------------------ catalog (UI)

/// One block's parameter for the Generate sheet.
#[derive(Serialize, Clone, Debug)]
pub struct ParamSpec {
    /// Key inside the block's params object.
    pub key: &'static str,
    pub label: &'static str,
    pub label_ja: &'static str,
    /// "toggle" | "slider" | "choice" | "kelvin" | "color"
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<&'static str>,
}

#[derive(Serialize, Clone, Debug)]
pub struct BlockInfo {
    pub id: &'static str,
    pub number: u32,
    pub name: &'static str,
    pub name_ja: &'static str,
    pub summary: &'static str,
    pub summary_ja: &'static str,
    /// Where it lives at render time: "show" (generated cues), "live" (pad), "set" (set clock).
    pub surfaces: Vec<&'static str>,
    pub params: Vec<ParamSpec>,
}

fn p(key: &'static str, label: &'static str, label_ja: &'static str, kind: &'static str, min: f32, max: f32) -> ParamSpec {
    ParamSpec { key, label, label_ja, kind, min: Some(min), max: Some(max), choices: vec![] }
}
fn choice(key: &'static str, label: &'static str, label_ja: &'static str, choices: Vec<&'static str>) -> ParamSpec {
    ParamSpec { key, label, label_ja, kind: "choice", min: None, max: None, choices }
}
fn toggle(key: &'static str, label: &'static str, label_ja: &'static str) -> ParamSpec {
    ParamSpec { key, label, label_ja, kind: "toggle", min: None, max: None, choices: vec![] }
}

/// Blocks 11–20 with their parameters (keys = `GenParams.blocks.<id>.<key>`), for the UI.
pub fn catalog() -> Vec<BlockInfo> {
    vec![
        BlockInfo {
            id: "earned_colour",
            number: 11,
            name: "Earned Colour",
            name_ja: "色は勝ち取るもの",
            summary: "Whites only (warm to cool) until the climax; colour arrives at the earn point.",
            summary_ja: "クライマックスまでは白（暖色〜寒色）のみ。色はその瞬間に初めて現れる。",
            surfaces: vec!["show"],
            params: vec![
                choice("earn", "Colour arrives at", "色が現れる位置", vec!["biggest_drop", "first_drop", "last_drop", "never"]),
                p("warm_k", "Warm white (K)", "暖かい白 (K)", "kelvin", 2200.0, 4000.0),
                p("cool_k", "Cool white (K)", "冷たい白 (K)", "kelvin", 4500.0, 8000.0),
                ParamSpec { key: "signature", label: "Signature colour", label_ja: "シグネチャーカラー", kind: "color", min: None, max: None, choices: vec![] },
            ],
        },
        BlockInfo {
            id: "slow_sheet",
            number: 12,
            name: "Slow Sheet",
            name_ja: "スローシート",
            summary: "A soft band of warm light drifts across the rig over a whole section, off the beat.",
            summary_ja: "柔らかい光の帯が、拍に関係なくセクション全体をかけてリグを横切る。",
            surfaces: vec!["show"],
            params: vec![
                p("min_bars", "Minimum section (bars)", "最小セクション（小節）", "slider", 8.0, 32.0),
                p("width", "Band width", "帯の幅", "slider", 0.1, 0.8),
                p("softness", "Softness", "柔らかさ", "slider", 0.0, 1.0),
                p("level", "Level", "明るさ", "slider", 0.1, 1.0),
                choice("direction", "Direction", "方向", vec!["forward", "backward", "ping_pong"]),
                p("kelvin", "White (K)", "白 (K)", "kelvin", 2200.0, 6500.0),
            ],
        },
        BlockInfo {
            id: "unfurl",
            number: 13,
            name: "Unfurl",
            name_ja: "アンファール",
            summary: "When the beat first enters, fixtures switch on pair by pair until the rig is revealed.",
            summary_ja: "ビートが入ると、フィクスチャーが一組ずつ点灯してリグ全体が現れる。",
            surfaces: vec!["show"],
            params: vec![
                choice("order", "Order", "順序", vec!["ends_in", "centre_out", "forward", "backward", "random"]),
                p("bars", "Length (bars, 0 = auto)", "長さ（小節、0 = 自動）", "slider", 0.0, 16.0),
                toggle("furl_outro", "Furl over the outro", "アウトロで閉じる"),
            ],
        },
        BlockInfo {
            id: "compression",
            number: 14,
            name: "Compression",
            name_ja: "コンプレッション",
            summary: "On long builds the lit width closes in to the centre, then snaps open at the drop (alternates with Build).",
            summary_ja: "長いビルドで点灯幅が中央へ狭まり、ドロップで一気に開く（ビルドと交互）。",
            surfaces: vec!["show"],
            params: vec![
                p("width_to", "Narrowest width", "最小幅", "slider", 0.05, 0.6),
                p("edge", "Edge softness", "エッジの柔らかさ", "slider", 0.0, 0.5),
                choice("every", "Which builds", "どのビルド", vec!["alternate", "all"]),
            ],
        },
        BlockInfo {
            id: "zoetrope",
            number: 15,
            name: "Zoetrope Accents",
            name_ja: "ゾートロープ",
            summary: "Black, with one white flash per snare, stab or roll hit: plays the drummer, not the grid.",
            summary_ja: "暗闇の中、スネア・スタブ・ロールごとに白いフラッシュ。グリッドではなくドラマーを追う。",
            surfaces: vec!["show"],
            params: vec![
                p("max_bars", "Run (bars)", "連続（小節）", "slider", 2.0, 16.0),
                p("rest_bars", "Rest (bars)", "休み（小節）", "slider", 2.0, 16.0),
                p("decay_beats", "Flash length (beats)", "フラッシュの長さ（拍）", "slider", 0.05, 0.5),
                toggle("hard_only", "Hard drops only", "激しいドロップのみ"),
            ],
        },
        BlockInfo {
            id: "house",
            number: 16,
            name: "House Lights → Drop",
            name_ja: "ハウスライト → ドロップ",
            summary: "Flat warm room light until the first big drop, which goes black and starts the show. Also a live pad.",
            summary_ja: "最初の大きなドロップまで部屋を暖かく均一に照らし、ドロップで暗転してショーが始まる。ライブパッドもあり。",
            surfaces: vec!["show", "live"],
            params: vec![
                choice("mode", "In generated shows", "生成ショーでは", vec!["off", "suggest", "on"]),
                p("kelvin", "White (K)", "白 (K)", "kelvin", 2400.0, 4000.0),
                p("level", "Level", "明るさ", "slider", 0.2, 1.0),
            ],
        },
        BlockInfo {
            id: "single_source",
            number: 17,
            name: "Single Source",
            name_ja: "シングルソース",
            summary: "Near darkness: one warm centre glow that breathes, with a rare dim room reminder.",
            summary_ja: "ほぼ暗闇。中央だけが暖かくゆっくり呼吸し、時々部屋全体がかすかに灯る。",
            surfaces: vec!["show"],
            params: vec![
                p("width", "Width", "幅", "slider", 0.05, 0.5),
                p("level", "Level", "明るさ", "slider", 0.05, 0.6),
                p("breathe", "Breathing", "呼吸", "slider", 0.0, 0.3),
                p("reminder_bars", "Room reminder every (bars)", "部屋のリマインダー間隔（小節）", "slider", 16.0, 96.0),
                p("kelvin", "White (K)", "白 (K)", "kelvin", 2200.0, 4000.0),
            ],
        },
        BlockInfo {
            id: "note_lights",
            number: 18,
            name: "Note Lights",
            name_ja: "ノートライト",
            summary: "In sparse melodic passages each note lights one fixture by pitch: the rig plays the melody.",
            summary_ja: "まばらなメロディーでは音ごとに音程に応じたフィクスチャーが光り、リグがメロディーを奏でる。",
            surfaces: vec!["show"],
            params: vec![
                p("decay_beats", "Note length (beats)", "音の長さ（拍）", "slider", 0.1, 2.0),
                toggle("colour_by_pitch", "Colour by pitch", "音程で色分け"),
                p("min_per_bar", "Min notes per bar", "1小節あたり最少音数", "slider", 0.5, 4.0),
                p("max_per_bar", "Max notes per bar", "1小節あたり最多音数", "slider", 4.0, 16.0),
            ],
        },
        BlockInfo {
            id: "accretion",
            number: 19,
            name: "Slow Accretion",
            name_ja: "スロー・アクリーション",
            summary: "Across a set the rig gains one layer at a time: wash → pulse → movement → strobe → colour. Armed live.",
            summary_ja: "セットを通して、ウォッシュ → パルス → 動き → ストロボ → 色と一層ずつ増えていく。ライブで開始。",
            surfaces: vec!["show", "set"],
            params: vec![toggle("tag_layers", "Tag layers in the show", "ショーにレイヤーを記録"), toggle("in_track", "Within the track too", "トラック内でも適用")],
        },
        BlockInfo {
            id: "freeze",
            number: 20,
            name: "Freeze Frame",
            name_ja: "フリーズフレーム",
            summary: "When the music stops dead, the lights stop with it (freeze, cut or one light) until it returns.",
            summary_ja: "音楽が急に止まると、光もそのまま止まる（フリーズ・暗転・一灯）。音が戻るまで。",
            surfaces: vec!["show", "live"],
            params: vec![choice("mode", "Mode", "モード", vec!["auto", "freeze", "cut", "single"])],
        },
    ]
}
