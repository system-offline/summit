//! [dropsync] The light drop lands on the audio drop whatever grid the deck plays: grids whose
//! bar line differs by a beat or a bar from the one the show was made on, a dynamic grid, drop
//! anchors at generation, and the sync check on the numbers of the track that started this
//! (Tunes Since '89, track 2035: show drop 4 beats after the music's).
use std::sync::Arc;

use perform_lighting::dropsync::{self, CueRef, DropAnchor, GridRef, SyncRef};
use perform_lighting::render::DeckShow;
use perform_lighting::show::*;
use perform_lighting::system::FPS;
use perform_lighting::{DeckInput, MixInput, Renderer, Settings};

#[path = "show_model.rs"]
#[allow(dead_code)]
mod common;
use common::{cue, test_venue};

const BPM: f64 = 128.0;
const MPB: f64 = 60000.0 / BPM;
/// The show's own grid: beat 0 at 250 ms.
const OFF: f64 = 250.0;
const DROP_BEAT: f64 = 64.0;
/// One render frame, ms.
const FRAME: f64 = 1000.0 / FPS;

/// Dark intro (16 bars), then a white drop: the first lit frame is the drop cue.
fn drop_show() -> Show {
    let mut s = Show::new(ShowMeta { track_id: "drop".into(), bpm: BPM, beat_offset_ms: OFF, duration_ms: 120_000.0, generator: "t".into(), ..Default::default() });
    s.timebase = Timebase::Beats;
    s.sections.push(Section { start: 0.0, end: DROP_BEAT, kind: SectionKind::Intro, label: "Intro 1".into(), energy: 0.2, why: String::new() });
    s.sections.push(Section { start: DROP_BEAT, end: 192.0, kind: SectionKind::Drop, label: "Drop 1".into(), energy: 1.0, why: String::new() });
    s.tracks.push(GroupTrack { group: "all".into(), cues: vec![cue(DROP_BEAT, 192.0, Color::WHITE)] });
    s
}

/// Audio time (ms) of the first frame the lights are on, stepping the renderer at its frame rate
/// from `from_ms` exactly as the live path does (deck position → `Renderer::render`).
fn first_lit(show: Show, grid: Option<Vec<f64>>, from_ms: f64, to_ms: f64) -> f64 {
    let mut r = Renderer::new(test_venue(2));
    r.decks[0] = Some(DeckShow { show: Arc::new(r.prepare(show)), gen: Some(1) });
    if let Some(g) = grid {
        r.warps[0].set_grid(Some((1, Arc::new(g))));
    }
    let s = Settings { autoloop: None, ..Default::default() };
    let mut t = from_ms;
    while t < to_ms {
        let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: t / 1000.0, rate: 1.0, volume: 1.0, bpm: BPM, beat_offset: 0.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
        let inp = MixInput { decks: perform_lighting::render::pad2([d, DeckInput::default()]), crossfader: 0.0, published_at: 0.0 };
        r.render(&inp, 0.0, &s);
        if r.looks[0].intensity > 0.5 {
            return t;
        }
        t += FRAME;
    }
    f64::NAN
}

fn constant_grid(first_ms: f64, bpm: f64, n: usize) -> Vec<f64> {
    (0..n).map(|k| first_ms + k as f64 * 60000.0 / bpm).collect()
}

/// The frame-stepped scan starts on a frame boundary before the drop, so "within one frame"
/// means the first lit frame is the one that contains the drop.
fn assert_on_drop(lit: f64, drop_ms: f64, what: &str) {
    assert!(lit.is_finite(), "{what}: the drop never lit");
    assert!(lit >= drop_ms - 1e-6 && lit - drop_ms <= FRAME, "{what}: lights on at {lit:.1} ms, audio drop at {drop_ms:.1} ms (frame {FRAME:.1} ms)");
}

#[test]
fn without_a_grid_the_show_plays_on_its_own_clock() {
    let drop_ms = OFF + DROP_BEAT * MPB;
    assert_on_drop(first_lit(drop_show(), None, drop_ms - 40.0 * FRAME, drop_ms + 2000.0), drop_ms, "no grid");
}

