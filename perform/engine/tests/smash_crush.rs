//! [r37] Smash and Crush on a loud "master": as loud as what went in at every knob position, no taller, untouched in
//! the centre, the kick and the hiss left alone, little aliasing, tame at the extremes, cheap.
use perform_engine::fx::colour::ColourFx;
use perform_engine::fx::{Clock, ColourKind};
use perform_engine::meter::KWeight;

const SR: u32 = 48_000;

/// A four-on-the-floor drop: kick, off-beat bass, a chord, hats; pushed into a limiter like a finished track.
fn master(sr: u32, secs: f64) -> Vec<f32> {
    let n = (secs * sr as f64) as usize;
    let beat = 60.0 / 128.0;
    let mut seed = 0x2545_f491u32;
    let mut noise = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f64 / u32::MAX as f64 * 2.0 - 1.0
    };
    let (mut hp, mut last) = (0.0, 0.0);
    let mut out = Vec::with_capacity(2 * n);
    let tau = std::f64::consts::TAU;
    for i in 0..n {
        let t = i as f64 / sr as f64;
        let tb = t % beat;
        let kick = 0.95 * (-tb / 0.16).exp() * (tau * (48.0 * tb + 14.0 * (1.0 - (-tb * 22.0).exp()))).sin();
        let off = (t + beat / 2.0) % beat;
        let bass = 0.28 * (1.0 - (-off * 200.0).exp()) * (-off / 0.2).exp() * ((tau * 55.0 * t).sin() + 0.4 * (tau * 110.0 * t).sin() + 0.2 * (tau * 165.0 * t).sin());
        let pad = 0.07 * ((tau * 220.0 * t).sin() + (tau * 277.2 * t).sin() + (tau * 329.6 * t).sin() + 0.6 * (tau * 880.0 * t).sin());
        let w = noise();
        hp = 0.6 * (hp + w - last);
        last = w;
        let hat = 0.22 * (-off / 0.035).exp() * hp;
        let v = (1.6 * (kick + bass + pad + hat)).tanh() * 0.97;
        out.push(v as f32);
        out.push((v * 0.98 + 0.02 * hat) as f32);
    }
    out
}

fn run_at(sr: u32, kind: ColourKind, knob: impl Fn(f64) -> f64, param: f64, x: &[f32], block: usize) -> Vec<f32> {
    let mut fx = ColourFx::new(sr, 7);
    fx.set_kind(kind);
    fx.set_param(kind, param);
    let mut y = x.to_vec();
    let mut at = 0;
    for b in y.chunks_mut(2 * block) {
        fx.set_value(knob(at as f64 / sr as f64));
        fx.process(b, b.len() / 2, Clock::free(sr as f64));
        at += b.len() / 2;
    }
    y
}
fn run(kind: ColourKind, knob: f64, param: f64, x: &[f32]) -> Vec<f32> {
    run_at(SR, kind, |_| knob, param, x, 256)
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}
fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0f32, |m, v| m.max(v.abs()))
}
fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}
/// K-weighted loudness of each 3 s window, hopping 1 s (short-term LUFS, without the constant).
fn short_term(x: &[f32], sr: u32) -> Vec<f32> {
    let mut k = KWeight::new(sr);
    let e: Vec<f32> = x.chunks_exact(2).map(|f| k.energy(f[0], f[1])).collect();
    let (w, hop) = (3 * sr as usize, sr as usize);
    (0..).map(|i| i * hop).take_while(|s| s + w <= e.len()).map(|s| 10.0 * (e[s..s + w].iter().sum::<f32>() / w as f32).max(1e-12).log10()).collect()
}
/// The worst short-term loudness difference of `y` against `x` after `skip` seconds (LU).
fn loudness_off(x: &[f32], y: &[f32], sr: u32, skip: usize) -> f32 {
    let (a, b) = (short_term(x, sr), short_term(y, sr));
    a.iter().zip(&b).skip(skip).map(|(a, b)| b - a).fold(0f32, |m, d| if d.abs() > m.abs() { d } else { m })
}
/// Loudest against quietest 50 ms (dB): how far the sound falls between the beats.
fn depth(x: &[f32]) -> f32 {
    let lv: Vec<f32> = x.chunks(2 * 2400).map(rms).collect();
    db(lv.iter().fold(0f32, |m, v| m.max(*v))) - db(lv.iter().fold(9f32, |m, v| m.min(*v)))
}
fn low_pass(x: &[f32], hz: f32, sr: u32) -> Vec<f32> {
    let mut f = [perform_engine::dsp::Svf::new(hz, 0.707, sr as f32); 2];
    x.chunks_exact(2).flat_map(|s| {
        let a = [f[0].tick(0, s[0]).low, f[0].tick(1, s[1]).low];
        [f[1].tick(0, a[0]).low, f[1].tick(1, a[1]).low]
    }).collect()
}
/// Power at `hz` (exactly on a bin of `x`'s length), one channel.
fn bin(x: &[f32], hz: f64, sr: u32) -> f64 {
    let w = std::f64::consts::TAU * hz / sr as f64;
    let (mut re, mut im) = (0f64, 0f64);
    for (i, v) in x.iter().enumerate() {
        re += *v as f64 * (w * i as f64).cos();
        im += *v as f64 * (w * i as f64).sin();
    }
    2.0 * (re * re + im * im) / (x.len() as f64 * x.len() as f64)
}

