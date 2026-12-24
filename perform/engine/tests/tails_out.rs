//! [fx] Tails on every way out: every echo, delay and reverb (Beat FX and colour FX) against every way a DJ leaves it.
//! The wet sound alone is measured: the same set played twice, once without the effect, and the difference taken.
//! `cargo test --test tails_out -- --nocapture` prints the table.
mod common;
use common::*;
use perform_engine::command::{EqBand, XfSide};
use perform_engine::core::{Core, CoreHandle};
use perform_engine::fx::{ColourKind, FxKind, MASTER};
use perform_engine::Command as C;

const BPM: f64 = 128.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fx {
    Beat(FxKind, u8),
    Colour(ColourKind),
}

/// A beat of a 440 Hz tone, with a low thump under it on the quarters.
fn music(len: f64, bpm: f64) -> Vec<f32> {
    let step = 30.0 / bpm * SR as f64;
    let mut v = Vec::with_capacity(2 * secs(len));
    for i in 0..secs(len) {
        let at = (i as f64 % step) as f32 / SR as f32;
        let e = (at / 0.004).min(1.0) * (-at / 0.07).exp();
        let t = i as f32 / SR as f32 % 1.0;
        let kick = (i as f64 % (2.0 * step)) as f32 / SR as f32;
        let s = 0.3 * e * (2.0 * std::f32::consts::PI * 440.0 * t).sin() + 0.3 * (kick / 0.003).min(1.0) * (-kick / 0.09).exp() * (2.0 * std::f32::consts::PI * 60.0 * kick).sin();
        v.extend([s, s]);
    }
    v
}

fn rig(fx: Fx, deck: u8, with: bool) -> (Core, CoreHandle) {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, deck, music(60.0, BPM), Some(BPM));
    render(&mut c, 256);
    let mut m = vec![C::Volume { deck, value: 1.0 }];
    match fx {
        Fx::Beat(kind, unit) => {
            m.extend([C::FxSelect { unit, kind }, C::FxChannel { unit, channel: deck }, C::FxDepth { unit, value: 0.7 }]);
        }
        Fx::Colour(kind) => m.push(C::ColourSelect { kind }),
    }
    m.push(C::Play { deck });
    m.iter().for_each(|m| h.command(m.clone()).unwrap());
    render(&mut c, secs(1.0) / 256 * 256);
    if with {
        h.command(match fx {
            Fx::Beat(_, unit) => C::FxOn { unit, on: true },
            Fx::Colour(_) => C::Colour { deck, value: 0.85 },
        })
        .unwrap();
    }
    render(&mut c, secs(4.0) / 256 * 256);
    (c, h)
}

fn db(y: &[f32]) -> f64 {
    20.0 * (rms(y) as f64).max(1e-9).log10()
}
/// Largest fourth difference (dBFS): a click.
fn rough(y: &[f32]) -> f64 {
    let m = left(y).windows(5).map(|w| ((w[0] + w[4] - 4.0 * (w[1] + w[3]) + 6.0 * w[2]) / 16.0).abs()).fold(1e-12f32, f32::max);
    20.0 * (m as f64).log10()
}

/// A way out: commands (the effect's own ones only go to the set with the effect), then a new track or not.
struct Way {
    name: &'static str,
    both: Vec<C>,
    fx_only: Vec<C>,
    new_track: bool,
    /// A DJ expects the tail to ring on.
    rings: bool,
}

