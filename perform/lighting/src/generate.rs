//! Show generator (auto-scripter): `Analysis` → `Show`, deterministic for the same input, style
//! and parameters. Also the autoloop generator for tracks without a show.
//!
//! How a show is built (every step is recorded in `Show::sections[].why` for the UI):
//! 1. **Sections → roles.** Each analysed section (intro / verse / build / drop / break / outro)
//!    gets a role with a base level, a pool of looks and a colour role. Sections are cut into
//!    phrase chunks (8 bars; 4 in drops) so the look moves on with the music, always on bar lines.
//! 2. **Looks.** A look is a small recipe for the two layers of the rig: the primary group
//!    (`wedges`: chases, runs, alternates, washes) and the secondary group (`bars`: pulses on the
//!    beat, washes, sparkle). All patterns are beat-locked effects (`step_beats` etc.), so they
//!    follow the deck's tempo and position.
//! 3. **Colour.** A palette is picked per section from the style's palette family (seeded);
//!    repeated section kinds reuse their palette order, so drop 2 echoes drop 1. `colour_variety`
//!    decides whether colours change per track, per section or per phrase.
//! 4. **Intensity follows energy:** each chunk's level = role base × the chunk's loudness (0..1
//!    within the track) × the `intensity` parameter. Builds ramp; breaks and outros fade.
//! 5. **Accents** on an `all` overlay (later tracks win): a hold/blackout on the beat before a
//!    drop, a white strobe hit on the drop's downbeat, accelerating strobe in the last bars of a
//!    build, short white hits on detected impacts. `strobe` scales all of it (0 = never).

use serde::{Deserialize, Serialize};

use crate::analysis::Analysis;
use crate::show::*;

pub const GENERATOR: &str = "summit-autoscript";
pub const GENERATOR_VERSION: &str = "2.0";

/// Style presets the UI offers: only the club rig (10 wedges + 5 pixel bars). The old styles
/// ("chill", "party", "big_room", "restraint") still parse and map to club.
pub const STYLES: &[&str] = &["club"];

/// User-facing generation parameters (the "Generate light show" sheet). All 0..1 unless noted.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct GenParams {
    /// Style preset these values started from: always "club" (older names parse and map to it).
    pub style: String,
    /// Variation seed: same analysis + params + seed = same show. "Regenerate" bumps it.
    pub seed: u64,
    /// Overall brightness / energy (0.2 = subtle, 1 = everything at full).
    pub intensity: f32,
    /// Palette family: "auto" (the style's), "warm", "cool", "neon", "pastel", "rainbow",
    /// "mono" (uses `custom_colors[0]`), or "custom" (`custom_colors`).
    pub palette: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub custom_colors: Vec<Color>,
    /// How often colours change: 0 = one palette for the whole track, 0.5 = per section,
    /// 1 = per phrase.
    pub colour_variety: f32,
    /// Strobe amount: 0 = never, 0.5 = drop hits and build ends, 1 = also every impact, faster.
    pub strobe: f32,
    /// Pattern activity: 0 = static washes, 1 = busy chases / runs / sparkle.
    pub movement: f32,
    /// Chase speed multiplier (0.5 = half speed, 2 = double).
    pub chase_speed: f32,
    /// Hold (black) on the beat before a drop.
    pub blackout_before_drop: bool,
    /// Keep the rig dim in the intro (instead of a low wash).
    pub dark_intro: bool,
    /// Drama of builds into drops (0 = the simple chase + end strobe; 1 = 16-bar builds with an
    /// accelerating chase, strobe ramp, wash to white and movement: `build.rs`). Live-lighting agent.
    pub build_drama: f32,
    /// Venue group names: primary (pattern) group and secondary (pulse) group.
    pub primary_group: String,
    pub secondary_group: String,
    // [blocks] LIGHTING_BLOCKS.md 11–20 (`blocks/compose.rs`)
    /// 0..1: lowers base levels outside drops (the Restraint style's knob).
    pub restraint: f32,
    /// Building blocks, each on/off with its own parameters (all off in the classic styles).
    pub blocks: crate::blocks::compose::BlockSet,
    /// [pixels] pixel-bar patterns: how much and how varied (`pixels::gen`; negative = the style's).
    pub pixels: crate::pixels::gen::PixelStyle,
    /// [spatial] wedge sweeps + pixel families: the Pixel effects toggle and the blocks Auto picked (`spatial/`).
    pub spatial: crate::spatial::ideas::SpatialParams,
    // [blocks2] LIGHTING_BLOCKS_2.md (`blocks2/gen.rs`)
    /// 0..1: how far each section's palette follows its harmony (Emotional Temperature; 0 = off).
    pub emotion: f32,
    /// Batch-2 blocks, each on/off with its parameters (all off in the classic styles).
    pub blocks2: crate::blocks2::gen::Blocks2Params,
    // [/blocks2]
    // [schemes] LIGHTING_SCHEMES.md (`schemes/`)
    /// Colour scheme: "auto" (chosen per track / section from the music, jointly with the effects),
    /// a scheme id ("blood_red", …: `schemes::LIBRARY`), or "off" (the classic palette families).
    /// "auto" defers to an explicit `palette`.
    pub scheme: String,
    /// Saturation / temperature / hue-count / scheme-count adjustments.
    pub scheme_params: crate::schemes::SchemeParams,
    /// Genre words of the track (from the library's tags), a hint for the scheme choice.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub genre: String,
    // [/schemes]
    /// [ideas] "auto" = the generator picks the building blocks from the music (`ideas/`);
    /// "manual" (default) = `blocks` / `blocks2` / `emotion` as given.
    pub ideas: crate::ideas::IdeaParams,
    /// [motif] ≥ 0.5: one motif per track, every section a variation of it (`motif/`); below:
    /// the classic per-phrase look pools (each phrase draws a new look).
    pub cohesion: f32,
    /// [accents] accent punctuation: cues on the track's accent markers (`accents/`).
    pub accents: crate::accents::AccentParams,
    /// [seeds] parts kept across a new variation (`seeds::Locks`).
    pub locks: crate::seeds::Locks,
    /// [motion] moves across wedges + bars: "auto" / "off", and the moves switched off (`motion/gen.rs`).
    pub motion: crate::motion::gen::MotionParams,
    /// [energy] which variant this is: High (default, never stored: the show as always) or Low
    /// (the same plan emitted with `energy::Energy::LOW`). LIGHTING_ENERGY.md.
    #[serde(skip_serializing_if = "crate::energy::EnergyLevel::is_high")]
    pub energy: crate::energy::EnergyLevel,
    /// [rows] the Effects rows (Auto / On / Off per family; `rows.rs`). None = params saved before
    /// them: generated exactly as before. With rows, `movement` is the sheet's Busy.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rows: Option<crate::rows::EffectRows>,
    /// [flash] The output's flash limit this show is written for (3 = the default, never stored; 5; 0 = none): inside it
    /// the moves keep to one hit a beat, so the output has nothing to hold back. Over it they may be faster.
    #[serde(skip_serializing_if = "is_three")]
    pub flash_limit: u8,
    /// [colorsets] The colour set to make themed variants for ("" = none: never stored, so shows
    /// without a set are byte-identical). Generation makes one variant per theme (`colorsets/`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub colorset: String,
    /// [colorsets] Set on a themed variant only: the theme whose colours the plan is emitted in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<crate::colorsets::ColorTheme>,
}

fn is_three(v: &u8) -> bool {
    *v == 3
}

impl Default for GenParams {
    fn default() -> Self {
        GenParams::preset("club")
    }
}

impl GenParams {
    /// [flash] Two hits a beat would be more than the flash limit lets through at this tempo.
    pub fn once_a_beat(&self, bpm: f64) -> bool {
        self.flash_limit != 0 && 2.0 * bpm / 60.0 > self.flash_limit as f64
    }

    /// [flash] Beats between two hits of the same lights that the flash limit lets through at this tempo (0 = no limit):
    /// half a beat on slow tracks, a beat, two on the fastest. Faster than that and the output pulses the rig by itself,
    /// over whatever moves there.
    pub fn hit_beats(&self, bpm: f64) -> f32 {
        if self.flash_limit == 0 {
            return 0.0;
        }
        // (its window is a DMX frame longer than a second)
        [0.25f32, 0.5, 1.0].into_iter().find(|b| 1.025 * bpm / 60.0 / *b as f64 <= self.flash_limit as f64).unwrap_or(2.0)
    }

    /// [flash] `hit_beats` for a build, with a little room: it swells, so its hits don't come at quite even times.
    pub fn build_pace(&self, bpm: f64) -> f32 {
        self.hit_beats(1.05 * bpm)
    }

    pub fn preset(_style: &str) -> GenParams {
        GenParams {
            style: "club".into(),
            flash_limit: 3,
            seed: 1,
            intensity: 1.0,
            palette: "auto".into(),
            custom_colors: vec![],
            colour_variety: 0.65,
            strobe: 0.75,
            movement: 0.80,
            chase_speed: 1.0,
            blackout_before_drop: true,
            dark_intro: false,
            build_drama: 0.80,
            primary_group: "wedges".into(),
            secondary_group: "bars".into(),
            restraint: 0.0,
            blocks: Default::default(),
            pixels: Default::default(),
            spatial: Default::default(), // [spatial]
            emotion: 0.0,                // [blocks2]
            blocks2: Default::default(), // [blocks2]
            scheme: "auto".into(),       // [schemes]
            scheme_params: Default::default(),
            genre: String::new(),
            ideas: Default::default(), // [ideas]
            cohesion: 1.0,             // [motif]
            accents: Default::default(), // [accents]
            locks: Default::default(), // [seeds]
            motion: Default::default(), // [motion]
            energy: Default::default(), // [energy]
            rows: None,                 // [rows]
            colorset: String::new(),    // [colorsets]
            theme: None,                // [colorsets]
        }
    }
}

// ------------------------------------------------------------------ palettes

const fn c(r: u8, g: u8, b: u8) -> Color {
    Color::rgb(r, g, b)
}

const RED: Color = c(255, 0, 0);
const ORANGE: Color = c(255, 70, 0);
const AMBER: Color = c(255, 140, 0);
const YELLOW: Color = c(255, 220, 0);
const LIME: Color = c(160, 255, 0);
const GREEN: Color = c(0, 255, 40);
const TEAL: Color = c(0, 255, 160);
const CYAN: Color = c(0, 200, 255);
const BLUE: Color = c(0, 40, 255);
const PURPLE: Color = c(120, 0, 255);
const MAGENTA: Color = c(255, 0, 200);
const PINK: Color = c(255, 60, 120);
const WHITE: Color = Color::WHITE;
const LAVENDER: Color = c(190, 170, 255);

