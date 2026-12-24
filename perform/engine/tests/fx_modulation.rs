//! Flanger, phaser, filter, trans, noise and mobius (fx/modulation.rs), and the colour FX Sweep and Noise: on the beat,
//! deep, as loud as the music was, off the bass, clean at any setting, rate and block size.
use perform_engine::fx::{Clock, ColourFx, ColourKind, FxKind, FxUnit};
use std::f64::consts::PI;

const KINDS: [FxKind; 7] =
    [FxKind::Flanger, FxKind::Phaser, FxKind::Filter, FxKind::TripletFilter, FxKind::Trans, FxKind::Noise, FxKind::Mobius];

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
    (x.iter().map(|v| (v * v) as f64).sum::<f64>() / x.len() as f64).sqrt() as f32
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
/// Amplitude at `hz` in the left channel.
fn tone(x: &[f32], hz: f64, sr: u32) -> f64 {
    let n = x.len() / 2;
    let (mut a, mut b, mut s) = (0.0, 0.0, 0.0);
    for i in 0..n {
        let w = 0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos();
        let (sin, cos) = (2.0 * PI * hz * i as f64 / sr as f64).sin_cos();
        a += x[2 * i] as f64 * w * cos;
        b += x[2 * i] as f64 * w * sin;
        s += w;
    }
    2.0 * (a * a + b * b).sqrt() / s
}
/// The largest 4th difference: a click in smooth music.
fn click(x: &[f32]) -> f32 {
    let l: Vec<f32> = x.iter().step_by(2).copied().collect();
    db(l.windows(5).map(|w| ((w[0] + w[4] - 4.0 * (w[1] + w[3]) + 6.0 * w[2]) / 16.0).abs()).fold(0.0, f32::max))
}

#[test]
fn the_music_keeps_its_level_and_its_bass() {
    let sr = 48000;
    let n = sr as usize * 8;
    let music = pink(n, 0.12);
    for kind in [FxKind::Flanger, FxKind::Phaser] {
        for depth in [0.1, 0.25, 0.5, 0.75, 1.0] {
            let y = run(&mut unit(kind, sr, 8.0, depth, 0.5), &music, sr, 256);
            let change = db(level(&y[2 * 4800..]) / 0.12);
            // The bass: how much a steady low note is moved about by the sweep.
            let mut span = vec![];
            for hz in [50.0, 80.0, 120.0] {
                let y = run(&mut unit(kind, sr, 8.0, depth, 0.5), &sine(hz, 0.4, n, sr), sr, 256);
                let l: Vec<f32> = y[2 * 24000..].chunks(2 * 4800).map(|c| db(level(c) / (0.4 / 2f32.sqrt()))).collect();
                span.push(l.iter().fold(0f32, |m, v| m.max(v.abs())));
            }
            println!("[mod] {kind:?} {depth}: level {change:+.1} dB, bass 50/80/120 Hz moved {span:.1?} dB");
            assert!(change.abs() < 1.5, "{kind:?} at {depth}: {change} dB");
            assert!(span[0] < 0.5 && span[1] < 1.0 && span[2] < 3.0, "{kind:?} at {depth} moves the bass: {span:?}");
        }
    }
}

/// How far down and up a steady note goes as the sweep passes over it, against the untouched note.
#[test]
fn the_sweeps_are_deep_and_deeper_with_the_knob() {
    let sr = 48000;
    let n = sr as usize * 8;
    for (kind, least) in [(FxKind::Flanger, 24.0), (FxKind::Phaser, 24.0), (FxKind::Filter, 24.0)] {
        let mut last = 0.0;
        for depth in [0.0, 0.1, 0.25, 0.5, 0.75, 1.0] {
            let y = run(&mut unit(kind, sr, 16.0, depth, 0.5), &sine(1500.0, 0.1, n, sr), sr, 256);
            let l: Vec<f32> = y[2 * 24000..].chunks(2 * 256).map(|c| db(level(c) / (0.1 / 2f32.sqrt()))).collect();
            let (lo, hi) = l.iter().fold((0f32, 0f32), |(a, b), &v| (a.min(v), b.max(v)));
            println!("[mod] {kind:?} {depth}: a 1.5 kHz note goes from {lo:.1} to {hi:+.1} dB");
            assert!(hi - lo >= last - 0.5, "{kind:?}: shallower at {depth}");
            assert!(hi < 13.0, "{kind:?} at {depth}: screams, {hi} dB");
            last = hi - lo;
        }
        assert!(last > least, "{kind:?}: only {last} dB");
    }
}

