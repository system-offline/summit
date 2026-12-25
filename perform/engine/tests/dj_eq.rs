//! [r41] The mixer's EQ mode is a DJ channel EQ (low shelf, mid bell, high shelf, −26 dB to +6 dB), after the DJM
//! club mixers; isolator mode is the three whole bands it always was. Measured through the deck's strip:
//! the curves, flat = the untouched sound bit for bit, no zipper noise or click when a knob or the mode moves,
//! what a small turn does against the EQ before, and what it costs.
mod common;
use common::*;
use perform_engine::dsp::{dj_eq, eq_gain_in, isolator_eq, DjEq, Isolator, EQ_BLOCK};
use perform_engine::{Command, EqBand};

const TABLE_HZ: [f64; 11] = [30.0, 70.0, 150.0, 300.0, 600.0, 1000.0, 2000.0, 4000.0, 8000.0, 13000.0, 18000.0];
const BANDS: [EqBand; 3] = [EqBand::Low, EqBand::Mid, EqBand::High];

fn eq_mode() -> Command {
    Command::EqIsolator { on: false }
}
fn knobs(v: [f64; 3]) -> Vec<Command> {
    (0..3).map(|b| Command::Eq { deck: 0, band: BANDS[b], value: v[b] }).collect()
}

/// Level of one frequency in `x` (whole cycles in the window).
fn level(x: &[f32], hz: f64) -> f64 {
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, &v) in x.iter().enumerate() {
        let p = 2.0 * std::f64::consts::PI * hz * i as f64 / SR as f64;
        re += v as f64 * p.cos();
        im += v as f64 * p.sin();
    }
    (re * re + im * im).sqrt() / x.len() as f64
}

/// The deck's strip at `TABLE_HZ` after `cmds`, dB against the plain deck: all the tones at once, one second.
fn strip_table(cmds: &[Command]) -> [f64; 11] {
    let run = |cmds: &[Command]| {
        let n = secs(3.0);
        let mut tones = vec![0f32; 2 * n];
        for hz in TABLE_HZ {
            for (i, fr) in tones.chunks_exact_mut(2).enumerate() {
                let s = (2.0 * std::f64::consts::PI * hz * i as f64 / SR as f64).sin() as f32 * 0.02;
                fr[0] += s;
                fr[1] += s;
            }
        }
        let (mut core, mut h) = core();
        unity_mixer(&mut h);
        load(&mut h, 0, tones, None);
        render(&mut core, 256);
        cmds.iter().for_each(|c| h.command(*c).unwrap());
        h.command(Command::Play { deck: 0 }).unwrap();
        render(&mut core, secs(0.5));
        let out = left(&render(&mut core, secs(1.0)));
        TABLE_HZ.map(|hz| level(&out, hz))
    };
    let (a, b) = (run(cmds), run(&[]));
    std::array::from_fn(|i| 20.0 * (a[i] / b[i]).log10())
}

/// The filters alone, by their impulse response: dB at `hz` for the three knobs. `old`: the EQ mode before r41
/// (the isolator's bands at 220 Hz and 2.8 kHz with the −26 dB floor).
fn response(old: bool, knob: [f64; 3], hz: &[f64]) -> Vec<f64> {
    let n = 1 << 15;
    let g = knob.map(|v| eq_gain_in(v, false));
    let mut y = vec![0f32; n];
    if old {
        let mut iso = Isolator::new(SR as f32);
        for (i, o) in y.iter_mut().enumerate() {
            let (l, m, h) = iso.split(0, if i == 0 { 1.0 } else { 0.0 });
            *o = l * g[0] + m * g[1] + h * g[2];
        }
    } else {
        let mut q = DjEq::new(SR as f32);
        let eq = [[g[0], g[1], g[2], 1.0]; EQ_BLOCK];
        let mut x = vec![0f32; 2 * n];
        x[0] = 1.0;
        x.chunks_mut(2 * EQ_BLOCK).for_each(|c| dj_eq(&mut q, c, &eq));
        y = left(&x);
    }
    hz.iter().map(|&f| 20.0 * (level(&y, f) * n as f64).log10()).collect()
}

