//! [dropsync] The link between a light show and the audio it was written for (perform/DROPSYNC.md).
//!
//! A generated show is a beat timeline on the grid its own analysis found (`meta.bpm`,
//! `meta.beat_offset_ms`). Three things keep its drops on the music's drops:
//!
//! 1. **Drop anchors** ([`apply_anchors`]): before the generator runs, the drop sections of the
//!    analysis are moved onto the drops the app's analysis layer knows (the stored drop sections, a
//!    drop cue, the user's hot cue), given in absolute audio ms. A section analysis that put a drop
//!    a bar late can then no longer put the lights a bar late. Hints travel in a sidecar
//!    (`sync/<track>.json`, [`SyncHints`]), as the accents do.
//! 2. **Provenance** ([`ShowSync`], `Show.sync`): the show records the deck grid that was active
//!    when it was made, the analyser version and the anchors it used, so a later check can tell
//!    "the grid changed" from "the drop moved".
//! 3. **Playback warp** ([`Warp`]): structural events (section starts) are tied to their audio
//!    time. A grid that knows better than the show's own (the user's, or a dynamic one) may pull a
//!    section start to its nearest beat (≤ half a beat) and carries the beats in between, but no
//!    grid choice, downbeat relabelling or grid edit can move a drop by whole beats or bars.
//!
//! [`check`] compares a saved show against the analysis layer (the UI's "sync check").

use serde::{Deserialize, Serialize};

use crate::analysis::Analysis;
use crate::show::{SectionKind, Show, Timebase};

/// The deck grid a show was made against (the track's active grid at generation).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct GridRef {
    /// `beatgrids.source` ("analyzed", "imported", "user"), "" = unknown.
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub bpm: f64,
    /// First downbeat, ms.
    #[serde(default)]
    pub first_beat_ms: f64,
    /// The grid has tempo markers (a dynamic grid).
    #[serde(default)]
    pub dynamic: bool,
    /// Identity of the grid (source + numbers + markers); two grids with the same hash are the same.
    #[serde(default)]
    pub hash: String,
    /// [onebar] The library isn't sure of this grid (it waits in the Beat 1 Checks).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unsure: bool,
}

impl GridRef {
    /// The hash the app and the tests use: FNV-1a over the grid's numbers (markers as given).
    pub fn hash_of(source: &str, bpm: f64, first_beat_ms: f64, markers: &[u8]) -> String {
        let mut h: u64 = 0xcbf29ce484222325;
        let mut eat = |b: &[u8]| {
            for x in b {
                h ^= *x as u64;
                h = h.wrapping_mul(0x100000001b3);
            }
        };
        eat(source.as_bytes());
        eat(&[0]);
        eat(&((bpm * 1000.0).round() as i64).to_le_bytes());
        eat(&((first_beat_ms * 10.0).round() as i64).to_le_bytes());
        eat(markers);
        format!("{h:016x}")
    }
}

/// One drop the generator must put a drop section on (absolute audio ms).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct DropAnchor {
    pub ms: f64,
    /// Where it came from: "analysis" (stored drop section), "cue" (a drop cue), "user" (the user's cue).
    #[serde(default)]
    pub from: String,
}

/// What the app tells the generator about a track before it generates (`sync/<track>.json`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct SyncHints {
    /// The track's active deck grid (recorded in the show; not used to place anything).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid: Option<GridRef>,
    /// Drops to anchor on. Empty = the analysis decides alone.
    #[serde(default)]
    pub drops: Vec<DropAnchor>,
}

/// An anchor as it was applied (the "why" view and the sync check).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct AppliedAnchor {
    pub ms: f64,
    #[serde(default)]
    pub from: String,
    /// Beats the drop section's start moved (negative = earlier). 0 = it already sat there.
    #[serde(default)]
    pub moved_beats: f64,
    /// False = no drop section near it (nothing moved).
    #[serde(default)]
    pub used: bool,
}

/// `Show.sync`: what the show was made against. Not read by the renderer.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ShowSync {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid: Option<GridRef>,
    /// `summit_analysis::sections` version of the analysis the show was generated from.
    #[serde(default)]
    pub analysis_version: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub anchors: Vec<AppliedAnchor>,
    /// [buildfix] Section starts moved onto the beat the level really steps at (`buildsync::settle`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settled: Vec<crate::buildsync::Settled>,
    /// [buildfix] `buildsync::SETTLE_VERSION` of the settle pass the show went through (0 = none:
    /// a show from before it, whose builds may run into the next section).
    #[serde(default)]
    pub settle_version: u32,
}