/// The deck's grid has the same beats but calls another beat "1" (one beat later / one bar later /
/// two beats earlier than the show's beat 0). The old link moved the show's beat 0 onto the grid's
/// nearest downbeat, i.e. shifted the whole show (and its drop) by up to two beats. Now the drop
/// stays on its audio time.
#[test]
fn grid_with_another_bar_line_keeps_the_drop_on_the_audio() {
    let drop_ms = OFF + DROP_BEAT * MPB;
    for (what, first_downbeat_beats) in [("1 beat late", 1.0), ("1 bar late", 4.0), ("2 beats early", -2.0), ("3 beats late", 3.0)] {
        // every beat of the deck grid from before 0 (the engine hands all beats; which one is a
        // downbeat does not enter)
        let first = OFF + first_downbeat_beats * MPB;
        let grid: Vec<f64> = constant_grid(first - 8.0 * MPB, BPM, 300).into_iter().filter(|t| *t >= 0.0).collect();
        let lit = first_lit(drop_show(), Some(grid), drop_ms - 40.0 * FRAME, drop_ms + 4000.0);
        assert_on_drop(lit, drop_ms, what);
        // what re-timing beat 0 onto that downbeat did: the drop moved by the downbeat's distance
        let old = first + DROP_BEAT * MPB;
        assert!((old - drop_ms).abs() >= MPB - 1e-6, "{what}: the old link was off by {:.0} ms", old - drop_ms);
    }
}

/// The grid is the user's and sits 30 ms later than the show's analysis put the beats (and its
/// bar line is a beat off): the drop follows the user's beat (30 ms, never a whole beat).
#[test]
fn a_better_grid_pulls_the_drop_to_its_nearest_beat_only() {
    let first = OFF + 30.0 + MPB; // downbeat one beat later, beats 30 ms later
    let grid = constant_grid(first - MPB, BPM, 300);
    let drop_ms = OFF + 30.0 + DROP_BEAT * MPB; // the audio drop on the user's grid
    let lit = first_lit(drop_show(), Some(grid.clone()), drop_ms - 40.0 * FRAME, drop_ms + 4000.0);
    assert_on_drop(lit, drop_ms, "user grid +30 ms");
    let w = dropsync::build_warp(&drop_show(), &grid).expect("warp");
    assert!((w.max_shift_ms() - 30.0).abs() < 1e-6, "{}", w.max_shift_ms());
    // beats ride the grid: at every grid beat the show is on a whole beat
    let show = drop_show();
    for (k, g) in grid.iter().enumerate().skip(1).take(200) {
        let b = show.from_ms(w.map(*g));
        assert!((b - b.round()).abs() < 1e-6, "grid beat {k} → show beat {b}");
    }
}

/// A dynamic grid: the real tempo wanders ±1.2 % around the constant 128 the show was made on
/// (what the section analysis does: one constant lattice over the audio). On the show's own clock
/// the drop is tens of ms off the real beat; on the deck's dynamic grid it is on it.
#[test]
fn dynamic_grid_carries_the_beats_and_the_drop() {
    let mut grid = Vec::new();
    let mut t = OFF;
    for k in 0..300 {
        grid.push(t);
        t += MPB * (1.0 + 0.012 * (k as f64 / 80.0 * std::f64::consts::TAU).sin());
    }
    let drop_ms = grid[DROP_BEAT as usize]; // the audio drop: the real 65th beat
    let own = OFF + DROP_BEAT * MPB;
    assert!((drop_ms - own).abs() > 2.0 * FRAME && (drop_ms - own).abs() < 0.5 * MPB, "test premise: {:.1} ms apart", drop_ms - own);
    // before: the show's own clock misses the real beat by more than a frame
    let before = first_lit(drop_show(), None, drop_ms - 40.0 * FRAME, drop_ms + 4000.0);
    assert!((before - drop_ms).abs() > FRAME, "{before} vs {drop_ms}");
    // after
    let lit = first_lit(drop_show(), Some(grid.clone()), drop_ms - 40.0 * FRAME, drop_ms + 4000.0);
    assert_on_drop(lit, drop_ms, "dynamic grid");
    // every real beat is a whole show beat, all the way through
    let show = drop_show();
    let w = dropsync::build_warp(&show, &grid).unwrap();
    for (k, g) in grid.iter().enumerate().take(190) {
        let b = show.from_ms(w.map(*g));
        assert!((b - k as f64).abs() < 1e-6, "real beat {k} → show beat {b}");
    }
    // and the same dynamic grid with its bar line a beat / a bar off
    for shift in [1usize, 4] {
        let g: Vec<f64> = grid[shift..].to_vec(); // the first `shift` beats are not in the grid
        let lit = first_lit(drop_show(), Some(g), drop_ms - 40.0 * FRAME, drop_ms + 4000.0);
        assert_on_drop(lit, drop_ms, "dynamic grid, bar line moved");
    }
}

