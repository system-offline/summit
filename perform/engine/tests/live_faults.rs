//! Faults found by the random set (live_set.rs) and by hand on 2026-12-24, each as few commands as show it.
mod common;
use common::*;
use perform_engine::command::DECKS;
use perform_engine::core::{Core, CoreHandle, Msg};
use perform_engine::fx::FxKind;
use perform_engine::stems::StemSet;
use perform_engine::{Command, Track};
use std::sync::Arc;

fn send(h: &mut CoreHandle, v: &[Command]) {
    v.iter().for_each(|&c| h.command(c).unwrap());
}

/// Each deck's own channel, as an external mixer gets it.
fn channels(c: &mut Core, blocks: usize, n: usize) -> Vec<Vec<f32>> {
    let mut all = vec![Vec::new(); DECKS];
    let (mut out, mut ch) = (vec![0f32; 2 * n], vec![vec![0f32; 2 * n]; DECKS]);
    for _ in 0..blocks {
        let mut s: Vec<&mut [f32]> = ch.iter_mut().map(|c| &mut c[..]).collect();
        c.render_with_stems(&mut out, Some(&mut s));
        all.iter_mut().zip(&ch).for_each(|(a, c)| a.extend_from_slice(c));
    }
    all
}

/// The largest corner (second difference) in a signal.
fn corner(x: &[f32]) -> f32 {
    left(x).windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0.0, f32::max)
}

/// Eject on decks 3 to 6 while playing: an external mixer (XDJ-AZ) went on getting the deck's last block for ever.
#[test]
fn an_ejected_deck_leaves_its_channel_empty() {
    for (deck, n) in [(2u8, 256), (5, 64), (3, 441)] {
        let (mut c, mut h) = core();
        load(&mut h, deck, sine(100.0, 5.0, 0.5), None);
        send(&mut h, &[Command::VinylTimes { deck, touch: 0.0, release: 0.0, brake: 0.0, start: 0.0 }, Command::Play { deck }]);
        channels(&mut c, 20, n);
        send(&mut h, &[Command::Eject { deck }]);
        channels(&mut c, 100, n);
        let y = channels(&mut c, 20, 1024);
        assert!(y[deck as usize].iter().all(|&x| x == 0.0), "deck {}, blocks of {n}: still sounds, {}", deck + 1, max_abs(&y[deck as usize]));
    }
}

fn max_abs(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, x| m.max(x.abs()))
}

/// A colour knob left turned on an ejected deck kept the engine (and the sound device) running for ever.
#[test]
fn a_turned_knob_on_an_empty_deck_is_nothing_to_play() {
    let (mut c, mut h) = core();
    load(&mut h, 4, sine(100.0, 5.0, 0.5), None);
    send(&mut h, &[Command::Colour { deck: 4, value: 1.0 }, Command::Play { deck: 4 }]);
    render(&mut c, secs(0.5));
    send(&mut h, &[Command::Eject { deck: 4 }]);
    render(&mut c, secs(4.0));
    h.collect_garbage();
    render(&mut c, 256);
    assert!(c.nothing_to_play());
}

/// A new track on a playing deck with its filter closed: the bass in the filter was cut off dead.
#[test]
fn loading_over_a_closed_filter_does_not_click() {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(50.0, 5.0, 0.5), None);
    send(&mut h, &[Command::Filter { deck: 0, value: 0.0 }, Command::Play { deck: 0 }]);
    render(&mut c, secs(1.0));
    load(&mut h, 0, sine(50.0, 5.0, 0.5), None);
    let y = render(&mut c, secs(0.3));
    assert!(corner(&y) < 0.002, "a corner of {}", corner(&y));
}

/// The limiter kept the gain it stood at through any silence, and turned the next track's start down with it.
#[test]
fn the_limiter_lets_go_in_silence() {
    let mut l = perform_engine::limiter::Limiter::new(SR);
    let (mut loud, mut quiet) = (sine(60.0, 2.0, 1.8), sine(60.0, 0.1, 0.5));
    loud.chunks_mut(1024).for_each(|x| {
        l.process(x);
    });
    for _ in 0..45 * SR as usize / 512 {
        l.process(&mut [0.0; 1024]);
    }
    let was = quiet.clone();
    quiet.chunks_mut(1024).for_each(|x| {
        l.process(x);
    });
    let d = 2 * l.delay();
    assert!(quiet[d..] == was[..was.len() - d], "not the track's own samples after 45 s of silence");
}

