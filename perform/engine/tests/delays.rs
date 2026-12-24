//! [fx] The echoes (`fx/delays.rs`): on the beat pass after pass, tame whatever the settings, clean time changes, room for
//! the track, a tail that stays clear.
use perform_engine::fx::{colour::ColourFx, Clock, ColourKind, FxKind, FxUnit};

const BPM: f64 = 128.0;
const ECHOES: [FxKind; 4] = [FxKind::Echo, FxKind::PingPong, FxKind::Delay, FxKind::Spiral];

fn clock(i: usize, sr: u32) -> Clock {
    let bpf = BPM / 60.0 / sr as f64;
    Clock { beat: i as f64 * bpf, bpf, bpm: BPM, locked: true }
}
fn unit(kind: FxKind, beats: f64, depth: f64, sr: u32) -> FxUnit {
    let mut u = FxUnit::new(0, sr);
    u.set_kind(kind);
    u.set_beats(beats);
    u.set_depth(depth);
    u.set_on(true);
    u.process(&mut vec![0.0; 2 * sr as usize / 5], sr as usize / 10, clock(0, sr)); // (the knobs have arrived)
    u
}
/// Only what the effect adds.
fn wet(u: &mut FxUnit, x: &[f32], sr: u32, mut each: impl FnMut(&mut FxUnit, usize)) -> Vec<f32> {
    let mut y = x.to_vec();
    for (b, y) in y.chunks_mut(512).enumerate() {
        each(u, b * 256);
        u.process(y, y.len() / 2, clock(b * 256, sr));
    }
    y.iter().zip(x).map(|(y, x)| y - x).collect()
}
struct Noise(u32);
impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}
/// A band-passed burst (700 Hz, 12 ms) at each frame of `at`.
fn bursts(at: &[usize], n: usize, sr: u32) -> Vec<f32> {
    let mut v = vec![0f32; 2 * n];
    let len = (0.012 * sr as f32) as usize;
    for &a in at {
        for i in 0..len.min(n.saturating_sub(a)) {
            let w = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / len as f32).cos();
            let s = 0.6 * w * (2.0 * std::f32::consts::PI * 700.0 * i as f32 / sr as f32).sin();
            v[2 * (a + i)] = s;
            v[2 * (a + i) + 1] = s;
        }
    }
    v
}
/// Where the energy of `y[a..b]` sits (both channels).
fn centre(y: &[f32], a: usize, b: usize) -> f64 {
    let (mut e, mut m) = (0f64, 0f64);
    for i in a..b {
        let p = (y[2 * i] as f64).powi(2) + (y[2 * i + 1] as f64).powi(2);
        e += p;
        m += p * i as f64;
    }
    m / e.max(1e-30)
}
fn rms(y: &[f32]) -> f64 {
    (y.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / y.len().max(1) as f64).sqrt()
}
/// Roughest spot: the largest fourth difference (dBFS).
fn rough(y: &[f32]) -> f64 {
    let l: Vec<f32> = y.iter().step_by(2).copied().collect();
    let m = l.windows(5).map(|w| ((w[0] + w[4] - 4.0 * (w[1] + w[3]) + 6.0 * w[2]) / 16.0).abs()).fold(1e-12f32, f32::max);
    20.0 * (m as f64).log10()
}

#[test]
fn repeats_stay_on_the_beat_pass_after_pass() {
    for sr in [44100, 48000, 96000] {
        for kind in ECHOES {
            let beats = 0.5;
            let d = beats * 60.0 / BPM * sr as f64;
            let a = sr as usize / 10;
            let x = bursts(&[a], 6 * sr as usize, sr);
            let y = wet(&mut unit(kind, beats, 1.0, sr), &x, sr, |_, _| {});
            let c0 = centre(&x, 0, a + sr as usize / 20);
            let passes = match kind {
                FxKind::Delay => 2,
                FxKind::Spiral => 3, // (then it has smeared into its neighbours)
                _ => 12,
            };
            let errs: Vec<f64> = (1..=passes)
                .map(|k| {
                    let m = c0 + k as f64 * d;
                    let h = 0.35 * d;
                    (centre(&y, (m - h) as usize, (m + h) as usize) - m) / sr as f64 * 1000.0
                })
                .collect();
            println!("[grid] {kind:?} {sr}: {errs:.2?} ms");
            // (Spiral smears on purpose: its middle has to stay near the beat.)
            let limit = if kind == FxKind::Spiral { 8.0 } else { 1.5 };
            assert!(errs.iter().all(|e| e.abs() < limit), "{kind:?} at {sr}: {errs:.2?} ms off");
        }
    }
}