// ------------------------------------------------------------------ sidecar

fn hints_path(track_id: &str) -> std::path::PathBuf {
    crate::data_dir().join("sync").join(format!("{}.json", crate::show::sanitize(track_id)))
}

pub fn save_hints(track_id: &str, h: &SyncHints) -> Result<(), String> {
    crate::write_atomic(&hints_path(track_id), serde_json::to_string(h).map_err(|e| e.to_string())?.as_bytes())
}

pub fn load_hints(track_id: &str) -> Option<SyncHints> {
    serde_json::from_str(&std::fs::read_to_string(hints_path(track_id)).ok()?).ok()
}

pub fn remove_hints(track_id: &str) -> bool {
    std::fs::remove_file(hints_path(track_id)).is_ok()
}

// ------------------------------------------------------------------ 1. anchors

/// A drop section may move at most this far onto an anchor (2 bars of 4).
pub const ANCHOR_REACH_BEATS: f64 = 8.0;

/// Move the analysis' drop sections onto the anchors: for each anchor, the nearest drop section
/// start within [`ANCHOR_REACH_BEATS`] moves to the analysis beat nearest the anchor (the section
/// before it ends there). Sections keep their order and stay ≥ 1 bar long; an anchor with no drop
/// near it changes nothing. Returns what happened per anchor.
pub fn apply_anchors(a: &mut Analysis, anchors: &[DropAnchor]) -> Vec<AppliedAnchor> {
    let mut out = Vec::with_capacity(anchors.len());
    let n = a.beats.len();
    for an in anchors {
        let mut ap = AppliedAnchor { ms: an.ms, from: an.from.clone(), moved_beats: 0.0, used: false };
        if n < 8 || !an.ms.is_finite() {
            out.push(ap);
            continue;
        }
        let t = an.ms / 1000.0;
        // nearest analysis beat
        let i = a.beats.partition_point(|b| *b < t);
        let k = if i == 0 {
            0
        } else if i >= n {
            n - 1
        } else if (a.beats[i] - t).abs() < (t - a.beats[i - 1]).abs() {
            i
        } else {
            i - 1
        };
        // nearest drop section start within reach (not the first section: it has nothing before it)
        let best = a
            .sections
            .iter()
            .enumerate()
            .skip(1)
            // [buildfix] a drop, or whatever a build leads into (a chorus, a groove): its start ends the build
            .filter(|(si, s)| s.kind == SectionKind::Drop || a.sections[*si - 1].kind == SectionKind::Build)
            .map(|(si, s)| (si, s.start_beat as f64 - k as f64))
            .filter(|(_, d)| d.abs() <= ANCHOR_REACH_BEATS)
            .min_by(|x, y| x.1.abs().total_cmp(&y.1.abs()));
        let Some((si, d)) = best else {
            out.push(ap);
            continue;
        };
        ap.used = true;
        if d == 0.0 {
            out.push(ap);
            continue;
        }
        // both neighbours stay at least a bar long
        let (prev_start, this_end) = (a.sections[si - 1].start_beat, a.sections[si].end_beat);
        if k < prev_start + 4 || k + 4 > this_end {
            ap.used = false;
            out.push(ap);
            continue;
        }
        let bpb = a.beats_per_bar.max(1) as usize;
        let time = a.beats[k];
        let reason = format!(
            "drop moved {} beat{} {} onto the {} ({:.2} s)",
            d.abs(),
            if d.abs() == 1.0 { "" } else { "s" },
            if d > 0.0 { "earlier" } else { "later" },
            match an.from.as_str() {
                "user" => "user's drop cue",
                "cue" => "drop cue",
                _ => "analysis drop",
            },
            time
        );
        {
            let p = &mut a.sections[si - 1];
            p.end_beat = k;
            p.end = time;
            p.bars = ((p.end_beat - p.start_beat) as f64 / bpb as f64).round().max(1.0) as usize;
            p.cuts.retain(|c| *c > p.start_beat && *c < k);
        }
        {
            let s = &mut a.sections[si];
            s.start_beat = k;
            s.start = time;
            s.bars = ((s.end_beat - s.start_beat) as f64 / bpb as f64).round().max(1.0) as usize;
            s.cuts.retain(|c| *c > k && *c < s.end_beat);
            s.reason = format!("{}; {reason}", s.reason);
        }
        ap.moved_beats = -d;
        out.push(ap);
    }
    out
}

