mod common;
use common::*;
use perform_engine::dsp::{crossfader_gains, eq_gain, eq_gain_in, fader_gain, headphone_mix, Isolator};
use perform_engine::{Command, EqBand, HeadphoneMode};

#[test]
fn crossfader_curve() {
    let (a, b) = crossfader_gains(0.0);
    assert_eq!((a, b), (1.0, 0.0));
    let (a, b) = crossfader_gains(1.0);
    assert!(a.abs() < 1e-6 && b == 1.0);
    let (a, b) = crossfader_gains(0.5);
    assert_eq!((a, b), (1.0, 1.0), "dipless: both full in the middle");
    // monotonic
    let mut prev = crossfader_gains(0.0);
    for i in 1..=100 {
        let g = crossfader_gains(i as f64 / 100.0);
        assert!(g.0 <= prev.0 + 1e-6 && g.1 >= prev.1 - 1e-6);
        prev = g;
    }
    // symmetric
    for i in 0..=50 {
        let x = i as f64 / 100.0;
        let (a, _) = crossfader_gains(x);
        let (_, b) = crossfader_gains(1.0 - x);
        assert!((a - b).abs() < 1e-6);
    }
}

#[test]
fn headphone_blend_and_split() {
    let master = [0.5, -0.25];
    let cue = [0.1, 0.3];
    assert_eq!(headphone_mix(false, 0.0, master, cue), cue, "cue_mix 0 = cue only");
    assert_eq!(headphone_mix(false, 1.0, master, cue), master, "cue_mix 1 = master only");
    // Constant-power law: cos(m*pi/2)*cue + sin(m*pi/2)*master
    let h = headphone_mix(false, 0.25, master, cue);
    let gc = (0.25 * std::f32::consts::FRAC_PI_2).cos();
    let gm = (0.25 * std::f32::consts::FRAC_PI_2).sin();
    assert!((h[0] - (gc * 0.1 + gm * 0.5)).abs() < 1e-6);
    assert!((h[1] - (gc * 0.3 + gm * -0.25)).abs() < 1e-6);
    // Split Mono applies the same constant-power cue_mix balance to L (mono cue) and R (mono master).
    let s = headphone_mix(true, 0.3, master, cue);
    let gc_s = (0.3 * std::f32::consts::FRAC_PI_2).cos();
    let gm_s = (0.3 * std::f32::consts::FRAC_PI_2).sin();
    assert!((s[0] - gc_s * 0.2).abs() < 1e-6, "left = mono cue scaled by cue_mix");
    assert!((s[1] - gm_s * 0.125).abs() < 1e-6, "right = mono master scaled by cue_mix");
    let s_half = headphone_mix(true, 0.5, master, cue);
    let r2 = std::f32::consts::FRAC_1_SQRT_2;
    assert!((s_half[0] - r2 * 0.2).abs() < 1e-6 && (s_half[1] - r2 * 0.125).abs() < 1e-6);
}

#[test]
fn gain_curves() {
    assert_eq!(eq_gain(0.5), 1.0);
    assert_eq!(eq_gain(0.0), 0.0);
    assert!((eq_gain(1.0) - 1.9953).abs() < 1e-3, "+6 dB");
    assert_eq!(fader_gain(1.0), 1.0);
    assert_eq!(fader_gain(0.0), 0.0);
}

/// The three bands sum to an all-pass: unity magnitude at every frequency.
#[test]
fn isolator_flat_is_unity_magnitude() {
    for f in [30.0, 100.0, 220.0, 500.0, 1000.0, 2800.0, 6000.0, 15000.0] {
        let mut iso = Isolator::new(SR as f32);
        let x = left(&sine(f, 1.0, 0.5));
        let y: Vec<f32> = x.iter().map(|&v| { let (l, m, h) = iso.split(0, v); l + m + h }).collect();
        let r = rms(&y[24000..]) / rms(&x[24000..]);
        assert!((20.0 * r.log10()).abs() < 0.05, "{f} Hz: {:.3} dB", 20.0 * r.log10());
    }
}

fn noise(secs: f64) -> Vec<f32> {
    let mut seed = 777u32;
    (0..2 * (secs * SR as f64) as usize)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            ((seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.8
        })
        .collect()
}

