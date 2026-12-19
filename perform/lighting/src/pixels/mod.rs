//! Pixel bars: per-cell effects on multi-cell fixtures (the OPPSK 224-LED bars in their 53-ch
//! mode: dimmer + 16 RGB cells + programs + strobe). See perform/LIGHTING_PIXELS.md.
//!
//! The rig is a 2D canvas: x = the fixture's stage position across the venue (0..1, real gaps
//! between bars), y = position along a bar (0 = bottom cell, 1 = top). Wedges and other
//! single-cell fixtures are a low-resolution layer of the same canvas (they sample their column).
//!
//! - Show cues carry `{"type":"pixel","pattern":"waterfall",…}` ([`PixelFx`]); `Effect::Pixel`.
//! - Every pattern is a pure function of (cue time, beat, pixel), like every other effect, so
//!   seeking, loops and the 44 Hz renderer need nothing special. Audio-reactive patterns read the
//!   cue's own event lists ([`PxEvents`]: kicks / snares / hats / per-beat bands, from the
//!   analysis) or, without them, the beat grid.
//! - The renderer side ([`render::RenderPx`]) evaluates the topmost cue per pixel fixture into
//!   per-cell looks, mixes the decks, keeps live overrides (strobe, blackout, colour, master)
//!   applying to whole bars, and lays live pixel triggers on top. Venues without multi-cell
//!   fixtures and shows without pixel cues skip all of it (old shows render byte-identically).

pub mod effects;
pub mod font;
pub mod gen;
pub mod live;
pub mod render;
pub mod venue;

use serde::{Deserialize, Serialize};

use crate::show::{Color, Look};
use crate::venue::{ChannelKind, Venue};

pub use render::RenderPx;

// ------------------------------------------------------------------ schema

/// A pixel pattern (`effect.pattern`).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Pattern {
    // within a bar
    /// Drops fall down every bar with gravity and trails, and splash at the bottom.
    #[default]
    Waterfall,
    /// Matrix drip: glyph streams with a bright head and a long flickering tail.
    Matrix,
    /// Flames rising from the bottom, height following the bass.
    Fire,
    /// Phase-offset sine interference across the canvas, mapped through the palette.
    Plasma,
    /// Plasma folded about the centre bar and the middle of the bars (mirror both ways).
    Kaleido,
    /// Knight Rider: a light bouncing along each bar (up/down) or across the bars (left/right).
    Scanner,
    /// Colour wipes: each period a new colour sweeps over the last (up/down/left/right/out/in).
    Wipe,
    /// Barcode / glitch: random segments, row tears and inversions on a 16th-note clock.
    Barcode,
    /// Two strands twisting across the five bars, the near one brighter.
    Helix,
    /// Step sequencer view: each bar a drum lane (kick, snare, hat…), 16 cells = 16 steps.
    Sequencer,
    /// 5×7 text scrolling up through the bars (`text`).
    Text,
    // across bars
    /// A comet snaking up bar 1, down bar 2, up bar 3 …, tail fading behind.
    Comet,
    /// A ball hopping bar to bar on every kick, gravity arcs, splash on landing, ping-pong.
    Bounce,
    /// Odd/even bars (left/right), top/bottom halves (up/down) or a checkerboard (out) alternate.
    Alternate,
    /// Every kick sends a ring radiating out from the centre across the bars (and wedges).
    Shockwave,
    /// Spectrum: each bar a band (bass … highs), peak dots falling with gravity.
    Spectrum,
    /// Snare sparks: bursts that fly up, arc across bars and fall.
    Sparks,
    /// Lightning: jagged bolts on snares / impacts with flicker and sky flash.
    Lightning,
    // section / transition
    /// Tetris: blocks fall and stack over the cue; full rows clear on the last beat.
    Stack,
    /// Pixels as particles: scattered dust that assembles into the bars (`in`) or dissolves (`out`).
    Particles,
    /// Fill meter for builds: the bars fill bottom to top across the cue, meniscus pulsing.
    Meter,
    // [spatial] spatial families (`spatial/pixel.rs`): segment effects, beat-stepped
    Cascade,
    Rise,
    BarChase,
    BarPairs,
    CentreOut,
    Glitter,
    Vu,
    Scan,
}