fn row(name: &str, db: &[f64]) {
    println!("[djeq] {name:<22}{}", db.iter().map(|d| format!("{d:7.1}")).collect::<String>());
}

/// The curves, through the deck. The numbers are the design (dsp.rs, `DJ_EQ_*`), with a tolerance.
#[test]
fn eq_mode_is_a_dj_eq() {
    let table = |v: [f64; 3]| strip_table(&[vec![eq_mode()], knobs(v)].concat());
    println!("[djeq] {:<22}{}", "Hz", TABLE_HZ.iter().map(|f| format!("{f:7.0}")).collect::<String>());
    let flat = table([0.5; 3]);
    row("flat", &flat);
    assert!(flat.iter().all(|d| d.abs() < 0.05), "{flat:?}");
    let near = |name: &str, got: &[f64; 11], want: [f64; 11], tol: f64| {
        row(name, got);
        for i in 0..11 {
            assert!((got[i] - want[i]).abs() <= tol, "{name}, {} Hz: {:.1} dB, expected {:.1} ± {tol}", TABLE_HZ[i], got[i], want[i]);
        }
    };
    //                                 30     70    150    300   600    1k    2k     4k     8k    13k    18k
    let low_cut = table([0.0, 0.5, 0.5]);
    near("LOW full cut", &low_cut, [-25.9, -24.4, -15.8, -5.5, -0.6, -0.1, 0.0, 0.0, 0.0, 0.0, 0.0], 0.6);
    near("LOW half cut", &table([0.25, 0.5, 0.5]), [-13.0, -12.6, -8.5, -1.9, -0.1, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], 0.6);
    near("LOW full boost", &table([1.0, 0.5, 0.5]), [6.0, 5.9, 4.0, 0.7, 0.1, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], 0.4);
    let mid_cut = table([0.5, 0.0, 0.5]);
    near("MID full cut", &mid_cut, [-0.2, -0.8, -2.9, -7.3, -15.3, -26.0, -12.6, -5.9, -2.2, -0.9, -0.5], 0.8);
    near("MID half cut", &table([0.5, 0.25, 0.5]), [0.0, -0.2, -0.8, -2.8, -8.1, -13.0, -6.2, -2.0, -0.6, -0.2, -0.1], 0.8);
    near("MID full boost", &table([0.5, 1.0, 0.5]), [0.0, 0.1, 0.3, 1.1, 3.8, 6.0, 2.9, 0.8, 0.2, 0.1, 0.0], 0.5);
    let high_cut = table([0.5, 0.5, 0.0]);
    near("HI full cut", &high_cut, [0.0, 0.0, 0.0, 0.0, 0.0, -0.1, -1.8, -9.5, -20.0, -24.4, -25.5], 1.2); // (a little deeper near the top than the analog curve: 48 kHz)
    near("HI half cut", &table([0.5, 0.5, 0.25]), [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -0.4, -4.1, -10.9, -12.6, -12.9], 1.2);
    near("HI full boost", &table([0.5, 0.5, 1.0]), [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.2, 1.8, 5.2, 5.9, 6.0], 0.6);
    let all = table([0.0; 3]);
    row("all three full cut", &all);
    // What makes it an EQ and not an isolator: everything down, the track is quiet and all there.
    assert!(all.iter().all(|&d| (-29.0..=-10.0).contains(&d)), "{all:?}");
    // The shape, in words: the low shelf has arrived by 70 Hz and is out of the way by 600 Hz; the bell is 26 dB
    // deep at 1 kHz and leaves the kick (70 Hz) and the air (13 kHz) within 1 dB; the high shelf mirrors the low.
    assert!(low_cut[1] < -23.0 && low_cut[4] > -1.0 && mid_cut[1] > -1.0 && mid_cut[9] > -1.0 && high_cut[9] < -23.0 && high_cut[5] > -0.5);

    // The EQ mode before (isolator bands with a −26 dB floor), for the changelog and the report.
    for (name, v) in [("LOW", [0.0, 0.5, 0.5]), ("MID", [0.5, 0.0, 0.5]), ("HI", [0.5, 0.5, 0.0])] {
        row(&format!("old {name} full cut"), &response(true, v, &TABLE_HZ));
        row(&format!("old {name} half cut"), &response(true, v.map(|x| if x == 0.0 { 0.25 } else { x }), &TABLE_HZ));
    }
    row("old all full cut", &response(true, [0.0; 3], &TABLE_HZ));
    // The filters alone agree with the deck's strip.
    let alone = response(false, [0.0, 0.5, 0.5], &TABLE_HZ);
    assert!((0..11).all(|i| (alone[i] - low_cut[i]).abs() < 0.2), "{alone:?} {low_cut:?}");
}

