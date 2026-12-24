//! [perf] Explicit-SIMD kernels (NEON): FDN reverb feedback and the sinc resampler's dot
//! product. Thread-CPU timing per call, with budgets at ~4× the measured cost.
use perform_engine::interp::{self, SincTable, MAX_TAPS};

fn cpu_ns() -> f64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) };
    t.tv_sec as f64 * 1e9 + t.tv_nsec as f64
}

fn best_of<F: FnMut()>(reps: usize, mut f: F) -> f64 {
    (0..reps)
        .map(|_| {
            let t0 = cpu_ns();
            f();
            cpu_ns() - t0
        })
        .fold(f64::MAX, f64::min)
}

#[test]
fn fdn_reverb_per_frame() {
    let mut r = perform_engine::fx::kit::Reverb::new(48000.0);
    let n = 48000;
    let mut acc = 0f32;
    let mut x = 0.3f32;
    let ns = best_of(7, || {
        for i in 0..n {
            x = if i % 997 == 0 { -x } else { x };
            let y = r.tick(x, -x * 0.5);
            acc += y[0] + y[1];
        }
    }) / n as f64;
    println!("[perf] FDN reverb: {ns:.1} ns/frame ({acc})");
    assert!(ns < 60.0, "FDN reverb {ns:.1} ns/frame");
}

/// The same reverb sixteen frames at a time, as the effects run it.
#[test]
fn fdn_reverb_runs() {
    use perform_engine::fx::kit::REV_RUN;
    let mut r = perform_engine::fx::kit::Reverb::new(48000.0);
    let runs = 3000;
    let mut buf = [0f32; 2 * REV_RUN];
    let ns = best_of(7, || {
        for i in 0..runs {
            buf[i % 32] += 0.3;
            r.run(&mut buf);
        }
    }) / (runs * REV_RUN) as f64;
    println!("[perf] FDN reverb, runs of {REV_RUN}: {ns:.1} ns/frame ({})", buf[0]);
    assert!(ns < 40.0, "FDN reverb {ns:.1} ns/frame");
}

#[test]
fn sinc_read_per_frame() {
    let t = SincTable::get();
    let frames = 48000;
    let s: Vec<f32> = (0..2 * frames).map(|i| ((i as f32) * 0.013).sin()).collect();
    let mut w = vec![0f32; MAX_TAPS];
    let mut acc = 0f32;
    for speed in [1.0f64, 1.06, 2.0] {
        let n = 20000;
        let ns = best_of(7, || {
            let mut pos = 100.0;
            for _ in 0..n {
                let v = interp::read(&t, &s, frames, pos, speed, &mut w);
                acc += v[0] + v[1];
                pos += speed;
            }
        }) / n as f64;
        println!("[perf] sinc read at {speed}×: {ns:.1} ns/frame ({acc})");
        assert!(ns < if speed > 1.5 { 400.0 } else { 240.0 }, "sinc read {ns:.1} ns/frame at {speed}×");
    }
}
