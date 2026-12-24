//! [fx] Space and Dub Echo after the fader (`Core::colour_out`): the tail outlives the channel fader, the crossfader and an
//! eject; the headphone cue hears what it did; nothing changes at the centre.
mod common;
use common::*;
use perform_engine::command::XfSide;
use perform_engine::core::{Core, CoreHandle};
use perform_engine::fx::{ColourKind, FxKind};
use perform_engine::Command as C;

const BPM: f64 = 128.0;
const TAILS: [ColourKind; 2] = [ColourKind::DubEcho, ColourKind::Space];

/// Beats of a 440 Hz tone, 8 to the bar.
fn music(len: f64) -> Vec<f32> {
    let step = 30.0 / BPM * SR as f64;
    let mut v = Vec::with_capacity(2 * secs(len));
    for i in 0..secs(len) {
        let at = (i as f64 % step) as f32 / SR as f32;
        let e = (at / 0.004).min(1.0) * (-at / 0.07).exp();
        let s = 0.4 * e * (2.0 * std::f32::consts::PI * 440.0 * (i as f32 / SR as f32 % 1.0)).sin();
        v.extend([s, s]);
    }
    v
}
fn rig(kind: ColourKind, deck: u8, knob: f64) -> (Core, CoreHandle) {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, deck, music(20.0), Some(BPM));
    render(&mut c, 256);
    for m in [C::Volume { deck, value: 1.0 }, C::ColourSelect { kind }, C::Colour { deck, value: knob }, C::Play { deck }] {
        h.command(m).unwrap();
    }
    render(&mut c, secs(4.0) / 256 * 256);
    (c, h)
}
fn go(c: &mut Core, h: &mut CoreHandle, m: &[C], s: f64) -> Vec<f32> {
    m.iter().for_each(|m| h.command(m.clone()).unwrap());
    render(c, secs(s) / 256 * 256)
}
fn db(y: &[f32]) -> f64 {
    20.0 * (rms(&left(y)) as f64).max(1e-9).log10()
}
/// Largest fourth difference (dBFS): a click.
fn rough(y: &[f32]) -> f64 {
    let m = left(y).windows(5).map(|w| ((w[0] + w[4] - 4.0 * (w[1] + w[3]) + 6.0 * w[2]) / 16.0).abs()).fold(1e-12f32, f32::max);
    20.0 * (m as f64).log10()
}

#[test]
fn the_tail_outlives_the_fader_the_crossfader_and_the_track() {
    for kind in TAILS {
        for knob in [0.1, 0.9] {
            // What the tail is when only the track stops: that is what the fader has to leave.
            let (mut c, mut h) = rig(kind, 0, knob);
            let on = go(&mut c, &mut h, &[], 0.4);
            let want = go(&mut c, &mut h, &[C::Pause { deck: 0 }], 2.0);
            let from = 2 * secs(0.2);
            let want = db(&want[from..]);
            for (name, m) in [
                ("fader", vec![C::Volume { deck: 0, value: 0.0 }]),
                ("crossfader", vec![C::CrossfaderAssign { deck: 0, side: XfSide::A }, C::Crossfader { value: 1.0 }]),
                ("fader, then ejected", vec![C::Volume { deck: 0, value: 0.0 }, C::Eject { deck: 0 }]),
            ] {
                let (mut c, mut h) = rig(kind, 0, knob);
                let out = go(&mut c, &mut h, &m, 2.0);
                let got = db(&out[from..]);
                println!("[tail] {kind:?} {knob} {name}: track {:.1}, tail {got:.1} dB (track stopped: {want:.1}), roughest {:.1} against {:.1}", db(&on), rough(&out), rough(&on));
                // (A stop and a closing fader don't end on the same sample of the tone: a room makes 3 dB of that.)
                assert!((got - want).abs() < 3.5, "{kind:?} {knob} {name}: {got} dB, {want} wanted");
                assert!(rough(&out) < rough(&on).max(-60.0) + 3.0, "{kind:?} {name}: click");
                // The dry sound is gone: turning the colour knob back leaves only silence in the end.
                let end = go(&mut c, &mut h, &[C::Colour { deck: 0, value: 0.5 }], 30.0);
                assert!(db(&end[end.len() - 2 * secs(0.5)..]) < -100.0, "{kind:?} {name}: still there");
            }
        }
    }
}

#[test]
fn nothing_goes_in_with_the_fader_down() {
    for kind in TAILS {
        let (mut c, mut h) = rig(kind, 0, 0.5);
        go(&mut c, &mut h, &[C::Volume { deck: 0, value: 0.0 }], 0.5);
        let out = go(&mut c, &mut h, &[C::Colour { deck: 0, value: 0.9 }], 3.0);
        assert!(out.iter().all(|x| *x == 0.0), "{kind:?}: heard under a closed fader");
    }
}

