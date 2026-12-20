//! [buildfix] Section starts on the beat the music really changes at (perform/DROPSYNC.md › Builds).
//!
//! A build's lighting ends where the next section starts, so a section start that is late puts the
//! build ramp over the first bars of the chorus / drop (Don't You Want Me, PDM Extended: the stored
//! drop was 7 beats after the bass came back). The section analysis places starts on *its* bar
//! lines; the per-beat level curves say on which beat the level actually steps. [`settle`] moves
//! every section start with a clear, unambiguous level step near it onto that beat (≤ 2 bars
//! earlier, ≤ 3 beats later), before the generator runs: the build before it is compressed to the
//! real build (a 2-bar build gets a 2-bar ramp), and every look, hit and black beat that hangs off
//! the section start moves with it. [`entry_offsets`] measures the same for an existing show.

use serde::{Deserialize, Serialize};

use crate::analysis::{Analysis, BeatCurves};
use crate::show::{SectionKind, Show};

/// Version of the settle pass (`Show.sync.settle_version`; 0 = the show never went through it).
pub const SETTLE_VERSION: u32 = 1;

/// A section start may move this many beats earlier (2 bars) / later onto the level step.
pub const SETTLE_BACK_BEATS: usize = 8;
pub const SETTLE_FWD_BEATS: usize = 3;
/// The step between the levels before and after must be at least this (level = low + loudness, 0..2).
pub const MIN_STEP: f32 = 0.25;
/// A beat is on the new level when it is within this of the new section's median level.
pub const NEW_TOL: f32 = 0.15;
/// Beats that must sit on the new level from the step on, and on the old level right before it.
const HOLD_NEW: usize = 4;
const HOLD_OLD: usize = 2;

/// A section start that was moved onto the audio (recorded in `Show.sync.settled`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Settled {
    /// Where the section starts now / where the analysis had it, audio ms.
    pub ms: f64,
    pub from_ms: f64,
    /// Beats it moved (negative = earlier).
    pub moved_beats: f64,
    /// Kind of the section that starts here and of the one before.
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub before: String,
}

fn level(c: &BeatCurves, b: usize) -> f32 {
    c.low.get(b).copied().unwrap_or(0.0) + c.loudness.get(b).copied().unwrap_or(0.0)
}

fn median(v: &mut [f32]) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f32::total_cmp);
    v[v.len() / 2]
}

/// The beat near boundary `k` (between a section from `prev_start` and one to `next_end`) at which
/// the level steps from the old section's to the new one's, and the step (+ = the music comes in).
/// None = no clear step, or more than one place it could be (the boundary is left alone).
pub fn entry_beat(c: &BeatCurves, prev_start: usize, k: usize, next_end: usize) -> Option<(usize, f32)> {
    let n = c.loudness.len().min(c.low.len());
    let next_end = next_end.min(n);
    if k < prev_start + 4 || k + 4 > next_end {
        return None;
    }
    // the old level: the section before, without the beats a late boundary may have given it
    let mut old: Vec<f32> = (prev_start.max(k.saturating_sub(48))..k).map(|b| level(c, b)).collect();
    let mut new: Vec<f32> = (k..next_end.min(k + 16)).map(|b| level(c, b)).collect();
    let (lo, hi) = (median(&mut old), median(&mut new));
    let step = hi - lo;
    if step.abs() < MIN_STEP {
        return None;
    }
    // "new" = within NEW_TOL of the new section's own level: a pickup fill or a few lighter kicks
    // before a drop sit well under it (measured: 8 dB less bass) and must not pull the start early
    let thr = hi - step.signum() * NEW_TOL.min(step.abs() / 2.0);
    let is_new = |b: usize| (level(c, b) - thr) * step.signum() > 0.0;
    let from = k.saturating_sub(SETTLE_BACK_BEATS).max(prev_start + 4);
    let to = (k + SETTLE_FWD_BEATS).min(next_end.saturating_sub(4));
    let mut found: Option<usize> = None;
    for j in from..=to {
        if j < HOLD_OLD || j + HOLD_NEW > n {
            continue;
        }
        if (0..HOLD_NEW).all(|i| is_new(j + i)) && (1..=HOLD_OLD).all(|i| !is_new(j - i)) {
            if found.is_some() {
                return None; // two candidates: ambiguous
            }
            found = Some(j);
        }
    }
    let j = found?;
    // one beat before the bar line the analysis chose, with the bigger rise still on the bar line, is a pick-up
    // (a snare fill, the singer's upbeat into a chorus: Paramore, Miracle, +0.17 then +0.28), not the entry
    // (a bass that comes in a beat early: +1.4 then +0.1): the look and its hit stay on the bar line
    if j + 1 == k && j > 0 && (level(c, k) - level(c, j)) * step.signum() > (level(c, j) - level(c, j - 1)) * step.signum() {
        return None;
    }
    // everything between the step and a later boundary must already be the new level (else the
    // step is something inside the old section, not this boundary)
    if j < k && !(j..k).all(is_new) {
        return None;
    }
    Some((j, step))
}