/// Each palette: 3 colours, [main, contrast, accent].
fn palette_family(name: &str, style: &str) -> Vec<[Color; 3]> {
    let _ = style;
    let name = if name == "auto" { "club" } else { name };
    match name {
        "warm" => vec![[RED, AMBER, YELLOW], [ORANGE, MAGENTA, AMBER], [PINK, ORANGE, WHITE], [AMBER, RED, PINK]],
        "cool" => vec![[BLUE, CYAN, WHITE], [PURPLE, TEAL, BLUE], [CYAN, BLUE, LAVENDER], [TEAL, PURPLE, CYAN]],
        "neon" => vec![[MAGENTA, CYAN, WHITE], [LIME, PURPLE, WHITE], [RED, BLUE, WHITE], [CYAN, PINK, YELLOW], [GREEN, MAGENTA, WHITE]],
        "pastel" => vec![
            [LAVENDER, c(120, 200, 255), c(255, 180, 200)],
            [c(255, 170, 110), c(255, 110, 160), LAVENDER],
            [c(90, 220, 200), c(100, 120, 255), c(255, 200, 150)],
            [c(200, 120, 255), c(255, 150, 120), c(150, 230, 255)],
        ],
        "rainbow" => vec![[RED, CYAN, YELLOW], [GREEN, MAGENTA, ORANGE], [BLUE, YELLOW, PINK], [PURPLE, LIME, CYAN], [ORANGE, BLUE, GREEN]],
        // club: two strong colours that read well together, a third as accent
        _ => vec![
            [ORANGE, GREEN, LAVENDER],
            [MAGENTA, CYAN, WHITE],
            [RED, BLUE, AMBER],
            [PURPLE, AMBER, PINK],
            [TEAL, MAGENTA, LIME],
            [BLUE, ORANGE, CYAN],
        ],
    }
}

fn custom_family(p: &GenParams) -> Option<Vec<[Color; 3]>> {
    match p.palette.as_str() {
        "mono" => {
            let m = p.custom_colors.first().copied().unwrap_or(BLUE);
            let dim = Color::rgb(m.r / 3, m.g / 3, m.b / 3);
            Some(vec![[m, dim, WHITE]])
        }
        "custom" if !p.custom_colors.is_empty() => {
            let cs = &p.custom_colors;
            let n = cs.len();
            Some((0..n).map(|i| [cs[i], cs[(i + 1) % n], cs[(i + 2) % n]]).collect())
        }
        _ => None,
    }
}

// ------------------------------------------------------------------ rng

/// splitmix64: tiny, deterministic, good enough for choices.
struct Rng(u64);

impl Rng {
    fn new(seed: u64, salt: u64) -> Rng {
        Rng(seed ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03)
    }
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn f(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
    fn pick<T: Copy>(&mut self, xs: &[(T, f32)]) -> T {
        let tot: f32 = xs.iter().map(|x| x.1.max(0.0)).sum();
        let mut r = self.f() * tot;
        for x in xs {
            if r < x.1.max(0.0) {
                return x.0;
            }
            r -= x.1.max(0.0);
        }
        xs[xs.len() - 1].0
    }
}

// ------------------------------------------------------------------ looks

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LookKind {
    /// Slow colour fade across the chunk, both groups.
    Wash,
    /// Colour chase across the primary group on the beat; secondary pulses on the beat.
    BeatChase,
    /// Even/odd alternate on the primary; secondary solid with a half-time pulse.
    Alternate,
    /// A light running along the primary with a tail; secondary chases the palette.
    Run,
    /// Primary solid colour pulsing on every beat with a stagger; secondary wash in the contrast colour.
    PulseWave,
    /// Random fixtures flashing on 8ths (high energy only); secondary pulses.
    Sparkle,
    /// Rainbow sweep (party palettes).
    Rainbow,
}

impl LookKind {
    /// [schemes] the affinity matrix's effect id.
    fn id(self) -> &'static str {
        match self {
            LookKind::Wash => "wash",
            LookKind::BeatChase => "chase",
            LookKind::Alternate => "alternate",
            LookKind::Run => "run",
            LookKind::PulseWave => "pulse",
            LookKind::Sparkle => "sparkle",
            LookKind::Rainbow => "rainbow",
        }
    }
    fn describe(self) -> &'static str {
        match self {
            LookKind::Wash => "slow colour wash",
            LookKind::BeatChase => "colour chase on the beat, bars pulse",
            LookKind::Alternate => "alternating colours, half-time pulse",
            LookKind::Run => "running light with tail",
            LookKind::PulseWave => "staggered pulse wave",
            LookKind::Sparkle => "sparkle on 8ths",
            LookKind::Rainbow => "rainbow sweep",
        }
    }
}

/// [looks] Level of a long peak's pulled-back phrase.
const BREATH: f32 = 0.45;

struct Ctx<'a> {
    p: &'a GenParams,
    a: &'a Analysis,
    /// Show beat of analysis beat index 0 (= -downbeat_phase).
    beat0: f64,
    wedges: Vec<Cue>,
    bars: Vec<Cue>,
    accents: Vec<Cue>,
    /// [energy] × every period (1 at High).
    period: f32,
}

fn cue(start: f64, end: f64, color: Color, intensity: f32) -> Cue {
    Cue {
        start,
        end,
        color,
        color_to: None,
        intensity: intensity.clamp(0.0, 1.0),
        intensity_to: None,
        fade_in: 0.0,
        fade_out: 0.0,
        strobe: None,
        effect: None,
        layer: None,
    }
}

impl<'a> Ctx<'a> {
    /// Show beat for an analysis beat index.
    fn sb(&self, idx: usize) -> f64 {
        self.beat0 + idx as f64
    }

    /// Mean loudness (0..1) over analysis beats [a, b).
    fn energy(&self, a: usize, b: usize) -> f32 {
        let l = &self.a.curves.loudness;
        let b = b.min(l.len());
        if b <= a {
            return 0.5;
        }
        l[a..b].iter().sum::<f32>() / (b - a) as f32
    }

    fn low(&self, a: usize, b: usize) -> f32 {
        let l = &self.a.curves.low;
        let b = b.min(l.len());
        if b <= a {
            return 0.5;
        }
        l[a..b].iter().sum::<f32>() / (b - a) as f32
    }

    fn speed(&self, beats: f32) -> f32 {
        let s = self.p.chase_speed.clamp(0.25, 4.0);
        // quantise to musical values
        let x = beats * self.period / s; // [energy] ×1 at High
        let q = [0.25f32, 0.5, 1.0, 2.0, 4.0, 8.0];
        *q.iter().min_by(|a, b| (*a - x).abs().total_cmp(&(*b - x).abs())).unwrap()
    }

    #[allow(clippy::too_many_arguments)]
    fn look(&mut self, kind: LookKind, s: f64, e: f64, pal: [Color; 3], level: f32, sec_level: f32, beat_pulse: bool) {
        let [m, k, x] = pal;
        // [schemes] black in a slot = that part of the rig stays dark (one hue at once, half the rig
        // dark: the reference board's default look); nothing fades to or sparkles in black
        let dark = k == Color::BLACK;
        let x = if x == Color::BLACK && kind == LookKind::Sparkle { m } else { x };
        let mv = self.p.movement.clamp(0.0, 1.0);
        match kind {
            LookKind::Wash => {
                let mut w = cue(s, e, m, level);
                w.color_to = if dark { None } else { Some(k) };
                w.fade_in = (e - s).min(2.0) * 0.5;
                self.wedges.push(w);
                let mut b = cue(s, e, k, sec_level);
                b.color_to = if dark { None } else { Some(m) };
                self.bars.push(b);
            }
            LookKind::BeatChase => {
                let step = self.speed(if mv > 0.7 { 0.5 } else { 1.0 });
                let mut w = cue(s, e, m, level);
                w.effect = Some(Effect::Chase { colors: vec![m, k], step_beats: step, spread: 1.0, direction: Direction::Forward, fade: 0.15 });
                self.wedges.push(w);
                let mut b = cue(s, e, x, sec_level);
                if beat_pulse {
                    b.effect = Some(Effect::Pulse { every_beats: 1.0, decay: 0.6, min: 0.25, spread: 0.0 });
                }
                self.bars.push(b);
            }
            LookKind::Alternate => {
                let mut w = cue(s, e, m, level);
                w.effect = Some(Effect::Alternate { colors: vec![m, k], every_beats: self.speed(1.0) });
                self.wedges.push(w);
                let mut b = cue(s, e, k, sec_level);
                if beat_pulse {
                    b.effect = Some(Effect::Pulse { every_beats: 2.0, decay: 0.8, min: 0.3, spread: 0.0 });
                }
                self.bars.push(b);
            }
            LookKind::Run => {
                let mut w = cue(s, e, m, level);
                w.effect = Some(Effect::Run {
                    step_beats: self.speed(if mv > 0.6 { 0.25 } else { 0.5 }),
                    direction: Direction::PingPong,
                    tail: 3.0,
                    floor: 0.1,
                });
                self.wedges.push(w);
                let mut b = cue(s, e, k, sec_level);
                b.effect = Some(Effect::Chase { colors: vec![k, x], step_beats: self.speed(2.0), spread: 1.0, direction: Direction::Forward, fade: 0.5 });
                self.bars.push(b);
            }
            LookKind::PulseWave => {
                let mut w = cue(s, e, m, level);
                w.effect = Some(Effect::Pulse { every_beats: 1.0, decay: 0.7, min: 0.15, spread: 0.1 });
                self.wedges.push(w);
                let mut b = cue(s, e, k, sec_level);
                if beat_pulse {
                    b.effect = Some(Effect::Pulse { every_beats: 1.0, decay: 0.5, min: 0.2, spread: 0.0 });
                }
                self.bars.push(b);
            }
            LookKind::Sparkle => {
                let mut w = cue(s, e, x, level);
                w.effect = Some(Effect::Sparkle { every_beats: self.speed(0.5), density: 0.45 });
                self.wedges.push(w);
                let mut b = cue(s, e, m, sec_level);
                b.effect = Some(Effect::Pulse { every_beats: 1.0, decay: 0.5, min: 0.2, spread: 0.0 });
                self.bars.push(b);
            }
            LookKind::Rainbow => {
                let mut w = cue(s, e, m, level);
                w.effect = Some(Effect::Rainbow { cycle_beats: self.speed(16.0), spread: 0.1 });
                self.wedges.push(w);
                let mut b = cue(s, e, m, sec_level);
                b.effect = Some(Effect::Rainbow { cycle_beats: self.speed(16.0), spread: 0.2 });
                self.bars.push(b);
            }
        }
    }
}

