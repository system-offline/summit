//! The generator pass that composes blocks 11–20 into a generated show (`generate::generate_with`
//! calls [`apply`] last). Every block is opt-in per style through `GenParams.blocks`; with all of
//! them off and `restraint` 0 this pass changes nothing, so the existing styles keep their output.
//! The `restraint` style turns on 11, 12, 13, 14, 15 (hard drops), 17 and 20, and suggests 16
//! (LIGHTING_BLOCKS.md › "Suggested next step").
//!
//! Each block that fires records a [`BlockSpan`] (timeline lane + reason) and appends its reason
//! to the section's `why`.
//!
//! Track layout after this pass (later tracks win, masks act on what's underneath):
//! `primary, secondary, mask (primary: reveal), whites (all: palette rule), accents (all),
//! freeze (all)`. Tracks only appear when a block uses them.

use serde::{Deserialize, Serialize};

use super::*;
use crate::analysis::{Analysis, Segment};
use crate::generate::GenParams;
use crate::show::{Color, Cue, Effect, GroupTrack, SectionKind, Show};

// ------------------------------------------------------------------ parameters

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct EarnedColour {
    pub on: bool,
    /// "biggest_drop" | "first_drop" | "last_drop" | "never" | "fraction:0.6".
    pub earn: String,
    pub warm_k: f32,
    pub cool_k: f32,
    /// One colour used only after the earn point (opt-in per track).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signature: Option<Color>,
}
impl Default for EarnedColour {
    fn default() -> Self {
        EarnedColour { on: false, earn: "first_drop".into(), warm_k: 2700.0, cool_k: 6500.0, signature: None }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct SlowSheet {
    pub on: bool,
    pub min_bars: f32,
    pub width: f32,
    pub softness: f32,
    pub level: f32,
    pub direction: WaveDirection,
    pub kelvin: f32,
}
impl Default for SlowSheet {
    fn default() -> Self {
        SlowSheet { on: false, min_bars: 16.0, width: 0.35, softness: 0.8, level: 0.6, direction: WaveDirection::Forward, kelvin: 2700.0 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Unfurl {
    pub on: bool,
    pub order: RevealOrder,
    /// 0 = auto (1 phrase; 2 after a long intro).
    pub bars: f32,
    pub furl_outro: bool,
}
impl Default for Unfurl {
    fn default() -> Self {
        Unfurl { on: false, order: RevealOrder::EndsIn, bars: 0.0, furl_outro: true }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Compression {
    pub on: bool,
    pub width_to: f32,
    pub edge: f32,
    /// "alternate" (with Build, weighted by movement) | "all".
    pub every: String,
}
impl Default for Compression {
    fn default() -> Self {
        Compression { on: false, width_to: 0.2, edge: 0.1, every: "alternate".into() }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Zoetrope {
    pub on: bool,
    pub max_bars: f32,
    pub rest_bars: f32,
    pub decay_beats: f32,
    /// Only the track's hardest drops, and only with `strobe` ≥ 0.6.
    pub hard_only: bool,
    /// Safety: minimum time between flashes (8 Hz cap).
    pub min_gap_ms: f32,
}
impl Default for Zoetrope {
    fn default() -> Self {
        Zoetrope { on: false, max_bars: 8.0, rest_bars: 8.0, decay_beats: 0.15, hard_only: true, min_gap_ms: 125.0 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct House {
    /// "off" | "suggest" (a note in the why view when the track suits it) | "on".
    pub mode: String,
    pub kelvin: f32,
    pub level: f32,
}
impl Default for House {
    fn default() -> Self {
        House { mode: "off".into(), kelvin: 3000.0, level: 0.6 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct SingleSource {
    pub on: bool,
    pub width: f32,
    pub level: f32,
    pub breathe: f32,
    pub reminder_bars: f32,
    pub kelvin: f32,
}
impl Default for SingleSource {
    fn default() -> Self {
        SingleSource { on: false, width: 0.1, level: 0.25, breathe: 0.1, reminder_bars: 48.0, kelvin: 2700.0 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct NoteLights {
    pub on: bool,
    pub decay_beats: f32,
    pub colour_by_pitch: bool,
    pub min_per_bar: f32,
    pub max_per_bar: f32,
}
impl Default for NoteLights {
    fn default() -> Self {
        NoteLights { on: false, decay_beats: 0.75, colour_by_pitch: false, min_per_bar: 1.5, max_per_bar: 8.0 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct AccretionBlock {
    /// Tag every cue with its layer (the live set clock gates untagged cues by inference too).
    pub tag_layers: bool,
    /// Per-track version: each new section may add at most one layer.
    pub in_track: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct FreezeBlock {
    pub on: bool,
    /// "auto" (cut before a drop, single for long stops, else freeze) | "freeze" | "cut" | "single".
    pub mode: String,
}
impl Default for FreezeBlock {
    fn default() -> Self {
        FreezeBlock { on: false, mode: "auto".into() }
    }
}

/// `GenParams.blocks`: every block, off by default (the existing styles).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct BlockSet {
    pub earned_colour: EarnedColour,
    pub slow_sheet: SlowSheet,
    pub unfurl: Unfurl,
    pub compression: Compression,
    pub zoetrope: Zoetrope,
    pub house: House,
    pub single_source: SingleSource,
    pub note_lights: NoteLights,
    pub accretion: AccretionBlock,
    pub freeze: FreezeBlock,
}

impl BlockSet {
    /// The Restraint style's blocks (11, 12, 13, 14, 15 for hard drops, 16 suggested, 17, 20).
    pub fn restraint() -> BlockSet {
        let mut b = BlockSet::default();
        b.earned_colour.on = true;
        b.slow_sheet.on = true;
        b.unfurl.on = true;
        b.compression.on = true;
        b.zoetrope.on = true;
        b.house.mode = "suggest".into();
        b.single_source.on = true;
        b.accretion.tag_layers = true;
        b.freeze.on = true;
        b
    }

    pub fn any(&self) -> bool {
        self.earned_colour.on
            || self.slow_sheet.on
            || self.unfurl.on
            || self.compression.on
            || self.zoetrope.on
            || self.house.mode != "off"
            || self.single_source.on
            || self.note_lights.on
            || self.accretion.tag_layers
            || self.accretion.in_track
            || self.freeze.on
    }
}

// ------------------------------------------------------------------ helpers

fn lerp_u8(a: u8, b: u8, x: f64) -> u8 {
    (a as f64 + (b as f64 - a as f64) * x).round().clamp(0.0, 255.0) as u8
}

fn lerp_color(a: Color, b: Color, x: f64) -> Color {
    Color { r: lerp_u8(a.r, b.r, x), g: lerp_u8(a.g, b.g, x), b: lerp_u8(a.b, b.b, x), w: lerp_u8(a.w, b.w, x), a: lerp_u8(a.a, b.a, x), uv: lerp_u8(a.uv, b.uv, x) }
}

/// The part [a, b) of a cue, with its ramps cut at the same values.
fn slice(c: &Cue, a: f64, b: f64) -> Cue {
    let len = (c.end - c.start).max(1e-9);
    let xa = (a - c.start) / len;
    let xb = (b - c.start) / len;
    let mut o = c.clone();
    o.start = a;
    o.end = b;
    if let Some(to) = c.color_to {
        o.color = lerp_color(c.color, to, xa);
        o.color_to = Some(lerp_color(c.color, to, xb));
    }
    if let Some(to) = c.intensity_to {
        o.intensity = c.intensity + (to - c.intensity) * xa as f32;
        o.intensity_to = Some(c.intensity + (to - c.intensity) * xb as f32);
    }
    if a > c.start {
        o.fade_in = 0.0;
    }
    if b < c.end {
        o.fade_out = 0.0;
    }
    o
}

/// Remove [s, e) from a cue list (cues crossing the edges are cut there).
fn trim(cues: &mut Vec<Cue>, s: f64, e: f64) {
    let mut out = Vec::with_capacity(cues.len() + 2);
    for c in cues.drain(..) {
        if c.end <= s || c.start >= e {
            out.push(c);
            continue;
        }
        if c.start < s {
            out.push(slice(&c, c.start, s));
        }
        if c.end > e {
            out.push(slice(&c, e, c.end));
        }
    }
    *cues = out;
}

fn cue(start: f64, end: f64, color: Color, intensity: f32) -> Cue {
    Cue { start, end, color, intensity: intensity.clamp(0.0, 1.0), ..Default::default() }
}

fn kind_name(k: SectionKind) -> &'static str {
    k.as_str()
}

struct Sec<'a> {
    seg: &'a Segment,
    s: f64,
    e: f64,
    bars: f32,
    kick_absent: bool,
    kicks_per_bar: f32,
    snares_per_bar: f32,
    notes_per_bar: f32,
}

/// Which tracks the pass writes to (indices into `show.tracks`, created on demand).
struct Tracks {
    primary: Option<usize>,
    secondary: Option<usize>,
    mask: Vec<Cue>,
    /// Masks on the secondary group (compression narrows the bars in their own order).
    mask2: Vec<Cue>,
    whites: Vec<Cue>,
    accents: Vec<Cue>,
    freeze: Vec<Cue>,
}

struct Pass<'a> {
    a: &'a Analysis,
    p: &'a GenParams,
    master: f32,
    spans: Vec<BlockSpan>,
    whys: Vec<Vec<String>>,
    notes: Vec<String>,
    /// Section index → claimed by a replace-type block (12, 16, 17, 18).
    claimed: Vec<bool>,
    /// Unfurl already placed (once per track).
    unfurled: bool,
}

impl Pass<'_> {
    fn grid(&self, t: f64) -> f64 {
        self.a.beat_at(t) - self.a.downbeat_phase as f64
    }
    /// Show beat → track seconds (inverse of `grid`).
    fn secs_of(&self, b: f64) -> f64 {
        self.a.beat_offset + (b + self.a.downbeat_phase as f64) * self.a.beat_period()
    }
    fn mark(&mut self, si: usize, block: &str, s: f64, e: f64, why: String) {
        self.spans.push(BlockSpan { block: block.into(), start: s, end: e, why: why.clone() });
        if let Some(w) = self.whys.get_mut(si) {
            w.push(why);
        }
    }
}

fn replace_on(show: &mut Show, ti: Option<usize>, s: f64, e: f64, new: Vec<Cue>) {
    if let Some(ti) = ti {
        let cues = &mut show.tracks[ti].cues;
        trim(cues, s, e);
        cues.extend(new);
        cues.sort_by(|x, y| x.start.total_cmp(&y.start));
    }
}

// ------------------------------------------------------------------ the pass

/// Compose the enabled blocks into a generated show (in place). No-op when nothing is enabled.
pub fn apply(a: &Analysis, p: &GenParams, show: &mut Show) {
    let b = &p.blocks;
    if (!b.any() && p.restraint <= 0.0) || a.sections.is_empty() || show.sections.len() != a.sections.len() || show.tracks.is_empty() {
        return;
    }
    let master = p.intensity.clamp(0.05, 1.0);
    let mut pass = Pass { a, p, master, spans: vec![], whys: vec![vec![]; show.sections.len()], notes: vec![], claimed: vec![false; show.sections.len()], unfurled: false };
    let mut tr = Tracks {
        primary: show.tracks.iter().position(|t| t.group == p.primary_group),
        secondary: show.tracks.iter().position(|t| t.group == p.secondary_group),
        mask: vec![],
        mask2: vec![],
        whites: vec![],
        accents: vec![],
        freeze: vec![],
    };
    // the accent overlay is the generator's last "all" track (if any): take it, put it back on top
    if let Some(ai) = show.tracks.iter().rposition(|t| t.group == "all") {
        if ai >= 2 {
            tr.accents = show.tracks.remove(ai).cues;
        }
    }
    let secs: Vec<Sec> = a
        .sections
        .iter()
        .zip(show.sections.iter())
        .map(|(seg, ss)| {
            let bars = seg.bars.max(1) as f32;
            let (t0, t1) = (seg.start, seg.end);
            let count = |v: &mut dyn Iterator<Item = f64>| v.filter(|t| *t >= t0 && *t < t1).count() as f32 / bars;
            let low = {
                let l = &a.curves.low;
                let (x, y) = (seg.start_beat.min(l.len()), seg.end_beat.min(l.len()));
                if y > x {
                    l[x..y].iter().sum::<f32>() / (y - x) as f32
                } else {
                    0.0
                }
            };
            let kicks_per_bar = count(&mut a.kicks.iter().copied());
            Sec {
                seg,
                s: ss.start,
                e: ss.end,
                bars,
                kick_absent: low < 0.45 && kicks_per_bar < 1.5,
                kicks_per_bar,
                snares_per_bar: count(&mut a.hits.iter().map(|h| h.t)),
                notes_per_bar: count(&mut a.notes.iter().map(|n| n.t)),
            }
        })
        .collect();
    let first_drop = secs.iter().position(|s| s.seg.kind == SectionKind::Drop);

    house(&mut pass, show, &mut tr, &secs, first_drop);
    for (si, sec) in secs.iter().enumerate() {
        if pass.claimed[si] {
            continue;
        }
        if note_lights(&mut pass, show, &tr, si, sec) || single_source(&mut pass, show, &mut tr, si, sec) || slow_sheet(&mut pass, show, &mut tr, si, sec) {
            pass.claimed[si] = true;
        }
    }
    dark_until_the_beat(&mut pass, show, &mut tr, &secs);
    unfurl(&mut pass, &mut tr, &secs);
    compression(&mut pass, &mut tr, &secs);
    zoetrope(&mut pass, &mut tr, &secs);
    freeze(&mut pass, &mut tr, &secs);
    restraint_levels(&pass, show, &tr, &secs);
    earned_colour(&mut pass, show, &mut tr, &secs);
    accretion(&mut pass, show, &mut tr, &secs);

    // put the overlays back in their order
    let mut push = |cues: Vec<Cue>, group: &str| {
        if !cues.is_empty() {
            let mut cues = cues;
            cues.sort_by(|x, y| x.start.total_cmp(&y.start));
            show.tracks.push(GroupTrack { group: group.into(), cues });
        }
    };
    push(std::mem::take(&mut tr.mask), &p.primary_group);
    push(std::mem::take(&mut tr.mask2), &p.secondary_group);
    push(std::mem::take(&mut tr.whites), "all");
    push(std::mem::take(&mut tr.accents), "all");
    push(std::mem::take(&mut tr.freeze), "all");

    for (si, w) in pass.whys.iter().enumerate() {
        if !w.is_empty() {
            show.sections[si].why.push_str(&format!("; blocks: {}", w.join("; ")));
        }
    }
    pass.spans.sort_by(|x, y| x.start.total_cmp(&y.start));
    show.blocks = pass.spans;
    show.meta.notes.extend(pass.notes);
    if p.restraint > 0.0 {
        show.meta.notes.push(format!("restraint {:.0} %: quieter base levels outside drops", p.restraint * 100.0));
    }
}

// ------------------------------------------------------------------ 16 House Lights → Drop

fn house(pass: &mut Pass, show: &mut Show, tr: &mut Tracks, secs: &[Sec], first_drop: Option<usize>) {
    let h = &pass.p.blocks.house;
    if h.mode == "off" {
        return;
    }
    let Some(di) = first_drop else { return };
    if di == 0 {
        return;
    }
    let drop = &secs[di];
    let before_bars: f32 = secs[..di].iter().map(|s| s.bars).sum();
    let intro_e = secs[..di].iter().map(|s| s.seg.energy * s.bars).sum::<f32>() / before_bars.max(1.0);
    let impact = pass.a.impacts.iter().any(|t| (t - drop.seg.start).abs() < 2.0 * pass.a.beat_period());
    let suits = before_bars >= 16.0 && drop.seg.energy - intro_e >= 0.3 && impact;
    let why_suits = format!("{:.0} bars before the first drop, drop energy {:.2} vs {:.2} before{}", before_bars, drop.seg.energy, intro_e, if impact { ", strong impact" } else { "" });
    if h.mode == "suggest" {
        if suits {
            pass.notes.push(format!("suggested: House Lights → Drop (block 16) for a set opener ({why_suits}); turn it on in Generate or use the House pad live"));
        }
        return;
    }
    let s = secs[0].s;
    let e = drop.s - 1.0;
    if e <= s {
        return;
    }
    let k = h.kelvin;
    let lvl = h.level * pass.master;
    let mut c = cue(s, e, Color::kelvin(k), lvl);
    c.layer = Some(Layer::Wash);
    replace_on(show, tr.primary, s, e, vec![c.clone()]);
    replace_on(show, tr.secondary, s, e, vec![c]);
    let mut w = cue(s, e, Color::WHITE, 1.0);
    w.effect = Some(Effect::Whites(WhitesParams { kelvin: k, spread: 0.0, steps: vec![] }));
    tr.whites.push(w);
    // a black beat before the drop (the generator's own hold may be off)
    tr.accents.retain(|c| !(c.end > e && c.start < drop.s && c.intensity == 0.0));
    let mut black = cue(e, drop.s, Color::BLACK, 0.0);
    black.layer = Some(Layer::Accent);
    tr.accents.push(black);
    // whatever accents fell inside the house span (build strobes, compression) go: it's flat
    tr.accents.retain(|c| c.end <= s || c.start >= e || c.intensity == 0.0);
    for si in 0..di {
        pass.claimed[si] = true;
    }
    pass.mark(0, "house", s, drop.s, format!("House Lights → Drop: flat {k:.0} K room light at {:.0} % until the first drop, one black beat, then the show ({why_suits})", h.level * 100.0));
}

// ------------------------------------------------------------------ 18 Note Lights

fn note_lights(pass: &mut Pass, show: &mut Show, tr: &Tracks, si: usize, sec: &Sec) -> bool {
    let nl = &pass.p.blocks.note_lights;
    if !nl.on || sec.seg.kind == SectionKind::Drop || !sec.kick_absent {
        return false;
    }
    if sec.notes_per_bar < nl.min_per_bar || sec.notes_per_bar > nl.max_per_bar {
        return false;
    }
    let events: Vec<NoteEvent> = pass.a.notes.iter().filter(|n| n.t >= sec.seg.start && n.t < sec.seg.end).map(|n| NoteEvent { t: pass.grid(n.t), pc: n.pc, s: n.s }).collect();
    if events.len() < 8 {
        return false;
    }
    let mut c = cue(sec.s, sec.e, Color::kelvin(4000.0), 0.85 * pass.master);
    c.effect = Some(Effect::Notes(NotesParams { events, map: NoteMap::Pitch, decay_beats: nl.decay_beats, colour_by_pitch: nl.colour_by_pitch, floor: 0.0 }));
    c.layer = Some(Layer::Pulse);
    replace_on(show, tr.primary, sec.s, sec.e, vec![c]);
    replace_on(show, tr.secondary, sec.s, sec.e, vec![cue(sec.s, sec.e, Color::BLACK, 0.0)]);
    pass.mark(si, "note_lights", sec.s, sec.e, format!("Note Lights: no kick, {:.1} melodic notes per bar → each note lights the wedge its pitch maps to (C left … B right)", sec.notes_per_bar));
    true
}

// ------------------------------------------------------------------ 17 Single Source

/// A sung part with next to nothing under it. The analysis hears voices in the full mix, so it takes both: a voice
/// in nearly every bar and no low end (or a lead the analysis found exposed). Not with Big moments off.
fn lone_voice(pass: &Pass, si: usize, sec: &Sec) -> Option<&'static str> {
    if pass.p.ideas.mode != "auto" || crate::rows::off(pass.p, crate::rows::Row::Moments) || matches!(sec.seg.kind, SectionKind::Drop | SectionKind::Chorus | SectionKind::Build) {
        return None;
    }
    let sung = sec.seg.reason.split("voice on ").nth(1).and_then(|r| r.split('%').next()).and_then(|n| n.trim().parse::<f32>().ok()).unwrap_or(0.0);
    let exposed = pass.a.traits.get(si).is_some_and(|t| t.lead_alone);
    if sec.seg.bars < 4 {
        None
    } else if sung >= 80.0 && sec.seg.low < 0.3 && sec.seg.energy < 0.55 {
        Some("a voice alone, ")
    } else {
        exposed.then_some("a lead alone, ")
    }
}

fn single_source(pass: &mut Pass, show: &mut Show, tr: &mut Tracks, si: usize, sec: &Sec) -> bool {
    let ss = &pass.p.blocks.single_source;
    // [looks] a voice alone (or another exposed lead) in the quiet part of a song gets the center light too
    let lone = lone_voice(pass, si, sec);
    if lone.is_none() && (!ss.on || !matches!(sec.seg.kind, SectionKind::Intro | SectionKind::Break) || !sec.kick_absent || sec.seg.energy >= 0.35) {
        return false;
    }
    let (s, e) = (sec.s, sec.e);
    let lvl = ss.level * pass.master;
    let mut cues = vec![];
    // breathing: ± breathe over 16-bar halves
    let mut t = s;
    let mut up = true;
    while t < e - 1e-9 {
        let te = (t + 64.0).min(e);
        let (a, b) = if up { (1.0 - ss.breathe, 1.0 + ss.breathe) } else { (1.0 + ss.breathe, 1.0 - ss.breathe) };
        let mut c = cue(t, te, Color::kelvin(ss.kelvin), lvl * a);
        c.intensity_to = Some((lvl * b).min(1.0));
        c.effect = Some(Effect::Aperture(ApertureParams { width_from: ss.width, width_to: ss.width, centre: 0.5, edge: 0.08, brighten: false, release: ApertureRelease::Snap }));
        c.layer = Some(Layer::Wash);
        if t == s {
            c.fade_in = 4.0f64.min((te - t) / 2.0);
        }
        cues.push(c);
        t = te;
        up = !up;
    }
    // room reminders: one dim bar of all wedges on a phrase line, every `reminder_bars`
    let every = (ss.reminder_bars.max(8.0) as f64 / 8.0).round() * 32.0;
    let mut r = s + (every / 2.0 / 32.0).round().max(1.0) * 32.0;
    let mut n = 0;
    while r + 4.0 <= e {
        let mut c = cue(r, r + 4.0, Color::kelvin(ss.kelvin), 0.12 * pass.master);
        c.fade_in = 1.0;
        c.fade_out = 1.5;
        c.layer = Some(Layer::Wash);
        cues.push(c);
        r += every;
        n += 1;
    }
    replace_on(show, tr.primary, s, e, cues);
    replace_on(show, tr.secondary, s, e, vec![cue(s, e, Color::BLACK, 0.0)]);
    let mut w = cue(s, e, Color::WHITE, 1.0);
    w.effect = Some(Effect::Whites(WhitesParams { kelvin: ss.kelvin, spread: 0.0, steps: vec![] }));
    tr.whites.push(w);
    pass.mark(
        si,
        "single_source",
        s,
        e,
        format!(
            "Single Source: {}{} with no kick at energy {:.2} → one warm {:.0} K centre glow at {:.0} %, breathing ±{:.0} %{}",
            lone.unwrap_or(""),
            kind_name(sec.seg.kind),
            sec.seg.energy,
            ss.kelvin,
            ss.level * 100.0,
            ss.breathe * 100.0,
            if n > 0 { format!(", {n} room reminder{}", if n > 1 { "s" } else { "" }) } else { String::new() }
        ),
    );
    true
}

// ------------------------------------------------------------------ 12 Slow Sheet

fn slow_sheet(pass: &mut Pass, show: &mut Show, tr: &mut Tracks, si: usize, sec: &Sec) -> bool {
    let sh = &pass.p.blocks.slow_sheet;
    if !sh.on || sec.bars < sh.min_bars {
        return false;
    }
    let quiet_part = matches!(sec.seg.kind, SectionKind::Intro | SectionKind::Break) && (sec.kick_absent || sec.seg.energy < 0.45);
    let deep_groove = matches!(sec.seg.kind, SectionKind::Verse | SectionKind::Other | SectionKind::Bridge) && sec.seg.energy < 0.55 && pass.p.movement < 0.4 && sec.bars >= 16.0;
    if !(quiet_part || deep_groove) {
        return false;
    }
    let (s, e) = (sec.s, sec.e);
    let len = (e - s).max(4.0);
    let (period, dir) = if sh.direction == WaveDirection::PingPong { (len, WaveDirection::PingPong) } else { (len, sh.direction) };
    let lvl = sh.level * pass.master * (0.7 + 0.3 * sec.seg.energy);
    let mut c = cue(s, e, Color::kelvin(sh.kelvin), lvl);
    // the band starts off-stage at the section start: phase so beat s → position 0
    let ph = (-(s / period)).rem_euclid(1.0) as f32;
    c.effect = Some(Effect::Wave(WaveParams { period_beats: period as f32, width: sh.width, softness: sh.softness, direction: dir, floor: 0.04, centre: ph }));
    c.fade_in = 2.0f64.min(len / 4.0);
    c.layer = Some(Layer::Movement);
    replace_on(show, tr.primary, s, e, vec![c]);
    let mut bars = cue(s, e, Color::kelvin(sh.kelvin), 0.08 * pass.master);
    bars.layer = Some(Layer::Wash);
    replace_on(show, tr.secondary, s, e, vec![bars]);
    let mut w = cue(s, e, Color::WHITE, 1.0);
    w.effect = Some(Effect::Whites(WhitesParams { kelvin: sh.kelvin, spread: 0.0, steps: vec![] }));
    tr.whites.push(w);
    pass.mark(
        si,
        "slow_sheet",
        s,
        e,
        format!(
            "Slow Sheet: {:.0}-bar {}{} → a soft {:.0} K band drifting {} once across the section, off the beat; bars a dim floor",
            sec.bars,
            kind_name(sec.seg.kind),
            if sec.kick_absent { " without a kick" } else { " at low energy" },
            sh.kelvin,
            match dir {
                WaveDirection::Forward => "left → right",
                WaveDirection::Backward => "right → left",
                WaveDirection::PingPong => "there and back",
            }
        ),
    );
    true
}

// ------------------------------------------------------------------ restraint: dark until the beat

/// Restraint ≥ 0.5: an intro that doesn't groove yet stays dark (the room starts dark; Unfurl
/// brings it in), unless a block already lights it (Single Source / Slow Sheet).
fn dark_until_the_beat(pass: &mut Pass, show: &mut Show, tr: &mut Tracks, secs: &[Sec]) {
    if pass.p.restraint < 0.5 {
        return;
    }
    for (si, sec) in secs.iter().enumerate() {
        if sec.seg.kind != SectionKind::Intro || pass.claimed[si] {
            continue;
        }
        if sec.seg.energy >= 0.6 {
            // a DJ intro that already grooves: dark, then its last phrase unfurls into the track
            if sec.bars < 16.0 {
                continue;
            }
            let cut = sec.e - 32.0;
            replace_on(show, tr.primary, sec.s, cut, vec![]);
            replace_on(show, tr.secondary, sec.s, cut, vec![]);
            pass.claimed[si] = true;
            let why = format!("Restraint: the grooving intro stays dark until its last phrase (energy {:.2})", sec.seg.energy);
            if let Some(w) = pass.whys.get_mut(si) {
                w.push(why);
            }
            if pass.p.blocks.unfurl.on && !pass.unfurled {
                let mut c = cue(cut, sec.e, Color::kelvin(3500.0), 0.6 * pass.master);
                c.effect = Some(Effect::Reveal(RevealParams { order: pass.p.blocks.unfurl.order, fade: 0.12, furl: false }));
                c.layer = Some(Layer::Movement);
                tr.mask.push(c);
                pass.unfurled = true;
                pass.mark(si, "unfurl", cut, sec.e, "Unfurl: the intro's last phrase reveals the rig pair by pair, out of the dark".into());
            }
            continue;
        }
        replace_on(show, tr.primary, sec.s, sec.e, vec![]);
        replace_on(show, tr.secondary, sec.s, sec.e, vec![]);
        pass.claimed[si] = true;
        if let Some(w) = pass.whys.get_mut(si) {
            w.push(format!("Restraint: the intro stays dark (energy {:.2}, the beat isn't in yet)", sec.seg.energy));
        }
    }
}

// ------------------------------------------------------------------ 13 Unfurl

fn unfurl(pass: &mut Pass, tr: &mut Tracks, secs: &[Sec]) {
    let u = pass.p.blocks.unfurl.clone();
    if !u.on {
        return;
    }
    // the first section where the beat enters after a sparse start (not a drop: that keeps its impact)
    let entry = (1..secs.len()).filter(|_| !pass.unfurled).find(|&i| !secs[i].kick_absent && (secs[i - 1].kick_absent || secs[i - 1].seg.kind == SectionKind::Intro) && !pass.claimed[i] && secs[i].seg.kind != SectionKind::Drop);
    if let Some(i) = entry {
        let sec = &secs[i];
        let prev_bars = secs[i - 1].bars;
        let bars = if u.bars > 0.0 { u.bars as f64 } else if prev_bars >= 32.0 { 16.0 } else { 8.0 };
        let (s, e) = (sec.s, (sec.s + bars * 4.0).min(sec.e));
        if e - s >= 8.0 {
            let mut c = cue(s, e, Color::kelvin(3500.0), 0.6 * pass.master);
            c.effect = Some(Effect::Reveal(RevealParams { order: u.order, fade: 0.12, furl: false }));
            c.layer = Some(Layer::Movement);
            tr.mask.push(c);
            pass.mark(
                i,
                "unfurl",
                s,
                e,
                format!(
                    "Unfurl: the beat enters here after a sparse {} → wedges come on {} over {:.0} bars, then hold",
                    kind_name(secs[i - 1].seg.kind),
                    match u.order {
                        RevealOrder::EndsIn => "pair by pair from the ends to the centre",
                        RevealOrder::CentreOut => "from the centre outwards",
                        RevealOrder::Forward => "left to right",
                        RevealOrder::Backward => "right to left",
                        RevealOrder::Random => "one by one at random",
                    },
                    bars
                ),
            );
        }
    }
    if u.furl_outro {
        if let Some(i) = secs.iter().rposition(|s| s.seg.kind == SectionKind::Outro) {
            let sec = &secs[i];
            if !pass.claimed[i] && sec.bars >= 8.0 {
                let s = (sec.e - 32.0).max(sec.s);
                let mut c = cue(s, sec.e, Color::kelvin(3500.0), 0.5 * pass.master);
                c.effect = Some(Effect::Reveal(RevealParams { order: u.order, fade: 0.15, furl: true }));
                c.layer = Some(Layer::Movement);
                tr.mask.push(c);
                pass.mark(i, "unfurl", s, sec.e, "Furl: the outro's last phrase switches the wedges off in reverse order".into());
            }
        }
    }
}

// ------------------------------------------------------------------ 14 Compression

fn section_at(secs: &[Sec], beat: f64) -> usize {
    secs.iter().position(|s| beat >= s.s && beat < s.e).unwrap_or(secs.len().saturating_sub(1))
}

fn compression(pass: &mut Pass, tr: &mut Tracks, secs: &[Sec]) {
    let cp = pass.p.blocks.compression.clone();
    if !cp.on {
        return;
    }
    let ap = ApertureParams { width_from: 1.0, width_to: cp.width_to, centre: 0.5, edge: cp.edge, brighten: true, release: ApertureRelease::Snap };
    let low_movement = pass.p.movement < 0.4;
    let pick = |k: usize| cp.every == "all" || (k % 2 == 0) == low_movement;
    // the generator's Build cues (one per build into a drop), in order: alternate with Build
    // (the mask goes on each group's own track, so wedges and bars each close to their centre)
    let mut k = 0;
    let mut done = vec![];
    let mut keep = Vec::with_capacity(tr.accents.len());
    for c in std::mem::take(&mut tr.accents) {
        if !matches!(c.effect, Some(Effect::Build(ref bp)) if !bp.user) {
            keep.push(c);
            continue;
        }
        let this = k;
        k += 1;
        if c.end - c.start < 16.0 || !pick(this) {
            keep.push(c);
            continue;
        }
        let mut m = cue(c.start, c.end, Color::WHITE, 1.0);
        m.effect = Some(Effect::Aperture(ap.clone()));
        m.layer = Some(Layer::Movement);
        tr.mask.push(m.clone());
        tr.mask2.push(m);
        done.push((c.start, c.end, this));
    }
    tr.accents = keep;
    // builds without a Build cue (build_drama 0): the mask over the build's last 8 bars
    if k == 0 {
        let mut j = 0;
        for i in 0..secs.len().saturating_sub(1) {
            if secs[i].seg.kind != SectionKind::Build || secs[i + 1].seg.kind != SectionKind::Drop || secs[i].bars < 8.0 {
                continue;
            }
            let this = j;
            j += 1;
            if !pick(this) {
                continue;
            }
            let drop = secs[i + 1].s;
            let hold = if pass.p.blocks_hold() { 1.0 } else { 0.0 };
            let s = (drop - 32.0).max(secs[i].s);
            let mut c = cue(s, drop - hold, Color::WHITE, 1.0);
            c.effect = Some(Effect::Aperture(ap.clone()));
            c.layer = Some(Layer::Movement);
            tr.mask.push(c.clone());
            tr.mask2.push(c);
            done.push((s, drop, this));
        }
    }
    for (s, e, n) in done {
        let si = section_at(secs, s);
        pass.mark(
            si,
            "compression",
            s,
            e,
            format!(
                "Compression: build {} ({:.0} bars){} → the lit width closes to {:.0} % in the centre, brighter as it narrows, then snaps open at the drop",
                n + 1,
                (e - s) / 4.0,
                if cp.every == "all" { "" } else if low_movement { ", low movement: odd builds compress, even builds use Build" } else { ", alternating with Build" },
                cp.width_to * 100.0
            ),
        );
    }
}

// ------------------------------------------------------------------ 15 Zoetrope Accents

fn zoetrope(pass: &mut Pass, tr: &mut Tracks, secs: &[Sec]) {
    let z = pass.p.blocks.zoetrope.clone();
    if !z.on || pass.p.strobe <= 0.0 {
        return;
    }
    if z.hard_only && pass.p.strobe < 0.6 {
        pass.notes.push("Zoetrope Accents is on for hard drops but strobe is under 0.6: no flashes".into());
        return;
    }
    let mpb_ms = 60000.0 / pass.a.bpm.max(1.0);
    let min_gap = z.min_gap_ms.max(125.0) as f64 / mpb_ms; // beats; ≤ 8 Hz
    let an: &Analysis = pass.a;
    let hit_beats = |t0: f64, t1: f64| -> Vec<f64> {
        let mut v: Vec<f64> = vec![];
        for h in an.hits.iter().filter(|h| h.t >= t0 && h.t < t1) {
            let b = an.beat_at(h.t) - an.downbeat_phase as f64;
            if v.last().is_none_or(|l| b - l >= min_gap) {
                v.push(b);
            }
        }
        v
    };
    let top_drop = secs.iter().filter(|s| s.seg.kind == SectionKind::Drop).map(|s| s.seg.energy).fold(0f32, f32::max);
    let mut fired = vec![];
    for (si, sec) in secs.iter().enumerate() {
        if sec.seg.kind != SectionKind::Drop || pass.claimed[si] {
            continue;
        }
        let hard = sec.seg.energy >= top_drop - 0.08 && sec.seg.energy >= 0.6;
        if z.hard_only && !hard {
            continue;
        }
        let drummy = sec.snares_per_bar >= 1.5 && (sec.kicks_per_bar < 3.5 || sec.snares_per_bar >= 0.5 * sec.kicks_per_bar);
        if !drummy {
            continue;
        }
        // runs of max_bars, rested for rest_bars (never more than 8 bars of flashing in a row)
        let run = (z.max_bars.clamp(1.0, 8.0) * 4.0) as f64;
        let rest = (z.rest_bars.max(1.0) * 4.0) as f64;
        let mut s = sec.s + 4.0; // after the drop hit
        while s + 4.0 <= sec.e {
            let e = (s + run).min(sec.e);
            let ts = hit_beats(pass.secs_of(s), pass.secs_of(e));
            let ts: Vec<f64> = ts.into_iter().filter(|b| *b >= s && *b < e).collect();
            if ts.len() >= 4 {
                let mut c = cue(s, e, Color::WHITE, pass.master);
                let n = ts.len();
                c.effect = Some(Effect::Hits(HitsParams { times: ts, decay_beats: z.decay_beats, floor: 0.0 }));
                c.layer = Some(Layer::Strobe);
                tr.accents.push(c);
                fired.push((si, s, e, n, sec.snares_per_bar, sec.kicks_per_bar));
            }
            s = e + rest;
        }
    }
    // rolls into drops: the flashes stutter at the roll's rate
    for r in &pass.a.rolls {
        let (rs, re) = (pass.grid(r.start), pass.grid(r.end));
        let Some(di) = secs.iter().position(|s| s.seg.kind == SectionKind::Drop && s.s >= re - 0.5 && s.s - re <= 8.0) else { continue };
        let drop = secs[di].s;
        let end = (re + 0.5).min(drop - 1.0);
        if end - rs < 1.0 {
            continue;
        }
        let ts: Vec<f64> = hit_beats(r.start - 0.01, r.end + 0.01).into_iter().filter(|b| *b < end).collect();
        if ts.len() < 3 {
            continue;
        }
        let mut c = cue(rs, end, Color::WHITE, pass.master);
        c.effect = Some(Effect::Hits(HitsParams { times: ts, decay_beats: z.decay_beats.min(0.12), floor: 0.0 }));
        c.layer = Some(Layer::Strobe);
        // the roll wins over the build underneath it
        tr.accents.push(c);
        let si = section_at(secs, rs);
        pass.mark(si, "zoetrope", rs, end, format!("Zoetrope: a {}-hit drum roll into the drop → flashes stutter at the roll's rate", r.count));
    }
    for (si, s, e, n, sn, kk) in fired {
        pass.mark(si, "zoetrope", s, e, format!("Zoetrope Accents: hard drop with {sn:.1} snare/stab hits per bar vs {kk:.1} kicks → black, one white flash per hit ({n} flashes, ≤ 8 Hz), then {:.0} bars rest", z.rest_bars));
    }
}

// ------------------------------------------------------------------ 20 Freeze Frame

fn freeze(pass: &mut Pass, tr: &mut Tracks, secs: &[Sec]) {
    let fz = pass.p.blocks.freeze.clone();
    if !fz.on {
        return;
    }
    for g in &pass.a.gaps {
        let (gs, ge) = (pass.grid(g.start), pass.grid(g.end));
        if ge - gs < 0.25 {
            continue;
        }
        let next_drop = secs.iter().find(|s| s.seg.kind == SectionKind::Drop && s.s >= ge - 0.75 && s.s - ge <= 1.5).map(|s| s.s);
        let mode = match fz.mode.as_str() {
            "freeze" => FreezeMode::Freeze,
            "cut" => FreezeMode::Cut,
            "single" => FreezeMode::Single,
            _ => {
                if next_drop.is_some() {
                    FreezeMode::Cut
                } else if ge - gs >= 4.0 {
                    FreezeMode::Single
                } else {
                    FreezeMode::Freeze
                }
            }
        };
        let end = match (mode, next_drop) {
            (FreezeMode::Cut, Some(d)) => {
                // the real silence replaces the generic pre-drop black
                tr.accents.retain(|c| !(c.intensity == 0.0 && (c.end - d).abs() < 1e-6 && c.effect.is_none()));
                d
            }
            _ => ge,
        };
        let mut c = cue(gs, end, Color::BLACK, 1.0);
        c.effect = Some(Effect::Freeze(FreezeParams { at: gs, mode }));
        c.layer = Some(Layer::Accent);
        tr.freeze.push(c);
        // the return gets a hit when it's an impact (and nothing hits there already)
        let impact = pass.a.impacts.iter().any(|t| (pass.grid(*t) - ge).abs() <= 1.0);
        let hit_there = tr.accents.iter().any(|c| (c.start - end).abs() < 1.0 && c.intensity > 0.0);
        let mut returns = "";
        if impact && !hit_there && pass.p.strobe > 0.0 {
            let mut h = cue(end, end + 1.0, Color::WHITE, pass.master);
            h.intensity_to = Some(0.0);
            h.layer = Some(Layer::Accent);
            tr.accents.push(h);
            returns = ", the return hits white";
        }
        let si = section_at(secs, gs);
        pass.mark(
            si,
            "freeze",
            gs,
            end,
            format!(
                "Freeze Frame: the music stops dead for {:.1} beats ({:.0} dB down) → {}{}",
                ge - gs,
                g.depth_db,
                match mode {
                    FreezeMode::Freeze => "the lights freeze exactly where they were",
                    FreezeMode::Cut => "black until the drop (replaces the generic pre-drop black)",
                    FreezeMode::Single => "everything off but the centre wedge",
                },
                returns
            ),
        );
    }
}

// ------------------------------------------------------------------ restraint knob

fn restraint_levels(pass: &Pass, show: &mut Show, tr: &Tracks, secs: &[Sec]) {
    let r = pass.p.restraint.clamp(0.0, 1.0);
    if r <= 0.0 {
        return;
    }
    for ti in [tr.primary, tr.secondary].into_iter().flatten() {
        for c in show.tracks[ti].cues.iter_mut() {
            let si = section_at(secs, c.start);
            if pass.claimed[si] {
                continue; // block looks have their own levels
            }
            let k = match secs[si].seg.kind {
                SectionKind::Drop | SectionKind::Chorus => 1.0 - 0.15 * r,
                SectionKind::Build => 1.0 - 0.3 * r,
                _ => 1.0 - 0.5 * r,
            };
            c.intensity *= k;
            if let Some(t) = c.intensity_to.as_mut() {
                *t *= k;
            }
        }
    }
}

// ------------------------------------------------------------------ 11 Earned Colour

fn earned_colour(pass: &mut Pass, show: &mut Show, tr: &mut Tracks, secs: &[Sec]) {
    let ec = pass.p.blocks.earned_colour.clone();
    if !ec.on {
        return;
    }
    let drops: Vec<usize> = (0..secs.len())
        .filter(|&i| secs[i].seg.kind == SectionKind::Drop || (secs[i].seg.kind == SectionKind::Chorus && secs[i].seg.energy >= 0.90))
        .collect();
    let end = secs.last().map(|s| s.e).unwrap_or(0.0);
    let earn: Option<(f64, String)> = match ec.earn.as_str() {
        "never" => None,
        "first_drop" => drops.first().map(|&i| (secs[i].s, "the first drop".to_string())),
        "last_drop" => drops.last().map(|&i| (secs[i].s, "the last drop".to_string())),
        x if x.starts_with("fraction:") => x[9..].parse::<f64>().ok().map(|f| {
            let b = secs[0].s + (end - secs[0].s) * f.clamp(0.0, 1.0);
            let b = (b / 32.0).round() * 32.0;
            (b, format!("{:.0} % into the track", f * 100.0))
        }),
        _ => {
            // the biggest drop: highest energy, an impact on its downbeat breaks ties
            let score = |i: usize| secs[i].seg.energy + if pass.a.impacts.iter().any(|t| (t - secs[i].seg.start).abs() < 2.0 * pass.a.beat_period()) { 0.05 } else { 0.0 };
            drops.iter().copied().max_by(|&a, &b| score(a).total_cmp(&score(b)).then(b.cmp(&a))).map(|i| (secs[i].s, format!("the biggest drop (energy {:.2})", secs[i].seg.energy)))
        }
    };
    let until = earn.as_ref().map(|e| e.0).unwrap_or(f64::INFINITY);
    for (si, sec) in secs.iter().enumerate() {
        let (s, e) = (sec.s, sec.e.min(until));
        if e <= s {
            continue;
        }
        let k = match sec.seg.kind {
            SectionKind::Intro | SectionKind::Outro | SectionKind::Break => ec.warm_k,
            SectionKind::Build => 5000.0,
            SectionKind::Drop | SectionKind::Chorus => ec.cool_k,
            _ => 4000.0,
        };
        // block looks with their own whites keep them
        if tr.whites.iter().any(|w| w.start <= s && w.end >= e) {
            continue;
        }
        let mut w = cue(s, e, Color::WHITE, 1.0);
        w.effect = Some(Effect::Whites(WhitesParams { kelvin: k, spread: 1200.0, steps: vec![ec.warm_k, 4000.0, ec.cool_k] }));
        w.layer = Some(Layer::Wash);
        tr.whites.push(w);
        let _ = si;
    }
    match &earn {
        Some((b, why)) if *b <= secs[0].s + 1.0 => {
            pass.mark(0, "earned_colour", secs[0].s, *b, format!("Earned Colour: {why} opens the track, so colour is there from the start"));
        }
        Some((b, why)) => {
            let si = section_at(secs, *b);
            pass.mark(si, "earned_colour", secs[0].s, *b, format!("Earned Colour: whites only ({:.0}–{:.0} K by section) until {why}; colour arrives here", ec.warm_k, ec.cool_k));
            if let Some(sig) = ec.signature {
                for ti in [tr.primary, tr.secondary].into_iter().flatten() {
                    for c in show.tracks[ti].cues.iter_mut().filter(|c| c.start >= *b) {
                        if c.intensity <= 0.0 {
                            continue;
                        }
                        c.color = sig;
                        c.color_to = None;
                        match c.effect.as_mut() {
                            Some(Effect::Chase { colors, .. }) | Some(Effect::Alternate { colors, .. }) => *colors = vec![sig, Color::kelvin(ec.cool_k)],
                            Some(Effect::Rainbow { .. }) => c.effect = None,
                            Some(Effect::Motif(fx)) => {
                                for x in fx.colors.iter_mut().filter(|x| **x != Color::BLACK) {
                                    *x = sig;
                                }
                            }
                            _ => {}
                        }
                    }
                }
                pass.mark(si, "earned_colour", *b, end, format!("signature colour #{:02x}{:02x}{:02x} from here on, only in this track", sig.r, sig.g, sig.b));
            }
        }
        None => {
            pass.mark(0, "earned_colour", secs[0].s, end, "Earned Colour: whites only for the whole track (no drop earns colour)".into());
        }
    }
}

// ------------------------------------------------------------------ 19 Slow Accretion

fn accretion(pass: &mut Pass, show: &mut Show, tr: &mut Tracks, secs: &[Sec]) {
    let ac = pass.p.blocks.accretion.clone();
    if ac.in_track {
        // section k may use the first k layers of pulse → movement → strobe → colour
        let order = [Layer::Pulse, Layer::Movement, Layer::Strobe, Layer::Colour];
        let mut lit = 0usize;
        for (si, sec) in secs.iter().enumerate() {
            let allowed = LayerMask::from_layers(&order[..lit.min(order.len())]);
            if sec.seg.energy > 0.05 {
                lit += 1;
            }
            if allowed.is_all() {
                continue;
            }
            let (s, e) = (sec.s, sec.e);
            for ti in [tr.primary, tr.secondary].into_iter().flatten() {
                for c in show.tracks[ti].cues.iter_mut().filter(|c| c.start >= s && c.start < e) {
                    degrade(c, allowed);
                }
            }
            tr.accents.retain(|c| !(c.start >= s && c.start < e && c.intensity > 0.0 && matches!(infer_layer(c), Layer::Strobe | Layer::Accent) && !allowed.allows(Layer::Strobe)));
            if !allowed.allows(Layer::Colour) && !tr.whites.iter().any(|w| w.start <= s && w.end >= e) {
                let mut w = cue(s, e, Color::WHITE, 1.0);
                w.effect = Some(Effect::Whites(WhitesParams { kelvin: 4000.0, spread: 1500.0, steps: vec![2700.0, 4000.0, 6500.0] }));
                tr.whites.push(w);
            }
            pass.mark(si, "accretion", s, e, format!("Slow Accretion (in track): this section may use {}", allowed.names().join(", ")));
        }
    }
    if ac.tag_layers {
        for t in show.tracks.iter_mut() {
            for c in t.cues.iter_mut() {
                if c.layer.is_none() {
                    c.layer = Some(infer_layer(c));
                }
            }
        }
        for c in tr.mask.iter_mut().chain(tr.mask2.iter_mut()).chain(tr.whites.iter_mut()).chain(tr.freeze.iter_mut()) {
            if c.layer.is_none() {
                c.layer = Some(infer_layer(c));
            }
        }
        for c in tr.accents.iter_mut() {
            if c.layer.is_none() {
                c.layer = Some(if c.effect.is_none() && c.strobe.is_none() { Layer::Accent } else { infer_layer(c) });
            }
        }
    }
}

/// Statically strip what a layer budget doesn't allow (the per-track Accretion rule).
fn degrade(c: &mut Cue, m: LayerMask) {
    if !m.allows(Layer::Strobe) {
        c.strobe = None;
    }
    let mfam = if let Some(Effect::Motif(fx)) = &c.effect { Some(fx.family) } else { None };
    let pulse = matches!(c.effect, Some(Effect::Pulse { .. }) | Some(Effect::Sparkle { .. }) | Some(Effect::Notes(_))) || mfam == Some(crate::motif::Family::Pulse);
    let movement = matches!(c.effect, Some(Effect::Chase { .. }) | Some(Effect::Run { .. }) | Some(Effect::Rainbow { .. }) | Some(Effect::Alternate { .. }) | Some(Effect::Wave(_)) | Some(Effect::Motion(_))) || matches!(mfam, Some(crate::motif::Family::Chase | crate::motif::Family::Run | crate::motif::Family::Alternate));
    if (pulse && !m.allows(Layer::Pulse)) || (movement && !m.allows(Layer::Movement)) {
        if let Some(Effect::Chase { colors, .. }) | Some(Effect::Alternate { colors, .. }) | Some(Effect::Motif(crate::motif::MotifFx { colors, .. })) | Some(Effect::Motion(crate::motion::MotionFx { colors, .. })) = &c.effect {
            if let Some(&first) = colors.first() {
                c.color = first;
            }
        }
        c.effect = None;
    }
}

impl GenParams {
    /// The generator holds the beat before a drop black (`blackout_before_drop`).
    fn blocks_hold(&self) -> bool {
        self.blackout_before_drop
    }
}