/// Move every section start onto its level step (see the module doc). `keep_ms`: starts within
/// 1 ms of these stay (the user's own cue put them there). Returns what moved.
pub fn settle(a: &mut Analysis, keep_ms: &[f64]) -> Vec<Settled> {
    let mut out = vec![];
    let bpb = a.beats_per_bar.max(1) as f64;
    for si in 1..a.sections.len() {
        let (prev_start, k, next_end) = (a.sections[si - 1].start_beat, a.sections[si].start_beat, a.sections[si].end_beat);
        if keep_ms.iter().any(|m| (m - a.sections[si].start * 1000.0).abs() < 1.0) {
            continue;
        }
        let Some((j, step)) = entry_beat(&a.curves, prev_start, k, next_end) else { continue };
        if j == k || j >= a.beats.len() {
            continue;
        }
        let (time, from) = (a.beats[j], a.sections[si].start);
        let moved = j as f64 - k as f64;
        let why = format!(
            "start moved {} beat{} {} onto the beat the level {} ({:.2} s)",
            moved.abs(),
            if moved.abs() == 1.0 { "" } else { "s" },
            if moved < 0.0 { "earlier" } else { "later" },
            if step > 0.0 { "comes in" } else { "falls" },
            time
        );
        {
            let p = &mut a.sections[si - 1];
            p.end_beat = j;
            p.end = time;
            p.bars = ((p.end_beat - p.start_beat) as f64 / bpb).round().max(1.0) as usize;
            p.cuts.retain(|c| *c > p.start_beat && *c < j);
        }
        let s = &mut a.sections[si];
        s.start_beat = j;
        s.start = time;
        s.bars = ((s.end_beat - s.start_beat) as f64 / bpb).round().max(1.0) as usize;
        s.cuts.retain(|c| *c > j && *c < s.end_beat);
        s.reason = format!("{}; {why}", s.reason);
        out.push(Settled { ms: time * 1000.0, from_ms: from * 1000.0, moved_beats: moved, kind: s.kind.as_str().into(), before: a.sections[si - 1].kind.as_str().into() });
    }
    out
}

/// One section start of a show against the audio's level step.
#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct EntryOffset {
    pub label: String,
    pub kind: String,
    /// Kind of the section before (a "build" here with `off_beats` > 0 = the build's lighting runs
    /// into the section).
    pub before: String,
    pub ms: f64,
    /// Where the level steps, audio ms; the show's start minus it, in beats (+ = lights late).
    pub audio_ms: f64,
    pub off_beats: f64,
    pub step: f32,
}

