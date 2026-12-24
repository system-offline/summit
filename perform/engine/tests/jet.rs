//! The flanger's through-zero range and the endless phaser (fx/jet.rs).
use perform_engine::fx::{Clock, FxKind, FxUnit};
use std::f64::consts::PI;

fn clock(i: usize, sr: u32) -> Clock {
    let bpf = 2.0 / sr as f64; // 120 BPM
    Clock { beat: i as f64 * bpf, bpf, bpm: 120.0, locked: true }
}
fn unit(kind: FxKind, sr: u32, beats: f64, depth: f64, param: f64) -> FxUnit {
    let mut u = FxUnit::new(0, sr);
    u.set_kind(kind);
    u.set_beats(beats);
    u.set_depth(depth);
    u.set_param(param);
    u
}
fn stereo(n: usize, mut f: impl FnMut(usize) -> f32) -> Vec<f32> {
    (0..n).flat_map(|i| [f(i); 2]).collect()
}
fn sine(hz: f64, amp: f64, n: usize, sr: u32) -> Vec<f32> {
    stereo(n, |i| (amp * (2.0 * PI * hz * i as f64 / sr as f64).sin()) as f32)
}
/// Pink-ish noise: as much in every octave, like music.
fn pink(n: usize, rms: f32) -> Vec<f32> {
    let mut r = 0x1234_5678u32;
    let mut b = [0f32; 3];
    let x = stereo(n, |_| {
        r ^= r << 13;
        r ^= r >> 17;
        r ^= r << 5;
        let w = r as f32 / u32::MAX as f32 * 2.0 - 1.0;
        b[0] = 0.99765 * b[0] + w * 0.0990460;
        b[1] = 0.96300 * b[1] + w * 0.2965164;
        b[2] = 0.57000 * b[2] + w * 1.0526913;
        b[0] + b[1] + b[2] + w * 0.1848
    });
    let k = rms / level(&x);
    x.iter().map(|v| v * k).collect()
}
fn level(x: &[f32]) -> f32 {
    (x.iter().map(|v| (v * v) as f64).sum::<f64>() / x.len().max(1) as f64).sqrt() as f32
}
fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}
fn run(u: &mut FxUnit, x: &[f32], sr: u32, block: usize) -> Vec<f32> {
    let mut y = x.to_vec();
    let mut i = 0;
    for b in y.chunks_mut(2 * block) {
        u.set_on(true);
        let n = b.len() / 2;
        u.process(b, n, clock(i, sr));
        i += n;
    }
    y
}
/// Level of a steady tone in steps of 10 ms, dB against the untouched one.
fn track(kind: FxKind, beats: f64, param: f64, hz: f64, secs: usize) -> Vec<f32> {
    let sr = 48000;
    let x = sine(hz, 0.3, sr as usize * secs, sr);
    let y = run(&mut unit(kind, sr, beats, 1.0, param), &x, sr, 256);
    y.chunks(960).zip(x.chunks(960)).map(|(y, x)| db(level(y) / level(x))).collect()
}

/// At the crossing the two copies cancel, whatever the pitch: every note falls at the same moment. Before (an ordinary
/// flanger) the low mids never do.
#[test]
fn the_jet_goes_through_zero_on_the_beat() {
    let sr = 48000;
    for p in [0.76, 1.0] {
        for hz in [600.0, 1500.0, 4000.0] {
            // 8 beats at 120 BPM = 4 s; the crossings: beats 0, 4, 8 ... = every 2 s.
            let t = track(FxKind::Flanger, 8.0, p, hz, 9);
            for at in [200, 400, 600] {
                let hole = t[at - 1..=at].iter().fold(f32::MAX, |a, &b| a.min(b));
                println!("[jet] knob {p}, {hz} Hz at {} s: {hole:.1} dB", at / 100);
                assert!(hole < -10.0 && hole > -16.0, "{hz}: {hole}");
            }
        }
        // Bass steady, level kept, mono safe.
        let bass = track(FxKind::Flanger, 8.0, p, 50.0, 8);
        assert!(bass[50..].iter().all(|v| v.abs() < 0.5), "bass moves");
        let music = pink(sr as usize * 8, 0.12);
        let y = run(&mut unit(FxKind::Flanger, sr, 8.0, 1.0, p), &music, sr, 256);
        let mono: Vec<f32> = y.chunks(2).map(|f| 0.5 * (f[0] + f[1])).collect();
        let (all, one) = (db(level(&y) / 0.12), db(level(&mono) / 0.12));
        println!("[jet] knob {p}: level {all:+.1} dB, in mono {one:+.1} dB");
        assert!(all.abs() < 1.5 && one > -2.5, "{all} {one}");
    }
}

