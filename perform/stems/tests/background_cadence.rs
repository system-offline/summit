//! [r35] Six decks at full load on 128-frame buffers, at a sound card's pace on a real-time thread in an audio
//! work-group (the method of engine/tests/cadence.rs), while the app's own background work runs at the priority the app
//! gives it: loading tracks, analysis (two workers), stem separation (GPU), and all of it at once.
//! `cargo test --profile fasttest -p perform_stems --test background_cadence -- --nocapture`
//! Separation needs the weights in ~/summit/models/stems (read only); without them that part is left out.
#![cfg(target_os = "macos")]
#[path = "../../engine/tests/common/mod.rs"]
mod common;
#[path = "../../engine/tests/perf_rig/mod.rs"]
mod perf_rig;
use perf_rig::*;
use perform_stems::qos;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;

#[repr(C)]
struct Constraint(u32, u32, u32, i32);
#[repr(C, align(8))]
struct Opaque([u8; 256]);
extern "C" {
    fn mach_absolute_time() -> u64;
    fn mach_wait_until(t: u64) -> i32;
    fn mach_timebase_info(t: *mut [u32; 2]) -> i32;
    fn pthread_mach_thread_np(t: libc::pthread_t) -> u32;
    fn thread_policy_set(thread: u32, flavor: u32, info: *const Constraint, count: u32) -> i32;
}
#[link(name = "AudioToolbox", kind = "framework")]
extern "C" {
    fn AudioWorkIntervalCreate(name: *const libc::c_char, clock: u32, attr: *mut Opaque) -> *mut libc::c_void;
    fn os_workgroup_join(g: *mut libc::c_void, token: *mut Opaque) -> i32;
    fn os_workgroup_leave(g: *mut libc::c_void, token: *mut Opaque);
    fn os_workgroup_interval_start(g: *mut libc::c_void, start: u64, deadline: u64, data: *mut Opaque) -> i32;
    fn os_workgroup_interval_finish(g: *mut libc::c_void, data: *mut Opaque) -> i32;
}

const FRAMES: usize = 128;

/// Per buffer, from the moment it was due to the moment it was done, % of the buffer, sorted; and those over 100.
/// The third, for the worst buffer: when the thread woke, and the CPU time its render took (both % of the buffer).
fn paced(secs: f64) -> (Vec<f64>, usize, (f64, f64)) {
    std::thread::spawn(move || {
        let null = std::ptr::null_mut::<Opaque>();
        let mut tb = [0u32; 2];
        unsafe { mach_timebase_info(&mut tb) };
        let period = (FRAMES as f64 / 48000.0 * 1e9 * tb[1] as f64 / tb[0] as f64) as u64;
        let mut rig = Rig::new(6);
        let mut out = vec![0f32; 2 * FRAMES];
        let c = Constraint(period as u32, (period / 2) as u32, period as u32, 1);
        let mut token = Opaque([0; 256]);
        let n = (secs * 48000.0 / FRAMES as f64) as usize;
        let mut done = Vec::with_capacity(n);
        let mut worst = (0.0, (0.0, 0.0));
        unsafe {
            assert_eq!(thread_policy_set(pthread_mach_thread_np(libc::pthread_self()), 2, &c, 4), 0);
            let group = AudioWorkIntervalCreate(c"summit.background".as_ptr(), 32, null);
            assert_eq!(os_workgroup_join(group, &mut token), 0);
            let mut due = mach_absolute_time() + period;
            for k in 0..n + 200 {
                rig.twiddle();
                rig.gc();
                mach_wait_until(due);
                let (t0, cpu) = (mach_absolute_time(), cpu_us());
                os_workgroup_interval_start(group, t0, due + period, null);
                rig.callback(&mut out);
                os_workgroup_interval_finish(group, null);
                let (t, cpu) = (mach_absolute_time(), cpu_us() - cpu);
                if k >= 200 {
                    let at = |t: u64| 100.0 * (t - due) as f64 / period as f64;
                    done.push(at(t));
                    if at(t) > worst.0 {
                        worst = (at(t), (at(t0), 100.0 * cpu * 48000.0 / FRAMES as f64 / 1e6));
                    }
                }
                due = (due + period).max(t);
            }
            os_workgroup_leave(group, &mut token);
        }
        done.sort_by(f64::total_cmp);
        let missed = done.iter().filter(|x| **x > 100.0).count();
        (done, missed, worst.1)
    })
    .join()
    .unwrap()
}

