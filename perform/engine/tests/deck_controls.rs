//! What a press does to a deck: CUE, loops, hot cues in time, SYNC and MASTER, a new track on its way.
mod common;
use std::sync::Arc;

use common::*;
use perform_engine::command::HotcueAction;
use perform_engine::core::{Core, CoreHandle, Msg};
use perform_engine::grid::{GridSet, GridSpec, GridsSpec};
use perform_engine::Command::{self, *};
use perform_engine::Track;

fn go(c: &mut Core, h: &mut CoreHandle, s: f64, cmds: &[Command]) {
    for x in cmds {
        h.command(x.clone()).unwrap();
    }
    render(c, secs(s));
}
fn grid(bpm: f64) -> Arc<GridSet> {
    let s = GridSpec { bpm, first_beat: 0.0, beats_per_bar: 4, markers: vec![], confidence: Some(1.0), source: Some("user".into()) };
    Arc::new(GridSet::from_spec(&GridsSpec { static_: Some(s), dynamic: None, mode: None }, SR))
}
/// Deck 0 plays a track of `a` BPM; deck 1 stands with one of `b`. `phase`: SYNC locks the beat too.
fn two(a: f64, b: Option<f64>, phase: bool) -> (Core, CoreHandle) {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    h.command(SyncPhase { on: phase }).unwrap();
    load(&mut h, 0, clicks(a, 0.0, 120.0), Some(a));
    load(&mut h, 1, clicks(b.unwrap_or(120.0), 0.0, 120.0), b);
    go(&mut c, &mut h, 0.1, &[]);
    go(&mut c, &mut h, 1.0, &[Play { deck: 0 }]);
    (c, h)
}
fn one(len: f64, quantize: bool) -> (Core, CoreHandle) {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, clicks(120.0, 0.0, len), Some(120.0));
    go(&mut c, &mut h, 0.05, &[Quantize { deck: 0, on: quantize }]);
    (c, h)
}
const CUE: [Command; 2] = [Cue { deck: 0, down: true }, Cue { deck: 0, down: false }];
fn hot(action: HotcueAction, at: Option<f64>) -> Command {
    Hotcue { deck: 0, index: 0, action, seconds: at }
}

#[test]
fn cue_after_the_track_has_run_out_goes_back_to_the_cue() {
    let (mut c, mut h) = one(2.0, false);
    go(&mut c, &mut h, 0.05, &[Seek { deck: 0, seconds: 0.5 }]);
    go(&mut c, &mut h, 0.05, &CUE);
    go(&mut c, &mut h, 4.0, &[Play { deck: 0 }]);
    go(&mut c, &mut h, 0.05, &CUE);
    let s = snap(&mut h).decks[0];
    assert!((s.cue_point - 0.5).abs() < 0.01 && (s.position - 0.5).abs() < 0.01, "cue {:.3}, at {:.3}", s.cue_point, s.position);
    go(&mut c, &mut h, 0.3, &[Play { deck: 0 }]);
    assert!(snap(&mut h).decks[0].playing);
    // A cue point saved at the very end (from before) is no place to play from: the start.
    go(&mut c, &mut h, 0.1, &[Pause { deck: 0 }, SetCue { deck: 0, seconds: 2.0 }]);
    assert_eq!(snap(&mut h).decks[0].cue_point, 0.0);
}

#[test]
fn a_saved_cue_comes_back_exactly() {
    let (mut c, mut h) = one(60.0, true);
    go(&mut c, &mut h, 0.05, &[SetCue { deck: 0, seconds: 10.13 }]);
    let s = snap(&mut h).decks[0];
    assert!((s.cue_point - 10.13).abs() < 1e-6 && (s.position - 10.13).abs() < 1e-3, "{} {}", s.cue_point, s.position);
}

#[test]
fn cue_is_set_on_the_beat_with_quantize() {
    for (on, want) in [(true, 10.0), (false, 10.13)] {
        let (mut c, mut h) = one(60.0, on);
        go(&mut c, &mut h, 0.05, &[Seek { deck: 0, seconds: 10.13 }]);
        go(&mut c, &mut h, 0.05, &CUE);
        let s = snap(&mut h).decks[0];
        assert!((s.cue_point - want).abs() < 1e-3 && (s.position - want).abs() < 1e-3, "quantize {on}: cue {:.3}, deck {:.3}", s.cue_point, s.position);
    }
}

#[test]
fn a_loop_starts_where_it_is_pressed_without_quantize() {
    for (on, want) in [(true, 10.0), (false, 10.13)] {
        let (mut c, mut h) = one(60.0, on);
        go(&mut c, &mut h, 0.05, &[Seek { deck: 0, seconds: 10.13 }]);
        go(&mut c, &mut h, 0.05, &[Loop { deck: 0, beats: 4.0 }]);
        let s = snap(&mut h).decks[0];
        assert!((s.loop_start - want).abs() < 1e-3 && (s.loop_end - want - 2.0).abs() < 1e-3, "quantize {on}: {:.3}..{:.3}", s.loop_start, s.loop_end);
    }
}

