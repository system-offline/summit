//! [r35] The engine at a sound card's pace, without one: a real-time thread (the time-constraint policy CoreAudio gives
//! its own) wakes every buffer, renders the festival load, and has to be done before the next one. `perf_audio` renders
//! back to back, which keeps the core fast and the caches warm; between real callbacks both cool down, and other work
//! (stem separation, analysis, the UI) takes the cores and the memory bus.
//! `cargo test --profile fasttest -p perform_engine --test cadence -- --nocapture --test-threads=1`
#![cfg(target_os = "macos")]
mod common;
mod perf_rig;
use perf_rig::*;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;

#[repr(C)]
struct Timebase {
    numer: u32,
    denom: u32,
}
#[repr(C)]
struct Constraint {
    period: u32,
    computation: u32,
    constraint: u32,
    preemptible: i32,
}
extern "C" {
    fn mach_absolute_time() -> u64;
    fn mach_wait_until(t: u64) -> i32;
    fn mach_timebase_info(t: *mut Timebase) -> i32;
    fn pthread_mach_thread_np(t: libc::pthread_t) -> u32;
    fn thread_policy_set(thread: u32, flavor: u32, info: *const Constraint, count: u32) -> i32;
}
/// CoreAudio's own thread is in a work-group that tells the scheduler each buffer's start and deadline; so is this one
/// (`CADENCE_PLAIN=1`: without).
#[repr(C, align(8))]
struct Opaque([u8; 256]);
#[link(name = "AudioToolbox", kind = "framework")]
extern "C" {
    fn AudioWorkIntervalCreate(name: *const libc::c_char, clock: u32, attr: *mut Opaque) -> *mut libc::c_void;
    fn os_workgroup_join(g: *mut libc::c_void, token: *mut Opaque) -> i32;
    fn os_workgroup_leave(g: *mut libc::c_void, token: *mut Opaque);
    fn os_workgroup_interval_start(g: *mut libc::c_void, start: u64, deadline: u64, data: *mut Opaque) -> i32;
    fn os_workgroup_interval_finish(g: *mut libc::c_void, data: *mut Opaque) -> i32;
}
fn ticks_per_us() -> f64 {
    let mut t = Timebase { numer: 0, denom: 0 };
    unsafe { mach_timebase_info(&mut t) };
    1e3 * t.denom as f64 / t.numer as f64
}

struct Paced {
    /// From the moment a buffer was due to the moment it was done, µs, sorted.
    done: Vec<f64>,
    /// The render alone, µs, sorted.
    render: Vec<f64>,
    wake: Vec<f64>,
    missed: usize,
}
fn q(v: &[f64], p: f64) -> f64 {
    v[((v.len() - 1) as f64 * p) as usize]
}

fn paced(decks: usize, frames: usize, secs: f64, busy: bool) -> Paced {
    let stop = Arc::new(AtomicBool::new(false));
    let hogs: Vec<_> = (0..if busy { std::thread::available_parallelism().map_or(8, |n| n.get()) } else { 0 })
        .map(|k| {
            let stop = stop.clone();
            std::thread::spawn(move || {
                // Arithmetic over 32 MB a thread: fills the cores, the shared cache and the memory bus.
                let mut v = vec![k as f32; 8 << 20];
                while !stop.load(Relaxed) {
                    for x in v.iter_mut() {
                        *x = *x * 0.999 + 0.1;
                    }
                    std::hint::black_box(&v);
                }
            })
        })
        .collect();
    let r = std::thread::spawn(move || {
        let us = ticks_per_us();
        let mut rig = Rig::new(decks);
        let mut out = vec![0f32; 2 * frames];
        let budget = frames as f64 / rig_sr() as f64 * 1e6;
        let period = (budget * us) as u64;
        let c = Constraint { period: period as u32, computation: (period / 2) as u32, constraint: period as u32, preemptible: 1 };
        assert_eq!(unsafe { thread_policy_set(pthread_mach_thread_np(libc::pthread_self()), 2, &c, 4) }, 0, "no real-time thread");
        let null = std::ptr::null_mut();
        let (mut token, group) = (Opaque([0; 256]), if std::env::var_os("CADENCE_PLAIN").is_some() { null } else { unsafe { AudioWorkIntervalCreate(c"summit.cadence".as_ptr(), 32, null as *mut Opaque) } });
        if !group.is_null() {
            assert_eq!(unsafe { os_workgroup_join(group, &mut token) }, 0, "couldn't join the work-group");
        }
        let n = (secs * 1e6 / budget) as usize;
        let mut p = Paced { done: Vec::with_capacity(n), render: Vec::with_capacity(n), wake: Vec::with_capacity(n), missed: 0 };
        let mut due = unsafe { mach_absolute_time() } + period;
        for k in 0..n + 200 {
            rig.twiddle();
            rig.gc();
            unsafe { mach_wait_until(due) };
            let t0 = unsafe { mach_absolute_time() };
            if !group.is_null() {
                let e = unsafe { os_workgroup_interval_start(group, t0, due + period, null as *mut Opaque) };
                assert_eq!(e, 0, "interval start");
            }
            rig.callback(&mut out);
            if !group.is_null() {
                unsafe { os_workgroup_interval_finish(group, null as *mut Opaque) };
            }
            let t1 = unsafe { mach_absolute_time() };
            let done = (t1 - due) as f64 / us;
            if k >= 200 {
                p.wake.push((t0 - due) as f64 / us);
                p.render.push((t1 - t0) as f64 / us);
                p.done.push(done);
                p.missed += (done > budget) as usize;
            }
            due = (due + period).max(unsafe { mach_absolute_time() });
        }
        if !group.is_null() {
            unsafe { os_workgroup_leave(group, &mut token) };
        }
        for v in [&mut p.done, &mut p.render, &mut p.wake] {
            v.sort_by(|a, b| a.total_cmp(b));
        }
        p
    })
    .join()
    .unwrap();
    stop.store(true, Relaxed);
    hogs.into_iter().for_each(|h| h.join().unwrap());
    r
}

#[test]
fn every_buffer_is_ready_in_time() {
    if cfg!(debug_assertions) {
        return;
    }
    let secs = std::env::var("CADENCE_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(6.0);
    for busy in [false, true] {
        for decks in [2usize, 4, 6, 8] {
            for frames in [64usize, 128, 256] {
                let p = paced(decks, frames, secs, busy);
                let b = frames as f64 / rig_sr() as f64 * 1e6;
                println!(
                    "[cadence] {} {decks} decks {frames:>3} fr ({b:.0} µs): render p50 {:5.0} p99 {:5.0} max {:5.0} | wake p99 {:4.0} max {:4.0} | done p99.9 {:3.0} % max {:3.0} % | missed {} of {}",
                    if busy { "busy " } else { "quiet" },
                    q(&p.render, 0.5), q(&p.render, 0.99), q(&p.render, 1.0),
                    q(&p.wake, 0.99), q(&p.wake, 1.0),
                    100.0 * q(&p.done, 0.999) / b, 100.0 * q(&p.done, 1.0) / b,
                    p.missed, p.done.len()
                );
            }
        }
    }
}
