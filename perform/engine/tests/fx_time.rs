//! Roll, Vinyl Brake, Helix, Pitch and the unit around them (frequency ranges, quantize, tapped tempo, long times).
use perform_engine::fx::kit::Shifter;
use perform_engine::fx::{Clock, FxKind, FxUnit};
use std::f64::consts::PI;

const SR: usize = 48000;

/// A tenth of a second of a kick, `k` frames into it.
fn kick(k: usize, sr: usize) -> f64 {
    let t = k as f64 / sr as f64;
    if t > 0.25 {
        return 0.0;
    }
    let body = (2.0 * PI * (50.0 * t + 6.0 * (1.0 - (-t * 40.0).exp()))).sin() * (-t * 14.0).exp();
    0.6 * body + 0.3 * (2.0 * PI * 3100.0 * t).sin() * (-t * 500.0).exp()
}

/// Level of the frequency `f` in `x` (Hann window).
fn tone(x: &[f64], f: f64, sr: usize) -> f64 {
    let n = x.len() as f64;
    let (mut re, mut im) = (0.0, 0.0);
    for (i, v) in x.iter().enumerate() {
        let w = 1.0 - (2.0 * PI * i as f64 / n).cos();
        let a = 2.0 * PI * f * i as f64 / sr as f64;
        re += v * w * a.cos();
        im += v * w * a.sin();
    }
    (re * re + im * im).sqrt() / n * 2.0
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

/// The sharpest corner (4th difference) of the left channel in a..b.
fn corner(y: &[f32], a: usize, b: usize) -> f32 {
    (a.max(4)..b).map(|i| (y[2 * i] - 4.0 * y[2 * i - 2] + 6.0 * y[2 * i - 4] - 4.0 * y[2 * i - 6] + y[2 * i - 8]).abs()).fold(0.0, f32::max)
}

fn play(u: &mut FxUnit, x: &[f32], sr: usize, bpm: f64, block: usize, mut at: impl FnMut(&mut FxUnit, usize)) -> Vec<f32> {
    let mut y = x.to_vec();
    let bpf = bpm / 60.0 / sr as f64;
    let n = x.len() / 2;
    let mut i = 0;
    while i < n {
        let m = block.min(n - i);
        at(u, i);
        u.process(&mut y[2 * i..2 * (i + m)], m, Clock { beat: i as f64 * bpf, bpf, bpm, locked: true });
        i += m;
    }
    assert!(y.iter().all(|v| v.is_finite() && v.abs() < 4.0));
    y
}

fn stereo(n: usize, f: impl Fn(usize) -> f64) -> Vec<f32> {
    (0..n).flat_map(|i| { let v = f(i) as f32; [v, v] }).collect()
}

/// Level of what lies within a few cents of `f`.
fn near(x: &[f64], f: f64, sr: usize) -> f64 {
    let bin = sr as f64 / x.len() as f64;
    let k = ((f * 0.008).max(5.0) / bin) as i64;
    ((-k..=k).map(|i| tone(x, f + i as f64 * bin, sr).powi(2)).sum::<f64>() / 1.5).sqrt()
}

/// A spread minor ninth, whose notes share no short period: the hard case; and a major chord.
const MINOR: [f64; 7] = [43.65, 130.81, 155.56, 196.0, 233.08, 587.33, 3520.0];
const CHORD: [f64; 7] = [55.0, 110.0, 220.0, 277.18, 659.26, 1760.0, 4434.9];

/// Shifted chord: how much is where it should be, against everything else.
#[test]
fn pitch_keeps_a_chord_clean() {
    for (name, chord) in [("major", CHORD), ("minor ninth", MINOR)] {
    let n = 4 * SR;
    let x: Vec<f64> = (0..n).map(|i| chord.iter().enumerate().map(|(k, f)| 0.1 * (2.0 * PI * f * i as f64 / SR as f64 + k as f64).sin()).sum()).collect();
    for st in [-12.0f64, -7.0, -3.0, -1.0, 1.0, 3.0, 7.0, 12.0] {
        let r = 2f64.powf(st / 12.0);
        let mut s = Shifter::new(SR as f32);
        let y: Vec<f64> = x.iter().map(|&v| s.tick(v as f32, v as f32, r)[0] as f64).collect();
        let y = &y[SR..];
        let all = y.iter().map(|v| v * v).sum::<f64>() / y.len() as f64;
        let parts: Vec<f64> = chord.iter().map(|f| near(y, f * r, SR)).collect();
        let good: f64 = parts.iter().map(|a| a * a / 2.0).sum();
        let snr = 10.0 * (good / (all - good).max(1e-12)).log10();
        let level = 10.0 * (all / (chord.len() as f64 * 0.005)).log10();
        println!("[pitch] {name} {st:+} st: clean {snr:.1} dB, level {level:+.2} dB, partials {:.3?}", parts.iter().map(|p| p * 10.0).collect::<Vec<_>>());
            assert!(level.abs() < 1.0 && snr > if name == "major" { 12.0 } else { 5.0 }, "{name} {st}: {snr}, {level}");
        }
    }
}

/// Drums through it: each hit once, always as late.
#[test]
fn pitch_plays_each_drum_once_and_in_time() {
    let beat = SR / 2 + 37;
    let hits = 16;
    let x = |i: usize| kick(i % beat, SR);
    for st in [-12.0f64, -5.0, -1.0, 1.0, 5.0, 12.0] {
        let r = 2f64.powf(st / 12.0);
        let mut s = Shifter::new(SR as f32);
        let y: Vec<f32> = (0..hits * beat).map(|i| s.tick(x(i) as f32, x(i) as f32, r)[0]).collect();
        // The click of each kick, by its shape shifted.
        let shape: Vec<f64> = (0..240).map(|k| (2.0 * PI * 3100.0 * r * k as f64 / SR as f64).sin() * (-(k as f64) * r / SR as f64 * 500.0).exp()).collect();
        let (mut late, mut twice) = (vec![], 0f64);
        for h in 2..hits - 1 {
            let c: Vec<f64> = (0..4000).map(|d| shape.iter().enumerate().map(|(k, s)| { let i = h * beat + d + k; s * (y[i] - 2.0 * y[i - 1] + y[i - 2]) as f64 }).sum::<f64>().abs()).collect();
            let at = (0..c.len()).max_by(|&a, &b| c[a].total_cmp(&c[b])).unwrap();
            let other = (0..c.len()).filter(|&d| d.abs_diff(at) > 250).map(|d| c[d]).fold(0.0, f64::max);
            late.push(at as f64 / SR as f64 * 1000.0);
            twice = twice.max(other / c[at]);
        }
        let (lo, hi) = late.iter().fold((f64::MAX, 0f64), |a, &b| (a.0.min(b), a.1.max(b)));
        println!("[pitch] {st:+} st: kicks {lo:.1}..{hi:.1} ms late, second hit {:.0} %", twice * 100.0);
        assert!(hi - lo < 3.0 && hi < 14.0, "{st}: {lo}..{hi} ms");
        assert!(twice < 0.35, "{st}: heard twice ({twice})");
    }
}

#[test]
fn pitch_is_the_sound_itself_at_the_centre() {
    let x = stereo(SR, |i| kick(i % 20000, SR));
    let mut u = FxUnit::new(0, SR as u32);
    u.set_kind(FxKind::Pitch);
    u.set_depth(0.5);
    assert!(play(&mut u, &x, SR, 128.0, 256, |u, _| u.set_on(true)) == x);
}

/// A drum loop in which the kick starts 4 ms ahead of its beat: rolls keep it whole, on the grid, at any tempo and block.
#[test]
fn rolls_repeat_on_the_grid_with_the_attack_whole() {
    for (sr, bpm, block) in [(48000, 126.3, 256), (44100, 128.0, 77), (96000, 133.7, 2048)] {
        let beat = 60.0 / bpm * sr as f64;
        let early = sr as f64 * 0.004;
        let hit = |k: usize| (k as f64 * beat - early).round() as usize;
        // Every kick on its beat; each louder than the last, so a repeat can be told from the original.
        let n = (20.0 * beat) as usize;
        let mut x = vec![0f32; 2 * n];
        for k in 1..19 {
            for i in 0..sr / 4 {
                let v = (kick(i, sr) * (0.3 + 0.03 * k as f64)) as f32;
                x[2 * (hit(k) + i)] += v;
                x[2 * (hit(k) + i) + 1] += v;
            }
        }
        for div in [1.0, 0.5, 0.25, 0.125] {
            let mut u = FxUnit::new(0, sr as u32);
            u.set_kind(FxKind::Roll);
            u.set_depth(1.0);
            u.set_beats(div);
            // On a little after beat 8, off after beat 12.
            let y = play(&mut u, &x, sr, bpm, block, |u, i| u.set_on((8.02..12.05).contains(&(i as f64 / beat))));
            let l = ((div * beat) as usize - (early as usize) * 3).min(sr / 50);
            let first: Vec<f32> = (0..l).map(|i| x[2 * (hit(8) + i)]).collect();
            let mut worst = f64::MAX;
            let reps = (4.0 / div) as usize;
            for r in 1..reps {
                let at = (8.0 * beat + r as f64 * div * beat - early).round() as usize;
                let c = |a: usize| {
                    let (mut ab, mut bb, mut aa) = (0f64, 1e-12, 1e-12);
                    for (i, &f) in first.iter().enumerate() {
                        let v = y[2 * (a + i)] as f64;
                        ab += v * f as f64;
                        aa += (f as f64).powi(2);
                        bb += v * v;
                    }
                    ab / (aa * bb).sqrt()
                };
                let best = (at - 2..=at + 2).map(c).fold(-1.0, f64::max);
                worst = worst.min(best);
            }
            println!("[roll] {sr} Hz {bpm} BPM 1/{:.0}: {reps} times, least like the first {worst:.4}", 1.0 / div);
            assert!(worst > 0.98, "{sr} {div}: {worst}");
        }
    }
}

/// Halving and doubling in a build-up: at once, on the grid, without a click.
#[test]
fn a_roll_changes_length_at_once_and_stays_on_the_grid() {
    let beat = 22500.0;
    let n = 12 * 22500;
    let x = stereo(n, |i| 0.3 * (2.0 * PI * 90.0 * i as f64 / SR as f64).sin() + 0.1 * (2.0 * PI * 331.0 * i as f64 / SR as f64).sin());
    let mut u = FxUnit::new(0, SR as u32);
    u.set_kind(FxKind::Roll);
    u.set_depth(1.0);
    let y = play(&mut u, &x, SR, 128.0, 128, |u, i| {
        let b = i as f64 / beat;
        u.set_on((2.0..10.0).contains(&b));
        u.set_beats(if b < 4.0 { 1.0 } else if b < 5.0 { 0.5 } else if b < 6.37 { 0.25 } else if b < 7.0 { 0.0625 } else if b < 8.13 { 0.5 } else { 2.0 });
    });
    let (dry, wet) = (corner(&x, 0, n), corner(&y, 0, n));
    println!("[roll] lengths changed: corner {wet:.5}, dry {dry:.5}");
    assert!(wet < 0.004, "click {wet}");
    // Beats 4.5 and 5.5: what beat 2 was (one loop at 1 beat began there).
    for (at, div) in [(4.5, 0.5), (5.75, 0.25), (7.5, 0.5)] {
        let (a, b) = ((at * beat) as usize, (2.0 * beat) as usize);
        let e = (400..(div * beat) as usize - 1500).map(|i| (y[2 * (a + i)] - x[2 * (b + i)]).abs()).fold(0f32, f32::max);
        println!("[roll] beat {at}: off by {e:.6}");
        assert!(e < 1e-3, "beat {at}: {e}");
    }
}

#[test]
fn sixteen_beats_are_sixteen_beats() {
    for sr in [44100usize, 48000, 96000] {
        for bpm in [90.0, 110.0, 130.0] {
            let bpf = bpm / 60.0 / sr as f64;
            let long = 16.0 / bpf;
            let mut u = FxUnit::new(0, sr as u32);
            u.set_kind(FxKind::Delay);
            u.set_beats(16.0);
            u.set_depth(1.0);
            let n = long as usize + sr / 2;
            let mut x = vec![0f32; 2 * n];
            for i in 0..200 {
                x[2 * (sr / 10 + i)] = 0.5 * (PI as f32 * i as f32 / 200.0).sin();
            }
            let y = play(&mut u, &x, sr, bpm, 2048, |u, _| u.set_on(true));
            let at = (sr / 2..n).max_by(|&a, &b| y[2 * a].abs().total_cmp(&y[2 * b].abs())).unwrap();
            let off = at as f64 - (sr / 10 + 100) as f64 - long;
            println!("[long] {sr} Hz {bpm} BPM: {off:+.0} frames, shown {:.0} ms", u.snap().time_ms);
            assert!(off.abs() < 0.002 * sr as f64 && y[2 * at].abs() > 0.2);
        }
        // Slower than the ring holds: half as long, still on the grid, and shown so.
        let mut u = FxUnit::new(0, sr as u32);
        u.set_kind(FxKind::Roll);
        u.set_beats(16.0);
        play(&mut u, &vec![0.0; 512], sr, 60.0, 256, |_, _| ());
        assert!((u.snap().time_ms - 8000.0).abs() < 1.0, "{}", u.snap().time_ms);
    }
}

#[test]
fn a_brake_slows_like_a_platter_and_comes_back_clean() {
    let x = stereo(4 * SR, |i| 0.3 * (2.0 * PI * 1000.0 * i as f64 / SR as f64).sin());
    let mut u = FxUnit::new(0, SR as u32);
    u.set_kind(FxKind::VinylBrake);
    u.set_beats(2.0); // 1 s at 120
    u.set_depth(1.0);
    let y = play(&mut u, &x, SR, 120.0, 256, |u, i| u.set_on((SR..3 * SR).contains(&(i / 256 * 256 + 255))));
    let t0 = SR / 256 * 256;
    // Zero crossings: the speed at a quarter, half, three quarters.
    let hz = |a: usize| (a..a + SR / 20).filter(|&i| y[2 * i] <= 0.0 && y[2 * i + 2] > 0.0).count() as f64 * 20.0;
    let v: Vec<f64> = [0.0, 0.25, 0.5, 0.75].iter().map(|u| hz(t0 + (u * SR as f64) as usize)).collect();
    println!("[brake] Hz at 0, 1/4, 1/2, 3/4: {v:?}");
    assert!(v[0] > 900.0 && v[1] < 760.0 && v[1] > 560.0 && v[2] < 460.0 && v[2] > 320.0 && v[3] < 240.0);
    let still = rms(&y[2 * (t0 + SR + SR / 10)..2 * (t0 + 2 * SR - 600)]);
    assert!(still < 1e-5, "{still}");
    let off = 3 * SR / 256 * 256;
    assert!(y[2 * (off + 500)..] == x[2 * (off + 500)..]);
    let c = corner(&y, t0 - 100, 4 * SR);
    println!("[brake] corner {c:.5}, dry {:.5}", corner(&x, 0, SR));
    assert!(c < 0.01, "{c}");
}

/// Each halving is an octave up that stays; all the way right the loop neither grows nor fades.
#[test]
fn helix_climbs_an_octave_a_halving_and_holds() {
    let x = stereo(10 * SR, |i| if i < 3 * SR { 0.3 * (2.0 * PI * 220.0 * i as f64 / SR as f64).sin() } else { 0.0 });
    let mut u = FxUnit::new(0, SR as u32);
    u.set_kind(FxKind::Helix);
    u.set_depth(1.0);
    let y = play(&mut u, &x, SR, 120.0, 256, |u, i| {
        let s = i as f64 / SR as f64;
        u.set_on((2.0..8.0).contains(&s));
        u.set_beats(if s < 4.0 { 1.0 } else if s < 6.0 { 0.5 } else { 0.25 });
    });
    let at = |s: f64, f: f64| tone(&y[2 * (s * SR as f64) as usize..][..2 * SR].iter().step_by(2).map(|&v| v as f64).collect::<Vec<_>>(), f, SR);
    println!("[helix] 220 Hz {:.3}, 440 Hz {:.3}, 880 Hz {:.3}", at(3.0, 220.0), at(5.0, 440.0), at(7.0, 880.0));
    assert!(at(3.0, 220.0) > 0.27 && at(5.0, 440.0) > 0.25 && at(7.0, 880.0) > 0.22 && at(7.0, 220.0) < 0.02);
    let c = corner(&y, 0, 10 * SR);
    let at = (4..10 * SR).max_by(|&a, &b| corner(&y, a, a + 1).total_cmp(&corner(&y, b, b + 1))).unwrap();
    assert!(c < 0.01);
    println!("[helix] corner {c:.5} at {:.4} s", at as f64 / SR as f64);
}

/// A loop with new sound going in all the time builds, but not over the top.
#[test]
fn helix_builds_without_running_away() {
    let x = stereo(20 * SR, |i| kick(i % (SR / 2), SR));
    for d in [0.2, 0.5, 0.8, 0.95, 1.0] {
        let mut u = FxUnit::new(0, SR as u32);
        u.set_kind(FxKind::Helix);
        u.set_beats(1.0);
        u.set_depth(d);
        let y = play(&mut u, &x, SR, 120.0, 256, |u, i| u.set_on(i > 2 * SR));
        let l = 20.0 * (rms(&y[30 * SR..]) / rms(&x[30 * SR..])).log10();
        println!("[helix] depth {d}: {l:+.1} dB");
        assert!((-3.0..5.0).contains(&l), "{d}: {l}");
    }
}

/// The unit on some of the ranges only: off = untouched, and no clicks however the ranges, and on and off, are changed.
#[test]
fn ranges() {
    let n = 6 * SR;
    let x = stereo(n, |i| [61.0, 173.0, 390.0].iter().map(|f| 0.12 * (2.0 * PI * f * i as f64 / SR as f64).sin()).sum());
    let mut bad = vec![];
    for kind in FxKind::ALL {
        let mk = |bands: u8| {
            let mut u = FxUnit::new(0, SR as u32);
            u.set_kind(kind);
            u.set_bands(bands);
            u
        };
        // Off: bit for bit, also an effect that is recording for when it comes on.
        assert!(play(&mut mk(1), &x, SR, 120.0, 256, |_, _| ()) == x, "{kind:?}: not untouched when off");
        // On and off again: back to the sound itself.
        let y = play(&mut mk(3), &x, SR, 120.0, 256, |u, i| u.set_on((SR..2 * SR).contains(&i)));
        if !kind.has_tail() {
            assert!(y[6 * SR..] == x[6 * SR..], "{kind:?}: not back when off again");
        }
        if kind == FxKind::Noise {
            continue; // (is noise)
        }
        let steady = {
            let y = play(&mut mk(7), &x, SR, 120.0, 256, |u, _| u.set_on(true));
            corner(&y, SR, n)
        };
        let y = play(&mut mk(7), &x, SR, 120.0, 256, |u, i| {
            u.set_on((SR..5 * SR).contains(&i));
            u.set_bands([7, 1, 4, 3, 7, 2, 6, 5, 7, 1][i * 10 / n]);
        });
        let c = corner(&y, 0, n);
        println!("[ranges] {kind:?}: corner {c:.5}, steady {steady:.5}");
        if c > 1.5 * steady + 0.003 {
            bad.push((kind, c, steady));
        }
        // At depth 0 the level stays.
        let y = play(&mut mk(2), &x, SR, 120.0, 256, |u, i| {
            u.set_depth(if kind == FxKind::Pitch { 0.5 } else { 0.0 });
            u.set_on(i > SR);
        });
        let l = 20.0 * (rms(&y[4 * SR..]) / rms(&x[4 * SR..])).log10();
        println!("[ranges] {kind:?}: depth 0 on the mids {l:+.2} dB");
        let own = matches!(kind, FxKind::Flanger | FxKind::Phaser | FxKind::Filter | FxKind::TripletFilter);
        assert!(own || l.abs() < 0.1, "{kind:?}: depth 0 {l}");
    }
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn a_roll_on_the_highs_lines_up() {
    let beat = 22500;
    let x = stereo(12 * beat, |i| 0.4 * (2.0 * PI * 60.0 * i as f64 / SR as f64).sin() + if (i % beat) < 2000 && i / beat <= 4 { 0.3 * (2.0 * PI * 9000.0 * i as f64 / SR as f64).sin() * (-((i % beat) as f64) / 300.0).exp() } else { 0.0 });
    let mut u = FxUnit::new(0, SR as u32);
    u.set_kind(FxKind::Roll);
    u.set_beats(0.5);
    u.set_depth(1.0);
    u.set_bands(4);
    let y = play(&mut u, &x, SR, 128.0, 256, |u, i| u.set_on(i > 4 * beat + 300 && i < 8 * beat));
    let e = |a: usize| (a..a + 1000).map(|i| (y[2 * i] - 2.0 * y[2 * i - 2] + y[2 * i - 4]).powi(2)).sum::<f32>();
    for k in 1..7 {
        let at = 4 * beat + k * beat / 2;
        assert!(e(at) > 0.9 * e(4 * beat), "repeat {k}");
        assert!(e(at - 1100) < 0.02 * e(4 * beat), "ahead of repeat {k}");
    }
}

/// Quantize off, or a tapped tempo: a roll loops from where it was switched on.
#[test]
fn without_the_grid_it_counts_from_the_press() {
    let x = stereo(5 * SR, |i| if (30000..30400).contains(&i) { 0.5 * (PI * (i - 30000) as f64 / 400.0).sin() } else { 0.0 });
    for tap in [false, true] {
        let mut u = FxUnit::new(0, SR as u32);
        u.set_kind(FxKind::Roll);
        u.set_beats(1.0);
        u.set_depth(1.0);
        u.quantize = tap;
        let bpm = if tap { u.tempo = 100.0; 100.0 } else { 120.0 };
        let y = play(&mut u, &x, SR, 120.0, 256, |u, i| u.set_on(i >= 29952));
        let len = 60.0 / bpm * SR as f64;
        for k in 1..4 {
            let p = 30200 + (k as f64 * len) as usize;
            assert!(y[2 * p] > 0.49, "tap {tap}, repeat {k}: {}", y[2 * p]);
        }
    }
}

/// Everything thrown about at every rate and block: finite, tame. And what it costs.
#[test]
fn thrown_about_and_cost() {
    let mut rng = perform_engine::fx::kit::Rng::new(5);
    for sr in [44100usize, 48000, 96000] {
        for kind in [FxKind::Roll, FxKind::TripletRoll, FxKind::VinylBrake, FxKind::Helix, FxKind::Pitch] {
            let x: Vec<f32> = (0..2 * 6 * sr).map(|i| 0.4 * rng.next() * ((i / 9000) % 2) as f32 + 0.3 * kick((i / 2) % 20000, sr) as f32).collect();
            let mut u = FxUnit::new(0, sr as u32);
            u.set_kind(kind);
            for block in [1usize, 33, 2048] {
                let mut r = perform_engine::fx::kit::Rng::new(block as u32);
                play(&mut u, &x[..if block == 1 { 2 * sr } else { x.len() }], sr, 171.3, block, |u, _| {
                    let v = r.next();
                    if v.abs() < 0.05 {
                        u.set_on(v > -0.03);
                        u.set_beats(2f64.powf(r.next() as f64 * 6.0));
                        u.set_depth(0.5 + 0.5 * r.next() as f64);
                        u.set_bands((r.next().abs() * 8.0) as u8);
                    } else if v > 0.97 {
                        u.set_ms(2000.0 + 2000.0 * r.next() as f64);
                    }
                });
            }
        }
    }
    let x: Vec<f32> = (0..2 * 20 * SR).map(|i| 0.2 * rng.next() + 0.3 * kick((i / 2) % 22500, SR) as f32).collect();
    for (kind, d) in [(FxKind::Roll, 1.0), (FxKind::VinylBrake, 1.0), (FxKind::Helix, 0.7), (FxKind::Pitch, 0.0), (FxKind::Pitch, 0.4), (FxKind::Pitch, 1.0)] {
        let mut u = FxUnit::new(0, SR as u32);
        u.set_kind(kind);
        u.set_depth(d);
        let t = std::time::Instant::now();
        play(&mut u, &x, SR, 128.0, 256, |u, _| u.set_on(true));
        println!("[cost] {kind:?} {d}: {:.3} % of a core", t.elapsed().as_secs_f64() / 20.0 * 100.0);
    }
}
