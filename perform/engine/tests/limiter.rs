//! The master limiter and automatic gain, on synthetic audio.
//! `SUMMIT_AB_DIR=/dir` also writes the A/B files (today's soft clip against the limiter).
mod common;
use common::*;
use perform_engine::core::{Core, CoreHandle};
use perform_engine::dsp::soft_clip;
use perform_engine::limiter::{auto_gain_db, Limiter, TARGET_LUFS};
use perform_engine::Command;

/// A minute's worth of club track in miniature: kick (55 Hz, pitch drop), bass, hats, pad. Left/right
/// differ. Peak about `peak`.
fn track(secs_: f64, bpm: f64, root: f64, seed: u32, peak: f32) -> Vec<f32> {
    let n = secs(secs_);
    let beat = 60.0 / bpm;
    let mut r = seed;
    let mut v = vec![0f32; 2 * n];
    let mut hp = 0.0;
    for i in 0..n {
        let t = i as f64 / SR as f64;
        let b = t % beat;
        let kick = (-b / 0.12).exp() * (2.0 * std::f64::consts::PI * (50.0 * b + 6.0 * (1.0 - (-b / 0.02).exp()))).sin();
        let tb = (t + beat / 2.0) % beat;
        let bass = (1.0 - (-tb / 0.01).exp()) * (-tb / 0.25).exp() * [1.0, 2.0, 3.0].iter().map(|k| (2.0 * std::f64::consts::PI * root * k * t).sin() / k).sum::<f64>();
        r = r.wrapping_mul(1664525).wrapping_add(1013904223);
        let w = r as f64 / u32::MAX as f64 * 2.0 - 1.0;
        let hat = (w - hp) * (-tb / 0.03).exp();
        hp = w;
        for c in 0..2 {
            let pad: f64 = [4.0, 5.0, 6.0].iter().map(|k| (2.0 * std::f64::consts::PI * (root * k + 0.3 * c as f64) * t + c as f64).sin()).sum();
            v[2 * i + c] = (0.9 * kick + 0.35 * bass + 0.18 * hat + 0.07 * pad) as f32;
        }
    }
    let m = v.iter().fold(0f32, |m, x| m.max(x.abs()));
    v.iter_mut().for_each(|x| *x *= peak / m);
    v
}

/// True peak, dBTP, 16x with a 128-tap filter: an independent, stricter meter than the limiter's own.
fn true_peak(v: &[f32]) -> f64 {
    let pi = std::f64::consts::PI;
    let mut pk = 0f64;
    let n = v.len() / 2;
    let rows: Vec<Vec<f64>> = (0..16)
        .map(|p| {
            (0..128)
                .map(|j| {
                    let x = j as f64 - 63.0 - p as f64 / 16.0;
                    let s = if x.abs() < 1e-12 { 1.0 } else { (pi * x).sin() / (pi * x) };
                    s * (pi * x / 130.0).cos().powi(2)
                })
                .collect()
        })
        .collect();
    for c in 0..2 {
        for i in 64..n.saturating_sub(65) {
            if v[2 * i + c].abs() < 0.5 && v[2 * i + 2 + c].abs() < 0.5 {
                continue;
            }
            for r in &rows {
                let y: f64 = r.iter().enumerate().map(|(j, h)| h * v[2 * (i + j - 63) + c] as f64).sum();
                pk = pk.max(y.abs());
            }
        }
    }
    20.0 * pk.log10()
}

fn limit(v: &[f32], block: usize) -> (Vec<f32>, f32) {
    let mut l = Limiter::new(SR);
    let mut out = v.to_vec();
    let mut low = 1f32;
    for b in out.chunks_mut(2 * block) {
        low = low.min(l.process(b));
    }
    (out, low)
}

fn hot_mix(secs_: f64) -> Vec<f32> {
    let (a, b) = (track(secs_, 126.0, 55.0, 1, 1.1), track(secs_, 127.3, 61.7, 7, 1.1));
    a.iter().zip(&b).map(|(x, y)| x + y).collect()
}

