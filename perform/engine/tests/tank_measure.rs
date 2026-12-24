//! [fx] The reverb's tank, measured for long decays and a held pad (`-- --ignored --nocapture` prints the numbers):
//! echo density of the impulse response, how even the spectrum of a noise-fed tail is, and whether it repeats.
//! What a perfectly dense, patternless tail gives is printed beside each number (the same measure on plain noise).
use perform_engine::fx::reverb::Reverb;

const SR: usize = 48000;

fn noise(n: usize, seed: u32) -> Vec<f32> {
    let mut s = seed | 1;
    (0..2 * n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            0.5 * (s as f32 / u32::MAX as f32 - 0.5)
        })
        .collect()
}
fn run(r: &mut Reverb, x: &[f32]) -> Vec<f32> {
    let mut y = x.to_vec();
    y.chunks_mut(512).for_each(|c| r.process(c));
    y
}
fn left(y: &[f32]) -> Vec<f32> {
    y.iter().step_by(2).copied().collect()
}
/// Spectral flatness (dB, geometric over arithmetic mean of the power) between `lo` and `hi` Hz, 0.5 Hz bins, over 2 s
/// from `at` (Hann window). Noise: about −2.5 dB (−3.4 with the window's smoothing counted). A few ringing lines: far lower.
fn flatness(x: &[f32], at: usize, lo: f64, hi: f64) -> f64 {
    let n = 2 * SR;
    let seg = &x[at..at + n];
    let (mut logs, mut sum, mut k) = (0f64, 0f64, 0usize);
    let mut f = lo;
    while f < hi {
        let (mut re, mut im) = (0f64, 0f64);
        let w = 2.0 * std::f64::consts::PI * f / SR as f64;
        // (Goertzel-free and plain: 600 bins of 96000 frames.)
        let (c, s) = (w.cos(), w.sin());
        let (mut pc, mut ps) = (1f64, 0f64);
        for (i, v) in seg.iter().enumerate() {
            let win = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos();
            re += *v as f64 * win * pc;
            im += *v as f64 * win * ps;
            (pc, ps) = (pc * c - ps * s, ps * c + pc * s);
        }
        let p = (re * re + im * im).max(1e-30);
        logs += p.ln();
        sum += p;
        k += 1;
        f += 1.0; // (every other bin: neighbours under a Hann window are not independent)
    }
    10.0 * ((logs / k as f64).exp() / (sum / k as f64)).log10()
}
/// The highest normalised autocorrelation between 20 ms and 1.5 s over 3 s from `at` (the signal averaged down to
/// 8 kHz), and its lag (ms). Noise: about 0.02. A loop: towards 1.
fn repeats(x: &[f32], at: usize) -> (f64, f64) {
    let d: Vec<f64> = x[at..at + 3 * SR].chunks(6).map(|c| c.iter().map(|v| *v as f64).sum::<f64>() / 6.0).collect();
    let n = d.len() - 12000;
    let e0: f64 = d[..n].iter().map(|v| v * v).sum();
    let mut best = (0f64, 0f64);
    for lag in 160..12000 {
        let (mut c, mut e1) = (0f64, 0f64);
        for i in 0..n {
            c += d[i] * d[i + lag];
            e1 += d[i + lag] * d[i + lag];
        }
        let r = c.abs() / (e0 * e1).sqrt().max(1e-30);
        if r > best.0 {
            best = (r, lag as f64 / 8.0);
        }
    }
    best
}
/// Echo density of an impulse response (Abel & Huang 2006: the share of samples beyond one standard deviation in a
/// 20 ms window, against a Gaussian's 0.3173): when it first reaches 0.9 (ms), and what it is at 50 ms.
fn density(h: &[f32]) -> (f64, f64) {
    let w = SR / 50;
    let at = |t: usize| {
        let seg = &h[t..t + w];
        let sd = (seg.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / w as f64).sqrt();
        seg.iter().filter(|v| (**v as f64).abs() > sd).count() as f64 / w as f64 / 0.3173
    };
    let first = (0..SR).step_by(48).find(|&t| at(t) >= 0.9).map_or(f64::NAN, |t| t as f64 / 48.0);
    (first, at(SR / 20))
}

#[test]
#[ignore]
fn measure_the_tank() {
    let plain = left(&noise(8 * SR, 77));
    println!("plain noise: flatness {:.1} dB, repeats {:.3}", flatness(&plain, SR, 300.0, 600.0), repeats(&plain, SR).0);
    for (beats, rt) in [(4, 1.875f32), (8, 3.75), (16, 7.5), (0, 12.0)] {
        let mut r = Reverb::new(SR as f32);
        r.set(rt, 0.0);
        r.set_input(200.0, 20000.0);
        let mut imp = vec![0f32; 2 * 2 * SR];
        (imp[0], imp[1]) = (1.0, 1.0);
        let (first, at50) = density(&left(&run(&mut r, &imp)));
        // A tail made by noise: 3 s in, then nothing; looked at from 1 s after it stops.
        let mut r = Reverb::new(SR as f32);
        r.set(rt, 0.0);
        r.set_input(200.0, 20000.0);
        run(&mut r, &noise(3 * SR, 5));
        let tail = left(&run(&mut r, &vec![0f32; 2 * 6 * SR]));
        let (rep, lag) = repeats(&tail, SR);
        println!(
            "RT {rt} s ({beats} beats at 128): echo density 0.9 after {first:.0} ms, {at50:.2} at 50 ms; tail 1..3 s: flatness 300-600 Hz {:.1} dB, 1-2 kHz {:.1} dB; repeats {rep:.3} at {lag:.0} ms",
            flatness(&tail, SR, 300.0, 600.0),
            flatness(&tail, SR, 1000.0, 1300.0)
        );
    }
    // Held: noise in for 3 s at a 2 s decay, freeze, 60 s.
    let mut r = Reverb::new(SR as f32);
    r.set(1.875, 0.0);
    r.set_input(200.0, 20000.0);
    run(&mut r, &noise(3 * SR, 5));
    r.set_freeze(true);
    let pad = left(&run(&mut r, &vec![0f32; 2 * 62 * SR]));
    for t in [2, 20, 56] {
        let (rep, lag) = repeats(&pad, t * SR);
        let lvl = 10.0 * (pad[t * SR..(t + 2) * SR].iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / (2 * SR) as f64).max(1e-30).log10();
        println!("held, {t} s in: level {lvl:.2} dB, flatness 300-600 Hz {:.1} dB, 1-1.3 kHz {:.1} dB; repeats {rep:.3} at {lag:.0} ms", flatness(&pad, t * SR, 300.0, 600.0), flatness(&pad, t * SR, 1000.0, 1300.0));
    }
}