const KNOBS: [f64; 8] = [0.0, 0.12, 0.25, 0.4, 0.6, 0.75, 0.88, 1.0];

#[test]
fn as_loud_and_no_taller_everywhere() {
    let x = master(SR, 12.0);
    for kind in [ColourKind::Smash, ColourKind::Crush] {
        for param in [0.5, 1.0] {
            for knob in KNOBS {
                let y = run(kind, knob, param, &x);
                let off = loudness_off(&x, &y, SR, 2);
                let (pi, po) = (peak(&x), peak(&y));
                let tail = 2 * 3 * SR as usize;
                println!(
                    "[{kind:?}] knob {knob:.2} param {param}: loudness {off:+.2} LU, peak {:+.2} dB, crest {:.1} (dry {:.1}) dB, falls {:.1} (dry {:.1}) dB",
                    db(po) - db(pi), db(peak(&y[tail..])) - db(rms(&y[tail..])), db(peak(&x[tail..])) - db(rms(&x[tail..])), depth(&y[tail..]), depth(&x[tail..])
                );
                assert!(y.iter().all(|v| v.is_finite()));
                // (Crush to the right thins the sound out on purpose: there the ceiling wins over the loudness.)
                let most = if kind == ColourKind::Crush && knob > 0.5 { 5.0 } else { 1.5 };
                assert!(off.abs() < most, "{kind:?} {knob} {param}: {off} LU");
                assert!(po <= pi * 1.001, "{kind:?} {knob} {param}: peak {po} over {pi}");
            }
        }
    }
}

#[test]
fn centre_is_untouched() {
    let x = master(SR, 3.0);
    for kind in [ColourKind::Smash, ColourKind::Crush] {
        assert_eq!(run(kind, 0.5, 0.5, &x), x, "{kind:?} at the centre");
        // Thrown to both ends and back: once the knob has come to rest, bit for bit.
        let y = run_at(SR, kind, |t| if t < 0.7 { 1.0 } else if t < 1.4 { 0.0 } else { 0.5 }, 1.0, &x, 64);
        let from = 2 * (2 * SR as usize);
        assert_eq!(y[from..], x[from..], "{kind:?} back in the centre");
    }
}

