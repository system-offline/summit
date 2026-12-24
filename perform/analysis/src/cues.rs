//! Auto cues: where a DJ would put cues, from the beatgrid and the section analysis
//! (`sections`, shared with the lighting auto-scripter).
//!
//! - **load cue** (the CUE point a deck parks on): the first downbeat where the music starts;
//! - **hot cues** A–G, laid out like the hot cues the user already set in rekordbox (measured on 600 of
//!   their tracks, `examples/cue_eval.rs`): A *Mix in* (= the load cue), B *Lead-in*, the phrase before
//!   the build (where the user's B usually is: the section start before C), C *Build* (8 bars before the drop —
//!   the user's C is there in most tracks), D *Drop 1* (the first drop at least 16 bars in), E *Mix out*
//!   (where the outro starts), F *Break* (the first breakdown after drop 1), G *Drop 2* (the first drop
//!   after that break). A role the track doesn't have leaves its slot empty, so a slot means the same
//!   thing on every track;
//! - **memory cues** at every section start (*Build*, *Drop*, *Break*, *Outro* …);
//! - **memory loops**: an 8- or 16-bar intro loop from *Mix in* and outro loop from *Mix out*.
//!
//! Every position is a downbeat of the track's grid: section-based cues on the section's own bar
//! (the bar where the music changes), *Drop 1* on the bar the section analysis picked (a section
//! always starts there). [`merge`] fits the plan around cues the user
//! already has: it never replaces or moves one, skips an auto cue the user already placed (same
//! spot), and moves an auto hot cue to a free slot when its slot is taken.

use serde::{Deserialize, Serialize};

use crate::grid::BeatGrid;
use crate::sections::{Analysis, SectionKind};

/// Bump when placements change (re-queues the "structure" analyzer).
/// 2: the gapless decode (summit_codec): AAC / some MP3 positions moved.
/// 3: Drop 1 scored per bar (`drops`), a downbeat just before 0 kept as the first bar.
/// 4: sections run on the grid itself (its bar line, no refinement) and start on the bar where the
///    music changes; Drop 1 is scored in the section analysis (weights refitted, + "a section starts
///    here") and is always a section start; segments carry a boundary confidence and why.
pub const CUES_VERSION: u32 = 4;


#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CueKind {
    Load,
    Memory,
    Hot,
}

impl CueKind {
    pub fn as_str(self) -> &'static str {
        match self {
            CueKind::Load => "load",
            CueKind::Memory => "memory",
            CueKind::Hot => "hot",
        }
    }
}

/// Why a cue is where it is (the editor's "why" line).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    MixIn,
    /// B: the phrase before the build.
    Phrase,
    Build,
    Drop1,
    Break,
    Drop2,
    MixOut,
    Section,
    IntroLoop,
    OutroLoop,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutoCue {
    pub kind: CueKind,
    /// Hot cue slot 0..8 (A..H).
    pub slot: Option<u8>,
    /// Seconds.
    pub start: f64,
    /// Seconds; set = a loop.
    pub end: Option<f64>,
    pub name: String,
    /// #rrggbb
    pub color: String,
    pub role: Role,
    /// Bar number (0-based from the first downbeat) for the "why" view.
    pub bar: usize,
    /// Why it is here, when there is more to say than the role (Drop 1: the scorer's reasons).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
}