/// An echo on the vocals alone, on a track shifted in key: its time went with the key (an octave up: twice as long).
#[test]
fn a_stem_echo_keeps_its_beat_under_a_key_shift() {
    for semitones in [0.0, 12.0, -7.0] {
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        // One burst of "vocals" at 2 s; 120 BPM.
        let n = secs(8.0);
        let mut voc = vec![0f32; 2 * n];
        for i in 0..secs(0.03) {
            let y = 0.7 * (std::f32::consts::PI * i as f32 / secs(0.03) as f32).sin() * (i as f32 * 0.13).sin();
            (voc[2 * (secs(2.0) + i)], voc[2 * (secs(2.0) + i) + 1]) = (y, y);
        }
        let zero = vec![0f32; 2 * n];
        let t = Arc::new(Track::from_samples(voc.clone(), SR, Some(120.0)));
        h.send(Msg::Load { deck: 0, track: t, gen: 1 }).unwrap();
        h.send(Msg::Stems { deck: 0, gen: 1, set: Arc::new(StemSet::from_f32([&voc, &zero, &zero], SR, "t")) }).unwrap();
        send(&mut h, &[
            Command::Keylock { deck: 0, on: true },
            Command::KeyShift { deck: 0, semitones },
            Command::FxSelect { unit: 0, kind: FxKind::Delay },
            Command::FxBeats { unit: 0, beats: 1.0 },
            Command::FxDepth { unit: 0, value: 0.8 },
            Command::FxChannel { unit: 0, channel: 0 },
            Command::FxPart { unit: 0, part: 1 },
            Command::FxOn { unit: 0, on: true },
            Command::Play { deck: 0 },
        ]);
        let y = left(&render(&mut c, secs(3.5)));
        let at = |from: usize, to: usize| (from..to).max_by(|&a, &b| y[a].abs().total_cmp(&y[b].abs())).unwrap();
        let first = at(0, y.len());
        let second = at(first + secs(0.12), (first + secs(0.8)).min(y.len()));
        let beat = (second - first) as f64 / SR as f64;
        assert!((beat - 0.5).abs() < 0.02, "{semitones} semitones: the repeat comes {beat:.3} s later, not 0.5");
    }
}

/// The crossfader switch (A / THRU / B) of a playing channel.
#[test]
fn the_crossfader_switch_does_not_click() {
    use perform_engine::command::XfSide;
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(50.0, 5.0, 0.5), None);
    send(&mut h, &[Command::Crossfader { value: 1.0 }, Command::Play { deck: 0 }]);
    let mut y = render(&mut c, secs(0.5));
    for side in [XfSide::Thru, XfSide::A, XfSide::B, XfSide::Thru] {
        send(&mut h, &[Command::CrossfaderAssign { deck: 0, side }]);
        y.extend(render(&mut c, secs(0.101)));
    }
    assert!(corner(&y) < 0.01, "a corner of {}", corner(&y));
}

/// Roll pad on deck 1, then on deck 2: the loop had a piece of deck 1 in it.
#[test]
fn a_roll_on_the_next_deck_rolls_that_deck() {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(1000.0, 5.0, 0.5), Some(120.0));
    load(&mut h, 1, sine(100.0, 5.0, 0.5), Some(120.0));
    let pad = |deck, down| Command::FxPad { unit: 2, deck, kind: FxKind::Roll, beats: 0.5, part: 0, down };
    send(&mut h, &[Command::FxDepth { unit: 2, value: 1.0 }, Command::Play { deck: 0 }, Command::Play { deck: 1 }]);
    render(&mut c, secs(1.0));
    send(&mut h, &[pad(0, true)]);
    render(&mut c, secs(0.4));
    send(&mut h, &[pad(0, false)]);
    render(&mut c, secs(0.1));
    // Deck 1 out of the mix: nothing of its 1 kHz may be heard, whatever deck 2 rolls.
    send(&mut h, &[Command::Volume { deck: 0, value: 0.0 }]);
    render(&mut c, secs(0.11));
    send(&mut h, &[pad(1, true)]);
    let y = render(&mut c, secs(1.0));
    assert!(corner(&y) < 0.003, "deck 1 in deck 2's roll: a corner of {}", corner(&y));
}