/// The squeeze: denser, the kick as hard as it was, hiss not brought up.
#[test]
fn squeeze_is_denser_and_keeps_the_kick() {
    let x = master(SR, 12.0);
    let y = run(ColourKind::Smash, 1.0, 1.0, &x);
    let tail = 2 * 4 * SR as usize;
    let (dx, dy) = (depth(&x[tail..]), depth(&y[tail..]));
    let (kx, ky) = (low_pass(&x, 110.0, SR), low_pass(&y, 110.0, SR));
    let kick = db(peak(&ky[tail..])) - db(peak(&kx[tail..]));
    println!("[squeeze] falls between beats {dy:.1} dB (dry {dx:.1}); kick's peak under 110 Hz {kick:+.2} dB");
    assert!(dy < dx - 3.0, "no denser: {dy} against {dx}");
    assert!(kick.abs() < 2.0, "the kick changed by {kick} dB");
    // Music, then only hiss at -72 dBFS: the hiss comes out as it went in.
    let mut h = master(SR, 6.0);
    let mut s = 1u32;
    h.extend((0..2 * 4 * SR as usize).map(|_| {
        s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (s >> 8) as f32 / (1 << 24) as f32 * 0.0005 - 0.00025
    }));
    let y = run(ColourKind::Smash, 1.0, 1.0, &h);
    let last = 2 * 8 * SR as usize;
    let up = db(rms(&y[last..])) - db(rms(&h[last..]));
    println!("[squeeze] hiss after the music: {up:+.2} dB");
    // (What is left is the smile and the evening gain the music set, not the lift: that one would be 16 dB.)
    assert!(up < 3.5, "hiss up by {up} dB");
}

/// The dirt: what is not a harmonic of the tone (aliasing, noise) stays far under it; the bass stays a bass.
#[test]
fn dirt_is_dirty_not_harsh() {
    let n = 2 * SR as usize;
    for (hz, amp) in [(1237.0f64, 0.5f64), (4051.0, 0.3), (61.0, 0.7)] {
        let x: Vec<f32> = (0..4 * n).flat_map(|i| [(amp * (std::f64::consts::TAU * hz * i as f64 / SR as f64).sin()) as f32; 2]).collect();
        let y = run(ColourKind::Smash, 0.0, 1.0, &x);
        let l: Vec<f32> = y.chunks_exact(2).skip(3 * n).map(|f| f[0]).collect();
        let total = l.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / l.len() as f64;
        let own = bin(&l, hz, SR);
        let harm: f64 = (2..).map(|k| k as f64 * hz).take_while(|f| *f < 24_000.0).map(|f| bin(&l, f, SR)).sum();
        let rest = (total - own - harm).max(1e-20);
        println!("[dirt] {hz} Hz: harmonics {:.1} dB, everything else {:.1} dB under the tone", 10.0 * (harm / own).log10(), 10.0 * (rest / own).log10());
        if hz > 200.0 {
            assert!(harm / own > 1e-3, "{hz}: not dirty");
            assert!(rest / own < 1e-4, "{hz}: aliasing {:.1} dB", 10.0 * (rest / own).log10());
        } else {
            assert!(harm / own < 0.05, "{hz}: the bass is mangled");
        }
    }
}

#[test]
fn tame_at_every_rate_and_block() {
    for sr in [44_100u32, 48_000, 96_000] {
        let mut x = master(sr, 4.0);
        // (A fade to nothing, then full-scale square: the worst a deck can send.)
        let n = x.len();
        for (i, v) in x.iter_mut().enumerate().skip(n / 2) {
            *v = if i < 3 * n / 4 { *v * (1.0 - (i - n / 2) as f32 / (n / 4) as f32).powi(4) } else if (i / 200) % 2 == 0 { 1.0 } else { -1.0 };
        }
        for kind in [ColourKind::Smash, ColourKind::Crush] {
            for block in [1usize, 7, 256, 2048] {
                for param in [0.0, 1.0] {
                    let y = run_at(sr, kind, |t| ((t * 9.0) as usize % 3) as f64 / 2.0, param, &x, block);
                    let p = peak(&y);
                    assert!(y.iter().all(|v| v.is_finite()) && p <= 1.0001, "{kind:?} {sr} {block} {param}: peak {p}");
                }
            }
        }
        // Crush on a fade-out: closes to silence, no sputter left over.
        let y = run_at(sr, ColourKind::Crush, |_| 0.0, 1.0, &x[..3 * n / 4], 256);
        let end = &y[y.len() - 2 * 256..];
        assert!(peak(end) < 1e-4, "crush sputters in silence: {}", peak(end));
    }
}