/// The dry path is not held back: a click comes out when it went in.
#[test]
fn nothing_waits() {
    let sr = 48000;
    let mut x = vec![0f32; 2 * 48000];
    (x[2 * 20000], x[2 * 20000 + 1]) = (0.5, 0.5);
    let y = run(&mut unit(FxKind::Flanger, sr, 8.0, 1.0, 1.0), &x, sr, 128);
    let first = y.chunks(2).position(|f| f[0].abs() > 0.05).unwrap();
    assert!((20000..=20004).contains(&first), "{first}");
}

/// The notches go one way for ever: rising ones pass a low note first and a high one later, falling ones the other way.
#[test]
fn the_endless_phaser_rises_or_falls() {
    for beats in [8.0, -8.0] {
        let notes = [500.0, 700.0, 1000.0, 1400.0];
        let t: Vec<Vec<f32>> = notes.iter().map(|&hz| track(FxKind::EndlessPhaser, beats, 0.0, hz, 13)).collect();
        // When (within a cycle, 4 s) each is at its lowest, from the second cycle on.
        let low: Vec<usize> = t.iter().map(|t| (400..800).min_by(|&a, &b| t[a].total_cmp(&t[b])).unwrap()).collect();
        let deep: Vec<f32> = t.iter().zip(&low).map(|(t, &i)| t[i]).collect();
        let again: Vec<f32> = t.iter().zip(&low).map(|(t, &i)| t[i + 400] - t[i]).collect();
        println!("[endless] {beats}: lowest at {low:?}, {deep:.1?} dB, a cycle later {again:.1?} dB");
        for w in low.windows(2) {
            let step = (w[1] as i64 - w[0] as i64).rem_euclid(400);
            assert!(if beats > 0.0 { (5..200).contains(&step) } else { (200..395).contains(&step) }, "{beats}: {low:?}");
        }
        assert!(deep.iter().all(|&d| d < -12.0), "{deep:?}");
    }
    let bass = track(FxKind::EndlessPhaser, 8.0, 0.5, 50.0, 8);
    assert!(bass[50..].iter().all(|v| v.abs() < 0.7), "bass moves");
    let music = pink(48000 * 8, 0.12);
    for d in [0.25, 0.5, 1.0] {
        let y = run(&mut unit(FxKind::EndlessPhaser, 48000, 8.0, d, 0.5), &music, 48000, 256);
        let l = db(level(&y) / 0.12);
        println!("[endless] depth {d}: level {l:+.1} dB");
        assert!(l.abs() < 1.5, "{l}");
    }
}

/// Same sound in any block, tame at any setting and rate, and cheap.
#[test]
fn steady_and_tame() {
    for (kind, p) in [(FxKind::Flanger, 0.9), (FxKind::EndlessPhaser, 0.5)] {
        let music = pink(48000, 0.12);
        let a = run(&mut unit(kind, 48000, 4.0, 0.8, p), &music, 48000, 512);
        let b = run(&mut unit(kind, 48000, 4.0, 0.8, p), &music, 48000, 37);
        let off = a.iter().zip(&b).fold(0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(off < 2e-3, "{kind:?}: {off}");
        for sr in [44100, 48000, 96000] {
            let mut u = unit(kind, sr, 0.0625, 1.0, 1.0);
            let loud: Vec<f32> = pink(sr as usize * 2, 0.9);
            let mut y = loud.clone();
            for (k, b) in y.chunks_mut(2 * 333).enumerate() {
                u.set_on(k % 7 != 0);
                u.set_depth((k % 3) as f64 * 0.5);
                u.set_param((k % 5) as f64 * 0.25);
                u.set_beats([0.0625, -16.0, 64.0][k % 3]);
                let n = b.len() / 2;
                u.process(b, n, clock(k * 333, sr));
            }
            let top = y.iter().fold(0f32, |m, v| m.max(v.abs()));
            assert!(top.is_finite() && top < 15.0, "{kind:?} {sr}: {top}");
        }
        let music = pink(48000 * 10, 0.12);
        let mut u = unit(kind, 48000, 8.0, 0.8, p);
        let t = std::time::Instant::now();
        std::hint::black_box(run(&mut u, &music, 48000, 256));
        println!("[cpu] {kind:?}: {:.2} % of a core", t.elapsed().as_secs_f64() * 10.0);
    }
}