/// A beat jump and at once another track: the jump was made in the new one.
#[test]
fn a_jump_does_not_land_in_the_next_track() {
    let (mut c, mut h) = core();
    load(&mut h, 0, sine(100.0, 20.0, 0.5), Some(120.0));
    send(&mut h, &[Command::Play { deck: 0 }]);
    render(&mut c, secs(1.0));
    send(&mut h, &[Command::BeatJump { deck: 0, beats: 16.0 }]);
    load(&mut h, 0, sine(100.0, 20.0, 0.5), Some(120.0));
    render(&mut c, secs(0.1));
    assert_eq!(h.snapshot().decks[0].position, 0.0);
}

/// A roll begun with next to nothing recorded (just chosen, or a build knob flung over), then made shorter: its loop lay
/// before the recording, and it rolled silence.
#[test]
fn a_roll_changed_at_once_is_not_silent() {
    use perform_engine::fx::BuildKind;
    for build in [false, true] {
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        load(&mut h, 0, sine(200.0, 10.0, 0.5), Some(120.0));
        send(&mut h, &[Command::Play { deck: 0 }, Command::BuildSelect { kind: BuildKind::Roll }, Command::FxDepth { unit: 0, value: 1.0 }, Command::FxChannel { unit: 0, channel: 0 }]);
        render(&mut c, secs(1.2));
        if build {
            send(&mut h, &[Command::Build { deck: 0, value: 1.0 }]);
        } else {
            send(&mut h, &[Command::FxSelect { unit: 0, kind: FxKind::Roll }, Command::FxBeats { unit: 0, beats: 0.25 }, Command::FxOn { unit: 0, on: true }]);
            render(&mut c, 256);
            send(&mut h, &[Command::FxBeats { unit: 0, beats: 1.0 }]);
            render(&mut c, 256);
            send(&mut h, &[Command::FxBeats { unit: 0, beats: 0.25 }]);
        }
        render(&mut c, secs(0.3));
        let y = render(&mut c, secs(1.0));
        let quietest = y.chunks(secs(0.05) * 2).map(rms).fold(1.0, f32::min);
        assert!(quietest > 0.05, "build {build}: down to {quietest}");
    }
}

/// Echo out on the vocals, then the next track on that deck (its stems come later): the echo was cut dead by the load.
#[test]
fn a_stem_echo_rings_on_over_the_next_track() {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    let (mix, zero) = (sine(300.0, 10.0, 0.4), sine(300.0, 10.0, 0.0));
    h.send(Msg::Load { deck: 0, track: Arc::new(Track::from_samples(mix.clone(), SR, Some(120.0))), gen: 1 }).unwrap();
    h.send(Msg::Stems { deck: 0, gen: 1, set: Arc::new(StemSet::from_f32([&mix, &zero, &zero], SR, "t")) }).unwrap();
    send(&mut h, &[
        Command::FxChannel { unit: 0, channel: 0 },
        Command::FxPart { unit: 0, part: 1 },
        Command::FxDepth { unit: 0, value: 0.8 },
        Command::FxOn { unit: 0, on: true },
        Command::Play { deck: 0 },
    ]);
    render(&mut c, secs(2.0));
    send(&mut h, &[Command::FxOn { unit: 0, on: false }]);
    render(&mut c, secs(0.1));
    h.send(Msg::Load { deck: 0, track: Arc::new(Track::from_samples(zero, SR, Some(120.0))), gen: 2 }).unwrap();
    render(&mut c, secs(0.1));
    let y = rms(&render(&mut c, secs(0.5)));
    assert!(y > 0.02, "nothing left of the echo: {y}");
}

/// A loop set by hand just before its end, a jump on the heels of a jump: the second splice cut the first one short.
#[test]
fn splices_on_each_others_heels_do_not_click() {
    let mut worst = (0f32, 0);
    for off in 0..40 {
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        load(&mut h, 0, sine(71.0, 10.0, 0.5), Some(120.0));
        send(&mut h, &[Command::VinylTimes { deck: 0, touch: 0.0, release: 0.0, brake: 0.0, start: 0.0 }, Command::Play { deck: 0 }]);
        render(&mut c, secs(1.1));
        let mut y = Vec::new();
        send(&mut h, &[Command::Loop { deck: 0, beats: 0.0625 }]);
        let mut buf = vec![0f32; 128];
        for k in 0..60 {
            c.render(&mut buf);
            y.extend_from_slice(&buf);
            if k == 5 + off {
                send(&mut h, &[Command::BeatJump { deck: 0, beats: 0.3 }]);
            }
            if k == 6 + off {
                send(&mut h, &[Command::BeatJump { deck: 0, beats: 0.41 }]);
            }
        }
        let d = corner(&y);
        if d > worst.0 {
            worst = (d, off);
        }
    }
    assert!(worst.0 < 0.004, "a corner of {} ({})", worst.0, worst.1);
}

