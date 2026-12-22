//! The song breakdown (`src/breakdown.rs`, perform/BREAKDOWN.md) on synthetic arrangements with known changes.

use summit_analysis::breakdown::{breakdown, Breakdown, Moment, MomentKind};
use summit_analysis::sections::{analyse_with, synth_arrangement, Analysis, SynthPart};
use summit_analysis::segment::Options;

const SR: u32 = 22050;

fn run(parts: &[(SynthPart, usize)]) -> (Analysis, Breakdown) {
    let (pcm, bpm, off) = synth_arrangement(SR, parts);
    let a = analyse_with(&pcm, 2, SR, bpm, off, true, &Options { vocals: Some(&[]), ..Default::default() });
    let b = breakdown(&a);
    (a, b)
}

fn at(b: &Breakdown, k: MomentKind) -> Vec<usize> {
    b.moments.iter().filter(|m| m.kind == k).map(|m| m.bar).collect()
}

/// 8 bars of hats, 16 of groove, an 8-bar build, a 16-bar drop with a one-bar stop before its second half,
/// 8 of hats.
fn club() -> Vec<(SynthPart, usize)> {
    use SynthPart::*;
    vec![(Hats(1.0), 32), (Groove, 64), (Build, 32), (Drop, 28), (Silence, 4), (Drop, 32), (Hats(1.0), 32)]
}

#[test]
fn the_bass_and_the_kick_are_heard_coming_and_going() {
    use SynthPart::*;
    let (_, b) = run(&[(Hats(1.0), 32), (Groove, 64), (Hats(1.0), 32), (Drop, 64), (Hats(1.0), 32)]);
    assert_eq!(at(&b, MomentKind::LowIn), [8, 32], "{:?}", b.moments);
    assert_eq!(at(&b, MomentKind::LowOut), [24, 48], "{:?}", b.moments);
    assert_eq!(at(&b, MomentKind::KickIn), [8, 32], "{:?}", b.moments);
    assert_eq!(at(&b, MomentKind::KickOut), [24, 48], "{:?}", b.moments);
}

#[test]
fn a_stop_inside_the_drop_lands_on_a_second_hit() {
    let (a, b) = run(&club());
    let stop: Vec<&Moment> = b.moments.iter().filter(|m| m.kind == MomentKind::Stop).collect();
    assert_eq!(stop.len(), 1, "{:?}", b.moments);
    assert_eq!(stop[0].bar, 40);
    assert!((stop[0].end - a.bars[40]).abs() < 0.15 && stop[0].t < a.bars[40] - 1.0, "{:?}", stop[0]);
    assert_eq!(at(&b, MomentKind::SecondHit), [40], "{:?}", b.moments);
}

#[test]
fn tension_climbs_into_the_drop_and_lets_go_on_it() {
    let (_, b) = run(&club());
    let t: Vec<f32> = b.bars.iter().map(|x| x.tension).collect();
    assert!(t[31] >= 0.7, "the last bar of the build: {t:?}");
    assert!(t[32] <= 0.1, "the drop: {t:?}");
    assert!(t[31] > t[27] && t[27] > t[24], "it climbs: {t:?}");
    assert!((24..32).all(|j| t[j] <= t[31]), "highest right before the drop: {t:?}");
    assert_eq!((b.bars[24].to_peak, b.bars[31].to_peak, b.bars[32].to_peak), (Some(8), Some(1), Some(0)));
    // nothing to lean on after the last peak
    assert!(b.bars[48..].iter().all(|x| x.to_peak.is_none() && x.tension == 0.0));
}

#[test]
fn a_steady_groove_has_no_moments() {
    use SynthPart::*;
    let (_, b) = run(&[(Groove, 192)]);
    assert!(b.moments.is_empty(), "{:?}", b.moments);
    assert!((48..=49).contains(&b.bars.len()));
}

#[test]
fn short_and_empty_tracks_give_an_empty_breakdown() {
    assert!(breakdown(&Analysis::default()).bars.is_empty());
    let (_, b) = run(&[(SynthPart::Groove, 8)]);
    assert!(b.bars.is_empty() && b.moments.is_empty());
}
