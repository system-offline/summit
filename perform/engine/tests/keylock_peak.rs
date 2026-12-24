//! [sound] The peak stage behind the key-lock stretcher (`peakshave`): a limited master leaves the deck no
//! louder than the file is, nothing moves in time, and without key lock nothing changes at all.
#![cfg(feature = "keylock")]
mod common;
use common::*;
use perform_engine::Command as C;

/// A "loud master": tones and noise hits, limited at 0.5 the crude way (clipped where they go over).
fn limited(secs_: f64) -> Vec<f32> {
    let n = secs(secs_);
    let mut seed = 9u32;
    (0..n)
        .flat_map(|i| {
            let t = i as f64 / SR as f64;
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let w = (seed >> 8) as f64 / (1 << 24) as f64 * 2.0 - 1.0;
            let beat = (t * 2.1).fract();
            let s = 0.5 * (2.0 * std::f64::consts::PI * 55.0 * t).sin() + 0.4 * (2.0 * std::f64::consts::PI * 311.0 * t).sin() + 0.3 * (2.0 * std::f64::consts::PI * 1244.5 * t).sin() + 0.8 * w * (-beat * 30.0).exp();
            [(0.5 * s).clamp(-0.5, 0.5) as f32; 2]
        })
        .collect()
}

fn play(keylock: bool, stage: bool, pitch: f64) -> (Vec<f32>, f64) {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    c.decks[0].keylock_peak = stage;
    load(&mut h, 0, limited(8.0), Some(126.0));
    for m in [C::Volume { deck: 0, value: 1.0 }, C::Keylock { deck: 0, on: keylock }, C::Pitch { deck: 0, value: pitch }, C::Seek { deck: 0, seconds: 1.0 }, C::Play { deck: 0 }] {
        h.command(m).unwrap();
    }
    let y = left(&render(&mut c, secs(5.0)));
    (y, snap(&mut h).decks[0].position)
}

#[test]
fn key_lock_no_longer_grows_a_limited_masters_peaks() {
    let scale = {
        // (What 0.5 in the file is at the output of this mixer.)
        let (y, _) = play(false, true, 0.0);
        y.iter().fold(0f32, |m, v| m.max(v.abs())) / 0.5
    };
    for pitch in [-0.5, 0.2, 0.4, 1.0] {
        let (old, p_old) = play(true, false, pitch);
        let (new, p_new) = play(true, true, pitch);
        let pk = |v: &[f32]| 20.0 * (v[4800..].iter().fold(0f32, |m, x| m.max(x.abs())) / (0.5 * scale)).log10();
        let r = |v: &[f32]| rms(&v[4800..]);
        println!("[sound] limited master, key lock, pitch {pitch:+}: peak against the file's {:+.2} dB without the stage, {:+.2} dB with; level {:+.3} dB", pk(&old), pk(&new), 20.0 * (r(&new) / r(&old)).log10());
        assert!(pk(&old) > 1.0, "the test signal no longer regrows: {}", pk(&old));
        assert!(pk(&new) < 0.01, "peak {} dB over the file's", pk(&new));
        assert!((r(&new) / r(&old)) > 0.9, "level lost");
        // Nothing moves in time: same reported position, and the two renders line up to the sample.
        assert_eq!(p_old, p_new);
        let lag = (-8i64..=8).map(|l| (l, (9600..old.len() - 9600).map(|i| old[i] as f64 * new[(i as i64 + l) as usize] as f64).sum::<f64>())).fold((0, f64::MIN), |a, b| if b.1 > a.1 { b } else { a });
        assert_eq!(lag.0, 0, "the stage moved the sound by {} frames", lag.0);
    }
}

#[test]
fn without_key_lock_nothing_changes() {
    for pitch in [0.0, 0.3] {
        assert!(play(false, true, pitch).0 == play(false, false, pitch).0);
    }
}
