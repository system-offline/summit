//! [zerocopy] The lighting region (`pe_light_shared`): the render thread's publish hook is allocation-free, the region
//! follows the running system, readers use only the seqlock (never the lighting mutex), and it reads "off" after disable.
//! `cargo test --profile fasttest -p perform_ffi --features lighting --test light_shared -- --nocapture`
#![cfg(feature = "lighting")]
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::ffi::CString;
use std::sync::atomic::{fence, AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use perform_ffi::lighting::*;
use perform_ffi::*;

struct Counting;
thread_local! {
    static WATCH: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<u64> = const { Cell::new(0) };
}
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let _ = WATCH.try_with(|w| if w.get() { COUNT.with(|c| c.set(c.get() + 1)) });
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        let _ = WATCH.try_with(|w| if w.get() { COUNT.with(|c| c.set(c.get() + 1)) });
        unsafe { System.dealloc(p, l) }
    }
}
#[global_allocator]
static A: Counting = Counting;

fn venue() -> perform_lighting::Venue {
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../lighting/tests/data/SoundSwitchVenues.bin")).unwrap();
    perform_lighting::soundswitch::venues::import(&b, "MAIN", "test").unwrap()
}

/// Read one field set in place (the header's pe_seq_begin / pe_seq_valid protocol), and how often it had to start over.
fn read_n<T>(r: *const LightRegion, f: impl Fn(&PELightShared) -> T) -> (T, u32) {
    let seq = unsafe { &*(r as *const AtomicU64) };
    let data = unsafe { (*r).data_ptr() };
    let mut again = 0;
    loop {
        let v = seq.load(Ordering::Acquire);
        if v & 1 == 1 {
            std::hint::spin_loop();
            continue;
        }
        let x = f(unsafe { &*data });
        fence(Ordering::Acquire);
        if seq.load(Ordering::Relaxed) == v {
            return (x, again);
        }
        again += 1;
    }
}
fn read<T>(r: *const LightRegion, f: impl Fn(&PELightShared) -> T) -> T {
    read_n(r, f).0
}

/// CPU time this thread has used, ns.
fn cpu_ns() -> u64 {
    extern "C" {
        fn clock_gettime_nsec_np(clock: u32) -> u64;
    }
    unsafe { clock_gettime_nsec_np(16) } // CLOCK_THREAD_CPUTIME_ID
}

#[test]
fn publish_hook_never_allocates() {
    let v = venue();
    let n = v.fixtures.len();
    assert!(n > 0);
    let region = std::sync::Arc::new(LightRegion::new(Default::default()));
    let hook = light_hook(region.clone());
    let mut st = perform_lighting::Status::default();
    st.running = true;
    st.output = "Art-Net 127.0.0.1".into();
    let looks = vec![perform_lighting::show::Look::DARK; n];
    let motion = vec![perform_lighting::build::Motion::NONE; n];
    hook(&st, &v, &looks, &motion); // first call: output strings change
    WATCH.with(|w| w.set(true));
    for i in 0..2000 {
        st.frames = i;
        hook(&st, &v, &looks, &motion);
    }
    WATCH.with(|w| w.set(false));
    let allocs = COUNT.with(|c| c.replace(0));
    assert_eq!(allocs, 0, "the render thread's publish allocated {allocs} times");
    let (frames, count, out) = read(&*region, |s| (s.frame.frames, s.fixture_count, s.output));
    assert_eq!(frames, 1999);
    assert_eq!(count as usize, n);
    assert!(out.starts_with(b"Art-Net 127.0.0.1\0"));
}