/// The filter is open on the beat its cycle starts on and closed half-way; the triplet one turns on the triplets.
#[test]
fn turning_points_land_on_the_beat() {
    let sr = 48000;
    for (kind, beats) in [(FxKind::Filter, 4.0), (FxKind::Filter, 1.0), (FxKind::TripletFilter, 4.0 / 3.0), (FxKind::TripletFilter, 1.0 / 3.0)] {
        let cycle = (beats * 24000.0) as usize;
        let y = run(&mut unit(kind, sr, beats, 1.0, 0.5), &sine(3000.0, 0.1, cycle * 6, sr), sr, 256);
        let c = &y[2 * cycle * 4..2 * cycle * 5];
        let step = cycle / 24;
        let l: Vec<f32> = c.chunks_exact(2 * step).map(level).collect();
        let low = (0..24).min_by(|&a, &b| l[a].total_cmp(&l[b])).unwrap();
        println!("[mod] {kind:?} {beats}: closed at {low}/24, open {:.1}, closed {:.1} dB", db(l[0]), db(l[low]));
        assert!((10..=14).contains(&low), "{kind:?} {beats}: closed at {low}/24 of its cycle");
        assert!(l[0] > 3.0 * l[low] && l[23] > 3.0 * l[low]);
    }
}

#[test]
fn trans_opens_for_the_kick_and_shuts_all_the_way() {
    let sr = 48000;
    for (beats, param, open) in [(0.25, 0.5, 0.5), (0.25, 0.0, 0.1), (0.25, 1.0, 0.9), (1.0, 0.5, 0.5), (1.0 / 16.0, 0.5, 0.5)] {
        let step = (beats * 24000.0) as usize;
        let one = stereo(step * 16, |_| 1.0);
        let y = run(&mut unit(FxKind::Trans, sr, beats, 1.0, param), &one, sr, 256);
        let g: Vec<f32> = (0..step).map(|i| y[2 * (step * 12 + i)]).collect();
        let share = g.iter().sum::<f32>() / step as f32;
        println!("[mod] trans {beats} open {param}: {:.0} % open, on the beat {:.3}, least {:.4}", 100.0 * share, g[0], g.iter().fold(1f32, |a, &b| a.min(b)));
        assert!((share - open).abs() < 0.13, "open {share}, not {open}");
        assert!(g[0] > 0.97, "not open on the beat: {}", g[0]);
        assert!(g.iter().any(|&v| v < 0.001), "never shut");
        assert!(g.windows(2).all(|w| (w[1] - w[0]).abs() < 0.04), "an edge");
    }
}

