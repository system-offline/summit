//! Section starts sit on the bar where the music changes (not on a smoothed estimate or a guessed
//! phrase grid), on the bar lines of the grid they were asked for, and Drop 1 (auto cue D) and the
//! drop section are the same moment. Synthetic tracks; the real-track check is `examples/drop_eval`.

use summit_analysis::sections::{analyse_channels, analyse_on_grid, synth_arrangement, Analysis, SectionKind, SynthPart};
use SynthPart::*;

const SR: u32 = 22050;

fn period(bpm: f64) -> f64 {
    60.0 / bpm
}

/// Section starts as (kind, beats from the track's first beat), the opening section left out.
fn starts(a: &Analysis, offset: f64) -> Vec<(SectionKind, f64)> {
    a.sections.iter().skip(1).map(|s| (s.kind, (s.start - offset) / period(a.bpm))).collect()
}

fn start_at(a: &Analysis, offset: f64, beat: f64) -> Option<SectionKind> {
    starts(a, offset).iter().find(|s| (s.1 - beat).abs() < 0.05).map(|s| s.0)
}

/// Like "Tunes Since '89": a quiet first bar, then loud hats (the old phrase grid started where the
/// loudness crossed a threshold: bar 1), a groove, one bar of full stop, the drop on bar 24 = 3 × 8.
fn tunes_like() -> Vec<(SynthPart, usize)> {
    vec![(Hats(1.0), 4), (Hats(6.0), 28), (Groove, 60), (Silence, 4), (Drop, 64), (Hats(6.0), 32), (Groove, 32), (Build, 32), (Drop, 64), (Hats(1.0), 32)]
}

#[test]
fn a_quiet_first_bar_does_not_shift_the_phrase_grid_or_the_drop() {
    let (pcm, bpm, offset) = synth_arrangement(SR, &tunes_like());
    for (name, a) in [("free", analyse_channels(&pcm, 2, SR, bpm, offset)), ("on grid", analyse_on_grid(&pcm, 2, SR, bpm, offset))] {
        assert_eq!(a.downbeat_phase, 0, "{name}");
        assert_eq!(a.phrase_phase, 0, "{name}: phrases start on the first bar");
        assert_eq!(start_at(&a, a.beat_offset, 96.0), Some(SectionKind::Drop), "{name}: the drop section starts on bar 24: {:?}", starts(&a, a.beat_offset));
        // nothing one bar late (the bug: the lighting drop 4 beats after the music's)
        assert_eq!(start_at(&a, a.beat_offset, 100.0), None, "{name}");
        let d = a.drop1.as_ref().expect("drop 1");
        assert_eq!(d.bar, 24, "{name}: {d:?}");
        let b = a.boundaries.iter().find(|b| b.drop1).expect("the Drop 1 boundary");
        assert_eq!((b.bar, b.beat), (24, 96), "{name}");
        assert!(b.on_phrase && b.confidence > 0.5 && b.why.contains("Drop 1 at bar 25") && b.why.contains("come in on this bar"), "{name}: {b:?}");
        // every boundary says why and how sure
        assert_eq!(a.boundaries.len(), a.sections.len() - 1, "{name}");
        assert!(a.boundaries.iter().all(|b| !b.why.is_empty() && (0.0..=1.0).contains(&b.confidence)), "{name}");
    }
}

/// A 9-bar build: the drop comes one bar after the phrase start. The section starts where the kick
/// and bass come back (bar 41), not on the phrase grid (bar 40).
#[test]
fn a_drop_one_bar_after_the_phrase_start_is_placed_on_its_own_bar() {
    let (pcm, bpm, offset) = synth_arrangement(SR, &[(Hats(6.0), 64), (Groove, 64), (Build, 36), (Drop, 64), (Hats(6.0), 32), (Groove, 28), (Hats(1.0), 32)]);
    let a = analyse_on_grid(&pcm, 2, SR, bpm, offset);
    assert_eq!(start_at(&a, offset, 164.0), Some(SectionKind::Drop), "{:?}", starts(&a, offset));
    assert_eq!(start_at(&a, offset, 160.0), None, "no boundary on the phrase bar before it");
    // Drop 1 (here the groove, where kick and bass first come in) is a section start as well
    let d = a.drop1.as_ref().expect("drop 1");
    assert!(a.sections.iter().any(|s| (s.start - d.time).abs() < 1e-9), "{d:?}");
    // the groove and the build start on their bars too
    assert!(start_at(&a, offset, 64.0).is_some() && start_at(&a, offset, 128.0).is_some(), "{:?}", starts(&a, offset));
}

/// The drop lands 2 beats after a bar line (a half-bar pickup): one section start on a bar line next
/// to it (sections are bar-resolution), and Drop 1 is that same bar.
#[test]
fn a_drop_two_beats_off_the_bar_gets_the_adjacent_bar_line() {
    let (pcm, bpm, offset) = synth_arrangement(SR, &[(Hats(6.0), 64), (Groove, 64), (Build, 34), (Drop, 62), (Hats(6.0), 32), (Groove, 32), (Hats(1.0), 32)]);
    let a = analyse_on_grid(&pcm, 2, SR, bpm, offset);
    let near: Vec<f64> = starts(&a, offset).iter().map(|s| s.1).filter(|b| (b - 162.0).abs() <= 12.0).collect();
    assert_eq!(near.len(), 1, "one boundary at the drop: {:?}", starts(&a, offset));
    assert!((near[0] - 162.0).abs() <= 2.05 && (near[0] / 4.0).fract().abs() < 1e-6, "on the bar line next to the drop: {near:?}");
    let d = a.drop1.as_ref().unwrap();
    assert!(a.sections.iter().any(|s| (s.start - d.time).abs() < 1e-9), "a section starts on Drop 1: {d:?}");
}