/// A grid at another tempo altogether (half time) cannot drag the show: section starts keep their
/// audio time and the spans run evenly.
#[test]
fn a_wrong_tempo_grid_cannot_move_the_drop() {
    let drop_ms = OFF + DROP_BEAT * MPB;
    let grid = constant_grid(OFF, BPM / 2.0, 200);
    let lit = first_lit(drop_show(), Some(grid), drop_ms - 40.0 * FRAME, drop_ms + 4000.0);
    assert_on_drop(lit, drop_ms, "half-time grid");
    // a grid half a beat away from the show's beats is ambiguous: nothing is pulled a whole beat
    let grid = constant_grid(OFF + 0.5 * MPB, BPM, 300);
    let lit = first_lit(drop_show(), Some(grid), drop_ms - 0.6 * MPB, drop_ms + 4000.0);
    assert!((lit - drop_ms).abs() <= 0.5 * MPB + FRAME, "{lit} vs {drop_ms}");
}

#[test]
fn warp_is_monotone_and_invertible() {
    let grid = constant_grid(OFF + 20.0, BPM * 1.001, 300);
    let w = dropsync::build_warp(&drop_show(), &grid).unwrap();
    let mut last = f64::NEG_INFINITY;
    let mut t = -500.0;
    while t < 150_000.0 {
        let s = w.map(t);
        assert!(s > last, "not increasing at {t}");
        assert!((w.audio_ms(s) - t).abs() < 1e-6);
        last = s;
        t += 37.0;
    }
    // ms-timebase shows, autoloops and shows already on the grid have no warp
    let mut ms = drop_show();
    ms.timebase = Timebase::Ms;
    assert!(dropsync::build_warp(&ms, &grid).is_none());
    assert!(dropsync::build_warp(&drop_show(), &constant_grid(OFF, BPM, 300)).is_none());
}

