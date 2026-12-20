//! [perf] Audio-thread budget: µs per callback for 1, 2, 4 and 8 decks under festival load, and
//! the no-allocation guarantee for every configuration.
//!
//! Load per deck: real-ish audio (noise-shaped music: kick clicks, bass, pads, hats), stems
//! attached, key lock on at +3 % pitch (the stretcher really works), sync on (decks follow deck
//! 1), EQ and filter moving every callback (commands through the queue, as a controller sends
//! them), colour FX on. Beat FX: FX1 echo on the master, FX2 reverb on deck 1's channel, PAD FX
//! roll on deck 1's vocals (stem FX). Meters on.
//!
//! The engine has `DECKS = 8` (the app shows 2 or 4); every size runs on one core.
//!
//! Run the report: `cargo test --profile fasttest -p perform_engine --test perf_audio -- --nocapture`
mod common;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

mod perf_rig;
use perf_rig::*;
use common::SR;
use perform_engine::fx::FxKind;
use perform_engine::Command;

struct Counting;
thread_local! {
    static WATCH: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<u64> = const { Cell::new(0) };
}
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if WATCH.with(|w| w.get()) {
            COUNT.with(|c| c.set(c.get() + 1));
        }
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        if WATCH.with(|w| w.get()) {
            COUNT.with(|c| c.set(c.get() + 1));
        }
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        if WATCH.with(|w| w.get()) {
            COUNT.with(|c| c.set(c.get() + 1));
        }
        unsafe { System.realloc(p, l, n) }
    }
}
#[global_allocator]
static A: Counting = Counting;

/// [perf] C / C++ allocations too (the key-lock stretcher is C++: its `new` / `malloc` bypass
/// Rust's global allocator). libmalloc calls `malloc_logger` (the MallocStackLogging hook) on
/// every allocation and free in every zone; count those while `WATCH` is set on this thread.
#[cfg(target_os = "macos")]
mod czone {
    type Logger = unsafe extern "C" fn(u32, usize, usize, usize, usize, u32);
    extern "C" {
        static mut malloc_logger: Option<Logger>;
    }
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
    /// The watched thread (pthread_self), 0 = none. Not a thread-local: the first touch of a
    /// thread-local on a thread mallocs, which would call back in here.
    static WATCHED: AtomicUsize = AtomicUsize::new(0);
    static COUNT: AtomicU64 = AtomicU64::new(0);
    unsafe extern "C" fn log(_ty: u32, _a1: usize, _a2: usize, _a3: usize, _res: usize, _skip: u32) {
        let w = WATCHED.load(Relaxed);
        if w != 0 && w == (unsafe { libc::pthread_self() } as usize) {
            COUNT.fetch_add(1, Relaxed);
        }
    }
    pub fn install() {
        unsafe { malloc_logger = Some(log) };
    }
    pub fn watch(on: bool) {
        WATCHED.store(if on { (unsafe { libc::pthread_self() }) as usize } else { 0 }, Relaxed);
    }
    pub fn take() -> u64 {
        COUNT.swap(0, Relaxed)
    }
}
#[cfg(not(target_os = "macos"))]
mod czone {
    pub fn install() {}
    pub fn watch(_: bool) {}
    pub fn take() -> u64 {
        0
    }
}

/// The C-level hook sees a plain `malloc` / `free` (else the no-allocation test proves nothing
/// about the C++ stretcher).
#[test]
#[cfg(target_os = "macos")]
fn c_allocation_hook_sees_malloc() {
    czone::install();
    czone::watch(true);
    unsafe {
        let p = libc::malloc(1000);
        std::hint::black_box(p);
        libc::free(p);
        let q = libc::malloc(100_000);
        std::hint::black_box(q);
        libc::free(q);
    }
    czone::watch(false);
    let n = czone::take();
    assert!(n >= 4, "the malloc-zone hook saw {n} of 4 C allocations / frees");
}

fn budget_us(frames: usize) -> f64 {
    frames as f64 / SR as f64 * 1e6
}

