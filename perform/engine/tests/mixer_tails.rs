//! What the mixer makes of effects, headphones and meters: tails past the fader, sounds of their own under it, the master
//! knob and the headphones.
mod common;
use std::sync::Arc;

use common::*;
use perform_engine::core::{Core, CoreHandle, Msg};
use perform_engine::fx::{ColourKind, FxKind, MASTER};
use perform_engine::stems::StemSet;
use perform_engine::Command::{self, *};

fn go(c: &mut Core, h: &mut CoreHandle, s: f64, cmds: &[Command]) -> Vec<f32> {
    for x in cmds {
        h.command(x.clone()).unwrap();
    }
    render(c, secs(s))
}
fn deck(samples: Vec<f32>) -> (Core, CoreHandle) {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, samples, Some(120.0));
    render(&mut c, 512);
    (c, h)
}
/// 440 Hz as the vocals, 110 Hz as the drums, on deck 0.
fn stems() -> (Core, CoreHandle) {
    let (v, d) = (sine(440.0, 60.0, 0.2), sine(110.0, 60.0, 0.1));
    let z = vec![0f32; v.len()];
    let (c, mut h) = deck(v.iter().zip(&d).map(|(a, b)| a + b).collect());
    h.send(Msg::Stems { deck: 0, gen: 1, set: Arc::new(StemSet::from_f32([&v, &d, &z], SR, "t")) }).unwrap();
    (c, h)
}
fn echo(kind: FxKind, part: u8) -> Vec<Command> {
    vec![FxSelect { unit: 0, kind }, FxChannel { unit: 0, channel: 0 }, FxPart { unit: 0, part }, FxBeats { unit: 0, beats: 0.5 }, FxDepth { unit: 0, value: 0.8 }, FxOn { unit: 0, on: true }]
}
fn no_ramps() -> Command {
    VinylTimes { deck: 0, touch: 0.0, release: 0.0, brake: 0.0, start: 0.0 }
}
/// Level at `f` Hz.
fn tone(x: &[f32], f: f64) -> f64 {
    let (mut re, mut im) = (0.0, 0.0);
    for (i, v) in left(x).iter().enumerate() {
        let a = 2.0 * std::f64::consts::PI * f * i as f64 / SR as f64;
        re += *v as f64 * a.cos();
        im += *v as f64 * a.sin();
    }
    2.0 * (re * re + im * im).sqrt() / (x.len() / 2) as f64
}

#[test]
fn a_stem_echo_rings_on_when_the_fader_or_the_crossfader_comes_down() {
    for keylock in [false, true] {
        for down in [Volume { deck: 0, value: 0.0 }, Crossfader { value: 1.0 }] {
            let tail = |part: u8, down: &Command| {
                let (mut c, mut h) = stems();
                go(&mut c, &mut h, 0.2, &[Keylock { deck: 0, on: keylock }, no_ramps()]);
                go(&mut c, &mut h, 0.1, &echo(FxKind::Echo, part));
                go(&mut c, &mut h, 3.0, &[Play { deck: 0 }]);
                let x = go(&mut c, &mut h, 0.6, &[down.clone()]);
                rms(&x[2 * secs(0.1)..])
            };
            let (whole, stem) = (tail(0, &down), tail(1, &down));
            assert!(whole > 0.05 && stem > 0.6 * whole && stem < 1.4 * whole, "keylock {keylock}, {down:?}: whole channel {whole:.4}, stem {stem:.4}");
        }
    }
}