#[test]
fn region_follows_the_system_without_the_lock() {
    let cfg = PEConfig { output: 1, sample_rate: 48000, buffer_frames: 256, midi_autoconnect: false };
    let h = unsafe { pe_create(&cfg) };
    assert!(!h.is_null());
    let r = unsafe { pe_light_shared(h) };
    assert!(!r.is_null());
    assert!(!read(r, |s| s.frame.enabled));
    let vj = CString::new(serde_json::to_string(&venue()).unwrap()).unwrap();
    assert_eq!(unsafe { pe_light_enable(h, vj.as_ptr()) }, PE_OK);
    let t0 = Instant::now();
    while read(r, |s| s.frame.frames) < 5 {
        assert!(t0.elapsed() < Duration::from_secs(3), "render thread never published");
        std::thread::sleep(Duration::from_millis(10));
    }
    let (en, fc) = read(r, |s| (s.frame.enabled, s.fixture_count));
    let mut f = PELightFrame::default();
    unsafe { pe_light_frame(h, &mut f) };
    assert!(en && f.enabled && fc == f.fixture_count && fc > 0);
    // The promise itself, without a clock: another thread holds the lighting mutex until 10 000 reads are done. Were a
    // read to take the mutex, none would finish. A call that does take it (pe_light_frame) is stuck meanwhile.
    let (held, release, through, gave_up) = (AtomicBool::new(false), AtomicBool::new(false), AtomicBool::new(false), AtomicBool::new(false));
    let hp = h as usize;
    std::thread::scope(|s| {
        s.spawn(|| unsafe {
            with_light_lock(hp as *const PEEngine, || {
                held.store(true, Ordering::SeqCst);
                let t = Instant::now();
                while !release.load(Ordering::SeqCst) || t.elapsed() < Duration::from_millis(50) {
                    if t.elapsed() > Duration::from_secs(10) {
                        // let a waiting reader go, so the test fails instead of hanging
                        return gave_up.store(true, Ordering::SeqCst);
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                assert!(!through.load(Ordering::SeqCst), "pe_light_frame got through: this is not the lock it takes");
            })
        });
        while !held.load(Ordering::SeqCst) {
            std::thread::yield_now();
        }
        s.spawn(|| {
            let mut f = PELightFrame::default();
            unsafe { pe_light_frame(hp as *const PEEngine, &mut f) };
            through.store(true, Ordering::SeqCst);
        });
        for i in 0..10_000 {
            assert!(read(r, |s| s.frame.enabled));
            assert!(!gave_up.load(Ordering::SeqCst), "the lighting mutex was let go after {i} reads: an in-place read waits for it");
        }
        release.store(true, Ordering::SeqCst);
    });
    // And what a read costs while two threads hammer the locking path. Judged at p99.9, not at the worst: on a busy Mac
    // the scheduler takes the reading thread off its core now and then (wall time 9-46 ms, next to no CPU time).
    let stop = AtomicBool::new(false);
    let (mut wall, mut worst, mut again, mut last) = (vec![], (0u64, 0u64), 0, 0);
    std::thread::scope(|s| {
        for _ in 0..2 {
            s.spawn(|| {
                let mut f = PELightFrame::default();
                let mut buf = vec![PELightFixture::default(); 512];
                while !stop.load(Ordering::Relaxed) {
                    unsafe { pe_light_frame(hp as *const PEEngine, &mut f) };
                    unsafe { pe_light_fixtures(hp as *const PEEngine, buf.as_mut_ptr(), buf.len()) };
                }
            });
        }
        let end = Instant::now() + Duration::from_millis(500);
        while Instant::now() < end {
            let (c, t) = (cpu_ns(), Instant::now());
            let ((frames, i0), n) = read_n(r, |s| (s.frame.frames, s.fixtures[0].intensity));
            let ns = t.elapsed().as_nanos() as u64;
            if ns > worst.0 {
                worst = (ns, cpu_ns() - c);
            }
            wall.push(ns);
            again = again.max(n);
            if frames < last || !i0.is_finite() {
                break;
            }
            last = frames;
        }
        stop.store(true, Ordering::Relaxed);
    });
    assert!(read(r, |s| s.frame.frames) >= last, "frames went backwards");
    wall.sort_unstable();
    let p999 = wall[wall.len() * 999 / 1000];
    println!("[zerocopy] light region: {} in-place reads, p99.9 {:.2} us, worst {:.1} us (CPU time in it {:.1} us), at most {again} started over", wall.len(), p999 as f64 / 1e3, worst.0 as f64 / 1e3, worst.1 as f64 / 1e3);
    assert!(p999 < 20_000, "in-place light reads: p99.9 {p999} ns");
    // the render thread publishes about 44 times a second: a read can meet one, not one after another
    assert!(again <= 3, "a read started over {again} times");
    assert_eq!(unsafe { pe_light_disable(h) }, PE_OK);
    assert!(!read(r, |s| s.frame.enabled), "region still says on after disable");
    unsafe { pe_destroy(h) };
}

#[test]
fn layout_matches_the_header() {
    use std::mem::{offset_of, size_of};
    assert_eq!(size_of::<PELightFrame>(), 208);
    assert_eq!(offset_of!(PELightShared, fixture_count), 208);
    assert_eq!(offset_of!(PELightShared, output), 216);
    assert_eq!(offset_of!(PELightShared, output_error), 280);
    assert_eq!(offset_of!(PELightShared, fixtures), 472);
    assert_eq!(size_of::<PELightShared>(), 472 + 512 * 24);
    let r = LightRegion::new(Default::default());
    assert_eq!(r.data_ptr() as usize - &r as *const _ as usize, 8);
}