impl Pattern {
    pub const ALL: [Pattern; 29] = [
        Pattern::Waterfall,
        Pattern::Matrix,
        Pattern::Fire,
        Pattern::Plasma,
        Pattern::Kaleido,
        Pattern::Scanner,
        Pattern::Wipe,
        Pattern::Barcode,
        Pattern::Helix,
        Pattern::Sequencer,
        Pattern::Text,
        Pattern::Comet,
        Pattern::Bounce,
        Pattern::Alternate,
        Pattern::Shockwave,
        Pattern::Spectrum,
        Pattern::Sparks,
        Pattern::Lightning,
        Pattern::Stack,
        Pattern::Particles,
        Pattern::Meter,
        // [spatial]
        Pattern::Cascade,
        Pattern::Rise,
        Pattern::BarChase,
        Pattern::BarPairs,
        Pattern::CentreOut,
        Pattern::Glitter,
        Pattern::Vu,
        Pattern::Scan,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Pattern::Waterfall => "waterfall",
            Pattern::Matrix => "matrix",
            Pattern::Fire => "fire",
            Pattern::Plasma => "plasma",
            Pattern::Kaleido => "kaleido",
            Pattern::Scanner => "scanner",
            Pattern::Wipe => "wipe",
            Pattern::Barcode => "barcode",
            Pattern::Helix => "helix",
            Pattern::Sequencer => "sequencer",
            Pattern::Text => "text",
            Pattern::Comet => "comet",
            Pattern::Bounce => "bounce",
            Pattern::Alternate => "alternate",
            Pattern::Shockwave => "shockwave",
            Pattern::Spectrum => "spectrum",
            Pattern::Sparks => "sparks",
            Pattern::Lightning => "lightning",
            Pattern::Stack => "stack",
            Pattern::Particles => "particles",
            Pattern::Meter => "meter",
            p => crate::spatial::pixel::name(p).unwrap_or("?"), // [spatial]
        }
    }

    pub fn from_name(s: &str) -> Option<Pattern> {
        Pattern::ALL.iter().copied().find(|p| p.name() == s)
    }
}

/// Direction of travel (pattern-specific; `down` is the default for falling things).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PxDir {
    #[default]
    Down,
    Up,
    Left,
    Right,
    /// From the centre outwards (or: dissolve, for `particles`).
    Out,
    /// From the edges inwards (or: assemble, for `particles`).
    In,
}

fn one() -> f32 {
    1.0
}
fn half() -> f32 {
    0.5
}
fn quarter() -> f32 {
    0.25
}

/// `{"type":"pixel", "pattern":"waterfall", …}`: a per-cell pattern over the cue's group. The
/// cue's own colour / intensity / fades / strobe still apply (its intensity scales the pattern).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PixelFx {
    pub pattern: Pattern,
    /// Palette (1–4 colours). Empty = the cue's `color`, `color_to` (or its complement) and white.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<Color>,
    /// The pattern's period / travel time in beats (fall time, scan period, wipe length …).
    #[serde(default = "one")]
    pub speed_beats: f32,
    #[serde(default)]
    pub direction: PxDir,
    /// How much happens: drops per bar, sparks per hit, glitch density … 0..1.
    #[serde(default = "half")]
    pub density: f32,
    /// Gravity 0..1 (falling things accelerate more; bounce arcs lower).
    #[serde(default = "half")]
    pub gravity: f32,
    /// Trail / afterglow length in beats.
    #[serde(default = "quarter")]
    pub decay: f32,
    /// Mirror about the centre of the rig (two comets, two balls, symmetric waves …).
    #[serde(default, skip_serializing_if = "is_false")]
    pub mirror: bool,
    /// Size of the moving thing (ball, scanner head, ring width), 0..1.
    #[serde(default = "half")]
    pub size: f32,
    /// Background level 0..1 (the palette's first colour at this level behind the pattern).
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub floor: f32,
    /// Variation seed (same seed = same drops / sparks / blocks).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub seed: u32,
    /// `text` pattern: what to scroll (A–Z, 0–9, a few symbols).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Audio events for reactive patterns, beats relative to the cue start. None = the beat grid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub events: Option<PxEvents>,
}

fn is_false(b: &bool) -> bool {
    !*b
}
fn is_zero_f32(x: &f32) -> bool {
    *x == 0.0
}
fn is_zero_u32(x: &u32) -> bool {
    *x == 0
}