/// Every section start of `show` that has a clear level step near it in `a`'s curves (any
/// analysis of the same audio), with its offset. Starts without a clear step are left out.
pub fn entry_offsets(show: &Show, a: &Analysis) -> Vec<EntryOffset> {
    let n = a.beats.len();
    if n < 16 {
        return vec![];
    }
    let near = |ms: f64| -> usize {
        let t = ms / 1000.0;
        let i = a.beats.partition_point(|b| *b < t);
        if i == 0 {
            0
        } else if i >= n {
            n - 1
        } else if (a.beats[i] - t).abs() < (t - a.beats[i - 1]).abs() {
            i
        } else {
            i - 1
        }
    };
    let mut out = vec![];
    for i in 1..show.sections.len() {
        let (p, s) = (&show.sections[i - 1], &show.sections[i]);
        let (ms, k) = (show.to_ms(s.start), near(show.to_ms(s.start)));
        let Some((j, step)) = entry_beat(&a.curves, near(show.to_ms(p.start)), k, near(show.to_ms(s.end))) else { continue };
        out.push(EntryOffset {
            label: s.label.clone(),
            kind: kind_str(s.kind).into(),
            before: kind_str(p.kind).into(),
            ms,
            audio_ms: a.beats[j] * 1000.0,
            off_beats: (ms - a.beats[j] * 1000.0) / (60000.0 / a.bpm.max(1.0)),
            step,
        });
    }
    out
}

