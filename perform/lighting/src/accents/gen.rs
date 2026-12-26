//! [accents] The grammar: each selected accent becomes one or two short overlay cues at its
//! exact time, on tracks above everything else, and the report the timeline lane and the why
//! line read.
//!
//! **Timing.** A show's times are beats of the track's own grid, as f64. An accent at `t_ms`
//! starts at `(t_ms − beat_offset_ms) / ms_per_beat` beats: no quantising, and the renderer maps
//! it back to the same millisecond of deck position (the latency-compensated position the
//! beat-locked cues use, so accents and beats share one clock). `AccentParams::lead_ms` moves
//! every accent earlier by a fixed amount if a rig needs it (0 by default, like the beat cues).
//!
//! **Cohesion.** One accent colour per track (the scheme's accent at the track's peak section),
//! one place per signature group, derived from the motif's shape: a centre-out motif gets its
//! stab light on the outer pair (the counter-position), anything else on the centre pair. The
//! overlay mixes into the look underneath and ducks around itself; the motif never stops.

use serde::{Deserialize, Serialize};

use super::data::{AccentSet, Kind};
use super::fx::{AccentFx, Shape};
use super::select::{self, GroupPick, Plan, Treated, Treatment};
use crate::analysis::Analysis;
use crate::blocks::{BlockSpan, Layer};
use crate::generate::GenParams;
use crate::show::{Color, Cue, Effect, GroupTrack, Show};

/// One accent in the timeline lane (`show.accents.marks`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct AccentMark {
    /// The accent's moment, show timebase (beats for generated shows), exact.
    pub t: f64,
    /// Track ms (the analysis value, untouched).
    pub ms: f64,
    /// Length, show timebase.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dur: f64,
    pub kind: String,
    pub strength: f32,
    #[serde(default, skip_serializing_if = "neg")]
    pub group: i32,
    /// Position inside its beat on the show's grid, 0..1.
    pub phase: f32,
    /// Lit: the treatment id (`select::Treatment::id`). Empty = not lit.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub how: String,
    /// Not lit: why (`select::Skip::id`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub skip: String,
}

fn is_zero(x: &f64) -> bool {
    *x == 0.0
}
fn neg(x: &i32) -> bool {
    *x < 0
}

/// A signature group in the report.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct GroupReport {
    pub id: i32,
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// Hits in the track / hits lit.
    pub count: usize,
    pub treated: usize,
    /// First lit hit, track seconds.
    pub first_s: f64,
    pub how: String,
    pub color: Color,
    /// "off-beat synth stab ×48 from 0:32: pixel-bar dashes in amber".
    pub why: String,
    pub why_ja: String,
}

/// `show.accents`: what the accent pass did, for the timeline lane and the why line.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct AccentReport {
    pub source: String,
    pub total: usize,
    pub treated: usize,
    pub safe: bool,
    /// Minimum gap kept between flash onsets, ms.
    pub flash_gap_ms: f64,
    pub why: String,
    pub why_ja: String,
    pub groups: Vec<GroupReport>,
    pub marks: Vec<AccentMark>,
    /// Per show section: "synth stab ×12 → pixel-bar dashes in amber; vocal shout → white pop".
    pub sections: Vec<String>,
    pub sections_ja: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Primary,
    Secondary,
    All,
}

struct Pal {
    main: Color,
    contrast: Color,
    accent: Color,
}

fn nonblack(c: Color, or: Color) -> Color {
    if c == Color::BLACK {
        or
    } else {
        c
    }
}

/// Can `c` be told from `main` as a flash on top of it: far enough in colour, and not darker.
fn stands_apart(c: Color, main: Color) -> bool {
    if c == Color::BLACK {
        return false;
    }
    let d = |p: u8, q: u8| (p as f32 - q as f32) * (p as f32 - q as f32);
    let dist = (d(c.r, main.r) + d(c.g, main.g) + d(c.b, main.b)).sqrt() / 441.7;
    let luma = |x: Color| 0.2126 * x.r as f32 + 0.7152 * x.g as f32 + 0.0722 * x.b as f32;
    dist >= 0.3 && luma(c) >= 0.6 * luma(main)
}

