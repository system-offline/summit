//! The dsp4 section segmenter (`src/segment/`): the switch, the `segments` shape, builds that end
//! on the bar the next section starts, short pull-backs, and the per-boundary why.

use summit_analysis::sections::{analyse_channels, analyse_with, synth_arrangement, SectionKind, SynthPart};
use summit_analysis::segment::{Algo, Form, Function, Options, Report};

const SR: u32 = 22050;

/// 8 bars of hats, 16 of groove, a 7-bar build and a 1-bar stop, a 16-bar drop, 8 of groove,
/// an 8-bar build, a 16-bar drop, 8 bars of hats.
fn track() -> (Vec<f32>, f64, f64) {
    use SynthPart::*;
    synth_arrangement(SR, &[(Hats(1.0), 32), (Groove, 64), (Build, 28), (Silence, 4), (Drop, 64), (Groove, 32), (Build, 32), (Drop, 64), (Hats(1.0), 32)])
}

fn dsp4(pcm: &[f32], bpm: f64, off: f64) -> summit_analysis::sections::Analysis {
    analyse_with(pcm, 2, SR, bpm, off, true, &Options { algo: Some(Algo::Dsp4), vocals: Some(&[]), ..Default::default() })
}

#[test]
fn auto_is_the_default_and_v3_is_unchanged() {
    let (pcm, bpm, off) = track();
    // "auto" (the two analyses fused, plus the model when its frames are given) is the default; v3 on request
    // is the analysis as it was before the segmenters
    let a = analyse_channels(&pcm, 2, SR, bpm, off);
    let b = analyse_with(&pcm, 2, SR, bpm, off, false, &Options { algo: Some(Algo::V3), vocals: None, ..Default::default() });
    assert!(b.segmenter.is_none() && b.fused.is_none());
    let rep = a.fused.as_ref().expect("the default analysis is the fused one");
    assert_eq!(rep.sections.len(), a.sections.len());
    assert!(!rep.model_used && rep.algo == "analysis", "{rep:?}");
    assert_eq!(a.boundaries.len(), a.sections.len() - 1);
    assert_eq!(Algo::default(), Algo::Auto);
    assert_eq!(Algo::parse("auto"), Some(Algo::Auto));
    assert_eq!(Algo::parse("model"), Some(Algo::Model));
    assert_eq!(Algo::parse("analysis"), Some(Algo::Analysis));
    assert_eq!(Algo::parse("\"dsp4\""), Some(Algo::Dsp4));
    assert_eq!(Algo::parse("v3"), Some(Algo::V3));
    assert_eq!(Algo::parse("nonsense"), None);
}

#[test]
fn sections_are_contiguous_and_builds_end_on_the_drop() {
    let (pcm, bpm, off) = track();
    let a = dsp4(&pcm, bpm, off);
    let period = 60.0 / bpm;
    let rep = a.segmenter.as_ref().expect("dsp4 report");
    assert_eq!(rep.sections.len(), a.sections.len());
    assert_eq!(rep.form, Form::Club, "{}", rep.form_why);
    assert!(a.sections.len() >= 6, "{:#?}", a.sections);
    // the same shape lighting consumes: contiguous, on bar lines, from 0 to the end
    assert_eq!(a.sections[0].start, 0.0);
    assert!((a.sections.last().unwrap().end - a.duration).abs() < 1e-6);
    for w in a.sections.windows(2) {
        assert_eq!(w[0].end, w[1].start, "{:#?}", a.sections);
        assert_eq!(w[0].end_beat, w[1].start_beat);
        assert_eq!((w[1].start_beat - a.downbeat_phase) % 4, 0, "a section start off the bar line");
    }
    // both drops start exactly on their bar, and what is before each is a build that ends there
    for drop_beat in [128usize, 256] {
        let t = off + drop_beat as f64 * period;
        let i = a.sections.iter().position(|s| (s.start - t).abs() < 0.02).unwrap_or_else(|| panic!("no section starts at the drop (beat {drop_beat}): {:#?}", a.sections));
        assert!(matches!(a.sections[i].kind, SectionKind::Drop | SectionKind::Chorus), "{:?}", a.sections[i]);
        assert_eq!(a.sections[i - 1].kind, SectionKind::Build, "{:#?}", a.sections);
        assert_eq!(a.sections[i - 1].end, a.sections[i].start);
    }
    // the one-bar stop before the first drop is its own short build
    let stop = a.sections.iter().zip(&rep.sections).find(|(s, _)| (s.start - (off + 124.0 * period)).abs() < 0.02).expect("a section starts on the stop");
    assert_eq!(stop.0.bars, 1, "{:?}", stop.0);
    assert_eq!(stop.1.function, Function::Build);
    // nothing lit as a build runs into a drop: no build section contains a drop's first bar
    for s in a.sections.iter().filter(|s| s.kind == SectionKind::Build) {
        for drop_beat in [128usize, 256] {
            let t = off + drop_beat as f64 * period + 0.05;
            assert!(!(s.start <= t && t < s.end), "build {s:?} runs into the drop at beat {drop_beat}");
        }
    }
}

#[test]
fn every_boundary_has_a_confidence_and_a_why() {
    let (pcm, bpm, off) = track();
    let a = dsp4(&pcm, bpm, off);
    assert_eq!(a.boundaries.len(), a.sections.len() - 1);
    for (b, s) in a.boundaries.iter().zip(a.sections.iter().skip(1)) {
        assert_eq!(b.time, s.start);
        assert!((0.0..=1.0).contains(&b.confidence));
        assert!(!b.why.is_empty());
    }
    // the drop's boundary is a sure one and says what happens
    let period = 60.0 / bpm;
    let d = a.boundaries.iter().find(|b| (b.time - (off + 128.0 * period)).abs() < 0.02).unwrap();
    assert!(d.confidence >= 0.6, "{d:?}");
    assert!(d.why.contains("bass") || d.why.contains("energy"), "{}", d.why);
    let rep = a.segmenter.as_ref().unwrap();
    for i in &rep.sections {
        assert!((0.0..=1.0).contains(&i.confidence));
        assert!(!i.checks.is_empty());
    }
    assert!((0.0..=1.0).contains(&rep.self_check));
    // the report survives the JSON round trip the show and the analysis cache use
    let back: Report = serde_json::from_str(&serde_json::to_string(rep).unwrap()).unwrap();
    assert_eq!(&back, rep);
    // the segmenter itself is a few ms (the STFT and the vocal detector are separate)
    assert!(rep.elapsed_ms < 300.0, "{} ms", rep.elapsed_ms);
}

#[test]
fn a_short_track_does_not_panic() {
    use SynthPart::*;
    for beats in [4usize, 12, 28, 36] {
        let (pcm, bpm, off) = synth_arrangement(SR, &[(Groove, beats)]);
        let a = dsp4(&pcm, bpm, off);
        assert!(!a.sections.is_empty() || a.beats.len() < 4);
    }
}