/// Whole chain at flat EQ, filter off, unity faders: the headphone output is the track.
#[test]
fn chain_flat_is_unity() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    let src = noise(2.0);
    load(&mut h, 0, src.clone(), None);
    render(&mut core, secs(0.5)); // let the mixer smoothers settle
    h.command(Command::Play { deck: 0 }).unwrap();
    let out = render(&mut core, secs(1.0));
    // Skip the 4 ms fade-in; after it output == input sample for sample (position started at 0
    // on the first rendered block after play).
    let skip = 2 * 2048;
    let mut worst = 0f32;
    let mut at = 0;
    for i in skip..out.len() {
        let d = (out[i] - src[i]).abs();
        if d > worst { worst = d; at = i; }
    }
    assert!(worst < 1e-6, "max deviation {worst} at {at}: out {} src {}", out[at], src[at]);
    // Moving an EQ knob off flat and back returns to bit-exact output.
    h.command(Command::Eq { deck: 0, band: EqBand::High, value: 0.6 }).unwrap();
    let mid = render(&mut core, secs(0.2));
    assert!(mid.iter().all(|x| x.abs() <= 1.0), "no blow-up");
    h.command(Command::Eq { deck: 0, band: EqBand::High, value: 0.5 }).unwrap();
    render(&mut core, secs(0.3));
    let s = snap(&mut h);
    let start = (s.decks[0].position * SR as f64).round() as usize;
    let out = render(&mut core, 4800);
    let mut worst = 0f32;
    for i in 0..out.len() {
        worst = worst.max((out[i] - src[2 * start + i]).abs());
    }
    assert!(worst < 1e-6, "after returning to flat: {worst}");
}

#[test]
fn eq_kill_low() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(50.0, 3.0, 0.5), None);
    render(&mut core, 256);
    h.command(Command::Play { deck: 0 }).unwrap();
    let before = rms(&left(&render(&mut core, secs(0.5))[secs(0.1) * 2..]));
    h.command(Command::Eq { deck: 0, band: EqBand::Low, value: 0.0 }).unwrap();
    render(&mut core, secs(0.2));
    let after = rms(&left(&render(&mut core, secs(0.5))));
    let db = 20.0 * (after / before).log10();
    assert!(db < -20.0, "low kill only {db:.1} dB");
}

#[test]
fn filter_lowpass_and_highpass() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(5000.0, 3.0, 0.5), None);
    load(&mut h, 1, sine(60.0, 3.0, 0.5), None);
    h.command(Command::Crossfader { value: 0.0 }).unwrap();
    render(&mut core, 256);
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(0.1));
    let before = rms(&left(&render(&mut core, secs(0.3))));
    h.command(Command::Filter { deck: 0, value: 0.1 }).unwrap();
    render(&mut core, secs(0.3));
    let after = rms(&left(&render(&mut core, secs(0.3))));
    assert!(20.0 * (after / before).log10() < -24.0, "LPF should cut 5 kHz");
    // HPF on deck B cuts 60 Hz.
    h.command(Command::Pause { deck: 0 }).unwrap();
    h.command(Command::Crossfader { value: 1.0 }).unwrap();
    h.command(Command::Play { deck: 1 }).unwrap();
    render(&mut core, secs(0.1));
    let before = rms(&left(&render(&mut core, secs(0.3))));
    h.command(Command::Filter { deck: 1, value: 0.9 }).unwrap();
    render(&mut core, secs(0.3));
    let after = rms(&left(&render(&mut core, secs(0.3))));
    assert!(20.0 * (after / before).log10() < -24.0, "HPF should cut 60 Hz");
}

#[test]
fn cue_bus_and_split_routing() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 2.0, 0.4), None); // deck A: on master (crossfader at A)
    load(&mut h, 1, sine(1000.0, 2.0, 0.4), None); // deck B: cue only (crossfader away, PFL on)
    h.command(Command::Crossfader { value: 0.0 }).unwrap();
    h.command(Command::Pfl { deck: 1, on: true }).unwrap();
    h.command(Command::CueMix { value: 0.5 }).unwrap();
    h.command(Command::HeadphoneMode { mode: HeadphoneMode::Split }).unwrap();
    render(&mut core, 256);
    h.command(Command::Play { deck: 0 }).unwrap();
    h.command(Command::Play { deck: 1 }).unwrap();
    render(&mut core, secs(0.1));
    let out = render(&mut core, secs(0.25));
    let l: Vec<f32> = out.chunks(2).map(|c| c[0]).collect();
    let r: Vec<f32> = out.chunks(2).map(|c| c[1]).collect();
    assert!((dominant_freq(&l, 300.0, 1200.0, 10.0) - 1000.0).abs() < 15.0, "left = cue (deck B)");
    assert!((dominant_freq(&r, 300.0, 1200.0, 10.0) - 440.0).abs() < 15.0, "right = master (deck A)");
    let s = snap(&mut h);
    assert!(s.master_level[0] > 0.3 && s.cue_level[0] > 0.3);
    // Blend, cue only: only deck B.
    h.command(Command::HeadphoneMode { mode: HeadphoneMode::Blend }).unwrap();
    h.command(Command::CueMix { value: 0.0 }).unwrap();
    render(&mut core, secs(0.1));
    let out = left(&render(&mut core, secs(0.25)));
    assert!((dominant_freq(&out, 300.0, 1200.0, 10.0) - 1000.0).abs() < 15.0);
}

