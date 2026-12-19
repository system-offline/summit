//! Which bar is *Drop 1* (hot cue D): every downbeat from 4 bars after *Mix in* to 85 % of the track
//! is scored on what a DJ hears at a drop, and the best one wins.
//!
//! The score is a linear model over per-bar features from the section analysis' beat curves (0..1
//! within the track), fitted as a conditional logit ("which bar of this track is the user's D?") on
//! the user's own rekordbox hot cues D (450 tracks, `examples/cue_eval.rs` + the research notes in
//! perform/DESIGN.md › Auto cues). Positive: the next 8 bars are among the loudest of the track,
//! full bass, the bass and the energy jump at the bar (over 4 bars and over 1 bar), the bass returns
//! after a dip (a filter-out), a section starting on the bar (cues v4: section starts now sit on the
//! bar of the change, and the weights were refitted on them), right after a build or break, an 8-bar
//! phrase start. Negative: late in
//! the track (the user's D is the *first* big drop, not the biggest), the first 16 bars (a loud intro),
//! bass-less bars right before (still inside the break), and a loudness recovery from a full stop
//! (a short break inside a drop). Riser and snare-roll endings, kick re-entry and 16/32-bar phrases
//! were tried and carried no weight on this data, so they are left out. Genre-specific weights
//! didn't beat the shared ones on held-out tracks (too few tracks per genre).

use crate::sections::{Analysis, SectionKind, Segment};