/// Generation: the analysis found the drop a bar late; the anchor (the analysis layer's drop, in
/// audio ms) puts the drop section, and so the show's drop, on it.
#[test]
fn anchors_move_the_generated_drop_onto_the_audio_drop() {
    let sr = 22050;
    let (pcm, bpm, off) = summit_analysis::sections::synth_track(sr);
    let mut a = perform_lighting::analysis::analyse_pcm(&pcm, sr, bpm, off);
    a.track_id = "anchor".into();
    let period = 60.0 / bpm;
    let di = a.sections.iter().position(|s| s.kind == SectionKind::Drop).expect("a drop");
    let true_drop = a.sections[di].start;
    // the fault this guards against: the section list has the drop one bar late
    let late = a.sections[di].start_beat + 4;
    a.sections[di].start_beat = late;
    a.sections[di].start = a.beats[late];
    a.sections[di - 1].end_beat = late;
    a.sections[di - 1].end = a.beats[late];
    let plain = perform_lighting::generate::generate(&a, "club");
    let drop_of = |s: &Show| s.sections.iter().find(|x| x.kind == SectionKind::Drop).map(|x| s.to_ms(x.start)).unwrap();
    assert!((drop_of(&plain) - (true_drop * 1000.0 + 4000.0 * period)).abs() < 1.0, "premise: a bar late");

    let applied = dropsync::apply_anchors(&mut a, &[DropAnchor { ms: true_drop * 1000.0 + 6.0, from: "cue".into() }]);
    assert_eq!(applied.len(), 1);
    assert!(applied[0].used && applied[0].moved_beats == -4.0, "{applied:?}");
    for w in a.sections.windows(2) {
        assert_eq!(w[0].end_beat, w[1].start_beat, "sections stay contiguous");
        assert!(w[0].end_beat > w[0].start_beat);
    }
    let show = perform_lighting::generate::generate(&a, "club");
    assert!((drop_of(&show) - true_drop * 1000.0).abs() < 1.0, "show drop {} vs audio drop {}", drop_of(&show), true_drop * 1000.0);
    // sections of the show stay contiguous too, and something is lit right at the drop
    for w in show.sections.windows(2) {
        assert!((w[0].end - w[1].start).abs() < 1e-6);
    }
    let lit = first_lit(show, None, true_drop * 1000.0, true_drop * 1000.0 + 4.0 * FRAME);
    assert!(lit.is_finite(), "dark at the drop");

    // an anchor with no drop near it, and one already in place, change nothing
    let before = a.sections.clone();
    let r = dropsync::apply_anchors(&mut a, &[DropAnchor { ms: 1000.0, from: "analysis".into() }, DropAnchor { ms: true_drop * 1000.0, from: "analysis".into() }]);
    assert!(!r[0].used && r[1].used && r[1].moved_beats == 0.0, "{r:?}");
    assert_eq!(a.sections, before);
}

/// The sync check on the real numbers of track 2035 (Tunes Since '89): the show's first and third
/// drops are 4 beats after the drop cues (hot cue D = Drop 1), the second is on.
#[test]
fn sync_check_reports_the_four_beat_offset() {
    let mut s = Show::new(ShowMeta { track_id: "5753f02fe7cb4b52".into(), bpm: 133.0, beat_offset_ms: 14.0, duration_ms: 332_044.0, generator: "summit-autoscript".into(), ..Default::default() });
    s.timebase = Timebase::Beats;
    for (a, b, k, l) in [(0.0, 100.0, SectionKind::Intro, "Intro 1"), (100.0, 164.0, SectionKind::Drop, "Drop 1"), (164.0, 256.0, SectionKind::Build, "Build 1"), (256.0, 324.0, SectionKind::Drop, "Drop 2"), (324.0, 516.0, SectionKind::Verse, "Verse 2"), (516.0, 692.0, SectionKind::Drop, "Drop 3")] {
        s.sections.push(Section { start: a, end: b, kind: k, label: l.into(), energy: 0.5, why: String::new() });
    }
    let grid = GridRef { source: "imported".into(), bpm: 133.0, first_beat_ms: 0.0, dynamic: false, hash: GridRef::hash_of("imported", 133.0, 0.0, &[]), unsure: false };
    let cue = |ms: f64, name: &str, slot: Option<u8>| CueRef { ms, name: name.into(), slot, source: "analyzed".into() };
    let r = SyncRef {
        grid: Some(grid),
        analysis_drops: vec![45125.796, 115501.736, 232794.969],
        cues: vec![cue(43325.285, "Drop 1", Some(3)), cue(115505.736, "Drop", None), cue(230994.458, "Drop 2", Some(6))],
    };
    let rep = dropsync::check(&s, &r);
    assert_eq!(rep.status, "cue_off", "{rep:?}");
    assert!((rep.worst_beats - 4.0).abs() < 0.01 && (rep.worst_ms - 1801.5).abs() < 2.0, "{} beats {} ms", rep.worst_beats, rep.worst_ms);
    assert_eq!(rep.drops.len(), 3);
    assert_eq!(rep.drops[0].cue_slot, Some(3));
    assert!(rep.drops[1].cue_off_beats.unwrap().abs() < 0.05);
    assert!(rep.drops.iter().all(|d| d.analysis_off_beats.unwrap().abs() < 0.05));
    let g = rep.grid.as_ref().unwrap();
    assert!(g.bar_beats == 0 && g.phase_beats.abs() < 0.05 && g.drift_beats < 0.01 && g.changed.is_none());
    assert_eq!(rep.to_cues.iter().map(|a| a.ms).collect::<Vec<_>>(), vec![43325.285, 115505.736, 230994.458]);
    // once the stored analysis has the drop where the cue is, it is the analysis the show is off
    let fixed = SyncRef { analysis_drops: vec![43325.285, 115505.736, 230994.458], ..r.clone() };
    let rep = dropsync::check(&s, &fixed);
    assert_eq!(rep.status, "drop_off");
    assert!((rep.worst_beats - 4.0).abs() < 0.01);
    // a show realigned onto them is in sync
    s.sections[0].end = 96.0;
    s.sections[1].start = 96.0;
    s.sections[4].end = 512.0;
    s.sections[5].start = 512.0;
    // [buildfix] a show from before the settle pass says so once nothing else is off …
    assert_eq!(dropsync::check(&s, &fixed).status, "old");
    // … and a show generated now (it records the pass) is in sync
    s.sync = Some(dropsync::ShowSync { settle_version: perform_lighting::buildsync::SETTLE_VERSION, ..Default::default() });
    assert_eq!(dropsync::check(&s, &fixed).status, "ok");
    // … and, anchored on the cues, stays in sync while the stored analysis still has the late drops
    s.sync = Some(dropsync::ShowSync { grid: None, analysis_version: 2, anchors: vec![dropsync::AppliedAnchor { ms: 43325.285, from: "cue".into(), moved_beats: -4.0, used: true }], settle_version: 1, ..Default::default() }); // [buildfix]
    let rep = dropsync::check(&s, &r);
    assert_eq!(rep.status, "ok", "{rep:?}");
    assert!((rep.drops[0].analysis_off_beats.unwrap() + 4.0).abs() < 0.01, "the why still shows the analysis' disagreement");
}