impl Default for PixelFx {
    fn default() -> Self {
        PixelFx::new(Pattern::Waterfall)
    }
}

impl PixelFx {
    pub fn new(pattern: Pattern) -> PixelFx {
        PixelFx {
            pattern,
            colors: vec![],
            speed_beats: 1.0,
            direction: PxDir::Down,
            density: 0.5,
            gravity: 0.5,
            decay: 0.25,
            mirror: false,
            size: 0.5,
            floor: 0.0,
            seed: 0,
            text: String::new(),
            events: None,
        }
    }

    /// The pattern's tasteful defaults (gallery, live triggers, generator starting point).
    pub fn preset(pattern: Pattern) -> PixelFx {
        let mut f = PixelFx::new(pattern);
        match pattern {
            Pattern::Waterfall => {
                f.speed_beats = 1.0;
                f.density = 0.45;
                f.decay = 0.35;
            }
            Pattern::Matrix => {
                f.speed_beats = 2.0;
                f.decay = 0.6;
                f.colors = vec![Color::rgb(0, 255, 70), Color::rgb(0, 90, 20), Color::rgb(200, 255, 210)];
            }
            Pattern::Fire => {
                f.speed_beats = 1.0;
                f.colors = vec![Color::rgb(255, 20, 0), Color::rgb(255, 110, 0), Color::rgb(255, 220, 90)];
            }
            Pattern::Plasma | Pattern::Kaleido => f.speed_beats = 8.0,
            Pattern::Scanner => {
                f.speed_beats = 2.0;
                f.size = 0.3;
                f.decay = 0.5;
                f.direction = PxDir::Up;
            }
            Pattern::Wipe => f.speed_beats = 4.0,
            Pattern::Barcode => {
                f.speed_beats = 0.5;
                f.density = 0.4;
            }
            Pattern::Helix => f.speed_beats = 4.0,
            Pattern::Sequencer => f.speed_beats = 0.25,
            Pattern::Text => {
                f.speed_beats = 0.5;
                f.text = "SUMMIT".into();
            }
            Pattern::Comet => {
                f.speed_beats = 1.0;
                f.decay = 1.2;
            }
            Pattern::Bounce => {
                f.size = 0.35;
                f.decay = 0.3;
            }
            Pattern::Alternate => {
                f.direction = PxDir::Left;
                f.speed_beats = 1.0;
                f.decay = 0.1;
            }
            Pattern::Shockwave => {
                f.speed_beats = 1.0;
                f.size = 0.35;
                f.decay = 0.8;
            }
            Pattern::Spectrum => {
                f.colors = vec![Color::rgb(0, 255, 60), Color::rgb(255, 210, 0), Color::rgb(255, 30, 0)];
                f.mirror = true;
                f.direction = PxDir::Up; // levels rise from the floor (down = hanging from the top)
            }
            Pattern::Sparks => {
                f.density = 0.6;
                f.decay = 0.75;
            }
            Pattern::Lightning => {
                f.density = 0.5;
                f.colors = vec![Color::rgb(60, 40, 255), Color::rgb(140, 120, 255), Color::rgb(255, 255, 255)];
            }
            Pattern::Stack => f.speed_beats = 0.5,
            Pattern::Particles => {
                f.direction = PxDir::In;
                f.size = 0.5;
            }
            Pattern::Meter => {
                f.colors = vec![Color::rgb(0, 255, 60), Color::rgb(255, 210, 0), Color::rgb(255, 30, 0)];
                f.direction = PxDir::Up; // fills from the floor
            }
            _ => crate::spatial::pixel::preset(&mut f), // [spatial]
        }
        f
    }
}

/// Audio events for one pixel cue (from the analysis), beats relative to the cue start.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct PxEvents {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kicks: Vec<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub snares: Vec<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hats: Vec<f32>,
    /// Big hits (impacts) for lightning.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub impacts: Vec<f32>,
    /// Per beat from the cue start: [low, mid, high] 0..255, base64 (4 characters per beat).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub bands: String,
}

