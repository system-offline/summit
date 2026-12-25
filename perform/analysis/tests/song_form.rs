//! Song form on a real track: Paramore, "Miracle" (the user's report: the lights "missed the drops").
//! Truth from the stems (perform/SECTIONS_EVAL.md, "song form"): the choruses start at 41.61 s, 84.31 s and
//! 160.87 s, each on beat 1 of a bar of the grid whose downbeat is at 378.75 ms. Skipped when the file is not
//! on this machine, and unless SUMMIT_TEST_LIBRARY=1 (the release train): opening the music library can put up a macOS
//! permission popup that holds the test. The file is only decoded.

use std::path::Path;

use summit_analysis::decode::decode_file;
use summit_analysis::sections::{analyse_with, SectionKind};
use summit_analysis::segment::{Algo, Form, Options};

const MIRACLE: &str = "/Users/wlauer/Music/Music/Media.localized/Music/Paramore/Riot!/07 Miracle.m4a";
const CHORUSES: [f64; 3] = [41.61, 84.31, 160.87];

#[test]
fn miracle_choruses_are_peaks_on_their_first_beat() {
    if std::env::var("SUMMIT_TEST_LIBRARY").as_deref() != Ok("1") {
        eprintln!("skipped: SUMMIT_TEST_LIBRARY=1 runs it on the real song");
        return;
    }
    if !Path::new(MIRACLE).exists() {
        eprintln!("skipped: {MIRACLE} is not here");
        return;
    }
    let pcm = decode_file(Path::new(MIRACLE), None).expect("decode");
    // the lighting job's call: the tempo and any beat (the active grid's first beat is at 0 ms, a beat before
    // the bar line), no model, the analysis' own bar line
    let a = analyse_with(&pcm.samples, pcm.channels as usize, pcm.sample_rate, 163.0, 0.0, false, &Options { algo: Some(Algo::Analysis), ..Default::default() });
    let beat = 60.0 / a.bpm;
    assert_eq!(a.fused.as_ref().map(|r| r.form), Some(Form::Song));
    // the bar line is on the kick: a bar starts within a tenth of a beat of 378.75 ms + k bars
    let off = (a.bars[4] - 0.37875).rem_euclid(4.0 * beat);
    assert!(off < 0.1 * beat || off > 3.9 * beat, "bar line {off:.3} s off: {:?}", &a.bars[..5]);
    let peak = |k: SectionKind| matches!(k, SectionKind::Chorus | SectionKind::Drop);
    let list: Vec<(f64, SectionKind)> = a.sections.iter().map(|s| ((s.start * 100.0).round() / 100.0, s.kind)).collect();
    for t in CHORUSES {
        // a peak starts on the chorus' first beat, out of a section that is not a peak
        let i = a.sections.iter().position(|s| peak(s.kind) && (s.start - t).abs() < 0.5 * beat).unwrap_or_else(|| panic!("no peak starts at {t} s: {list:?}"));
        assert!(i > 0 && !peak(a.sections[i - 1].kind), "the chorus at {t} s has nothing to lift from: {list:?}");
    }
    // the verses stay under the choruses, and the tag after the last chorus is still lit as a peak
    for t in [25.0, 70.0, 150.0] {
        assert!(!peak(a.section_at(t).expect("section").kind), "{t} s is a verse: {list:?}");
    }
    for t in [50.0, 95.0, 170.0, 190.0] {
        assert!(peak(a.section_at(t).expect("section").kind), "{t} s is at chorus level: {list:?}");
    }
}