#[test]
fn never_above_the_ceiling() {
    let n = secs(4.0);
    let tone = |f: f64, ph: f64, g: f32| -> Vec<f32> {
        (0..n).flat_map(|i| {
            let x = g * (2.0 * std::f64::consts::PI * f * i as f64 / SR as f64 + ph).sin() as f32;
            [x, -0.7 * x]
        }).collect()
    };
    let mut r = 5u32;
    let mut noise = || {
        r = r.wrapping_mul(1664525).wrapping_add(1013904223);
        2.0 * (r as f32 / u32::MAX as f32 * 2.0 - 1.0)
    };
    let cases = [
        ("two hot tracks", hot_mix(12.0)),
        ("fs/4 between the samples", tone(12000.0, std::f64::consts::FRAC_PI_4, 1.4)),
        ("40 Hz", tone(40.0, 0.0, 2.0)),
        ("full-band noise", (0..2 * n).map(|_| noise()).collect()),
        ("single samples", (0..2 * n).map(|i| if i % 9001 == 0 { 3.0 } else { 0.0 }).collect()),
        ("square", (0..2 * n).map(|i| if (i / 2 / 200) % 2 == 0 { 1.6 } else { -1.6 }).collect()),
    ];
    for (name, v) in cases {
        for block in [64, 480] {
            let (out, low) = limit(&v, block);
            let (a, b) = (true_peak(&v), true_peak(&out));
            println!("[limiter] {name}, {block} frames: {a:+.2} -> {b:+.2} dBTP, up to {:.1} dB down", -20.0 * low.log10());
            // (Noise right up to half the sampling rate, 12 dB over, is no music: just under full scale will do.)
            assert!(b <= if name == "full-band noise" { 0.0 } else { -1.0 }, "{name}: {b} dBTP");
        }
    }
}

#[test]
fn below_the_ceiling_it_only_delays() {
    let v = track(6.0, 126.0, 55.0, 3, 0.86);
    let (out, low) = limit(&v, 128);
    let d = 2 * Limiter::new(SR).delay();
    println!("[limiter] delay {} frames = {:.2} ms", d / 2, d as f64 / 2.0 / SR as f64 * 1e3);
    assert_eq!(low, 1.0);
    assert!(d as f64 / 2.0 / SR as f64 <= 0.002);
    assert!(out[..d].iter().all(|x| *x == 0.0));
    assert!(out[d..].iter().zip(&v).all(|(a, b)| a.to_bits() == b.to_bits()), "not bit for bit");
}

/// Energy outside the harmonics-free ideal: the part of `y` that isn't the input tones, dB below them.
fn residual(y: &[f32], tones: &[f64]) -> f64 {
    let x: Vec<f64> = y.chunks(2).map(|c| c[0] as f64).skip(secs(4.0)).take(secs(4.0)).collect();
    let mut rest = x.clone();
    for &f in tones {
        let w = 2.0 * std::f64::consts::PI * f / SR as f64;
        let (mut a, mut b) = (0.0, 0.0);
        for (i, v) in x.iter().enumerate() {
            a += v * (w * i as f64).cos();
            b += v * (w * i as f64).sin();
        }
        let k = 2.0 / x.len() as f64;
        for (i, v) in rest.iter_mut().enumerate() {
            *v -= k * (a * (w * i as f64).cos() + b * (w * i as f64).sin());
        }
    }
    let e = |v: &[f64]| v.iter().map(|x| x * x).sum::<f64>();
    10.0 * (e(&rest) / e(&x)).log10()
}

#[test]
fn far_less_distortion_than_the_soft_clip() {
    for (name, tones, g) in [("55 Hz bass + 1 kHz, 3 dB over", vec![55.0, 1000.0], 0.7f32), ("two basslines (55 + 62 Hz), 3 dB over", vec![55.0, 62.0], 0.7), ("100 Hz, 6 dB over", vec![100.0], 2.0)] {
        let v: Vec<f32> = (0..secs(8.0)).flat_map(|i| {
            let x: f64 = tones.iter().map(|f| (2.0 * std::f64::consts::PI * f * i as f64 / SR as f64).sin()).sum();
            [g * x as f32; 2]
        }).collect();
        let clip: Vec<f32> = v.iter().map(|x| soft_clip(*x)).collect();
        let (lim, low) = limit(&v, 128);
        let (a, b) = (residual(&clip, &tones), residual(&lim, &tones));
        println!("[limiter] {name}: distortion {a:.1} dB soft clip, {b:.1} dB limiter ({:.1} dB reduction)", -20.0 * low.log10());
        assert!(b < a - 10.0, "{name}: {a} -> {b}");
    }
}