fn ways(fx: Fx, deck: u8) -> Vec<Way> {
    let w = |name, both: Vec<C>, fx_only: Vec<C>, rings| Way { name, both, fx_only, new_track: false, rings };
    let off = match fx {
        Fx::Beat(_, unit) => C::FxOn { unit, on: false },
        Fx::Colour(_) => C::Colour { deck, value: 0.5 },
    };
    let mut v = vec![
        w("effect off", vec![], vec![off.clone()], true),
        w("channel fader", vec![C::Volume { deck, value: 0.0 }], vec![], true),
        w("crossfader", vec![C::CrossfaderAssign { deck, side: XfSide::A }, C::Crossfader { value: 1.0 }], vec![], true),
        w("stop", vec![C::Pause { deck }], vec![], true),
        w("eject", vec![C::Eject { deck }], vec![], true),
        Way { name: "new track loaded", both: vec![], fx_only: vec![], new_track: true, rings: true },
        w("EQ kill", [EqBand::Low, EqBand::Mid, EqBand::High].map(|band| C::Eq { deck, band, value: 0.0 }).to_vec(), vec![], true),
    ];
    match fx {
        Fx::Beat(_, unit) => {
            // The one way to stop a tail: choose another effect.
            v.push(w("off, then effect changed", vec![], vec![off.clone(), C::FxSelect { unit, kind: FxKind::Filter }], false));
            v.push(w("channel changed", vec![], vec![C::FxChannel { unit, channel: 1 - deck.min(1) }], true));
            v.push(w("off, channel to master", vec![], vec![off, C::FxChannel { unit, channel: MASTER }], true));
        }
        Fx::Colour(_) => v.push(w("centre, then effect changed", vec![], vec![off, C::ColourSelect { kind: ColourKind::Crush }], false)),
    }
    v
}

/// (wet before, wet 0.25..1.25 s after, wet 20..21 s after, roughest wet around the way out against before), dB.
fn measure(fx: Fx, deck: u8, way: &Way) -> (f64, f64, f64, f64) {
    let mut out = Vec::new();
    for with in [true, false] {
        let (mut c, mut h) = rig(fx, deck, with);
        let mut y = render(&mut c, secs(0.5) / 256 * 256);
        way.both.iter().for_each(|m| h.command(m.clone()).unwrap());
        // (The effect's own steps a tenth of a second apart, as a hand does them.)
        for (i, m) in way.fx_only.iter().enumerate() {
            if i > 0 {
                y.extend(render(&mut c, secs(0.1) / 256 * 256));
            }
            if with {
                h.command(m.clone()).unwrap();
            }
        }
        if way.new_track {
            load(&mut h, deck, music(60.0, 93.0), Some(93.0));
            h.command(C::Play { deck }).unwrap();
        }
        y.extend(render(&mut c, secs(21.0) / 256 * 256));
        out.push(y);
    }
    let wet: Vec<f32> = out[0].iter().zip(&out[1]).map(|(a, b)| a - b).collect();
    assert!(wet.iter().all(|x| x.is_finite()));
    let at = |s: f64| 2 * (secs(s) / 256 * 256);
    let before = db(&wet[..at(0.5)]);
    let t = 0.5 + 0.1 * way.fx_only.len().saturating_sub(1) as f64;
    (before, db(&wet[at(t + 0.25)..at(t + 1.25)]), db(&wet[at(20.0)..at(21.0)]), rough(&wet[at(0.5)..at(t + 0.5)]) - rough(&wet[..at(0.5)]))
}

fn all() -> Vec<Fx> {
    let mut v = Vec::new();
    for unit in [0u8, 1] {
        for k in [FxKind::Echo, FxKind::PingPong, FxKind::Delay, FxKind::Spiral, FxKind::Reverb] {
            v.push(Fx::Beat(k, unit));
        }
    }
    v.extend([Fx::Colour(ColourKind::Space), Fx::Colour(ColourKind::DubEcho)]);
    v
}

