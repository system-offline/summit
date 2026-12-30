//! Slip, and every way it meets the other transport controls. The rule: what is done to a playing deck with slip on
//! (hand, reverse, a loop) leaves the song going on underneath; PAUSE stops normally and settles slip (XDJ-AZ rule);
//! a place the DJ asks for (CUE, a hot cue, search) moves the song itself; on a stopped deck nothing goes on, so what
//! is done there stays.
mod common;
use common::*;
use perform_engine::command::{HotcueAction, JogMode};
use perform_engine::core::{Core, CoreHandle};
use perform_engine::Command::{self, *};

fn one(at: f64) -> (Core, CoreHandle) {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, clicks(120.0, 0.0, 200.0), Some(120.0));
    go(&mut c, &mut h, 0.05, &[Quantize { deck: 0, on: false }, Keylock { deck: 0, on: false }, VinylTimes { deck: 0, touch: 0.0, release: 0.0, brake: 0.0, start: 0.0 }, Seek { deck: 0, seconds: at }]);
    (c, h)
}
fn go(c: &mut Core, h: &mut CoreHandle, s: f64, cmds: &[Command]) {
    for x in cmds {
        h.command(x.clone()).unwrap();
    }
    render(c, secs(s));
}
fn pos(h: &mut CoreHandle) -> f64 {
    snap(h).decks[0].position
}
#[track_caller]
fn near(a: f64, b: f64, what: &str) {
    assert!((a - b).abs() < 0.06, "{what}: at {a:.3}, expected {b:.3}");
}
const HAND: Command = JogTouch { deck: 0, down: true };
const OFF: Command = JogTouch { deck: 0, down: false };
const CUE: [Command; 2] = [Cue { deck: 0, down: true }, Cue { deck: 0, down: false }];
fn hot(action: HotcueAction, at: Option<f64>) -> Command {
    Hotcue { deck: 0, index: 0, action, seconds: at }
}
fn slip(on: bool) -> Command {
    Slip { deck: 0, on }
}

#[test]
fn a_hot_cue_after_a_slip_pause_plays_from_the_cue() {
    let (mut c, mut h) = one(2.0);
    go(&mut c, &mut h, 1.0, &[slip(true), hot(HotcueAction::Set, Some(20.0)), Play { deck: 0 }]);
    go(&mut c, &mut h, 1.0, &[Pause { deck: 0 }]);
    go(&mut c, &mut h, 0.5, &[hot(HotcueAction::Trigger, None)]);
    near(pos(&mut h), 20.5, "hot cue after a slip pause");
}

#[test]
fn cue_under_a_hand_with_slip_stays_at_the_cue() {
    let (mut c, mut h) = one(10.0);
    go(&mut c, &mut h, 0.1, &CUE);
    go(&mut c, &mut h, 4.0, &[Play { deck: 0 }]);
    go(&mut c, &mut h, 0.1, &[slip(true), HAND]);
    go(&mut c, &mut h, 0.5, &CUE);
    go(&mut c, &mut h, 0.2, &[OFF]);
    near(pos(&mut h), 10.0, "after the hand is off");
    go(&mut c, &mut h, 0.1, &CUE);
    near(snap(&mut h).decks[0].cue_point, 10.0, "the cue point after CUE again");
}

#[test]
fn slip_reverse_in_a_running_loop_leaves_the_loop_as_it_was() {
    for slipping in [false, true] {
        let (mut c, mut h) = one(0.0);
        go(&mut c, &mut h, 4.0, &[Play { deck: 0 }, slip(slipping)]);
        go(&mut c, &mut h, 1.0, &[Loop { deck: 0, beats: 4.0 }]);
        go(&mut c, &mut h, 0.5, &[SlipReverse { deck: 0, on: true }]);
        go(&mut c, &mut h, 8.0, &[SlipReverse { deck: 0, on: false }]);
        let a = pos(&mut h);
        assert!((4.0..6.01).contains(&a), "in the loop: {a:.2}");
        go(&mut c, &mut h, 0.1, &[Loop { deck: 0, beats: 0.0 }]);
        let want = if slipping { 13.6 } else { a + 0.1 };
        near(pos(&mut h), want, &format!("after the loop, slip {slipping}"));
    }
}