/// The table (run with --nocapture) and the budget: 8 decks at full load, 128-frame callbacks,
/// mean under 25 % of the real-time budget and p99 under 75 % (thread CPU time, so other
/// processes on a busy machine don't fail it).
#[test]
fn audio_budget_1_2_4_8_decks() {
    let optimised = !cfg!(debug_assertions);
    let mut rows = Vec::new();
    for &frames in &[128usize, 512] {
        let mut prev: Option<(usize, f64)> = None;
        for &decks in &[1usize, 2, 4, 8] {
            let s = measure(decks, frames, if optimised { 8.0 } else { 0.5 });
            let b = budget_us(frames);
            let marginal = prev.map(|(pd, pm)| (s.mean - pm) / (decks - pd) as f64);
            println!(
                "[perf] {decks} deck(s) {frames:>3} frames: cpu mean {:7.1} µs  p50 {:7.1}  p99 {:7.1}  max {:7.1} (wall p99 {:7.1})  = p50 {:5.1} % / p99 {:5.1} % of {:.0} µs{}",
                s.mean,
                s.p50,
                s.p99,
                s.max,
                s.wall_p99,
                100.0 * s.p50 / b,
                100.0 * s.p99 / b,
                b,
                marginal.map(|m| format!("  (+{m:.1} µs/deck, mean)")).unwrap_or_default()
            );
            prev = Some((decks, s.mean));
            let _ = marginal;
            rows.push((decks, frames, s));
        }
    }
    if !optimised {
        return;
    }
    for (decks, frames, s) in &rows {
        if *decks == 8 && *frames == 128 {
            let b = budget_us(128);
            // Measured (M4 Pro, 2026-12-20, one 8-deck core, key-lock stagger): mean 198 µs (7.4 %),
            // p99 284 µs (10.6 %). Unstaggered p99 was 1155 µs. Budgets ~3× / ~2× / ~7×.
            assert!(s.mean < 0.25 * b, "8 decks: mean {:.1} µs = {:.1} % of the 128-frame budget", s.mean, 100.0 * s.mean / b);
            // Key-lock stagger: bursts never pile up, so p99 stays within one burst of the mean.
            assert!(s.p99 < 2.0 * s.mean + 150.0, "8 decks: p99 {:.1} µs vs mean {:.1}: key-lock bursts piling up?", s.p99, s.mean);
            assert!(s.p99 < 0.75 * b, "8 decks: p99 {:.1} µs = {:.1} % of the 128-frame budget", s.p99, 100.0 * s.p99 / b);
        }
    }
}

/// No allocation or free on the audio thread, for every rig size and both callback sizes, with
/// controls moving, sync, keylock, stems and FX (including switching effect kinds and a load).
#[test]
fn audio_thread_never_allocates_1_2_4_8_decks() {
    czone::install();
    for &decks in &[1usize, 2, 4, 8] {
        for &frames in &[128usize, 512, 64, 1500] {
            let mut rig = Rig::new(decks);
            let mut out = vec![0f32; 2 * frames];
            let mut allocs = 0;
            for k in 0..300 {
                rig.twiddle();
                if k % 50 == 0 {
                    let (_, h) = &mut rig.cores[0];
                    h.command(Command::FxSelect { unit: 1, kind: FxKind::ALL[(k / 50) % FxKind::ALL.len()] }).unwrap();
                    h.command(Command::FxBeatStep { unit: 0, dir: 1 }).unwrap();
                    h.command(Command::BeatJump { deck: 0, beats: 4.0 }).unwrap();
                    h.command(Command::Loop { deck: 0, beats: if k % 100 == 0 { 4.0 } else { 0.0 } }).unwrap();
                }
                WATCH.with(|w| w.set(true));
                czone::watch(true);
                rig.callback(&mut out);
                czone::watch(false);
                WATCH.with(|w| w.set(false));
                allocs += COUNT.with(|c| c.replace(0)) + czone::take();
                rig.gc();
            }
            assert_eq!(allocs, 0, "{decks} decks, {frames}-frame callbacks: the audio thread allocated or freed {allocs} times (Rust + C/C++)");
        }
    }
}

