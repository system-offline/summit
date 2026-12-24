//! Effects on, off, on again and switched while they run, under low tones: the click is what appears
//! above them (4th difference; the tones themselves are below -130 dBFS there).
mod common;
use common::*;
use perform_engine::fx::{ColourKind, FxKind};
use perform_engine::Command as C;

fn hf(y: &[f32]) -> f64 {
    let v = left(y);
    let m = v.windows(5).map(|w| ((w[0] + w[4] - 4.0 * (w[1] + w[3]) + 6.0 * w[2]) / 16.0).abs()).fold(1e-12f32, f32::max);
    20.0 * (m as f64).log10()
}

fn rig() -> (perform_engine::core::Core, perform_engine::core::CoreHandle) {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    for d in 0..6u8 {
        load(&mut h, d, sine(61.0 + 23.7 * d as f64, 14.0, 0.14), Some(120.0));
        h.command(C::Volume { deck: d, value: 1.0 }).unwrap();
        h.command(C::Keylock { deck: d, on: false }).unwrap();
    }
    render(&mut c, 4096);
    (0..6).for_each(|d| h.command(C::Play { deck: d }).unwrap());
    render(&mut c, 256 * 200);
    (c, h)
}

#[test]
fn beat_fx() {
    let mut bad = vec![];
    for kind in FxKind::ALL {
        if kind == FxKind::Noise {
            continue; // is noise
        }
        let (mut c, mut h) = rig();
        for m in [C::FxSelect { unit: 0, kind }, C::FxChannel { unit: 0, channel: 255 }, C::FxBeats { unit: 0, beats: 0.5 }, C::FxDepth { unit: 0, value: 0.8 }] {
            h.command(m).unwrap();
        }
        render(&mut c, 256 * 100);
        let mut step = |h: &mut perform_engine::core::CoreHandle, m: C, blocks: usize| {
            h.command(m).unwrap();
            hf(&render(&mut c, 256 * blocks))
        };
        let on = step(&mut h, C::FxOn { unit: 0, on: true }, 250);
        let off = step(&mut h, C::FxOn { unit: 0, on: false }, 60);
        let again = step(&mut h, C::FxOn { unit: 0, on: true }, 150);
        let other = if kind == FxKind::Flanger { FxKind::Pitch } else { FxKind::Flanger };
        let to = step(&mut h, C::FxSelect { unit: 0, kind: other }, 100);
        let back = step(&mut h, C::FxSelect { unit: 0, kind }, 150);
        println!("[click] {kind:?}: on {on:.1}, off {off:.1}, on again {again:.1}, switched {to:.1}, back {back:.1} dBFS");
        if [on, off, again, to, back].iter().any(|&x| x > -55.0) {
            bad.push(kind);
        }
    }
    assert!(bad.is_empty(), "clicks: {bad:?}");
}

#[test]
fn colour_fx() {
    let mut bad = vec![];
    for kind in [ColourKind::Filter, ColourKind::Space, ColourKind::DubEcho, ColourKind::Sweep, ColourKind::Pitch] {
        for (a, b) in [(0.2, 0.8), (0.8, 0.2)] {
            let (mut c, mut h) = rig();
            h.command(C::ColourSelect { kind }).unwrap();
            render(&mut c, 256 * 50);
            let mut set = |v: f64| {
                (0..6).for_each(|d| h.command(C::Colour { deck: d, value: v }).unwrap());
                hf(&render(&mut c, 256 * 100))
            };
            let r = [set(a), set(0.5), set(a), set(b), set(0.5)];
            println!("[click] colour {kind:?} {a}: on {:.1}, off {:.1}, on again {:.1}, knob thrown across {:.1}, off {:.1} dBFS", r[0], r[1], r[2], r[3], r[4]);
            // (A knob thrown from side to side at once sweeps the effect through its centre in 1 ms.)
            if r.iter().any(|&x| x > -45.0) {
                bad.push((kind, a));
            }
        }
    }
    assert!(bad.is_empty(), "clicks: {bad:?}");
}