/// The zone of mirror pair `k` of `pairs` (0 = the centre pair).
fn pair_zone(k: usize, pairs: usize) -> (f32, f32) {
    let w = 1.0 / pairs.max(1) as f32;
    (k as f32 * w, (k + 1) as f32 * w)
}

/// Where a signature's ping sits: the motif's counter-position, one pair inwards for the higher
/// half of the group's pitches.
fn group_pair(shape: Option<crate::motif::Shape>, rank: usize, pitch_rank: Option<f32>) -> usize {
    // 5 pairs on MAIN; zones are relative, so any even row works
    let home: usize = match shape {
        Some(crate::motif::Shape::CentreOut) => 4,
        _ => 0,
    };
    // a second wedge signature takes the middle pair
    let home = if rank > 0 { 2 } else { home };
    match pitch_rank {
        Some(r) if r >= 0.5 => {
            if home >= 2 {
                home - 1
            } else {
                home + 1
            }
        }
        _ => home,
    }
}

struct Build<'a> {
    p: &'a GenParams,
    set: &'a AccentSet,
    mpb: f64,
    pal: Pal,
    shape: Option<crate::motif::Shape>,
    level: f32,
    safe: bool,
}

impl<'a> Build<'a> {
    fn beats(&self, ms: f64) -> f64 {
        ms / self.mpb
    }

    fn cue(&self, start: f64, len_beats: f64, color: Color, fx: AccentFx) -> Cue {
        Cue { start, end: start + len_beats.max(1e-3), color, intensity: self.level, effect: Some(Effect::Accent(fx)), layer: Some(Layer::Accent), ..Default::default() }
    }

    /// A ping-shaped overlay: `len_ms` long, at least two render frames held at full.
    fn ping(&self, t: &Treated, zone: (f32, f32), band: (f32, f32), len_ms: f64, duck: f32, depth: f32) -> AccentFx {
        let ac = &self.set.accents[t.idx];
        let peak = ((0.55 + 0.45 * ac.strength) * (0.6 + 0.4 * ac.confidence) * depth).clamp(0.05, 1.0);
        let (peak, attack) = if self.safe { (peak * 0.5, 0.3) } else { (peak, 0.0) };
        AccentFx { shape: Shape::Ping, lo: zone.0, hi: zone.1, peak, hold: (50.0 / len_ms.max(1.0)).clamp(0.05, 0.6) as f32, attack, duck, y0: band.0, y1: band.1, period: 0.5, kind: ac.kind.id().into(), group: ac.group }
    }

    /// [rows] Along the bars Off (pixel effects off): a swell brightens each bar whole instead of climbing it.
    fn swell_floor(&self) -> f32 {
        if self.p.spatial.pixel_fx == "off" {
            1.0
        } else {
            0.0
        }
    }

    fn ping_len_ms(&self, dur_ms: f64, lo: f64, hi: f64) -> f64 {
        let d = if dur_ms > 0.0 { dur_ms } else { 160.0 };
        let d = d.clamp(lo, hi);
        if self.safe {
            d.max(300.0)
        } else {
            d
        }
    }