/// Hints round-trip as the sidecar's JSON, and the show records them.
#[test]
fn hints_sidecar_and_show_record() {
    let h = dropsync::SyncHints { grid: Some(GridRef { source: "user".into(), bpm: 128.0, first_beat_ms: 250.0, dynamic: false, hash: "x".into(), unsure: false }), drops: vec![DropAnchor { ms: 1234.0, from: "user".into() }] };
    // (the file round trip runs in perform_ffi's dropsync test: this binary shares SUMMIT_LIGHTING_DIR)
    let text = serde_json::to_string(&h).unwrap();
    assert_eq!(serde_json::from_str::<dropsync::SyncHints>(&text).unwrap(), h);
    let mut s = drop_show();
    s.sync = Some(dropsync::ShowSync { grid: h.grid.clone(), analysis_version: 3, anchors: vec![], settle_version: 1, ..Default::default() }); // [buildfix]
    let back = Show::from_json(&s.to_json()).unwrap();
    assert_eq!(back.sync, s.sync);
    // shows saved before this field read as before
    let mut old = drop_show();
    old.sync = None;
    assert!(!old.to_json().contains("\"sync\""));
}

// [buildfix] A drop the generator settled on the audio is not reported off a stored section start
// (or an auto cue) that still has the place the audio overruled: Realign must not drag it back.
#[test]
fn a_settled_drop_is_not_off_the_stale_analysis() {
    use perform_lighting::buildsync::{Settled, SETTLE_VERSION};
    use perform_lighting::show::{Section, SectionKind, Show, ShowMeta, Timebase};
    // Don't You Want Me (PDM Extended), 121 BPM: the bass is back at 182 940 ms; the stored
    // (v2) drop section and the auto "Drop 2" cue are at 186 410.6 ms
    let mut s = Show::new(ShowMeta { track_id: "dywm".into(), bpm: 121.0, beat_offset_ms: 1947.47, beats_per_bar: 4, generator: "summit-autoscript".into(), duration_ms: 468_000.0, ..Default::default() });
    s.timebase = Timebase::Beats;
    let sec = |start: f64, end: f64, kind, label: &str| Section { start, end, kind, label: label.into(), energy: 0.9, why: String::new() };
    s.sections = vec![sec(0.0, 349.0, SectionKind::Verse, "Verse 1"), sec(349.0, 365.0, SectionKind::Build, "Build 1"), sec(365.0, 396.0, SectionKind::Drop, "Drop 1")];
    let drop_ms = s.to_ms(365.0);
    assert!((drop_ms - 182_939.0).abs() < 3.0, "{drop_ms}");
    let r = SyncRef { analysis_drops: vec![186_410.6], cues: vec![CueRef { ms: 186_410.6, name: "Drop 2".into(), slot: Some(6), source: "analyzed".into() }], ..Default::default() };
    // without the record: 7 beats before the analysis
    s.sync = Some(dropsync::ShowSync { settle_version: SETTLE_VERSION, ..Default::default() });
    let rep = dropsync::check(&s, &r);
    assert_eq!(rep.status, "drop_off");
    assert!((rep.worst_beats + 7.0).abs() < 0.05, "{}", rep.worst_beats);
    // with it: in sync
    s.sync = Some(dropsync::ShowSync { settle_version: SETTLE_VERSION, settled: vec![Settled { ms: drop_ms, from_ms: 186_410.6, moved_beats: -7.0, kind: "drop".into(), before: "build".into() }], ..Default::default() });
    assert_eq!(dropsync::check(&s, &r).status, "ok");
    // the user's own cue still counts
    let user = SyncRef { cues: vec![CueRef { ms: 186_410.6, name: String::new(), slot: Some(3), source: "user".into() }], ..Default::default() };
    assert_eq!(dropsync::check(&s, &user).status, "cue_off");
    // a saved show from before the pass: "old", and Realign needs no anchors
    s.sync = None;
    let rep = dropsync::check(&s, &SyncRef::default());
    assert!(rep.old_analysis && rep.status == "old", "{rep:?}");
}