/// [buildfix] Index of the beat nearest `t` (seconds).
pub fn nearest_beat(beats: &[f64], t: f64) -> usize {
    let n = beats.len();
    let i = beats.partition_point(|b| *b < t);
    if i == 0 {
        0
    } else if i >= n {
        n - 1
    } else if (beats[i] - t).abs() < (t - beats[i - 1]).abs() {
        i
    } else {
        i - 1
    }
}

/// The generation job's hook: apply the track's hints to the analysis; returns the record for
/// `Show.sync` (always: a show without hints still records the analyser version).
pub fn before_generate(a: &mut Analysis) -> ShowSync {
    let hints = load_hints(&a.track_id).unwrap_or_default();
    let anchors = apply_anchors(a, &hints.drops);
    // [buildfix] then every section start onto the beat the music changes at (a start the user's
    // own cue set stays where the user put it)
    let keep: Vec<f64> = anchors.iter().filter(|x| x.used && x.from == "user").map(|x| a.beats[nearest_beat(&a.beats, x.ms / 1000.0)] * 1000.0).collect();
    let settled = crate::buildsync::settle(a, &keep);
    ShowSync { grid: hints.grid, analysis_version: a.version, anchors, settled, settle_version: crate::buildsync::SETTLE_VERSION }
}

// ------------------------------------------------------------------ 3. playback warp

/// Audio time → show time, piecewise linear and strictly increasing. Outside its knots it runs at
/// slope 1 (track time).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Warp {
    /// (audio ms, show ms), both strictly increasing.
    knots: Vec<(f64, f64)>,
}

impl Warp {
    pub fn knots(&self) -> &[(f64, f64)] {
        &self.knots
    }

    /// Largest |audio − show| over the knots, ms (0 = the show already sits on the grid).
    pub fn max_shift_ms(&self) -> f64 {
        self.knots.iter().map(|(a, s)| (a - s).abs()).fold(0.0, f64::max)
    }

    /// Show ms for an audio position.
    pub fn map(&self, audio_ms: f64) -> f64 {
        Self::interp(&self.knots, audio_ms, |k| k.0, |k| k.1)
    }

    /// Audio ms at which a show time plays (inverse of `map`).
    pub fn audio_ms(&self, show_ms: f64) -> f64 {
        Self::interp(&self.knots, show_ms, |k| k.1, |k| k.0)
    }

    fn interp(k: &[(f64, f64)], x: f64, fx: impl Fn(&(f64, f64)) -> f64, fy: impl Fn(&(f64, f64)) -> f64) -> f64 {
        let (Some(first), Some(last)) = (k.first(), k.last()) else { return x };
        if x <= fx(first) {
            return fy(first) + (x - fx(first));
        }
        if x >= fx(last) {
            return fy(last) + (x - fx(last));
        }
        let i = k.partition_point(|p| fx(p) <= x);
        let (a, b) = (&k[i - 1], &k[i]);
        let span = fx(b) - fx(a);
        if span <= 0.0 {
            return fy(a);
        }
        fy(a) + (fy(b) - fy(a)) * (x - fx(a)) / span
    }
}

/// A grid beat may pull a section start at most this far (in beats); farther = the grid and the
/// show's analysis disagree about the beat itself, and the start stays on its audio time.
pub const SNAP_REACH_BEATS: f64 = 0.5;