    /// The cues for one accent; `start` = its moment on the show timebase.
    fn cues(&self, t: &Treated, g: Option<&GroupPick>, start: f64, energy: f32, next_beat_gap: f64) -> Vec<(Target, Cue)> {
        let ac = &self.set.accents[t.idx];
        let loud = energy >= 0.35;
        let duck = if loud { 0.3 + 0.3 * ac.strength } else { 0.1 };
        let pitch_rank = g.and_then(|g| {
            let pc = ac.pitch_class?;
            (g.pitches.len() >= 2).then(|| g.pitches.iter().position(|x| *x == pc).unwrap_or(0) as f32 / (g.pitches.len() - 1) as f32)
        });
        let rank = g.map(|g| g.rank).unwrap_or(0);
        // the second signature answers in the contrast colour; the first owns the accent colour
        let sig_colour = if rank == 0 { self.pal.accent } else { self.pal.contrast };
        let colour = if g.is_some() { sig_colour } else { self.pal.accent };
        let mut out = vec![];
        match t.treatment {
            Treatment::PairPing => {
                let len = self.ping_len_ms(ac.dur_ms, 110.0, 420.0);
                let pair = if g.is_some() { group_pair(self.shape, rank, pitch_rank) } else { 2 };
                let fx = self.ping(t, pair_zone(pair, 5), (0.0, 1.0), len, duck, 1.0);
                out.push((Target::Primary, self.cue(start, self.beats(len), colour, fx)));
            }
            Treatment::BarDash => {
                let len = self.ping_len_ms(ac.dur_ms, 110.0, 420.0);
                // a 4-segment dash across every bar; it steps up the bar with the pitch
                let c = 0.3 + 0.4 * pitch_rank.unwrap_or(0.5);
                let fx = self.ping(t, (0.0, 1.0), (c - 0.125, c + 0.125), len, if loud { 0.55 } else { 0.25 }, 1.0);
                out.push((Target::Secondary, self.cue(start, self.beats(len), colour, fx)));
            }
            Treatment::FacePop => {
                let len = self.ping_len_ms(ac.dur_ms, 180.0, 380.0);
                let fx = self.ping(t, (0.0, 0.4), (0.0, 1.0), len, 0.5, 1.0);
                out.push((Target::Primary, self.cue(start, self.beats(len), Color::WHITE, fx)));
            }
            Treatment::OrchHit => {
                let len = self.ping_len_ms(ac.dur_ms.max(self.mpb), 250.0, 2.0 * self.mpb);
                let fx = self.ping(t, (0.6, 1.0), (0.0, 1.0), len, 0.4, 1.0);
                out.push((Target::Primary, self.cue(start, self.beats(len), self.pal.contrast, fx)));
                let fx = self.ping(t, (0.0, 1.0), (0.0, 1.0), len, 0.0, 0.85);
                out.push((Target::Secondary, self.cue(start, self.beats(len), self.pal.contrast, fx)));
            }
            Treatment::RollSnap => {
                let len = self.ping_len_ms(ac.dur_ms, 110.0, 200.0);
                let fx = self.ping(t, (0.0, 1.0), (0.0, 1.0), len, 0.0, 1.0);
                out.push((Target::Primary, self.cue(start, self.beats(len), colour, fx)));
            }
            Treatment::Swell => {
                // the cue ends on the landing: it starts the lead-in (1–4 beats of it) before
                let len = (if ac.lead_ms > 0.0 { ac.lead_ms } else { 2.0 * self.mpb }).clamp(self.mpb, 4.0 * self.mpb);
                let peak = (0.5 + 0.4 * ac.strength) * if self.safe { 0.7 } else { 1.0 };
                let fx = AccentFx { shape: Shape::Swell, peak, duck: 0.4, kind: ac.kind.id().into(), group: ac.group, y0: self.swell_floor(), ..Default::default() };
                out.push((Target::Secondary, self.cue(start - self.beats(len), self.beats(len), colour, fx)));
            }
            Treatment::RiserBloom => {
                let len = self.mpb;
                let peak = (0.45 + 0.45 * ac.strength) * if self.safe { 0.7 } else { 1.0 };
                let fx = AccentFx { shape: Shape::Swell, peak, duck: 0.0, kind: ac.kind.id().into(), group: ac.group, y0: self.swell_floor(), ..Default::default() };
                out.push((Target::All, self.cue(start - self.beats(len), self.beats(len), colour, fx)));
            }
            Treatment::ImpactHit => {
                let hit = (0.5 * self.mpb).max(if self.safe { 300.0 } else { 200.0 });
                let fx = self.ping(t, (0.0, 1.0), (0.0, 1.0), hit, 0.0, 1.0);
                out.push((Target::All, self.cue(start, self.beats(hit), Color::WHITE, fx)));
                // then black, to the next beat line (at least 150 ms, at most a beat)
                if self.p.strobe > 0.0 {
                    let black = (next_beat_gap * self.mpb - hit).clamp(150.0, self.mpb);
                    let fx = AccentFx { shape: Shape::Black, kind: ac.kind.id().into(), group: ac.group, ..Default::default() };
                    out.push((Target::All, self.cue(start + self.beats(hit), self.beats(black), Color::BLACK, fx)));
                }
            }
            Treatment::SubFall => {
                let len = ac.dur_ms.clamp(self.mpb, 4.0 * self.mpb);
                let fx = AccentFx { shape: Shape::Fall, peak: 0.5 + 0.4 * ac.strength, duck: 0.5, kind: ac.kind.id().into(), group: ac.group, ..Default::default() };
                out.push((Target::Secondary, self.cue(start, self.beats(len), self.pal.main, fx)));
                // the wedges duck with it and come back as it drains
                let fx = AccentFx { shape: Shape::Fall, lo: 2.0, hi: 3.0, peak: 0.0, duck: 0.6, kind: ac.kind.id().into(), group: ac.group, ..Default::default() };
                out.push((Target::Primary, self.cue(start, self.beats(len), self.pal.main, fx)));
            }
            Treatment::Blackout => {
                let fx = AccentFx { shape: Shape::Black, kind: ac.kind.id().into(), group: ac.group, ..Default::default() };
                out.push((Target::All, self.cue(start, self.beats(ac.dur_ms.max(60.0)), Color::BLACK, fx)));
            }
            Treatment::TapeFade => {
                let len = ac.dur_ms.clamp(0.5 * self.mpb, 8.0 * self.mpb);
                let fx = AccentFx { shape: Shape::Fade, kind: ac.kind.id().into(), group: ac.group, ..Default::default() };
                out.push((Target::All, self.cue(start, self.beats(len), Color::BLACK, fx)));
            }
            Treatment::BarsOut => {
                let len = ac.dur_ms.clamp(self.mpb, 8.0 * self.mpb);
                let fx = AccentFx { shape: Shape::Black, kind: ac.kind.id().into(), group: ac.group, ..Default::default() };
                out.push((Target::Secondary, self.cue(start, self.beats(len), Color::BLACK, fx)));
            }
            Treatment::Stutter => {
                // the gate's period: the shortest of ½ / 1 beat that keeps on-edges ≥ the flash gap
                let period = if 0.5 * self.mpb >= super::MIN_FLASH_GAP_MS { 0.5 } else { 1.0 };
                let len = ac.dur_ms.clamp(self.mpb, 4.0 * self.mpb);
                let fx = AccentFx { shape: Shape::Stutter, duck: 0.85, period, kind: ac.kind.id().into(), group: ac.group, ..Default::default() };
                out.push((Target::All, self.cue(start, self.beats(len), Color::BLACK, fx)));
            }
        }
        out
    }
}