/// A short roll made longer than what is recorded: it went back to the live sound in one step.
#[test]
fn a_roll_made_longer_does_not_click() {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(71.0, 12.0, 0.5), Some(120.0));
    send(&mut h, &[
        Command::FxSelect { unit: 0, kind: FxKind::Roll },
        Command::FxChannel { unit: 0, channel: 0 },
        Command::FxDepth { unit: 0, value: 1.0 },
        Command::Play { deck: 0 },
    ]);
    let mut y = render(&mut c, secs(0.5));
    for k in 0..12 {
        send(&mut h, &[Command::FxBeats { unit: 0, beats: 0.25 }, Command::FxOn { unit: 0, on: true }]);
        y.extend(render(&mut c, secs(0.31)));
        send(&mut h, &[Command::FxBeats { unit: 0, beats: 8.0 }]);
        y.extend(render(&mut c, secs(0.17 + 0.01 * k as f64)));
        send(&mut h, &[Command::FxOn { unit: 0, on: false }]);
        y.extend(render(&mut c, secs(0.1)));
    }
    assert!(corner(&y) < 0.02, "a corner of {}", corner(&y));
}

/// Key lock (or a key shift) on and off under an effect on a stem: what the effect still held was cut.
#[test]
fn key_lock_under_a_stem_effect_does_not_click() {
    for kind in [FxKind::Echo, FxKind::Filter] {
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        let (mix, zero) = (sine(71.0, 10.0, 0.4), sine(71.0, 10.0, 0.0));
        h.send(Msg::Load { deck: 0, track: Arc::new(Track::from_samples(mix.clone(), SR, Some(120.0))), gen: 1 }).unwrap();
        h.send(Msg::Stems { deck: 0, gen: 1, set: Arc::new(StemSet::from_f32([&mix, &zero, &zero], SR, "t")) }).unwrap();
        send(&mut h, &[
            Command::FxSelect { unit: 0, kind },
            Command::FxChannel { unit: 0, channel: 0 },
            Command::FxPart { unit: 0, part: 1 },
            Command::FxDepth { unit: 0, value: 0.8 },
            Command::FxOn { unit: 0, on: true },
            Command::Play { deck: 0 },
        ]);
        let mut y = render(&mut c, secs(1.0));
        for k in 0..8 {
            send(&mut h, &[Command::Keylock { deck: 0, on: k % 2 == 0 }]);
            y.extend(render(&mut c, secs(0.213)));
        }
        // (And jumps under it.)
        send(&mut h, &[Command::Keylock { deck: 0, on: true }]);
        y.extend(render(&mut c, secs(0.3)));
        for beats in [1.37, -2.21, 0.6] {
            send(&mut h, &[Command::BeatJump { deck: 0, beats }]);
            y.extend(render(&mut c, secs(0.271)));
        }
        assert!(corner(&y) < 0.02, "{kind:?}: a corner of {}", corner(&y));
    }
}

/// An effect held on a stem while the stems arrive, and while the next track is loaded.
#[test]
fn stems_that_come_and_go_under_an_effect_do_not_click() {
    let mix = sine(71.0, 10.0, 0.4);
    let zero = sine(71.0, 10.0, 0.0);
    let set = Arc::new(StemSet::from_f32([&mix, &zero, &zero], SR, "t"));
    for kind in [FxKind::Filter, FxKind::Flanger, FxKind::Phaser, FxKind::Echo] {
        for n in [32usize, 1024] {
            let (mut c, mut h) = core();
            unity_mixer(&mut h);
            let track = |g| Msg::Load { deck: 0, track: Arc::new(Track::from_samples(mix.clone(), SR, Some(120.0))), gen: g };
            h.send(track(1)).unwrap();
            send(&mut h, &[
                Command::VinylTimes { deck: 0, touch: 0.0, release: 0.0, brake: 0.0, start: 0.0 },
                Command::FxSelect { unit: 0, kind },
                Command::FxChannel { unit: 0, channel: 0 },
                Command::FxPart { unit: 0, part: 1 },
                Command::FxBeats { unit: 0, beats: 0.5 },
                Command::FxDepth { unit: 0, value: 0.8 },
                Command::FxOn { unit: 0, on: true },
                Command::Play { deck: 0 },
            ]);
            let mut y = Vec::new();
            let mut go = |c: &mut Core, s: f64| {
                let mut b = vec![0f32; 2 * n];
                for _ in 0..secs(s) / n {
                    c.render(&mut b);
                    y.extend_from_slice(&b);
                }
            };
            go(&mut c, 0.5);
            h.send(Msg::Stems { deck: 0, gen: 1, set: set.clone() }).unwrap();
            go(&mut c, 0.7);
            h.send(track(2)).unwrap();
            go(&mut c, 0.5);
            assert!(corner(&y) < 0.012, "{kind:?}, blocks of {n}: a corner of {}", corner(&y));
        }
    }
}