#[test]
fn a_hot_cue_with_quantize_keeps_the_beat_and_does_not_wait() {
    for (pressed, off) in [(4.17, 0.17), (4.38, -0.12)] {
        for on in [true, false] {
            let (mut c, mut h) = one(60.0, on);
            go(&mut c, &mut h, 0.05, &[Keylock { deck: 0, on: false }, hot(HotcueAction::Set, Some(20.0)), Seek { deck: 0, seconds: pressed - 0.5 }]);
            go(&mut c, &mut h, 0.5, &[VinylTimes { deck: 0, touch: 0.0, release: 0.0, brake: 0.0, start: 0.0 }, Play { deck: 0 }]);
            go(&mut c, &mut h, 0.05, &[hot(HotcueAction::Trigger, None)]);
            let p = snap(&mut h).decks[0].position;
            let want = if on { 20.05 + off } else { 20.05 };
            assert!((p - want).abs() < 0.012, "quantize {on}, pressed at {pressed}: {p:.3}, expected {want:.3}");
        }
    }
    // From a standstill: the cue itself.
    let (mut c, mut h) = one(60.0, true);
    go(&mut c, &mut h, 0.05, &[hot(HotcueAction::Set, Some(20.13)), VinylTimes { deck: 0, touch: 0.0, release: 0.0, brake: 0.0, start: 0.0 }, Seek { deck: 0, seconds: 4.2 }]);
    go(&mut c, &mut h, 0.1, &[hot(HotcueAction::Trigger, None)]);
    let p = snap(&mut h).decks[0].position;
    assert!((p - 20.23).abs() < 0.012, "{p:.3}");
}

#[test]
fn a_loop_cut_short_by_the_end_of_the_track_is_known_by_its_pad() {
    let (mut c, mut h) = one(60.0, true);
    go(&mut c, &mut h, 0.1, &[Seek { deck: 0, seconds: 55.0 }, Play { deck: 0 }]);
    go(&mut c, &mut h, 0.1, &[Loop { deck: 0, beats: 32.0 }]);
    let s = snap(&mut h).decks[0];
    assert!(s.loop_beats == 8.0 && s.loop_is(32.0) && s.loop_is(8.0) && !s.loop_is(16.0), "{} of {}", s.loop_beats, s.loop_asked);
    go(&mut c, &mut h, 0.1, &[Loop { deck: 0, beats: 4.0 }]);
    let s = snap(&mut h).decks[0];
    assert!(s.loop_is(4.0) && !s.loop_is(32.0));
}

#[test]
fn a_loop_in_left_behind_is_forgotten_with_the_next_loop() {
    let (mut c, mut h) = one(120.0, false);
    go(&mut c, &mut h, 10.0, &[Play { deck: 0 }]);
    go(&mut c, &mut h, 5.0, &[LoopIn { deck: 0 }]);
    go(&mut c, &mut h, 1.0, &[Loop { deck: 0, beats: 4.0 }]);
    go(&mut c, &mut h, 5.0, &[Loop { deck: 0, beats: 0.0 }]);
    let a = snap(&mut h).decks[0].position;
    go(&mut c, &mut h, 0.1, &[LoopOut { deck: 0 }]);
    let s = snap(&mut h).decks[0];
    assert!(s.loop_start.is_nan() && (s.position - a - 0.1).abs() < 0.02, "{a:.2} to {:.2}", s.position);
}

#[test]
fn the_tempo_range_leaves_a_synced_deck_alone() {
    let (mut c, mut h) = two(123.6, Some(120.0), false);
    go(&mut c, &mut h, 0.5, &[SyncMode { deck: 1, on: true }, Play { deck: 1 }]);
    go(&mut c, &mut h, 0.5, &[PitchRange { deck: 1, percent: 16.0 }]);
    let s = snap(&mut h).decks[1];
    assert!((s.rate - 1.03).abs() < 1e-3 && s.synced && s.pitch_range == 16.0, "rate {}, synced {}", s.rate, s.synced);
}

#[test]
fn a_new_grid_at_twice_or_half_the_tempo_keeps_the_speed() {
    for phase in [false, true] {
        for (mine, theirs) in [(174.0, 174.0), (43.5, 174.0), (87.0, 87.0), (87.0, 174.0)] {
            let (mut c, mut h) = two(174.0, Some(87.0), phase);
            go(&mut c, &mut h, 0.5, &[SyncMode { deck: 1, on: true }, Play { deck: 1 }]);
            let a = snap(&mut h);
            h.send(Msg::Grids { deck: 1, gen: a.decks[1].gen, grids: grid(mine) }).unwrap();
            h.send(Msg::Grids { deck: 0, gen: a.decks[0].gen, grids: grid(theirs) }).unwrap();
            go(&mut c, &mut h, 1.0, &[]);
            let b = snap(&mut h).decks[1];
            assert!((a.decks[1].rate - b.rate).abs() < 0.012 && b.synced, "{mine} on {theirs}, phase {phase}: {:.3} to {:.3}", a.decks[1].rate, b.rate);
        }
    }
}