/// One scored candidate bar.
#[derive(Clone, Debug, PartialEq)]
pub struct DropCandidate {
    /// Index into the cue planner's downbeats.
    pub bar: usize,
    pub score: f32,
    /// Feature contributions (name, score contribution) for the "why" line, largest first.
    pub parts: Vec<(&'static str, f32)>,
}

/// (feature, weight per unit, mean over all candidates in the fit): contribution = w · (x − mean).
const MODEL: [(&str, f32, f32); 14] = [
    ("late in the track", -7.713, 0.249),
    ("in the first 16 bars", -2.287, 0.106),
    ("loud next 8 bars", 6.758, 0.746),
    ("full bass", 1.858, 0.752),
    ("bass jumps in", 1.785, 0.010),
    ("bass hits on the bar", 1.474, 0.003),
    ("energy jumps in", 1.670, 0.014),
    ("energy hits on the bar", 1.508, 0.003),
    ("recovers from a stop", -2.372, 0.206),
    ("bass returns after a filter-out", 1.354, 0.213),
    ("no bass before", -1.295, 0.181),
    ("8-bar phrase start", 0.573, 0.124),
    ("right after a build / break", 0.447, 0.027),
    ("a section starts here", 1.791, 0.067),
];

fn mean(v: &[f32]) -> f32 {
    if v.is_empty() {
        0.0
    } else {
        v.iter().sum::<f32>() / v.len() as f32
    }
}

/// Score every candidate bar; `downbeats` / `origin` as in `cues::Bars`. Sorted best first.
pub fn candidates(a: &Analysis, downbeats: &[f64], origin: usize, duration: f64) -> Vec<DropCandidate> {
    candidates_from(&a.beats, &a.curves.low, &a.curves.loudness, &a.sections, downbeats, origin, duration)
}

/// [`candidates`] from the parts of an analysis it reads: beat times, the per-beat bass and loudness
/// curves (0..1) and the sections (the section analysis scores Drop 1 itself, before it is complete).
pub fn candidates_from(beats: &[f64], low: &[f32], loud: &[f32], sections: &[Segment], downbeats: &[f64], origin: usize, duration: f64) -> Vec<DropCandidate> {
    // the beat curves should have one value per beat; if a caller's are shorter, score what both cover
    let nb = beats.len().min(low.len()).min(loud.len());
    let beats = &beats[..nb];
    if nb < 64 || downbeats.len() < origin + 9 || !(duration > 0.0) {
        return vec![];
    }
    let bi = |x: f64| -> usize { beats.partition_point(|&b| b < x - 1e-3).min(nb - 1) };
    let win = |v: &[f32], t0: f64, t1: f64| -> f32 {
        let (i, j) = (bi(t0), bi(t1));
        if j > i {
            mean(&v[i..j])
        } else {
            0.0
        }
    };
    let last = downbeats.len() - 1;
    let lmax = (origin..downbeats.len().saturating_sub(8)).map(|b| win(loud, downbeats[b], downbeats[(b + 8).min(last)])).fold(0f32, f32::max);
    let lmax = if lmax > 1e-3 { lmax } else { 1.0 };
    let mut out = vec![];
    for b in origin + 4..downbeats.len() - 4 {
        let t = downbeats[b];
        if t > 0.85 * duration {
            break;
        }
        let bar = downbeats[b + 1] - t;
        let rel = b - origin;
        let a4 = |v: &[f32]| win(v, t, t + 4.0 * bar);
        let b4 = |v: &[f32]| win(v, t - 4.0 * bar, t);
        let a8 = |v: &[f32]| win(v, t, t + 8.0 * bar);
        let dip = |v: &[f32]| {
            let lo = [2.0, 4.0, 6.0, 8.0].iter().map(|k| win(v, t - k * bar, t - (k - 2.0) * bar)).fold(f32::INFINITY, f32::min);
            (a8(v) - lo).max(0.0)
        };
        let before = {
            let (i, j) = (bi(t - 8.0 * bar), bi(t));
            if j > i {
                low[i..j].iter().filter(|&&x| x < 0.4).count() as f32 / (j - i) as f32
            } else {
                0.0
            }
        };
        let tol = 0.75 * bar;
        let at_start = sections.iter().any(|s| (s.start - t).abs() <= tol);
        let after_build = at_start
            && sections.iter().filter(|s| s.start < t - tol).last().is_some_and(|s| matches!(s.kind, SectionKind::Build | SectionKind::Break));
        let frac = (t / duration) as f32;
        let x: [f32; 14] = [
            frac * frac,
            (rel < 16) as u8 as f32,
            a8(loud) / lmax,
            a8(low),
            a4(low) - b4(low),
            win(low, t, t + bar) - win(low, t - bar, t),
            a4(loud) - b4(loud),
            win(loud, t, t + bar) - win(loud, t - bar, t),
            dip(loud),
            dip(low),
            before,
            (rel % 8 == 0) as u8 as f32,
            after_build as u8 as f32,
            at_start as u8 as f32,
        ];
        let mut parts: Vec<(&'static str, f32)> = MODEL.iter().zip(x.iter()).map(|(m, &v)| (m.0, m.1 * (v - m.2))).collect();
        let score = parts.iter().map(|p| p.1).sum();
        parts.sort_by(|p, q| q.1.abs().total_cmp(&p.1.abs()));
        out.push(DropCandidate { bar: b, score, parts });
    }
    out.sort_by(|p, q| q.score.total_cmp(&p.score));
    out
}

/// The "why" line for a picked drop: its strongest reasons and the runner-up.
pub fn why(best: &DropCandidate, runner_up: Option<&DropCandidate>, origin: usize) -> String {
    // a reason for the bar: a positive feature that is present, or "early" (the absence of the other
    // negative features is not a reason anyone would give)
    let positive = |name: &str| MODEL.iter().any(|m| m.0 == name && m.1 > 0.0);
    let pro: Vec<&str> = best
        .parts
        .iter()
        .filter(|p| p.1 > 0.15)
        .filter_map(|p| if positive(p.0) { Some(p.0) } else if p.0 == "late in the track" { Some("early in the track") } else { None })
        .take(3)
        .collect();
    let con: Vec<&str> = best.parts.iter().filter(|p| p.1 < -0.15).take(1).map(|p| p.0).collect();
    let mut s = format!("Drop 1 at bar {}: {}", best.bar.saturating_sub(origin) + 1, if pro.is_empty() { "best overall".into() } else { pro.join(", ") });
    if !con.is_empty() {
        s += &format!(" (against: {})", con.join(", "));
    }
    if let Some(r) = runner_up {
        s += &format!("; next best bar {} ({:+.1})", r.bar.saturating_sub(origin) + 1, r.score - best.score);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sections::BeatCurves;

    /// A 128 BPM track from per-bar (loudness, bass) levels, 4 beats a bar; sections as (kind, first bar).
    fn track(levels: &[(f32, f32)], secs: &[(SectionKind, usize)]) -> (Analysis, Vec<f64>, f64) {
        let p = 60.0 / 128.0;
        let nb = levels.len() * 4;
        let beats: Vec<f64> = (0..nb).map(|i| i as f64 * p).collect();
        let per_beat = |f: &dyn Fn(&(f32, f32)) -> f32| -> Vec<f32> { (0..nb).map(|i| f(&levels[i / 4])).collect() };
        let curves = BeatCurves { loudness: per_beat(&|l| l.0), low: per_beat(&|l| l.1), high: per_beat(&|l| l.0), mid: per_beat(&|l| l.0), ..Default::default() };
        let dur = nb as f64 * p;
        let sections = secs
            .iter()
            .enumerate()
            .map(|(i, &(kind, b))| {
                let e = secs.get(i + 1).map(|x| x.1).unwrap_or(levels.len());
                Segment { kind, start: b as f64 * 4.0 * p, end: e as f64 * 4.0 * p, start_beat: b * 4, end_beat: e * 4, bars: e - b, energy: 0.0, low: 0.0, high: 0.0, trend: 0.0, reason: String::new(), cuts: vec![] }
            })
            .collect();
        let a = Analysis { beats: beats.clone(), curves, sections, bpm: 128.0, ..Default::default() };
        let downbeats: Vec<f64> = beats.iter().step_by(4).copied().collect();
        (a, downbeats, dur)
    }

    fn bars(parts: &[(usize, f32, f32)]) -> Vec<(f32, f32)> {
        parts.iter().flat_map(|&(n, l, b)| std::iter::repeat((l, b)).take(n)).collect()
    }

    /// DJ-friendly intro (kick + bass), a filtered break, the bass back at bar 32: that is Drop 1, not
    /// the intro's start and not the slightly louder second drop late in the track.
    #[test]
    fn the_first_drop_after_a_break_wins_over_the_intro_and_the_biggest_drop() {
        use SectionKind::*;
        let lv = bars(&[(16, 0.6, 0.8), (8, 0.45, 0.2), (8, 0.55, 0.15), (32, 0.95, 1.0), (16, 0.4, 0.1), (8, 0.6, 0.2), (24, 1.0, 1.0), (16, 0.5, 0.6)]);
        let (a, db, dur) = track(&lv, &[(Intro, 0), (Break, 16), (Build, 24), (Drop, 32), (Break, 64), (Build, 80), (Drop, 88), (Outro, 112)]);
        let c = candidates(&a, &db, 0, dur);
        assert_eq!(c[0].bar, 32, "{:?}", &c[..3]);
        let w = why(&c[0], c.iter().find(|r| r.bar.abs_diff(32) >= 4), 0);
        assert!(w.starts_with("Drop 1 at bar 33: ") && w.contains("next best bar"), "{w}");
        // every candidate is a downbeat between 4 bars in and 85 % of the track, best first
        assert!(c.windows(2).all(|p| p[0].score >= p[1].score));
        assert!(c.iter().all(|x| x.bar >= 4 && db[x.bar] <= 0.85 * dur));
    }

    /// The bass coming back after a filter-out (same loudness) is what marks the drop.
    #[test]
    fn bass_returning_after_a_filter_out_is_the_drop() {
        use SectionKind::*;
        let lv = bars(&[(16, 0.5, 0.7), (16, 0.85, 0.1), (32, 0.9, 1.0), (32, 0.5, 0.5)]);
        let (a, db, dur) = track(&lv, &[(Intro, 0), (Verse, 16), (Drop, 32), (Outro, 64)]);
        let c = candidates(&a, &db, 0, dur);
        assert_eq!(c[0].bar, 32, "{:?}", &c[..3]);
        assert!(c[0].parts.iter().take(5).any(|p| p.0.starts_with("bass")), "{:?}", c[0].parts);
    }

    /// The synthetic track (hats intro, kick + bass from bar 16, build, drop at 40) scores the same way whatever
    /// the grid's phase (± a few ms, a downbeat 1–3 beats off) and sample rate: bar 16 first, bar 40 next.
    #[test]
    fn the_pick_is_stable_under_grid_phase_and_sample_rate() {
        use crate::sections::{analyse_pcm, synth_track};
        for sr in [22050u32, 44100] {
            let (pcm, bpm, offset) = synth_track(sr);
            let dur = pcm.len() as f64 / 2.0 / sr as f64;
            let p = 60.0 / bpm;
            for (beats, dt) in [(0.0, 0.0), (0.0, 0.01), (0.0, -0.01), (0.0, 0.03), (1.0, 0.0), (2.0, 0.0), (3.0, 0.0)] {
                let off = offset + beats * p + dt;
                let g = crate::grid::BeatGrid::constant(bpm, off, 1);
                let a = analyse_pcm(&pcm, sr, bpm, off);
                let b = crate::cues::Bars::new(&g, dur, &a);
                let c = candidates(&a, &b.downbeats, b.origin, dur);
                assert!(c.len() > 40, "sr {sr} shift {beats}/{dt}: {} candidates", c.len());
                assert_eq!(c[0].bar - b.origin, 16, "sr {sr} shift {beats}/{dt}: {:?}", &c[..3]);
                assert!(c[0].score - c.iter().find(|x| x.bar.abs_diff(c[0].bar) >= 4).unwrap().score > 0.25, "margin, sr {sr} shift {beats}/{dt}");
            }
        }
    }

    #[test]
    fn too_short_gives_no_candidates() {
        let (a, db, dur) = track(&bars(&[(8, 0.5, 0.5)]), &[]);
        assert!(candidates(&a, &db, 0, dur).is_empty());
    }
}
