//! [zerocopy] The shared frame region (`pe_shared`): layout pinned to the C header, the audio
//! thread keeps it current, in-place reads with the header's seqlock protocol never see a torn
//! value, and an in-place read costs far less than a frame.
//! `cargo test --profile fasttest -p perform_ffi --test shared_region -- --nocapture`
use std::mem::{offset_of, size_of};
use std::sync::atomic::{fence, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use perform_engine::seqlock::SeqLock;
use perform_ffi::shared::*;
use perform_ffi::*;

/// The header's `pe_seq_begin` / `pe_seq_valid`, in Rust (same orderings).
fn seq_begin(p: *const u64) -> u64 {
    unsafe { &*(p as *const AtomicU64) }.load(Ordering::Acquire)
}
fn seq_valid(p: *const u64, v: u64) -> bool {
    fence(Ordering::Acquire);
    unsafe { &*(p as *const AtomicU64) }.load(Ordering::Relaxed) == v
}

#[test]
fn layout_matches_the_header() {
    // perform_engine.h: PEFxUnit 48, PEFxFrame 224, PEShared = seq + PESharedData at offset 8.
    assert_eq!(size_of::<PEFxUnit>(), 48);
    assert_eq!(size_of::<PEFxFrame>(), 224);
    assert_eq!(offset_of!(PEFxFrame, colour_value), 160);
    assert_eq!(size_of::<PEFrame>(), 2264);
    assert_eq!(size_of::<PESharedData>(), 2264 + 224 + 8);
    assert_eq!(offset_of!(PESharedData, ctl_gen), 2264 + 224);
    assert_eq!(size_of::<Region>(), 8 + 2 * (2264 + 224 + 8));
    let r = Region::new(PESharedData::default());
    let at = |v| r.slot_ptr(v) as usize - &r as *const _ as usize;
    assert_eq!((at(0), at(1), at(2)), (8, 8 + 2264 + 224 + 8, 8), "seq first, then the two slots");
}

#[test]
fn region_follows_the_engine() {
    let cfg = PEConfig { output: 1, sample_rate: 48000, buffer_frames: 256, midi_autoconnect: false };
    let h = unsafe { pe_create(&cfg) };
    assert!(!h.is_null());
    let s = unsafe { pe_shared(h) };
    assert!(!s.is_null());
    let seqp = s as *const u64;
    let slot = |v| unsafe { (*s).slot_ptr(v) };
    let read_seq = || {
        let v = seq_begin(seqp);
        let data = slot(v);
        let x = unsafe { std::ptr::read_volatile(&(*data).frame.seq) };
        seq_valid(seqp, v).then_some(x)
    };
    // the null output renders every ~2 ms: the region's audio seq moves without any call
    let first = (0..100).find_map(|_| read_seq()).unwrap();
    std::thread::sleep(Duration::from_millis(60));
    let later = (0..100).find_map(|_| read_seq()).unwrap();
    assert!(later > first, "region not published: {first} -> {later}");

    // a command shows up in the region (no pe_frame call)
    let c = PECommand { kind: kind::VOLUME, deck: 1, value: 0.25, ..Default::default() };
    assert_eq!(unsafe { pe_command(h, &c) }, PE_OK);
    let t0 = Instant::now();
    loop {
        let v = seq_begin(seqp);
        let data = slot(v);
        let (vol, xf) = unsafe { (std::ptr::read_volatile(&(*data).frame.decks[1].volume), std::ptr::read_volatile(&(*data).frame.crossfader)) };
        if seq_valid(seqp, v) && vol == 0.25 && xf == { let mut f = PEFrame::default(); unsafe { pe_frame(h, &mut f) }; f.crossfader } {
            break;
        }
        if t0.elapsed() > Duration::from_secs(2) { let mut f = PEFrame::default(); unsafe { pe_frame(h, &mut f) }; panic!("command never reached the region: region {vol} {xf}, pe_frame {} {}", f.decks[1].volume, f.crossfader); }
        std::thread::sleep(Duration::from_millis(1));
    }
    // FX names resolve
    let fx = unsafe { (*s).read() }.fx;
    let n = pe_fx_kind_name(fx.units[0].kind as u32);
    assert!(!n.is_null());
    assert!(!pe_fx_colour_name(fx.colour_kind as u32).is_null());
    assert!(pe_fx_kind_name(999).is_null());

    // per-frame UI read cost: what a frame draws for 8 decks (position, playing, rate) + master levels
    let n = 200_000;
    let t = Instant::now();
    let mut acc = 0.0;
    for _ in 0..n {
        loop {
            let v = seq_begin(seqp);
            let data = slot(v);
            let mut a = 0.0;
            unsafe {
                for d in 0..PE_DECKS {
                    let dk = &(*data).frame.decks[d];
                    a += std::ptr::read_volatile(&dk.position) * std::ptr::read_volatile(&dk.rate);
                    a += std::ptr::read_volatile(&dk.playing) as u8 as f64;
                }
                a += std::ptr::read_volatile(&(*data).frame.master_level[0]) as f64;
            }
            if seq_valid(seqp, v) {
                acc += a;
                break;
            }
        }
    }
    let read_ns = t.elapsed().as_secs_f64() * 1e9 / n as f64;
    std::hint::black_box(acc);
    // the old path: pe_frame (call + resolve + 2 KB copy)
    let mut f = PEFrame::default();
    let t = Instant::now();
    for _ in 0..n {
        unsafe { pe_frame(h, &mut f) };
        std::hint::black_box(&f);
    }
    let call_ns = t.elapsed().as_secs_f64() * 1e9 / n as f64;
    println!("[zerocopy] in-place read of 8 decks' playheads: {read_ns:.0} ns; pe_frame call + copy: {call_ns:.0} ns");
    assert!(read_ns < 5_000.0, "per-frame UI read {read_ns:.0} ns (budget 5 µs)");
    unsafe { pe_destroy(h) };
}

/// A writer hammering the region (like the audio thread at 32-frame buffers) and readers using
/// the header's protocol in place: no reader ever accepts a mix of two publishes.
#[test]
fn in_place_reads_never_torn() {
    let r = std::sync::Arc::new(Region::new(PESharedData::default()));
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let w = {
        let (r, stop) = (r.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut i = 1u64;
            while !stop.load(Ordering::Relaxed) {
                let mut d = PESharedData::default();
                d.frame.seq = i;
                for k in 0..PE_DECKS {
                    d.frame.decks[k].position = i as f64;
                    d.frame.decks[k].load_gen = i;
                }
                d.frame.host_time = i as f64;
                d.fx.colour_value = [i as f64; PE_DECKS];
                r.write(d);
                i += 1;
            }
            i
        })
    };
    let readers: Vec<_> = (0..3)
        .map(|_| {
            let r = r.clone();
            std::thread::spawn(move || {
                let seqp = &*r as *const Region as *const u64;
                let (mut ok, mut retries, mut last) = (0u64, 0u64, 0u64);
                let t0 = Instant::now();
                while t0.elapsed() < Duration::from_millis(1500) {
                    let v = seq_begin(seqp);
                    let data = r.slot_ptr(v);
                    let (a, b, c, e) = unsafe {
                        (
                            std::ptr::read_volatile(&(*data).frame.seq),
                            std::ptr::read_volatile(&(*data).frame.decks[7].load_gen),
                            std::ptr::read_volatile(&(*data).frame.decks[0].position),
                            std::ptr::read_volatile(&(*data).fx.colour_value[7]),
                        )
                    };
                    if !seq_valid(seqp, v) {
                        retries += 1;
                        continue;
                    }
                    assert!(a == b && c == a as f64 && e == a as f64, "torn read: seq {a} gen {b} pos {c} fx {e}");
                    assert!(a >= last, "went back in time");
                    last = a;
                    ok += 1;
                }
                (ok, retries)
            })
        })
        .collect();
    let mut total = (0, 0);
    for t in readers {
        let (o, rt) = t.join().unwrap();
        total.0 += o;
        total.1 += rt;
    }
    stop.store(true, Ordering::Relaxed);
    let writes = w.join().unwrap();
    println!("[zerocopy] torn-read stress: {writes} writes, {} clean reads, {} retries", total.0, total.1);
    assert!(writes > 1000 && total.0 > 1000);
    let _ = SeqLock::<u8>::new(0); // the region is the engine's SeqLock (repr(C))
}