#[test]
fn delay_is_the_very_same_samples() {
    let sr = 48000;
    let mut nz = Noise(77);
    let x: Vec<f32> = (0..2 * sr as usize).map(|_| 0.5 * nz.next()).collect();
    let y = wet(&mut unit(FxKind::Delay, 0.5, 1.0, sr), &x, sr, |_, _| {});
    let d = (0.5f64 * 60.0 / BPM * sr as f64).round() as usize;
    let worst = (600..2 * d - 16).step_by(1).map(|i| (y[i + 2 * d] - x[i]).abs()).fold(0f32, f32::max);
    assert!(worst < 1e-6, "{worst}");
}

#[test]
fn sixteen_beats_and_slow_tracks_stay_on_the_beat() {
    for (sr, bpm) in [(48000u32, 128.0), (96000, 128.0), (48000, 80.0)] {
        let mut u = FxUnit::new(0, sr);
        u.set_kind(FxKind::Echo);
        u.set_beats(16.0);
        u.set_on(true);
        u.set_depth(0.7);
        let bpf = bpm / 60.0 / sr as f64;
        u.process(&mut vec![0.0; 512], 256, Clock { beat: 0.0, bpf, bpm, locked: true });
        let beats = u.snap().time_ms / 1000.0 * bpm / 60.0;
        assert!((beats - if bpm < 88.0 { 8.0 } else { 16.0 }).abs() < 1e-6, "{sr} {bpm}: {beats}");
    }
}

#[test]
fn a_new_time_is_on_the_beat_at_once_and_does_not_click() {
    let sr = 48000;
    let beat = 60.0 / BPM * sr as f64;
    for kind in [FxKind::Echo, FxKind::PingPong, FxKind::Delay] {
        // Bursts every beat; the time goes from 1/2 to 3/4 beat between two of them.
        let at: Vec<usize> = (0..12).map(|b| (b as f64 * beat) as usize + 100).collect();
        let x = bursts(&at, 6 * sr as usize, sr);
        let turn = (6.25 * beat) as usize;
        let y = wet(&mut unit(kind, 0.5, 0.3, sr), &x, sr, |u, i| if i >= turn { u.set_beats(0.75) });
        // (12 ms burst centred 6 ms after its start.)
        let m = at[6] as f64 + 0.75 * beat + 0.006 * sr as f64;
        let e = (centre(&y, (m - 0.1 * beat) as usize, (m + 0.1 * beat) as usize) - m) / sr as f64 * 1000.0;
        assert!(e.abs() < 1.5, "{kind:?}: {e} ms");
    }
    for kind in ECHOES {
        let mut x = vec![0f32; 2 * 8 * sr as usize];
        for (i, x) in x.iter_mut().enumerate() {
            *x = 0.4 * (2.0 * std::f64::consts::PI * 90.0 * (i / 2) as f64 / sr as f64).sin() as f32;
        }
        let mut n = 0;
        let y = wet(&mut unit(kind, 0.5, 0.8, sr), &x, sr, |u, i| {
            if i > 48000 && i % 9728 == 0 {
                u.set_beats([0.25, 1.0, 0.125, 2.0, 0.5, 0.75, 1.0 / 16.0, 16.0][n % 8]);
                n += 1;
            }
        });
        let r = rough(&y[2 * 12000..]);
        println!("[time] {kind:?}: {r:.1} dBFS");
        assert!(r < -55.0, "{kind:?}: click {r:.1} dBFS");
    }
}