#[test]
fn a_stem_tail_carries_only_the_stem_dies_away_and_keeps_its_pitch() {
    for keylock in [false, true] {
        for kind in [FxKind::Echo, FxKind::Reverb, FxKind::PingPong] {
            let (mut c, mut h) = stems();
            go(&mut c, &mut h, 0.2, &[PitchRange { deck: 0, percent: 16.0 }, Pitch { deck: 0, value: 0.5 }, Keylock { deck: 0, on: keylock }, no_ramps()]);
            go(&mut c, &mut h, 0.1, &echo(kind, 1));
            go(&mut c, &mut h, 3.0, &[Play { deck: 0 }]);
            let x = go(&mut c, &mut h, 0.6, &[Volume { deck: 0, value: 0.0 }]);
            let x = &x[2 * secs(0.1)..];
            let at = if keylock { 1.0 } else { 1.08 };
            let (voice, drums) = (tone(x, 440.0 * at), tone(x, 110.0 * at));
            let off = tone(x, 440.0 * if keylock { 1.08 } else { 1.0 });
            assert!(voice > 0.002 && drums < 0.06 * voice, "{kind:?} keylock {keylock}: vocals {voice:.4}, drums {drums:.4}");
            assert!(off < 0.3 * voice, "{kind:?} keylock {keylock}: at the right pitch {voice:.4}, off it {off:.4}");
            go(&mut c, &mut h, 15.0, &[]);
            let rest = rms(&go(&mut c, &mut h, 0.5, &[]));
            assert!(rest < 1e-4, "{kind:?} keylock {keylock}: still {rest:.6} after 15 s");
        }
    }
}

/// Under key lock the part of the tail that goes past the fader is heard together with the part that goes through it.
#[test]
fn both_ways_of_a_stem_tail_are_heard_together() {
    for (keylock, tempo) in [(false, 0.5), (true, 0.0), (true, 0.5), (true, -0.5)] {
        // Two seconds of short 1 kHz pips, then nothing: what rings on is the echo alone.
        let mut v = vec![0f32; 2 * secs(30.0)];
        for t in 0..8 {
            for i in 0..secs(0.02) {
                let x = 0.5 * (std::f32::consts::PI * i as f32 / secs(0.02) as f32).sin() * (i as f32 * 0.1309).sin();
                let at = 2 * (secs(0.29 * t as f64 + 0.1) + i);
                (v[at], v[at + 1]) = (x, x);
            }
        }
        let z = vec![0f32; v.len()];
        let (mut c, mut h) = deck(v.clone());
        h.send(Msg::Stems { deck: 0, gen: 1, set: Arc::new(StemSet::from_f32([&v, &z, &z], SR, "t")) }).unwrap();
        go(&mut c, &mut h, 0.2, &[PitchRange { deck: 0, percent: 16.0 }, Pitch { deck: 0, value: tempo }, Keylock { deck: 0, on: keylock }, no_ramps()]);
        go(&mut c, &mut h, 0.1, &echo(FxKind::Echo, 1));
        go(&mut c, &mut h, 3.0, &[Play { deck: 0 }, Pfl { deck: 0, on: true }]);
        go(&mut c, &mut h, 0.1, &[Volume { deck: 0, value: 0.0 }, CueMix { value: 0.5 }, HeadphoneMode { mode: perform_engine::command::HeadphoneMode::Split }]);
        // Split: cue left (the deck, before its fader), master right (past it).
        let x = go(&mut c, &mut h, 1.0, &[]);
        let level = |k: usize| -> Vec<f32> { x.chunks(2 * 48).map(|b| b.iter().skip(k).step_by(2).map(|v| v * v).sum::<f32>().sqrt()).collect() };
        let (cue, room) = (level(0), level(1));
        let like = |by: i32| (60..cue.len() as i32 - 60).map(|i| cue[i as usize] * room[(i + by) as usize]).sum::<f32>();
        let late = (-50..=50).max_by(|&a, &b| like(a).total_cmp(&like(b))).unwrap();
        println!("keylock {keylock}, tempo {tempo}: {late} ms, level {:.3} beside {:.3}", rms(&room), rms(&cue));
        assert!(late.abs() <= if keylock { 12 } else { 0 }, "keylock {keylock}, tempo {tempo}: {late} ms apart");
        assert!(rms(&room) > 0.6 * rms(&cue) && rms(&room) < 1.6 * rms(&cue), "level {} beside {}", rms(&room), rms(&cue));
    }
}