/// What one running effect costs (printed; a loose bound so a slow machine does not fail it).
#[test]
fn cost() {
    let x = master(SR, 10.0);
    for (kind, knob, name) in [(ColourKind::Smash, 1.0, "Smash squeeze"), (ColourKind::Smash, 0.0, "Smash dirt"), (ColourKind::Crush, 0.0, "Crush bits"), (ColourKind::Crush, 1.0, "Crush rate")] {
        let mut best = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            std::hint::black_box(run(kind, knob, 0.5, &x));
            best = best.min(t.elapsed().as_secs_f64());
        }
        let pct = 100.0 * best / 10.0;
        println!("[cost] {name}: {pct:.3} % of a core at 48 kHz ({:.0} ns a frame)", best * 1e9 / (10.0 * SR as f64));
        assert!(pct < 2.0, "{name}: {pct} %");
    }
}

/// [audit] Heard at every quarter of the knob, at the PARAMETER's default: the first quarter of the squeeze
/// already closes a good part of what falls between the beats, and each step closes more.
#[test]
fn squeeze_is_heard_at_every_quarter() {
    let x = master(SR, 12.0);
    let tail = 2 * 4 * SR as usize;
    let dry = depth(&x[tail..]);
    let mut last = dry;
    for (knob, least) in [(0.625, 2.5), (0.75, 3.5), (0.875, 4.0), (1.0, 4.5)] {
        let y = run(ColourKind::Smash, knob, 0.5, &x);
        let d = depth(&y[tail..]);
        println!("[quarters] knob {knob}: falls {d:.1} dB between beats (dry {dry:.1})");
        assert!(d < dry - least, "knob {knob}: {d} against {dry}");
        assert!(d < last + 0.2, "knob {knob}: no more than the step before");
        last = d;
    }
}

/// [audit] A flick of the knob (centre to an end at once, or end to end) on a bass note makes no click: the
/// sharpest corner around the jump is no sharper than Smash's own steady sound there (plus a little).
#[test]
fn a_flick_of_the_knob_does_not_click() {
    let x: Vec<f32> = (0..3 * SR as usize).flat_map(|i| [0.5 * (std::f32::consts::TAU * 100.0 * i as f32 / SR as f32).sin(); 2]).collect();
    // The sharpest corner (second difference) in a stretch, dBFS.
    let corner = |y: &[f32], from: f64, to: f64| {
        let (a, b) = ((from * SR as f64) as usize, (to * SR as f64) as usize);
        db((a..b).map(|i| (y[2 * i + 2] - 2.0 * y[2 * i] + y[2 * i - 2]).abs()).fold(0f32, f32::max))
    };
    for (name, before, after) in [("centre to dirt", 0.5, 0.0), ("centre to squeeze", 0.5, 1.0), ("squeeze to dirt", 1.0, 0.0), ("dirt to squeeze", 0.0, 1.0), ("dirt to centre", 0.0, 0.5)] {
        for block in [64, 256] {
            let y = run_at(SR, ColourKind::Smash, |t| if t < 1.5 { before } else { after }, 0.5, &x, block);
            let (jump, was, is) = (corner(&y, 1.49, 1.6), corner(&y, 1.2, 1.45), corner(&y, 2.5, 2.9));
            println!("[smash] {name}, {block} frames: sharpest corner {jump:.1} dBFS at the flick, {was:.1} before, {is:.1} after");
            // (Under -48 dBFS it is 42 dB under the note itself.)
            assert!(jump < (was.max(is) + 6.0).max(-48.0), "{name}: {jump} against {was} and {is}");
        }
    }
}