type Work = Box<dyn Fn() + Send + Sync>;

/// `threads` threads at `class` repeating `f` until stopped; counts the rounds.
fn spawn(stop: &Arc<AtomicBool>, rounds: &Arc<AtomicUsize>, class: u32, threads: usize, f: Arc<Work>) -> Vec<std::thread::JoinHandle<()>> {
    (0..threads)
        .map(|_| {
            let (stop, rounds, f) = (stop.clone(), rounds.clone(), f.clone());
            std::thread::spawn(move || {
                qos::set(class); // 0 = as a plain new thread starts (the app's deck loads)
                while !stop.load(Relaxed) {
                    f();
                    rounds.fetch_add(1, Relaxed);
                }
            })
        })
        .collect()
}

#[test]
fn the_apps_own_work_never_costs_a_buffer() {
    if cfg!(debug_assertions) {
        return;
    }
    const BACKGROUND: u32 = 0x09;
    let secs = std::env::var("CADENCE_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(5.0);
    let (mix, _) = music(7);
    let mix = Arc::new(mix);
    let load: Arc<Work> = {
        let m = mix.clone();
        // A deck load after the file is read: resample 44.1 -> 48 kHz, waveform, beat phase (engine/src/track.rs).
        Arc::new(Box::new(move || {
            let d = perform_engine::track::Decoded { samples: m.to_vec(), sample_rate: 44100, damaged: 0.0 };
            std::hint::black_box(perform_engine::Track::from_decoded(d, 48000, Some(126.0)).unwrap());
        }))
    };
    let analyse: Arc<Work> = {
        let m = mix.clone();
        Arc::new(Box::new(move || {
            let v = summit_analysis::PcmView { sample_rate: 48000, channels: 2, samples: &m };
            std::hint::black_box(summit_analysis::analyze_view(v, &Default::default()).ok());
        }))
    };
    let weights = std::path::PathBuf::from(std::env::var_os("HOME").unwrap()).join("summit/models/stems/htdemucs.safetensors");
    let separate = |class: u32, stop: &Arc<AtomicBool>, rounds: &Arc<AtomicUsize>| {
        let (stop, rounds, w, m) = (stop.clone(), rounds.clone(), weights.clone(), mix.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        let h = std::thread::spawn(move || {
            qos::set(class);
            let model = perform_stems::native::Model::load(&w);
            let _ = tx.send(());
            let Ok(mut model) = model else { return println!("[background] no separator here: left out") };
            while !stop.load(Relaxed) {
                model.separate(&m, |_| {}, &AtomicI32::new(0)).unwrap();
                rounds.fetch_add(1, Relaxed);
            }
        });
        let _ = rx.recv();
        h
    };
    let has_model = weights.is_file();
    for what in ["nothing", "loading tracks", "analysis", "analysis, old class", "separation", "separation, utility", "all at once"] {
        if std::env::var("BACKGROUND_ONLY").is_ok_and(|v| v != what) {
            continue;
        }
        let (stop, rounds) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)));
        let mut work = Vec::new();
        let all = what == "all at once";
        if all || what == "loading tracks" {
            work.extend(spawn(&stop, &rounds, 0, 1, load.clone()));
        }
        if all || what == "analysis" {
            work.extend(spawn(&stop, &rounds, BACKGROUND, 2, analyse.clone()));
        }
        if what == "analysis, old class" {
            work.extend(spawn(&stop, &rounds, 0, 2, analyse.clone()));
        }
        if has_model && (all || what.starts_with("separation")) {
            work.push(separate(if what.ends_with("utility") { qos::UTILITY } else { qos::USER_INITIATED }, &stop, &rounds));
        }
        let (d, missed, (woke, cpu)) = paced(secs);
        stop.store(true, Relaxed);
        work.into_iter().for_each(|w| w.join().unwrap());
        let q = |p: f64| d[((d.len() - 1) as f64 * p) as usize];
        println!(
            "[background] {what:<20} buffer done at p50 {:4.1} %  p99 {:4.1}  p99.9 {:4.1}  max {:5.1} (woke at {woke:.1}, {cpu:.1} of CPU) | missed {missed} of {} | {} rounds of work",
            q(0.5), q(0.99), q(0.999), q(1.0), d.len(), rounds.load(Relaxed)
        );
        // (other programs may cost a buffer on a developer's Mac; the app's own work must not make it a pattern)
        assert!(q(0.999) < 100.0 && missed <= 2, "{what}: {missed} buffers missed");
    }
}