impl<'a> Ctx<'a> {
    /// Phrase-end fill: the last bar of a full 8-bar phrase becomes a fast run in the accent colour
    /// (bars sit out), the classic "fill into the next phrase". Off at low movement.
    fn fill(&mut self, s: f64, e: f64, beats: usize, pal: [Color; 3], level: f32) -> bool {
        if self.p.movement < 0.3 || beats < 32 || e - s < 32.0 || self.period > 1.0 {
            return false;
        }
        let fs = e - 4.0;
        // cut the phrase's cues short at the fill (they're the last pushed)
        for c in [self.wedges.last_mut(), self.bars.last_mut()].into_iter().flatten() {
            if c.end > fs && c.start < fs {
                c.end = fs;
            }
        }
        let fc = if pal[2] == Color::BLACK { pal[0] } else { pal[2] }; // [schemes] never a black fill
        let mut w = cue(fs, e, fc, level);
        w.effect = Some(Effect::Run { step_beats: self.speed(0.25), direction: Direction::Forward, tail: 2.0, floor: 0.25 });
        self.wedges.push(w);
        let mut b = cue(fs, e, fc, (level * 0.65).clamp(0.0, 1.0));
        b.effect = Some(Effect::Pulse { every_beats: 1.0, decay: 0.5, min: 0.3, spread: 0.0 });
        self.bars.push(b);
        true
    }
}

// ------------------------------------------------------------------ generate

/// Generate from a style name ("club", …) or a [`GenParams`] JSON object (`{"style":"club",
/// "strobe":0.2,…}`; missing fields take the named style's preset values). This is the entry point
/// the job runner / FFI use, so the UI's parameter sheet needs no new C call.
pub fn generate(analysis: &Analysis, style_or_params: &str) -> Show {
    let (mut params, err) = GenParams::parse(style_or_params);
    params.energy = Default::default(); // [energy] this is the High show; its Low is `energy::store::generate_low`
    let mut show = generate_with(analysis, &params);
    if let Some(e) = err {
        show.meta.notes.insert(0, e);
    }
    show
}

impl GenParams {
    /// A style name or a params JSON object; JSON fields missing take the given style's preset.
    /// Returns the params and an error note when the JSON didn't parse (the preset is used then).
    pub fn parse(s: &str) -> (GenParams, Option<String>) {
        let t = s.trim();
        if !t.starts_with('{') {
            return (GenParams::preset(if t.is_empty() { STYLES[0] } else { t }), None);
        }
        let v: serde_json::Value = match serde_json::from_str(t) {
            Ok(v) => v,
            Err(e) => return (GenParams::preset(STYLES[0]), Some(format!("bad generation parameters ({e}): used the club preset"))),
        };
        let style = v.get("style").and_then(|x| x.as_str()).unwrap_or(STYLES[0]).to_string();
        let mut base = serde_json::to_value(GenParams::preset(&style)).unwrap_or_default();
        if let (Some(b), Some(o)) = (base.as_object_mut(), v.as_object()) {
            for (k, x) in o {
                // [blocks] nested objects (`blocks.<id>.<param>`) merge into the preset's
                merge_json(b.entry(k.clone()).or_insert(serde_json::Value::Null), x);
            }
        }
        match serde_json::from_value::<GenParams>(base) {
            Ok(mut p) => {
                p.style = STYLES[0].into(); // old style names map to club
                (p, None)
            }
            Err(e) => (GenParams::preset(&style), Some(format!("bad generation parameters ({e}): used the {style} preset"))),
        }
    }
}

/// Deep-merge `src` into `dst` (objects merge key by key, anything else replaces).
fn merge_json(dst: &mut serde_json::Value, src: &serde_json::Value) {
    match (dst.as_object_mut(), src.as_object()) {
        (Some(d), Some(s)) => {
            for (k, v) in s {
                merge_json(d.entry(k.clone()).or_insert(serde_json::Value::Null), v);
            }
        }
        _ => *dst = src.clone(),
    }
}

