//! [zerocopy] The lighting region (`pe_light_shared`): the render thread's publish hook is allocation-free, the region
//! follows the running system, readers use only the seqlock (never the lighting mutex), and it reads "off" after disable.
//! `cargo test --profile fasttest -p perform_ffi --features lighting --test light_shared -- --nocapture`
#![cfg(feature = "lighting")]
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::ffi::CString;
use std::sync::atomic::{fence, AtomicU64, Ordering};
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

/// Read one field set in place (the header's pe_seq_begin / pe_seq_valid protocol).
fn read<T>(r: *const LightRegion, f: impl Fn(&PELightShared) -> T) -> T {
    let seq = unsafe { &*(r as *const AtomicU64) };
    let data = unsafe { (*r).data_ptr() };
    loop {
        let v = seq.load(Ordering::Acquire);
        if v & 1 == 1 {
            std::hint::spin_loop();
            continue;
        }
        let x = f(unsafe { &*data });
        fence(Ordering::Acquire);
        if seq.load(Ordering::Relaxed) == v {
            return x;
        }
    }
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
    // readers never wait on the lighting mutex: hammer the locking path from other threads meanwhile
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let hp = h as usize;
    let hammers: Vec<_> = (0..2)
        .map(|_| {
            let stop = stop.clone();
            std::thread::spawn(move || {
                let mut f = PELightFrame::default();
                let mut buf = vec![PELightFixture::default(); 512];
                while !stop.load(Ordering::Relaxed) {
                    unsafe { pe_light_frame(hp as *const PEEngine, &mut f) };
                    unsafe { pe_light_fixtures(hp as *const PEEngine, buf.as_mut_ptr(), buf.len()) };
                }
            })
        })
        .collect();
    let (mut worst, mut n) = (0f64, 0u64);
    let mut last = 0;
    let end = Instant::now() + Duration::from_millis(500);
    while Instant::now() < end {
        let t = Instant::now();
        let (frames, i0) = read(r, |s| (s.frame.frames, s.fixtures[0].intensity));
        worst = worst.max(t.elapsed().as_secs_f64());
        assert!(frames >= last && i0.is_finite());
        last = frames;
        n += 1;
    }
    stop.store(true, Ordering::Relaxed);
    for t in hammers {
        t.join().unwrap();
    }
    println!("[zerocopy] light region: {n} in-place reads while 2 threads hammer the locked path, worst {:.1} µs", worst * 1e6);
    assert!(worst < 2e-3, "an in-place light read took {:.2} ms", worst * 1e3);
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