impl PxEvents {
    /// Band levels (low, mid, high, 0..1) at beat `b` after the cue start, linearly interpolated.
    pub fn bands_at(&self, b: f32) -> Option<[f32; 3]> {
        let n = self.bands.len() / 4;
        if n == 0 {
            return None;
        }
        let x = b.max(0.0);
        let i = (x.floor() as usize).min(n - 1);
        let j = (i + 1).min(n - 1);
        let f = (x - i as f32).clamp(0.0, 1.0);
        let a = b64_triplet(self.bands.as_bytes(), i)?;
        let c = b64_triplet(self.bands.as_bytes(), j)?;
        let mut o = [0.0; 3];
        for k in 0..3 {
            o[k] = (a[k] as f32 + (c[k] as f32 - a[k] as f32) * f) / 255.0;
        }
        Some(o)
    }

    pub fn encode_bands(triplets: &[[u8; 3]]) -> String {
        let mut s = String::with_capacity(triplets.len() * 4);
        for t in triplets {
            let v = ((t[0] as u32) << 16) | ((t[1] as u32) << 8) | t[2] as u32;
            for sh in [18, 12, 6, 0] {
                s.push(B64[((v >> sh) & 63) as usize] as char);
            }
        }
        s
    }
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn b64_val(c: u8) -> Option<u32> {
    Some(match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => return None,
    } as u32)
}

/// The i-th 3-byte group of a base64 string (4 characters), no allocation.
fn b64_triplet(s: &[u8], i: usize) -> Option<[u8; 3]> {
    let q = s.get(i * 4..i * 4 + 4)?;
    let mut v = 0u32;
    for &c in q {
        v = (v << 6) | b64_val(c)?;
    }
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

// ------------------------------------------------------------------ canvas

/// One fixture on the canvas.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FxCell {
    /// Index of its first cell in the flat cell buffer (pixel fixtures only).
    pub cell0: u32,
    /// Cells (> 1 = pixel fixture with per-cell RGB; 0 = single-cell fixture).
    pub cells: u16,
    /// Stage x normalised across the venue, 0..1 (NaN when the venue has no positions).
    pub x: f32,
}

/// Which fixtures are pixel-mapped and where they sit on the canvas.
#[derive(Clone, Debug, Default)]
pub struct PixelMap {
    pub fx: Vec<FxCell>,
    /// Total cells over pixel fixtures.
    pub ncells: usize,
}

/// A fixture is pixel-mapped when it has more than one cell and red/green/blue for each.
pub fn is_pixel_fixture(f: &crate::venue::Fixture) -> bool {
    if f.cells <= 1 {
        return false;
    }
    let mut seen = vec![0u8; f.cells as usize];
    for c in &f.channels {
        let bit = match c.kind {
            ChannelKind::Red => 1,
            ChannelKind::Green => 2,
            ChannelKind::Blue => 4,
            _ => 0,
        };
        if let Some(s) = seen.get_mut(c.cell as usize) {
            *s |= bit;
        }
    }
    seen.iter().all(|&s| s == 7)
}

impl PixelMap {
    pub fn new(venue: &Venue) -> PixelMap {
        let xs: Vec<f32> = venue.fixtures.iter().filter_map(|f| f.position.map(|p| p[0])).collect();
        let (lo, hi) = xs.iter().fold((f32::MAX, f32::MIN), |(a, b), &x| (a.min(x), b.max(x)));
        let span = hi - lo;
        let mut n = 0usize;
        let fx = venue
            .fixtures
            .iter()
            .map(|f| {
                let x = match f.position {
                    Some(p) if span > 1e-3 => (p[0] - lo) / span,
                    _ => f32::NAN,
                };
                if is_pixel_fixture(f) {
                    let c = FxCell { cell0: n as u32, cells: f.cells, x };
                    n += f.cells as usize;
                    c
                } else {
                    FxCell { cell0: 0, cells: 0, x }
                }
            })
            .collect();
        PixelMap { fx, ncells: n }
    }

    pub fn has_pixels(&self) -> bool {
        self.ncells > 0
    }

    /// The cells of fixture `fi` in a flat buffer (empty for single-cell fixtures).
    pub fn range(&self, fi: usize) -> std::ops::Range<usize> {
        match self.fx.get(fi) {
            Some(c) if c.cells > 1 => c.cell0 as usize..c.cell0 as usize + c.cells as usize,
            _ => 0..0,
        }
    }
}

// ------------------------------------------------------------------ fixture-level fallback