/// The warp that plays `show` on a deck grid (`grid_ms` = every beat of the grid, ms, ascending).
///
/// Each section start keeps its audio time, pulled to the nearest grid beat (≤ half a beat: the
/// grid says where the beats are, the show says which beat the drop is). Between two section
/// starts the show's beats ride the grid's beats (so a dynamic grid carries them): one for one
/// when both count the same number of beats in the span, else spread evenly over the grid's.
/// None = nothing to do (ms-timebase show, autoloop, no grid, or the show already sits on it).
pub fn build_warp(show: &Show, grid_ms: &[f64]) -> Option<Warp> {
    if show.timebase != Timebase::Beats || show.meta.bpm <= 0.0 || show.loop_beats.is_some() || grid_ms.len() < 8 {
        return None;
    }
    let mpb = show.ms_per_beat();
    // structural beats: section starts and the end of the last section
    let mut marks: Vec<f64> = show.sections.iter().map(|s| s.start).collect();
    if let Some(l) = show.sections.last() {
        marks.push(l.end);
    }
    marks.retain(|b| b.is_finite());
    marks.sort_by(f64::total_cmp);
    marks.dedup_by(|a, b| (*a - *b).abs() < 0.5);
    if marks.is_empty() {
        marks.push(0.0);
    }
    let nearest = |t: f64| -> usize {
        let i = grid_ms.partition_point(|g| *g < t);
        if i == 0 {
            0
        } else if i >= grid_ms.len() {
            grid_ms.len() - 1
        } else if (grid_ms[i] - t).abs() < (t - grid_ms[i - 1]).abs() {
            i
        } else {
            i - 1
        }
    };
    // (show beat, grid index) per structural beat the grid can hold
    let mut pins: Vec<(f64, usize)> = Vec::with_capacity(marks.len());
    for b in marks {
        let t = show.to_ms(b);
        let k = nearest(t);
        if (grid_ms[k] - t).abs() > SNAP_REACH_BEATS * mpb + 1e-6 {
            continue;
        }
        if pins.last().is_some_and(|p| p.1 >= k) {
            continue;
        }
        pins.push((b, k));
    }
    if pins.is_empty() {
        return None;
    }
    let mut knots: Vec<(f64, f64)> = Vec::with_capacity(grid_ms.len() + 2);
    // lead-in: the beats before the first pin, one for one
    let (b0, k0) = pins[0];
    let lead = (k0).min(b0.floor().max(0.0) as usize + 64);
    for i in (1..=lead).rev() {
        knots.push((grid_ms[k0 - i], show.to_ms(b0 - i as f64)));
    }
    for w in pins.windows(2) {
        let ((ba, ka), (bb, kb)) = (w[0], w[1]);
        knots.push((grid_ms[ka], show.to_ms(ba)));
        // the grid's beats carry the span: one show beat per grid beat when the counts agree (the
        // usual case), else the show's beats spread evenly over the grid's (still on its tempo curve)
        let per = (bb - ba) / (kb - ka) as f64;
        for i in 1..(kb - ka) {
            knots.push((grid_ms[ka + i], show.to_ms(ba + i as f64 * per)));
        }
    }
    let (bl, kl) = *pins.last().unwrap();
    knots.push((grid_ms[kl], show.to_ms(bl)));
    // tail: beats after the last pin, one for one
    for i in 1..(grid_ms.len() - kl).min(64) {
        knots.push((grid_ms[kl + i], show.to_ms(bl + i as f64)));
    }
    // strictly increasing in both (a malformed grid drops out)
    let mut clean: Vec<(f64, f64)> = Vec::with_capacity(knots.len());
    for k in knots {
        if clean.last().map_or(true, |l| k.0 > l.0 + 1e-6 && k.1 > l.1 + 1e-6) {
            clean.push(k);
        }
    }
    let w = Warp { knots: clean };
    if w.knots.len() < 2 || w.max_shift_ms() < 0.25 {
        return None;
    }
    Some(w)
}

/// A deck's grid and the warp of the show on it (render thread; rebuilt when either changes).
#[derive(Default)]
pub struct DeckWarp {
    /// Load generation the grid belongs to and its beats (ms).
    grid: Option<(u64, std::sync::Arc<Vec<f64>>)>,
    /// The show the warp was built for (pointer identity) and the result.
    built: Option<(usize, Option<Warp>)>,
}

impl DeckWarp {
    /// Follow this grid (None = the show's own clock).
    pub fn set_grid(&mut self, grid: Option<(u64, std::sync::Arc<Vec<f64>>)>) {
        self.grid = grid;
        self.built = None;
    }