/// All knobs at the centre: the untouched sound, bit for bit, also after a knob went away and came back.
#[test]
fn flat_is_exact() {
    let run = |eq: bool| {
        let (mut core, mut h) = core();
        unity_mixer(&mut h);
        let noise: Vec<f32> = (0..secs(3.0)).flat_map(|i| { let s = ((i * 7919 % 1021) as f32 / 1021.0 - 0.5) * 0.4; [s, -s * 0.5] }).collect();
        load(&mut h, 0, noise, None);
        render(&mut core, 256);
        if eq {
            h.command(eq_mode()).unwrap();
        }
        h.command(Command::Play { deck: 0 }).unwrap();
        let mut out = render(&mut core, secs(0.3));
        if eq {
            knobs([0.1, 0.9, 0.0]).into_iter().for_each(|c| h.command(c).unwrap());
        }
        render(&mut core, secs(0.3));
        if eq {
            knobs([0.5; 3]).into_iter().for_each(|c| h.command(c).unwrap());
        }
        render(&mut core, secs(0.5));
        out.extend(render(&mut core, secs(0.5)));
        out
    };
    let (eq, plain) = (run(true), run(false));
    assert!(plain.iter().any(|&x| x != 0.0));
    assert!(eq == plain, "EQ mode with flat knobs is not the plain deck");
}

/// What a small turn does to the whole sound: the user's "turning even a small amount basically drops the whole
/// signal". Pink noise (the same energy in every octave, about what music has), 20 Hz to 20 kHz; the level it loses
/// and, A-weighted, about how much quieter it sounds.
#[test]
fn a_small_turn_is_a_small_change() {
    let hz: Vec<f64> = (0..=120).map(|i| 20.0 * 1000f64.powf(i as f64 / 120.0)).collect();
    let a_weight = |f: f64| {
        let f2 = f * f;
        let r = 12194f64.powi(2) * f2 * f2 / ((f2 + 20.6f64.powi(2)) * ((f2 + 107.7f64.powi(2)) * (f2 + 737.9f64.powi(2))).sqrt() * (f2 + 12194f64.powi(2)));
        r * r
    };
    let change = |old: bool, knob: [f64; 3]| {
        let db = response(old, knob, &hz);
        let sum = |w: &dyn Fn(f64) -> f64| 10.0 * (hz.iter().zip(&db).map(|(&f, d)| w(f) * 10f64.powf(d / 10.0)).sum::<f64>() / hz.iter().map(|&f| w(f)).sum::<f64>()).log10();
        (sum(&|_| 1.0), sum(&a_weight))
    };
    println!("[djeq] small turn, pink noise: level change dB (A-weighted dB)   old EQ -> DJ EQ");
    for (b, name) in ["LOW", "MID", "HI"].into_iter().enumerate() {
        for (turn, label) in [(0.10, "10 % down"), (0.25, "25 % down"), (0.5, "half down"), (1.0, "all the way")] {
            let mut knob = [0.5; 3];
            knob[b] = 0.5 * (1.0 - turn);
            let (o, n) = (change(true, knob), change(false, knob));
            println!("[djeq]   {name:<4}{label:<12} knob {:5.1} dB: {:6.2} ({:6.2})  ->  {:6.2} ({:6.2})", -26.0 * turn, o.0, o.1, n.0, n.1);
            // A small turn is a small change: a tenth of the way down takes less than 1 dB off the whole sound.
            assert!(turn > 0.10 || (n.0 > -1.0 && n.1 > -1.0), "{name} {label}: {o:?} -> {n:?}");
        }
    }
    let (o, n) = (change(true, [0.0; 3]), change(false, [0.0; 3]));
    println!("[djeq]   all three all the way: {:6.2} ({:6.2})  ->  {:6.2} ({:6.2})", o.0, o.1, n.0, n.1);
}

