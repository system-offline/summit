//! The generator pass for batch-2 blocks (`generate::generate_with` calls [`apply`] after batch 1's
//! `blocks::compose::apply`). Every block is opt-in per style through `GenParams.blocks2` (and
//! `GenParams.emotion` for B2-12); with all of them off this pass changes nothing, so existing
//! styles keep their output byte for byte. Defaults: the classic styles keep everything off,
//! `restraint` turns on 11, 12, 13, 14 and 18; [`suggested`] lists what each style would use
//! (the Generate sheet offers it in one click). 19 and 20 stay opt-in everywhere until they've
//! been judged in the room (Lighting › Perception test).
//!
//! Each block that fires appends its reason to the section's `why` and records a batch-1
//! [`BlockSpan`](crate::blocks::BlockSpan) (timeline lane), so the "why" view and the lanes show it.
//!
//! Order: 12 recolours → 11 copies first-occurrence looks onto returns → 18 / 16 / 17 / 19 replace
//! the looks of the sections they take → 15 adds texture masks → 20 / 13 add override tracks on top
//! → 14 sets section levels.

use serde::{Deserialize, Serialize};

use super::*;
use crate::analysis::Analysis;
use crate::blocks::{BlockSpan, WaveParams};
use crate::generate::GenParams;
use crate::show::{Color, Cue, Effect, GroupTrack, SectionKind, Show};
use summit_analysis::dramaturgy::{motif_letter, SectionTraits};