/// Generate with explicit parameters.
pub fn generate_with(analysis: &Analysis, params: &GenParams) -> Show {
    let a = analysis;
    let p = params;
    let bpm = if a.bpm > 0.0 { a.bpm } else { 120.0 };
    let mut show = Show::new(ShowMeta {
        track_id: a.track_id.clone(),
        track_path: if a.path.is_empty() { None } else { Some(a.path.clone()) },
        title: None,
        duration_ms: a.duration_ms,
        bpm,
        beat_offset_ms: a.beat_offset_ms,
        beats_per_bar: 4,
        style: p.style.clone(),
        generator: GENERATOR.into(),
        generator_version: GENERATOR_VERSION.into(),
        seed: p.seed,
        created: 0, // the caller stamps it (keeps generate deterministic)
        venue: None,
        notes: vec![],
    });
    show.timebase = Timebase::Beats;
    if !a.tempo_note.is_empty() {
        show.meta.notes.push(a.tempo_note.clone()); // [songform2] analysed at twice the given tempo
    } else if a.bpm_input > 0.0 && (a.bpm_input - a.bpm).abs() > 0.005 {
        show.meta.notes.push(format!("tempo refined {:.2} → {:.2} BPM (the beat grid drifted against the audio)", a.bpm_input, a.bpm));
    }
    if !a.bpm_given {
        show.meta.notes.push(format!("no BPM given: estimated {:.2} BPM from the audio", a.bpm));
    }
    if a.beats.is_empty() || a.sections.is_empty() {
        show.meta.notes.push("track too short or silent: no show".into());
        return show;
    }
    let family = custom_family(p).unwrap_or_else(|| palette_family(&p.palette, &p.style));
    // [seeds] the settings as given (the app re-opens Generate with them: tweak keeps the variation)
    // (through JSON text: the stored numbers are what a reload reads back, so shows round-trip equal)
    show.params = serde_json::to_string(p).ok().and_then(|t| serde_json::from_str(&t).ok());
    // [rows] the Effects rows and Busy laid onto the parameters the passes read (no-op without rows)
    let pr = crate::rows::resolve(p);
    let p = &pr;
    let p_given = p;
    // [schemes] colour schemes chosen from the music with the effects (None = classic palettes)
    // [ideas] Auto: pick the building blocks from the music first (they shape the scheme choice)
    let ax = crate::accents::prepare(a, p); // [accents] the track's accent markers, for Ideas and the accent pass
    let p = ax.as_ref().unwrap_or(p);
    let sx = crate::spatial::ideas::prepare(a, p); // [spatial] the Pixel effects toggle (auto / on / off)
    let p = sx.as_ref().unwrap_or(p);
    let iplan = crate::ideas::choose(a, p);
    let pi = iplan.as_ref().map(|ip| ip.params(p));
    let p = pi.as_ref().unwrap_or(p);
    let splan = crate::schemes::plan::plan(a, p);
    let enp = p_given.energy.profile(); // [energy] the profile the plan is emitted with (the identity at High)
    let mut ctx = Ctx { p, a, beat0: -(a.downbeat_phase as f64), wedges: vec![], bars: vec![], accents: vec![], period: enp.period };
    // [motif] one idea for the track, a variation of it per section (`motif/`)
    let motif = if crate::motif::active(p) && !a.sections.is_empty() {
        let prof = crate::motif::profile(a);
        let peak = a.sections.iter().position(|s| matches!(s.kind, SectionKind::Drop | SectionKind::Chorus)).or_else(|| (0..a.sections.len()).max_by(|&i, &j| a.sections[i].energy.total_cmp(&a.sections[j].energy))).unwrap_or(0);
        let anchor = splan.as_ref().map(|sp| sp.palette(peak, 0)[0]).unwrap_or_else(|| {
            let fam = custom_family(p).unwrap_or_else(|| palette_family(&p.palette, &p.style));
            fam[(Rng::new(crate::seeds::stream(p, crate::seeds::PALETTE), 0).next() as usize) % fam.len()][0]
        });
        // [seeds] the motif's scheme affinity comes from the plan before the ideas, so Boldness / an
        // idea chip never changes the motif (only the ideas)
        let pre = if iplan.is_some() { crate::schemes::plan::plan(a, p_given) } else { None };
        let wplan = pre.as_ref().or(splan.as_ref());
        let weight = |id: &str| wplan.map(|sp| sp.weight(peak, id)).unwrap_or(1.0);
        let m = crate::motif::choose(a, p, &prof, &weight, anchor);
        let vars = crate::motif::variations(a, p, &prof);
        Some((m, vars, prof))
    } else {
        None
    };
    // [motion] the track's kit of moves across wedges + bars (None = Motion off: the motif alone).
    // At Lounge (`enp.low`), the director builds its kit from calm atmospheric architectural moves.
    let pm = enp.low.then(|| enp.motion_params(p));
    let director = motif.as_ref().and_then(|(m, _, prof)| crate::motion::gen::Director::new(a, pm.as_ref().unwrap_or(p), m, prof));
    // [flash] two looks trading places every quarter beat are two hits a beat for each of them
    let hit = p.hit_beats(a.bpm);
    let slowest = hit / 2.0;
    // [breakdown] what changes on which bar, and how the tension runs
    let bd = summit_analysis::breakdown::breakdown(a);
    // [looks] the moves the section before used: neighbours do not wear the same one
    let mut moves_here: Vec<crate::motion::gen::Move> = Vec::new();
    let mut motion_lanes: Vec<crate::blocks::BlockSpan> = vec![];
    let mut motion_bars: Vec<Cue> = vec![];
    let strobe = p.strobe.clamp(0.0, 1.0) * enp.strobe; // [energy] ×1 at High
    let master = p.intensity.clamp(0.05, 1.0) * enp.level; // [energy]
    let nfam = family.len();
    let base_pal = (Rng::new(crate::seeds::stream(p, crate::seeds::PALETTE), 0).next() as usize) % nfam;
    // palette per section kind occurrence: drops share an order, verses another …
    let kind_slot = |k: SectionKind| -> usize {
        match k {
            SectionKind::Drop | SectionKind::Chorus => 0,
            SectionKind::Verse | SectionKind::Bridge | SectionKind::Other => 1,
            SectionKind::Build => 0,
            SectionKind::Break => 2,
            SectionKind::Intro | SectionKind::Outro => 3,
        }
    };
    let mut kind_count = std::collections::BTreeMap::new();
    let ns = a.sections.len();
    let n_beats = a.beats.len();
    let total_show_beats = ctx.sb(n_beats);
    // music end: last beat with real loudness
    let end_idx = a.curves.loudness_db.iter().rposition(|&l| l > -45.0).map(|i| i + 1).unwrap_or(n_beats);

    for (si, sec) in a.sections.iter().enumerate() {
        let occ = {
            let c = kind_count.entry(format!("{:?}", sec.kind)).or_insert(0usize);
            *c += 1;
            *c
        };
        let label = format!("{} {}", kind_label(sec.kind), occ);
        let s_beat = if si == 0 { ctx.sb(0).min(0.0).min(ctx.sb(sec.start_beat)) } else { ctx.sb(sec.start_beat) };
        let e_beat = if si + 1 == ns { total_show_beats } else { ctx.sb(sec.end_beat) };
        let mut rng = Rng::new(crate::seeds::stream(p, crate::seeds::LOOKS), si as u64 + 1);
        // palette: variety 0 = one for the track; 0.5 = per section kind occurrence; 1 = also per chunk
        let pal_idx = if p.colour_variety < 0.2 {
            base_pal
        } else {
            (base_pal + kind_slot(sec.kind) + (occ - 1) * if p.colour_variety >= 0.4 { 1 } else { 0 }) % nfam
        };
        let before_moves = std::mem::take(&mut moves_here);
        let mut why = vec![sec.reason.clone()];
        let mut looks_used: Vec<&'static str> = vec![];

        // chunking on the bar grid
        let chunk_bars: usize = match sec.kind {
            SectionKind::Drop | SectionKind::Chorus => {
                if p.movement > 0.8 {
                    4
                } else {
                    8
                }
            }
            _ => 8,
        };
        let mut chunks: Vec<(usize, usize)> = vec![];
        {
            // phrase chunks within each part (merged sections keep their cuts as part edges)
            let mut edges = vec![sec.start_beat];
            edges.extend(sec.cuts.iter().cloned());
            edges.push(sec.end_beat);
            for w in edges.windows(2) {
                let (mut b, end) = (w[0], w[1]);
                while b < end {
                    let e = (b + chunk_bars * 4).min(end);
                    // avoid tiny trailing chunks (< 2 bars): merge
                    if end - e < 8 && e < end {
                        chunks.push((b, end));
                        break;
                    }
                    chunks.push((b, e));
                    b = e;
                }
            }
        }
        let silent = sec.energy < 0.06 || ctx.energy(sec.start_beat, sec.end_beat) < 0.04 || sec.start_beat >= end_idx;
        if silent {
            why.push("silent: rig dark".into());
        }
        let mut prev_look: Option<LookKind> = None;
        if let Some((_, vars, _)) = &motif {
            if !silent {
                why.push(vars[si].label.clone());
            }
        }
        let sec_low = ctx.low(sec.start_beat, sec.end_beat);
        let is_drop_eq = sec.kind == SectionKind::Drop || (sec.kind == SectionKind::Chorus && sec.energy >= 0.90 && sec_low >= 0.85);
        // [looks] a long peak breathes once: its quietest inner phrase (the middle one when they are alike)
        // pulls back to the bars and a thin line of wedges, and the next phrase hits again
        let breath = (matches!(sec.kind, SectionKind::Drop | SectionKind::Chorus) && !(sec.kind == SectionKind::Chorus && is_drop_eq && sec.energy >= 0.95) && motif.is_some() && enp.hits && chunks.len() >= 5 && crate::motif::song_climax(a) != Some(si)).then(|| {
            let mid = (chunks.len() - 1) as f32 / 2.0;
            (2..chunks.len() - 1).min_by(|&x, &y| {
                let f = |i: usize| ctx.energy(chunks[i].0, chunks[i].1) + 0.02 * (i as f32 - mid).abs();
                f(x).total_cmp(&f(y))
            })
        });
        let breath = breath.flatten();
        for (ci, &(cb, ce)) in chunks.iter().enumerate() {
            if silent {
                break;
            }
            let cs = if ci == 0 { s_beat } else { ctx.sb(cb) };
            let cend = if ci + 1 == chunks.len() { e_beat } else { ctx.sb(ce) };
            let en = ctx.energy(cb, ce);
            let has_kick = ctx.low(cb, ce) > 0.45;
            let pal = {
                let mut pi = pal_idx;
                if p.colour_variety >= 0.75 && ci > 0 {
                    pi = (pi + ci) % nfam;
                }
                let mut pal = family[pi];
                // within a section, every other phrase moves on: a sister palette (variety ≥ 0.5)
                // or main/contrast swapped
                if ci % 2 == 1 && p.colour_variety >= 0.5 && nfam > 1 {
                    pal = family[(pi + 1) % nfam];
                } else if ci % 2 == 1 && p.colour_variety >= 0.3 {
                    pal = [pal[1], pal[0], pal[2]];
                }
                pal
            };
            let pal = splan.as_ref().map(|sp| sp.palette(si, ci)).unwrap_or(pal); // [schemes]
            let follow = |lvl: f32| (lvl * (0.68 + 0.32 * en)).clamp(0.0, 1.0) * master;
            // [motif] the section's variation of the track's motif (instead of a pool pick)
            if let Some((mt, vars, _)) = &motif {
                use crate::motif::VarKind;
                let v = &vars[si];
                let last = ci + 1 == chunks.len();
                if sec.kind == SectionKind::Intro && sec.energy < 0.40 && sec_low <= 0.45 && p.dark_intro && !last {
                    if ci == 0 {
                        why.push("dark intro (the motif comes in on the last intro phrase)".into());
                    }
                    continue;
                }
                // a one-phrase intro: dark for its first half (on a bar line)
                let cs = if sec.kind == SectionKind::Intro && sec.energy < 0.40 && sec_low <= 0.45 && p.dark_intro && chunks.len() == 1 && ce - cb >= 16 {
                    why.push("dark first half of the intro".into());
                    ctx.sb(cb + ((ce - cb) / 8) * 4)
                } else {
                    cs
                };
                let n = chunks.len() as f32;
                let parts: Vec<(f64, f64)> = if matches!(v.kind, VarKind::Develop | VarKind::Resolve) && cend - cs >= 8.0 {
                    let h = cs + ((cend - cs) / 8.0).round() * 4.0;
                    vec![(cs, h), (h, cend)]
                } else {
                    vec![(cs, cend)]
                };
                let np = parts.len() as f32;
                let odd = ci % 2 == 1;
                // [motion] a move across wedges + bars for this phrase (None = the motif's own look)
                let thin = breath == Some(ci);
                let follow = |lvl: f32| if thin { BREATH * follow(lvl) } else { follow(lvl) };
                let moved = director.as_ref().and_then(|d| d.phrase(&crate::motion::gen::PhraseIn { si, ci, n: chunks.len(), kind: sec.kind, var: v, start: cs, end: cend, pal, has_kick, energy: en, before: &before_moves }));
                let is_moved = moved.is_some();
                moves_here.extend(moved.as_ref().map(|m| m.mv));
                let mut bars_free = false;
                if let Some(ph) = moved {
                    for mut w in ph.wedges {
                        if let (true, Some(Effect::Motion(m))) = (thin, &mut w.effect) {
                            (m.pump, m.floor) = (0.0, 0.0);
                        }
                        w.intensity = follow(w.intensity);
                        w.intensity_to = w.intensity_to.map(follow);
                        ctx.wedges.push(w);
                    }
                    bars_free = ph.bars_free;
                    for mut b in ph.bars {
                        b.intensity = follow(b.intensity);
                        b.intensity_to = b.intensity_to.map(follow);
                        if bars_free {
                            motion_bars.push(b); // offered to the pixel patterns first (`motion::gen::finish`)
                        } else {
                            ctx.bars.push(b);
                        }
                    }
                    let name = ph.mv.name().0;
                    match motion_lanes.last_mut() {
                        Some(l) if l.block == ph.mv.lane() && (l.end - cs).abs() < 1e-6 && l.why == ph.why => l.end = cend,
                        _ => motion_lanes.push(crate::blocks::BlockSpan { block: ph.mv.lane(), start: cs, end: cend, why: ph.why.clone() }),
                    }
                    let tag = format!("motion: {name}");
                    if !why.contains(&tag) {
                        why.push(tag);
                    }
                }
                for (k, &(a0, a1)) in parts.iter().enumerate().filter(|_| !is_moved || bars_free) {
                    let f = (ci as f32 + (k as f32 + 0.5) / np) / n;
                    // [energy] Lounge: the motif steps calmly (at most every half-bar, no doubled drops)
                    let quant = |b: f32| if enp.low { ctx.speed(b).max(2.0) } else { ctx.speed(b).max(slowest) };
                    let (mut pf, pl, mut bf, bl) = crate::motif::looks(mt, v, pal, f, odd, &quant);
                    (pf, bf) = (pf.within(hit), bf.within(hit)); // [flash]
                    // [rows] Pulses off: an alternate motif's bars alternate too (instead of pulsing)
                    if bf.family == crate::motif::Family::Pulse && crate::rows::off(p, crate::rows::Row::Pulses) {
                        bf.family = crate::motif::Family::Alternate;
                    }
                    let mut w = cue(a0, a1, pal[0], follow(pl));
                    if matches!(v.kind, VarKind::Afterimage | VarKind::Sparse) && ci == 0 && k == 0 {
                        w.fade_in = ((a1 - a0) / 4.0).min(8.0);
                    }
                    w.effect = Some(crate::motif::effect(mt, pf, false));
                    if !is_moved {
                        ctx.wedges.push(w);
                    }
                    // keep bars contributing saturated presence across sections; odd drop phrases dip only slightly
                    let bl = if matches!(v.kind, VarKind::Sparse | VarKind::Afterimage) {
                        bl.max(0.35)
                    } else if v.kind == VarKind::Groove && en < 0.45 {
                        bl.max(0.45)
                    } else if matches!(v.kind, VarKind::Statement | VarKind::Escalated) && odd && v.level < 3 {
                        (bl * 0.75).max(0.45)
                    } else {
                        bl.max(0.45)
                    };
                    let bc = bf.colors.first().copied().unwrap_or(pal[0]);
                    let mut b = cue(a0, a1, bc, follow(bl));
                    b.effect = Some(crate::motif::effect(mt, bf, true));
                    ctx.bars.push(b);
                }
                if sec.kind == SectionKind::Outro && last {
                    for c in [ctx.wedges.last_mut(), ctx.bars.last_mut()].into_iter().flatten() {
                        c.intensity_to = Some(0.0);
                    }
                }
                // phrase-end fill: the motif's own fragment, doubled and mirrored
                let fills = (matches!(v.kind, VarKind::Statement | VarKind::Escalated) || (v.kind == VarKind::Groove && has_kick))
                    && sec.kind != SectionKind::Verse
                    && (last || odd);
                // [rows] the fills are Sweeps & moves: Off means none (and a wash motif's pulse fill obeys Pulses)
                let fills = fills && !crate::rows::off(p, crate::rows::Row::Moves) && !(mt.family == crate::motif::Family::Wash && crate::rows::off(p, crate::rows::Row::Pulses));
                if fills && enp.fills && p.movement >= 0.3 && ce - cb >= 32 && cend - cs >= 32.0 {
                    let fs = cend - 4.0;
                    for c in [ctx.wedges.last_mut(), ctx.bars.last_mut()].into_iter().flatten() {
                        if c.end > fs && c.start < fs {
                            c.end = fs;
                        }
                    }
                    let quant = |b: f32| ctx.speed(b).max(slowest);
                    let fx = crate::motif::fill(mt, pal, &quant).within(hit); // [flash]
                    let fill_color = fx.colors[0];
                    let mut w = cue(fs, cend, fill_color, follow(if v.kind == VarKind::Groove { 0.8 } else { 1.0 }));
                    // [motion] a moving phrase ends on quick passes of the same kind of motion
                    w.effect = Some(match director.as_ref().filter(|_| is_moved).and_then(|d| d.fill(pal, fs)) {
                        Some(m) => Effect::Motion(m),
                        None => crate::motif::effect(mt, fx, false),
                    });
                    ctx.wedges.push(w);
                    let mut fb = cue(fs, cend, fill_color, follow(0.65));
                    fb.effect = Some(Effect::Pulse { every_beats: 1.0, decay: 0.5, min: 0.3, spread: 0.0 });
                    ctx.bars.push(fb);
                    if !looks_used.contains(&"fill: the motif doubled on the last bar of each phrase") {
                        looks_used.push("fill: the motif doubled on the last bar of each phrase");
                    }
                }
                continue;
            }
            match sec.kind {
                SectionKind::Intro => {
                    // SoundSwitch's own scripts leave most intros dark (56 % of intro bars on the
                    // user's 525 scripts); a dim wash that brings the wedges in for the last phrase
                    // reads better on a dance floor. dark_intro keeps the first phrases black.
                    let last = ci + 1 == chunks.len();
                    if sec.energy >= 0.6 {
                        // a DJ intro on a full groove: the groove look, held back
                        let look = if p.movement >= 0.15 { LookKind::BeatChase } else { LookKind::Wash };
                        ctx.look(look, cs, cend, pal, follow(0.45), follow(0.2), has_kick);
                        if ci == 0 {
                            why.push("intro already grooves: a held-back groove look".into());
                        }
                        looks_used.push(look.describe());
                        continue;
                    }
                    if p.dark_intro && !last {
                        if ci == 0 {
                            why.push("dark intro (lights come in on the last intro phrase)".into());
                        }
                        continue;
                    }
                    let (lvl, sec_lvl) = if last && chunks.len() > 1 { (0.4, 0.15) } else { (0.25, 0.1) };
                    // a one-phrase intro: dark for its first half (on a bar line)
                    let cs = if p.dark_intro && chunks.len() == 1 && ce - cb >= 16 {
                        why.push("dark first half of the intro".into());
                        ctx.sb(cb + ((ce - cb) / 8) * 4)
                    } else {
                        cs
                    };
                    ctx.look(LookKind::Wash, cs, cend, pal, follow(lvl), follow(sec_lvl), false);
                    looks_used.push(LookKind::Wash.describe());
                }
                SectionKind::Outro => {
                    let last = ci + 1 == chunks.len();
                    let look = if has_kick && p.movement > 0.3 && !last { LookKind::PulseWave } else { LookKind::Wash };
                    ctx.look(look, cs, cend, pal, follow(0.45), follow(0.15), has_kick);
                    if last {
                        // fade the rig out across the last chunk
                        for c in [ctx.wedges.last_mut(), ctx.bars.last_mut()].into_iter().flatten() {
                            c.intensity_to = Some(0.0);
                        }
                    }
                    looks_used.push(look.describe());
                }
                SectionKind::Break => {
                    let look = if p.movement > 0.7 && en > 0.5 { LookKind::Run } else { LookKind::Wash };
                    // breakdowns: wedges low, the bars carry a slow wash (as SoundSwitch does)
                    ctx.look(look, cs, cend, pal, follow(0.25), follow(0.45), false);
                    // slow fades in breakdowns
                    if let Some(w) = ctx.wedges.last_mut() {
                        w.fade_in = ((cend - cs) / 4.0).min(8.0);
                    }
                    looks_used.push(look.describe());
                }
                SectionKind::Build => {
                    // chase that speeds up through the build, intensity ramping to full
                    let n = chunks.len();
                    let frac0 = ci as f32 / n as f32;
                    let frac1 = (ci + 1) as f32 / n as f32;
                    let half = cs + (cend - cs) / 2.0;
                    for (k, (a0, a1)) in [(cs, half), (half, cend)].into_iter().enumerate() {
                        let f = frac0 + (frac1 - frac0) * (k as f32 / 2.0);
                        let step = ctx.speed(if f < 0.5 { 1.0 } else if f < 0.75 { 0.5 } else { 0.25 });
                        let mut w = cue(a0, a1, pal[0], master * (0.35 + 0.6 * f));
                        w.intensity_to = Some(master * (0.35 + 0.6 * (f + (frac1 - frac0) / 2.0)).min(1.0));
                        w.effect = Some(Effect::Chase { colors: vec![pal[0], pal[1]], step_beats: step, spread: 1.0, direction: Direction::Forward, fade: 0.0 });
                        ctx.wedges.push(w);
                        let mut b = cue(a0, a1, pal[2], master * (0.2 + 0.6 * f));
                        b.effect = Some(Effect::Pulse { every_beats: step.max(0.25), decay: 0.5, min: 0.1, spread: 0.0 });
                        ctx.bars.push(b);
                    }
                    if ci == 0 {
                        looks_used.push("chase speeding up 1 → ½ → ¼ beat, intensity ramping to full");
                    }
                }
                SectionKind::Drop | SectionKind::Chorus => {
                    let mut pool: Vec<(LookKind, f32)> = vec![
                        (LookKind::BeatChase, 1.0),
                        (LookKind::Alternate, 0.6 + 0.4 * (1.0 - p.movement)),
                        (LookKind::Run, 0.3 + 0.9 * p.movement),
                        (LookKind::PulseWave, 0.5),
                        (LookKind::Sparkle, if en > 0.7 && !enp.low { 0.5 * p.movement } else { 0.0 }),
                    ];
                    if enp.low {
                        pool.push((LookKind::Wash, 0.8));
                    }
                    if p.palette == "rainbow" {
                        pool.push((LookKind::Rainbow, 0.3));
                    }
                    if p.movement < 0.15 {
                        pool = vec![(LookKind::Wash, 1.0), (LookKind::PulseWave, 0.5)];
                    }
                    if let Some(sp) = &splan {
                        pool.iter_mut().for_each(|x| x.1 *= sp.weight(si, x.0.id())); // [schemes] effects that suit the scheme
                    }
                    // same look twice in a row only at low movement
                    let mut look = rng.pick(&pool);
                    if Some(look) == prev_look && p.movement >= 0.3 {
                        look = rng.pick(&pool);
                    }
                    // every other phrase the bars sit out: contrast inside long drops
                    let sec_lvl = if ci % 2 == 1 { 0.15 } else { 0.6 };
                    ctx.look(look, cs, cend, pal, follow(1.0), follow(sec_lvl), has_kick);
                    looks_used.push(look.describe());
                    prev_look = Some(look);
                    if ctx.fill(cs, cend, ce - cb, pal, follow(1.0)) {
                        looks_used.push("fill on the last bar of each phrase");
                    }
                }
                _ => {
                    // verse / groove
                    let mut pool: Vec<(LookKind, f32)> = if p.movement < 0.15 {
                        vec![(LookKind::Wash, 1.0)]
                    } else {
                        vec![
                            (LookKind::BeatChase, 0.7),
                            (LookKind::Alternate, 0.6),
                            (LookKind::PulseWave, 0.6),
                            (LookKind::Wash, 0.8 * (1.0 - p.movement)),
                            (LookKind::Run, 0.3 * p.movement),
                        ]
                    };
                    if let Some(sp) = &splan {
                        pool.iter_mut().for_each(|x| x.1 *= sp.weight(si, x.0.id())); // [schemes]
                    }
                    let mut look = rng.pick(&pool);
                    if Some(look) == prev_look && p.movement >= 0.3 {
                        look = rng.pick(&pool);
                    }
                    let sec_lvl = if has_kick { 0.35 } else { 0.2 };
                    // verses breathe: alternate phrases a step lower
                    let lvl = if ci % 2 == 1 { 0.45 } else { 0.65 };
                    ctx.look(look, cs, cend, pal, follow(lvl), follow(sec_lvl), has_kick);
                    looks_used.push(look.describe());
                    prev_look = Some(look);
                    if has_kick && ctx.fill(cs, cend, ce - cb, pal, follow(0.8)) {
                        looks_used.push("fill on the last bar of each phrase");
                    }
                }
            }
        }

        // [looks] the hit: every fixture in the section's colour, falling away over the first bar (half of it
        // on the first drop, so later ones land harder), and again where a long peak comes back from its breath
        if matches!(sec.kind, SectionKind::Drop | SectionKind::Chorus) && !silent && motif.is_some() && strobe > 0.0 && enp.hits {
            let pal = splan.as_ref().map(|sp| sp.palette(si, 0)).unwrap_or(family[pal_idx]);
            let first = !show.sections.iter().any(|s| matches!(s.kind, SectionKind::Drop | SectionKind::Chorus));
            let flash = if is_drop_eq { if strobe > 0.75 { 2.0 } else { 1.0 } } else { 0.0 };
            // (a chorus that holds back for the last one hits a little lower; the climax rings for two bars)
            let (hold, top) = motif.as_ref().map(|m| (m.1[si].intensity.0, m.1[si].level >= 3)).unwrap_or((1.0, false));
            let slam = |at: f64, skip: f64, len: f64| {
                let lv = master * hold;
                let mut c = cue(at + skip, at + len, pal[0], lv);
                c.intensity_to = Some(0.3 * lv);
                c
            };
            if e_beat - s_beat >= 16.0 {
                ctx.accents.push(slam(s_beat, flash, if first || hold < 1.0 { 2.0 } else if top { 8.0 } else { 4.0 } + flash));
                why.push("the whole rig hits in one colour and falls away".into());
            }
            if let Some(b) = breath {
                let at = ctx.sb(chunks[b].1);
                ctx.accents.push(slam(at, 0.0, 4.0));
                why.push(format!("pulls back for a phrase {} bars in, then hits again", (chunks[b].0 - sec.start_beat) / 4));
            }
        }

        // ---- accents ----
        let next = a.sections.get(si + 1);
        let into_drop = next.is_some_and(|n| {
            matches!(n.kind, SectionKind::Drop)
                || (sec.kind == SectionKind::Build && n.kind == SectionKind::Chorus && n.energy >= 0.70)
        }) && !silent;
        if into_drop {
            let drop_b = ctx.sb(next.unwrap().start_beat);
            let hold = if p.blackout_before_drop && enp.hits {
                let raw: f64 = if p.build_drama >= 0.5 { 2.0 } else { 1.0 };
                let sec_len = e_beat - s_beat;
                if sec.kind == SectionKind::Build && sec_len <= 4.0 {
                    0.0
                } else if sec.kind == SectionKind::Build && sec_len <= 8.0 {
                    raw.min(1.0)
                } else {
                    raw
                }
            } else {
                0.0
            };
            if hold > 0.0 {
                ctx.accents.push(cue(drop_b - hold, drop_b, Color::BLACK, 0.0));
                why.push(format!("{} beat{} of black before the drop", hold, if hold > 1.0 { "s" } else { "" }));
            }
            let drama = p.build_drama.clamp(0.0, 1.0) * enp.build; // [energy]
            if drama > 0.0 && sec.kind == SectionKind::Build {
                let build_end = drop_b - hold;
                // Live-lighting agent: the Build effect (build.rs) over the end of the build, on top
                let max_beats = 4.0 * if drama > 0.75 { 16.0 } else if drama > 0.4 { 8.0 } else { 4.0 };
                // [motif] the motif develops through the build; the Build effect is its last stretch
                let max_beats = if motif.is_some() { (max_beats / 2.0f64).max(16.0) } else { max_beats };
                let st = (build_end - max_beats).max(s_beat);
                if build_end > st {
                    let palc = splan.as_ref().map(|sp| sp.palette(si, 0)).unwrap_or(family[pal_idx]); // [schemes]
                    let held_back = p.restraint > 0.3;
                    let bp = crate::build::BuildParams {
                        intensity: if held_back { master.min(0.85) } else { (master * 0.72).min(0.85) },
                        strobe: strobe * (0.5 + 0.5 * drama),
                        movement: p.movement.clamp(0.0, 1.0),
                        tension: drama > 0.85 && sec.energy < 0.5,
                        // [schemes] with a scheme the build peaks in its own hue (white is punctuation,
                        // ≈ 10 % of the light on the reference board: the strobe flashes and the hit), not a
                        // wash to white. Any wash of a saturated scheme colour is a pastel (red → pink), so none.
                        desaturate: if splan.is_some() { 0.0 } else { 0.4 + 0.6 * drama },
                        // the black hold and the drop hit are their own accent cues
                        release: crate::build::BuildRelease::Straight,
                        fog: false,
                        colors: build_colours(&palc),
                        hit_beats: 0.0,
                        ramp: crate::moments::ramp(a, &bd, st, build_end),
                        user: false,
                        style: ((p.seed as usize + si) % 3) as u8,
                        held_back,
                        pace: p.build_pace(a.bpm),
                    };
                    let mut c = cue(st, build_end, palc[0], master);
                    c.effect = Some(Effect::Build(bp));
                    ctx.accents.push(c);
                    why.push(format!(
                        "build over the last {} bars: chase 1 → ⅛ beat, {}{}{}",
                        ((build_end - st) / 4.0).round(),
                        if drama > 0.85 && sec.energy < 0.5 { "room dims, " } else { "swell, " },
                        if splan.is_some() { "held in the scheme's hue" } else { "wash to white" },
                        if strobe > 0.0 && hit > 0.0 { ", its runs sharpening into flashes on the inner stage, each light within the flash limit (the full rig waits for the drop)" } else if strobe > 0.0 { ", strobe ramping on the inner stage (the full rig waits for the drop)" } else { "" }
                    ));
                }
            } else if strobe >= 0.25 && sec.kind == SectionKind::Build && !crate::rows::off(p, crate::rows::Row::Builds) {
                let bars = if strobe > 0.75 { 2.0 } else { 1.0 };
                let st = (drop_b - hold - 4.0 * bars).max(s_beat);
                let pal = splan.as_ref().map(|sp| sp.palette(si, 0)).unwrap_or(family[pal_idx]);
                let mut c = cue(st, drop_b - hold, pal[0], master * 0.9); // [restraint] not white: that is the drop's
                c.strobe = Some(Strobe { hz: 0.0, every_beats: if strobe > 0.75 { 0.25f32 } else { 0.5 }.max(hit), duty: 0.3 });
                c.intensity = master * 0.5;
                c.intensity_to = Some(master);
                ctx.accents.push(c);
                why.push(format!("strobe in color over the last {} bar{} of the build", bars, if bars > 1.0 { "s" } else { "" }));
            }
        }
        // Lighting UI agent: a build section that doesn't lead straight into a drop (into a verse / chorus) still
        // builds: the Build effect over its last bars, straight into what follows (no hit, no black beat).
        let drama = p.build_drama.clamp(0.0, 1.0) * enp.build; // [energy]
        if !into_drop && !silent && drama > 0.0 && sec.kind == SectionKind::Build {
            let max_beats = 4.0 * if drama > 0.75 { 16.0 } else if drama > 0.4 { 8.0 } else { 4.0 };
            let st = (e_beat - max_beats).max(s_beat);
            if e_beat - st >= 4.0 {
                let palc = splan.as_ref().map(|sp| sp.palette(si, 0)).unwrap_or(family[pal_idx]); // [schemes]
                let bp = crate::build::BuildParams {
                    intensity: master.min(1.0),
                    strobe: strobe * (0.3 + 0.4 * drama),
                    movement: p.movement.clamp(0.0, 1.0),
                    tension: false,
                    desaturate: if splan.is_some() { 0.0 } else { 0.3 + 0.5 * drama }, // [schemes] no pastel wash
                    release: crate::build::BuildRelease::Straight,
                    fog: false,
                    colors: build_colours(&palc),
                    hit_beats: 0.0,
                    ramp: crate::moments::ramp(a, &bd, st, e_beat),
                    user: false,
                    style: ((p.seed as usize + si) % 3) as u8,
                    held_back: p.restraint > 0.3 || p.build_drama < 0.5,
                    pace: p.build_pace(a.bpm),
                };
                let mut c = cue(st, e_beat, palc[0], master);
                c.effect = Some(Effect::Build(bp));
                ctx.accents.push(c);
                why.push(format!("build over the last {} bars into the next section: chase speeds up{}", ((e_beat - st) / 4.0).round(), if splan.is_some() { ", held in the scheme's hue" } else { ", wash towards white" }));
            }
        }
        let after_build = si > 0 && a.sections[si - 1].kind == SectionKind::Build;
        if (is_drop_eq || (sec.kind == SectionKind::Chorus && after_build && sec.energy >= 0.70)) && !silent && strobe > 0.0 {
            let len = if strobe > 0.75 { 2.0 } else { 1.0 };
            let mut c = cue(s_beat, s_beat + len, WHITE, master);
            c.strobe = Some(Strobe { hz: 0.0, every_beats: (if strobe > 0.75 { 0.25f32 } else { 0.5 }).max(hit), duty: 0.4 });
            ctx.accents.push(c);
            why.push("white strobe hit on the drop".into());
        }
        let mut detail = String::new();
        if !looks_used.is_empty() {
            let mut uniq: Vec<&str> = vec![];
            for l in &looks_used {
                if !uniq.contains(l) {
                    uniq.push(l);
                }
            }
            detail = format!("looks: {}", uniq.join("; "));
        }
        let pal = splan.as_ref().map(|sp| sp.palette(si, 0)).unwrap_or(family[pal_idx]); // [schemes]
        show.sections.push(Section {
            start: s_beat,
            end: e_beat,
            kind: sec.kind,
            label,
            energy: sec.energy,
            why: format!(
                "{}{}{}; palette {}",
                why.join("; "),
                if detail.is_empty() { "" } else { " → " },
                detail,
                colour_names(&pal)
            ),
        });
    }

    // impacts (not on a drop downbeat): short white hit that decays over a beat
    if strobe >= 0.6 {
        let drop_starts: Vec<f64> = show.sections.iter().filter(|s| s.kind == SectionKind::Drop).map(|s| s.start).collect();
        let intro_spans: Vec<(f64, f64)> = show
            .sections
            .iter()
            .filter(|s| s.kind == SectionKind::Intro && (p.dark_intro || s.energy < 0.40))
            .map(|s| (s.start, s.end))
            .collect();
        let mut n = 0;
        for &t in &a.impacts {
            let b = (a.beat_at(t) - a.downbeat_phase as f64).round();
            if drop_starts.iter().any(|d| (d - b).abs() < 2.0) || intro_spans.iter().any(|&(s, e)| b >= s && b < e) {
                continue;
            }
            let mut c = cue(b, b + 1.0, WHITE, master);
            c.intensity_to = Some(0.0);
            ctx.accents.push(c);
            n += 1;
        }
        if n > 0 {
            show.meta.notes.push(format!("{n} impact hit{} (white flash decaying over a beat)", if n > 1 { "s" } else { "" }));
        }
    }

    if let Some((m, vars, prof)) = &motif {
        show.motif = Some(crate::motif::report(m, prof, vars));
        show.meta.notes.push(m.why.clone());
    }
    let mut accents = std::mem::take(&mut ctx.accents);
    accents.sort_by(|x, y| x.start.total_cmp(&y.start));
    show.tracks.push(GroupTrack { group: p.primary_group.clone(), cues: std::mem::take(&mut ctx.wedges) });
    show.tracks.push(GroupTrack { group: p.secondary_group.clone(), cues: std::mem::take(&mut ctx.bars) });
    if !accents.is_empty() {
        show.tracks.push(GroupTrack { group: "all".into(), cues: accents });
    }
    // [schemes] later passes see the plan's params (Emotional Temperature feeds the choice instead)
    let pe = splan.as_ref().map(|sp| sp.effective(p));
    let p = pe.as_ref().unwrap_or(p);
    // [energy] Low: the breath into each drop, and the later passes see the turned-down parameters
    let pl = enp.low.then(|| {
        crate::energy::soften::breath(&mut show, &enp);
        enp.late_params(p)
    });
    let p = pl.as_ref().unwrap_or(p);
    // [blocks] compose the enabled building blocks (no-op for the classic styles)
    let before = if motif.is_some() && iplan.is_some() { show.tracks.clone() } else { vec![] };
    crate::blocks::compose::apply(a, p, &mut show);
    // [breakdown] (Low has no hits and keeps its rig even; Big moments off means none)
    if enp.hits && motif.is_some() && !crate::rows::off(p, crate::rows::Row::Moments) {
        let main = |si: usize| splan.as_ref().map(|sp| sp.palette(si, 0)[0]).unwrap_or(family[base_pal][0]);
        crate::moments::apply(a, &bd, [&p.primary_group, &p.secondary_group], master, strobe, hit, !crate::rows::off(p, crate::rows::Row::Blackout), &main, &mut show);
    }
    keep_whites(&mut show);
    // [blocks2] batch-2 blocks (no-op when none is on)
    crate::blocks2::gen::apply(a, p, &mut show);
    // [motif] Auto ideas with a second movement language: one moment, at a structural peak
    if !before.is_empty() {
        if let Some((en, ja)) = crate::motif::confine(&mut show, &before) {
            if let Some(m) = show.motif.as_mut() {
                m.contrast = Some(en.clone());
                m.contrast_ja = Some(ja);
            }
            show.meta.notes.push(format!("motif: {en}"));
        }
    }
    // [motion] the moves' lanes (the generic pixel patterns below stay out of them: wedges and bars
    // are one picture there); a lane whose cues a block or an idea replaced since is dropped
    if !motion_lanes.is_empty() {
        show.blocks.extend(motion_lanes);
        show.blocks.sort_by(|x, y| x.start.total_cmp(&y.start));
    }
    // [pixels] pixel patterns on the bars, outside the blocks' spans (no-op at pixels.amount 0)
    crate::pixels::gen::apply(a, p, &mut show);
    // drum-fill reservation spans are only for keeping pixel overlays off bars, not user-facing block lanes
    show.blocks.retain(|b| b.block != "moment_fill");
    crate::motion::gen::finish(p, &mut show, director.as_ref(), motion_bars);
    // [accents] punctuation on the accent markers, above everything, at their exact times (no-op unless on)
    crate::accents::gen::apply(a, p, &mut show, motif.as_ref().map(|m| m.0.shape), &|si| splan.as_ref().and_then(|sp| sp.sections.get(si.min(sp.sections.len().max(1) - 1))).map(|c| [c.scheme.base.target, c.scheme.contrast.target, c.scheme.accent.target]).unwrap_or(family[base_pal]));
    // [schemes] realise swatches per fixture type, strobe colours, record schemes + why
    if let Some(sp) = &splan {
        sp.finish(p, &mut show);
    }
    // [colorsets] a themed variant: whatever is not yet in the theme's colours goes into them
    if let Some(t) = &p_given.theme {
        let m = crate::colorsets::Mapping::for_show(&show, crate::colorsets::Palette::of(t));
        let roles: Vec<_> = show.tracks.iter().map(|tr| crate::colorsets::group_role(&tr.group, &p.primary_group, &p.secondary_group, None)).collect();
        crate::colorsets::lock(&mut show, &m, &roles);
        show.meta.notes.push(format!("colour theme {}: the plan's colours in the theme's", if t.name.is_empty() { &t.id } else { &t.name }));
    }
    // [ideas] which picks fired, where, why (show.ideas: the Generate sheet's chips)
    if let Some(ip) = &iplan {
        ip.report(a, &mut show);
        crate::accents::gen::finish_idea(&mut show); // [accents] the chip's why names the sound and its light
    }
    // [energy] Low: tame what the passes wrote (strobes, whites, hits, speeds, fades), mark the variant
    if enp.low {
        crate::energy::soften::apply(&mut show, &enp, false);
        show.energy = Some(crate::energy::EnergyInfo { level: "low".into(), ..Default::default() });
        show.meta.notes.push(crate::energy::soften::NOTE.into());
    }
    show
}