/// The next track's automatic gain is not the old one's: the echo still ringing on a stem took a step in level.
#[test]
fn a_ringing_stem_echo_keeps_its_level_under_the_next_track() {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    let (mix, zero) = (sine(71.0, 10.0, 0.3), sine(71.0, 10.0, 0.0));
    h.send(Msg::Load { deck: 0, track: Arc::new(Track::from_samples(mix.clone(), SR, Some(120.0))), gen: 1 }).unwrap();
    h.send(Msg::Stems { deck: 0, gen: 1, set: Arc::new(StemSet::from_f32([&mix, &zero, &zero], SR, "t")) }).unwrap();
    // (The trim goes home with a new track, as the automatic gain changes.)
    send(&mut h, &[
        Command::Trim { deck: 0, db: -9.0, knob: false },
        Command::FxChannel { unit: 0, channel: 0 },
        Command::FxPart { unit: 0, part: 1 },
        Command::FxDepth { unit: 0, value: 0.9 },
        Command::FxOn { unit: 0, on: true },
        Command::Play { deck: 0 },
    ]);
    render(&mut c, secs(2.0));
    let was = rms(&render(&mut c, secs(0.2)));
    h.send(Msg::Load { deck: 0, track: Arc::new(Track::from_samples(zero, SR, Some(120.0))), gen: 2 }).unwrap();
    let y = render(&mut c, secs(0.3));
    assert!(corner(&y) < 0.01, "a corner of {}", corner(&y));
    assert!(rms(&y) < 1.3 * was, "louder than with the track: {} after {was}", rms(&y));
}

fn stem_deck(h: &mut CoreHandle, x: &[f32]) {
    let zero = vec![0f32; x.len()];
    h.send(Msg::Load { deck: 0, track: Arc::new(Track::from_samples(x.to_vec(), SR, Some(120.0))), gen: 1 }).unwrap();
    h.send(Msg::Stems { deck: 0, gen: 1, set: Arc::new(StemSet::from_f32([x, &zero, &zero], SR, "t")) }).unwrap();
}

/// An echo on a stem of a deck with a hand on its build (or its EQ, its filter): at the next track's load it went round
/// them, a step.
#[test]
fn a_ringing_stem_echo_stays_on_its_channel() {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    stem_deck(&mut h, &sine(71.0, 10.0, 0.3));
    send(&mut h, &[
        Command::Filter { deck: 0, value: 0.95 },
        Command::FxChannel { unit: 0, channel: 0 },
        Command::FxPart { unit: 0, part: 1 },
        Command::FxDepth { unit: 0, value: 0.9 },
        Command::FxOn { unit: 0, on: true },
        Command::Play { deck: 0 },
    ]);
    render(&mut c, secs(2.0));
    let was = rms(&render(&mut c, secs(0.2)));
    h.send(Msg::Load { deck: 0, track: Arc::new(Track::from_samples(sine(71.0, 10.0, 0.0), SR, Some(120.0))), gen: 2 }).unwrap();
    let y = render(&mut c, secs(0.3));
    assert!(rms(&y) < 0.01 + 1.5 * was, "the bass the filter held back came out: {} after {was}", rms(&y));
}

/// A ringing echo moved to another place in the chain, a roll on the master between the two: it was a step.
#[test]
fn a_ringing_echo_moved_past_another_effect_does_not_click() {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(71.0, 12.0, 0.3), Some(120.0));
    send(&mut h, &[
        Command::FxSelect { unit: 0, kind: FxKind::Roll },
        Command::FxDepth { unit: 0, value: 1.0 },
        Command::FxSelect { unit: 1, kind: FxKind::Echo },
        Command::FxChannel { unit: 1, channel: 0 },
        Command::FxDepth { unit: 1, value: 0.8 },
        Command::FxOn { unit: 1, on: true },
        Command::Play { deck: 0 },
    ]);
    render(&mut c, secs(2.03));
    send(&mut h, &[Command::FxOn { unit: 0, on: true }]);
    let mut y = render(&mut c, secs(0.3));
    for ch in [255, 0, 255] {
        send(&mut h, &[Command::FxChannel { unit: 1, channel: ch }]);
        y.extend(render(&mut c, secs(0.137)));
    }
    assert!(corner(&y) < 0.01, "a corner of {}", corner(&y));
}