#[test]
fn a_kick_does_not_pump_the_pad() {
    // Pad at 3 kHz, kicks at 126 BPM pushing 4 dB over.
    let beat = secs(60.0 / 126.0);
    let v: Vec<f32> = (0..secs(12.0)).flat_map(|i| {
        let t = (i % beat) as f64 / SR as f64;
        let k = 1.2 * (-t / 0.08).exp() * (2.0 * std::f64::consts::PI * 55.0 * t).sin();
        let p = 0.15 * (2.0 * std::f64::consts::PI * 3000.0 * i as f64 / SR as f64).sin();
        [(k + p) as f32; 2]
    }).collect();
    let (out, low) = limit(&v, 128);
    // The pad's level through one settled beat (5 ms steps), past the kick itself.
    let start = 20 * beat;
    let level = |a: usize| {
        let (mut re, mut im) = (0.0, 0.0);
        for i in a..a + 480 {
            let w = 2.0 * std::f64::consts::PI * 3000.0 * i as f64 / SR as f64;
            let h = (std::f64::consts::PI * (i - a) as f64 / 480.0).sin().powi(2); // (keeps the kick out)
            re += h * out[2 * i] as f64 * w.cos();
            im += h * out[2 * i] as f64 * w.sin();
        }
        20.0 * (re * re + im * im).sqrt().log10()
    };
    let l: Vec<f64> = (0..beat / 240).map(|k| level(start + 240 * k)).collect();
    let (lo, hi) = l.iter().fold((f64::MAX, f64::MIN), |(a, b), &x| (a.min(x), b.max(x)));
    println!("[limiter] kick + pad: {:.1} dB reduction, the pad moves {:.2} dB within a beat", -20.0 * low.log10(), hi - lo);
    assert!(hi - lo < 1.5, "pumping: {:.2} dB", hi - lo);
    // A lone peak: back within 0.75 dB of untouched after 250 ms.
    let one: Vec<f32> = (0..secs(3.0)).flat_map(|i| [0.3 * (i as f32 * 0.1).sin() + if (48000..48048).contains(&i) { 1.1 } else { 0.0 }; 2]).collect();
    let (o, low) = limit(&one, 128);
    let d = Limiter::new(SR).delay();
    let at = 48000 + secs(0.25);
    let g = rms(&o[2 * (at + d)..2 * (at + d + 4800)]) / rms(&one[2 * at..2 * (at + 4800)]);
    println!("[limiter] one peak {:.1} dB down: {:.2} dB down 250 ms later", -20.0 * low.log10(), -20.0 * g.log10());
    assert!(20.0 * g.log10() > -0.75);
}

/// [audit] Short peaks on every beat (a dynamic record pushed up, a key-locked master) are taken and let
/// go: the music between them stays where it was. A bass note is still held without distortion.
#[test]
fn short_peaks_do_not_sink_the_mix() {
    let beat = secs(60.0 / 126.0);
    let v: Vec<f32> = (0..secs(12.0)).flat_map(|i| {
        let (t, at) = (i as f64 / SR as f64, (i % beat) as f64 / SR as f64);
        let click = if at < 0.0015 { 1.3 * (2.0 * std::f64::consts::PI * 2000.0 * at).sin() } else { 0.0 };
        [(click + 0.5 * (2.0 * std::f64::consts::PI * 50.0 * t).sin() + 0.1 * (2.0 * std::f64::consts::PI * 3000.0 * t).sin()) as f32; 2]
    }).collect();
    let (out, low) = limit(&v, 128);
    assert!(true_peak(&out) <= -1.0, "{}", true_peak(&out));
    let d = Limiter::new(SR).delay();
    // Half a beat after each click, from the tenth beat on.
    let (mut a, mut b) = (0.0, 0.0);
    for k in 10..24 {
        let at = k * beat + beat / 2;
        a += rms(&out[2 * (at + d)..2 * (at + d + beat / 4)]);
        b += rms(&v[2 * at..2 * (at + beat / 4)]);
    }
    let down = -20.0 * (a / b).log10();
    println!("[limiter] a click on every beat, {:.1} dB over: the music between is {down:.2} dB down (was 4.5)", -20.0 * low.log10());
    assert!(down < 0.5, "{down}");

    // 50 Hz, 6 dB over: held flat, under 0.2 % of anything added.
    let v: Vec<f32> = (0..secs(8.0)).flat_map(|i| [1.78 * (2.0 * std::f32::consts::PI * 50.0 * i as f32 / SR as f32).sin(); 2]).collect();
    let (out, _) = limit(&v, 128);
    let r = residual(&out, &[50.0]);
    println!("[limiter] 50 Hz 6 dB over: {r:.1} dB added");
    assert!(r < -54.0, "{r}");
}