/// [looks] Earned Colour holds the track in whites until its drop, but the hits and builds sit above its mask:
/// inside those spans they are white too (a violet build and hit spent the colour before it was earned).
fn keep_whites(show: &mut Show) {
    let spans: Vec<(f64, f64)> = show.tracks.iter().flat_map(|t| &t.cues).filter(|c| matches!(c.effect, Some(Effect::Whites(_)))).map(|c| (c.start, c.end)).collect();
    if spans.is_empty() {
        return;
    }
    for c in show.tracks.iter_mut().filter(|t| t.group == "all").flat_map(|t| &mut t.cues) {
        if !spans.iter().any(|&(a, b)| c.start >= a - 1e-6 && c.start < b - 1e-6) {
            continue;
        }
        match &mut c.effect {
            None if c.color != Color::BLACK => {
                c.color = WHITE;
                if c.intensity_to.is_some_and(|x| x > c.intensity) {
                    // a swell into the drop, not a hit
                    c.intensity *= 0.85;
                    c.intensity_to = c.intensity_to.map(|x| x * 0.85);
                }
            }
            Some(Effect::Build(bp)) => {
                c.color = WHITE;
                bp.colors = vec![WHITE];
                bp.intensity *= 0.85;
            }
            _ => {}
        }
    }
}

