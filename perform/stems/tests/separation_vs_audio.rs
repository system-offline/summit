//! [perf] A stem separation (HTDemucs on MLX / Metal, the stems-jobs path) running while 4 decks
//! play the worst-case live rig (engine tests/perf_rig/mod.rs) must not delay the audio callback.
//!
//! A paced "device" thread (USER_INTERACTIVE QoS, like the engine's output thread; CoreAudio's
//! own IO thread is real-time and only better off) renders 128-frame callbacks on schedule for
//! 20 s, first alone, then with a separation of a 40 s track running on a default-QoS thread
//! (the stems-jobs runner's). Reports wall-clock µs per callback p50 / p99 / max and the
//! callbacks that ran late (> the 2.67 ms budget).
//!
//! Needs the GPU, the native separator and the model weights (~/summit/models/stems, read only):
//!   cargo test --profile fasttest -p perform_stems --test separation_vs_audio -- --ignored --nocapture
#[path = "../../engine/tests/common/mod.rs"]
mod common;
#[path = "../../engine/tests/perf_rig/mod.rs"]
mod perf_rig;

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use perf_rig::*;

const FRAMES: usize = 128;
const SR: f64 = 48000.0;

struct Run {
    p50: f64,
    p99: f64,
    max: f64,
    late: usize,
    n: usize,
}

/// Paced callbacks for `secs` on a USER_INTERACTIVE thread; wall µs per render.
fn paced(secs: f64) -> Run {
    std::thread::spawn(move || {
        perform_engine::health::raise_thread_qos();
        let mut rig = Rig::new(4);
        let mut out = vec![0f32; 2 * FRAMES];
        let period = Duration::from_secs_f64(FRAMES as f64 / SR);
        let n = (secs * SR / FRAMES as f64) as usize;
        let mut t = Vec::with_capacity(n);
        let mut next = Instant::now();
        for _ in 0..n {
            next += period;
            rig.twiddle();
            let t0 = Instant::now();
            rig.callback(&mut out);
            t.push(t0.elapsed().as_secs_f64() * 1e6);
            rig.gc();
            let now = Instant::now();
            if next > now {
                std::thread::sleep(next - now);
            } else {
                next = now;
            }
        }
        let budget = FRAMES as f64 / SR * 1e6;
        let late = t.iter().filter(|&&x| x > budget).count();
        t.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let q = |p: f64| t[((t.len() - 1) as f64 * p) as usize];
        Run { p50: q(0.5), p99: q(0.99), max: *t.last().unwrap(), late, n: t.len() }
    })
    .join()
    .unwrap()
}

#[test]
#[ignore]
fn separation_does_not_delay_the_audio_callback() {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap();
    let weights = home.join("summit/models/stems/htdemucs.safetensors");
    assert!(weights.is_file(), "no model weights at {}", weights.display());

    let alone = paced(20.0);

    // The separation, on its own thread at default QoS (as the stems-jobs runner), looping
    // until the audio run ends.
    let stop = Arc::new(AtomicBool::new(false));
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let sep = {
        let stop = stop.clone();
        std::thread::Builder::new()
            .name("stems-jobs".into())
            .spawn(move || {
                let mut model = perform_stems::native::Model::load(&weights).expect("load model");
                let (mix, _) = music(7);
                // 44.1 kHz input; the rate doesn't matter for the load.
                let cancel = AtomicI32::new(0);
                ready_tx.send(()).unwrap();
                let mut runs = 0;
                while !stop.load(Ordering::Relaxed) {
                    let t0 = Instant::now();
                    model.separate(&mix, |_| {}, &cancel).expect("separate");
                    runs += 1;
                    println!("[perf] separation of {:.0} s took {:.1} s", LEN_S, t0.elapsed().as_secs_f64());
                }
                runs
            })
            .unwrap()
    };
    ready_rx.recv().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let busy = paced(20.0);
    stop.store(true, Ordering::Relaxed);
    let runs = sep.join().unwrap();

    let budget = FRAMES as f64 / SR * 1e6;
    for (name, r) in [("alone", &alone), ("with separation", &busy)] {
        println!(
            "[perf] 4 decks worst case, 128-frame paced callbacks, {name:<16}: p50 {:6.1} µs  p99 {:6.1}  max {:7.1}  late {}/{} (budget {:.0} µs)",
            r.p50, r.p99, r.max, r.late, r.n, budget
        );
    }
    println!("[perf] separations completed during the run: {runs}");
    // Budget: the separation must not push the callback near its deadline. p99 within 2× of the
    // run alone (+200 µs for scheduler noise) and no callback over the budget.
    assert!(busy.p99 < 2.0 * alone.p99 + 200.0, "separation raised callback p99 {:.0} → {:.0} µs", alone.p99, busy.p99);
    // (A paced test thread is not CoreAudio's real-time thread: allow the odd scheduler hiccup the run alone also shows.)
    assert!(busy.late <= alone.late + 2, "{} callbacks overran 2.67 ms while separating (alone: {}; max {:.0} µs)", busy.late, alone.late, busy.max);
}