/// Where the time goes (print only): 4 decks, 128 frames, full load with one part off at a time.
#[test]
fn audio_cost_attribution() {
    if cfg!(debug_assertions) {
        return;
    }
    let unstaggered8 = measure_with(8, 128, 6.0, Load { stagger: false, ..FULL });
    let staggered8 = measure_with(8, 128, 6.0, FULL);
    println!(
        "[perf] key-lock stagger, 8 decks @128: off mean {:.1} p99 {:.1} max {:.1} → on mean {:.1} p99 {:.1} max {:.1}",
        unstaggered8.mean, unstaggered8.p99, unstaggered8.max, staggered8.mean, staggered8.p99, staggered8.max
    );
    let base = measure_with(4, 128, 6.0, FULL);
    println!("[perf] attribution, 4 decks @128: full: mean {:.1} p50 {:.1} p99 {:.1} max {:.1}", base.mean, base.p50, base.p99, base.max);
    let parts: [(&str, Load); 8] = [
        ("key-lock stagger", Load { stagger: false, ..FULL }),
        ("keylock", Load { keylock: false, ..FULL }),
        ("beat FX", Load { fx: false, ..FULL }),
        ("stems", Load { stems: false, ..FULL }),
        ("sync", Load { sync: false, ..FULL }),
        ("colour", Load { colour: false, ..FULL }),
        ("meters", Load { meters: false, ..FULL }),
        ("moving EQ/filter", Load { twiddle: false, ..FULL }),
    ];
    for (name, l) in parts {
        let s = measure_with(4, 128, 6.0, l);
        println!(
            "[perf]   without {name:<16}: mean {:6.1} p50 {:6.1} p99 {:6.1} max {:6.1}  → {name} costs mean {:+6.1} µs, p99 {:+6.1} µs",
            s.mean, s.p50, s.p99, s.max, base.mean - s.mean, base.p99 - s.p99
        );
    }
}

/// Diagnostic (ignored): where each deck's key-lock burst lands in the 1440-frame interval
/// (`CB=16` for finer resolution). Staggered decks show distinct slots 180 frames apart.
#[test]
#[ignore]
fn debug_burst_phase() {
    for (deck, sync) in [(0u8, false), (1, false), (2, false), (1, true), (2, true)] {
        let n = (deck + 1) as usize;
        let mut rig = Rig::with(n, Load { sync, ..FULL });
        let cb = std::env::var("CB").ok().and_then(|v| v.parse().ok()).unwrap_or(64usize);
        let mut out = vec![0f32; 2 * cb];
        let mut frame = rig.cores[0].0.frames_rendered();
        let mut hits = Vec::new();
        for _ in 0..2000 {
            let c0 = cpu_us();
            rig.callback(&mut out);
            let dt = cpu_us() - c0;
            if dt > 60.0 {
                hits.push((frame % 1440, dt as u32));
            }
            frame += cb as u64;
        }
        println!("[perf] decks {n} sync {sync}: bursts at frame%1440 {:?}", &hits[..hits.len().min(24)]);
    }
}

/// Idle decks cost nothing: 4 decks playing on the 8-deck core vs the same 4 decks with the
/// 4 idle decks' per-block work (they are skipped unless loaded or running). Prints the cost of
/// one idle deck as the difference between 4 active and 4 active + 4 loaded-but-paused decks.
#[test]
fn idle_decks_cost_nothing() {
    if cfg!(debug_assertions) {
        return;
    }
    let four = measure(4, 128, 6.0);
    // 4 playing + 4 loaded and paused (a real 8-deck rig between tracks).
    let mut rig = Rig::new(4);
    {
        let (core, h) = &mut rig.cores[0];
        for d in 4..perform_engine::command::DECKS as u8 {
            let (mix, _) = music(50 + d as u32);
            common::load(h, d, mix, Some(126.0));
        }
        common::render(core, 4096);
    }
    let mut out = vec![0f32; 2 * 128];
    for _ in 0..200 {
        rig.twiddle();
        rig.callback(&mut out);
    }
    let n = (6.0 * SR as f64 / 128.0) as usize;
    let mut t = Vec::with_capacity(n);
    for _ in 0..n {
        rig.twiddle();
        let c0 = cpu_us();
        rig.callback(&mut out);
        t.push(cpu_us() - c0);
        rig.gc();
    }
    let mean = t.iter().sum::<f64>() / n as f64;
    println!(
        "[perf] 4 playing of 8 (4 empty): mean {:.1} µs; + 4 loaded paused: mean {:.1} µs → {:.2} µs per idle loaded deck",
        four.mean,
        mean,
        (mean - four.mean) / 4.0
    );
    assert!((mean - four.mean) / 4.0 < 5.0, "an idle loaded deck costs {:.1} µs per callback", (mean - four.mean) / 4.0);
}
