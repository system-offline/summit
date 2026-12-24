//! Pitched playback (key lock off): level and noise floor up to the top of hearing.
mod common;
use common::*;
use perform_engine::interp::{read, SincTable, MAX_TAPS};

/// (level, floor) in dB of a tone that comes out at `hz` when played at `speed`, both rates `sr`.
fn at(hz: f64, speed: f64, sr: f64) -> (f64, f64) {
    let t = SincTable::get();
    let n = 60_000;
    let w = 2.0 * std::f64::consts::PI * hz / speed / sr;
    let s: Vec<f32> = (0..n).flat_map(|i| [(0.5 * (w * i as f64).sin()) as f32; 2]).collect();
    let mut taps = vec![0f32; MAX_TAPS];
    let m = 24_000;
    let (mut e, mut p, mut g) = (0f64, 0f64, 0f64);
    let y: Vec<(f64, f64)> = (0..m)
        .map(|k| {
            let pos = 1000.3 + k as f64 * speed;
            (read(&t, &s, n, pos, speed, &mut taps)[0] as f64, 0.5 * (w * pos).sin())
        })
        .collect();
    // (The kernel is symmetric: what comes out is the tone itself times a gain, plus errors.)
    y.iter().for_each(|(y, x)| (g, p) = (g + y * x, p + x * x));
    let g = g / p;
    y.iter().for_each(|(y, x)| e += (y - g * x).powi(2));
    (20.0 * g.abs().log10(), 10.0 * (e / p / g / g).log10())
}

#[test]
fn pitched_playback_is_flat_and_clean() {
    let mut bad = vec![];
    for sr in [44_100.0, 48_000.0] {
        for speed in [0.92, 0.9998, 1.0002, 1.08] {
            let mut line = String::new();
            for hz in [1000.0, 10_000.0, 14_000.0, 16_000.0, 17_000.0, 18_000.0, 19_000.0, 20_000.0] {
                let (l, f) = at(hz, speed, sr);
                line += &format!("  {:.0}k {l:+.2}/{f:.0}", hz / 1000.0);
                // What the source holds up to 18 kHz comes out at full level.
                if hz / speed <= 18_000.0 && !(l.abs() < 0.5 && f < -80.0) {
                    bad.push((sr, speed, hz, l, f));
                }
            }
            println!("[vari] {sr} Hz, speed {speed}: level/floor dB{line}");
        }
    }
    let _ = secs(0.0);
    assert!(bad.is_empty(), "{bad:.2?}");
}

/// What one deck's interpolation costs (thread CPU time): `-- --ignored --nocapture`.
#[test]
#[ignore]
fn cost() {
    let t = SincTable::get();
    let s = sine(440.0, 12.0, 0.5);
    let mut taps = vec![0f32; MAX_TAPS];
    let cpu = || {
        let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
        ts.tv_sec as f64 + ts.tv_nsec as f64 * 1e-9
    };
    for speed in [1.05f64, 8.0] {
        let mut v: Vec<f64> = (0..9)
            .map(|_| {
                let t0 = cpu();
                let mut a = 0f32;
                for k in 0..48_000 {
                    a += read(&t, &s, s.len() / 2, 2000.3 + k as f64 * speed, speed, &mut taps)[0];
                }
                std::hint::black_box(a);
                100.0 * (cpu() - t0)
            })
            .collect();
        v.sort_by(f64::total_cmp);
        println!("[vari] speed {speed}: {:.3} % of a core per deck", v[4]);
    }
}