/// A cue already on the track (the user's or imported): auto cues fit around it.
#[derive(Clone, Debug, PartialEq)]
pub struct ExistingCue {
    pub kind: CueKind,
    pub slot: Option<u8>,
    pub start: f64,
    pub end: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CueOptions {
    pub hot_cues: bool,
    /// A memory cue at every section start.
    pub section_memory_cues: bool,
    /// Intro / outro memory loops.
    pub loops: bool,
}

impl Default for CueOptions {
    fn default() -> Self {
        CueOptions { hot_cues: true, section_memory_cues: true, loops: true }
    }
}

pub const GREEN: &str = "#28E214";
pub const RED: &str = "#E62828";
pub const BLUE: &str = "#305AFF";
pub const ORANGE: &str = "#FF8C00";
pub const YELLOW: &str = "#FFD200";
pub const TEAL: &str = "#10B1B0";
pub const GREY: &str = "#9A9A9A";
pub const PURPLE: &str = "#A48BFF";

pub fn section_color(k: SectionKind) -> &'static str {
    match k {
        SectionKind::Intro => GREEN,
        SectionKind::Build => YELLOW,
        SectionKind::Drop | SectionKind::Chorus => RED,
        SectionKind::Break | SectionKind::Bridge => BLUE,
        SectionKind::Outro => ORANGE,
        SectionKind::Verse | SectionKind::Other => GREY,
    }
}

pub fn section_name(k: SectionKind) -> &'static str {
    match k {
        SectionKind::Intro => "Intro",
        SectionKind::Verse => "Groove",
        SectionKind::Chorus => "Chorus",
        SectionKind::Build => "Build",
        SectionKind::Drop => "Drop",
        SectionKind::Break => "Break",
        SectionKind::Bridge => "Bridge",
        SectionKind::Outro => "Outro",
        SectionKind::Other => "Section",
    }
}

/// The track's bars on its grid and the phrase grid used for snapping.
pub struct Bars {
    /// Downbeat times (seconds), from the grid.
    pub downbeats: Vec<f64>,
    /// Index into `downbeats` of *Mix in* (the music's first downbeat); phrases count from here.
    pub origin: usize,
}

impl Bars {
    pub fn new(grid: &BeatGrid, duration: f64, a: &Analysis) -> Bars {
        let mut downbeats: Vec<f64> = grid.beats(duration).iter().filter(|b| b.in_bar == 1).map(|b| b.time).collect();
        // A downbeat just before 0 (a rekordbox grid moved onto the gapless timeline starts up to
        // ~50 ms early on AAC / MP3) is the track's first bar: keep it, at 0, or every phrase counted
        // from Mix in would slip a bar.
        if let Some(&d0) = downbeats.first() {
            let bar = 4.0 * 60.0 / grid.bpm.max(1.0);
            if d0 > 1e-6 && d0 - bar < 0.0 && d0 - bar >= -(0.1f64.min(bar / 8.0)) {
                downbeats.insert(0, 0.0);
            }
        }
        let start = music_start(a);
        // the first downbeat at (or within a beat before) the music's start
        let tol = 60.0 / grid.bpm.max(1.0) * 0.5;
        let origin = downbeats.iter().position(|&t| t >= start - tol).unwrap_or(0);
        Bars { downbeats, origin }
    }

    /// Nearest bar index to `t`.
    pub fn bar_at(&self, t: f64) -> usize {
        match self.downbeats.binary_search_by(|x| x.partial_cmp(&t).unwrap()) {
            Ok(i) => i,
            Err(0) => 0,
            Err(i) if i >= self.downbeats.len() => self.downbeats.len() - 1,
            Err(i) => {
                if t - self.downbeats[i - 1] <= self.downbeats[i] - t {
                    i - 1
                } else {
                    i
                }
            }
        }
    }

    /// Snap `t` to a downbeat, preferring an 8-bar phrase start (from `origin`) within one bar.
    pub fn snap_bar(&self, t: f64) -> usize {
        let i = self.bar_at(t);
        if i < self.origin {
            return i;
        }
        let rel = (i - self.origin) as i64;
        let p = ((rel as f64 / 8.0).round() as i64) * 8;
        if (p - rel).abs() <= 1 {
            let j = self.origin + p as usize;
            if j < self.downbeats.len() {
                return j;
            }
        }
        i
    }

    pub fn time(&self, bar: usize) -> f64 {
        self.downbeats[bar.min(self.downbeats.len() - 1)]
    }

    /// Phrase starts (every 8 bars from `origin`).
    pub fn phrases(&self) -> Vec<usize> {
        (self.origin..self.downbeats.len()).step_by(8).collect()
    }
}