/// Track-ms spans the show already punctuates: everything on its `all` accent track, strobes,
/// builds, freezes and Zoetrope hits. Long dark holds on `all` (e.g. ListeningDark) are ignored
/// so accent punctuation can fire inside them.
fn marked(show: &Show) -> Vec<(f64, f64)> {
    let mpb = show.ms_per_beat().max(1.0);
    let mut v = vec![];
    for tr in &show.tracks {
        for c in &tr.cues {
            let (s_ms, e_ms) = (show.to_ms(c.start), show.to_ms(c.end));
            let dark_hold = tr.group == "all" && c.intensity == 0.0 && c.effect.is_none() && (e_ms - s_ms) > 4.0 * mpb;
            let hit = (tr.group == "all" && !dark_hold && !c.effect.as_ref().is_some_and(|e| e.is_mask()))
                || c.strobe.is_some()
                || matches!(c.effect, Some(Effect::Build(_)) | Some(Effect::Freeze(_)) | Some(Effect::Hits(_)));
            if hit {
                v.push((s_ms, e_ms));
            }
        }
    }
    v
}

fn clock(s: f64) -> String {
    crate::ideas::clock(s)
}

fn colour_words(c: Color) -> (&'static str, &'static str) {
    let en = crate::generate::colour_name(c);
    let ja = match en {
        "red" => "赤",
        "orange" => "オレンジ",
        "amber" => "アンバー",
        "yellow" => "黄",
        "lime" => "ライム",
        "green" => "緑",
        "teal" => "ティール",
        "cyan" => "シアン",
        "blue" => "青",
        "purple" => "紫",
        "magenta" => "マゼンタ",
        "pink" => "ピンク",
        "white" => "白",
        "lavender" => "ラベンダー",
        _ => "色",
    };
    (en, ja)
}