thread_local! {
    static RAW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Evaluate with pixel cues giving their raw base look (no fallback pattern): the renderer's
/// per-cell pass needs the cue's colour / envelope / strobe before the pattern.
pub(crate) fn raw<R>(f: impl FnOnce() -> R) -> R {
    RAW.with(|r| r.set(true));
    let out = f();
    RAW.with(|r| r.set(false));
    out
}

/// Inside [`raw`]: effects the pixel pass draws itself give their base look.
pub(crate) fn is_raw() -> bool {
    RAW.with(|r| r.get())
}

/// A pixel cue at fixture level (`eval_cue`; scenes, thumbnails, `sample_rig`): the mean of the
/// fixture's column of the pattern, fixture `idx` of `n` spread evenly across the canvas.
pub fn fallback(fx: &PixelFx, b: f32, len: f32, beat: f64, idx: usize, n: usize, base: Look) -> Look {
    if RAW.with(|r| r.get()) {
        return base;
    }
    let mut fr = effects::Frame::blank();
    effects::prepare_into(&mut fr, fx, &effects::Ctx { b, len, beat }, &base, n, 16);
    let x = if n > 1 { idx as f32 / (n - 1) as f32 } else { 0.5 };
    emitted_to_look(render::column_mean(fx, &fr, x, idx, n), &base)
}

// ------------------------------------------------------------------ colour helpers

/// Emitted light (0..1 per r,g,b; may exceed 1) → a Look (colour at full, intensity = peak).
pub fn emitted_to_look(e: [f32; 3], base: &Look) -> Look {
    let m = e[0].max(e[1]).max(e[2]);
    if m <= 1e-4 {
        return Look { color: base.color, intensity: 0.0 };
    }
    let k = 255.0 / m;
    Look { color: [e[0] * k, e[1] * k, e[2] * k, 0.0, 0.0, 0.0], intensity: m.min(1.0) * base.intensity }
}

/// Summary of a fixture's cells for its dimmer and the UI: peak intensity, intensity-weighted colour.
pub fn summarize(cells: &[Look]) -> Look {
    let mut imax = 0.0f32;
    let mut col = [0.0f32; 6];
    let mut wsum = 0.0f32;
    for c in cells {
        imax = imax.max(c.intensity);
        for k in 0..6 {
            col[k] += c.color[k] * c.intensity;
        }
        wsum += c.intensity;
    }
    if wsum > 0.0 {
        for v in col.iter_mut() {
            *v /= wsum;
        }
    }
    Look { color: col, intensity: imax }
}

// ------------------------------------------------------------------ catalog (UI)

/// One pattern for the gallery / live pads: names, group, one-liner, defaults.
#[derive(Serialize, Clone, Debug)]
pub struct CatalogEntry {
    pub pattern: &'static str,
    pub label: &'static str,
    pub label_ja: &'static str,
    /// "within" | "across" | "audio" | "section"
    pub group: &'static str,
    pub about: &'static str,
    pub about_ja: &'static str,
    /// What it listens to: "grid", "kicks", "snares", "bands", "progress".
    pub reacts: &'static str,
    pub defaults: PixelFx,
}

pub fn catalog() -> Vec<CatalogEntry> {
    use Pattern::*;
    let e = |p: Pattern, label, label_ja, group, about, about_ja, reacts| CatalogEntry { pattern: p.name(), label, label_ja, group, about, about_ja, reacts, defaults: PixelFx::preset(p) };
    vec![
        e(Waterfall, "Waterfall", "滝", "within", "Drops fall with gravity and splash at the bottom", "重力で落ちる雫が下で弾ける", "grid"),
        e(Matrix, "Matrix drip", "マトリックス", "within", "Glyph streams with bright heads and flickering tails", "明るい先頭とちらつく尾の文字列", "grid"),
        e(Fire, "Fire", "炎", "within", "Flames rise from the floor; the bass makes them taller", "床から炎、低音で高く", "bands"),
        e(Plasma, "Plasma", "プラズマ", "within", "Slow sine interference rolling through the palette", "パレットを流れる正弦波の干渉", "grid"),
        e(Kaleido, "Kaleidoscope", "万華鏡", "within", "Plasma mirrored about the centre bar and mid-height", "中央と中間で鏡像のプラズマ", "grid"),
        e(Scanner, "Scanner", "スキャナー", "within", "Knight Rider: a light bouncing along each bar", "ナイトライダー：バーの中を往復する光", "grid"),
        e(Wipe, "Wipe", "ワイプ", "section", "Each period a new colour sweeps over the last", "周期ごとに新しい色が塗り替える", "grid"),
        e(Barcode, "Barcode glitch", "バーコード", "within", "Random segments, tears and inversions on 16ths", "16分で変わるランダムな区切りと乱れ", "grid"),
        e(Helix, "DNA helix", "二重らせん", "across", "Two strands twisting across the bars", "バーをまたいでねじれる2本の鎖", "grid"),
        e(Sequencer, "Step sequencer", "ステップシーケンサー", "audio", "Each bar a drum lane, 16 cells = 16 steps, playhead running", "各バーがドラムのレーン、16セル＝16ステップ", "kicks"),
        e(Text, "Text scroll", "テキスト", "within", "Letters scroll up through the five bars", "5本のバーを文字が流れる", "grid"),
        e(Comet, "Comet", "彗星", "across", "A comet snakes up one bar and down the next", "バーを上り下りする彗星", "grid"),
        e(Bounce, "Bounce", "バウンド", "across", "A ball hops bar to bar on every kick", "キックごとにバーからバーへ跳ねるボール", "kicks"),
        e(Alternate, "Alternate", "交互", "across", "Odd/even bars, halves or a checkerboard trade places", "奇数偶数・上下・市松が入れ替わる", "grid"),
        e(Shockwave, "Shockwave", "衝撃波", "audio", "Every kick sends a ring out from the centre", "キックごとに中央から輪が広がる", "kicks"),
        e(Spectrum, "Spectrum", "スペクトラム", "audio", "Each bar a band, bass in the middle, peaks falling", "各バーが帯域、中央が低音、ピークが落ちる", "bands"),
        e(Sparks, "Snare sparks", "スネアの火花", "audio", "Sparks burst on the snare, arc across bars and fall", "スネアで火花が散り、弧を描いて落ちる", "snares"),
        e(Lightning, "Lightning", "稲妻", "audio", "Jagged bolts with flicker and a sky flash", "ちらつきと空の閃光を伴う稲妻", "snares"),
        e(Stack, "Tetris stack", "テトリス", "section", "Blocks fall and stack over the phrase; rows clear at the end", "フレーズでブロックが積もり最後に消える", "progress"),
        e(Particles, "Particles", "パーティクル", "section", "Dust assembles into the bars on the drop (or dissolves)", "ドロップで粒子が集まる（または散る）", "progress"),
        e(Meter, "Fill meter", "メーター", "section", "The bars fill up across a build, meniscus pulsing on the beat", "ビルドでバーが満ちていく", "progress"),
    ]
    .into_iter()
    .chain(crate::spatial::pixel::catalog()) // [spatial]
    .collect()
}

/// Effect length a gallery preview / live trigger uses when none is given (beats).
pub fn default_len(p: Pattern) -> f32 {
    match p {
        Pattern::Stack => 32.0,
        Pattern::Particles | Pattern::Meter => 16.0,
        Pattern::Wipe => 16.0,
        _ => 16.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bands_roundtrip() {
        let t = vec![[0u8, 128, 255], [255, 0, 10], [7, 7, 7]];
        let s = PxEvents::encode_bands(&t);
        assert_eq!(s.len(), 12);
        let e = PxEvents { bands: s, ..Default::default() };
        let a = e.bands_at(0.0).unwrap();
        assert!((a[1] - 128.0 / 255.0).abs() < 1e-4);
        let m = e.bands_at(0.5).unwrap();
        assert!((m[0] - 127.5 / 255.0).abs() < 1e-3);
        assert_eq!(e.bands_at(9.0).unwrap()[0], 7.0 / 255.0);
    }

    #[test]
    fn pixel_fx_json() {
        let f = PixelFx::preset(Pattern::Bounce);
        let e = crate::show::Effect::Pixel(Box::new(f.clone()));
        let s = serde_json::to_string(&e).unwrap();
        assert!(s.contains("\"type\":\"pixel\"") && s.contains("\"pattern\":\"bounce\""), "{s}");
        let back: crate::show::Effect = serde_json::from_str(&s).unwrap();
        assert_eq!(back, e);
        let min: crate::show::Effect = serde_json::from_str(r#"{"type":"pixel","pattern":"fire"}"#).unwrap();
        match min {
            crate::show::Effect::Pixel(p) => assert_eq!(p.pattern, Pattern::Fire),
            _ => panic!(),
        }
    }
}