/// Where the music starts: the first beat above silence (louder than -70 dBFS and than 50 dB under the
/// track's loud level; an intro of hats alone counts).
fn music_start(a: &Analysis) -> f64 {
    let db = &a.curves.loudness_db;
    if db.is_empty() || a.beats.is_empty() {
        return 0.0;
    }
    let mut s: Vec<f32> = db.iter().copied().filter(|v| v.is_finite()).collect();
    if s.is_empty() {
        return 0.0;
    }
    s.sort_by(|x, y| x.partial_cmp(y).unwrap());
    let loud = s[((s.len() - 1) as f32 * 0.9) as usize];
    let i = db.iter().position(|&v| v.is_finite() && v > loud - 50.0 && v > -70.0).unwrap_or(0);
    // Sound from the start: a bar line before the analysis' own first beat counts too.
    if i == 0 {
        return 0.0;
    }
    a.beats.get(i).copied().unwrap_or(0.0)
}

/// Plan auto cues for a track. `grid` is the grid the cues snap to (the user's if they edited it),
/// `a` the section analysis run on the same tempo.
pub fn plan(grid: &BeatGrid, duration: f64, a: &Analysis, opts: &CueOptions) -> Vec<AutoCue> {
    let bars = Bars::new(grid, duration, a);
    let nb = bars.downbeats.len();
    if nb < 4 {
        return vec![];
    }
    let last_bar = nb - 1;
    let mut out = vec![];
    let mix_in = bars.origin;
    let cue = |kind: CueKind, slot: Option<u8>, bar: usize, end_bar: Option<usize>, name: &str, color: &str, role: Role| AutoCue {
        kind,
        slot,
        start: bars.time(bar),
        end: end_bar.map(|e| bars.time(e)),
        name: name.into(),
        color: color.into(),
        role,
        bar,
        why: String::new(),
    };

    // sections on their own bars (the first section starts at Mix in). No pull onto the phrase grid:
    // a section start is already the bar where the music changes (cues v4), and a cue made from it is
    // that same moment
    let secs: Vec<(SectionKind, usize, f32)> = a
        .sections
        .iter()
        .map(|s| (s.kind, bars.bar_at(s.start).max(mix_in), s.energy))
        .collect();
    let first_of = |k: SectionKind, after: Option<usize>| -> Option<usize> {
        secs.iter().filter(|s| s.0 == k && after.map_or(true, |a| s.1 > a)).map(|s| s.1).next()
    };

    out.push(cue(CueKind::Load, None, mix_in, None, "Mix in", GREEN, Role::MixIn));

    // Drop 1: the best-scoring bar (`drops`: loud, full bass, the bass / energy jumping in after a
    // build, break or filter-out, early rather than biggest; fitted on the user's own hot cues D)
    let cands = crate::drops::candidates(a, &bars.downbeats, mix_in, duration);
    let mut drop1 = cands.first().map(|c| c.bar);
    let mut drop1_why = cands.first().map(|c| crate::drops::why(c, cands.iter().find(|r| r.bar.abs_diff(c.bar) >= 4), mix_in)).unwrap_or_default();
    // The section analysis already picked Drop 1 and made a section start there: when that bar is a
    // bar of this grid (it is, when the analysis ran on this grid), the cue is that same moment.
    if let Some(d) = &a.drop1 {
        let i = bars.bar_at(d.time);
        if i > mix_in && (bars.time(i) - d.time).abs() < 0.25 * 60.0 / grid.bpm.max(1.0) {
            drop1 = Some(i);
            drop1_why = d.why.clone();
        }
    }
    let has_drop = secs.iter().any(|s| s.0 == SectionKind::Drop);
    let drop1_name = if has_drop { "Drop 1" } else { "Main" };
    if drop1.is_none() {
        // too short to score: the first drop at least 16 bars in, else the first loud section
        drop1 = first_of(SectionKind::Drop, Some(mix_in + 15))
            .or_else(|| first_of(SectionKind::Drop, Some(mix_in)))
            .or_else(|| secs.iter().find(|s| s.1 > mix_in && s.0 != SectionKind::Intro && s.0 != SectionKind::Outro && s.2 >= 0.6).map(|s| s.1));
    }
    // C: the build, 8 bars before the drop
    let build = drop1.filter(|&d| d >= mix_in + 12).map(|d| d - 8);
    // B: the section start before the build (else 16 bars in, else 16 bars before the drop)
    let pre = build.and_then(|c| {
        secs.iter()
            .filter(|s| s.1 > mix_in && s.1 + 2 <= c)
            .map(|s| s.1)
            .last()
            .or_else(|| (mix_in + 16 + 2 <= c).then_some(mix_in + 16))
            .or_else(|| (c >= mix_in + 10).then_some(c - 8))
    });
    let brk = drop1.and_then(|d| first_of(SectionKind::Break, Some(d)));
    let drop2 = match (drop1, brk) {
        (_, Some(b)) => first_of(SectionKind::Drop, Some(b)),
        (Some(d), None) => first_of(SectionKind::Drop, Some(d + 15)),
        _ => None,
    };
    let mut mix_out = secs.iter().rev().find(|s| s.0 == SectionKind::Outro).map(|s| s.1);
    if mix_out.is_none() && last_bar > mix_in + 64 {
        // no outro found: 32 bars before the end, on the phrase grid
        mix_out = Some(bars.snap_bar(bars.time(last_bar.saturating_sub(32))));
    }
    // a hot cue within 4 bars of one already placed is dropped
    if opts.hot_cues {
        let mut placed: Vec<usize> = vec![];
        let hot = [
            (0u8, Some(mix_in), "Mix in", GREEN, Role::MixIn),
            (3, drop1, drop1_name, RED, Role::Drop1),
            (2, build, "Build", YELLOW, Role::Build),
            (1, pre, "Lead-in", PURPLE, Role::Phrase),
            (4, mix_out, "Mix out", ORANGE, Role::MixOut),
            (5, brk, "Break", BLUE, Role::Break),
            (6, drop2, "Drop 2", RED, Role::Drop2),
        ];
        for (slot, bar, name, color, role) in hot {
            let Some(b) = bar else { continue };
            if placed.iter().any(|&p| p.abs_diff(b) < 4) {
                continue;
            }
            let mut c = cue(CueKind::Hot, Some(slot), b, None, name, color, role);
            if role == Role::Drop1 {
                c.why = drop1_why.clone();
            }
            out.push(c);
            placed.push(b);
        }
        out.sort_by_key(|c| (c.kind != CueKind::Load, c.slot));
    }
    if opts.section_memory_cues {
        let mut last: Option<usize> = None;
        for &(k, b, _) in &secs {
            if b <= mix_in || last == Some(b) {
                continue;
            }
            last = Some(b);
            out.push(cue(CueKind::Memory, None, b, None, section_name(k), section_color(k), Role::Section));
        }
    }
    if opts.loops {
        let next_boundary = secs.iter().map(|s| s.1).filter(|&b| b > mix_in).min().unwrap_or(last_bar);
        let len = if next_boundary >= mix_in + 16 { 16 } else { 8 };
        if mix_in + len <= last_bar {
            let name = if len == 16 { "Intro loop 16" } else { "Intro loop 8" };
            out.push(cue(CueKind::Memory, None, mix_in, Some(mix_in + len), name, TEAL, Role::IntroLoop));
        }
        if let Some(m) = mix_out {
            let room = last_bar.saturating_sub(m);
            let len = if room >= 16 { Some(16) } else if room >= 8 { Some(8) } else { None };
            if let Some(len) = len {
                let name = if len == 16 { "Outro loop 16" } else { "Outro loop 8" };
                out.push(cue(CueKind::Memory, None, m, Some(m + len), name, TEAL, Role::OutroLoop));
            }
        }
    }
    out
}