/// Level of a sine through the deck's strip after `cmds`, dB against the plain deck.
fn strip_db(hz: f64, cmds: &[Command]) -> f64 {
    let run = |cmds: &[Command]| {
        let (mut core, mut h) = core();
        unity_mixer(&mut h);
        load(&mut h, 0, sine(hz, 3.0, 0.2), None);
        render(&mut core, 256);
        cmds.iter().for_each(|c| h.command(*c).unwrap());
        h.command(Command::Play { deck: 0 }).unwrap();
        render(&mut core, secs(0.5));
        rms(&left(&render(&mut core, secs(1.0)))) as f64
    };
    20.0 * (run(cmds) / run(&[])).log10()
}

/// [r37] The mixer's two modes: EQ leaves a band 26 dB down, isolator takes it out.
#[test]
fn eq_mode_and_isolator_mode() {
    assert!((20.0 * eq_gain_in(0.0, false).log10() + 26.0).abs() < 0.01);
    assert_eq!(eq_gain_in(0.0, true), 0.0);
    assert_eq!((eq_gain_in(0.5, false), eq_gain_in(1.0, false)), (1.0, eq_gain(1.0)));
    // ([r41] EQ mode is a DJ EQ: its shelves have arrived at 50 Hz and 16 kHz and its bell is deepest at 1 kHz; the
    // isolator's bands are measured where they always were.)
    for (band, hz, eq_hz) in [(EqBand::Low, 50.0, 50.0), (EqBand::Mid, 800.0, 1000.0), (EqBand::High, 9000.0, 16000.0)] {
        let cut = Command::Eq { deck: 0, band, value: 0.0 };
        let (eq, iso) = (strip_db(eq_hz, &[Command::EqIsolator { on: false }, cut]), strip_db(hz, &[Command::EqIsolator { on: true }, cut]));
        println!("[eq] {hz} Hz all the way down: EQ {eq:.1} dB, isolator {iso:.1} dB");
        assert!((eq + 26.0).abs() < 2.0, "{hz} Hz, EQ: {eq:.1} dB");
        // (The mids' kill: 32 dB at its centre since the isolator's low crossover went up to 290 Hz for the bass kill.)
        assert!(iso < if band == EqBand::Mid { -32.0 } else { -35.0 }, "{hz} Hz, isolator: {iso:.1} dB");
        // Switched while a knob is down: the same as switched before.
        let after = strip_db(eq_hz, &[cut, Command::EqIsolator { on: false }]);
        assert!((after - eq).abs() < 0.1);
    }
}