/// [audit] The gain coming to rest and a new peak in one block: the peak was let through untouched.
#[test]
fn a_peak_right_after_the_gain_comes_to_rest_is_caught() {
    let mut worst = 0f32;
    for first in (4800..4800 + 512).step_by(73) {
        for gap in (secs(0.55)..secs(0.75)).step_by(13) {
            let v: Vec<f32> = (0..first + gap + 2400).flat_map(|i| {
                let hit = (first..first + 4).contains(&i) || (first + gap..first + gap + 4).contains(&i);
                [0.2 * (i as f32 * 0.1).sin() + if hit { 1.1 } else { 0.0 }; 2]
            }).collect();
            let (out, _) = limit(&v, 512);
            worst = out.iter().fold(worst, |m, x| m.max(x.abs()));
        }
    }
    assert!(worst <= 10f32.powf(-1.0 / 20.0), "a sample at {worst}");
}

fn hot_core(peak: f32) -> (Core, CoreHandle) {
    let (mut c, mut h) = core();
    c.set_output_limiter(true);
    unity_mixer(&mut h);
    load(&mut h, 0, track(12.0, 126.0, 55.0, 1, peak), Some(126.0));
    load(&mut h, 1, track(12.0, 126.0, 61.7, 7, peak), Some(126.0));
    render(&mut c, 256);
    for deck in 0..2 {
        h.command(Command::Keylock { deck, on: false }).unwrap();
        h.command(Command::Play { deck }).unwrap();
    }
    (c, h)
}

#[test]
fn phones_and_master_stay_aligned_and_under_the_ceiling() {
    // Headphones: the cue of deck 1 only, which is also all that plays on the master (from the start:
    // the two limiters have nothing to do).
    let (mut c, mut h) = hot_core(0.8);
    h.command(Command::Pause { deck: 1 }).unwrap();
    h.command(Command::Pfl { deck: 0, on: true }).unwrap();
    h.command(Command::Pfl { deck: 1, on: false }).unwrap();
    h.command(Command::CueMix { value: 0.0 }).unwrap();
    let (mut ph, mut ms) = (vec![0f32; 256], vec![0f32; 256]);
    let mut n = 0;
    for k in 0..800 {
        c.render_split(&mut ph, &mut ms);
        if k > 100 {
            assert_eq!(ph, ms, "callback {k}");
            n += ms.iter().filter(|x| x.abs() > 0.3).count();
        }
    }
    assert!(n > 1000);
    let (mut c, mut h) = hot_core(1.0);
    // Both decks up, both in the phones, half and half: nothing over the ceiling anywhere.
    for cmd in [Command::Pfl { deck: 0, on: true }, Command::Pfl { deck: 1, on: true }, Command::CueMix { value: 0.5 }] {
        h.command(cmd).unwrap();
    }
    let (mut a, mut b) = (vec![], vec![]);
    for _ in 0..1500 {
        c.render_split(&mut ph, &mut ms);
        a.extend_from_slice(&ph);
        b.extend_from_slice(&ms);
    }
    let m = h.snapshot().meters;
    println!("[limiter] core: phones {:.2}, master {:.2} dBTP; meters: {:.1} dB now, {:.1} dB in 60 s, {} times", true_peak(&a), true_peak(&b), m.gr_db, m.gr_db_60s, m.limiter_events_60s);
    assert!(true_peak(&a) <= -1.0 && true_peak(&b) <= -1.0);
    assert!(m.gr_db_60s > 2.0 && m.limiter_events_60s > 0 && m.overs_60s[perform_engine::meter::MASTER] == 0);
}

