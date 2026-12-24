//! [full] Pump, step gate, reverb freeze and the filter's characters (fx/pump.rs, fx/reverb.rs, djfilter.rs).
mod common;
use perform_engine::core::{Core, CoreHandle};
use perform_engine::djfilter::{Character, DjFilter, Shape};
use perform_engine::fx::pump::PATTERNS;
use perform_engine::fx::{Clock, FxKind, FxUnit, MASTER};
use perform_engine::Command as C;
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
fn pink(n: usize, rms: f32, seed: u32) -> Vec<f32> {
    let mut r = seed;
    let mut white = move || {
        r ^= r << 13;
        r ^= r >> 17;
        r ^= r << 5;
        r as f32 / u32::MAX as f32 * 2.0 - 1.0
    };
    let mut b = [0f32; 3];
    let x = stereo(n, |_| {
        let w = white();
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
/// From frame `at` of the clock, in blocks of `block`.
fn run_at(u: &mut FxUnit, x: &[f32], sr: u32, block: usize, at: usize) -> Vec<f32> {
    let mut y = x.to_vec();
    let mut i = at;
    for b in y.chunks_mut(2 * block) {
        let n = b.len() / 2;
        u.process(b, n, clock(i, sr));
        i += n;
    }
    y
}
fn run(u: &mut FxUnit, x: &[f32], sr: u32, block: usize) -> Vec<f32> {
    u.set_on(true);
    run_at(u, x, sr, block, 0)
}
/// The largest 4th difference: a click in smooth music.
fn click(x: &[f32]) -> f32 {
    let l: Vec<f32> = x.iter().step_by(2).copied().collect();
    db(l.windows(5).map(|w| ((w[0] + w[4] - 4.0 * (w[1] + w[3]) + 6.0 * w[2]) / 16.0).abs()).fold(0.0, f32::max))
}
/// Level (dB) of `ms` from `at_ms`.
fn at(y: &[f32], sr: u32, at_ms: f64, ms: f64) -> f32 {
    let (a, n) = ((at_ms * 0.001 * sr as f64) as usize, (ms * 0.001 * sr as f64) as usize);
    db(level(&y[2 * a..2 * (a + n)]))
}

// ------------------------------------------------------------------ pump

/// Down just after the beat, back up before the next one, quicker at first: a sidechain, not a tremolo. The bass
/// goes past it, unless only the LOW range is chosen.
#[test]
fn pump_ducks_on_the_beat_and_keeps_the_bass() {
    for sr in [44_100u32, 48_000, 96_000] {
        let n = 4 * sr as usize;
        let x = sine(1000.0, 0.5, n, sr);
        let dry = db(0.5 / 2f32.sqrt());
        // (Beat 4 starts at 2000 ms: a beat is 500 ms.)
        let mut lv = vec![];
        for shape in [0.0, 0.5, 1.0] {
            let y = run(&mut unit(FxKind::Pump, sr, 1.0, 1.0, shape), &x, sr, 256);
            let p: Vec<f32> = [0.0, 6.0, 60.0, 125.0, 250.0, 400.0, 485.0].iter().map(|t| at(&y, sr, 2000.0 + t, if *t < 10.0 { 2.0 } else { 4.0 }) - dry).collect();
            println!("[pump] {sr} shape {shape}: at 0/6/60/125/250/400/485 ms {p:.1?} dB");
            assert!(p[0] > -1.5, "the click of the kick must get through: {}", p[0]);
            assert!(p[1] < -25.0, "not down by 6 ms: {}", p[1]);
            assert!(p[3] > p[2] && p[4] > p[3] - 0.1, "it must swell back");
            lv.push(p);
        }
        // Tight is back by a quarter of the beat; as made by 400 ms; lazy only just (still coming up at 400 ms).
        assert!(lv[0][4] > -0.1 && lv[1][5] > -0.3 && lv[2][4] < -3.0 && lv[2][5] < -0.5 && lv[2][6] > -0.5, "{lv:?}");
        // Halfway through the swell it has done well over half of the way (in level): quick first, then easing in.
        assert!(lv[1][3] > -9.0 && lv[1][3] < -3.0, "as made at 125 ms: {}", lv[1][3]);
        // Half the depth: about half the level down at the bottom.
        let y = run(&mut unit(FxKind::Pump, sr, 1.0, 0.5, 0.5), &x, sr, 256);
        let d = at(&y, sr, 2008.0, 4.0) - dry;
        assert!((-13.5..-10.5).contains(&d), "depth 0.5: {d}");
        // The bass.
        let low = sine(55.0, 0.5, n, sr);
        let y = run(&mut unit(FxKind::Pump, sr, 1.0, 1.0, 0.5), &low, sr, 256);
        let kept = (0..25).map(|k| at(&y, sr, 2000.0 + 20.0 * k as f64, 20.0) - dry).fold(0f32, f32::min);
        let mut u = unit(FxKind::Pump, sr, 1.0, 1.0, 0.5);
        u.set_bands(1);
        let y = run(&mut u, &low, sr, 256);
        let ducked = at(&y, sr, 2010.0, 20.0) - dry;
        println!("[pump] {sr}: 55 Hz at its lowest {kept:.2} dB; with only LOW chosen {ducked:.1} dB");
        assert!(kept > -1.0 && ducked < -20.0);
    }
}

#[test]
fn pump_and_gate_never_click_and_stay_tame() {
    for sr in [44_100u32, 48_000, 96_000] {
        let n = 6 * sr as usize;
        for kind in [FxKind::Pump, FxKind::Gate] {
            // Smooth music (a low and a middle tone), everything thrown about, odd blocks.
            let x: Vec<f32> = sine(90.0, 0.4, n, sr).iter().zip(sine(440.0, 0.3, n, sr)).map(|(a, b)| a + b).collect();
            let calm = click(&x);
            let mut u = unit(kind, sr, 1.0, 1.0, 0.5);
            let mut y = x.clone();
            let (mut i, mut k) = (0usize, 0usize);
            while i < n {
                let m = [1, 7, 64, 333, 2048, 256][k % 6].min(n - i);
                match k % 97 {
                    3 => u.set_on(false),
                    9 => u.set_on(true),
                    20 => u.set_param([0.0, 1.0, 0.5][k / 97 % 3]),
                    31 => u.set_depth([1.0, 0.0, 0.7][k / 97 % 3]),
                    44 => u.set_beats([0.5, 4.0, 1.0, 2.0][k / 97 % 4]),
                    52 => u.set_steps(PATTERNS[k / 97 % 6].1),
                    60 => u.set_bands([1, 7, 6, 4][k / 97 % 4]),
                    _ => {}
                }
                if k == 0 {
                    u.set_on(true);
                }
                // (A seek now and then.)
                let jump = if k % 211 == 210 { 12345 } else { 0 };
                u.process(&mut y[2 * i..2 * (i + m)], m, clock(i + jump, sr));
                i += m;
                k += 1;
            }
            let peak = y.iter().fold(0f32, |m, v| m.max(v.abs()));
            println!("[pump] {kind:?} {sr}: click {:.1} dB (the tones alone {calm:.1}), peak {peak:.2}", click(&y));
            assert!(y.iter().all(|v| v.is_finite()) && peak < 0.9);
            assert!(click(&y) < (calm + 12.0).max(if kind == FxKind::Gate { -50.0 } else { -58.0 }), "{kind:?} {sr} clicks: {} against {calm}", click(&y));
        }
    }
}

#[test]
fn pump_and_gate_leave_the_sound_alone_when_off_or_at_zero() {
    let x = pink(48000, 0.2, 7);
    for kind in [FxKind::Pump, FxKind::Gate] {
        let mut u = unit(kind, 48000, 1.0, 1.0, 0.5);
        let y = run_at(&mut u, &x, 48000, 256, 0);
        assert!(x.iter().zip(&y).all(|(a, b)| a.to_bits() == b.to_bits()), "{kind:?} off");
        // (Once the knob has got to 0.)
        let mut u = unit(kind, 48000, 1.0, 0.0, 0.5);
        run(&mut u, &x, 48000, 256);
        let y = run_at(&mut u, &x, 48000, 256, 48000);
        assert!(x.iter().zip(&y).all(|(a, b)| a.to_bits() == b.to_bits()), "{kind:?} at depth 0");
    }
}

// ------------------------------------------------------------------ step gate

/// Eight steps over the beat value; a set bit is an open step; LENGTH is how long it stays open, and all the way up
/// neighbours are one note.
#[test]
fn gate_plays_its_pattern() {
    for sr in [44_100u32, 48_000, 96_000] {
        let x = sine(1000.0, 0.5, 4 * sr as usize, sr);
        let dry = db(0.5 / 2f32.sqrt());
        for (name, pattern) in PATTERNS {
            let mut u = unit(FxKind::Gate, sr, 2.0, 1.0, 0.5);
            u.set_steps(pattern);
            let y = run(&mut u, &x, sr, 256);
            // 2 beats = 1000 ms: a step is 125 ms. The third round, each step early (20 ms in) and late (100 ms in).
            let got: Vec<(f32, f32)> = (0..8).map(|i| (at(&y, sr, 2000.0 + 125.0 * i as f64 + 20.0, 20.0) - dry, at(&y, sr, 2000.0 + 125.0 * i as f64 + 95.0, 15.0) - dry)).collect();
            for (i, g) in got.iter().enumerate() {
                let open = pattern >> i & 1 != 0;
                assert!(if open { g.0 > -0.1 } else { g.0 < -60.0 }, "{name} step {}: {} dB", i + 1, g.0);
                assert!(g.1 < -60.0, "{name} step {} is still open late (LENGTH 0.5): {} dB", i + 1, g.1);
            }
        }
        // LENGTH all the way up: steps 1 and 2 of 0b0011 are one note, and it ends with step 2.
        let mut u = unit(FxKind::Gate, sr, 2.0, 1.0, 1.0);
        u.set_steps(0b0011);
        let y = run(&mut u, &x, sr, 256);
        let seam = (0..10).map(|k| at(&y, sr, 2100.0 + 5.0 * k as f64, 5.0) - dry).fold(0f32, f32::min);
        assert!(seam > -0.1 && at(&y, sr, 2270.0, 20.0) - dry < -60.0, "tie: {seam} dB at the seam");
        // Half the depth: the shut steps are a quarter as loud.
        let mut u = unit(FxKind::Gate, sr, 2.0, 0.5, 0.5);
        u.set_steps(0b0101_0101);
        let y = run(&mut u, &x, sr, 256);
        let shut = at(&y, sr, 2000.0 + 125.0 + 40.0, 40.0) - dry;
        assert!((shut + 12.0).abs() < 0.5, "{shut}");
    }
}

// ------------------------------------------------------------------ reverb freeze

/// Level of `y` in three ranges (under 400 Hz, between, over 3 kHz), dB.
fn ranges(y: &[f32], sr: u32) -> [f32; 3] {
    let (a, b) = (1.0 - (-2.0 * PI as f32 * 400.0 / sr as f32).exp(), 1.0 - (-2.0 * PI as f32 * 3000.0 / sr as f32).exp());
    let (mut lo, mut mid) = (0f32, 0f32);
    let mut e = [0f64; 3];
    for v in y.iter().step_by(2) {
        lo += a * (v - lo);
        mid += b * (v - mid);
        e[0] += (lo * lo) as f64;
        e[1] += ((mid - lo) * (mid - lo)) as f64;
        e[2] += ((v - mid) * (v - mid)) as f64;
    }
    e.map(|e| 10.0 * (e / (y.len() / 2) as f64).max(1e-18).log10() as f32)
}

/// Held, the tail stands for a minute at the level and the colour it had, nothing new gets in, and it is not a
/// ringing tone; let go, it dies like any tail.
#[test]
fn freeze_holds_the_tail_steady_for_a_minute() {
    for sr in [44_100u32, 48_000, 96_000] {
        let s = sr as usize;
        let mut u = unit(FxKind::Reverb, sr, 4.0, 0.7, 0.5); // 2 s of decay
        let music = pink(3 * s, 0.2, 99);
        run(&mut u, &music, sr, 256);
        u.set_freeze(true);
        assert!(u.frozen());
        // What plays under it from a moment later on: a loud tone, whose pitch would show in the pad.
        run_at(&mut u, &music[..2 * s / 10], sr, 256, 3 * s);
        let other = sine(1234.0, 0.5, 62 * s, sr);
        let y = run_at(&mut u, &other, sr, 256, 3 * s + s / 10);
        let wet: Vec<f32> = y.iter().zip(&other).map(|(y, x)| y - x).collect();
        let lv: Vec<f32> = (0..30).map(|k| db(level(&wet[2 * (1 + 2 * k) * s..2 * (3 + 2 * k) * s]))).collect();
        let (lo, hi) = (lv.iter().cloned().fold(f32::MAX, f32::min), lv.iter().cloned().fold(f32::MIN, f32::max));
        let (first, last) = (ranges(&wet[2 * s..2 * 5 * s], sr), ranges(&wet[2 * 57 * s..2 * 61 * s], sr));
        // The tone under it: how much of the pad's level sits within 2 Hz of it.
        let seg = &wet[2 * 20 * s..2 * 24 * s];
        let (mut re, mut im) = (0f64, 0f64);
        for (i, v) in seg.iter().step_by(2).enumerate() {
            let w = 2.0 * PI * 1234.0 * i as f64 / sr as f64;
            re += *v as f64 * w.cos();
            im += *v as f64 * w.sin();
        }
        let leak = db((2.0 * (re * re + im * im).sqrt() / (seg.len() / 2) as f64) as f32 / 2f32.sqrt()) - db(level(seg));
        // A ringing pad is a few loud partials: the loudest 2 ms against the whole.
        let crest = db(seg.iter().fold(0f32, |m, v| m.max(v.abs()))) - db(level(seg));
        println!("[freeze] {sr}: pad {:.1} dB, over 60 s between {lo:.2} and {hi:.2}; low/mid/high first 4 s {first:.1?}, last 4 s {last:.1?}; the tone under it {leak:.1} dB; crest {crest:.1} dB", lv[0]);
        assert!(lv[0] > -45.0, "nothing held: {}", lv[0]);
        assert!(hi - lo < 1.0, "the level moves by {} dB", hi - lo);
        assert!(first.iter().zip(&last).all(|(a, b)| (a - b).abs() < 1.0), "the colour drifts: {first:?} to {last:?}");
        assert!(leak < -25.0, "the track gets into the pad: {leak}");
        assert!((8.0..16.0).contains(&crest), "crest {crest} dB (noise: about 12)");
        // LEVEL/DEPTH is the pad's volume.
        u.set_depth(0.35);
        let y = run_at(&mut u, &other[..2 * 2 * s], sr, 256, 65 * s);
        let half: Vec<f32> = y.iter().zip(&other).map(|(y, x)| y - x).collect();
        assert!((db(level(&half[2 * s..])) - lv[29] + 6.0).abs() < 1.5);
        // Let go (the unit long off): gone like a 2 s tail, to nothing.
        u.set_on(false);
        u.set_freeze(false);
        let silence = vec![0f32; 2 * 6 * s];
        let y = run_at(&mut u, &silence, sr, 256, 67 * s);
        let (a, b) = (db(level(&y[2 * s / 2..2 * s])), db(level(&y[2 * 3 * s / 2..2 * 2 * s])));
        println!("[freeze] {sr}: let go: {a:.1} dB after 0.5 to 1 s, {b:.1} after 1.5 to 2 s");
        assert!((20.0..42.0).contains(&(a - b)), "falls {} dB a second (30 asked)", a - b);
        assert!(y[y.len() - 2 * s..].iter().all(|v| *v == 0.0) && !u.wants_process(), "never ends");
    }
}

#[test]
fn freeze_goes_in_and_out_without_a_click_and_only_on_reverb() {
    let sr = 48_000u32;
    let s = sr as usize;
    // A low tone in the room: the smoothest thing a click could show in.
    let x = sine(220.0, 0.4, 6 * s, sr);
    let mut u = unit(FxKind::Reverb, sr, 4.0, 1.0, 0.5);
    u.set_bands(7);
    let calm = click(&run(&mut u, &x, sr, 256)[2 * s..]);
    let mut u = unit(FxKind::Reverb, sr, 4.0, 1.0, 0.5);
    u.set_on(true);
    let mut y = x.clone();
    for (k, b) in y.chunks_mut(2 * 199).enumerate() {
        if k % 40 == 20 {
            u.set_freeze(k % 80 == 20);
        }
        u.process(b, b.len() / 2, clock(k * 199, sr));
    }
    println!("[freeze] click {:.1} dB pressing and letting go, {calm:.1} without", click(&y[2 * s..]));
    assert!(click(&y[2 * s..]) < -66.0);
    // Another effect chosen: nothing happens, now or when the reverb comes back.
    let x = pink(2 * s, 0.2, 5);
    // (Spiral: Echo, Ping Pong and Delay have a freeze of their own now, `tails_out.rs`.)
    let mut plain = unit(FxKind::Spiral, sr, 0.5, 0.7, 0.5);
    let want = run(&mut plain, &x, sr, 256);
    let mut u = unit(FxKind::Spiral, sr, 0.5, 0.7, 0.5);
    u.set_on(true);
    u.set_freeze(true);
    assert!(!u.frozen());
    let got = run(&mut u, &x, sr, 256);
    assert!(want.iter().zip(&got).all(|(a, b)| a.to_bits() == b.to_bits()));
    // Nothing ringing: nothing to hold.
    let mut u = unit(FxKind::Reverb, sr, 4.0, 0.7, 0.5);
    u.set_freeze(true);
    assert!(!u.frozen());
    // Frozen, and another effect is chosen: it lets go.
    let mut u = unit(FxKind::Reverb, sr, 4.0, 0.7, 0.5);
    run(&mut u, &x, sr, 256);
    u.set_freeze(true);
    u.set_kind(FxKind::Echo);
    run(&mut u, &x, sr, 256);
    assert!(!u.frozen());
}

fn go(c: &mut Core, h: &mut CoreHandle, m: &[C], s: f64) -> Vec<f32> {
    m.iter().for_each(|m| h.command(m.clone()).unwrap());
    common::render(c, common::secs(s) / 256 * 256)
}

/// In the mixer: the pad stays while the fader comes down, the track is thrown out and another one is loaded.
#[test]
fn the_frozen_pad_outlives_the_fader_and_the_track() {
    for channel in [0u8, MASTER] {
        let (mut c, mut h) = common::core();
        common::unity_mixer(&mut h);
        let music: Vec<f32> = pink(common::secs(20.0), 0.2, 3);
        common::load(&mut h, 0, music.clone(), Some(128.0));
        common::render(&mut c, 256);
        let setup = [
            C::Volume { deck: 0, value: 1.0 },
            C::FxSelect { unit: 0, kind: FxKind::Reverb },
            C::FxChannel { unit: 0, channel },
            C::FxDepth { unit: 0, value: 0.7 },
            C::FxOn { unit: 0, on: true },
            C::Play { deck: 0 },
        ];
        go(&mut c, &mut h, &setup, 3.0);
        let l = |y: &[f32]| db(level(y));
        go(&mut c, &mut h, &[C::FxFreeze { unit: 0, on: true }, C::Volume { deck: 0, value: 0.0 }], 1.0);
        let held = l(&go(&mut c, &mut h, &[], 2.0));
        let ejected = l(&go(&mut c, &mut h, &[C::Eject { deck: 0 }], 2.0));
        common::load(&mut h, 0, common::sine(300.0, 20.0, 0.3), Some(100.0));
        let swapped = l(&go(&mut c, &mut h, &[C::Play { deck: 0 }], 4.0));
        let off = l(&go(&mut c, &mut h, &[C::FxOn { unit: 0, on: false }], 4.0));
        go(&mut c, &mut h, &[C::FxFreeze { unit: 0, on: false }], 8.0);
        let gone = l(&go(&mut c, &mut h, &[], 1.0));
        println!("[freeze] channel {channel}: fader down {held:.1} dB, ejected {ejected:.1}, another track loaded {swapped:.1}, unit off {off:.1}, let go {gone:.1}");
        assert!(held > -45.0, "nothing held");
        assert!([ejected, swapped, off].iter().all(|v| (v - held).abs() < 1.0), "the pad moved");
        assert!(gone < -150.0);
    }
}

// ------------------------------------------------------------------ filter characters

const ALL: [Character; 4] = [Character::Smooth, Character::Classic, Character::Warm, Character::Acid];

fn filtered(c: Option<Character>, knob: f64, shape: Shape, x: &[f32], sr: u32) -> Vec<f32> {
    let mut f = DjFilter::new(sr as f32);
    f.set_shape(shape);
    if let Some(c) = c {
        f.set_character(c);
    }
    f.set_knob(knob);
    let mut y = x.to_vec();
    y.chunks_mut(2 * 64).for_each(|b| f.process(b));
    y
}

/// Levels (dB) every third of an octave from 40 Hz up: one Hann-windowed line each, averaged over the sound.
fn thirds(y: &[f32], sr: u32) -> Vec<f32> {
    const W: usize = 4096;
    let l: Vec<f32> = y[y.len() / 4..].iter().step_by(2).copied().collect();
    (0..27)
        .map(|k| {
            let w = 2.0 * PI * 40.0 * 2f64.powf(k as f64 / 3.0) / sr as f64;
            let table: Vec<(f32, f32)> = (0..W).map(|i| ((0.5 - 0.5 * (2.0 * PI * i as f64 / W as f64).cos()) as f32, w * i as f64)).map(|(h, p)| (h * p.cos() as f32, h * p.sin() as f32)).collect();
            let segs = l.chunks_exact(W);
            let n = segs.len();
            let e: f64 = segs.map(|c| c.iter().zip(&table).fold((0f32, 0f32), |a, (v, t)| (a.0 + v * t.0, a.1 + v * t.1))).map(|(re, im)| (re * re + im * im) as f64).sum();
            10.0 * (e / n as f64).max(1e-20).log10() as f32
        })
        .collect()
}

/// Each is clearly another sound (several dB somewhere in the spectrum, on music-like noise at a DJ's level) and
/// about as loud as Classic; Classic is the filter as it was.
#[test]
fn filter_characters_differ_and_are_as_loud() {
    let shape = Shape { resonance: 0.4, width: 1.0, drive: 0.1 };
    for sr in [44_100u32, 48_000, 96_000] {
        let x = pink(4 * sr as usize, 0.2, 21);
        for knob in [0.12, 0.25, 0.38, 0.68, 0.75, 0.88] {
            let was = filtered(None, knob, shape, &x, sr);
            let classic = filtered(Some(Character::Classic), knob, shape, &x, sr);
            assert!(was.iter().zip(&classic).all(|(a, b)| a.to_bits() == b.to_bits()), "Classic is not the filter as it was");
            let spectra: Vec<Vec<f32>> = ALL.iter().map(|c| thirds(&filtered(Some(*c), knob, shape, &x, sr), sr)).collect();
            let levels: Vec<f32> = ALL.iter().map(|c| db(level(&filtered(Some(*c), knob, shape, &x, sr)[x.len() / 4..])) - db(level(&classic[x.len() / 4..]))).collect();
            let mut apart = vec![];
            for a in 0..4 {
                for b in a + 1..4 {
                    // (Where either has something: 40 dB under its loudest band and lower is not heard.)
                    let top = spectra[a].iter().chain(&spectra[b]).cloned().fold(f32::MIN, f32::max);
                    let d = spectra[a].iter().zip(&spectra[b]).filter(|(x, y)| x.max(**y) > top - 40.0).map(|(x, y)| (x - y).abs()).fold(0f32, f32::max);
                    apart.push(d);
                }
            }
            {
                println!("[character] {sr} knob {knob}: loudness next to Classic (smooth, classic, warm, acid) {levels:.1?} dB; furthest third-octave apart, pair by pair {apart:.1?} dB");
            }
            assert!(apart.iter().all(|d| *d > 2.5), "{sr} knob {knob}: two are alike: {apart:?}");
            assert!(levels.iter().all(|l| l.abs() < 1.5), "{sr} knob {knob}: {levels:?}");
        }
    }
}

/// Changing the character under a held filter doesn't click, nothing shrieks at the extremes, the centre is untouched.
#[test]
fn filter_characters_switch_cleanly_and_stay_tame() {
    for sr in [44_100u32, 48_000, 96_000] {
        let n = 6 * sr as usize;
        let x: Vec<f32> = sine(90.0, 0.4, n, sr).iter().zip(sine(440.0, 0.3, n, sr)).map(|(a, b)| a + b).collect();
        for knob in [0.3, 0.7] {
            let calm = click(&filtered(None, knob, Shape::default(), &x, sr)[sr as usize..]);
            let mut f = DjFilter::new(sr as f32);
            f.set_knob(knob);
            let mut y = x.clone();
            for (k, b) in y.chunks_mut(2 * 64).enumerate() {
                if k % 150 == 0 {
                    f.set_character(ALL[k / 150 % 4]);
                }
                f.process(b);
            }
            println!("[character] {sr} knob {knob}: click {:.1} dB switching, {calm:.1} held", click(&y[sr as usize..]));
            assert!(click(&y[sr as usize..]) < (calm + 10.0).max(-60.0), "{sr} {knob}: {}", click(&y[sr as usize..]));
        }
        // Loud, everything up, swept fast.
        let loud = pink(2 * sr as usize, 0.5, 8);
        for c in ALL {
            let mut f = DjFilter::new(sr as f32);
            f.set_character(c);
            f.set_shape(Shape { resonance: 1.0, width: 0.0, drive: 1.0 });
            let mut y = loud.clone();
            for (k, b) in y.chunks_mut(2 * 64).enumerate() {
                f.set_knob(0.5 + 0.5 * (k as f64 * 0.05).sin());
                f.process(b);
            }
            let peak = y.iter().fold(0f32, |m, v| m.max(v.abs()));
            let ratio = db(level(&y)) - db(level(&loud));
            println!("[character] {c:?} {sr}: everything up, swept: peak {peak:.2}, {ratio:+.1} dB next to the music");
            assert!(y.iter().all(|v| v.is_finite()) && peak < 8.0 && ratio < 6.0, "{c:?}: peak {peak}, {ratio} dB");
            // The centre.
            let mut f = DjFilter::new(sr as f32);
            f.set_character(c);
            let mut y = loud.clone();
            y.chunks_mut(2 * 64).for_each(|b| f.process(b));
            assert!(y.iter().zip(&loud).all(|(a, b)| a.to_bits() == b.to_bits()), "{c:?}: the centre is not untouched");
        }
    }
}

#[test]
fn the_commands_are_known_by_name() {
    for j in [
        r#"{"type":"fx_select","unit":0,"kind":"pump"}"#,
        r#"{"type":"fx_select","unit":1,"kind":"gate"}"#,
        r#"{"type":"fx_steps","unit":0,"pattern":221}"#,
        r#"{"type":"fx_freeze","unit":0,"on":true}"#,
        r#"{"type":"filter_character","character":"acid"}"#,
    ] {
        let c: C = serde_json::from_str(j).unwrap_or_else(|e| panic!("{j}: {e}"));
        c.validate().unwrap();
    }
    assert!(serde_json::from_str::<C>(r#"{"type":"fx_freeze","unit":9,"on":true}"#).unwrap().validate().is_err());
    assert_eq!(FxKind::Pump.index(), 17);
    assert_eq!(FxKind::Gate.index(), 18);
}


// ------------------------------------------------------------------ filter: loudness through the sweep, drive

/// Music-like noise with a tilt: 0 pink, below 0 bass-heavy, above bright (dB an octave around 1 kHz, by shelves).
fn tilted(n: usize, rms: f32, tilt: f32, sr: u32) -> Vec<f32> {
    let x = pink(n, rms, 31);
    let k = 1.0 - (-2.0 * PI as f32 * 250.0 / sr as f32).exp();
    let k2 = 1.0 - (-2.0 * PI as f32 * 3000.0 / sr as f32).exp();
    let (mut lo, mut mid) = (0f32, 0f32);
    let y: Vec<f32> = stereo(n, |i| {
        let v = x[2 * i];
        lo += k * (v - lo);
        mid += k2 * (v - mid);
        let (bass, top) = (lo, v - mid);
        v + bass * (10f32.powf(-tilt * 3.0 / 20.0) - 1.0) + top * (10f32.powf(tilt * 3.0 / 20.0) - 1.0)
    });
    let g = rms / level(&y);
    y.iter().map(|v| v * g).collect()
}
/// Loudness as BS.1770 weighs it (a high shelf of +4 dB and a 38 Hz high-pass; no gating), dB.
fn loud(y: &[f32], sr: u32) -> f32 {
    let k = 1.0 - (-2.0 * PI as f32 * 1500.0 / sr as f32).exp();
    let mut hp = perform_engine::dsp::Svf::new(38.0, 0.5, sr as f32);
    let mut lp = 0f32;
    let e: f64 = y
        .chunks(2)
        .map(|v| {
            lp += k * (v[0] - lp);
            (hp.tick(0, v[0] + 0.585 * (v[0] - lp)).high as f64).powi(2)
        })
        .sum();
    10.0 * (e / (y.len() / 2) as f64).max(1e-20).log10() as f32
}
const MUSIC: [(&str, f32); 3] = [("bass-heavy", -1.0), ("even", 0.0), ("bright", 1.0)];
const KNOBS: [f64; 14] = [0.04, 0.1, 0.16, 0.22, 0.28, 0.34, 0.4, 0.46, 0.54, 0.6, 0.66, 0.72, 0.78, 0.84];

/// Loudest and quietest place of the sweep next to the dry sound, and the highest peak next to the dry one's.
fn sweep_loudness(c: Character, shape: Shape, sr: u32, print: bool) -> (f32, f32) {
    let (mut most, mut peak) = (f32::MIN, f32::MIN);
    for (name, tilt) in MUSIC {
        let x = tilted(3 * sr as usize, 0.2, tilt, sr);
        let (l0, p0) = (loud(&x[x.len() / 3..], sr), x.iter().fold(0f32, |m, v| m.max(v.abs())));
        let row: Vec<(f32, f32)> = KNOBS
            .iter()
            .map(|k| {
                let y = filtered(Some(c), *k, shape, &x, sr);
                (loud(&y[y.len() / 3..], sr) - l0, db(y[y.len() / 3..].iter().fold(0f32, |m, v| m.max(v.abs())) / p0))
            })
            .collect();
        most = row.iter().fold(most, |m, r| m.max(r.0));
        peak = row.iter().fold(peak, |m, r| m.max(r.1));
        if print {
            println!("[sweep] {c:?} res {} {name}: loudness {:.1?}", shape.resonance, row.iter().map(|r| r.0).collect::<Vec<_>>());
            println!("[sweep] {c:?} res {} {name}: peak     {:.1?}", shape.resonance, row.iter().map(|r| r.1).collect::<Vec<_>>());
        }
    }
    (most, peak)
}

#[test]
#[ignore]
fn report_sweep() {
    for c in ALL {
        for r in [0.4, 0.8] {
            let (most, peak) = sweep_loudness(c, Shape { resonance: r, width: 1.0, drive: 0.1 }, 48_000, true);
            println!("[sweep] {c:?} res {r}: loudest {most:+.1} dB, peak {peak:+.1} dB next to dry");
        }
    }
    for rms in [0.05f32, 0.1, 0.2, 0.3] {
        let x = tilted(3 * 48_000, rms, 0.0, 48_000);
        let at = |d: f64| loud(&filtered(None, 0.47, Shape { resonance: 0.0, width: 1.0, drive: d }, &x, 48_000)[x.len() / 3..], 48_000);
        let base = at(0.0);
        println!("[drive] music at {:.0} dBFS: loudness by drive 0.1/0.2/0.4/0.6/0.8/1 {:.1?}", db(rms), [0.1, 0.2, 0.4, 0.6, 0.8, 1.0].map(|d| at(d) - base));
    }
    // A 5 kHz tone, driven: what is not the tone or one of its harmonics.
    for (amp, d) in [(0.5, 0.8), (0.9, 1.0), (0.25, 0.4)] {
        let sr = 48_000u32;
        let x = sine(5000.0, amp, 2 * sr as usize, sr);
        let y = filtered(None, 0.47, Shape { resonance: 0.0, width: 1.0, drive: d }, &x, sr);
        let seg: Vec<f32> = y[2 * sr as usize..].iter().step_by(2).copied().take(1 << 15).collect();
        let n = seg.len();
        let line = |hz: f64| {
            let (mut re, mut im) = (0f64, 0f64);
            for (i, v) in seg.iter().enumerate() {
                let w = 0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos();
                re += *v as f64 * w * (2.0 * PI * hz * i as f64 / sr as f64).cos();
                im += *v as f64 * w * (2.0 * PI * hz * i as f64 / sr as f64).sin();
            }
            (4.0 * (re * re + im * im).sqrt() / n as f64) as f32
        };
        let f1 = line(5000.0);
        let harm: f32 = [10000.0, 15000.0, 20000.0].iter().map(|h| line(*h).powi(2)).sum::<f32>().sqrt();
        // Folded harmonics of 5 kHz at 48 kHz: 25k→23k, 35k→13k, 45k→3k, 55k→7k, 65k→17k, 75k→21k, 85k→11k, 95k→1k.
        let alias = [23000.0, 13000.0, 3000.0, 7000.0, 17000.0, 21000.0, 11000.0, 1000.0].iter().map(|h| line(*h)).fold(0f32, f32::max);
        println!("[drive] 5 kHz at {amp}, drive {d}: tone {:.1} dBFS, harmonics {:.1} % of it, strongest folded line {:.1} dB under the tone", db(f1 / 2f32.sqrt()), 100.0 * harm / f1, db(f1 / alias.max(1e-9)));
    }
    let x = pink(10 * 48_000, 0.2, 4);
    for d in [0.0, 0.5] {
        let mut best = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            std::hint::black_box(filtered(None, 0.3, Shape { resonance: 0.4, width: 1.0, drive: d }, &x, 48_000));
            best = best.min(t.elapsed().as_secs_f64());
        }
        println!("[drive] filter with drive {d}: {:.3} % of a core at 48 kHz", best * 10.0);
    }
}

/// Whatever the music (bass-heavy, even, bright) and wherever the knob is, the filter is not louder than the dry
/// sound, and its peaks are not higher; the drive keeps the loudness at any level of music and does not fold back.
#[test]
fn filter_is_never_louder_than_dry_and_the_drive_is_clean() {
    for c in ALL {
        for r in [0.4, 0.8] {
            let (most, peak) = sweep_loudness(c, Shape { resonance: r, width: 1.0, drive: 0.1 }, 48_000, false);
            println!("[sweep] {c:?} res {r}: loudest {most:+.1} dB, peak {peak:+.1} dB next to dry");
            assert!(most < if c == Character::Acid { 1.0 } else { 0.5 } && peak < 1.0, "{c:?} res {r}: {most} dB, peak {peak}");
        }
    }
    for rms in [0.05f32, 0.1, 0.2, 0.3] {
        let x = tilted(3 * 48_000, rms, 0.0, 48_000);
        let at = |d: f64| loud(&filtered(None, 0.47, Shape { resonance: 0.0, width: 1.0, drive: d }, &x, 48_000)[x.len() / 3..], 48_000);
        let base = at(0.0);
        let by = [0.1, 0.2, 0.4, 0.6, 0.8, 1.0].map(|d| at(d) - base);
        println!("[drive] music at {:.0} dBFS: loudness by drive 0.1/0.2/0.4/0.6/0.8/1 {by:.1?}", db(rms));
        assert!(by.iter().all(|v| v.abs() < 1.2), "{rms}: {by:?}");
    }
}