/// Fit planned auto cues around the cues a track already has (the user's / imported; never
/// changed): a load cue only if there is none; an auto cue the user already placed (any cue within
/// 250 ms, same loop-ness) is skipped; a hot cue whose slot is taken moves to the first free slot
/// from F, then any free slot, or is dropped.
pub fn merge(planned: Vec<AutoCue>, existing: &[ExistingCue]) -> Vec<AutoCue> {
    const SAME: f64 = 0.25;
    let has_load = existing.iter().any(|e| e.kind == CueKind::Load);
    let mut used: Vec<u8> = existing.iter().filter(|e| e.kind == CueKind::Hot).filter_map(|e| e.slot).collect();
    let near = |c: &AutoCue| existing.iter().any(|e| (e.start - c.start).abs() < SAME && e.end.is_some() == c.end.is_some());
    let mut out = vec![];
    for mut c in planned {
        match c.kind {
            CueKind::Load => {
                if has_load {
                    continue;
                }
            }
            CueKind::Hot => {
                if existing.iter().any(|e| e.kind == CueKind::Hot && (e.start - c.start).abs() < SAME) {
                    continue;
                }
                let want = c.slot.unwrap_or(0);
                if used.contains(&want) {
                    let free = (5..8).chain(0..5).find(|s| !used.contains(s));
                    let Some(s) = free else { continue };
                    c.slot = Some(s);
                }
                used.push(c.slot.unwrap());
            }
            CueKind::Memory => {
                if near(&c) {
                    continue;
                }
            }
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sections::{analyse_pcm, synth_track};

    fn synth() -> (BeatGrid, f64, Analysis, f64) {
        let sr = 22050;
        let (pcm, bpm, offset) = synth_track(sr);
        let dur = pcm.len() as f64 / 2.0 / sr as f64;
        let g = BeatGrid::constant(bpm, offset, 1);
        let a = analyse_pcm(&pcm, sr, bpm, offset);
        (g, dur, a, offset)
    }

    /// Synthetic track: 16-bar intro, 16-bar groove, 8-bar build, 16-bar drop, 8-bar outro.
    #[test]
    fn places_cues_on_the_synthetic_track() {
        let (g, dur, a, offset) = synth();
        let bar = 4.0 * 60.0 / g.bpm;
        let cues = plan(&g, dur, &a, &CueOptions::default());
        let at = |slot: u8| cues.iter().find(|c| c.kind == CueKind::Hot && c.slot == Some(slot)).map(|c| ((c.start - offset) / bar).round() as i64);
        let load = cues.iter().find(|c| c.kind == CueKind::Load).unwrap();
        // the intro has hats from bar 0: the music starts at the first downbeat
        assert!((load.start - offset).abs() < 1e-6, "load {}", load.start);
        assert_eq!(at(0), Some(0));
        // Drop 1 is where the kick and bass come in out of the near-silent hats intro (bar 16): on the
        // user's own cues the first full-bass entry beats a later, slightly louder drop (`drops`). The
        // drop after the build (bar 40) is the runner-up, and is Drop 2.
        assert_eq!(at(3), Some(16), "drop 1: {cues:#?}");
        let d1 = cues.iter().find(|c| c.role == Role::Drop1).unwrap();
        assert!(d1.why.starts_with("Drop 1 at bar 17: ") && d1.why.contains("bass") && d1.why.contains("next best bar 41"), "{}", d1.why);
        assert_eq!(at(2), Some(8), "build: 8 bars before drop 1: {cues:#?}");
        assert_eq!(at(1), None, "no phrase before the build to lead in from: {cues:#?}");
        assert_eq!(at(6), Some(40), "drop 2: {cues:#?}");
        // every cue is on a downbeat of the grid
        let downs: Vec<f64> = g.beats(dur).iter().filter(|b| b.in_bar == 1).map(|b| b.time).collect();
        for c in &cues {
            assert!(downs.iter().any(|d| (d - c.start).abs() < 1e-9), "{} off the grid", c.name);
            if let Some(e) = c.end {
                assert!(downs.iter().any(|d| (d - e).abs() < 1e-9));
            }
        }
        // section memory cues at the boundaries (bars 16, 32, 40, 56) ±1 bar
        let mem: Vec<i64> = cues.iter().filter(|c| c.role == Role::Section).map(|c| ((c.start - offset) / bar).round() as i64).collect();
        for w in [32, 40, 56] {
            assert!(mem.iter().any(|m| (m - w).abs() <= 1), "no memory cue at bar {w}: {mem:?}");
        }
        // intro loop: 16 bars (the intro is 16 bars long)
        let il = cues.iter().find(|c| c.role == Role::IntroLoop).unwrap();
        assert!(((il.end.unwrap() - il.start) / bar - 16.0).abs() < 1e-6, "{il:?}");
        // mix out at the outro (bar 56)
        if let Some(mo) = at(4) {
            assert!((mo - 56).abs() <= 1, "mix out at {mo}");
        }
        // labels and colours
        assert!(cues.iter().all(|c| c.color.starts_with('#') && c.color.len() == 7 && !c.name.is_empty()));
    }

    #[test]
    fn snaps_to_the_phrase_grid_and_bars() {
        let (g, dur, a, offset) = synth();
        let b = Bars::new(&g, dur, &a);
        let bar = 4.0 * 60.0 / g.bpm;
        // 31.4 bars in → bar 32 (phrase start within a bar)
        assert_eq!(b.snap_bar(offset + 31.4 * bar), 32);
        // 35.2 bars → bar 35 (no phrase within a bar)
        assert_eq!(b.snap_bar(offset + 35.2 * bar), 35);
    }

    #[test]
    fn user_cues_are_never_replaced() {
        let (g, dur, a, offset) = synth();
        let bar = 4.0 * 60.0 / g.bpm;
        let planned = plan(&g, dur, &a, &CueOptions::default());
        let user = vec![
            ExistingCue { kind: CueKind::Load, slot: None, start: 3.0, end: None },
            // the user's hot cue D somewhere else: auto "Drop 1" moves to a free slot
            ExistingCue { kind: CueKind::Hot, slot: Some(3), start: 10.0, end: None },
            // the user's own cue right at the break of bar 32: auto skips it
            ExistingCue { kind: CueKind::Memory, slot: None, start: offset + 32.0 * bar + 0.01, end: None },
        ];
        let m = merge(planned.clone(), &user);
        assert!(m.iter().all(|c| c.kind != CueKind::Load), "a second load cue");
        let d1 = m.iter().find(|c| c.role == Role::Drop1).unwrap();
        assert!(d1.slot.unwrap() >= 5, "drop 1 moved to a free slot from F: {:?}", d1.slot);
        assert!(m.iter().filter(|c| c.kind == CueKind::Hot).all(|c| c.slot != Some(3)));
        assert!(!m.iter().any(|c| c.kind == CueKind::Memory && c.end.is_none() && (c.start - (offset + 32.0 * bar)).abs() < 0.25));
        // all slots full: hot cues that can't move are dropped, not forced
        let full: Vec<ExistingCue> = (0..8).map(|s| ExistingCue { kind: CueKind::Hot, slot: Some(s), start: 100.0 + s as f64, end: None }).collect();
        assert!(merge(planned, &full).iter().all(|c| c.kind != CueKind::Hot));
    }

    #[test]
    fn short_or_silent_input_gives_no_cues_or_sane_ones() {
        let a = analyse_pcm(&[], 44100, 120.0, 0.0);
        assert!(plan(&BeatGrid::constant(120.0, 0.0, 1), 0.0, &a, &CueOptions::default()).is_empty());
        let pcm = vec![0.0; 44100 * 2 * 20];
        let a = analyse_pcm(&pcm, 44100, 120.0, 0.0);
        let c = plan(&BeatGrid::constant(120.0, 0.0, 1), 20.0, &a, &CueOptions::default());
        assert!(c.iter().all(|c| c.start >= 0.0 && c.start < 20.0));
    }
}