#[test]
fn toggling_and_seeking_do_not_click() {
    // Two slow tones, 4 dB over together: any step stands out in the third difference.
    let tone = |f: f64| (0..secs(20.0)).flat_map(|i| [0.8 * (2.0 * std::f64::consts::PI * f * i as f64 / SR as f64).sin() as f32; 2]).collect::<Vec<f32>>();
    let run = |act: bool| {
        let (mut c, mut h) = core();
        c.set_output_limiter(true);
        unity_mixer(&mut h);
        load(&mut h, 0, tone(100.0), None);
        load(&mut h, 1, tone(100.0), None);
        render(&mut c, 256);
        for deck in 0..2 {
            h.command(Command::Keylock { deck, on: false }).unwrap();
            h.command(Command::Play { deck }).unwrap();
        }
        let mut v = render(&mut c, secs(2.0));
        for k in 0..12 {
            if act {
                h.command(Command::Limiter { on: k % 2 == 1 }).unwrap();
            }
            v.extend(render(&mut c, secs(0.25) + 37 * k));
        }
        let x = left(&v);
        x[secs(1.0)..].windows(4).map(|w| (w[3] - 3.0 * w[2] + 3.0 * w[1] - w[0]).abs()).fold(0f32, f32::max)
    };
    let (plain, toggled) = (run(false), run(true));
    println!("[limiter] sharpest corner: {plain:.5} limiting, {toggled:.5} toggled on and off");
    assert!(toggled < 0.01, "{toggled}");
}

#[test]
fn tracks_come_in_at_one_level() {
    for (l, p, want) in [(-8.5, 1.0, -2.5), (-14.0, -4.0, 3.0), (-14.0, -1.5, 0.5), (-20.0, -12.0, 6.0), (-11.0, 0.5, 0.0)] {
        let g = auto_gain_db(Some(l), Some(p));
        assert!((g - want).abs() < 1e-9, "{l} LUFS {p} dBTP: {g}");
    }
    assert_eq!(auto_gain_db(None, None), 0.0);
    assert_eq!(auto_gain_db(Some(-20.0), None), 0.0);
    assert_eq!(auto_gain_db(Some(f64::NAN), Some(0.0)), 0.0);
    assert!(TARGET_LUFS < -9.0);

    let level = |gain: f64, on: bool, trim: f64| {
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        h.command(Command::AutoGain { on }).unwrap();
        h.command(Command::Trim { deck: 0, db: trim, knob: true }).unwrap();
        let mut t = perform_engine::Track::from_samples(sine(440.0, 4.0, 0.25), SR, None);
        t.gain_db = gain;
        h.send(perform_engine::core::Msg::Load { deck: 0, track: std::sync::Arc::new(t), gen: 1 }).unwrap();
        render(&mut c, 256);
        h.command(Command::AutoGain { on: !on }).unwrap(); // a loaded track keeps its gain
        h.command(Command::Play { deck: 0 }).unwrap();
        render(&mut c, secs(0.5));
        (20.0 * rms(&render(&mut c, secs(0.5))).log10() as f64, h.snapshot().decks[0].gain_db)
    };
    let (plain, _) = level(-6.0, false, 0.0);
    let (cut, shown) = level(-6.0, true, 0.0);
    let (trimmed, _) = level(-6.0, true, 4.0);
    assert!((cut - plain + 6.0).abs() < 0.05 && shown == -6.0, "{plain} {cut} {shown}");
    assert!((trimmed - plain + 2.0).abs() < 0.05, "{trimmed}");
}

/// Jumping about in hot music, limiter in the path: no worse corners than the same jumps without it.
#[test]
fn seeking_through_the_limiter_does_not_click() {
    let tone = |f: f64| (0..secs(20.0)).flat_map(|i| [0.8 * (2.0 * std::f64::consts::PI * f * i as f64 / SR as f64).sin() as f32; 2]).collect::<Vec<f32>>();
    let run = |seek: bool, keylock: bool, limiter: bool| {
        let (mut c, mut h) = core();
        c.set_output_limiter(limiter);
        unity_mixer(&mut h);
        for deck in 0..2 {
            load(&mut h, deck, tone(100.0), None);
        }
        render(&mut c, 256);
        for deck in 0..2 {
            h.command(Command::Keylock { deck, on: keylock }).unwrap();
            h.command(Command::Play { deck }).unwrap();
        }
        let mut v = render(&mut c, secs(1.5));
        for k in 0..16usize {
            if seek {
                h.command(Command::Seek { deck: (k % 2) as u8, seconds: 3.0 + 0.7131 * k as f64 }).unwrap();
            }
            v.extend(render(&mut c, secs(0.25) + 37 * k));
        }
        let x = left(&v);
        let x = &x[secs(1.0)..];
        // (Relative to the loudness: without the limiter it is louder.)
        x.windows(4).map(|w| (w[3] - 3.0 * w[2] + 3.0 * w[1] - w[0]).abs()).fold(0f32, f32::max) / x.iter().fold(0f32, |m, y| m.max(y.abs()))
    };
    for keylock in [false, true] {
        let (still, plain, limited) = (run(false, keylock, true), run(true, keylock, false), run(true, keylock, true));
        println!("[limiter] seeking, key lock {keylock}: sharpest corner {limited:.5} limited, {plain:.5} without a limiter, {still:.5} not seeking");
        assert!(limited < 1.25 * plain + 0.002, "{limited} against {plain}");
        assert!(limited < 0.02, "{limited}");
    }
}