/// A jump past the end with a Delay on a stem under a key shift: it took in the bare cut, and repeated it.
#[test]
fn a_jump_past_the_end_under_a_stem_delay_does_not_click() {
    let mut worst = 0f32;
    for k in 0..6 {
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        stem_deck(&mut h, &sine(71.0, 4.0, 0.4));
        send(&mut h, &[
            Command::KeyShift { deck: 0, semitones: 12.0 },
            Command::FxSelect { unit: 0, kind: FxKind::Delay },
            Command::FxChannel { unit: 0, channel: 0 },
            Command::FxPart { unit: 0, part: 1 },
            Command::FxBeats { unit: 0, beats: 0.5 },
            Command::FxDepth { unit: 0, value: 0.9 },
            Command::FxOn { unit: 0, on: true },
            Command::Play { deck: 0 },
        ]);
        let mut y = render(&mut c, secs(1.0 + 0.0017 * k as f64));
        y.clear();
        send(&mut h, &[Command::Seek { deck: 0, seconds: 9.0 }]);
        for _ in 0..secs(0.6) / 7 {
            y.extend(render(&mut c, 7));
        }
        worst = worst.max(corner(&y));
    }
    assert!(worst < 0.02, "a corner of {worst}");
    // And without any effect, with key lock and without.
    for (on, n) in [(false, 7), (true, 7), (false, 256), (true, 256)] {
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        load(&mut h, 0, sine(71.0, 4.0, 0.4), Some(120.0));
        send(&mut h, &[Command::Keylock { deck: 0, on }, Command::Play { deck: 0 }]);
        let mut y = render(&mut c, secs(1.0));
        send(&mut h, &[Command::Seek { deck: 0, seconds: 9.0 }]);
        for _ in 0..4800 / n {
            y.extend(render(&mut c, n));
        }
        assert!(corner(&y) < 0.02, "key lock {on}, blocks of {n}: a corner of {}", corner(&y));
    }
}

/// The key changed a moment after the start: the deck's position went off by 3 to 5 ms, and under sync the sound after it.
#[test]
fn a_key_change_just_after_the_start_keeps_the_place() {
    for (from, to) in [(12.0, -1.0), (-12.0, 5.0), (0.0, 12.0)] {
        for n in [7usize, 64, 256] {
            let (mut c, mut h) = core();
            load(&mut h, 0, sine(71.0, 6.0, 0.4), Some(120.0));
            send(&mut h, &[Command::Keylock { deck: 0, on: true }, Command::KeyShift { deck: 0, semitones: from }, Command::Play { deck: 0 }]);
            render_blocks(&mut c, secs(0.066), n);
            let mut last = snap(&mut h).decks[0].position;
            send(&mut h, &[Command::KeyShift { deck: 0, semitones: to }]);
            let mut off = 0f64;
            for _ in 0..secs(0.3) / n {
                render_blocks(&mut c, n, n);
                let p = snap(&mut h).decks[0].position;
                off += p - last - n as f64 / SR as f64;
                last = p;
                assert!(off.abs() < 0.003, "{from} to {to}, blocks of {n}: {:.1} ms off", off * 1e3);
            }
        }
    }
}

fn render_blocks(c: &mut Core, frames: usize, n: usize) {
    let mut b = vec![0f32; 2 * n];
    (0..frames / n).for_each(|_| c.render(&mut b));
}

/// A stem muted before the stems were there: when they came, playing, it was a step in level.
#[test]
fn stems_that_come_to_a_muted_deck_do_not_click() {
    for keylock in [false, true] {
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        let (mix, zero) = (sine(71.0, 6.0, 0.4), sine(71.0, 6.0, 0.0));
        h.send(Msg::Load { deck: 0, track: Arc::new(Track::from_samples(mix.clone(), SR, Some(120.0))), gen: 1 }).unwrap();
        render(&mut c, 256);
        send(&mut h, &[Command::Keylock { deck: 0, on: keylock }, Command::StemPart { deck: 0, part: 2, action: perform_engine::stems::StemAction::Solo }]);
        render(&mut c, 2048);
        send(&mut h, &[Command::Play { deck: 0 }]);
        let mut y = render(&mut c, secs(0.7131));
        h.send(Msg::Stems { deck: 0, gen: 1, set: Arc::new(StemSet::from_f32([&mix, &zero, &zero], SR, "t")) }).unwrap();
        y.extend(render(&mut c, secs(0.3)));
        assert!(corner(&y) < 0.01, "key lock {keylock}: a corner of {}", corner(&y));
        assert!(rms(&y[y.len() - 4800..]) < 0.01, "(and it is muted then)");
    }
}