/// [onebar] The show counts the beats of a grid with a confirmed beat 1 and the analysis' drops lie between them
/// (Party Rock Anthem: 1.5 beats): the show is right, and there is nothing to realign to. With an unsure grid, or
/// drops whole beats away, it is judged as always.
#[test]
fn a_show_on_the_better_grid_is_not_sent_to_the_analysis() {
    let mut s = Show::new(ShowMeta { track_id: "x".into(), bpm: 120.0, beat_offset_ms: 500.0, duration_ms: 240_000.0, generator: "summit-autoscript".into(), ..Default::default() });
    s.timebase = Timebase::Beats;
    s.sections.push(Section { start: 64.0, end: 128.0, kind: SectionKind::Drop, label: "Drop 1".into(), energy: 0.5, why: String::new() });
    s.sync = Some(dropsync::ShowSync { settle_version: perform_lighting::buildsync::SETTLE_VERSION, ..Default::default() });
    let at = |off_beats: f64, source: &str, unsure: bool| {
        let r = SyncRef {
            grid: Some(GridRef { source: source.into(), bpm: 120.0, first_beat_ms: 500.0, dynamic: false, hash: "g".into(), unsure }),
            analysis_drops: vec![32_500.0 - off_beats * 500.0],
            cues: vec![],
        };
        dropsync::check(&s, &r)
    };
    let r = at(1.5, "imported", false);
    assert_eq!((r.status.as_str(), r.grid.as_ref().unwrap().show_right, r.to_analysis.len()), ("ok", true, 0), "{r:?}");
    for (off, source, unsure) in [(1.5, "imported", true), (1.5, "analyzed", false), (2.0, "imported", false)] {
        let r = at(off, source, unsure);
        assert_eq!((r.status.as_str(), r.grid.as_ref().unwrap().show_right, r.to_analysis.len()), ("drop_off", false, 1), "{off} {source} {unsure}");
    }
}