/// The caller's grid is used as it is: a grid one beat later than the music's bar line (the deck's
/// grid and the analysed one disagree by a beat) gives sections on *that* grid's bar lines, the drop
/// on the bar line next to the real one; without a grid the analysis finds the bar line itself.
#[test]
fn sections_follow_the_grid_they_are_given() {
    let (pcm, bpm, offset) = synth_arrangement(SR, &tunes_like());
    let p = period(bpm);
    for shift in [0usize, 1, 2, 3] {
        let first = offset + shift as f64 * p;
        let a = analyse_on_grid(&pcm, 2, SR, bpm, first);
        assert_eq!(a.bpm, bpm, "the tempo is not refined");
        assert!((a.beat_offset - offset).abs() < 1e-9, "nor the phase: {}", a.beat_offset);
        assert_eq!(a.downbeat_phase, shift);
        for s in a.sections.iter().skip(1) {
            let bars = (s.start - first) / (4.0 * p);
            assert!((bars - bars.round()).abs() < 1e-6, "shift {shift}: section start {} is not on a bar line of the grid", s.start);
        }
        let drop = offset + 96.0 * p;
        let d = a.drop1.as_ref().expect("drop 1");
        let tol = if shift == 0 { 1e-6 } else { 3.0 * p + 1e-6 };
        assert!((d.time - drop).abs() <= tol, "shift {shift}: Drop 1 at {} vs the music's {drop}", d.time);
        assert!(a.sections.iter().any(|s| s.kind == SectionKind::Drop && (s.start - d.time).abs() < 1e-9), "shift {shift}: a drop section starts on Drop 1");
        // told only a beat (not the bar line), the analysis finds the music's own bar
        let f = analyse_channels(&pcm, 2, SR, bpm, first);
        assert_eq!(start_at(&f, f.beat_offset, 96.0), Some(SectionKind::Drop), "shift {shift} free: {:?}", starts(&f, f.beat_offset));
    }
}

/// A grid whose first downbeat is a few ms before 0 (a rekordbox grid on the gapless timeline)
/// keeps that bar as bar 0.
#[test]
fn a_downbeat_just_before_zero_stays_the_first_bar() {
    let (pcm, bpm, offset) = synth_arrangement(SR, &tunes_like());
    // cut the lead-in so the first beat is 4 ms before the start of the file
    let cut = ((offset + 0.004) * SR as f64).round() as usize * 2;
    let a = analyse_on_grid(&pcm[cut..], 2, SR, bpm, -0.004);
    assert_eq!(a.downbeat_phase, 0);
    assert!((a.beat_offset + 0.004).abs() < 1e-9);
    assert_eq!(a.drop1.as_ref().map(|d| d.bar), Some(24));
}

#[cfg(feature = "core")]
mod core {
    use super::*;
    use summit_analysis::core_adapter::structure_outputs;
    use summit_analysis::cues::{CueKind, CueOptions, Role};
    use summit_analysis::grid::BeatGrid;
    use summit_analysis::PcmView;

    /// What the "structure" analyzer stores: the Drop 1 hot cue and a drop section start are the same
    /// millisecond, on a downbeat of the grid, whatever the grid's bar line; sections carry a
    /// confidence and a why.
    #[test]
    fn the_drop_1_cue_and_the_drop_section_are_the_same_moment() {
        let (pcm, bpm, offset) = synth_arrangement(SR, &tunes_like());
        let p = period(bpm);
        let view = PcmView { samples: &pcm, channels: 2, sample_rate: SR };
        for shift in [0usize, 1] {
            let first = offset + shift as f64 * p;
            let grid = BeatGrid::constant(bpm, first, 1);
            let (segs, cues) = structure_outputs(view, &grid, &[], &CueOptions::default());
            let d = cues.iter().find(|c| c.kind == CueKind::Hot && c.role == Role::Drop1).expect("Drop 1 cue");
            let sec = segs.iter().find(|s| s.level == "section" && (s.start_ms - d.start * 1000.0).abs() < 1e-6).unwrap_or_else(|| panic!("shift {shift}: no section starts on the Drop 1 cue at {}", d.start));
            assert_eq!(sec.kind.as_deref(), Some("drop"), "shift {shift}");
            let bars = (d.start - first) / (4.0 * p);
            assert!((bars - bars.round()).abs() < 1e-6, "shift {shift}: on a downbeat of the grid");
            if shift == 0 {
                assert!((d.start - (offset + 96.0 * p)).abs() < 1e-6, "the music's drop");
            }
            let label = sec.label.as_deref().unwrap_or("");
            assert!(label.contains("Drop 1 at bar") && label.contains("boundary confidence") && label.matches("Drop 1 at bar").count() == 1, "{label}");
            assert!(sec.confidence.is_some_and(|c| c > 0.5), "{:?}", sec.confidence);
            // every section but the first has a confidence; each starts on a downbeat of the grid
            for s in segs.iter().filter(|s| s.level == "section").skip(1) {
                assert!(s.confidence.is_some(), "{s:?}");
                let b = (s.start_ms / 1000.0 - first) / (4.0 * p);
                assert!((b - b.round()).abs() < 1e-6, "shift {shift}: {s:?}");
            }
        }
    }
}