#[test]
fn a_deck_without_a_grid_keeps_its_tempo_fader_and_its_sync() {
    let (mut c, mut h) = two(120.0, None, false);
    go(&mut c, &mut h, 0.1, &[SyncMode { deck: 1, on: true }]);
    go(&mut c, &mut h, 0.1, &[Pitch { deck: 1, value: 0.5 }]);
    let s = snap(&mut h).decks[1];
    assert!((s.rate - 1.0 - 0.5 * s.pitch_range / 100.0).abs() < 1e-6 && s.synced, "rate {}, synced {}", s.rate, s.synced);
}

#[test]
fn master_on_a_stopped_deck_leaves_the_playing_one_alone() {
    let (mut c, mut h) = two(120.0, Some(126.0), false);
    go(&mut c, &mut h, 0.3, &[SyncMode { deck: 0, on: true }, Master { deck: 1 }]);
    let s = snap(&mut h);
    assert!(s.master == 0 && (s.decks[0].rate - 1.0).abs() < 1e-6, "master {}, rate {}", s.master, s.decks[0].rate);
    // Nothing plays: it is the DJ's choice.
    go(&mut c, &mut h, 1.0, &[Pause { deck: 0 }]);
    go(&mut c, &mut h, 0.1, &[Master { deck: 1 }]);
    assert_eq!(snap(&mut h).master, 1);
}

#[test]
fn an_instant_double_lands_on_a_deck_held_by_hand() {
    for hold in [JogTouch { deck: 1, down: true }, Cue { deck: 1, down: true }] {
        let (mut c, mut h) = two(120.0, Some(124.0), false);
        let src = Arc::new(Track::from_samples(clicks(120.0, 0.0, 30.0), SR, Some(120.0)));
        h.send(Msg::Load { deck: 0, track: src.clone(), gen: 7 }).unwrap();
        go(&mut c, &mut h, 0.2, &[]);
        go(&mut c, &mut h, 2.0, &[Play { deck: 0 }, hold]);
        h.send(Msg::Double { deck: 1, from: 0, track: src, gen: 9 }).unwrap();
        go(&mut c, &mut h, 0.2, &[]);
        let s = snap(&mut h);
        assert!(s.decks[1].gen == 9 && s.decks[1].playing, "gen {}, playing {}", s.decks[1].gen, s.decks[1].playing);
        assert!((s.decks[1].position - s.decks[0].position).abs() < 1e-3, "{} beside {}", s.decks[1].position, s.decks[0].position);
    }
}

#[test]
fn the_old_track_does_not_start_while_the_next_is_on_its_way() {
    let presses: [&[Command]; 5] = [&[Play { deck: 0 }], &[TogglePlay { deck: 0 }], &[Cue { deck: 0, down: true }], &[hot(HotcueAction::Trigger, None)], &[JogTouch { deck: 0, down: true }]];
    for p in presses {
        let (mut c, mut h) = one(60.0, false);
        go(&mut c, &mut h, 0.1, &[hot(HotcueAction::Set, Some(3.0))]);
        h.send(Msg::Loading { deck: 0 }).unwrap();
        go(&mut c, &mut h, 0.2, p);
        let s = snap(&mut h).decks[0];
        assert!(!s.playing && !s.running && s.position == 0.0, "{p:?} started the old track");
        load(&mut h, 0, clicks(100.0, 0.0, 30.0), Some(100.0));
        go(&mut c, &mut h, 0.2, &[]);
        assert!(!snap(&mut h).decks[0].playing, "{p:?} was kept for the new track");
        go(&mut c, &mut h, 0.2, &[Play { deck: 0 }]);
        assert!(snap(&mut h).decks[0].playing);
    }
}

#[test]
fn a_track_that_plays_goes_on_until_the_next_is_there() {
    let (mut c, mut h) = one(60.0, false);
    go(&mut c, &mut h, 0.5, &[Play { deck: 0 }]);
    h.send(Msg::Loading { deck: 0 }).unwrap();
    go(&mut c, &mut h, 0.5, &[]);
    assert!(snap(&mut h).decks[0].playing);
    // The next one can't be read: this one plays on; once stopped, the deck is empty.
    h.send(Msg::LoadFailed { deck: 0 }).unwrap();
    go(&mut c, &mut h, 0.5, &[]);
    assert!(snap(&mut h).decks[0].playing);
    go(&mut c, &mut h, 2.0, &[Pause { deck: 0 }]);
    assert!(!snap(&mut h).decks[0].loaded);
}

#[test]
fn a_file_that_cannot_be_read_leaves_the_deck_empty() {
    let (mut c, mut h) = one(60.0, false);
    h.send(Msg::Loading { deck: 0 }).unwrap();
    h.send(Msg::LoadFailed { deck: 0 }).unwrap();
    go(&mut c, &mut h, 0.1, &[]);
    assert!(!snap(&mut h).decks[0].loaded);
    go(&mut c, &mut h, 0.1, &[Play { deck: 0 }]);
    assert!(!snap(&mut h).decks[0].playing);
    load(&mut h, 0, clicks(100.0, 0.0, 30.0), Some(100.0));
    go(&mut c, &mut h, 0.2, &[Play { deck: 0 }]);
    assert!(snap(&mut h).decks[0].playing);
}