/// [r37] The DJ filter: 24 dB/octave with a body at the cutoff; the deck's knob and the colour FX are the same filter.
#[test]
fn filter_is_steep_and_has_a_body() {
    use perform_engine::dsp::{high_pass_hz, low_pass_hz};
    for (v, colour) in [(0.25, false), (0.75, false), (0.25, true), (0.75, true)] {
        let a = ((f64::abs(v - 0.5) - 0.02) / 0.48) as f32;
        let fc = if v < 0.5 { low_pass_hz(a) } else { high_pass_hz(a) } as f64;
        let turn = |shape: (f64, f64, f64)| {
            let shape = Command::FilterShape { resonance: shape.0, width: shape.1, drive: shape.2 };
            if colour {
                vec![shape, Command::ColourSelect { kind: perform_engine::fx::ColourKind::Filter }, Command::Colour { deck: 0, value: v }]
            } else {
                vec![shape, Command::Filter { deck: 0, value: v }]
            }
        };
        let out = |oct: f64| fc * if v < 0.5 { 2f64.powf(oct) } else { 2f64.powf(-oct) };
        let at = |oct: f64, s: (f64, f64, f64)| strip_db(out(oct), &turn(s));
        let plain = (0.4, 1.0, 0.0);
        let (body, one, two, pass) = (at(0.0, plain), at(1.0, plain), at(2.0, plain), at(-3.0, plain));
        println!("[filter] knob {v} colour {colour}: {fc:.0} Hz: at the cutoff {body:+.1} dB, an octave out {one:.1}, two {two:.1}, passed {pass:+.1}");
        // (A lone tone at the cutoff is all there is: it is held at the dry sound's loudness. In music the resonance
        // is a part of the whole and stands out of it: tests/fx_full.rs.)
        assert!((-0.5..0.7).contains(&body), "body {body}");
        assert!((18.0..32.0).contains(&(one - two)), "slope {}", one - two);
        assert!(pass.abs() < 0.7, "what passes is as loud as before: {pass}");
        // Resonance: from none to a lot, but held in check.
        let (dry, wet) = (at(0.0, (0.0, 1.0, 0.0)), at(0.0, (1.0, 1.0, 0.0)));
        println!("[filter]   at the cutoff: resonance 0 {dry:+.1} dB, full {wet:+.1} dB");
        assert!(dry < 0.5 && wet > dry && wet < 1.0, "{dry} {wet}");
        // Width: a band around the cutoff, that much louder; what a plain filter lets through goes.
        let (mid, far) = (at(0.0, (0.4, 0.1, 0.0)), at(-3.0, (0.4, 0.1, 0.0)));
        println!("[filter]   width 0.1: at the cutoff {mid:+.1} dB, three octaves in {far:.1} dB");
        assert!(far < -18.0 && mid > -3.0, "{mid} {far}");
        // Drive: warmer, about as loud.
        let hot = at(-3.0, (0.4, 1.0, 1.0));
        assert!(hot.abs() < 5.0, "drive changes the level by {hot}");
    }
}

/// [r37] The filter in the centre is not there at all, whatever its settings; and nothing it can be set to blows up.
#[test]
fn filter_off_is_bit_exact_and_on_is_tame() {
    let run = |cmds: &[Command]| {
        let (mut core, mut h) = core();
        unity_mixer(&mut h);
        load(&mut h, 0, clicks(126.0, 0.0, 6.0), None);
        render(&mut core, 256);
        cmds.iter().for_each(|c| h.command(*c).unwrap());
        h.command(Command::Play { deck: 0 }).unwrap();
        let mut out = render(&mut core, secs(0.5));
        for i in 0..80 {
            if cmds.len() > 1 {
                h.command(Command::Filter { deck: 0, value: [0.0, 1.0, 0.3, 0.8, 0.5][i % 5] }).unwrap();
            }
            out.extend(render(&mut core, 1500));
        }
        out
    };
    let shape = |r, w, d| Command::FilterShape { resonance: r, width: w, drive: d };
    assert_eq!(run(&[]), run(&[shape(1.0, 0.0, 1.0)]));
    for s in [shape(1.0, 0.0, 1.0), shape(1.0, 1.0, 0.0), shape(0.0, 0.5, 0.3)] {
        let x = run(&[s, Command::Volume { deck: 0, value: 1.0 }]);
        let peak = x.iter().fold(0f32, |m, v| m.max(v.abs()));
        println!("[filter] thrown about with {s:?}: peak {peak:.2}");
        assert!(x.iter().all(|v| v.is_finite()) && peak < 4.0, "{s:?}: {peak}");
    }
}

