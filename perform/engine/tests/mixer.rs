mod common;
use common::*;
use perform_engine::dsp::{crossfader_gains, eq_gain, fader_gain, headphone_mix, Isolator};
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
    let h = headphone_mix(false, 0.25, master, cue);
    assert!((h[0] - (0.75 * 0.1 + 0.25 * 0.5)).abs() < 1e-6);
    let s = headphone_mix(true, 0.3, master, cue);
    assert!((s[0] - 0.2).abs() < 1e-6, "left = mono cue");
    assert!((s[1] - 0.125).abs() < 1e-6, "right = mono master");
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