/// Mobius: in tune with its cycle, the same all the way round, no clicks, no bass, falling when negative.
#[test]
fn mobius_goes_on_for_ever() {
    let sr = 48000;
    for beats in [-64.0, -4.0, -1.0, 1.0, 4.0, 16.0, 64.0] {
        for param in [0.0, 0.5, 1.0] {
            let n = sr as usize * 12;
            let y = run(&mut unit(FxKind::Mobius, sr, beats, 1.0, param), &vec![0.0; 2 * n], sr, 256);
            let l: Vec<f32> = y[2 * 4800..].chunks_exact(2 * 4800).map(|c| db(level(c))).collect();
            let (lo, hi) = l.iter().fold((0f32, -99f32), |(a, b), &v| (a.min(v), b.max(v)));
            let peak = y.iter().fold(0f32, |m, v| m.max(v.abs()));
            // Its loudest voice in 0.1 s, then again a bit later: up or down?
            let f = |at: usize| {
                let c = &y[2 * at..2 * (at + 4800)];
                (0..240).map(|k| 400.0 * 2f64.powf(k as f64 / 120.0)).max_by(|&a, &b| tone(c, a, sr).total_cmp(&tone(c, b, sr))).unwrap()
            };
            let gap = (sr as f64 * 0.5 * f64::min(beats.abs() / 8.0, 2.0)) as usize; // an eighth of its cycle
            let moved = (f(96000 + gap) / f(96000)).log2();
            let moved = moved - moved.round();
            println!("[mod] mobius {beats} edge {param}: {lo:.1} to {hi:.1} dBFS, peak {:.1}, click {:.1}, moved {moved:+.2} octaves", db(peak), click(&y));
            assert!(hi - lo < 2.5, "pumps: {lo} to {hi}");
            assert!((-22.0..-8.0).contains(&hi) && peak < 0.9);
            if param == 0.0 {
                assert!(click(&y) < -45.0, "clicks: {}", click(&y));
            }
            assert!(moved * beats > 0.0 && moved.abs() < 0.3, "wrong way: {moved}");
        }
    }
    let y = run(&mut unit(FxKind::Mobius, sr, 1.0, 1.0, 0.0), &vec![0.0; 192000], sr, 256);
    let mut bass = y.clone();
    let mut z = [0f32; 2];
    for v in bass.chunks_exact_mut(2) {
        z[0] += 0.013 * (v[0] - z[0]);
        z[1] += 0.013 * (z[0] - z[1]);
        v.fill(z[1]);
    }
    assert!(db(level(&bass) / level(&y)) < -18.0, "bass {}", db(level(&bass) / level(&y)));
}

/// Switched off it is the same tone times a straight 10 ms fade, sample by sample; switched on it grows from nothing.
#[test]
fn mobius_switches_without_a_click() {
    let sr = 48000;
    for param in [0.0, 0.5, 1.0] {
        let blank = vec![0.0; 2 * 96000];
        let on = run(&mut unit(FxKind::Mobius, sr, 1.0, 1.0, param), &blank, sr, 256);
        let mut u = unit(FxKind::Mobius, sr, 1.0, 1.0, param);
        let mut cut = blank.clone();
        let at = 256 * 200;
        for (j, b) in cut.chunks_mut(512).enumerate() {
            u.set_on(j < 200);
            u.process(b, 256, clock(j * 256, sr));
        }
        assert!(on[..2 * at] == cut[..2 * at]);
        for f in 0..1000 {
            let want = on[2 * (at + f)] * (1.0 - (f + 1) as f32 / 480.0).max(0.0);
            assert!((cut[2 * (at + f)] - want).abs() < 1e-3, "{f} frames after OFF: {} not {want}", cut[2 * (at + f)]);
        }
        let peak = on.iter().fold(0f32, |m, v| m.max(v.abs()));
        for f in 0..480 {
            assert!(on[2 * f].abs() <= 1.3 * peak * (f + 1) as f32 / 480.0, "ON: {} at frame {f}", on[2 * f]);
        }
    }
}

#[test]
fn noise_peaks_on_the_beat() {
    let sr = 48000;
    for depth in [0.25, 0.5, 1.0] {
        let y = run(&mut unit(FxKind::Noise, sr, 4.0, depth, 0.5), &vec![0.0; 2 * 48000 * 10], sr, 256);
        let l: Vec<f32> = y[2 * 48000 * 4..2 * 48000 * 6].chunks_exact(2 * 6000).map(|c| db(level(c))).collect();
        println!("[mod] noise {depth}: {l:.0?} dBFS over 4 beats");
        let top = (0..16).max_by(|&a, &b| l[a].total_cmp(&l[b])).unwrap();
        assert!(top == 0 || top == 15, "loudest at {top}/16");
        assert!(l[15] - l[4] > 8.0);
        if depth == 1.0 {
            assert!((-20.0..-9.0).contains(&l[15]));
        }
    }
}