#[test]
fn tame_whatever_the_settings() {
    let mut nz = Noise(5);
    for sr in [44100, 48000, 96000] {
        for kind in ECHOES {
            let mut u = unit(kind, 0.125, 1.0, sr);
            let (mut i, mut top) = (0, 0f32);
            let n = 8 * sr as usize;
            let mut block = 1;
            while i < n {
                block = (block * 7 + 13) % 2048 + 1;
                let mut y: Vec<f32> = (0..block).flat_map(|j| {
                    let s = if ((i + j) / 400) % 2 == 0 { 0.8 } else { -0.8 };
                    [s + 0.2 * nz.next(), s - 0.2 * nz.next()]
                }).collect();
                if block % 5 == 0 {
                    u.set_beats([1.0 / 16.0, 0.25, 4.0, 16.0, 1.0][block % 5]);
                    u.set_param(nz.next().abs() as f64);
                }
                u.process(&mut y, block, clock(i, sr));
                top = y.iter().fold(top, |m, v| m.max(v.abs()));
                assert!(y.iter().all(|v| v.is_finite() && (*v == 0.0 || v.is_normal())), "{kind:?} {sr}");
                i += block;
            }
            assert!(top < 3.2, "{kind:?} {sr}: {top}");
            // Not a number, once: gone again after it.
            u.process(&mut [f32::NAN; 512], 256, clock(i, sr));
            let mut y = vec![0f32; 512];
            for _ in 0..3 {
                y.fill(0.1);
                u.process(&mut y, 256, clock(i, sr));
            }
            assert!(y.iter().all(|v| v.is_finite()), "{kind:?}: stays broken");
        }
    }
    // Dub Echo, feedback knob at the top: loud music for 20 s, then it goes down by itself.
    let sr = 48000;
    let mut c = ColourFx::new(sr, 9);
    c.set_kind(ColourKind::DubEcho);
    c.set_param(ColourKind::DubEcho, 1.0);
    for side in [0.0, 1.0] {
        c.set_value(side);
        let mut at = [0f64; 2];
        for b in 0..(60 * sr as usize / 256) {
            let play = b < 20 * sr as usize / 256;
            let mut y: Vec<f32> = (0..512).map(|_| if play { nz.next() } else { 0.0 }).collect();
            c.process(&mut y, 256, clock(b * 256, sr));
            assert!(y.iter().all(|v| v.is_finite() && v.abs() < 3.0));
            if b == 21 * sr as usize / 256 {
                at[0] = rms(&y);
            }
            at[1] = rms(&y);
        }
        println!("[dub] side {side}: {:.1} dB in 39 s", 20.0 * (at[1] / at[0]).log10());
        assert!(at[1] < 0.5 * at[0]);
    }
}

#[test]
fn the_tail_comes_forward_when_the_fader_goes_down_and_stays_clear() {
    let sr = 48000;
    let beat = 60.0 / BPM * sr as f64;
    let mut nz = Noise(3);
    // Pink-ish music: noise pulsing on the beat.
    let (n, cut) = (16 * sr as usize, (8.0 * beat) as usize);
    let mut lp = 0f32;
    let mut x = vec![0f32; 2 * n];
    for i in 0..cut {
        let e = (-(i as f64 % (0.5 * beat)) / (0.1 * beat)).exp() as f32;
        lp += 0.1 * (nz.next() - lp);
        let s = e * (1.2 * lp + 0.15 * nz.next());
        (x[2 * i], x[2 * i + 1]) = (s, s);
    }
    let y = wet(&mut unit(FxKind::Echo, 0.5, 1.0, sr), &x, sr, |_, _| {});
    let lap = |k: f64| {
        let a = (cut as f64 + k * 0.5 * beat) as usize;
        &y[2 * a..2 * (a + (0.5 * beat) as usize)]
    };
    let (before, after) = (rms(lap(-1.0)), rms(lap(0.0)));
    println!("[room] under the track {:.1} dB, after it {:.1} dB", 20.0 * before.log10(), 20.0 * after.log10());
    assert!(after > 1.15 * before, "no bloom: {before} -> {after}");
    // Share of the tenth repeat that is still above 1 kHz and below 200 Hz.
    let split = |v: &[f32], hz: f32| {
        let mut f = perform_engine::dsp::Svf::new(hz, 0.707, sr as f32);
        let (mut lo, mut hi) = (0f64, 0f64);
        for x in v.iter().step_by(2) {
            let o = f.tick(0, *x);
            lo += (o.low as f64).powi(2);
            hi += (o.high as f64).powi(2);
        }
        (lo, hi)
    };
    let v = lap(9.0);
    let e = rms(v).powi(2) * v.len() as f64 / 2.0;
    let (top, bottom) = (split(v, 1000.0).1 / e, split(v, 200.0).0 / e);
    println!("[tail] 10th repeat: {:.0} % above 1 kHz, {:.0} % below 200 Hz", 100.0 * top, 100.0 * bottom);
    assert!(top > 0.15 && bottom < 0.15, "mush: {top} above, {bottom} below");
}