/// The audio thread is stopped in the middle of publishing: in-place readers go on with the frame before it.
#[test]
fn in_place_reads_go_on_while_the_writer_is_stopped() {
    let (mut old, mut new) = (PESharedData::default(), PESharedData::default());
    (old.frame.seq, old.ctl_gen, new.frame.seq, new.ctl_gen) = (1, 1, 2, 2);
    let r = Region::new(old);
    let seqp = &r as *const Region as *const u64;
    let one = || {
        let v = seq_begin(seqp);
        let d = r.slot_ptr(v);
        let x = unsafe { (std::ptr::read_volatile(&(*d).frame.seq), std::ptr::read_volatile(&(*d).ctl_gen)) };
        seq_valid(seqp, v).then_some(x)
    };
    r.write_stopped(new, || assert!((0..10_000).all(|_| one() == Some((1, 1)))));
    assert_eq!(one(), Some((2, 2)));
}

/// [akdecks] The Controllers change counter moves after an edit through the controller API, read from the region
/// with no call into the engine.
#[test]
fn controller_gen_moves_on_an_edit() {
    let cfg = PEConfig { output: 1, sample_rate: 48000, buffer_frames: 256, midi_autoconnect: false };
    let h = unsafe { pe_create(&cfg) };
    assert!(!h.is_null());
    let s = unsafe { pe_shared(h) };
    let seqp = s as *const u64;
    let slot = |v| unsafe { (*s).slot_ptr(v) };
    let read = || loop {
        let v = seq_begin(seqp);
        let data = slot(v);
        let x = unsafe { std::ptr::read_volatile(&(*data).ctl_gen) };
        if seq_valid(seqp, v) {
            return x;
        }
    };
    std::thread::sleep(Duration::from_millis(30));
    let a = read();
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(read(), a, "nothing changed: the counter stands still");
    let m = std::ffi::CString::new("learn.cancel").unwrap();
    let p = std::ffi::CString::new("{}").unwrap();
    let r = unsafe { perform_ffi::controllers::pe_controller_call(h, m.as_ptr(), p.as_ptr()) };
    assert!(!r.is_null());
    unsafe { pe_string_free(r) };
    let end = Instant::now() + Duration::from_secs(1);
    while read() == a && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(read() > a, "ctl_gen did not move after an edit");
    unsafe { pe_destroy(h) };
}