/// A low tone while the knobs are thrown about, in steps as a controller sends them and in one jump: the biggest
/// step between two samples stays that of a smooth wave (a click is a step many times that).
#[test]
fn fast_knobs_and_mode_switches_do_not_click() {
    const AMP: f32 = 0.25;
    const HZ: f64 = 60.0;
    // The tone's own steepest step, at +6 dB.
    let smooth = 2.0 * AMP * (2.0 * std::f64::consts::PI * HZ / SR as f64) as f32;
    let run = |name: &str, isolator: bool, moves: &dyn Fn(usize) -> Vec<Command>, bound: f32| {
        let (mut core, mut h) = core();
        unity_mixer(&mut h);
        load(&mut h, 0, sine(HZ, 6.0, AMP), None);
        render(&mut core, 256);
        h.command(Command::EqIsolator { on: isolator }).unwrap();
        h.command(Command::Play { deck: 0 }).unwrap();
        render(&mut core, secs(0.5));
        let mut out = Vec::new();
        for step in 0..1500 {
            moves(step).into_iter().for_each(|c| h.command(c).unwrap());
            let mut block = vec![0f32; 2 * 128];
            core.render(&mut block);
            out.extend(block);
        }
        let l = left(&out);
        let (d, peak) = (max_delta(&l), l.iter().fold(0f32, |a, &x| a.max(x.abs())));
        println!("[djeq] {name:<46} biggest step {d:.4} ({:.1}x the tone's own {smooth:.4}), peak {peak:.3}", d / smooth);
        assert!(peak > 0.005, "{name}: no sound");
        assert!(d < bound * smooth, "{name}: a step of {d} between two samples");
    };
    let low = |v: f64| vec![Command::Eq { deck: 0, band: EqBand::Low, value: v }];
    // A full sweep down and up every 16 blocks (43 ms), a step a block.
    let sweep = |step: usize| low(((step % 16) as f64 / 8.0 - 1.0).abs());
    // All three knobs from one end to the other in one go, every 24 blocks.
    let jump = |step: usize| if step % 24 == 0 { knobs([if step % 48 == 0 { 0.0 } else { 1.0 }; 3]) } else { vec![] };
    run("DJ EQ, LOW swept end to end every 43 ms", false, &sweep, 1.6);
    run("DJ EQ, all knobs jump end to end", false, &jump, 1.6);
    run("isolator, LOW swept (as before)", true, &sweep, 1.6);
    // EQ <-> isolator every 50 blocks (133 ms) while playing: flat, with the lows down, with everything down.
    for (name, v) in [("flat", [0.5; 3]), ("LOW down", [0.0, 0.5, 0.5]), ("all down", [0.0; 3]), ("LOW up", [1.0, 0.5, 0.5])] {
        let switch = |step: usize| match step {
            0 => knobs(v),
            s if s % 50 == 0 => vec![Command::EqIsolator { on: s % 100 == 0 }],
            _ => vec![],
        };
        run(&format!("EQ <-> isolator while playing, {name}"), false, &switch, 1.6);
    }
    // And switched back and forth faster than the crossfade (every 4 blocks, 11 ms).
    let flutter = |step: usize| if step == 0 { knobs([0.0, 0.5, 0.5]) } else if step % 4 == 0 { vec![Command::EqIsolator { on: step % 8 == 0 }] } else { vec![] };
    run("EQ <-> isolator every 11 ms, LOW down", false, &flutter, 1.6);
}