#[test]
fn a_stem_effect_with_the_fader_up_is_what_it_was() {
    // The fader below the top but at rest, and brought down with the effect off: nothing goes past it.
    let run = |cmds: &[Command]| {
        let (mut c, mut h) = stems();
        go(&mut c, &mut h, 0.2, &[Volume { deck: 0, value: 0.6 }]);
        go(&mut c, &mut h, 1.0, &[Play { deck: 0 }]);
        go(&mut c, &mut h, 1.0, cmds);
        rms(&go(&mut c, &mut h, 1.0, &[Volume { deck: 0, value: 0.0 }])[2 * secs(0.1)..])
    };
    assert_eq!(run(&[]), 0.0);
    let mut off = echo(FxKind::Echo, 1);
    off.pop();
    assert_eq!(run(&off), 0.0);
}

#[test]
fn a_stem_tail_goes_through_the_eq_and_filter_and_makes_no_click() {
    for keylock in [false, true] {
        let level = |cmds: &[Command]| {
            let (mut c, mut h) = stems();
            go(&mut c, &mut h, 0.2, &[Keylock { deck: 0, on: keylock }, no_ramps()]);
            go(&mut c, &mut h, 0.1, cmds);
            go(&mut c, &mut h, 0.1, &echo(FxKind::Echo, 1));
            go(&mut c, &mut h, 3.0, &[Play { deck: 0 }]);
            let x = go(&mut c, &mut h, 1.0, &[Volume { deck: 0, value: 0.0 }]);
            let l = left(&x);
            // 440 Hz at 0.5 moves by 0.03 a sample at the most; the echo of a cut has soft edges.
            assert!(max_delta(&l) < 0.06, "keylock {keylock}, {cmds:?}: a step of {}", max_delta(&l));
            rms(&x[2 * secs(0.1)..])
        };
        let flat = level(&[]);
        for cut in [Eq { deck: 0, band: perform_engine::command::EqBand::Mid, value: 0.0 }, Filter { deck: 0, value: 1.0 }, Colour { deck: 0, value: 1.0 }] {
            let x = level(&[EqIsolator { on: true }, cut.clone()]);
            assert!(x < 0.35 * flat, "keylock {keylock}, {cut:?}: {x:.4} of {flat:.4}");
        }
    }
}

#[test]
fn noise_and_mobius_follow_the_fader() {
    for kind in [FxKind::Noise, FxKind::Mobius] {
        for loaded in [true, false] {
            let (mut c, mut h) = if loaded { deck(clicks(120.0, 0.0, 60.0)) } else { core() };
            unity_mixer(&mut h);
            go(&mut c, &mut h, 0.1, &[Volume { deck: 0, value: 1.0 }]);
            let up = rms(&go(&mut c, &mut h, 1.0, &echo(kind, 0)));
            assert!(up > 0.005, "{kind:?} loaded {loaded}: {up}");
            go(&mut c, &mut h, 0.5, &[Volume { deck: 0, value: 0.0 }]);
            let down = rms(&go(&mut c, &mut h, 1.0, &[]));
            assert!(down < 1e-6, "{kind:?} loaded {loaded} with the fader down: {down}");
        }
    }
}

#[test]
fn colour_noise_plays_on_every_empty_deck() {
    let at = |d: u8| {
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        let v = go(&mut c, &mut h, 1.0, &[ColourSelect { kind: ColourKind::Noise }, Volume { deck: d, value: 1.0 }, Colour { deck: d, value: 0.9 }]);
        go(&mut c, &mut h, 1.0, &[Colour { deck: d, value: 0.5 }]);
        assert!(rms(&go(&mut c, &mut h, 0.5, &[])) < 1e-6, "deck {d}: on after the knob is home");
        rms(&v)
    };
    let a = at(0);
    for d in 1..6 {
        let b = at(d);
        assert!(b > 0.5 * a && b < 2.0 * a, "deck {d}: {b:.4}, deck 0: {a:.4}");
    }
}

