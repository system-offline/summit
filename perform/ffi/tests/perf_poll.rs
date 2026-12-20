//! [perf] Cost of the Swift side's engine polls: `pe_frame` (every display frame, 120 Hz) and
//! `pe_fx_json` (the FX strip, 10 Hz), in ns per call and heap allocations per call.
//! `cargo test --profile fasttest -p perform_ffi --test perf_poll -- --nocapture`
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::Instant;

use perform_ffi::*;

struct Counting;
static WATCH: AtomicBool = AtomicBool::new(false);
static COUNT: AtomicU64 = AtomicU64::new(0);
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if WATCH.load(Relaxed) {
            COUNT.fetch_add(1, Relaxed);
        }
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
}
#[global_allocator]
static A: Counting = Counting;

#[test]
fn poll_cost() {
    let cfg = PEConfig { output: 1, sample_rate: 48000, buffer_frames: 256, midi_autoconnect: false };
    let h = unsafe { pe_create(&cfg) };
    assert!(!h.is_null());
    let n = 20_000;
    let mut f = PEFrame::default();
    for _ in 0..1000 {
        unsafe { pe_frame(h, &mut f) };
    }
    // Other threads (the null output's render thread) allocate too: count only while polling,
    // and the render thread doesn't allocate (tests/perf_audio.rs), so the count is ours.
    WATCH.store(true, Relaxed);
    let t0 = Instant::now();
    for _ in 0..n {
        unsafe { pe_frame(h, &mut f) };
        std::hint::black_box(&f);
    }
    let frame_ns = t0.elapsed().as_secs_f64() * 1e9 / n as f64;
    WATCH.store(false, Relaxed);
    let frame_allocs = COUNT.swap(0, Relaxed) as f64 / n as f64;

    let m = 2000;
    WATCH.store(true, Relaxed);
    let t1 = Instant::now();
    for _ in 0..m {
        let p = unsafe { pe_fx_json(h) };
        unsafe { pe_string_free(p) };
    }
    let fx_ns = t1.elapsed().as_secs_f64() * 1e9 / m as f64;
    WATCH.store(false, Relaxed);
    let fx_allocs = COUNT.swap(0, Relaxed) as f64 / m as f64;
    unsafe { pe_destroy(h) };
    println!(
        "[perf] pe_frame ({} decks, {} bytes): {:.0} ns/call, {:.2} allocs/call → {:.3} % of a 120 Hz frame; pe_fx_json: {:.0} ns/call, {:.1} allocs/call",
        PE_DECKS,
        std::mem::size_of::<PEFrame>(),
        frame_ns,
        frame_allocs,
        100.0 * frame_ns / 8.33e6,
        fx_ns,
        fx_allocs
    );
    assert!(frame_allocs < 0.01, "pe_frame allocates ({frame_allocs:.2} per call)");
    if !cfg!(debug_assertions) {
        assert!(frame_ns < 20_000.0, "pe_frame {frame_ns:.0} ns per call");
    }
}