/// Silence in: the filters come to rest (exact zeros out, and the deck can skip them), also from a deep cut.
#[test]
fn comes_to_rest_on_silence() {
    let mut q = DjEq::new(SR as f32);
    let eq = [[eq_gain_in(0.0, false), eq_gain_in(1.0, false), eq_gain_in(0.1, false), 1.0]; EQ_BLOCK];
    let mut x = sine(50.0, 0.2, 0.8);
    x.chunks_mut(2 * EQ_BLOCK).for_each(|c| dj_eq(&mut q, c, &eq));
    assert!(!q.settle_quiet());
    let mut blocks = 0;
    while !q.settle_quiet() {
        let mut z = [0f32; 2 * EQ_BLOCK];
        dj_eq(&mut q, &mut z, &eq);
        assert!(z.iter().all(|v| v.is_finite() && v.abs() < 1.0));
        blocks += 1;
        assert!(blocks < 4000, "the EQ never comes to rest");
    }
    println!("[djeq] at rest {} ms after the sound stops", blocks * EQ_BLOCK * 1000 / SR as usize);
    let mut z = [0f32; 2 * EQ_BLOCK];
    dj_eq(&mut q, &mut z, &eq);
    assert!(z.iter().all(|&v| v == 0.0));
}

/// What it costs against the isolator (the EQ before): ns per stereo frame, knobs still and knobs moving.
#[test]
fn costs_no_more_than_the_isolator() {
    let noise: Vec<f32> = (0..2 * secs(4.0)).map(|i| ((i * 7919 % 4093) as f32 / 4093.0 - 0.5) * 0.5).collect();
    let still = [[0.3f32, 1.5, 0.1, 1.0]; EQ_BLOCK];
    let moving: [[f32; 4]; EQ_BLOCK] = std::array::from_fn(|i| [0.3 + i as f32 * 0.001, 1.5 - i as f32 * 0.002, 0.1 + i as f32 * 0.0005, 1.0]);
    let time = |f: &mut dyn FnMut(&mut [f32])| {
        (0..7)
            .map(|_| {
                let mut x = noise.clone();
                let t = std::time::Instant::now();
                x.chunks_mut(2 * EQ_BLOCK).for_each(|c| f(c));
                std::hint::black_box(&x);
                t.elapsed().as_secs_f64() * 1e9 / (noise.len() / 2) as f64
            })
            .fold(f64::MAX, f64::min)
    };
    let (mut iso, mut q) = (Isolator::new(SR as f32), DjEq::new(SR as f32));
    let iso_still = time(&mut |c| isolator_eq(&mut iso, c, &still));
    let iso_moving = time(&mut |c| isolator_eq(&mut iso, c, &moving));
    let eq_still = time(&mut |c| dj_eq(&mut q, c, &still));
    let eq_moving = time(&mut |c| dj_eq(&mut q, c, &moving));
    let pct = |ns: f64| 100.0 * ns * SR as f64 / 1e9;
    println!("[djeq] cost per deck, ns a frame (% of one core at 48 kHz): isolator {iso_still:.1} ({:.3} %), moving {iso_moving:.1}; DJ EQ {eq_still:.1} ({:.3} %), moving {eq_moving:.1} ({:.3} %)", pct(iso_still), pct(eq_still), pct(eq_moving));
    // (Timing on a shared machine: a generous bound; the printed numbers are the measurement.)
    assert!(eq_still < 1.5 * iso_still + 2.0, "DJ EQ {eq_still:.1} ns a frame, isolator {iso_still:.1}");
    assert!(pct(eq_moving) < 0.5, "a moving knob costs {:.2} % of a core", pct(eq_moving));
}