/// [restraint] A build's chase colours: the section's own, without white (it is kept for the drop) unless white is
/// the main colour.
fn build_colours(pal: &[Color; 3]) -> Vec<Color> {
    let mut v = vec![pal[0]];
    if pal[1] != WHITE && pal[1] != Color::BLACK {
        v.push(pal[1]);
    }
    v
}

fn kind_label(k: SectionKind) -> &'static str {
    match k {
        SectionKind::Intro => "Intro",
        SectionKind::Verse => "Verse",
        SectionKind::Chorus => "Chorus",
        SectionKind::Build => "Build",
        SectionKind::Drop => "Drop",
        SectionKind::Break => "Break",
        SectionKind::Bridge => "Bridge",
        SectionKind::Outro => "Outro",
        SectionKind::Other => "Section",
    }
}

pub(crate) fn colour_name(c: Color) -> &'static str {
    let named: &[(Color, &str)] = &[
        (RED, "red"),
        (ORANGE, "orange"),
        (AMBER, "amber"),
        (YELLOW, "yellow"),
        (LIME, "lime"),
        (GREEN, "green"),
        (TEAL, "teal"),
        (CYAN, "cyan"),
        (BLUE, "blue"),
        (PURPLE, "purple"),
        (MAGENTA, "magenta"),
        (PINK, "pink"),
        (WHITE, "white"),
        (LAVENDER, "lavender"),
    ];
    let d = |a: Color, b: Color| {
        let (dr, dg, db) = (a.r as i32 - b.r as i32, a.g as i32 - b.g as i32, a.b as i32 - b.b as i32);
        dr * dr + dg * dg + db * db
    };
    named.iter().min_by_key(|(n, _)| d(*n, c)).map(|x| x.1).unwrap_or("colour")
}

