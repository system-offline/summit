//! [perf] The Pro DJ Link deck source on the lighting render thread: no allocation per frame and no waiting on the
//! listener (when its lock is held, the last-known input plays on, extrapolated).
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use perform_lighting::DeckSource;
use perform_prodjlink::listener::{DeckAssign, Shared};
use perform_prodjlink::packet::{synth, PORT_BEAT};
use perform_prodjlink::source::LinkDeckSource;

struct Counting;
thread_local! { static WATCH: Cell<bool> = const { Cell::new(false) }; }
static ALLOCS: AtomicU64 = AtomicU64::new(0);
fn watched() -> bool {
    WATCH.try_with(|w| w.get()).unwrap_or(false)
}
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if watched() {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        if watched() {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.dealloc(p, l) }
    }
}
#[global_allocator]
static A: Counting = Counting;

#[test]
fn link_source_reads_without_allocating_or_waiting() {
    let sh = Arc::new(Shared::new());
    {
        let mut l = sh.link.lock().unwrap();
        for n in 1..=4u8 {
            l.ingest(PORT_BEAT, &synth::abs_position(n, 300, 10_000, 0.0, 124.0), 1.0).unwrap();
            l.ingest(PORT_BEAT, &synth::abs_position(n, 300, 10_030, 0.0, 124.0), 1.03).unwrap();
        }
        sh.decks.lock().unwrap()[0] = DeckAssign { track_id: Some("abc".into()), bpm: Some(124.0), beat_offset: Some(0.1), ..Default::default() };
    }
    let mut src = LinkDeckSource::new(sh.clone());
    let first = src.read();
    assert!(first.decks[..4].iter().all(|d| d.loaded), "four players followed");
    // steady state: no allocation
    let a0 = ALLOCS.load(Ordering::Relaxed);
    WATCH.with(|w| w.set(true));
    for _ in 0..1000 {
        std::hint::black_box(src.read());
    }
    WATCH.with(|w| w.set(false));
    assert_eq!(ALLOCS.load(Ordering::Relaxed) - a0, 0, "LinkDeckSource::read allocated");
    // the listener holds its lock: read returns at once (last-known, moved on)
    let held = sh.link.lock().unwrap();
    let t = Instant::now();
    let m = src.read();
    assert!(t.elapsed() < Duration::from_millis(2), "read waited on the listener's lock");
    assert!(m.decks[0].loaded);
    drop(held);
}