/// (headphones, master) of a controller with a master output of its own.
fn split(c: &mut Core, h: &mut CoreHandle, s: f64, cmds: &[Command]) -> (Vec<f32>, Vec<f32>) {
    for x in cmds {
        h.command(x.clone()).unwrap();
    }
    let (mut p, mut m) = (vec![0f32; 2 * secs(s)], vec![0f32; 2 * secs(s)]);
    for (p, m) in p.chunks_mut(512).zip(m.chunks_mut(512)) {
        c.render_split(p, m);
    }
    (p, m)
}

#[test]
fn the_master_knob_leaves_the_headphones_alone() {
    for limiter in [false, true] {
        let (mut c, mut h) = deck(sine(220.0, 30.0, 0.3));
        c.set_output_limiter(limiter);
        split(&mut c, &mut h, 0.5, &[Play { deck: 0 }]);
        let (p1, m1) = split(&mut c, &mut h, 0.5, &[]);
        split(&mut c, &mut h, 0.5, &[MasterVolume { value: 0.0 }]);
        let (p2, m2) = split(&mut c, &mut h, 0.5, &[]);
        assert!((rms(&p1) - rms(&p2)).abs() < 1e-3 && rms(&p1) > 0.1, "limiter {limiter}: headphones {} to {}", rms(&p1), rms(&p2));
        assert!(rms(&m1) > 0.1 && rms(&m2) == 0.0, "limiter {limiter}: room {} to {}", rms(&m1), rms(&m2));
    }
    // The master in the headphones comes exactly as late as the room's and the cue's, and no louder than the limiter lets it.
    let (mut c, mut h) = deck(clicks(120.0, 0.0, 30.0));
    c.set_output_limiter(true);
    split(&mut c, &mut h, 0.5, &[]);
    let (p, m) = split(&mut c, &mut h, 2.0, &[Play { deck: 0 }]);
    let far = p.iter().zip(&m).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
    assert!(far < 1e-5 && rms(&m) > 0.01, "at unity they are the same: {far}");
    // Cue and master of the same deck, half and half, add up to what each of them is: nothing between them is late.
    split(&mut c, &mut h, 0.5, &[Pfl { deck: 0, on: true }, CueMix { value: 0.5 }]);
    let (p, m) = split(&mut c, &mut h, 2.0, &[]);
    let k = rms(&p) / rms(&m);
    let far = p.iter().zip(&m).map(|(a, b)| (a - b * k).abs()).fold(0f32, f32::max);
    assert!(far < 0.02, "beside each other: {far}, level {k}");
}

#[test]
fn on_one_stereo_output_the_master_knob_still_works() {
    let (mut c, mut h) = deck(sine(220.0, 30.0, 0.3));
    go(&mut c, &mut h, 0.5, &[Play { deck: 0 }]);
    go(&mut c, &mut h, 0.5, &[MasterVolume { value: 0.0 }]);
    assert_eq!(rms(&go(&mut c, &mut h, 0.5, &[])), 0.0);
}

#[test]
fn loud_headphones_are_not_a_clipping_master() {
    let (mut c, mut h) = deck(sine(220.0, 60.0, 0.5));
    load(&mut h, 1, sine(223.0, 60.0, 0.9), None);
    go(&mut c, &mut h, 0.2, &[Volume { deck: 1, value: 0.0 }, Pfl { deck: 1, on: true }, Trim { deck: 1, db: 6.0, knob: false }, CueMix { value: 0.0 }]);
    let x = go(&mut c, &mut h, 4.0, &[Play { deck: 0 }, Play { deck: 1 }]);
    assert!(x.iter().fold(0f32, |a, b| a.max(b.abs())) > 0.9, "the headphones are loud");
    let m = snap(&mut h).meters;
    assert_eq!(m.limiter_events_60s, 0);
}