fn colour_names(p: &[Color; 3]) -> String {
    // [schemes] black = the dark half of the rig (the scheme planner's one-hue looks)
    p.iter().map(|&c| if c == Color::BLACK { "dark" } else { colour_name(c) }).collect::<Vec<_>>().join(" / ")
}

// ------------------------------------------------------------------ autoloops

/// Energy levels the autoloop bank covers.
pub const AUTOLOOP_LEVELS: &[&str] = &["low", "mid", "high"];

/// An endless, beat-relative pattern for a track without a show: 8 bars (`loop_beats` = 32), in
/// beats of the playing deck's grid (`meta.bpm` = 0: the renderer uses the deck's BPM and beat
/// phase). `level` 0..1 picks the energy (low: washes, mid: chases and pulses, high: fast chases
/// and sparkle). Deterministic for (params, level, variant).
pub fn autoloop(params: &GenParams, level: f32, variant: u64) -> Show {
    let p = params;
    let mut show = Show::new(ShowMeta {
        track_id: format!("autoloop-{}-{}-{}", p.style, level_name(level), variant),
        bpm: 0.0,
        beats_per_bar: 4,
        style: p.style.clone(),
        generator: "autoloop".into(),
        generator_version: GENERATOR_VERSION.into(),
        seed: p.seed ^ variant,
        ..Default::default()
    });
    show.timebase = Timebase::Beats;
    show.loop_beats = Some(32.0);
    let family = custom_family(p).unwrap_or_else(|| palette_family(&p.palette, &p.style));
    let mut rng = Rng::new(p.seed, 0xA170 + variant * 31 + (level * 10.0) as u64);
    let pi = (rng.next() as usize) % family.len();
    let base = family[pi];
    // clean 1-hue + white palette, held steady across the full 8-bar loop
    let pal = if matches!(p.palette.as_str(), "custom" | "mono") {
        base
    } else {
        [base[0], Color::BLACK, WHITE]
    };
    let master = p.intensity.clamp(0.05, 1.0);
    let dummy = Analysis::default();
    let mut ctx = Ctx { p, a: &dummy, beat0: 0.0, wedges: vec![], bars: vec![], accents: vec![], period: 1.0 };
    let (looks, lvl): (Vec<(LookKind, f32)>, f32) = if level < 0.34 {
        (vec![(LookKind::Wash, 1.0), (LookKind::PulseWave, 0.3)], 0.45)
    } else if level < 0.67 {
        (vec![(LookKind::BeatChase, 1.0), (LookKind::Alternate, 0.8), (LookKind::PulseWave, 0.6)], 0.75)
    } else {
        (vec![(LookKind::BeatChase, 1.0), (LookKind::Run, 0.4 + p.movement), (LookKind::Sparkle, 0.5 * p.movement), (LookKind::Alternate, 0.5)], 1.0)
    };
    // two 4-bar halves, contrasting looks in the same 1-hue palette
    let l1 = rng.pick(&looks);
    let mut l2 = rng.pick(&looks);
    if l2 == l1 {
        l2 = rng.pick(&looks);
    }
    ctx.look(l1, 0.0, 16.0, pal, lvl * master, lvl * 0.8 * master, level >= 0.34);
    ctx.look(l2, 16.0, 32.0, pal, lvl * master, lvl * 0.8 * master, level >= 0.34);
    show.sections.push(Section {
        start: 0.0,
        end: 32.0,
        kind: SectionKind::Other,
        label: format!("Autoloop ({})", level_name(level)),
        energy: level,
        why: format!("{} then {}; palette {}", l1.describe(), l2.describe(), colour_names(&pal)),
    });
    show.tracks.push(GroupTrack { group: p.primary_group.clone(), cues: ctx.wedges });
    show.tracks.push(GroupTrack { group: p.secondary_group.clone(), cues: ctx.bars });
    show
}