/// Any setting, thrown about, at any rate and block size, full-scale music: finite, bounded, no denormals; off is bit
/// exact; and beat values, knobs and seeks changing while it runs don't click.
#[test]
fn tame_whatever_happens() {
    for kind in KINDS {
        let mut worst = 0f32;
        for (sr, block) in [(44100, 1), (48000, 77), (96000, 2048), (48000, 256)] {
            let x = pink(sr as usize * 3, 0.3);
            let mut y = x.clone();
            let mut u = unit(kind, sr, 0.25, 1.0, 1.0);
            let (mut i, mut k) = (0, 0);
            for b in y.chunks_mut(2 * block) {
                let n = b.len() / 2;
                let t = i / (sr as usize / 20);
                if t != k {
                    k = t;
                    u.set_beats([1.0 / 16.0, 64.0, 1.0 / 12.0, 4.0, -1.0 / 16.0, -64.0][t % 6]);
                    u.set_depth([1.0, 0.0, 0.5, 1.0][t % 4]);
                    u.set_param([0.0, 1.0, 0.5][t % 3]);
                }
                u.set_on(i < 2 * sr as usize && t % 11 != 7);
                let mut c = clock(i, sr);
                c.beat += (t / 5) as f64 * 1.37;
                u.process(b, n, c);
                i += n;
            }
            for v in &y {
                assert!(v.is_finite() && (*v == 0.0 || v.abs() > 1e-37), "{kind:?}: {v}");
                worst = worst.max(v.abs());
            }
            let off = 2 * (2 * sr as usize + 4096);
            assert_eq!(x[off..], y[off..], "{kind:?}: not exact when off");
        }
        let dry = pink(144000, 0.3).iter().fold(0f32, |m, v| m.max(v.abs()));
        println!("[mod] {kind:?}: thrown about, peak {worst:.2} (dry {dry:.2})");
        assert!(worst < 3.0 * dry, "{kind:?} peaks at {worst}");
    }
    // Depth 0 is the untouched music, on or off.
    let x = pink(48000, 0.3);
    for kind in KINDS {
        let y = run(&mut unit(kind, 48000, 1.0, 0.0, 0.5), &x, 48000, 256);
        assert!(y[48000..] == x[48000..], "{kind:?} at depth 0"); // (once the knob has glided there)
    }
}

#[test]
fn changes_while_it_runs_are_smooth() {
    let sr = 48000;
    for kind in [FxKind::Flanger, FxKind::Phaser, FxKind::Filter, FxKind::TripletFilter, FxKind::Mobius, FxKind::Trans] {
        let x = sine(90.0, 0.4, sr as usize * 6, sr);
        let calm = click(&run(&mut unit(kind, sr, 4.0, 1.0, 0.3), &x, sr, 256)[..]);
        let pure = kind == FxKind::Mobius; // (its buzz is no click)
        let mut u = unit(kind, sr, 4.0, 1.0, if pure { 0.0 } else { 0.3 });
        let mut y = x.clone();
        for (j, b) in y.chunks_mut(512).enumerate() {
            match j {
                300 => u.set_beats(1.0),
                350 => u.set_beats(16.0),
                400 if !pure => u.set_param(0.9),
                450 => u.set_depth(0.2),
                500 => u.set_depth(1.0),
                600 => u.set_beats(-8.0),
                _ => {}
            }
            u.set_on(true);
            let mut c = clock(j * 256, sr);
            c.beat += if j > 550 { 1.7 } else { 0.0 }; // a seek
            let n = b.len() / 2;
            u.process(b, n, c);
        }
        println!("[mod] {kind:?}: click {:.1} dB with changes, {calm:.1} without", click(&y));
        assert!(click(&y) < -60.0f32.max(calm + 6.0) || click(&y) < -45.0, "{kind:?} clicks: {}", click(&y));
    }
}