#[test]
fn master_effects_go_on_when_only_a_track_without_a_grid_plays() {
    let (mut c, mut h) = deck(sine(220.0, 60.0, 0.3));
    load(&mut h, 1, sine(330.0, 60.0, 0.3), None);
    go(&mut c, &mut h, 1.0, &[Play { deck: 0 }, Play { deck: 1 }, FxSelect { unit: 0, kind: FxKind::Trans }, FxChannel { unit: 0, channel: MASTER }, FxBeats { unit: 0, beats: 1.0 }, FxDepth { unit: 0, value: 1.0 }, FxOn { unit: 0, on: true }]);
    // Wherever in the beat the last deck with a grid stops, TRANS goes on opening and closing.
    for i in 0..6 {
        go(&mut c, &mut h, 1.0 + 0.09 * i as f64, &[Play { deck: 0 }]);
        go(&mut c, &mut h, 1.5, &[Pause { deck: 0 }]);
        let x = go(&mut c, &mut h, 1.0, &[]);
        let part: Vec<f32> = x.chunks(2 * secs(0.05)).map(rms).collect();
        let (lo, hi) = part.iter().fold((9f32, 0f32), |(a, b), &v| (a.min(v), b.max(v)));
        assert!(hi > 0.15 && lo < 0.05, "stop {i}: between {lo:.3} and {hi:.3}");
    }
}

#[test]
fn an_endless_knob_moves_an_effect_like_the_buttons_do() {
    // Its tail goes along and comes up there softly; two clicks at once are two channels.
    let (mut c, mut h) = deck(sine(440.0, 60.0, 0.3));
    go(&mut c, &mut h, 2.0, &[Play { deck: 0 }]);
    go(&mut c, &mut h, 1.0, &echo(FxKind::Roll, 0));
    let step = FxChannelStep { unit: 0, dir: 1, decks: 4 };
    go(&mut c, &mut h, 0.0, &[step.clone(), step.clone()]);
    let x = go(&mut c, &mut h, 0.3, &[]);
    assert!(max_delta(&left(&x)) < 0.03, "a step of {}", max_delta(&left(&x)));
    assert_eq!(snap(&mut h).fx[0].channel, 2);
    go(&mut c, &mut h, 0.3, &[step.clone(), step]);
    assert_eq!(snap(&mut h).fx[0].channel, MASTER);
}

#[test]
fn a_quick_pad_effect_lets_go() {
    let (mut c, mut h) = deck(clicks(120.0, 0.0, 200.0));
    go(&mut c, &mut h, 1.0, &[Play { deck: 0 }]);
    let pad = |kind, beats, down| FxPad { unit: 2, deck: 0, kind, beats, part: 0, down };
    for ms in [0.0, 2.0, 5.0, 10.0, 15.0, 30.0] {
        go(&mut c, &mut h, 1.0, &[pad(FxKind::Echo, 0.5, true)]);
        go(&mut c, &mut h, 0.05, &[pad(FxKind::Echo, 0.5, false)]);
        go(&mut c, &mut h, ms / 1000.0, &[pad(FxKind::Roll, 0.25, true)]);
        go(&mut c, &mut h, 1.0, &[pad(FxKind::Roll, 0.25, false)]);
        assert!(!snap(&mut h).fx[2].on, "still on after a tap of {ms} ms");
        go(&mut c, &mut h, 12.0, &[]);
    }
}

#[test]
fn helix_taken_up_again_in_its_tail_does_not_jump() {
    let (mut c, mut h) = deck(sine(220.0, 8.0, 0.3));
    go(&mut c, &mut h, 6.0, &[Play { deck: 0 }]);
    let mut on = echo(FxKind::Helix, 0);
    on[4] = FxDepth { unit: 0, value: 0.5 };
    go(&mut c, &mut h, 4.0, &on);
    go(&mut c, &mut h, 0.6, &[FxOn { unit: 0, on: false }]);
    let before = go(&mut c, &mut h, 0.05, &[]);
    let after = go(&mut c, &mut h, 0.03, &[FxOn { unit: 0, on: true }]);
    let peak = |x: &[f32]| x.iter().fold(0f32, |a, b| a.max(b.abs()));
    assert!(peak(&before) > 0.002, "the tail rings: {}", peak(&before));
    assert!(peak(&after) < 1.6 * peak(&before), "{} to {}", peak(&before), peak(&after));
}