#[test]
fn a_loop_set_on_a_stopped_deck_does_not_slip() {
    let (mut c, mut h) = one(10.0);
    go(&mut c, &mut h, 0.1, &[slip(true), Loop { deck: 0, beats: 4.0 }]);
    go(&mut c, &mut h, 7.3, &[Play { deck: 0 }]);
    near(pos(&mut h), 11.3, "in the loop");
    go(&mut c, &mut h, 0.1, &[Loop { deck: 0, beats: 0.0 }]);
    near(pos(&mut h), 11.4, "after the loop");
    // A hand in such a loop slips, and the song stays in the loop.
    let (mut c, mut h) = one(10.0);
    go(&mut c, &mut h, 0.1, &[slip(true), Loop { deck: 0, beats: 4.0 }]);
    go(&mut c, &mut h, 1.0, &[Play { deck: 0 }]);
    go(&mut c, &mut h, 5.5, &[HAND]);
    go(&mut c, &mut h, 0.1, &[OFF]);
    near(pos(&mut h), 10.6, "a hand for 5.5 s in a 2 s loop");
}

#[test]
fn a_stopped_deck_with_slip_on_moves_by_hand() {
    for slipping in [false, true] {
        let (mut c, mut h) = one(10.0);
        go(&mut c, &mut h, 0.1, &[slip(slipping)]);
        go(&mut c, &mut h, 0.8, &[HAND, Jog { deck: 0, delta: 124.0, mode: JogMode::Scratch }]);
        let a = pos(&mut h);
        assert!(a > 10.2, "moved: {a:.2}");
        go(&mut c, &mut h, 0.3, &[OFF]);
        near(pos(&mut h), a, &format!("let go, slip {slipping}"));
        go(&mut c, &mut h, 0.5, &[Play { deck: 0 }]);
        near(pos(&mut h), a + 0.5, "PLAY from there");
    }
}

/// Every order of the slip actions, held and let go on a playing deck: the song is where it would be without them.
/// With slip off the same presses leave the deck where they put it, and nothing jumps when they end.
#[test]
fn any_mix_of_slip_actions_ends_where_the_song_is() {
    let on: [&[Command]; 4] = [&[HAND, Jog { deck: 0, delta: -60.0, mode: JogMode::Scratch }], &[Reverse { deck: 0, on: true }], &[Loop { deck: 0, beats: 2.0 }], &[SlipReverse { deck: 0, on: true }]];
    let off: [&[Command]; 4] = [&[OFF], &[Reverse { deck: 0, on: false }], &[Loop { deck: 0, beats: 0.0 }], &[SlipReverse { deck: 0, on: false }]];
    let name = ["hand", "reverse", "loop", "slip reverse"];
    for a in 0..4 {
        for b in 0..4 {
            if a == b || a + b == 4 && a != 2 {
                continue; // (reverse and slip reverse are one motor)
            }
            for first_out in [a, b] {
                let (mut c, mut h) = one(20.0);
                go(&mut c, &mut h, 1.0, &[slip(true), Play { deck: 0 }]);
                go(&mut c, &mut h, 0.7, on[a]);
                go(&mut c, &mut h, 0.9, on[b]);
                go(&mut c, &mut h, 0.6, off[first_out]);
                go(&mut c, &mut h, 0.5, off[a + b - first_out]);
                let what = format!("{} then {}, {} let go first", name[a], name[b], name[first_out]);
                near(pos(&mut h), 23.7, &what);
                let s = snap(&mut h).decks[0];
                assert!(s.playing && s.slip_position.is_nan(), "{what}: still slipping");
            }
        }
    }
}

