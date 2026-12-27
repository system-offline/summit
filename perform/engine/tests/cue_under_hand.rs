//! A hand on the platter while the deck is moved some other way: a hot cue, a beat jump, a loop's seam,
//! slip. The platter stays under the hand at the new place. (It used to race back to the old one at 8x
//! speed, a loud "eeeeh" of up to seconds; in a loop it never got there and buzzed until let go.)
//! `cargo test --profile fasttest -p perform_engine --test cue_under_hand -- --nocapture`
mod common;
use common::*;
use perform_engine::core::{Core, CoreHandle};
use perform_engine::{Command, HotcueAction, JogMode};

fn cue(at: Option<f64>) -> Command {
    Command::Hotcue { deck: 0, index: 0, action: if at.is_some() { HotcueAction::Set } else { HotcueAction::Trigger }, seconds: at }
}
fn touch(down: bool) -> Command {
    Command::JogTouch { deck: 0, down }
}

struct Rig(Core, CoreHandle);
impl Rig {
    fn new(keylock: bool) -> Rig {
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        load(&mut h, 0, sine(300.0, 60.0, 0.4), Some(120.0));
        render(&mut c, 256);
        let mut r = Rig(c, h);
        r.go(Command::Keylock { deck: 0, on: keylock }, 0.01);
        r.go(cue(Some(30.0)), 0.01);
        r.go(Command::Seek { deck: 0, seconds: 10.0 }, 0.01);
        r.go(Command::Play { deck: 0 }, 0.5);
        r
    }
    /// Send, then play `s` seconds; returns the output and the fastest speed seen.
    fn go(&mut self, c: Command, s: f64) -> (Vec<f32>, f64) {
        self.1.command(c).unwrap();
        self.play(s)
    }
    fn play(&mut self, s: f64) -> (Vec<f32>, f64) {
        let (mut x, mut v) = (Vec::new(), 0f64);
        while x.len() < secs(s) {
            x.extend(left(&render(&mut self.0, 256)));
            v = v.max(self.1.snapshot().decks[0].speed.abs());
        }
        (x, v)
    }
    fn at(&mut self) -> f64 {
        self.1.snapshot().decks[0].position
    }
}

/// Every way a deck moves under a hand that holds still: it lands there and stays silent.
#[test]
fn a_held_platter_stays_where_it_is_put() {
    for keylock in [false, true] {
        let moves: [(&str, Vec<Command>, f64); 5] = [
            ("hot cue", vec![cue(None)], 30.0),
            ("hot cue five times", vec![cue(None); 5], 30.0),
            ("beat jump", vec![Command::BeatJump { deck: 0, beats: 16.0 }], 18.5),
            ("seek", vec![Command::Seek { deck: 0, seconds: 40.0 }], 40.0),
            ("loop", vec![cue(None), Command::Quantize { deck: 0, on: true }, Command::Loop { deck: 0, beats: 1.0 }, Command::BeatJump { deck: 0, beats: -8.0 }], 26.0),
        ];
        for (name, cmds, to) in moves {
            let mut r = Rig::new(keylock);
            r.go(touch(true), 0.2);
            for c in cmds {
                r.go(c, 0.05);
            }
            let (x, v) = r.play(0.4);
            let p = r.at();
            println!("[hand] keylock {keylock:<5} {name:<20} at {p:6.3} s (want {to}), speed {v:.2}, peak {:.4}", x[secs(0.1)..].iter().fold(0f32, |a, b| a.max(b.abs())));
            assert!((p - to).abs() < 0.03, "{name}: at {p}, not {to}");
            assert!(v < 0.05, "{name}: runs at {v}x under a still hand");
            // Let go: plays on from there, at normal speed (a 1-beat / 0.5 s loop may wrap right at 0.501 s).
            let (_, v) = r.go(touch(false), 0.5);
            let at = r.at();
            let ok = (at - to - 0.5).abs() < 0.05 || (name == "loop" && (at - to).abs() < 0.05);
            assert!(v < 1.05 && ok, "{name}: let go, at {at} at {v}x");
        }
    }
}

/// Pushing the platter steadily through a loop, either way: it goes round at the hand's speed.
#[test]
fn scratching_across_a_loops_seam() {
    for keylock in [false, true] {
        for dir in [1.0, -1.0] {
            for beats in [0.25, 1.0] {
                let mut r = Rig::new(keylock);
                r.go(Command::Loop { deck: 0, beats }, 0.1);
                r.go(touch(true), 0.2);
                let mut v = 0f64;
                for _ in 0..100 {
                    // 10 ms of a hand at normal speed.
                    v = v.max(r.go(Command::Jog { deck: 0, delta: dir * 0.01 / 1.8 * 248.0, mode: JogMode::Scratch }, 0.01).1);
                }
                let still = r.play(0.3).0;
                let end = r.play(0.1).1;
                let s = r.1.snapshot().decks[0].clone();
                println!("[hand] keylock {keylock:<5} loop {beats} dir {dir}: fastest {v:.2}, then {end:.3}");
                assert!(v < 1.6, "the platter ran at {v}x under a hand at 1x");
                assert!(end < 0.05, "still running at {end}x after the hand stopped ({} frames)", still.len());
                assert!(s.position >= s.loop_start - 0.001 && s.position <= s.loop_end + 0.001, "left the loop: {}", s.position);
            }
        }
    }
}

/// Dragged past the start or the end of the track, the platter turns round with the hand at once.
#[test]
fn the_ends_of_the_track_hold_the_platter() {
    for (at, dir) in [(0.2, -1.0), (59.8, 1.0)] {
        let mut r = Rig::new(false);
        r.go(touch(true), 0.1);
        r.go(Command::Seek { deck: 0, seconds: at }, 0.1);
        for _ in 0..100 {
            r.go(Command::Jog { deck: 0, delta: dir * 2.0, mode: JogMode::Scratch }, 0.01);
        }
        let edge = r.at();
        r.go(Command::Jog { deck: 0, delta: -dir * 27.5, mode: JogMode::Scratch }, 0.3);
        println!("[hand] from the end at {edge:.3} back to {:.3}", r.at());
        assert!((r.at() - edge + dir * 0.2).abs() < 0.03, "{} from {edge}", r.at());
    }
}