/// An external mixer gets the decks at one level, with the trim, without a limiter's delay, and without
/// a sample over full scale.
#[test]
fn an_external_mixer_gets_the_automatic_gain() {
    let run = |gain: f64, on: bool, trim: f64| {
        let (mut c, mut h) = core();
        c.set_output_limiter(true);
        c.set_bypass_fx(true);
        h.command(Command::AutoGain { on }).unwrap();
        let mut t = perform_engine::Track::from_samples(sine(440.0, 4.0, 0.89), SR, None);
        t.gain_db = gain;
        h.send(perform_engine::core::Msg::Load { deck: 1, track: std::sync::Arc::new(t), gen: 1 }).unwrap();
        render(&mut c, 256);
        h.command(Command::Trim { deck: 1, db: trim, knob: false }).unwrap();
        h.command(Command::Play { deck: 1 }).unwrap();
        let mut stems = vec![vec![0f32; 512]; perform_engine::command::DECKS];
        let mut out = vec![0f32; 512];
        let mut v = vec![];
        for _ in 0..200 {
            let mut refs: Vec<&mut [f32]> = stems.iter_mut().map(|b| &mut b[..]).collect();
            c.render_with_stems(&mut out, Some(&mut refs));
            v.extend_from_slice(&stems[1]);
        }
        assert_eq!(c.output_delay(), 0);
        (20.0 * rms(&v[v.len() / 2..]).log10() as f64, v.iter().fold(0f32, |m, x| m.max(x.abs())))
    };
    let (plain, _) = run(-6.0, false, 0.0);
    let (cut, _) = run(-6.0, true, 0.0);
    let (up, _) = run(-6.0, true, 3.0);
    let (_, hot) = run(0.0, true, 12.0);
    println!("[limiter] external mixer: {plain:.2} dB as it is, {cut:.2} at -6 dB, {up:.2} with +3 dB trim; +12 dB trim peaks at {hot:.3}");
    assert!((cut - plain + 6.0).abs() < 0.05 && (up - plain + 3.0).abs() < 0.05);
    assert!(hot <= 1.0, "{hot}");
}

/// A trim from the screen is for one track; a knob's stays where the knob is.
#[test]
fn a_new_track_starts_at_the_automatic_gain() {
    for (knob, after) in [(false, 0.0), (true, -4.0)] {
        let (mut c, mut h) = core();
        for gen in 1..3u64 {
            let mut t = perform_engine::Track::from_samples(sine(440.0, 1.0, 0.25), SR, None);
            t.gain_db = -2.0;
            h.send(perform_engine::core::Msg::Load { deck: 0, track: std::sync::Arc::new(t), gen }).unwrap();
            render(&mut c, secs(0.1));
            let s = h.snapshot().decks[0];
            let want = if gen == 1 { 0.0 } else { after };
            assert_eq!((s.gen, s.trim_db, s.gain_db), (gen, want, want - 2.0), "knob {knob}");
            h.command(Command::Trim { deck: 0, db: -4.0, knob }).unwrap();
            render(&mut c, 256);
        }
    }
}