/// A hot cue, a search or CUE in the middle of any slip action: that place counts, also after the action has ended.
#[test]
fn a_place_asked_for_in_a_slip_action_counts_after_it() {
    let on: [&[Command]; 4] = [&[HAND], &[Reverse { deck: 0, on: true }], &[Loop { deck: 0, beats: 4.0 }], &[SlipReverse { deck: 0, on: true }]];
    let off: [&[Command]; 4] = [&[OFF], &[Reverse { deck: 0, on: false }], &[Loop { deck: 0, beats: 0.0 }], &[SlipReverse { deck: 0, on: false }]];
    for slipping in [true, false] {
        for a in 0..4 {
            for jump in [hot(HotcueAction::Trigger, None), Seek { deck: 0, seconds: 40.0 }] {
                let (mut c, mut h) = one(20.0);
                go(&mut c, &mut h, 1.0, &[slip(slipping), hot(HotcueAction::Set, Some(40.0)), Play { deck: 0 }]);
                go(&mut c, &mut h, 0.7, on[a]);
                go(&mut c, &mut h, 0.4, &[jump.clone()]);
                let before = pos(&mut h);
                go(&mut c, &mut h, 0.5, off[a]);
                let what = format!("slip {slipping}, action {a}, {jump:?}");
                let want = if slipping && matches!(jump, Hotcue { .. }) {
                    // XDJ-AZ Slip + Hot Cue holds the slip shadow until Hot Cue is released.
                    let s = snap(&mut h).decks[0];
                    assert!(!s.slip_position.is_nan(), "{what}: slip shadow should stay live while hot cue is held");
                    go(&mut c, &mut h, 0.2, &[hot(HotcueAction::Release, None)]);
                    22.8
                } else if slipping || a == 3 || a == 2 {
                    40.9
                } else {
                    before + 0.5
                };
                near(pos(&mut h), want, &what);
            }
            // CUE: back to the cue point (20 s) and stopped there, whatever ends afterwards.
            let (mut c, mut h) = one(20.0);
            go(&mut c, &mut h, 0.1, &CUE);
            go(&mut c, &mut h, 3.0, &[slip(slipping), Play { deck: 0 }]);
            go(&mut c, &mut h, 0.7, on[a]);
            go(&mut c, &mut h, 0.4, &CUE);
            go(&mut c, &mut h, 0.3, off[a]);
            near(pos(&mut h), 20.0, &format!("CUE, slip {slipping}, action {a}"));
            go(&mut c, &mut h, 0.1, &CUE);
            let s = snap(&mut h).decks[0];
            assert!(!s.playing && (s.cue_point - 20.0).abs() < 0.01, "CUE again, slip {slipping}, action {a}: cue {:.2}", s.cue_point);
        }
    }
}

#[test]
fn a_pause_under_slip_stops_and_settles_slip() {
    let (mut c, mut h) = one(5.0);
    go(&mut c, &mut h, 1.0, &[slip(true), Play { deck: 0 }]);
    go(&mut c, &mut h, 2.0, &[Pause { deck: 0 }]);
    assert!(snap(&mut h).decks[0].slip_position.is_nan(), "slip settled on pause");
    go(&mut c, &mut h, 0.5, &[Play { deck: 0 }]);
    near(pos(&mut h), 6.5, "PLAY after a pause under slip");
    // CUE set while paused: the deck is at the new cue, and plays from it.
    go(&mut c, &mut h, 1.0, &[Pause { deck: 0 }]);
    go(&mut c, &mut h, 0.1, &CUE);
    let cue = snap(&mut h).decks[0].cue_point;
    go(&mut c, &mut h, 0.5, &[Play { deck: 0 }]);
    near(pos(&mut h), cue + 0.5, "PLAY after a cue set in a pause under slip");
}

#[test]
fn a_beat_jump_under_a_slip_action_moves_the_song_with_it() {
    let (mut c, mut h) = one(20.0);
    go(&mut c, &mut h, 1.0, &[slip(true), Play { deck: 0 }]);
    go(&mut c, &mut h, 0.5, &[Reverse { deck: 0, on: true }]);
    go(&mut c, &mut h, 0.3, &[BeatJump { deck: 0, beats: 16.0 }]);
    go(&mut c, &mut h, 0.2, &[Reverse { deck: 0, on: false }]);
    near(pos(&mut h), 30.0, "16 beats further");
}