fn level_name(level: f32) -> &'static str {
    if level < 0.34 {
        "low"
    } else if level < 0.67 {
        "mid"
    } else {
        "high"
    }
}

/// A bank of autoloops: `per_level` variants for each of low / mid / high energy.
pub fn autoloop_bank(params: &GenParams, per_level: usize) -> Vec<Show> {
    let mut out = vec![];
    for (i, lv) in [0.2f32, 0.5, 0.85].iter().enumerate() {
        for v in 0..per_level as u64 {
            out.push(autoloop(params, *lv, v + 100 * i as u64));
        }
    }
    out
}

/// Pick the autoloop energy from the deck's live level (0..1, e.g. the smoothed RMS of the deck's
/// output). Hysteresis: pass the previous level band to avoid flapping. Returns 0..=2
/// (low/mid/high). Without live levels, use 1 (mid) for a beat-only loop.
pub fn autoloop_level(live_level: f32, previous: usize) -> usize {
    let up = [0.30f32, 0.62];
    let down = [0.22f32, 0.52];
    let mut band = previous.min(2);
    while band < 2 && live_level > up[band] {
        band += 1;
    }
    while band > 0 && live_level < down[band - 1] {
        band -= 1;
    }
    band
}

// ------------------------------------------------------------------ preview / evaluation

/// What each fixture shows at `t_ms` for a rig of `n_primary` + `n_secondary` fixtures, with the
/// group names this generator uses ("all" = primary then secondary). For tests, the evaluation
/// harness and UI thumbnails; the renderer has its own venue-aware path.
pub fn sample_rig(show: &CompiledShow, params: &GenParams, n_primary: usize, n_secondary: usize, t_ms: f64) -> Vec<Look> {
    let n_all = n_primary + n_secondary;
    let mut out = vec![Look::DARK; n_all];
    let t = show.local_ms(t_ms);
    let beat = show.beat_at(t);
    // [blocks] same evaluation as the renderer (masks, freeze, whites); primary = RGBWA wedges,
    // secondary = RGB bars (the MAIN rig)
    let groups: Vec<Vec<usize>> = show
        .tracks
        .iter()
        .map(|(group, _)| {
            if *group == params.primary_group {
                (0..n_primary).collect()
            } else if *group == params.secondary_group {
                (n_primary..n_all).collect()
            } else if group == "all" {
                (0..n_all).collect()
            } else {
                vec![]
            }
        })
        .collect();
    let caps: Vec<crate::blocks::Caps> = (0..n_all).map(|i| if i < n_primary { crate::blocks::Caps::RGBWA } else { crate::blocks::Caps::RGB }).collect();
    crate::blocks::eval::eval_tracks(show, &groups, &caps, t, beat, &mut out, crate::blocks::LayerMask::ALL);
    // [blocks2] section levels (Pianissimo), as the renderer applies them
    if !show.show.marks.is_empty() {
        crate::blocks2::ShowExtras::of(&show.show).apply(t, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::analyse_pcm_v3 as analyse_pcm;

    fn synth_analysis() -> Analysis {
        let sr = 22050;
        let (pcm, bpm, off) = crate::analysis::tests::synth_track(sr);
        analyse_pcm(&pcm, sr, bpm, off)
    }

    #[test]
    fn same_seed_same_show() {
        let a = synth_analysis();
        for style in STYLES {
            let s1 = generate(&a, style);
            let s2 = generate(&a, style);
            assert_eq!(s1, s2, "style {style} not deterministic");
        }
        let mut p = GenParams::preset("club");
        let s1 = generate_with(&a, &p);
        p.seed = 99;
        let s2 = generate_with(&a, &p);
        assert_eq!(s1.sections.len(), s2.sections.len());
    }

    #[test]
    fn builds_use_the_build_effect_scaled_by_drama() {
        // Live-lighting agent: the Build effect replaces the end-of-build strobe; drama 0 = old look.
        let a = synth_analysis();
        let show = generate(&a, r#"{"build_drama":1}"#);
        let drop = show.sections.iter().find(|s| s.kind == SectionKind::Drop).unwrap().start;
        let all = show.tracks.iter().find(|t| t.group == "all").unwrap();
        let b = all.cues.iter().find(|c| matches!(c.effect, Some(Effect::Build(_)))).expect("a Build cue");
        assert!((b.end - (drop - 2.0)).abs() < 1e-9 && b.end - b.start >= 16.0, "{} .. {}", b.start, b.end);
        assert!(show.sections.iter().any(|s| s.why.contains("chase 1 → ⅛")));
        let flat = generate(&a, r#"{"build_drama":0}"#);
        assert!(!flat.tracks.iter().flat_map(|t| &t.cues).any(|c| matches!(c.effect, Some(Effect::Build(_)))));
    }

    #[test]
    fn build_and_drop_get_their_looks() {
        let a = synth_analysis();
        let show = generate(&a, "club");
        assert_eq!(show.timebase, Timebase::Beats);
        let bi = show.sections.iter().position(|s| s.kind == SectionKind::Build).expect("a build section");
        let build = &show.sections[bi];
        let drop = show.sections.get(bi + 1).filter(|s| s.kind == SectionKind::Drop).expect("a drop after the build");
        assert!((drop.start - build.end).abs() < 1e-9, "build leads into the drop: {:#?}", show.sections);
        assert!(drop.why.contains("strobe"), "{}", drop.why);
        assert!(build.why.contains("black"), "{}", build.why);
        let all = show.tracks.iter().find(|t| t.group == "all").expect("accent track");
        // hold before the drop: a dark cue ending exactly at the drop
        assert!(all.cues.iter().any(|c| c.intensity == 0.0 && (c.end - drop.start).abs() < 1e-9));
        // a strobe cue starting at the drop
        assert!(all.cues.iter().any(|c| c.strobe.is_some() && (c.start - drop.start).abs() < 1e-9));
        // rendered: the rig is dark during the hold and lit in the drop
        let cs = CompiledShow::new(show.clone());
        let p = GenParams::preset("club");
        let ms = |b: f64| show.to_ms(b);
        let hold = sample_rig(&cs, &p, 10, 5, ms(drop.start - 0.5));
        assert!(hold.iter().all(|l| l.intensity == 0.0), "hold not dark");
        let lit = sample_rig(&cs, &p, 10, 5, ms(drop.start + 8.25));
        assert!(lit.iter().filter(|l| l.intensity > 0.3).count() >= 5, "drop not lit: {lit:?}");
        // the drop is brighter than the intro on average
        let mean = |b0: f64, b1: f64| {
            let mut s = 0.0;
            let mut n = 0.0;
            let mut b = b0;
            while b < b1 {
                for l in sample_rig(&cs, &p, 10, 5, ms(b)) {
                    s += l.intensity;
                    n += 1.0;
                }
                b += 0.25;
            }
            s / n
        };
        let intro = show.sections.iter().find(|s| s.kind == SectionKind::Intro).unwrap();
        assert!(mean(drop.start + 2.0, drop.end) > 1.3 * mean(intro.start.max(0.0), intro.end));
    }

    #[test]
    fn params_change_the_show() {
        let a = synth_analysis();
        let mut p = GenParams::preset("club");
        p.strobe = 0.0;
        p.blackout_before_drop = false;
        let s = generate_with(&a, &p);
        assert!(s.tracks.iter().all(|t| t.cues.iter().all(|c| c.strobe.is_none())), "strobe 0 must mean no strobe");
        p.movement = 0.0;
        let s = generate_with(&a, &p);
        let effects = s.tracks.iter().flat_map(|t| t.cues.iter()).filter(|c| matches!(c.effect, Some(Effect::Run { .. }) | Some(Effect::Sparkle { .. }))).count();
        assert_eq!(effects, 0);
        p.palette = "mono".into();
        p.custom_colors = vec![Color::rgb(0, 0, 255)];
        let s = generate_with(&a, &p);
        assert!(s.sections.iter().all(|x| x.why.contains("blue")));
    }

    #[test]
    fn show_roundtrips_json() {
        let a = synth_analysis();
        let s = generate(&a, "club");
        let back = Show::from_json(&s.to_json()).unwrap();
        assert_eq!(s, back);
    }

    #[test]
    fn autoloops_are_endless_and_beat_relative() {
        let p = GenParams::preset("club");
        let bank = autoloop_bank(&p, 2);
        assert_eq!(bank.len(), 6);
        for s in &bank {
            assert_eq!(s.loop_beats, Some(32.0));
            assert_eq!(s.timebase, Timebase::Beats);
            assert!(s.tracks.iter().all(|t| t.cues.iter().all(|c| c.start >= 0.0 && c.end <= 32.0)));
        }
        assert_eq!(autoloop(&p, 0.5, 3), autoloop(&p, 0.5, 3));
        // hysteresis
        assert_eq!(autoloop_level(0.1, 1), 0);
        assert_eq!(autoloop_level(0.25, 1), 1);
        assert_eq!(autoloop_level(0.7, 0), 2);
        assert_eq!(autoloop_level(0.55, 2), 2);
    }

    #[test]
    fn params_json_through_the_style_string() {
        let (p, e) = GenParams::parse(r#"{"style":"chill","strobe":0.7,"palette":"warm"}"#);
        assert!(e.is_none());
        assert_eq!(p.style, "club", "retired style names map to club");
        assert_eq!(p.strobe, 0.7);
        assert_eq!(p.palette, "warm");
        assert_eq!(p.chase_speed, GenParams::preset("club").chase_speed, "missing fields come from the club preset");
        for old in ["chill", "party", "big_room", "restraint"] {
            assert_eq!(GenParams::parse(old).0, GenParams::preset("club"), "{old} loads as club");
        }
        let (p, e) = GenParams::parse("{bad json");
        assert!(e.is_some());
        assert_eq!(p, GenParams::preset("club"));
        let a = synth_analysis();
        assert_eq!(generate(&a, r#"{"style":"club"}"#), generate(&a, "club"));
    }

    #[test]
    fn empty_analysis_gives_empty_show() {
        let s = generate(&Analysis::default(), "club");
        assert!(s.tracks.is_empty());
    }
}