fn wav(path: &std::path::Path, v: &[f32]) {
    let mut b = Vec::with_capacity(44 + 3 * v.len());
    let data = 3 * v.len() as u32;
    b.extend(b"RIFF");
    b.extend((36 + data).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend([1, 0, 2, 0]);
    b.extend(SR.to_le_bytes());
    b.extend((SR * 6).to_le_bytes());
    b.extend([6, 0, 24, 0]);
    b.extend(b"data");
    b.extend(data.to_le_bytes());
    for x in v {
        b.extend(&((x.clamp(-1.0, 1.0) * 8_388_607.0) as i32).to_le_bytes()[..3]);
    }
    std::fs::write(path, b).unwrap();
}

#[test]
fn two_hot_tracks_before_and_after() {
    let mix = hot_mix(16.0);
    let clip: Vec<f32> = mix.iter().map(|x| soft_clip(*x)).collect();
    let (lim, low) = limit(&mix, 256);
    let level = |v: &[f32]| 20.0 * rms(v).log10();
    println!("[limiter] two hot tracks, full faders: in {:+.1} dBTP; soft clip {:+.2} dBTP {:.1} dB RMS; limiter {:+.2} dBTP {:.1} dB RMS, up to {:.1} dB down",
        true_peak(&mix), true_peak(&clip), level(&clip), true_peak(&lim), level(&lim), -20.0 * low.log10());
    assert!(true_peak(&lim) <= -1.0);
    if let Some(dir) = std::env::var_os("SUMMIT_AB_DIR") {
        let dir = std::path::PathBuf::from(dir);
        wav(&dir.join("A - two hot tracks, old soft clip.wav"), &clip);
        wav(&dir.join("B - two hot tracks, new limiter.wav"), &lim);
        // The same at matched loudness, so the louder one doesn't win by being louder.
        let g = 10f32.powf(((level(&lim) - level(&clip)) as f32).min(0.0) / 20.0);
        wav(&dir.join("A2 - old soft clip, same loudness as B.wav"), &clip.iter().map(|x| x * g).collect::<Vec<_>>());
    }
}

/// [audit] A dynamic track (peaks far over its loudness) gets up to 4 dB more than its peaks allow, but
/// only with the master limiter behind it, and never while it plays.
#[test]
fn dynamic_tracks_lean_on_the_limiter() {
    use perform_engine::limiter::{auto_gain_over_db, BOOST_OVER_DB};
    // (LUFS, dBTP, safe gain, extra)
    for (l, p, safe, over) in [(-16.0, -0.5, 0.0, 4.0), (-14.0, -1.5, 0.5, 2.5), (-12.0, -0.2, 0.0, 1.0), (-20.0, -12.0, 6.0, 0.0), (-8.5, 1.0, -2.5, 0.0), (-11.0, 0.5, 0.0, 0.0)] {
        assert!((auto_gain_db(Some(l), Some(p)) - safe).abs() < 1e-9, "{l} {p}");
        assert!((auto_gain_over_db(Some(l), Some(p)) - over).abs() < 1e-9, "{l} {p}: {}", auto_gain_over_db(Some(l), Some(p)));
    }
    assert_eq!(auto_gain_over_db(Some(-20.0), None), 0.0);
    assert_eq!(auto_gain_over_db(None, Some(-3.0)), 0.0);
    assert!(BOOST_OVER_DB <= 4.0);

    let gain = |limiter_path: bool, limiter_on: bool| {
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        c.set_output_limiter(limiter_path);
        h.command(Command::Limiter { on: limiter_on }).unwrap();
        render(&mut c, 256);
        let mut t = perform_engine::Track::from_samples(sine(440.0, 4.0, 0.1), SR, None);
        (t.gain_db, t.gain_over_db) = (1.0, 3.0);
        h.send(perform_engine::core::Msg::Load { deck: 0, track: std::sync::Arc::new(t), gen: 1 }).unwrap();
        render(&mut c, 256);
        let at_load = snap(&mut h).decks[0].gain_db;
        // The snapshot says how much of it leans on the limiter (the app and the ledger show it).
        assert_eq!(snap(&mut h).decks[0].lean_db, at_load - 1.0);
        // Switching the limiter afterwards leaves the loaded track where it is.
        h.command(Command::Limiter { on: !limiter_on }).unwrap();
        render(&mut c, 256);
        assert_eq!(snap(&mut h).decks[0].gain_db, at_load);
        at_load
    };
    assert!((gain(true, true) - 4.0).abs() < 1e-9);
    assert!((gain(true, false) - 1.0).abs() < 1e-9);
    assert!((gain(false, true) - 1.0).abs() < 1e-9, "offline renders and an external mixer have no limiter behind them");
}