fn kind_str(k: SectionKind) -> &'static str {
    k.as_str()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::{analyse_pcm, synth_arrangement, SynthPart};
    use crate::show::Effect;

    /// One 44 fps frame, ms.
    const FRAME_MS: f64 = 1000.0 / 44.0;

    /// Don't You Want Me (Purple Disco Machine Extended Mix), track 3219: per-beat loudness / low
    /// of bars 84..98 on the analysed grid (bar 84 = 166.576 s, 121 BPM), as `drop_probe` printed
    /// them. The break starts on beat 2 of bar 88, the bass is back on beat 2 of bar 92 (182.940 s).
    fn dywm() -> BeatCurves {
        let loud: [f32; 56] = [
            0.96, 0.97, 0.98, 0.91, 0.95, 0.93, 0.94, 0.90, 0.92, 0.95, 0.99, 0.92, 0.96, 1.00, 0.99, 0.94, // 84..87
            0.94, 0.79, 0.77, 0.71, 0.69, 0.76, 0.78, 0.72, 0.73, 0.78, 0.75, 0.79, 0.77, 0.76, 0.79, 0.79, // 88..91
            0.82, 0.98, 0.99, 0.94, 0.98, 0.99, 0.97, 0.89, 0.90, 0.99, 1.00, 0.93, 0.94, 0.98, 0.99, 0.94, // 92..95
            0.90, 0.95, 1.00, 0.95, 0.98, 0.97, 1.00, 0.90, // 96..97
        ];
        let low: [f32; 56] = [
            0.96, 0.98, 1.00, 0.97, 0.96, 0.97, 0.97, 0.97, 0.96, 0.98, 0.99, 0.96, 0.97, 1.00, 0.99, 0.97,
            0.96, 0.80, 0.65, 0.80, 0.64, 0.80, 0.65, 0.80, 0.66, 0.79, 0.66, 0.80, 0.67, 0.81, 0.65, 0.79,
            0.63, 0.98, 0.97, 0.97, 0.97, 0.99, 0.98, 0.97, 0.96, 0.99, 1.00, 0.97, 0.97, 0.98, 0.98, 0.97,
            0.96, 0.97, 0.98, 0.97, 0.97, 0.98, 1.00, 0.97,
        ];
        BeatCurves { low: low.to_vec(), loudness: loud.to_vec(), ..Default::default() }
    }

    #[test]
    fn dont_you_want_me_drop_is_where_the_bass_comes_back() {
        let c = dywm();
        // the saved show (analysis v2): "Build 1" bars 88..94, "Drop 2" from bar 94 (186.411 s):
        // 7 beats after the bass came back, so the build's lighting played over the chorus
        assert_eq!(entry_beat(&c, 16, 40, 56).map(|e| e.0), Some(33), "v2 boundary");
        // analysis v3: bar 92 (182.444 s), one beat before it
        assert_eq!(entry_beat(&c, 16, 32, 56).map(|e| e.0), Some(33), "v3 boundary");
        // on it: stays
        assert_eq!(entry_beat(&c, 17, 33, 56).map(|e| e.0), Some(33));
        // the break: the last full kick is on beat 1 of bar 88, the level falls on beat 2
        let (j, step) = entry_beat(&c, 0, 16, 32).expect("the break");
        assert_eq!(j, 17);
        assert!(step < 0.0);
        // 186.411 s − 7 beats of 121 BPM = 182.940 s
        let ms: f64 = 166_576.0 + 33.0 * 60_000.0 / 121.0;
        assert!((ms - 182_940.0).abs() < 2.0, "{ms}");
    }

    #[test]
    fn a_pickup_before_the_drop_does_not_pull_it_early() {
        // lighter kicks on the 3 beats before the drop (Diamonds, Damager: 8 dB less bass)
        let mut low = vec![0.2f32; 32];
        let mut loud = vec![0.6f32; 32];
        for b in 13..16 {
            low[b] = 0.72;
            loud[b] = 0.85;
        }
        for b in 16..32 {
            low[b] = 0.98;
            loud[b] = 0.97;
        }
        let c = BeatCurves { low, loudness: loud, ..Default::default() };
        assert_eq!(entry_beat(&c, 0, 16, 32).map(|e| e.0), Some(16));
    }

    /// A band: the level alternates with kick and snare, a fill on the beat before the chorus lifts it half
    /// way, and the chorus comes in on the bar line (Paramore, Miracle: 1.49, 1.66 | 1.94). The start stays on
    /// the bar line. A bass that is fully in a beat early still moves the start.
    #[test]
    fn a_one_beat_pick_up_into_a_chorus_is_not_the_entry() {
        let mut low = vec![0.0f32; 96];
        let mut loud = vec![0.0f32; 96];
        for b in 0..96 {
            let snare = b % 2 == 1;
            (low[b], loud[b]) = if b < 48 { (if snare { 0.58 } else { 0.88 }, 0.6) } else { (if snare { 0.9 } else { 0.96 }, 0.85) };
        }
        loud[47] = 0.79; // the fill
        low[47] = 0.87;
        loud[48] = 0.97; // the crash on the chorus' first beat
        let c = BeatCurves { low: low.clone(), loudness: loud.clone(), ..Default::default() };
        assert_eq!(entry_beat(&c, 0, 48, 96), None, "levels {:?}", (44..50).map(|b| level(&c, b)).collect::<Vec<_>>());
        // the same boundary with the full level already on beat 47
        loud[47] = 0.85;
        low[47] = 0.96;
        let c = BeatCurves { low, loudness: loud, ..Default::default() };
        assert_eq!(entry_beat(&c, 0, 48, 96).map(|e| e.0), Some(47));
    }

    #[test]
    fn flat_or_ambiguous_boundaries_are_left_alone() {
        let c = BeatCurves { low: vec![0.9; 64], loudness: vec![0.9; 64], ..Default::default() };
        assert_eq!(entry_beat(&c, 0, 32, 64), None);
    }

    /// Groove, an N-bar build (no kick, riser), then the chorus: the lighting of the build ends
    /// within one 44 fps frame of the chorus' first beat, however short the build is.
    fn build_into_chorus(build_bars: usize, late_beats: usize) {
        let sr = 22050;
        let parts = [(SynthPart::Groove, 64), (SynthPart::Build, build_bars * 4), (SynthPart::Drop, 64), (SynthPart::Groove, 32)];
        let (pcm, bpm, offset) = synth_arrangement(sr, &parts);
        let mut a = analyse_pcm(&pcm, sr, bpm, offset);
        let entry_ms = (offset + (64 + build_bars * 4) as f64 * 60.0 / bpm) * 1000.0;
        // the old failure: the section after the build starts late (as analysis v2 had it)
        if late_beats > 0 {
            let si = (1..a.sections.len()).min_by(|x, y| (a.sections[*x].start * 1000.0 - entry_ms).abs().total_cmp(&(a.sections[*y].start * 1000.0 - entry_ms).abs())).unwrap();
            let k = a.sections[si].start_beat + late_beats;
            assert!(k + 4 <= a.sections[si].end_beat);
            a.sections[si].start_beat = k;
            a.sections[si].start = a.beats[k];
            a.sections[si - 1].end_beat = k;
            a.sections[si - 1].end = a.beats[k];
        }
        let moved = settle(&mut a, &[]);
        let show = crate::generate::generate(&a, r#"{"style":"club"}"#);
        let tag = format!("{build_bars}-bar build, boundary {late_beats} beats late: moved {moved:?}, sections {:?}", show.sections.iter().map(|s| (s.kind, show.to_ms(s.start).round())).collect::<Vec<_>>());
        // a section starts on the chorus' first beat
        let si = show.sections.iter().position(|s| (show.to_ms(s.start) - entry_ms).abs() <= FRAME_MS).unwrap_or_else(|| panic!("no section start on the entry {entry_ms:.0}: {tag}"));
        assert!(si > 0, "{tag}");
        // nothing that belongs to the build plays past it: the section before ends there, and every
        // cue that starts before the entry in that section (ramps, chases, the Build effect, strobes)
        let before = &show.sections[si - 1];
        assert!((show.to_ms(before.end) - entry_ms).abs() <= FRAME_MS, "{tag}");
        let mut builds = 0;
        for c in show.tracks.iter().flat_map(|t| &t.cues) {
            let (s, e) = (show.to_ms(c.start), show.to_ms(c.end));
            let is_build = matches!(c.effect, Some(Effect::Build(_)));
            builds += is_build as usize;
            if (is_build || s >= show.to_ms(before.start) - 1.0) && s < entry_ms - FRAME_MS {
                assert!(e <= entry_ms + FRAME_MS, "a cue from {s:.0} runs to {e:.0}, past the entry {entry_ms:.0} ({:?}): {tag}", c.effect);
            }
        }
        // (a build the generator leaves dark: a two-bar pull-back with next to nothing playing)
        if before.kind == SectionKind::Build && !before.why.contains("silent") {
            assert!(builds > 0, "a build section without its Build effect: {tag}");
            // compressed to the real build, not padded to a template
            let len = show.to_ms(before.end) - show.to_ms(before.start);
            assert!(len <= (build_bars * 4) as f64 * 60_000.0 / bpm + FRAME_MS, "{len:.0} ms: {tag}");
        }
    }

    #[test]
    fn build_lighting_ends_on_the_chorus_2_bars() {
        build_into_chorus(2, 0);
    }

    #[test]
    fn build_lighting_ends_on_the_chorus_4_bars() {
        build_into_chorus(4, 0);
        build_into_chorus(4, 8); // two bars late, as the saved Don't You Want Me show
        build_into_chorus(4, 3);
    }

    #[test]
    fn build_lighting_ends_on_the_chorus_8_bars() {
        build_into_chorus(8, 0);
        build_into_chorus(8, 8);
        build_into_chorus(8, 4);
    }

    #[test]
    fn settle_is_idempotent_and_keeps_user_starts() {
        let sr = 22050;
        let (pcm, bpm, offset) = synth_arrangement(sr, &[(SynthPart::Groove, 64), (SynthPart::Build, 32), (SynthPart::Drop, 64), (SynthPart::Groove, 32)]);
        let mut a = analyse_pcm(&pcm, sr, bpm, offset);
        settle(&mut a, &[]);
        assert!(settle(&mut a, &[]).is_empty());
        let si = a.sections.iter().position(|s| s.kind == SectionKind::Drop).expect("a drop");
        let k = a.sections[si].start_beat + 4;
        a.sections[si].start_beat = k;
        a.sections[si].start = a.beats[k];
        a.sections[si - 1].end_beat = k;
        a.sections[si - 1].end = a.beats[k];
        let mut b = a.clone();
        assert!(settle(&mut b, &[a.beats[k] * 1000.0]).iter().all(|m| (m.from_ms - a.beats[k] * 1000.0).abs() > 1.0), "the user's start stays");
        let m = settle(&mut a, &[]);
        assert!(m.iter().any(|m| m.moved_beats == -4.0), "{m:?}");
    }
}