#[test]
fn every_tail_rings_on_every_way_out_and_none_clicks() {
    let mut bad = Vec::new();
    println!("| effect | way out | wet before | 0.25-1.25 s after | 20 s after | roughness | verdict |");
    for fx in all() {
        for deck in [0u8, 2] {
            for way in ways(fx, deck) {
                // (Deck 3 stands for "another deck count": a deck beyond the first two is not rendered once empty.)
                if deck == 2 && !matches!(way.name, "eject" | "effect off" | "new track loaded") {
                    continue;
                }
                // (The second unit is the same code: the ways that go through the unit itself.)
                if matches!(fx, Fx::Beat(_, 1)) && (deck == 2 || !matches!(way.name, "effect off" | "channel fader" | "channel changed" | "eject")) {
                    continue;
                }
                let (before, after, late, click) = measure(fx, deck, &way);
                // (Delay is one clean repeat by design: it is over within the beat, whatever the way out.)
                let one_repeat = matches!(fx, Fx::Beat(FxKind::Delay, _));
                let rang = after > before - 20.0 || one_repeat && way.rings && after > before - 40.0;
                // (Moved to another channel, an echo no longer steps back under its track: the same hits, up to 7 dB louder.)
                let most = if way.name == "channel changed" { 7.5 } else { 6.0 };
                let verdict = if click > most { "CLICK" } else if rang { "rings" } else if after < before - 50.0 { "cut" } else { "fades fast" };
                println!("| {fx:?} deck {} | {} | {before:.1} | {after:.1} | {late:.1} | {click:+.1} | {verdict} |", deck + 1, way.name);
                if click > most || rang != way.rings {
                    bad.push(format!("{fx:?} deck {} {}: {verdict} ({before:.1} -> {after:.1} dB, roughness {click:+.1})", deck + 1, way.name));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Nothing rings forever: at the longest settings, with nothing going in any more, every tail is gone in the end; and the
/// one way to stop a tail at once (choose another effect) leaves silence within a tenth of a second.
#[test]
fn every_tail_ends_and_can_be_stopped() {
    for fx in all() {
        let deck = 0;
        let (mut c, mut h) = rig(fx, deck, true);
        let mut m = vec![];
        match fx {
            Fx::Beat(_, unit) => m.extend([C::FxBeats { unit, beats: 16.0 }, C::FxDepth { unit, value: 1.0 }, C::FxParam { unit, value: 0.5 }]),
            Fx::Colour(kind) => m.extend([C::ColourParam { kind, value: 1.0 }, C::Colour { deck, value: 1.0 }]),
        }
        m.iter().for_each(|m| h.command(m.clone()).unwrap());
        render(&mut c, secs(20.0) / 256 * 256);
        h.command(C::Eject { deck }).unwrap();
        h.command(match fx {
            Fx::Beat(_, unit) => C::FxOn { unit, on: false },
            Fx::Colour(_) => C::Colour { deck, value: 0.5 },
        })
        .unwrap();
        let y = render(&mut c, secs(4.0) / 256 * 256);
        assert!(db(&y) > -60.0, "{fx:?}: no tail at the longest settings ({:.1} dB)", db(&y));
        // Stopped: another effect.
        h.command(match fx {
            Fx::Beat(_, unit) => C::FxSelect { unit, kind: FxKind::Flanger },
            Fx::Colour(_) => C::ColourSelect { kind: ColourKind::Filter },
        })
        .unwrap();
        let y = render(&mut c, secs(0.3) / 256 * 256);
        assert!(db(&y[2 * secs(0.1)..]) < -100.0, "{fx:?}: not stopped by another effect ({:.1} dB)", db(&y[2 * secs(0.1)..]));
        assert!(rough(&y) < -50.0, "{fx:?}: stopping it clicks ({:.1})", rough(&y));
    }
    // Left alone at the longest settings: gone within four minutes.
    for fx in all() {
        let deck = 0;
        let (mut c, mut h) = rig(fx, deck, true);
        let mut m = vec![];
        match fx {
            Fx::Beat(_, unit) => m.extend([C::FxBeats { unit, beats: 16.0 }, C::FxDepth { unit, value: 1.0 }]),
            Fx::Colour(kind) => m.extend([C::ColourParam { kind, value: 1.0 }, C::Colour { deck, value: 1.0 }]),
        }
        m.iter().for_each(|m| h.command(m.clone()).unwrap());
        render(&mut c, secs(20.0) / 256 * 256);
        h.command(C::Eject { deck }).unwrap();
        h.command(match fx {
            Fx::Beat(_, unit) => C::FxOn { unit, on: false },
            Fx::Colour(_) => C::Colour { deck, value: 0.5 },
        })
        .unwrap();
        render(&mut c, secs(240.0) / 256 * 256);
        let y = render(&mut c, secs(1.0) / 256 * 256);
        assert!(y.iter().all(|x| *x == 0.0), "{fx:?}: still ringing after four minutes ({:.1} dB)", db(&y));
    }
}

/// Echo out onto the next track: with its own deck out of the mix and one other deck playing in it, the repeats go to
/// that deck's beat (the half or double nearest); with its own deck still heard, or no single deck to go to, never.
#[test]
fn an_echo_out_lands_on_the_next_tracks_beat() {
    let time = |a: f64, b: f64, third: bool, out: &[C]| {
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        load(&mut h, 0, music(40.0, a), Some(a));
        load(&mut h, 1, music(40.0, b), Some(b));
        if third {
            load(&mut h, 2, music(40.0, 100.0), Some(100.0));
        }
        render(&mut c, 256);
        let mut m = vec![C::FxSelect { unit: 0, kind: FxKind::Echo }, C::FxChannel { unit: 0, channel: 0 }, C::FxBeats { unit: 0, beats: 1.0 }, C::FxDepth { unit: 0, value: 0.8 }];
        for deck in 0..if third { 3 } else { 2 } {
            m.extend([C::Volume { deck, value: 1.0 }, C::Play { deck }]);
        }
        m.push(C::FxOn { unit: 0, on: true });
        m.iter().for_each(|m| h.command(m.clone()).unwrap());
        render(&mut c, secs(3.0) / 256 * 256);
        let before = snap(&mut h).fx[0].time_ms;
        assert!((before - 60000.0 / a).abs() < 0.5, "on its own deck: {before} ms at {a} BPM");
        out.iter().for_each(|m| h.command(m.clone()).unwrap());
        let y = render(&mut c, secs(1.5) / 256 * 256);
        assert!(rough(&y) < -30.0, "{a} onto {b}: {:.1}", rough(&y));
        snap(&mut h).fx[0].time_ms
    };
    let fader = [C::Volume { deck: 0, value: 0.0 }];
    let close = |got: f64, want: f64, what: &str| assert!((got - want).abs() < 0.5, "{what}: {got:.1} ms, {want:.1} wanted");
    close(time(128.0, 120.0, false, &fader), 500.0, "128 onto 120, fader down");
    close(time(128.0, 120.0, false, &[C::Pause { deck: 0 }]), 500.0, "128 onto 120, stopped");
    close(time(128.0, 120.0, false, &[C::Eject { deck: 0 }]), 500.0, "128 onto 120, ejected");
    close(time(128.0, 120.0, false, &[C::CrossfaderAssign { deck: 0, side: XfSide::A }, C::Crossfader { value: 1.0 }]), 500.0, "128 onto 120, crossfader");
    close(time(120.0, 90.0, false, &fader), 60000.0 / 90.0, "120 onto 90");
    close(time(140.0, 70.0, false, &fader), 60000.0 / 140.0, "140 onto 70: half time, nothing to change");
    close(time(87.0, 172.0, false, &fader), 2.0 * 60000.0 / 172.0, "87 onto 172");
    // Its own deck still in the mix, or two others playing: it stays on its own beat.
    close(time(128.0, 120.0, false, &[C::Volume { deck: 0, value: 0.6 }]), 60000.0 / 128.0, "still heard");
    close(time(128.0, 120.0, false, &[]), 60000.0 / 128.0, "nothing done");
    close(time(128.0, 120.0, true, &fader), 60000.0 / 128.0, "two others playing");
    close(time(128.0, 120.0, false, &[C::Volume { deck: 0, value: 0.0 }, C::Volume { deck: 1, value: 0.0 }]), 60000.0 / 128.0, "no one heard");
}

/// How much of `x` is a tone at `hz` (dB).
fn tone(x: &[f32], hz: f64) -> f64 {
    let (mut re, mut im) = (0f64, 0f64);
    for (i, v) in x.iter().enumerate() {
        let w = 2.0 * std::f64::consts::PI * hz * i as f64 / SR as f64;
        re += *v as f64 * w.cos();
        im += *v as f64 * w.sin();
    }
    20.0 * (2.0 * (re * re + im * im).sqrt() / x.len() as f64).max(1e-12).log10()
}

/// Echo and Spiral are wide, the bass stays in the middle: the 60 Hz of a kick has no side to speak of, the 440 Hz has.
#[test]
fn wide_repeats_keep_the_bass_in_the_middle() {
    for kind in [FxKind::Echo, FxKind::Spiral] {
        let mut out = Vec::new();
        for with in [true, false] {
            let (mut c, _h) = rig(Fx::Beat(kind, 0), 0, with);
            out.push(render(&mut c, secs(4.0) / 256 * 256));
        }
        let wet: Vec<f32> = out[0].iter().zip(&out[1]).map(|(a, b)| a - b).collect();
        let mid: Vec<f32> = wet.chunks(2).map(|x| 0.5 * (x[0] + x[1])).collect();
        let side: Vec<f32> = wet.chunks(2).map(|x| 0.5 * (x[0] - x[1])).collect();
        let (low, high) = (tone(&side, 60.0) - tone(&mid, 60.0), tone(&side, 440.0) - tone(&mid, 440.0));
        println!("[wide] {kind:?}: side against middle {low:.1} dB at 60 Hz, {high:.1} dB at 440 Hz");
        assert!(low < -40.0, "{kind:?}: bass on the sides ({low:.1} dB)");
        assert!(high > -14.0, "{kind:?}: not wide ({high:.1} dB)");
    }
}

// ------------------------------------------------------------------ clean on a big system

/// Stereo pink noise (a common part and a smaller one of its own on each side), about −17 dBFS.
fn pink(len: f64, seed: u32) -> Vec<f32> {
    let mut s = [seed | 1, seed.wrapping_mul(2654435761) | 1, seed.wrapping_mul(40503) | 1];
    let mut z = [[0f32; 3]; 3];
    let mut v = Vec::with_capacity(2 * secs(len));
    for _ in 0..secs(len) {
        let mut p = [0f32; 3];
        for k in 0..3 {
            s[k] ^= s[k] << 13;
            s[k] ^= s[k] >> 17;
            s[k] ^= s[k] << 5;
            let w = s[k] as f32 / u32::MAX as f32 - 0.5;
            // (Paul Kellet's economy pinking filter.)
            z[k][0] = 0.99765 * z[k][0] + w * 0.0990460;
            z[k][1] = 0.96300 * z[k][1] + w * 0.2965164;
            z[k][2] = 0.57000 * z[k][2] + w * 1.0526913;
            p[k] = z[k][0] + z[k][1] + z[k][2] + w * 0.1848;
        }
        v.extend([0.25 * (p[0] + 0.4 * p[1]), 0.25 * (p[0] + 0.4 * p[2])]);
    }
    v
}

/// One channel through a 24 dB/octave band (0 = open on that side).
fn band(x: &[f32], lo: f32, hi: f32) -> Vec<f32> {
    use perform_engine::dsp::Svf;
    let q = std::f32::consts::FRAC_1_SQRT_2;
    let (mut h, mut l) = (Svf::new(lo.max(5.0), q, SR as f32), Svf::new(if hi > 0.0 { hi } else { 20000.0 }, q, SR as f32));
    x.iter()
        .map(|&v| {
            let v = if lo > 0.0 { let a = h.tick(0, v).high; h.tick(1, a).high } else { v };
            if hi > 0.0 { let a = l.tick(0, v).low; l.tick(1, a).low } else { v }
        })
        .collect()
}

/// The wet sound of `fx` on pink noise, and the dry: (wet, dry), interleaved; `set` goes to both sets before it starts.
fn wet_on_noise(fx: Fx, set: &[C], len: f64) -> (Vec<f32>, Vec<f32>) {
    let mut out = Vec::new();
    for with in [true, false] {
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        load(&mut h, 0, pink(len + 2.0, 7), Some(BPM));
        render(&mut c, 256);
        let mut m = vec![C::Volume { deck: 0, value: 1.0 }];
        match fx {
            Fx::Beat(kind, unit) => m.extend([C::FxSelect { unit, kind }, C::FxChannel { unit, channel: 0 }, C::FxDepth { unit, value: 0.5 }]),
            Fx::Colour(kind) => m.push(C::ColourSelect { kind }),
        }
        m.extend(set.iter().cloned());
        m.push(C::Play { deck: 0 });
        if with {
            m.push(match fx {
                Fx::Beat(_, unit) => C::FxOn { unit, on: true },
                Fx::Colour(_) => C::Colour { deck: 0, value: 0.75 },
            });
        }
        m.iter().for_each(|m| h.command(m.clone()).unwrap());
        out.push(render(&mut c, secs(len) / 256 * 256));
    }
    let wet = out[0].iter().zip(&out[1]).map(|(a, b)| a - b).collect();
    (wet, out.pop().unwrap())
}

/// What a big system shows of a wet path, on its last 4 s: level against the dry (dB), the part under 150 Hz and the
/// part over 10 kHz against the wet's own 300 Hz to 5 kHz, and side against middle under 100 Hz.
fn big_system(wet: &[f32], dry: &[f32]) -> [f64; 4] {
    let from = wet.len() - 2 * secs(4.0);
    let (wet, dry) = (&wet[from..], &dry[from..]);
    let mid: Vec<f32> = wet.chunks(2).map(|x| 0.5 * (x[0] + x[1])).collect();
    let side: Vec<f32> = wet.chunks(2).map(|x| 0.5 * (x[0] - x[1])).collect();
    let body = db(&band(&mid, 300.0, 5000.0));
    [db(wet) - db(dry), db(&band(&mid, 0.0, 150.0)) - body, db(&band(&mid, 10000.0, 0.0)) - body, db(&band(&side, 0.0, 100.0)) - db(&band(&mid, 0.0, 100.0))]
}

#[test]
#[ignore]
fn measure_the_wet_paths() {
    println!("| effect | setting | wet against dry | under 150 Hz | over 10 kHz | side/mid under 100 Hz |");
    for beats in [0.25, 1.0, 4.0, 8.0, 16.0] {
        let (w, d) = wet_on_noise(Fx::Beat(FxKind::Reverb, 0), &[C::FxBeats { unit: 0, beats }], 14.0);
        let m = big_system(&w, &d);
        println!("| Reverb | {beats} beats | {:.1} | {:.1} | {:.1} | {:.1} |", m[0], m[1], m[2], m[3]);
    }
    for p in [0.0, 0.25, 0.75, 1.0] {
        let (w, d) = wet_on_noise(Fx::Beat(FxKind::Reverb, 0), &[C::FxParam { unit: 0, value: p }], 14.0);
        let m = big_system(&w, &d);
        println!("| Reverb | 4 beats, second knob {p} | {:.1} | {:.1} | {:.1} | {:.1} |", m[0], m[1], m[2], m[3]);
    }
    for (kind, name) in [(FxKind::Echo, "Echo"), (FxKind::PingPong, "Ping Pong"), (FxKind::Spiral, "Spiral"), (FxKind::Delay, "Delay")] {
        let (w, d) = wet_on_noise(Fx::Beat(kind, 0), &[], 14.0);
        let m = big_system(&w, &d);
        println!("| {name} | 1/2 beat | {:.1} | {:.1} | {:.1} | {:.1} |", m[0], m[1], m[2], m[3]);
    }
    for (kind, name) in [(ColourKind::Space, "Space"), (ColourKind::DubEcho, "Dub Echo")] {
        for p in [0.0, 0.5, 1.0] {
            let (w, d) = wet_on_noise(Fx::Colour(kind), &[C::ColourParam { kind, value: p }], 14.0);
            let m = big_system(&w, &d);
            println!("| {name} | knob 0.75, parameter {p} | {:.1} | {:.1} | {:.1} | {:.1} |", m[0], m[1], m[2], m[3]);
        }
    }
}

/// Echo freeze: the loop repeats unchanged for a minute (the level of every repeat the same, the very same samples a
/// loop later), nothing of the track gets in, going in and out doesn't click, and let go it rings out and ends.
#[test]
fn a_frozen_echo_repeats_unchanged_and_lets_go() {
    for kind in [FxKind::Echo, FxKind::PingPong, FxKind::Delay] {
        let (mut c, mut h) = rig(Fx::Beat(kind, 0), 0, true);
        let before = render(&mut c, secs(0.5) / 256 * 256);
        h.command(C::FxFreeze { unit: 0, on: true }).unwrap();
        let into = render(&mut c, secs(0.5) / 256 * 256);
        assert!(snap(&mut h).fx[0].active);
        // The track goes (fader down): only the loop is left. Another track at another tempo comes onto the deck.
        h.command(C::Volume { deck: 0, value: 0.0 }).unwrap();
        render(&mut c, secs(1.0) / 256 * 256);
        load(&mut h, 0, music(60.0, 93.0), Some(93.0));
        h.command(C::Play { deck: 0 }).unwrap();
        let y = left(&render(&mut c, secs(60.0) / 256 * 256));
        // (Half a beat at 128: 11250 frames; a ping pong is back on its side after two.)
        let p = 22500;
        let lv: Vec<f64> = y.chunks_exact(p).map(|w| 20.0 * (rms(w) as f64).max(1e-9).log10()).collect();
        let (lo, hi) = (lv.iter().cloned().fold(f64::MAX, f64::min), lv.iter().cloned().fold(f64::MIN, f64::max));
        let same = y[..p].iter().zip(&y[y.len() / p * p - p..]).all(|(a, b)| a == b);
        println!("[freeze] {kind:?}: loop at {lo:.2} .. {hi:.2} dB over 60 s, the same samples at the end: {same}; going in {:.1} against {:.1} before", rough(&into), rough(&before));
        assert!(lo > -60.0, "{kind:?}: nothing held ({lo:.1} dB)");
        assert!(hi - lo < 0.01 && same, "{kind:?}: the loop changes ({lo} .. {hi} dB, same samples: {same})");
        assert!(rough(&into) < rough(&before) + 3.0, "{kind:?}: freezing clicks");
        // Let go with the effect off: it rings out and ends.
        h.command(C::FxOn { unit: 0, on: false }).unwrap();
        h.command(C::FxFreeze { unit: 0, on: false }).unwrap();
        let out = render(&mut c, secs(0.5) / 256 * 256);
        assert!(rough(&out) < rough(&before) + 3.0, "{kind:?}: letting go clicks");
        let end = render(&mut c, secs(20.0) / 256 * 256);
        assert!(end[end.len() - 2 * secs(1.0)..].iter().all(|v| *v == 0.0), "{kind:?}: still ringing 20 s after letting go");
    }
    // Not on an effect that has nothing to hold.
    let (mut c, mut h) = rig(Fx::Beat(FxKind::Spiral, 0), 0, true);
    h.command(C::FxFreeze { unit: 0, on: true }).unwrap();
    h.command(C::Volume { deck: 0, value: 0.0 }).unwrap();
    h.command(C::FxOn { unit: 0, on: false }).unwrap();
    let y = render(&mut c, secs(40.0) / 256 * 256);
    assert!(y[y.len() - 2 * secs(1.0)..].iter().all(|v| *v == 0.0));
}