#[test]
fn a_new_track_on_the_deck_does_not_touch_the_tail() {
    // Decks 1 and 3 (3 isn't even rendered while empty). Another tempo comes in under the closed fader.
    for deck in [0u8, 2] {
        let play = |other: bool| {
            let (mut c, mut h) = rig(ColourKind::DubEcho, deck, 0.9);
            go(&mut c, &mut h, &[C::Volume { deck, value: 0.0 }, C::Eject { deck }], 0.3);
            if other {
                load(&mut h, deck, music(20.0), Some(93.0));
                h.command(C::Play { deck }).unwrap();
            }
            render(&mut c, secs(2.0))
        };
        let (a, b) = (play(false), play(true));
        assert!(db(&a) > -50.0, "deck {deck}: no tail after eject ({:.1})", db(&a));
        let d: Vec<f32> = a.iter().zip(&b).map(|(a, b)| a - b).collect();
        assert!(db(&d) < db(&a) - 60.0, "deck {deck}: {:.1} dB of change on {:.1}", db(&d), db(&a));
    }
}

#[test]
fn an_ejected_decks_tail_ends() {
    let (mut c, mut h) = rig(ColourKind::DubEcho, 2, 0.9);
    go(&mut c, &mut h, &[C::Eject { deck: 2 }], 40.0);
    // The next track, fader up, colour knob back: only the track, from its first sample.
    let (mut c2, mut h2) = core();
    unity_mixer(&mut h2);
    for (c, h) in [(&mut c, &mut h), (&mut c2, &mut h2)] {
        go(c, h, &[C::Colour { deck: 2, value: 0.5 }, C::Volume { deck: 2, value: 1.0 }], 0.5);
        load(h, 2, music(5.0), Some(BPM));
        render(c, 256);
    }
    let a = go(&mut c, &mut h, &[C::Play { deck: 2 }], 2.0);
    let b = go(&mut c2, &mut h2, &[C::ColourSelect { kind: ColourKind::DubEcho }, C::Play { deck: 2 }], 2.0);
    let d: Vec<f32> = a.iter().zip(&b).map(|(a, b)| a - b).collect();
    assert!(db(&a) > -40.0 && db(&d) < -90.0, "{:.1} dB of the old track", db(&d));
}

#[test]
fn the_cue_hears_the_effect_with_the_fader_down() {
    // Headphones on cue only: fader up or down is the same sound, sample for sample.
    for kind in TAILS {
        let cue = |vol: f64| {
            let (mut c, mut h) = rig(kind, 0, 0.8);
            go(&mut c, &mut h, &[C::Pfl { deck: 0, on: true }, C::CueMix { value: 0.0 }, C::Volume { deck: 0, value: vol }], 0.5);
            render(&mut c, secs(1.0))
        };
        let (a, b) = (cue(1.0), cue(0.0));
        assert!(db(&a) > -40.0);
        assert_eq!(a, b, "{kind:?}: the cue followed the fader");
    }
}

#[test]
fn centre_is_untouched_and_changes_do_not_click() {
    let (mut c, mut h) = rig(ColourKind::Filter, 0, 0.5);
    let plain = go(&mut c, &mut h, &[C::Volume { deck: 0, value: 0.7 }], 1.0);
    for kind in TAILS {
        let (mut c, mut h) = rig(kind, 0, 0.5);
        assert_eq!(plain, go(&mut c, &mut h, &[C::Volume { deck: 0, value: 0.7 }], 1.0), "{kind:?} at the centre");
        // From one effect to another and back, fader half way, and a Beat FX behind them.
        for other in [ColourKind::Filter, ColourKind::Sweep, ColourKind::Smash, ColourKind::Off, ColourKind::Space, ColourKind::DubEcho] {
            let (mut c, mut h) = rig(kind, 0, 0.8);
            let base = go(&mut c, &mut h, &[C::Volume { deck: 0, value: 0.6 }, C::FxSelect { unit: 0, kind: FxKind::Echo }, C::FxChannel { unit: 0, channel: 0 }, C::FxOn { unit: 0, on: true }], 1.0);
            let y = go(&mut c, &mut h, &[C::ColourSelect { kind: other }], 1.0);
            let z = go(&mut c, &mut h, &[C::ColourSelect { kind }], 0.7);
            let v = go(&mut c, &mut h, &[C::Volume { deck: 0, value: 0.0 }], 0.3);
            let r = [rough(&base), rough(&y), rough(&z), rough(&v)];
            println!("[click] {kind:?} to {other:?}: {r:.1?}");
            assert!(r[1..].iter().all(|x| *x < r[0].max(-60.0) + 6.0), "{kind:?} to {other:?}: {r:.1?}");
        }
    }
}

/// Not a test: what it costs (`--ignored --nocapture`).
#[test]
#[ignore]
fn cost() {
    for (kind, knob) in [(ColourKind::Space, 0.5), (ColourKind::Space, 0.8), (ColourKind::DubEcho, 0.8)] {
        let (mut c, mut h) = rig(kind, 0, knob);
        let mut best = f64::MAX;
        for _ in 0..12 {
            h.command(C::Seek { deck: 0, seconds: 1.0 }).unwrap();
            let t = std::time::Instant::now();
            std::hint::black_box(render(&mut c, 48000));
            best = best.min(t.elapsed().as_secs_f64() * SR as f64 / 48000.0);
        }
        println!("[cost] {kind:?} {knob}: {:.2} % of a core, one deck and the mixer", 100.0 * best);
    }
}