/// [r37] Smash: denser (the quiet between the beats comes up, or it is dirtier), about as loud, gone in the centre.
#[test]
fn smash_is_denser_not_louder() {
    let run = |v: f64| {
        let (mut core, mut h) = core();
        unity_mixer(&mut h);
        let mut x = sine(300.0, 6.0, 0.02);
        for (i, f) in x.chunks_exact_mut(2).enumerate() {
            let t = i as f64 / SR as f64 % 0.5;
            let y = (0.6 * (-t * 12.0).exp() * (2.0 * std::f64::consts::PI * 700.0 * t).sin()) as f32;
            f[0] += y;
            f[1] += y;
        }
        load(&mut h, 0, x, None);
        render(&mut core, 256);
        h.command(Command::ColourSelect { kind: perform_engine::fx::ColourKind::Smash }).unwrap();
        h.command(Command::Colour { deck: 0, value: v }).unwrap();
        h.command(Command::Play { deck: 0 }).unwrap();
        render(&mut core, secs(2.0));
        left(&render(&mut core, secs(2.0)))
    };
    let crest = |x: &[f32]| 20.0 * (x.iter().fold(0f32, |m, v| m.max(v.abs())) / rms(x)).log10();
    let dry = run(0.5);
    for v in [0.0, 0.25, 0.75, 1.0] {
        let y = run(v);
        let louder = 20.0 * (rms(&y) / rms(&dry)).log10();
        println!("[smash] knob {v}: {louder:+.1} dB, crest {:.1} dB (dry {:.1})", crest(&y), crest(&dry));
        assert!(y.iter().all(|x| x.is_finite()) && louder.abs() < 3.0, "{v}: {louder} dB");
        // The quiet just before each beat against the beat itself.
        let depth = |x: &[f32]| {
            let lv: Vec<f32> = x.chunks(480).map(rms).collect();
            20.0 * (lv.iter().fold(0f32, |m, v| m.max(*v)) / lv.iter().fold(9f32, |m, v| m.min(*v))).log10()
        };
        println!("[smash]   loudest to quietest 10 ms: {:.1} dB (dry {:.1})", depth(&y), depth(&dry));
        assert!(depth(&y) < depth(&dry) - 2.0 && crest(&y) < crest(&dry) + 1.5, "{v}: no denser, or its hits stick out");
    }
}

/// A sine through the DJ filter on its own: (level at that frequency, everything else), dB against what went in.
fn dj_sine(knob: f64, shape: (f64, f64, f64), hz: f64, amp: f32) -> (f64, f64) {
    use perform_engine::djfilter::{DjFilter, Shape};
    let sr = 48_000.0f64;
    let mut f = DjFilter::new(sr as f32);
    f.set_shape(Shape { resonance: shape.0, width: shape.1, drive: shape.2 });
    f.set_knob(knob);
    let w = |i: usize| i as f64 * hz / sr * std::f64::consts::TAU;
    let mut x: Vec<f32> = (0..2 * sr as usize).flat_map(|i| [(w(i).sin() as f32) * amp; 2]).collect();
    x.chunks_mut(128).for_each(|c| f.process(c));
    let y: Vec<(usize, f64)> = x.chunks(2).enumerate().skip(sr as usize).map(|(i, c)| (i, c[0] as f64)).collect();
    let n = y.len() as f64;
    let (a, b) = y.iter().fold((0.0, 0.0), |(a, b), (i, v)| (a + v * w(*i).sin(), b + v * w(*i).cos()));
    let (a, b) = (2.0 * a / n, 2.0 * b / n);
    let rest = (y.iter().map(|(i, v)| (v - a * w(*i).sin() - b * w(*i).cos()).powi(2)).sum::<f64>() / n).sqrt();
    let db = |v: f64| 20.0 * (v / amp as f64).max(1e-9).log10();
    (db(a.hypot(b)), db(rest * std::f64::consts::SQRT_2))
}

/// [sfx] The resonance at any cutoff and level: a lone tone on it is never louder than it was dry; and high
/// up, where the harmonics of a bent wave would fold back as noise, it makes next to none (it was −3 dB of noise
/// at 11 kHz, full resonance, a full-level sound).
#[test]
fn filter_resonance_is_held_cleanly() {
    use perform_engine::dsp::{high_pass_hz, low_pass_hz};
    for knob in [0.1, 0.3, 0.44, 0.7, 0.9, 1.0] {
        let a = ((f64::abs(knob - 0.5) - 0.02) / 0.48) as f32;
        let fc = (if knob < 0.5 { low_pass_hz(a) } else { high_pass_hz(a) } as f64).round();
        let (quiet, _) = dj_sine(knob, (1.0, 1.0, 0.0), fc, 0.03);
        let (loud, noise) = dj_sine(knob, (1.0, 1.0, 0.0), fc, 1.0);
        println!("[filter] knob {knob} ({fc} Hz), full resonance: quiet {quiet:+.1} dB, loud {loud:+.1} dB, the rest {noise:.1} dB");
        assert!(loud < 2.0 && loud > -4.0, "{knob}: {loud}");
        if fc < 9000.0 {
            assert!(quiet > -1.0 && quiet < 0.7, "{knob}: {quiet}");
        }
        if fc > 6000.0 {
            // (Every harmonic is above half the sample rate: the rest is what folded back.)
            assert!(noise < -35.0, "{knob}: {noise}");
        }
    }
}