// ------------------------------------------------------------------ parameters

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Leitmotif {
    pub on: bool,
    /// 0 = a return gets the identical look; ½ = same look, lifted on the last return; 1 = same
    /// palette, a new look.
    pub variation: f32,
    /// Minimum similarity (0..1) to the first occurrence for a return to count.
    pub min_similarity: f32,
}
impl Default for Leitmotif {
    fn default() -> Self {
        Leitmotif { on: false, variation: 0.3, min_similarity: 0.6 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct EmotionalTemperature {
    /// Strength lives in `GenParams.emotion` (0 = off); this only bounds the key clarity needed.
    pub min_clarity: f32,
}
impl Default for EmotionalTemperature {
    fn default() -> Self {
        EmotionalTemperature { min_clarity: 0.35 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct ListeningDark {
    pub on: bool,
    /// Longest darkness (bars); longer passages go dark for their last 8 bars.
    pub max_bars: f32,
    /// Level of the one ember (centre bar) that keeps the room from vanishing (0 = none).
    pub ember: f32,
}
impl Default for ListeningDark {
    fn default() -> Self {
        ListeningDark { on: false, max_bars: 16.0, ember: 0.02 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Pianissimo {
    pub on: bool,
    /// Level of the held-back first drop (5–15 %; the hardware floor is untested).
    pub level: f32,
    /// Also hold back a single drop (deep / minimal tracks) at `single_level`.
    pub single_drop: bool,
    pub single_level: f32,
}
impl Default for Pianissimo {
    fn default() -> Self {
        Pianissimo { on: false, level: 0.12, single_drop: false, single_level: 0.3 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct TimbreLight {
    pub on: bool,
    /// Grain depth at full noisiness (0..1).
    pub grain: f32,
    /// Filter sweeps move the colour temperature.
    pub temperature: bool,
    pub warm_k: f32,
    pub cool_k: f32,
}
impl Default for TimbreLight {
    fn default() -> Self {
        TimbreLight { on: false, grain: 0.35, temperature: true, warm_k: 2400.0, cool_k: 9000.0 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct PhysicsBody {
    pub on: bool,
    /// Velocity loss per beat (higher = the body stops sooner).
    pub friction: f32,
    /// Kick impulse (positions per beat).
    pub impulse: f32,
    /// Bounce at the ends (0 = dead stop, 1 = perfect bounce).
    pub restitution: f32,
    /// Body width (fraction of the group).
    pub width: f32,
}
impl Default for PhysicsBody {
    fn default() -> Self {
        PhysicsBody { on: false, friction: 1.6, impulse: 0.9, restitution: 0.7, width: 0.25 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct DataScroll {
    pub on: bool,
    /// Fade of a lit bit across its step (0 = hard).
    pub decay: f32,
    /// Wedges in the palette's main colour, bars in its contrast (else stark white).
    pub colour_by_source: bool,
}
impl Default for DataScroll {
    fn default() -> Self {
        DataScroll { on: false, decay: 0.5, colour_by_source: false }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Ganzfeld {
    pub on: bool,
    /// Shortest quiet passage it takes (bars).
    pub min_bars: f32,
    /// Colour change per minute (OKLab ΔE; ~0.02 is just noticeable side by side).
    pub drift_per_min: f32,
}
impl Default for Ganzfeld {
    fn default() -> Self {
        Ganzfeld { on: false, min_bars: 24.0, drift_per_min: 0.12 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Contrast {
    pub on: bool,
    /// Level of the fixed bars.
    pub bar_level: f32,
    /// Most sections per track.
    pub max_sections: u32,
}
impl Default for Contrast {
    fn default() -> Self {
        Contrast { on: false, bar_level: 0.4, max_sections: 2 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Afterimage {
    pub on: bool,
    /// Longest adaptation hold (s); at least 20 s are needed.
    pub adapt_s: f32,
    /// Level of the neutral release (40–70 %; full bleaches the effect).
    pub release_level: f32,
    /// Release to dark grey instead of white (stronger afterimage, less energy).
    pub grey: bool,
}
impl Default for Afterimage {
    fn default() -> Self {
        Afterimage { on: false, adapt_s: 32.0, release_level: 0.55, grey: false }
    }
}

/// `GenParams.blocks2`: batch-2 blocks, each on/off with its parameters.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Blocks2Params {
    pub leitmotif: Leitmotif,
    pub emotional_temperature: EmotionalTemperature,
    pub listening_dark: ListeningDark,
    pub pianissimo: Pianissimo,
    pub timbre_light: TimbreLight,
    pub physics_body: PhysicsBody,
    pub data_scroll: DataScroll,
    pub ganzfeld: Ganzfeld,
    pub contrast: Contrast,
    pub afterimage: Afterimage,
}

impl Blocks2Params {
    /// What `restraint` turns on (B2-11, 12 via `emotion`, 13, 14, 18).
    pub fn restraint() -> Blocks2Params {
        let mut b = Blocks2Params::default();
        b.leitmotif.on = true;
        b.leitmotif.variation = 0.2;
        b.listening_dark.on = true;
        b.pianissimo.on = true;
        b.ganzfeld.on = true;
        b
    }

    pub fn any_on(&self) -> bool {
        self.leitmotif.on
            || self.listening_dark.on
            || self.pianissimo.on
            || self.timbre_light.on
            || self.physics_body.on
            || self.data_scroll.on
            || self.ganzfeld.on
            || self.contrast.on
            || self.afterimage.on
    }

    /// Turn a block on/off by id (UI "use suggested").
    pub fn set(&mut self, id: &str, on: bool) {
        match id {
            "leitmotif" => self.leitmotif.on = on,
            "listening_dark" => self.listening_dark.on = on,
            "pianissimo" => self.pianissimo.on = on,
            "timbre_light" => self.timbre_light.on = on,
            "physics_body" => self.physics_body.on = on,
            "data_scroll" => self.data_scroll.on = on,
            "ganzfeld" => self.ganzfeld.on = on,
            "contrast" => self.contrast.on = on,
            "afterimage" => self.afterimage.on = on,
            _ => {}
        }
    }
}

/// Emotion strength the restraint style uses.
pub const RESTRAINT_EMOTION: f32 = 0.5;

/// Blocks each style would use (ids as in [`catalog`]; "emotional_temperature" = `emotion` 0.5).
/// Not on by default in the classic styles (their output stays unchanged); the Generate sheet
/// offers them as "Suggested".
pub fn suggested(style: &str) -> &'static [&'static str] {
    match style {
        "club" => &["leitmotif", "emotional_temperature", "timbre_light", "physics_body", "data_scroll", "pianissimo"],
        "chill" => &["leitmotif", "emotional_temperature", "listening_dark", "ganzfeld", "physics_body"],
        "party" => &["leitmotif"],
        "big_room" => &["leitmotif", "timbre_light"],
        "restraint" => &["leitmotif", "emotional_temperature", "listening_dark", "pianissimo", "ganzfeld"],
        _ => &[],
    }
}

/// Apply a style's suggestions to params (UI "Use suggested").
pub fn use_suggested(p: &mut GenParams) {
    for id in suggested(&p.style) {
        if *id == "emotional_temperature" {
            p.emotion = p.emotion.max(0.5);
        } else {
            p.blocks2.set(id, true);
        }
    }
    if p.style == "party" {
        p.blocks2.leitmotif.variation = 0.7;
    }
}

// ------------------------------------------------------------------ context

struct Ctx<'a> {
    a: &'a Analysis,
    p: &'a GenParams,
    /// Show beat of analysis beat index 0.
    beat0: f64,
    /// Show span per analysis section (same index), None when the show's sections don't map.
    spans: Vec<(f64, f64)>,
    primary: Option<usize>,
    secondary: Option<usize>,
    notes: Vec<String>,
    /// Sections whose look a block replaced (later blocks leave them alone).
    taken: Vec<bool>,
}

impl Ctx<'_> {
    fn sb(&self, idx: usize) -> f64 {
        self.beat0 + idx as f64
    }
    /// Show beat of a track time (s).
    fn beat_of(&self, t: f64) -> f64 {
        self.a.beat_at(t) + self.beat0
    }
}

fn why(show: &mut Show, si: usize, text: String) {
    if let Some(s) = show.sections.get_mut(si) {
        if s.why.is_empty() {
            s.why = text;
        } else {
            s.why = format!("{} · {}", s.why, text);
        }
    }
}

fn lane(show: &mut Show, block: &str, start: f64, end: f64, why: String) {
    show.blocks.push(BlockSpan { block: block.into(), start, end, why });
}

fn new_cue(start: f64, end: f64, color: Color, intensity: f32, effect: Option<Effect>) -> Cue {
    Cue { start, end, color, intensity: intensity.clamp(0.0, 1.0), effect, ..Default::default() }
}

/// Remove [a, b) from a track (cues cut at the edges, ramps re-based).
fn clear(tr: &mut GroupTrack, a: f64, b: f64) {
    let mut out = Vec::with_capacity(tr.cues.len());
    for c in &tr.cues {
        if c.end <= a || c.start >= b {
            out.push(c.clone());
            continue;
        }
        if let Some(l) = crate::edit::slice_cue(c, f64::NEG_INFINITY, a) {
            out.push(l);
        }
        if let Some(r) = crate::edit::slice_cue(c, b, f64::INFINITY) {
            out.push(r);
        }
    }
    tr.cues = out;
}

fn sort(tr: &mut GroupTrack) {
    tr.cues.sort_by(|x, y| x.start.total_cmp(&y.start));
}

/// Replace [a, b) of a track with `cues`.
fn replace(show: &mut Show, ti: Option<usize>, a: f64, b: f64, cues: Vec<Cue>) {
    if let Some(tr) = ti.and_then(|i| show.tracks.get_mut(i)) {
        clear(tr, a, b);
        tr.cues.extend(cues);
        sort(tr);
    }
}

/// The colour and level the generator gave a track at the start of [a, b) (first lit cue).
fn look_in(show: &Show, ti: Option<usize>, a: f64, b: f64) -> Option<(Color, f32)> {
    let tr = show.tracks.get(ti?)?;
    tr.cues.iter().filter(|c| c.end > a && c.start < b && c.intensity > 0.01).map(|c| (c.color, c.intensity)).next()
}

/// Colours used by a track in [a, b) in order of first appearance (cue colour + effect colours).
fn colours_in(show: &Show, ti: Option<usize>, a: f64, b: f64) -> Vec<Color> {
    let mut v: Vec<Color> = vec![];
    let Some(tr) = ti.and_then(|i| show.tracks.get(i)) else { return v };
    for c in tr.cues.iter().filter(|c| c.end > a && c.start < b) {
        let mut push = |x: Color| {
            if !v.contains(&x) {
                v.push(x)
            }
        };
        push(c.color);
        if let Some(t) = c.color_to {
            push(t);
        }
        if let Some(Effect::Chase { colors, .. }) | Some(Effect::Alternate { colors, .. }) | Some(Effect::Motif(crate::motif::MotifFx { colors, .. })) | Some(Effect::Motion(crate::motion::MotionFx { colors, .. })) = &c.effect {
            for &x in colors {
                push(x);
            }
        }
    }
    v
}

/// Every colour in a cue (base, fade target, effect colours) through `f`.
fn map_cue_colours(c: &mut Cue, f: &dyn Fn(Color) -> Color) {
    c.color = f(c.color);
    if let Some(t) = c.color_to {
        c.color_to = Some(f(t));
    }
    if let Some(Effect::Chase { colors, .. }) | Some(Effect::Alternate { colors, .. }) | Some(Effect::Motif(crate::motif::MotifFx { colors, .. })) | Some(Effect::Motion(crate::motion::MotionFx { colors, .. })) = &mut c.effect {
        for x in colors.iter_mut() {
            *x = f(*x);
        }
    }
}

// ------------------------------------------------------------------ entry point

/// Compose the enabled batch-2 blocks into a generated show (no-op when none is on).
pub fn apply(a: &Analysis, p: &GenParams, show: &mut Show) {
    let b = &p.blocks2;
    if !b.any_on() && p.emotion <= 0.0 {
        return;
    }
    if show.sections.len() != a.sections.len() || a.sections.is_empty() {
        return;
    }
    let spans: Vec<(f64, f64)> = show.sections.iter().map(|s| (s.start, s.end)).collect();
    let taken: Vec<bool> = spans
        .iter()
        .map(|&(a0, a1)| {
            show.blocks.iter().any(|b| {
                matches!(b.block.as_str(), "house" | "note_lights" | "single_source" | "slow_sheet" | "zoetrope")
                    && b.start < a1 - 1e-6
                    && b.end > a0 + 1e-6
            })
        })
        .collect();
    let primary = show.tracks.iter().position(|t| t.group == p.primary_group);
    let secondary = show.tracks.iter().position(|t| t.group == p.secondary_group);
    let mut cx = Ctx { a, p, beat0: -(a.downbeat_phase as f64), spans, primary, secondary, notes: vec![], taken };
    let have_traits = a.traits.len() == a.sections.len();
    if !have_traits {
        show.meta.notes.push("batch-2 blocks need a fresh analysis (motif, mode, timbre): regenerate the show".into());
    }
    if have_traits && p.emotion > 0.0 {
        emotional_temperature(&mut cx, show);
    }
    if have_traits && b.leitmotif.on {
        leitmotif(&mut cx, show);
    }
    if have_traits && b.ganzfeld.on {
        ganzfeld(&mut cx, show);
    }
    if b.contrast.on {
        contrast(&mut cx, show);
    }
    if have_traits && (b.data_scroll.on || b.physics_body.on) {
        scroll_and_body(&mut cx, show);
    }
    if have_traits && b.timbre_light.on {
        timbre_light(&mut cx, show);
    }
    if b.afterimage.on {
        afterimage(&mut cx, show);
    }
    if have_traits && b.listening_dark.on {
        listening_dark(&mut cx, show);
    }
    if b.pianissimo.on {
        pianissimo(&mut cx, show);
    }
    show.meta.notes.append(&mut cx.notes);
    show.blocks.sort_by(|x, y| x.start.total_cmp(&y.start));
}

// ------------------------------------------------------------------ B2-12 Emotional Temperature

fn rgb_hsv(c: Color) -> (f32, f32, f32) {
    let (r, g, b) = (c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0);
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let d = mx - mn;
    let h = if d <= 1e-6 {
        0.0
    } else if mx == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if mx == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    (h, if mx > 0.0 { d / mx } else { 0.0 }, mx)
}

fn hsv_rgb(h: f32, s: f32, v: f32) -> Color {
    let h = h.rem_euclid(1.0) * 6.0;
    let i = h.floor();
    let f = h - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    let (r, g, b) = match i as i32 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    let u = |x: f32| (x * 255.0).round().clamp(0.0, 255.0) as u8;
    Color::rgb(u(r), u(g), u(b))
}

/// Move hue `h` toward `target` by `amt` (0..1 of the shorter way round).
fn hue_towards(h: f32, target: f32, amt: f32) -> f32 {
    let mut d = (target - h).rem_euclid(1.0);
    if d > 0.5 {
        d -= 1.0;
    }
    h + d * amt.clamp(0.0, 1.0)
}

/// Valence −1 (minor, slow) … +1 (major, fast): Palmer et al.'s music → colour direction.
pub fn valence(t: &SectionTraits, bpm: f64) -> f32 {
    (0.75 * t.mode + 0.25 * ((bpm as f32 - 118.0) / 12.0).clamp(-1.0, 1.0)).clamp(-1.0, 1.0)
}

/// A colour shifted by valence v and tension at strength e (whites: along the warm–cool axis).
pub fn emotional_colour(c: Color, v: f32, tension: f32, e: f32) -> Color {
    if c == Color::BLACK {
        return c;
    }
    let (h, s, val) = rgb_hsv(c);
    let warm_h = 0.11; // amber / yellow
    let cool_h = 0.58; // blue / cyan
    if s < 0.12 {
        // a white: warmer or cooler (the wedges' W/A do the warm end)
        let k = if v >= 0.0 { 6500.0 - 3300.0 * v * e } else { 6500.0 + 3000.0 * -v * e };
        let kc = Color::kelvin(k);
        let m = |x: u8, y: u8| ((x as f32) + (y as f32 * val - x as f32) * (0.6 * e * v.abs())).round().clamp(0.0, 255.0) as u8;
        return Color { r: m(c.r, kc.r), g: m(c.g, kc.g), b: m(c.b, kc.b), ..c };
    }
    // never greyer: a greyed red is pink. Minor is cooler and a little dimmer, tension dimmer; and a red stays red
    // (on its way to blue it would pass through pink)
    let red = s > 0.7 && !(0.045..=0.955).contains(&h);
    let h2 = if red && v < 0.0 { h } else { hue_towards(h, if v >= 0.0 { warm_h } else { cool_h }, 0.45 * e * v.abs()) };
    let s2 = (s * (1.0 + 0.15 * e * v.max(0.0))).clamp(0.05, 1.0);
    let v2 = (val * (1.0 + e * (0.12 * v - 0.12 * tension.max(0.0)))).clamp(0.0, 1.0);
    let mut o = hsv_rgb(h2, s2, v2);
    o.w = c.w;
    o.a = c.a;
    o.uv = c.uv;
    o
}

fn emotional_temperature(cx: &mut Ctx, show: &mut Show) {
    let e = cx.p.emotion.clamp(0.0, 1.0);
    let min_clarity = cx.p.blocks2.emotional_temperature.min_clarity;
    let n = cx.a.sections.len();
    // sections without a clear key (drums only) take the nearest clear neighbour's mood
    let clear: Vec<Option<usize>> = (0..n)
        .map(|i| {
            let ok = |j: usize| cx.a.traits[j].key_clarity >= min_clarity;
            if ok(i) {
                return Some(i);
            }
            (1..n).find_map(|d| [i.checked_sub(d), Some(i + d).filter(|&j| j < n)].into_iter().flatten().find(|&j| ok(j)))
        })
        .collect();
    for si in 0..n {
        let Some(src) = clear[si] else { continue };
        let t = cx.a.traits[src].clone();
        let v = valence(&t, cx.a.bpm);
        let (a0, a1) = cx.spans[si];
        for ti in [cx.primary, cx.secondary].into_iter().flatten() {
            for c in show.tracks[ti].cues.iter_mut().filter(|c| c.start >= a0 - 1e-9 && c.start < a1) {
                map_cue_colours(c, &|x| emotional_colour(x, v, t.tension, e));
            }
        }
        let mood = if t.mode > 0.2 {
            "major"
        } else if t.mode < -0.2 {
            "minor"
        } else {
            "modal"
        };
        let dir = if v > 0.15 {
            "warmer, richer"
        } else if v < -0.15 {
            "cooler, a little dimmer"
        } else {
            "neutral"
        };
        let borrowed = if src != si { " (no clear key: neighbour's mood)" } else { "" };
        let tense = if t.tension > 0.5 { ", tense → dimmer" } else { "" };
        let text = format!("emotional temperature: {mood}, key clarity {:.0} %{borrowed} → {dir}{tense}", t.key_clarity * 100.0);
        why(show, si, text.clone());
        lane(show, "emotional_temperature", a0, a1, text);
    }
}

// ------------------------------------------------------------------ B2-11 Leitmotif

fn leitmotif(cx: &mut Ctx, show: &mut Show) {
    let lm = cx.p.blocks2.leitmotif.clone();
    let n = cx.a.sections.len();
    let mut first: std::collections::BTreeMap<u8, usize> = Default::default();
    let mut last: std::collections::BTreeMap<u8, usize> = Default::default();
    let mut count: std::collections::BTreeMap<u8, usize> = Default::default();
    for si in 0..n {
        let t = &cx.a.traits[si];
        first.entry(t.motif).or_insert(si);
        last.insert(t.motif, si);
        *count.entry(t.motif).or_insert(0) += 1;
    }
    // a loop-based tool track is one motif throughout: nothing to recall (a no-op)
    let biggest = count.values().copied().max().unwrap_or(0);
    let one_motif = n >= 4 && biggest * 10 >= n * 7;
    if one_motif {
        cx.notes.push(format!("leitmotif: {biggest} of {n} sections are the same music (a loop-based track): looks not repeated"));
    }
    for si in 0..n {
        let t = cx.a.traits[si].clone();
        let (a0, a1) = cx.spans[si];
        let letter = motif_letter(t.motif);
        show.marks.push(SectionMark { start: a0, end: a1, motif: Some(t.motif), occurrence: Some(t.occurrence), level: 1.0 });
        if one_motif {
            continue;
        }
        let f = t.echo_of.map(|x| x as usize).filter(|&x| x < si).unwrap_or(first[&t.motif]);
        if first[&t.motif] == si {
            let returns = (si + 1..n).filter(|&j| cx.a.traits[j].motif == t.motif).count();
            if returns > 0 {
                why(show, si, format!("motif {letter}: first heard here (returns {returns}×)"));
            }
            continue;
        }
        let label_f = show.sections[f].label.clone();
        if summit_analysis::dramaturgy::kind_class(cx.a.sections[f].kind) != summit_analysis::dramaturgy::kind_class(cx.a.sections[si].kind) {
            why(show, si, format!("motif {letter} ({}): the music of {label_f} returns in another role, keeps its own look", t.occurrence));
            continue;
        }
        if t.similarity < lm.min_similarity {
            why(show, si, format!("motif {letter} ({}): too loose a match ({:.0} %) to repeat {label_f}'s look", t.occurrence, t.similarity * 100.0));
            continue;
        }
        let (f0, f1) = cx.spans[f];
        // the first occurrence must have a look to give (a dark intro has none)
        let lit: f64 = cx
            .primary
            .map(|ti| show.tracks[ti].cues.iter().filter(|c| c.intensity > 0.01).map(|c| (c.end.min(f1) - c.start.max(f0)).max(0.0)).sum())
            .unwrap_or(0.0);
        if lit < 0.5 * (f1 - f0) {
            why(show, si, format!("motif {letter} ({}): {label_f} was mostly dark, keeps its own look", t.occurrence));
            continue;
        }
        let ord = ordinal(t.occurrence);
        // [motif] the motif's grammar already repeats the look (and escalates returning drops):
        // the recall is the motif's, nothing copied over it
        if let Some(v) = show.motif.as_ref().and_then(|m| m.sections.get(si)).map(|v| v.label.clone()) {
            let text = format!("returns as motif {letter} ({ord} time, {:.0} % alike): {label_f}'s motif again — {v}", t.similarity * 100.0);
            why(show, si, text.clone());
            lane(show, "leitmotif", a0, a1, text);
            continue;
        }
        if lm.variation >= 0.67 {
            // same palette, a new look: recolour this section's cues with the first's colours
            for ti in [cx.primary, cx.secondary].into_iter().flatten() {
                let from = colours_in(show, Some(ti), f0, f1);
                let to = colours_in(show, Some(ti), a0, a1);
                if from.is_empty() {
                    continue;
                }
                let map: Vec<(Color, Color)> = to.iter().enumerate().map(|(i, &c)| (c, from[i % from.len()])).collect();
                for c in show.tracks[ti].cues.iter_mut().filter(|c| c.start >= a0 - 1e-9 && c.start < a1) {
                    map_cue_colours(c, &|x| map.iter().find(|m| m.0 == x).map(|m| m.1).unwrap_or(x));
                }
            }
            let text = format!("returns as motif {letter} ({ord} time): {label_f}'s palette, a new look");
            why(show, si, text.clone());
            lane(show, "leitmotif", a0, a1, text);
            continue;
        }
        // copy the first occurrence's cues (repeated to fill a longer return)
        let len = f1 - f0;
        for ti in [cx.primary, cx.secondary].into_iter().flatten() {
            let src: Vec<Cue> = show.tracks[ti].cues.iter().filter_map(|c| crate::edit::slice_cue(c, f0, f1)).collect();
            let mut out = vec![];
            let mut off = a0;
            while off < a1 - 1e-9 && len > 0.0 {
                for c in &src {
                    let mut s = c.clone();
                    s.start += off - f0;
                    s.end += off - f0;
                    if let Some(s) = crate::edit::slice_cue(&s, off, a1) {
                        out.push(s);
                    }
                }
                off += len;
            }
            replace(show, Some(ti), a0, a1, out);
        }
        // the last return may intensify: same look, higher level, bars brought up
        let reprise = lm.variation >= 0.34 && last[&t.motif] == si;
        if reprise {
            for (ti, lift) in [(cx.primary, 1.15f32), (cx.secondary, 1.4)] {
                if let Some(tr) = ti.and_then(|i| show.tracks.get_mut(i)) {
                    for c in tr.cues.iter_mut().filter(|c| c.start >= a0 - 1e-9 && c.start < a1) {
                        c.intensity = (c.intensity * lift).max(if c.intensity > 0.0 { 0.35 } else { 0.0 }).min(1.0);
                        if let Some(x) = c.intensity_to.as_mut() {
                            *x = (*x * lift).min(1.0);
                        }
                    }
                }
            }
        }
        let text = format!(
            "returns as motif {letter} ({ord} time, {:.0} % alike): {label_f}'s look{}",
            t.similarity * 100.0,
            if reprise { ", lifted for the reprise" } else { "" }
        );
        why(show, si, text.clone());
        lane(show, "leitmotif", a0, a1, text);
    }
}

fn ordinal(n: u8) -> String {
    match n {
        1 => "1st".into(),
        2 => "2nd".into(),
        3 => "3rd".into(),
        k => format!("{k}th"),
    }
}

// ------------------------------------------------------------------ B2-18 Ganzfeld Drift

fn quiet(cx: &Ctx, si: usize) -> bool {
    let s = &cx.a.sections[si];
    let t = &cx.a.traits[si];
    !matches!(s.kind, SectionKind::Drop | SectionKind::Build | SectionKind::Chorus) && s.energy < 0.5 && (s.low < 0.45 || t.kick_density < 1.0)
}

fn ganzfeld(cx: &mut Ctx, show: &mut Show) {
    let g = cx.p.blocks2.ganzfeld.clone();
    let n = cx.a.sections.len();
    let mut si = 0;
    let mut carry: Option<Color> = None;
    while si < n {
        if !quiet(cx, si) || cx.taken[si] {
            si += 1;
            continue;
        }
        let mut sj = si;
        while sj + 1 < n && quiet(cx, sj + 1) && !cx.taken[sj + 1] {
            sj += 1;
        }
        let (a0, a1) = (cx.spans[si].0, cx.spans[sj].1);
        // start where the generator lit the passage (a dark intro stays dark)
        let a0 = cx.primary.and_then(|ti| show.tracks[ti].cues.iter().filter(|c| c.end > a0 && c.start < a1 && c.intensity > 0.01).map(|c| c.start.max(a0)).next()).unwrap_or(a1);
        let bars = (a1 - a0) / 4.0;
        if bars + 1e-9 < g.min_bars as f64 {
            si = sj + 1;
            continue;
        }
        let Some((c0, lvl)) = look_in(show, cx.primary, a0, a1) else {
            si = sj + 1;
            continue;
        };
        let start = carry.unwrap_or(c0);
        // drift towards the passage's mood (cool for minor, warm for major), else the contrast colour
        let t = &cx.a.traits[si];
        let target = if t.key_clarity > 0.35 && t.mode.abs() > 0.2 {
            if t.mode < 0.0 {
                Color::rgb(60, 70, 255)
            } else {
                Color::rgb(255, 150, 90)
            }
        } else {
            colours_in(show, cx.primary, a0, a1).into_iter().find(|&c| delta_e(c, start) > 0.1).unwrap_or(Color::rgb(150, 110, 255))
        };
        let minutes = ((a1 - a0) * show.ms_per_beat() / 60_000.0) as f32;
        let end = step_towards(start, target, g.drift_per_min * minutes);
        let level = lvl.clamp(0.15, 0.7);
        let mk = |c0: Color, c1: Color| {
            let mut c = new_cue(a0, a1, c0, level, Some(Effect::Drift(DriftParams { space: "oklab".into() })));
            c.color_to = Some(c1);
            c.fade_in = 2.0;
            c
        };
        replace(show, cx.primary, a0, a1, vec![mk(start, end)]);
        replace(show, cx.secondary, a0, a1, vec![mk(start, end)]);
        carry = Some(end);
        let de = delta_e(start, end);
        let text = format!(
            "Ganzfeld: the whole rig one colour, drifting {} → {} (ΔE {:.2} over {:.1} min, ~{:.3}/s: below notice)",
            hex(start),
            hex(end),
            de,
            minutes,
            de / (minutes * 60.0).max(1.0)
        );
        for k in si..=sj {
            cx.taken[k] = true;
            why(show, k, text.clone());
        }
        lane(show, "ganzfeld", a0, a1, text);
        si = sj + 1;
    }
}

fn hex(c: Color) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}

// ------------------------------------------------------------------ B2-19 Simultaneous Contrast

fn contrast(cx: &mut Ctx, show: &mut Show) {
    let cp = cx.p.blocks2.contrast.clone();
    let mut cands: Vec<usize> = (0..cx.a.sections.len())
        .filter(|&i| !cx.taken[i] && matches!(cx.a.sections[i].kind, SectionKind::Verse | SectionKind::Other | SectionKind::Bridge) && cx.a.sections[i].bars >= 8)
        .collect();
    // calmer verses first (the effect needs eyes that aren't busy with a peak), then longer ones
    cands.sort_by_key(|&i| (cx.a.sections[i].energy >= 0.8, std::cmp::Reverse(cx.a.sections[i].bars)));
    cands.truncate(cp.max_sections as usize);
    cands.sort_unstable();
    // surround hues and what they make the fixed bars look like
    let rounds = [(Color::rgb(255, 90, 0), "blue"), (Color::rgb(0, 220, 170), "warm pink"), (Color::rgb(255, 0, 180), "green")];
    let grey = Color::rgb(200, 200, 200);
    for si in cands {
        let (a0, a1) = cx.spans[si];
        let lvl = look_in(show, cx.primary, a0, a1).map(|x| x.1).unwrap_or(0.6).clamp(0.4, 0.9);
        let mut wedges = vec![];
        let mut seen = vec![];
        let mut b = a0;
        let mut k = (si * 7) % rounds.len();
        while b < a1 - 1e-9 {
            let e = (b + 32.0).min(a1);
            let (col, looks) = rounds[k % rounds.len()];
            let mut c = new_cue(b, e, col, lvl, None);
            c.fade_in = 2.0_f64.min(e - b);
            wedges.push(c);
            seen.push(format!("{} → bars appear {looks}", colour_word(col)));
            k += 1;
            b = e;
        }
        replace(show, cx.primary, a0, a1, wedges);
        replace(show, cx.secondary, a0, a1, vec![new_cue(a0, a1, grey, cp.bar_level, None)]);
        cx.taken[si] = true;
        let text = format!("simultaneous contrast: bars fixed (200,200,200) at {:.0} %; wedges {}", cp.bar_level * 100.0, seen.join(", "));
        why(show, si, text.clone());
        lane(show, "contrast", a0, a1, text);
    }
}

fn colour_word(c: Color) -> &'static str {
    let (h, s, _) = rgb_hsv(c);
    if s < 0.15 {
        return "white";
    }
    match (h * 12.0).round() as i32 % 12 {
        0 => "red",
        1 => "orange",
        2 => "amber",
        3 | 4 => "lime",
        5 => "green",
        6 => "teal",
        7 => "cyan",
        8 => "blue",
        9 => "violet",
        10 => "magenta",
        _ => "pink",
    }
}

// ------------------------------------------------------------------ B2-17 Data Scroll, B2-16 Physics Body

/// Grid steps (show beats from `origin`, every `step`) that have an event.
fn quantise(cx: &Ctx, times: &[f64], origin: f64, step: f64, len_steps: usize) -> Vec<bool> {
    let mut v = vec![false; len_steps];
    for &t in times {
        let k = ((cx.beat_of(t) - origin) / step).round();
        if k >= 0.0 && (k as usize) < len_steps {
            v[k as usize] = true;
        }
    }
    v
}

/// Scroll step for a tempo: 16ths while one fixture toggles ≤ 8 times a second, else 8ths.
pub fn scroll_step(bpm: f64) -> f32 {
    if scroll_toggle_hz(0.25, bpm) <= 8.0 {
        0.25
    } else if scroll_toggle_hz(0.5, bpm) <= 8.0 {
        0.5
    } else {
        1.0
    }
}

/// Simulate the body: a particle on [0, 1] kicked at `impulses` (show beat, strength 0..1),
/// friction per beat, bouncing off the ends, a weak pull to the centre so it doesn't pin to a
/// wall. Sampled every `dt` beats from `a0` to `a1`.
pub fn simulate_body(pb: &PhysicsBody, impulses: &[(f64, f32)], a0: f64, a1: f64, dt: f64) -> Vec<u8> {
    let n = ((a1 - a0) / dt).ceil().max(1.0) as usize + 1;
    let mut out = Vec::with_capacity(n);
    let (mut x, mut v) = (0.15f64, 0.0f64);
    let mut k = 0;
    let friction = pb.friction.max(0.05) as f64;
    let rest = pb.restitution.clamp(0.0, 1.0) as f64;
    for i in 0..n {
        let t = a0 + i as f64 * dt;
        while k < impulses.len() && impulses[k].0 <= t {
            let (_, s) = impulses[k];
            // a kick throws it the way it's going (or away from the nearer wall when at rest)
            let dir = if v.abs() > 0.05 { v.signum() } else if x < 0.5 { 1.0 } else { -1.0 };
            v += dir * pb.impulse as f64 * s as f64;
            k += 1;
        }
        v += (0.5 - x) * 0.35 * dt; // centring
        v *= (-friction * dt).exp();
        x += v * dt;
        if x < 0.0 {
            x = -x * rest;
            v = -v * rest;
        } else if x > 1.0 {
            x = 1.0 - (x - 1.0) * rest;
            v = -v * rest;
        }
        out.push((x.clamp(0.0, 1.0) * 255.0).round() as u8);
    }
    out
}

fn scroll_and_body(cx: &mut Ctx, show: &mut Show) {
    let (want_scroll, want_body) = (cx.p.blocks2.data_scroll.on, cx.p.blocks2.physics_body.on);
    let bpm = cx.a.bpm;
    for si in 0..cx.a.sections.len() {
        if cx.taken[si] {
            continue;
        }
        let s = &cx.a.sections[si];
        let t = cx.a.traits[si].clone();
        let groove = matches!(s.kind, SectionKind::Verse | SectionKind::Other | SectionKind::Bridge | SectionKind::Intro | SectionKind::Outro);
        if !groove || s.bars < 8 || s.energy < 0.12 || t.lead_alone {
            continue;
        }
        let (a0, a1) = cx.spans[si];
        let Some((col, lvl)) = look_in(show, cx.primary, a0, a1) else { continue };
        // percussive (drums lead, no clear key) → scroll; a groove with harmony → body
        let density_ok = (3.0..=12.0).contains(&t.onset_density) || (3.0..=12.0).contains(&(t.kick_density * 2.0));
        let percussive = t.key_clarity < 0.5 || matches!(s.kind, SectionKind::Intro | SectionKind::Outro);
        if want_scroll && density_ok && percussive && s.energy < 0.8 && t.kick_density >= 0.5 {
            let ds = cx.p.blocks2.data_scroll.clone();
            let step = if cx.p.once_a_beat(bpm) { 1.0 } else { scroll_step(bpm) }; // [flash]
            let len_steps = ((a1 - a0) / step as f64).ceil() as usize;
            let (s0, s1) = (s.start, s.end);
            let kicks: Vec<f64> = cx.a.kicks.iter().cloned().filter(|&k| k >= s0 && k < s1).collect();
            let highs: Vec<f64> = if cx.a.hits.is_empty() {
                // onsets that aren't kicks
                cx.a.onsets.iter().cloned().filter(|&o| o >= s0 && o < s1 && !kicks.iter().any(|k| (k - o).abs() < 0.04)).collect()
            } else {
                cx.a.hits.iter().map(|h| h.t).filter(|&o| o >= s0 && o < s1).collect()
            };
            let pal = colours_in(show, cx.primary, a0, a1);
            let (cw, cb) = if ds.colour_by_source { (col, pal.get(1).copied().unwrap_or(col)) } else { (Color::WHITE, Color::WHITE) };
            let mk = |times: &[f64], colour: Color, level: f32| {
                let bits = ScrollParams::set_bits(&quantise(cx, times, a0, step as f64, len_steps));
                new_cue(a0, a1, colour, level, Some(Effect::Scroll(ScrollParams { step_beats: step, origin: a0, bits, direction: ScrollDirection::Forward, decay: ds.decay, floor: 0.0 })))
            };
            let wl = lvl.max(0.5);
            replace(show, cx.primary, a0, a1, vec![mk(&kicks, cw, wl)]);
            if !highs.is_empty() {
                replace(show, cx.secondary, a0, a1, vec![mk(&highs, cb, wl * 0.8)]);
            }
            cx.taken[si] = true;
            let text = format!(
                "data scroll: {} kicks scroll across the wedges{} as bits ({} steps, ≤ {:.1} toggles/s)",
                kicks.len(),
                if highs.is_empty() { String::new() } else { format!(", {} hats/snares across the bars", highs.len()) },
                if step == 0.25 { "16th" } else if step == 0.5 { "8th" } else { "beat" },
                scroll_toggle_hz(step, bpm)
            );
            why(show, si, text.clone());
            lane(show, "data_scroll", a0, a1, text);
            continue;
        }
        if want_body && t.kick_density >= 0.75 && s.energy >= 0.2 && cx.p.movement >= 0.3 && s.kind != SectionKind::Outro {
            let pb = cx.p.blocks2.physics_body.clone();
            let loud = &cx.a.curves.loudness;
            let impulses: Vec<(f64, f32)> = cx
                .a
                .kicks
                .iter()
                .filter(|&&k| k >= s.start && k < s.end)
                .filter_map(|&k| {
                    // kicks near a beat, one per beat (bass notes between beats don't throw it)
                    let b = cx.a.beat_at(k);
                    let bi = b.round();
                    ((b - bi).abs() < 0.15).then(|| (bi + cx.beat0, loud.get(bi.max(0.0) as usize).copied().unwrap_or(0.7).clamp(0.3, 1.0)))
                })
                .collect();
            let mut impulses = impulses;
            impulses.dedup_by(|x, y| (x.0 - y.0).abs() < 0.5);
            let dt = 0.0625;
            let x = simulate_body(&pb, &impulses, a0, a1, dt);
            let path = PathParams {
                rate_beats: dt as f32,
                origin: a0,
                x,
                wave: WaveParams { period_beats: 0.0, width: pb.width, softness: 0.9, floor: 0.0, ..WaveParams::default() },
            };
            replace(show, cx.primary, a0, a1, vec![new_cue(a0, a1, col, lvl.max(0.55), Some(Effect::Path(path)))]);
            cx.taken[si] = true;
            let text = format!(
                "physics body: {} kicks throw a body of light ({:.0} % wide, friction {:.1}/beat, bounce {:.1}) along the wedges",
                impulses.len(),
                pb.width * 100.0,
                pb.friction,
                pb.restitution
            );
            why(show, si, text.clone());
            lane(show, "physics_body", a0, a1, text);
        }
    }
}

// ------------------------------------------------------------------ B2-15 Timbre Light

fn timbre_light(cx: &mut Ctx, show: &mut Show) {
    let tl = cx.p.blocks2.timbre_light.clone();
    let tc = &cx.a.timbre;
    if tc.per_beat == 0 || tc.flatness.is_empty() {
        return;
    }
    let rate = 1.0 / tc.per_beat as f32;
    let mut cues = vec![];
    for si in 0..cx.a.sections.len() {
        let s = &cx.a.sections[si];
        let t = &cx.a.traits[si];
        let riser = cx.a.risers.iter().any(|r| r.end > s.start && r.start < s.end);
        // grain is restricted to riser spans only
        let noisy = riser;
        let sweep = tl.temperature && t.centroid_range > 0.5 && matches!(s.kind, SectionKind::Build | SectionKind::Break | SectionKind::Intro | SectionKind::Outro);
        if !(noisy || sweep) || cx.taken[si] && !riser {
            continue;
        }
        let (a0, a1) = cx.spans[si];
        let (b0, b1) = (s.start_beat, s.end_beat);
        let mut envs = vec![];
        let mut parts = vec![];
        if noisy {
            envs.push(Envelope { target: EnvTarget::Grain, values: tc.slice(&tc.flatness, b0, b1), range: [0.0, tl.grain.clamp(0.0, 1.0)], mix: 0.0 });
            parts.push("noise riser: the light fizzes with the noise");
        }
        if sweep {
            envs.push(Envelope { target: EnvTarget::Temperature, values: tc.slice(&tc.centroid, b0, b1), range: [tl.warm_k, tl.cool_k], mix: 0.6 });
            parts.push("filter sweep: colour slides amber → icy white with the brightness");
        }
        let origin = cx.sb(b0);
        let mut c = new_cue(a0, a1, Color::WHITE, 1.0, Some(Effect::Envelope(EnvelopeParams { rate_beats: rate, origin, envelopes: envs })));
        c.fade_in = 1.0_f64.min(a1 - a0);
        cues.push(c);
        let text = format!("timbre light: {} (grain ≤ {} changes/s per fixture)", parts.join("; "), GRAIN_HZ);
        why(show, si, text.clone());
        lane(show, "timbre_light", a0, a1, text);
    }
    if !cues.is_empty() {
        show.tracks.push(GroupTrack { group: "all".into(), cues });
    }
}

// ------------------------------------------------------------------ B2-20 Afterimage

fn afterimage(cx: &mut Ctx, show: &mut Show) {
    let ap = cx.p.blocks2.afterimage.clone();
    let mpb = show.ms_per_beat();
    let n = cx.a.sections.len();
    for si in 0..n.saturating_sub(1) {
        let s = &cx.a.sections[si];
        let next = &cx.a.sections[si + 1];
        if !matches!(s.kind, SectionKind::Build | SectionKind::Break) || next.kind != SectionKind::Drop || s.bars < 8 {
            continue;
        }
        let (a0, a1) = cx.spans[si];
        let secs = (a1 - a0) * mpb / 1000.0;
        if secs < 20.0 {
            continue; // the eye needs ≥ ~20 s of unchanging colour to adapt
        }
        let adapt_beats = ((ap.adapt_s.max(20.0) as f64 * 1000.0 / mpb) / 4.0).round() * 4.0;
        let st = (a1 - adapt_beats).max(a0);
        // the most saturated colour of the coming drop's palette, else deep red
        let (d0, d1) = cx.spans[si + 1];
        let col = colours_in(show, cx.primary, d0, d1).into_iter().max_by(|x, y| rgb_hsv(*x).1.total_cmp(&rgb_hsv(*y).1)).filter(|c| rgb_hsv(*c).1 > 0.8).unwrap_or(Color::rgb(255, 0, 0));
        let release_beats = (4000.0 / mpb).ceil().max(4.0);
        let rel = if ap.grey { Color::rgb(210, 210, 210) } else { Color::rgb(235, 235, 235) };
        let rl = if ap.grey { 0.25 } else { ap.release_level.clamp(0.3, 0.8) };
        let mut hold = new_cue(st, a1, col, 0.85, None);
        hold.fade_in = 2.0;
        let release = new_cue(a1, a1 + release_beats, rel, rl, None);
        show.tracks.push(GroupTrack { group: "all".into(), cues: vec![hold, release] });
        let (h, _, _) = rgb_hsv(col);
        let comp = colour_word(hsv_rgb(h + 0.5, 1.0, 1.0));
        let text = format!(
            "afterimage: {:.0} s of unchanging {} on every fixture, then {} at {:.0} % on the drop for {:.0} s: the room looks {comp}",
            (a1 - st) * mpb / 1000.0,
            colour_word(col),
            if ap.grey { "dark grey" } else { "white" },
            rl * 100.0,
            release_beats * mpb / 1000.0
        );
        why(show, si, text.clone());
        lane(show, "afterimage", st, a1 + release_beats, text);
        return; // once per track
    }
}

// ------------------------------------------------------------------ B2-13 Listening Dark

fn listening_dark(cx: &mut Ctx, show: &mut Show) {
    let ld = cx.p.blocks2.listening_dark.clone();
    let n = cx.a.sections.len();
    // the track's emotional peak: the loudest drop (else the loudest section)
    // (the first of equals: the darkness follows the first time the track peaks)
    let loudest = |it: &mut dyn Iterator<Item = usize>| it.fold(None::<usize>, |b, i| match b {
        Some(j) if cx.a.sections[j].energy >= cx.a.sections[i].energy - 0.02 => Some(j),
        _ => Some(i),
    });
    let peak = loudest(&mut (0..n).filter(|&i| cx.a.sections[i].kind == SectionKind::Drop)).or_else(|| loudest(&mut (0..n)));
    let Some(peak) = peak else { return };
    let best = (peak + 1..n)
        .filter(|&i| cx.a.traits[i].lead_alone && cx.a.sections[i].bars >= 4 && cx.a.sections[i].kind != SectionKind::Intro && !cx.taken[i])
        .max_by(|&x, &y| cx.a.traits[x].lead_score.total_cmp(&cx.a.traits[y].lead_score));
    let Some(si) = best else { return };
    // the exposed part (a merged break + build is scored part by part)
    let (l0, l1) = cx.a.traits[si].lead_beats;
    let (s0, s1) = cx.spans[si];
    let (a0, a1) = (cx.sb(l0).max(s0), cx.sb(l1).min(s1));
    if a1 - a0 < 16.0 {
        return;
    }
    let bars = (a1 - a0) / 4.0;
    let st = if bars > ld.max_bars as f64 { a1 - 32.0 } else { a0 };
    let mut tracks = vec![GroupTrack { group: "all".into(), cues: vec![new_cue(st, a1, Color::BLACK, 0.0, None)] }];
    if ld.ember > 0.0 {
        // one warm ember on the centre bar so the space doesn't vanish
        let w = WaveParams { period_beats: 0.0, width: 0.15, softness: 0.3, floor: 0.0, centre: 0.5, ..WaveParams::default() };
        tracks.push(GroupTrack { group: cx.p.secondary_group.clone(), cues: vec![new_cue(st, a1, Color::rgb(255, 120, 40), ld.ember, Some(Effect::Wave(w)))] });
    }
    show.tracks.extend(tracks);
    // gentle return unless the beat comes back with a drop
    let mut ret = "";
    let next_kind = if a1 < s1 - 1e-6 { Some(cx.a.sections[si].kind) } else { cx.a.sections.get(si + 1).map(|x| x.kind) };
    if let Some(nk) = next_kind {
        if nk != SectionKind::Drop {
            for ti in [cx.primary, cx.secondary].into_iter().flatten() {
                // cut the cues at the return so the first phrase back can fade in
                let tr = &mut show.tracks[ti];
                let mut cues = vec![];
                for c in &tr.cues {
                    if c.start < a1 - 1e-6 && c.end > a1 + 1e-6 {
                        cues.extend(crate::edit::slice_cue(c, f64::NEG_INFINITY, a1));
                        cues.extend(crate::edit::slice_cue(c, a1, f64::INFINITY));
                    } else {
                        cues.push(c.clone());
                    }
                }
                for c in cues.iter_mut().filter(|c| (c.start - a1).abs() < 1e-6) {
                    c.fade_in = c.fade_in.max(4.0_f64.min(c.end - c.start));
                }
                tr.cues = cues;
            }
            ret = ", the next phrase fades back in";
        }
    }
    let text = format!(
        "listening dark: exposed lead after the peak (score {:.2}): black for {:.0} bars{}{ret}",
        cx.a.traits[si].lead_score,
        (a1 - st) / 4.0,
        if ld.ember > 0.0 { format!(", one ember at {:.0} %", ld.ember * 100.0) } else { String::new() }
    );
    why(show, si, text.clone());
    lane(show, "listening_dark", st, a1, text);
}

// ------------------------------------------------------------------ B2-14 Pianissimo Drop

fn pianissimo(cx: &mut Ctx, show: &mut Show) {
    let pp = cx.p.blocks2.pianissimo.clone();
    let drops: Vec<usize> = (0..cx.a.sections.len()).filter(|&i| cx.a.sections[i].kind == SectionKind::Drop).collect();
    let set = |show: &mut Show, si: usize, level: f32, text: String| {
        let (a0, a1) = cx.spans[si];
        match show.marks.iter_mut().find(|m| (m.start - a0).abs() < 1e-6) {
            Some(m) => m.level = level,
            None => show.marks.push(SectionMark { start: a0, end: a1, motif: None, occurrence: None, level }),
        }
        why(show, si, text.clone());
        lane(show, "pianissimo", a0, a1, text);
    };
    if drops.len() >= 2 {
        let (d1, d2) = (drops[0], drops[1]);
        let (e1, e2) = (cx.a.sections[d1].energy, cx.a.sections[d2].energy);
        if (e1 - e2).abs() > 0.2 || e1 > e2 + 0.05 {
            return; // the first drop is the bigger one: don't hold it back
        }
        let lvl = pp.level.clamp(0.05, 1.0);
        let label2 = show.sections[d2].label.clone();
        set(show, d1, lvl, format!("pianissimo: the first drop plays all its motion at {:.0} %, saving full level for {label2}", lvl * 100.0));
        why(show, d2, "full level after the pianissimo drop: the room has a reference point".into());
    } else if drops.len() == 1 && pp.single_drop {
        let lvl = pp.single_level.clamp(0.05, 1.0);
        set(show, drops[0], lvl, format!("pianissimo: the only drop held at {:.0} %: the lights whisper while the bass is loud", lvl * 100.0));
    }
    show.marks.sort_by(|a, b| a.start.total_cmp(&b.start));
}

// ------------------------------------------------------------------ catalog (UI)

/// Batch-2 blocks with their parameters (keys = `GenParams.blocks2.<id>.<key>`; Emotional
/// Temperature's strength is `GenParams.emotion`), in batch 1's catalog format.
pub fn catalog() -> Vec<crate::blocks::BlockInfo> {
    use crate::blocks::{BlockInfo, ParamSpec};
    let p = |key, label, label_ja, kind, min: f32, max: f32| ParamSpec { key, label, label_ja, kind, min: Some(min), max: Some(max), choices: vec![] };
    let toggle = |key, label, label_ja| ParamSpec { key, label, label_ja, kind: "toggle", min: None, max: None, choices: vec![] };
    vec![
        BlockInfo {
            id: "leitmotif",
            number: 11,
            name: "Leitmotif",
            name_ja: "ライトモチーフ",
            summary: "Music that returns gets exactly the light it had before; new music gets new light.",
            summary_ja: "戻ってきた音楽には前と同じ光を。新しい音楽には新しい光を。",
            surfaces: vec!["show"],
            params: vec![p("variation", "Variation on return", "再現時の変化", "slider", 0.0, 1.0), p("min_similarity", "Match needed", "必要な一致度", "slider", 0.3, 0.95)],
        },
        BlockInfo {
            id: "emotional_temperature",
            number: 12,
            name: "Emotional Temperature",
            name_ja: "感情の温度",
            summary: "Colour temperature and saturation follow the harmony: minor cools and greys, major warms and enriches.",
            summary_ja: "色温度と彩度が和声に従う。短調は冷たく淡く、長調は暖かく豊かに。",
            surfaces: vec!["show"],
            params: vec![p("min_clarity", "Key clarity needed", "必要な調の明確さ", "slider", 0.1, 0.8)],
        },
        BlockInfo {
            id: "listening_dark",
            number: 13,
            name: "Listening Dark",
            name_ja: "聴くための暗闇",
            summary: "Once per track, an exposed vocal or piano after the peak plays in total darkness: an invitation to listen.",
            summary_ja: "1曲に1度、ピークの後のむき出しのボーカルやピアノを完全な暗闇で。聴くための時間。",
            surfaces: vec!["show"],
            params: vec![p("max_bars", "Longest dark (bars)", "暗闇の最長（小節）", "slider", 4.0, 16.0), p("ember", "Ember level", "残り火の明るさ", "slider", 0.0, 0.05)],
        },
        BlockInfo {
            id: "pianissimo",
            number: 14,
            name: "Pianissimo Drop",
            name_ja: "ピアニッシモ・ドロップ",
            summary: "The first of two drops plays all its motion at threshold brightness, so the second lands twice as big.",
            summary_ja: "2つのドロップの1つ目を、動きはそのままに最小限の明るさで。2つ目が倍に感じられる。",
            surfaces: vec!["show"],
            params: vec![
                p("level", "Held-back level", "抑えた明るさ", "slider", 0.05, 0.4),
                toggle("single_drop", "Also hold back a single drop", "ドロップが1つでも抑える"),
                p("single_level", "Single-drop level", "単独ドロップの明るさ", "slider", 0.1, 0.6),
            ],
        },
        BlockInfo {
            id: "timbre_light",
            number: 15,
            name: "Timbre Light",
            name_ja: "音色の光",
            summary: "The light takes the sound's surface: noise makes it fizz, pure tones glow smooth, filter sweeps slide amber to icy.",
            summary_ja: "光が音の質感をまとう。ノイズはざらつき、純音はなめらかに、フィルターは琥珀から氷色へ。",
            surfaces: vec!["show"],
            params: vec![p("grain", "Grain depth", "粒の深さ", "slider", 0.0, 1.0), toggle("temperature", "Sweeps move colour temperature", "スイープで色温度を動かす")],
        },
        BlockInfo {
            id: "physics_body",
            number: 16,
            name: "Physics Body",
            name_ja: "物理ボディ",
            summary: "A soft blob of light with mass: kicks throw it, it slides, slows and bounces off the ends.",
            summary_ja: "質量を持つ柔らかい光の塊。キックで飛ばされ、滑り、減速し、端で跳ね返る。",
            surfaces: vec!["show"],
            params: vec![
                p("friction", "Friction (per beat)", "摩擦（拍ごと）", "slider", 0.3, 4.0),
                p("impulse", "Kick strength", "キックの強さ", "slider", 0.2, 2.0),
                p("restitution", "Bounce", "跳ね返り", "slider", 0.0, 1.0),
                p("width", "Body width", "ボディの幅", "slider", 0.1, 0.5),
            ],
        },
        BlockInfo {
            id: "data_scroll",
            number: 17,
            name: "Data Scroll",
            name_ja: "データスクロール",
            summary: "Every 16th with an onset becomes a lit bit scrolling across the room: the rhythm as a moving barcode.",
            summary_ja: "オンセットのある16分音符が光のビットになり部屋を流れる。リズムが動くバーコードに。",
            surfaces: vec!["show"],
            params: vec![p("decay", "Bit fade", "ビットの減衰", "slider", 0.0, 1.0), toggle("colour_by_source", "Colour by source", "音源で色分け")],
        },
        BlockInfo {
            id: "ganzfeld",
            number: 18,
            name: "Ganzfeld Drift",
            name_ja: "ガンツフェルト・ドリフト",
            summary: "The whole rig one colour, drifting so slowly no one sees it change, yet minutes later the room is another colour.",
            summary_ja: "リグ全体が一色。誰も気づかないほどゆっくり変化し、数分後には別の色の部屋になっている。",
            surfaces: vec!["show"],
            params: vec![p("min_bars", "Shortest passage (bars)", "最短の区間（小節）", "slider", 8.0, 64.0), p("drift_per_min", "Drift per minute (ΔE)", "1分あたりの変化 (ΔE)", "slider", 0.02, 0.4)],
        },
        BlockInfo {
            id: "contrast",
            number: 19,
            name: "Simultaneous Contrast",
            name_ja: "同時対比",
            summary: "The bars hold one grey while the walls change to complements, so the bars seem to change colour. Opt-in: try it in the Perception test.",
            summary_ja: "バーは一定のグレーのまま、壁が補色に変わることでバーの色が変わって見える。要確認：知覚テストで試してください。",
            surfaces: vec!["show"],
            params: vec![p("bar_level", "Bar level", "バーの明るさ", "slider", 0.2, 0.7)],
        },
        BlockInfo {
            id: "afterimage",
            number: 20,
            name: "Afterimage",
            name_ja: "残像",
            summary: "Hold the room in one saturated colour, then snap to white: the crowd sees a colour that isn't there. Opt-in: try it in the Perception test.",
            summary_ja: "部屋を一色で満たしてから白へ。そこにない補色が見える。要確認：知覚テストで試してください。",
            surfaces: vec!["show"],
            params: vec![
                p("adapt_s", "Adaptation (s)", "順応時間（秒）", "slider", 20.0, 45.0),
                p("release_level", "Release level", "解放の明るさ", "slider", 0.3, 0.8),
                toggle("grey", "Release to dark grey", "暗いグレーで解放"),
            ],
        },
    ]
}