fn colour(kind: ColourKind, v: f64, param: f64, x: &[f32], sr: u32) -> Vec<f32> {
    let mut c = ColourFx::new(sr, 7);
    c.set_kind(kind);
    c.set_param(kind, param);
    c.set_value(v);
    let mut y = x.to_vec();
    for (j, b) in y.chunks_mut(512).enumerate() {
        let n = b.len() / 2;
        c.process(b, n, clock(j * 256, sr));
    }
    y
}

#[test]
fn colour_sweep_is_a_hole_on_the_left_and_a_band_on_the_right() {
    let sr = 48000;
    let n = 48000;
    let fc = 200.0 * 40f64.sqrt();
    let at = |v: f64, hz: f64| {
        let y = colour(ColourKind::Sweep, v, 0.5, &sine(hz, 0.1, n, sr), sr);
        db(level(&y[n..]) / (0.1 / 2f32.sqrt()))
    };
    let mut width = 0.0;
    for v in [0.45, 0.3, 0.15, 0.0] {
        let r: Vec<f32> = (-12..=12).map(|k| at(v, fc * 2f64.powf(k as f64 / 4.0))).collect();
        let w = r.iter().filter(|&&d| d < -10.0).count() as f32 / 4.0;
        println!("[mod] sweep {v}: {:.0} dB in the middle, hole {w} octaves, most {:+.1} dB, 60 Hz {:+.1} dB", r[12], r.iter().fold(-99f32, |a, &b| a.max(b)), at(v, 60.0));
        assert!(w >= width && r.iter().all(|&d| d < 1.0), "{v}: {r:.1?}");
        width = w;
        assert!(v == 0.45 || r[12] < -20.0);
    }
    assert!(width > 2.0);
    let mut width = 99.0;
    for v in [0.55, 0.7, 0.85, 1.0] {
        let r: Vec<f32> = (-24..=16).map(|k| at(v, fc * 2f64.powf(k as f64 / 4.0))).collect();
        let w = r.iter().filter(|&&d| d > r[24] - 6.0).count() as f32 / 4.0;
        let loud = db(level(&colour(ColourKind::Sweep, v, 0.5, &pink(n, 0.1), sr)[n..]) / 0.1);
        println!("[mod] sweep {v}: {:+.1} dB in the middle, band {w} octaves, music {loud:+.1} dB", r[24]);
        assert!(w <= width && r.iter().all(|&d| d < 9.0), "{v}: {r:.1?}");
        width = w;
    }
    assert!(width < 2.0);
}

#[test]
fn colour_noise_is_there_all_the_way() {
    for sr in [44100, 48000, 96000] {
        for v in [0.0, 0.1, 0.25, 0.4, 0.45, 0.55, 0.6, 0.75, 0.9, 1.0] {
            let y = colour(ColourKind::Noise, v, 0.5, &vec![0.0; 2 * sr as usize], sr);
            let l = db(level(&y[sr as usize..]));
            println!("[mod] colour noise {v} at {sr}: {l:.1} dBFS");
            assert!((-32.0..-10.0).contains(&l));
        }
        assert!(colour(ColourKind::Noise, 0.2, 0.0, &vec![0.0; 96000], sr)[48000..].iter().all(|&v| v == 0.0));
    }
}

/// `--ignored --nocapture`: what a running unit costs.
#[test]
#[ignore]
fn cost() {
    let sr = 48000;
    let x = pink(sr as usize * 20, 0.2);
    for kind in KINDS {
        let mut u = unit(kind, sr, 4.0, 0.8, 0.5);
        let t = std::time::Instant::now();
        let y = run(&mut u, &x, sr, 256);
        println!("[mod] cost {kind:?}: {:.3} % of a core ({})", t.elapsed().as_secs_f64() / 20.0 * 100.0, y[9]);
    }
}