    /// Show ms for the deck's audio position. `show_key` identifies the prepared show.
    pub fn map(&mut self, show: &Show, show_key: usize, load_gen: u64, audio_ms: f64) -> f64 {
        let Some((gen, beats)) = &self.grid else { return audio_ms };
        if *gen != load_gen {
            return audio_ms;
        }
        // a replaced show can land on the freed one's address: its clock and shape join the key
        let show_key = show_key
            ^ show.meta.beat_offset_ms.to_bits() as usize
            ^ (show.meta.bpm.to_bits() as usize).rotate_left(17)
            ^ show.sections.len().rotate_left(40)
            ^ (show.meta.created as usize).rotate_left(29);
        if self.built.as_ref().map(|b| b.0) != Some(show_key) {
            self.built = Some((show_key, build_warp(show, beats)));
        }
        match &self.built {
            Some((_, Some(w))) => w.map(audio_ms),
            _ => audio_ms,
        }
    }

    /// The warp in use (after `map` ran for this show), for status and tests.
    pub fn warp(&self) -> Option<&Warp> {
        self.built.as_ref().and_then(|b| b.1.as_ref())
    }
}

// ------------------------------------------------------------------ sync check

/// What the app's analysis layer says about a track (the reference a show is checked against).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct SyncRef {
    /// The track's active deck grid now.
    #[serde(default)]
    pub grid: Option<GridRef>,
    /// Stored drop sections (`segments`, kind = drop), start ms.
    #[serde(default)]
    pub analysis_drops: Vec<f64>,
    /// Drop cues: cues named "Drop…" and hot cue D.
    #[serde(default)]
    pub cues: Vec<CueRef>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct CueRef {
    pub ms: f64,
    #[serde(default)]
    pub name: String,
    /// Hot cue slot 0..7 (3 = D); None = a memory cue.
    #[serde(default)]
    pub slot: Option<u8>,
    /// "user" | "analyzed" | "imported".
    #[serde(default)]
    pub source: String,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct DropCheck {
    /// The show's drop: label, show beat, audio ms.
    pub label: String,
    pub beat: f64,
    pub ms: f64,
    /// Nearest stored analysis drop within 4 bars, and the show's offset from it (+ = lights late).
    pub analysis_ms: Option<f64>,
    pub analysis_off_ms: Option<f64>,
    pub analysis_off_beats: Option<f64>,
    /// Nearest drop cue within 4 bars.
    pub cue_ms: Option<f64>,
    pub cue_name: Option<String>,
    pub cue_slot: Option<u8>,
    pub cue_off_ms: Option<f64>,
    pub cue_off_beats: Option<f64>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct GridCheck {
    pub show_bpm: f64,
    pub show_beat0_ms: f64,
    pub grid: GridRef,
    /// Show beat 0 against the grid's beat lattice, in beats (−0.5..0.5).
    pub phase_beats: f64,
    /// Whole beats between the show's bar line and the grid's (0..beats_per_bar−1).
    pub bar_beats: i64,
    /// Beats the two tempos drift apart over the track.
    pub drift_beats: f64,
    /// The grid is not the one the show was made against (None = the show doesn't record one).
    pub changed: Option<bool>,
    /// [onebar] The show counts the beats and bars of a grid with a confirmed beat 1 (the user's, or rekordbox's), and
    /// the analysis' drops lie between those beats: the analysis is off, not the show.
    pub show_right: bool,
}

/// The sync check of one show.
#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct SyncReport {
    pub track_id: String,
    /// "ok" | "drop_off" (a drop is off the analysis) | "cue_off" (a drop is off a drop cue only)
    /// | "grid" (the grid differs enough to hear) | "none" (nothing to check against / not a beat show).
    pub status: String,
    /// The largest drop offset, beats (signed; analysis first, else cue).
    pub worst_beats: f64,
    pub worst_ms: f64,
    pub drops: Vec<DropCheck>,
    pub grid: Option<GridCheck>,
    /// Anchors the show was generated with.
    pub anchors: Vec<AppliedAnchor>,
    pub analysis_version: Option<u32>,
    pub generator: String,
    pub edited: bool,
    /// Drop anchors a realign would use: `to_analysis` and `to_cues` (absolute ms), empty when
    /// that reference has nothing within reach of a show drop.
    pub to_analysis: Vec<DropAnchor>,
    pub to_cues: Vec<DropAnchor>,
    /// [buildfix] Section starts the generator moved onto the beat the level steps at.
    pub settled: Vec<crate::buildsync::Settled>,
    /// [buildfix] Made before section starts were settled on the audio (an older analysis): its
    /// builds may run into the next section. Status "old" when nothing else is off; Realign
    /// generates it again.
    pub old_analysis: bool,
}

/// A drop within this many beats of a reference is "the same drop".
const CHECK_REACH_BEATS: f64 = 16.0;
/// Offsets below this are the same beat (in sync). Sub-beat differences are grid phase (the show's
/// own grid against the one the reference was measured on), reported under `grid`, and not something
/// moving a section by whole beats can fix.
pub const IN_SYNC_BEATS: f64 = 0.75;
/// Grid phase / drift from which the grid check speaks up.
const GRID_OFF_BEATS: f64 = 0.25;

pub fn check(show: &Show, r: &SyncRef) -> SyncReport {
    let mut rep = SyncReport {
        track_id: show.meta.track_id.clone(),
        status: "none".into(),
        generator: show.meta.generator.clone(),
        edited: show.is_user_edited(),
        anchors: show.sync.as_ref().map(|s| s.anchors.clone()).unwrap_or_default(),
        analysis_version: show.sync.as_ref().map(|s| s.analysis_version),
        settled: show.sync.as_ref().map(|s| s.settled.clone()).unwrap_or_default(),
        old_analysis: show.meta.generator == "summit-autoscript" && show.timebase == Timebase::Beats && !show.sections.is_empty() && show.sync.as_ref().map_or(true, |s| s.settle_version < crate::buildsync::SETTLE_VERSION),
        ..Default::default()
    };
    // [buildfix] a start the generator settled on the audio is judged where the analysis had it:
    // the audio moved it, and a reference that still has the old place must not flag (or undo) that
    let settled_from = |ms: f64| -> f64 { rep.settled.iter().find(|x| (x.ms - ms).abs() < 2.0).map(|x| x.from_ms - x.ms).unwrap_or(0.0) };
    let mpb = show.ms_per_beat();
    let nearest = |list: &mut dyn Iterator<Item = (usize, f64)>, t: f64| -> Option<(usize, f64)> {
        list.map(|(i, x)| (i, t - x)).filter(|(_, d)| d.abs() <= CHECK_REACH_BEATS * mpb).min_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
    };
    for s in show.sections.iter().filter(|s| s.kind == SectionKind::Drop) {
        let ms = show.to_ms(s.start);
        let mut d = DropCheck { label: s.label.clone(), beat: show.from_ms(ms), ms, ..Default::default() };
        let adj = settled_from(ms);
        if let Some((i, off)) = nearest(&mut r.analysis_drops.iter().copied().enumerate(), ms) {
            // [buildfix] within the settle's own reach the audio outranks the stored section start
            let off = if adj != 0.0 && off.abs() <= (crate::buildsync::SETTLE_BACK_BEATS as f64 + 0.5) * mpb { 0.0 } else { off };
            d.analysis_ms = Some(r.analysis_drops[i]);
            d.analysis_off_ms = Some(off);
            d.analysis_off_beats = Some(off / mpb);
        }
        if let Some((i, off)) = nearest(&mut r.cues.iter().map(|c| c.ms).enumerate(), ms) {
            let c = &r.cues[i];
            // [buildfix] an auto cue is a hint like the stored section; the user's own cue still counts
            let off = if adj != 0.0 && c.source != "user" && off.abs() <= (crate::buildsync::SETTLE_BACK_BEATS as f64 + 0.5) * mpb { 0.0 } else { off };
            d.cue_ms = Some(c.ms);
            d.cue_name = Some(c.name.clone());
            d.cue_slot = c.slot;
            d.cue_off_ms = Some(off);
            d.cue_off_beats = Some(off / mpb);
        }
        rep.drops.push(d);
    }
    if show.timebase == Timebase::Beats && show.meta.bpm > 0.0 {
        if let Some(g) = r.grid.as_ref().filter(|g| g.bpm > 0.0) {
            let ph = (show.meta.beat_offset_ms - g.first_beat_ms) / mpb;
            let whole = ph.round();
            let bpb = show.meta.beats_per_bar.max(1) as i64;
            rep.grid = Some(GridCheck {
                show_bpm: show.meta.bpm,
                show_beat0_ms: show.meta.beat_offset_ms,
                grid: g.clone(),
                phase_beats: ph - whole,
                bar_beats: (whole as i64).rem_euclid(bpb),
                drift_beats: (show.meta.bpm - g.bpm).abs() / g.bpm * (show.meta.duration_ms / mpb),
                changed: show.sync.as_ref().and_then(|s| s.grid.as_ref()).map(|was| was.hash != g.hash),
                show_right: false,
            });
        }
    }
    let off = |v: Option<f64>| v.filter(|b| b.abs() >= IN_SYNC_BEATS);
    let worst = |f: &dyn Fn(&DropCheck) -> (Option<f64>, Option<f64>)| -> Option<(f64, f64)> {
        rep.drops.iter().filter_map(|d| { let (b, m) = f(d); off(b).zip(m) }).max_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
    };
    // A show whose drops were anchored on one reference is judged against that one (the other may
    // disagree with it: that is between the cues and the analysis, and a realign must not ping-pong).
    let anchored = rep.anchors.iter().find(|a| a.used).map(|a| a.from != "analysis");
    let between = |b: f64| (b - b.round()).abs() >= GRID_OFF_BEATS;
    let show_right = rep.grid.as_ref().is_some_and(|g| {
        matches!(g.grid.source.as_str(), "user" | "imported") && !g.grid.unsure && g.phase_beats.abs() < 0.1 && g.bar_beats == 0 && g.drift_beats < GRID_OFF_BEATS
    }) && rep.drops.iter().any(|d| d.analysis_off_beats.is_some_and(|b| b.abs() >= IN_SYNC_BEATS && between(b)))
        && rep.drops.iter().filter_map(|d| d.analysis_off_beats).all(|b| b.abs() < IN_SYNC_BEATS || between(b));
    let wa = worst(&|d| (d.analysis_off_beats, d.analysis_off_ms)).filter(|_| anchored != Some(true) && !show_right);
    let wc = worst(&|d| (d.cue_off_beats, d.cue_off_ms)).filter(|_| anchored != Some(false));
    let has_ref = rep.drops.iter().any(|d| d.analysis_ms.is_some() || d.cue_ms.is_some());
    let grid_off = rep.grid.as_ref().is_some_and(|g| g.drift_beats >= GRID_OFF_BEATS || g.changed == Some(true) && g.phase_beats.abs() >= GRID_OFF_BEATS);
    if let Some((b, m)) = wa {
        rep.status = "drop_off".into();
        rep.worst_beats = b;
        rep.worst_ms = m;
    } else if let Some((b, m)) = wc {
        rep.status = "cue_off".into();
        rep.worst_beats = b;
        rep.worst_ms = m;
    } else if rep.old_analysis {
        rep.status = "old".into(); // [buildfix]
    } else if grid_off {
        rep.status = "grid".into();
    } else if has_ref || rep.grid.is_some() {
        rep.status = "ok".into();
    }
    if let Some(g) = rep.grid.as_mut() {
        g.show_right = show_right;
    }
    // what a realign would anchor on: every reference drop a show drop reaches (within anchor reach)
    let reach = ANCHOR_REACH_BEATS * mpb;
    let mut ta: Vec<f64> = rep.drops.iter().filter_map(|d| d.analysis_ms.filter(|_| d.analysis_off_ms.is_some_and(|o| o.abs() <= reach))).collect();
    ta.dedup();
    if show_right {
        ta.clear(); // nothing to realign to: the show has the better beats
    }
    rep.to_analysis = ta.into_iter().map(|ms| DropAnchor { ms, from: "analysis".into() }).collect();
    let mut tc: Vec<(f64, bool)> = rep
        .drops
        .iter()
        .filter_map(|d| {
            let ms = d.cue_ms.filter(|_| d.cue_off_ms.is_some_and(|o| o.abs() <= reach))?;
            Some((ms, r.cues.iter().any(|c| c.ms == ms && c.source == "user")))
        })
        .collect();
    tc.dedup();
    rep.to_cues = tc.into_iter().map(|(ms, user)| DropAnchor { ms, from: if user { "user" } else { "cue" }.into() }).collect();
    rep
}