/// The accent pass. `palette(si)` = the [main, contrast, accent] colours of analysis section `si`
/// (its scheme's roles, not a phrase's look: looks leave slots dark). No-op
/// unless accents are on and the track has some.
pub fn apply(a: &Analysis, p: &GenParams, show: &mut Show, shape: Option<crate::motif::Shape>, palette: &dyn Fn(usize) -> [Color; 3]) {
    if !p.accents.active() || a.sections.is_empty() || show.sections.is_empty() {
        return;
    }
    let Some(set) = super::resolve(a, p) else { return };
    let plan: Plan = select::select(a, p, &set, &marked(show));
    // one palette for the whole track: the peak section's (the motif's anchor section)
    let peak = a.sections.iter().position(|s| matches!(s.kind, crate::show::SectionKind::Drop | crate::show::SectionKind::Chorus)).or_else(|| (0..a.sections.len()).max_by(|&i, &j| a.sections[i].energy.total_cmp(&a.sections[j].energy))).unwrap_or(0);
    let pal = palette(peak);
    let main = nonblack(pal[0], Color::rgb(255, 160, 0));
    // punctuation must read against the look it lands on: the scheme's accent when it stands
    // apart from the main colour, else its contrast, else white (one-hue schemes)
    let accent = [pal[2], pal[1]].into_iter().find(|c| stands_apart(*c, main)).unwrap_or(Color::WHITE);
    let contrast = [pal[1], pal[2]].into_iter().find(|c| *c != accent && stands_apart(*c, main)).unwrap_or(Color::WHITE);
    let mpb = show.ms_per_beat();
    let b = Build { p, set: &set, mpb, pal: Pal { main, contrast, accent }, shape, level: p.intensity.clamp(0.05, 1.0).max(0.6), safe: p.accents.safe };
    let lead = p.accents.lead_ms.clamp(0.0, 200.0) as f64;
    let (mut prim, mut sec, mut all): (Vec<Cue>, Vec<Cue>, Vec<Cue>) = (vec![], vec![], vec![]);
    let ns = show.sections.len();
    let mut per_sec: Vec<Vec<(Kind, Treatment, Option<usize>, Color)>> = vec![vec![]; ns];
    let mut span: Vec<Option<(f64, f64)>> = vec![None; ns];
    let mut how_of: Vec<Option<Treatment>> = vec![None; set.accents.len()];
    let mut group_colour: Vec<Color> = vec![accent; plan.groups.len()];
    for t in &plan.treated {
        let start = show.from_ms(t.ms - lead);
        let gap = 1.0 - start.rem_euclid(1.0);
        let g = t.group.map(|gi| &plan.groups[gi]);
        let cues = b.cues(t, g, start, a.sections[t.si].energy, gap);
        let si = t.si.min(ns - 1);
        if let Some((_, c)) = cues.first() {
            per_sec[si].push((set.accents[t.idx].kind, t.treatment, t.group, c.color));
            if let Some(gi) = t.group {
                group_colour[gi] = c.color;
            }
        }
        for (target, c) in cues {
            let sp = span[si].get_or_insert((c.start, c.end));
            sp.0 = sp.0.min(c.start);
            sp.1 = sp.1.max(c.end);
            match target {
                Target::Primary => prim.push(c),
                Target::Secondary => sec.push(c),
                Target::All => all.push(c),
            }
        }
        how_of[t.idx] = Some(t.treatment);
    }
    if prim.is_empty() && sec.is_empty() && all.is_empty() {
        return;
    }
    for (group, mut cues) in [(p.primary_group.clone(), prim), (p.secondary_group.clone(), sec), ("all".to_string(), all)] {
        if cues.is_empty() {
            continue;
        }
        cues.sort_by(|x, y| x.start.total_cmp(&y.start));
        show.tracks.push(GroupTrack { group, cues });
    }

    // ---- the report
    let mut rep = AccentReport { source: set.source.clone(), total: set.accents.len(), treated: plan.treated.len(), safe: p.accents.safe, flash_gap_ms: plan.flash_gap_ms, ..Default::default() };
    for (i, ac) in set.accents.iter().enumerate() {
        let t = show.from_ms(ac.moment_ms());
        rep.marks.push(AccentMark {
            t,
            ms: ac.moment_ms(),
            dur: ac.dur_ms / mpb,
            kind: ac.kind.id().into(),
            strength: ac.strength,
            group: ac.group,
            phase: t.rem_euclid(1.0) as f32,
            how: how_of[i].map(|h| h.id().to_string()).unwrap_or_default(),
            skip: if how_of[i].is_some() { String::new() } else { plan.skipped[i].map(|s| s.id().to_string()).unwrap_or_default() },
        });
    }
    let phrase = |tr: Treatment, c: Color| -> (String, String) {
        let (en, ja) = tr.words();
        let (cen, cja) = colour_words(c);
        (en.replace("{c}", cen), ja.replace("{c}", cja))
    };
    let mut whys: Vec<(String, String)> = vec![];
    for (gi, g) in plan.groups.iter().enumerate() {
        let (ken, kja) = g.kind.noun();
        let (name_en, name_ja) = if g.label.is_empty() { (ken.to_string(), kja.to_string()) } else { (g.label.clone(), kja.to_string()) }; // the analysis label is English: the Japanese line uses our noun
        let off = (if g.offbeat_share >= 0.6 && !name_en.contains("off-beat") { "off-beat " } else { "" }, if g.offbeat_share >= 0.6 { "裏拍の" } else { "" });
        let (hen, hja) = phrase(g.treatment, group_colour[gi]);
        let at = clock(g.first_ms / 1000.0);
        let why = format!("{}{name_en} ×{} from {at}: {hen}", off.0, g.treated);
        let why_ja = format!("{}{name_ja} ×{}（{at}から）：{hja}", off.1, g.treated);
        rep.groups.push(GroupReport { id: g.id, kind: g.kind.id().into(), label: g.label.clone(), count: g.count, treated: g.treated, first_s: g.first_ms / 1000.0, how: g.treatment.id().into(), color: group_colour[gi], why: why.clone(), why_ja: why_ja.clone() });
        whys.push((why, why_ja));
    }
    // one-offs, by kind
    let mut singles: Vec<(Kind, Treatment, usize, f64, Color)> = vec![];
    for t in plan.treated.iter().filter(|t| t.group.is_none()) {
        let k = set.accents[t.idx].kind;
        match singles.iter_mut().find(|x| x.0 == k) {
            Some(x) => x.2 += 1,
            None => singles.push((k, t.treatment, 1usize, t.ms, if t.treatment == Treatment::OrchHit { contrast } else { accent })),
        }
    }
    // the track line stays short: every signature in full, the one-offs as a list (each section's
    // line has their lights)
    if !singles.is_empty() {
        let total: usize = singles.iter().map(|x| x.2).sum();
        let first = singles.iter().map(|x| x.3).fold(f64::MAX, f64::min);
        let at = clock(first / 1000.0);
        if singles.len() == 1 {
            let (k, tr, n, _, c) = &singles[0];
            let (ken, kja) = k.noun();
            let (hen, hja) = phrase(*tr, *c);
            if *n > 1 {
                whys.push((format!("{ken} ×{n} from {at}: {hen}"), format!("{kja} ×{n}（{at}から）：{hja}")));
            } else {
                whys.push((format!("{ken} at {at}: {hen}"), format!("{kja}（{at}）：{hja}")));
            }
        } else {
            let list = |ja: bool| {
                singles
                    .iter()
                    .map(|(k, _, n, _, _)| {
                        let (en, j) = k.noun();
                        let name = if ja { j } else { en };
                        if *n > 1 {
                            format!("{name} ×{n}")
                        } else {
                            name.to_string()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(if ja { "・" } else { ", " })
            };
            whys.push((format!("{total} one-offs from {at}, each marked once ({})", list(false)), format!("単発 {total} 個（{at}から）をそれぞれ一度だけ（{}）", list(true))));
        }
    }
    rep.why = whys.iter().map(|w| w.0.as_str()).collect::<Vec<_>>().join("; ");
    rep.why_ja = whys.iter().map(|w| w.1.as_str()).collect::<Vec<_>>().join("；");
    // per section: counts by (kind, treatment)
    for si in 0..ns {
        let mut parts: Vec<(Kind, Treatment, Option<usize>, Color, usize)> = vec![];
        for x in &per_sec[si] {
            match parts.iter_mut().find(|q| q.0 == x.0 && q.1 == x.1 && q.2 == x.2) {
                Some(q) => q.4 += 1,
                None => parts.push((x.0, x.1, x.2, x.3, 1)),
            }
        }
        let (mut en, mut ja) = (vec![], vec![]);
        for (k, tr, _, c, n) in parts {
            let (ken, kja) = k.noun();
            let (hen, hja) = phrase(tr, c);
            en.push(if n > 1 { format!("{ken} ×{n} → {hen}") } else { format!("{ken} → {hen}") });
            ja.push(if n > 1 { format!("{kja} ×{n} → {hja}") } else { format!("{kja} → {hja}") });
        }
        if !en.is_empty() {
            let (e, j) = (en.join("; "), ja.join("；"));
            if let Some(s) = show.sections.get_mut(si) {
                s.why = format!("{}; accents: {e}", s.why);
            }
            if let Some((s0, s1)) = span[si] {
                show.blocks.push(BlockSpan { block: super::IDEA_ID.into(), start: s0, end: s1, why: format!("Accent punctuation: {e}") });
            }
            rep.sections.push(e);
            rep.sections_ja.push(j);
        } else {
            rep.sections.push(String::new());
            rep.sections_ja.push(String::new());
        }
    }
    show.meta.notes.push(format!("accents ({}): {} of {} lit — {}", if rep.source.is_empty() { "analysis" } else { &rep.source }, rep.treated, rep.total, rep.why));
    show.accents = Some(rep);
}

/// After `IdeaPlan::report`: the chip's why names the sound, the count, where it starts and the
/// light it got (the fit could only guess before the scheme was chosen).
pub fn finish_idea(show: &mut Show) {
    let Some(rep) = &show.accents else { return };
    let Some(ideas) = show.ideas.as_mut() else { return };
    if let Some(pick) = ideas.picked.iter_mut().find(|x| x.id == super::IDEA_ID) {
        pick.why = format!("{}: {}", pick.name, rep.why);
        pick.why_ja = format!("{}：{}", pick.name_ja, rep.why_ja);
        if let Some(g) = rep.groups.first() {
            pick.at = g.first_s;
        }
    }
}