/// [sfx] Just off the centre the filter is plain: no resonant bump under the bass or at the very top.
#[test]
fn filter_is_plain_next_to_the_centre() {
    for (knob, hz) in [(0.53, 25.0), (0.53, 35.0), (0.53, 60.0), (0.47, 12000.0), (0.47, 16000.0)] {
        let (at, _) = dj_sine(knob, (1.0, 1.0, 0.0), hz, 0.1);
        println!("[filter] knob {knob}, full resonance, {hz} Hz: {at:+.1} dB");
        assert!(at < 1.0 && at > -6.0, "{knob} {hz}: {at}");
    }
}

/// [sfx] Drive: loud or quiet, the sound keeps its level; the top stays, next to nothing folds back.
#[test]
fn filter_drive_keeps_the_level() {
    let hot = |hz: f64, amp: f32| dj_sine(0.46, (0.0, 1.0, 1.0), hz, amp);
    let (mid, quiet, full) = (hot(1000.0, 0.5).0, hot(1000.0, 0.05).0, hot(1000.0, 1.0).0);
    // (9 kHz: every harmonic is above half the sample rate, so the rest is what folded back.)
    let (top, folded) = (hot(9000.0, 0.05).0, hot(9001.0, 0.5).1);
    println!("[filter] full drive: 1 kHz at 0.05 {quiet:+.1} dB, at 0.5 {mid:+.1} dB, at 1.0 {full:+.1} dB; 9 kHz {top:+.1} dB; folded back {folded:.1} dB");
    assert!(mid.abs() < 2.5 && quiet.abs() < 1.5 && full > -8.0, "{quiet} {mid} {full}");
    assert!(top > quiet - 2.0, "the top is dulled: {top} against {quiet}");
    assert!(folded < -60.0, "{folded}");
}

/// [audit] The isolator's low kill takes the bassline out (120 Hz at least 30 dB down), the EQ keeps its curve, and
/// in both modes the bands add up flat.
#[test]
fn isolator_low_kill_is_deep_and_the_bands_add_up() {
    let low = |v: f64| Command::Eq { deck: 0, band: EqBand::Low, value: v };
    let (iso_on, iso_off) = (Command::EqIsolator { on: true }, Command::EqIsolator { on: false });
    let (iso120, iso60) = (strip_db(120.0, &[iso_on, low(0.0)]), strip_db(60.0, &[iso_on, low(0.0)]));
    let (eq120, eq60) = (strip_db(120.0, &[iso_off, low(0.0)]), strip_db(60.0, &[iso_off, low(0.0)]));
    println!("[isolator] low kill: 120 Hz {iso120:.1} dB, 60 Hz {iso60:.1} dB; EQ: 120 Hz {eq120:.1} dB, 60 Hz {eq60:.1} dB");
    assert!(iso120 < -30.0 && iso60 < -50.0, "{iso120} {iso60}");
    // ([r41] The EQ is a low shelf now, see tests/dj_eq.rs: 120 Hz 19 dB down, 60 Hz 25 dB.)
    assert!((eq120 + 19.1).abs() < 1.0 && (eq60 + 24.9).abs() < 1.0, "the EQ's curve moved: {eq120} {eq60}");
    // Switched to the isolator and back: the EQ's curve again.
    assert!((strip_db(120.0, &[iso_on, iso_off, low(0.0)]) - eq120).abs() < 0.05);
    // All three up by 6 dB: every frequency up by 6 dB (the bands add up), around both crossovers.
    // ([r41] The isolator's whole bands; the EQ's shelves and bell overlap instead, and all up is +2 to +6 dB.)
    for mode in [iso_on, iso_off] {
        let up: Vec<Command> = [EqBand::Low, EqBand::Mid, EqBand::High].into_iter().map(|band| Command::Eq { deck: 0, band, value: 1.0 }).collect();
        for hz in [60.0, 150.0, 220.0, 300.0, 420.0, 1000.0, 2800.0, 6000.0] {
            let db = strip_db(hz, &[vec![mode], up.clone()].concat());
            if mode == iso_on {
                assert!((db - 6.02).abs() < 0.15, "{mode:?} {hz} Hz: {db:.2} dB");
            } else {
                assert!((1.5..=6.3).contains(&db), "{mode:?} {hz} Hz: {db:.2} dB");
            }
        }
        // And one band away from the kill, the knob at the centre leaves no trace.
        assert!(strip_db(300.0, &[mode]).abs() < 0.01);
    }
}