#[test]
fn one_word_and_off_again_still_comes_back() {
    // On for half a beat, then off and silence: the repeat 4 beats later has to be there.
    let sr = 48000;
    let beat = 60.0 / BPM * sr as f64;
    for kind in ECHOES {
        let x = bursts(&[2000], 4 * sr as usize, sr);
        let y = wet(&mut unit(kind, 4.0, 0.8, sr), &x, sr, |u, i| if i as f64 > 0.5 * beat { u.set_on(false) });
        let a = (4.0 * beat) as usize;
        let e = rms(&y[2 * a..2 * (a + 6000)]);
        assert!(e > 0.02, "{kind:?}: the repeat never came ({e})");
    }
}

/// Not a test of anything: the numbers for a report (`--ignored --nocapture`).
#[test]
#[ignore]
fn measure() {
    let sr = 48000;
    let mut nz = Noise(1);
    let x: Vec<f32> = (0..2 * 512).map(|_| 0.3 * nz.next()).collect();
    for kind in ECHOES {
        let mut u = unit(kind, 0.5, 0.8, sr);
        let mut best = f64::MAX;
        for _ in 0..8 {
            let t = std::time::Instant::now();
            for b in 0..200 {
                let mut y = x.clone();
                u.process(&mut y, 512, clock(b * 512, sr));
                std::hint::black_box(&y);
            }
            best = best.min(t.elapsed().as_secs_f64() / (200.0 * 512.0 / sr as f64));
        }
        // A sine at 5 kHz, 0.7: what is in the first repeat that is no harmonic of it (folded back), and how much of it is.
        let f = 5000.0 / sr as f64;
        let s: Vec<f32> = (0..2 * sr as usize).map(|i| 0.7 * (2.0 * std::f64::consts::PI * f * (i / 2) as f64).sin() as f32).collect();
        let y = wet(&mut unit(kind, 0.5, 0.05, sr), &s, sr, |_, _| {});
        let bin = |hz: f64| {
            let (mut a, mut b, mut w0) = (0f64, 0f64, 0f64);
            for i in 0..9600 {
                let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / 9600.0).cos();
                let p = 2.0 * std::f64::consts::PI * hz / sr as f64 * i as f64;
                a += w * y[2 * (12000 + i)] as f64 * p.cos();
                b += w * y[2 * (12000 + i)] as f64 * p.sin();
                w0 += w;
            }
            2.0 * a.hypot(b) / w0
        };
        let base = bin(5000.0);
        // 5th, 7th harmonic: 25, 35 kHz fold to 23 and 13 kHz.
        let db = |v: f64| 20.0 * (v / base).log10();
        println!("[measure] {kind:?}: {:.3} % of a core; 3rd harmonic {:.1} dB, folded 23 kHz {:.1} dB, 13 kHz {:.1} dB", 100.0 * best, db(bin(15000.0)), db(bin(23000.0)), db(bin(13000.0)));
        // Tail: level, share above 1 kHz and below 200 Hz per repeat after music stops; and how long to fall 60 dB.
        for depth in [0.25, 0.5, 0.75, 1.0] {
            let (n, cut) = (40 * sr as usize, 4 * sr as usize);
            let mut lp = 0f32;
            let mut x = vec![0f32; 2 * n];
            for i in 0..cut {
                let e = (-((i % 11250) as f32) / 2500.0).exp();
                lp += 0.1 * (nz.next() - lp);
                let s = e * (1.2 * lp + 0.15 * nz.next());
                (x[2 * i], x[2 * i + 1]) = (s, s);
            }
            let y = wet(&mut unit(kind, 0.5, depth, sr), &x, sr, |_, _| {});
            let lap = |k: usize| rms(&y[2 * (cut + k * 11250)..2 * (cut + (k + 1) * 11250)]);
            let l0 = lap(0);
            let end = (0..150).find(|&k| lap(k) < 1e-3 * l0).unwrap_or(150);
            println!("[measure]   depth {depth}: against the track {:.1} dB, 60 dB down after {:.1} s", 20.0 * (rms(&y[2 * (cut - 45000)..2 * cut]) / rms(&x[2 * (cut - 45000)..2 * cut])).log10(), end as f64 * 11250.0 / sr as f64);
        }
    }
}