/// Pitch an octave up on a steady tone: its read head crept past the newest frame, full-size steps every 6 ms.
#[test]
fn pitch_an_octave_up_stays_in_its_buffer() {
    let mut worst = 0f32;
    for k in 0..24 {
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        load(&mut h, 0, sine(48.0 + 7.0 * k as f64, 6.0, 0.3), Some(120.0));
        send(&mut h, &[Command::FxSelect { unit: 0, kind: FxKind::Pitch }, Command::FxChannel { unit: 0, channel: 0 }, Command::FxDepth { unit: 0, value: if k % 2 == 0 { 1.0 } else { 0.8 } }, Command::Play { deck: 0 }]);
        render(&mut c, secs(0.5 + 0.0013 * k as f64));
        send(&mut h, &[Command::FxOn { unit: 0, on: true }]);
        worst = worst.max(corner(&render(&mut c, secs(1.5))));
    }
    assert!(worst < 0.02, "a corner of {worst}");
}

/// An external mixer, an echo on the channel of deck 5, eject: the echo piled up on the channel's last block, for ever.
#[test]
fn an_echo_rings_out_on_an_ejected_decks_own_channel() {
    let (mut c, mut h) = core();
    c.set_bypass_fx(true);
    load(&mut h, 4, sine(71.0, 6.0, 0.4), Some(120.0));
    send(&mut h, &[Command::FxChannel { unit: 0, channel: 4 }, Command::FxDepth { unit: 0, value: 0.8 }, Command::FxOn { unit: 0, on: true }, Command::Play { deck: 4 }]);
    channels(&mut c, 400, 256);
    send(&mut h, &[Command::Eject { deck: 4 }]);
    let y = &channels(&mut c, 400, 256)[4];
    assert!(corner(y) < 0.01, "a corner of {}", corner(y));
    assert!(rms(&y[y.len() / 8..y.len() / 4]) > 0.005, "(it rings)");
    send(&mut h, &[Command::FxOn { unit: 0, on: false }]);
    channels(&mut c, 4000, 256);
    assert!(rms(&channels(&mut c, 20, 256)[4]) == 0.0, "and ends");
}

/// LOOP OUT and slip reverse in the same moment: back to the loop's start and at once over it, a splice in a splice.
#[test]
fn a_loop_closed_while_going_into_reverse_does_not_click() {
    let mut worst = 0f32;
    for k in 0..24 {
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        load(&mut h, 0, sine(71.0, 6.0, 0.4), Some(120.0));
        send(&mut h, &[Command::Quantize { deck: 0, on: false }, Command::Play { deck: 0 }]);
        render(&mut c, secs(0.3));
        send(&mut h, &[Command::LoopIn { deck: 0 }]);
        render(&mut c, secs(0.5 + 0.0017 * k as f64));
        send(&mut h, &[Command::SlipReverse { deck: 0, on: true }, Command::LoopOut { deck: 0 }]);
        worst = worst.max(corner(&render(&mut c, secs(0.3))));
    }
    assert!(worst < 0.01, "a corner of {worst}");
}

/// The Build knob from one end to the other: the repeats of the first side recorded a bare edge of the second.
#[test]
fn build_from_one_end_to_the_other_does_not_click() {
    use perform_engine::fx::BuildKind;
    let mut worst = 0f32;
    for k in 0..8 {
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        load(&mut h, 0, sine(71.0, 12.0, 0.3), Some(120.0));
        send(&mut h, &[Command::BuildSelect { kind: BuildKind::Echo }, Command::Play { deck: 0 }, Command::Build { deck: 0, value: 1.0 }]);
        render(&mut c, secs(2.0 + 0.013 * k as f64));
        send(&mut h, &[Command::Build { deck: 0, value: 0.0 }]);
        worst = worst.max(corner(&render(&mut c, secs(3.0))));
    }
    assert!(worst < 0.012, "a corner of {worst}");
}

