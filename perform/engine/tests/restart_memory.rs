//! [sw-bugs] Audio stopped and started: every engine gives back everything it allocated. Counted here at the allocator,
//! because malloc's own "in use" figure includes freed blocks it parks for reuse (it rose for ~50 restarts, then stood).
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering::SeqCst};
use std::time::Duration;

struct Counting;
static LIVE: AtomicI64 = AtomicI64::new(0);
static BIG: AtomicUsize = AtomicUsize::new(0);
static TRACE: AtomicBool = AtomicBool::new(false);
fn note(size: usize) {
    LIVE.fetch_add(size as i64, SeqCst);
    BIG.fetch_max(size, SeqCst);
    if size > 1_000_000 && TRACE.swap(false, SeqCst) {
        eprintln!("[alloc] {size} bytes\n{}", std::backtrace::Backtrace::force_capture());
        TRACE.store(true, SeqCst);
    }
}
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        note(l.size());
        unsafe { System.alloc(l) }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        note(l.size());
        unsafe { System.alloc_zeroed(l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        LIVE.fetch_sub(l.size() as i64, SeqCst);
        note(n);
        unsafe { System.realloc(p, l, n) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size() as i64, SeqCst);
        unsafe { System.dealloc(p, l) }
    }
}
#[global_allocator]
static A: Counting = Counting;

#[test]
fn a_hundred_audio_restarts_give_everything_back() {
    let restart = || {
        let e = perform_engine::Engine::new(perform_engine::OutputConfig::null(48000)).unwrap();
        std::thread::sleep(Duration::from_millis(10));
        drop(e);
    };
    for _ in 0..3 {
        restart();
    }
    TRACE.store(std::env::var_os("SUMMIT_ALLOC_TRACE").is_some(), SeqCst);
    restart();
    TRACE.store(false, SeqCst);
    let before = LIVE.load(SeqCst);
    for _ in 0..100 {
        restart();
    }
    let kept = LIVE.load(SeqCst) - before;
    println!("[mem] 100 restarts keep {kept} bytes; largest block {} bytes", BIG.load(SeqCst));
    assert!(kept.abs() < 64 * 1024, "100 restarts keep {kept} bytes");
}