/// Another track loaded, and the key turned while the old one fades: the stem effect's rest came back at full level.
#[test]
fn a_key_change_as_the_track_goes_leaves_no_step_in_a_stem_effect() {
    let mut worst = 0f32;
    for kind in [FxKind::EndlessPhaser, FxKind::Echo, FxKind::Filter] {
        for k in 0..6 {
            let (mut c, mut h) = core();
            unity_mixer(&mut h);
            let (mix, zero) = (sine(71.0, 6.0, 0.4), sine(71.0, 6.0, 0.0));
            h.send(Msg::Load { deck: 0, track: Arc::new(Track::from_samples(mix.clone(), SR, Some(120.0))), gen: 1 }).unwrap();
            h.send(Msg::Stems { deck: 0, gen: 1, set: Arc::new(StemSet::from_f32([&mix, &zero, &zero], SR, "t")) }).unwrap();
            send(&mut h, &[Command::FxSelect { unit: 0, kind }, Command::FxChannel { unit: 0, channel: 0 }, Command::FxPart { unit: 0, part: 1 }, Command::FxOn { unit: 0, on: true }, Command::Play { deck: 0 }]);
            render(&mut c, secs(0.7 + 0.0031 * k as f64));
            h.send(Msg::Load { deck: 0, track: Arc::new(Track::from_samples(zero.clone(), SR, Some(120.0))), gen: 2 }).unwrap();
            send(&mut h, &[Command::KeyShift { deck: 0, semitones: 12.0 }]);
            worst = worst.max(corner(&render(&mut c, secs(0.4))));
        }
    }
    assert!(worst < 0.012, "a corner of {worst}");
}

/// A stem effect taken elsewhere as the key is turned: in blocks where the stretcher took nothing in, the effect went
/// straight to the master.
#[test]
fn a_stem_effect_under_a_key_shift_waits_for_the_stretcher() {
    for n in [1, 16, 64, 256] {
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        let (mix, zero) = (sine(71.0, 6.0, 0.4), sine(71.0, 6.0, 0.0));
        h.send(Msg::Load { deck: 0, track: Arc::new(Track::from_samples(mix.clone(), SR, Some(120.0))), gen: 1 }).unwrap();
        h.send(Msg::Stems { deck: 0, gen: 1, set: Arc::new(StemSet::from_f32([&mix, &zero, &zero], SR, "t")) }).unwrap();
        send(&mut h, &[Command::FxChannel { unit: 0, channel: 0 }, Command::FxPart { unit: 0, part: 1 }, Command::FxOn { unit: 0, on: true }, Command::Play { deck: 0 }]);
        render(&mut c, secs(1.5));
        send(&mut h, &[Command::FxChannel { unit: 0, channel: 2 }, Command::KeyShift { deck: 0, semitones: 3.0 }]);
        let mut y = vec![];
        let mut b = vec![0f32; 2 * n];
        for _ in 0..9600 / n {
            c.render(&mut b);
            y.extend(&b);
        }
        println!("blocks of {n}: {}", corner(&y));
        assert!(corner(&y) < 0.01, "blocks of {n}: a corner of {}", corner(&y));
    }
}

/// Another colour effect used, the knob home again, then the Filter chosen: it came on for a moment, empty.
#[test]
fn choosing_the_filter_colour_with_the_knob_home_does_not_click() {
    use perform_engine::fx::ColourKind;
    let mut worst = 0f32;
    for (k, home) in [0.5, 0.5, 0.5, 0.9].into_iter().enumerate() {
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        load(&mut h, 0, sine(71.0, 6.0, 0.3), Some(120.0));
        send(&mut h, &[Command::ColourSelect { kind: ColourKind::Filter }, Command::Play { deck: 0 }]);
        render(&mut c, secs(0.2));
        send(&mut h, &[Command::Colour { deck: 0, value: 0.9 }]);
        render(&mut c, secs(0.2));
        send(&mut h, &[Command::ColourSelect { kind: ColourKind::Pitch }]);
        render(&mut c, secs(0.3));
        send(&mut h, &[Command::Colour { deck: 0, value: 0.5 }]);
        render(&mut c, secs(0.4 + 0.0031 * k as f64));
        send(&mut h, &[Command::Colour { deck: 0, value: home }, Command::ColourSelect { kind: ColourKind::Filter }]);
        worst = worst.max(corner(&render(&mut c, secs(0.3))));
    }
    assert!(worst < 0.01, "a corner of {worst}");
}
