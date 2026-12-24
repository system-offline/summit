//! [memory] The engine's own buffers (effects' delay lines) after an hour without use. Everything `Core::new` allocates
//! is put in a file mapping, whose unwired pages can be thrown out on demand (see tests/resident.rs).
#![cfg(target_vendor = "apple")]
mod common;
use std::alloc::{GlobalAlloc, Layout, System};
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::time::Instant;

use common::*;
use perform_engine::fx::{ColourKind, FxKind, MASTER};
use perform_engine::Command;

const LEN: usize = 128 << 20;
static BASE: AtomicUsize = AtomicUsize::new(0);
static USED: AtomicUsize = AtomicUsize::new(0);
static ON: AtomicBool = AtomicBool::new(false);

/// While `ON`, memory comes from the mapping (and is never given back).
struct Mapped;
unsafe impl GlobalAlloc for Mapped {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if !ON.load(SeqCst) {
            return unsafe { System.alloc(l) };
        }
        let at = USED.fetch_update(SeqCst, SeqCst, |u| Some(u.next_multiple_of(l.align()) + l.size())).unwrap().next_multiple_of(l.align());
        assert!(at + l.size() <= LEN);
        (BASE.load(SeqCst) + at) as *mut u8
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        let b = BASE.load(SeqCst);
        if b == 0 || !(b..b + LEN).contains(&(p as usize)) {
            unsafe { System.dealloc(p, l) }
        }
    }
}
#[global_allocator]
static A: Mapped = Mapped;

fn major_faults() -> i64 {
    let mut r: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut r) };
    r.ru_majflt as i64
}

#[test]
fn an_effect_unused_for_an_hour_does_not_wait_for_its_memory() {
    let path = std::env::temp_dir().join(format!("summit-resident-engine-{}", std::process::id()));
    let f = std::fs::File::options().read(true).write(true).create(true).truncate(true).open(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    f.set_len(LEN as u64).unwrap();
    let p = unsafe { libc::mmap(std::ptr::null_mut(), LEN, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, f.as_raw_fd(), 0) };
    assert_ne!(p, libc::MAP_FAILED);
    BASE.store(p as usize, SeqCst);
    ON.store(true, SeqCst);
    let (mut core, mut h) = core();
    ON.store(false, SeqCst);
    unity_mixer(&mut h);
    let mut out = [0f32; 128];
    let mut run = |core: &mut perform_engine::core::Core, what: &str, n: usize| {
        let (f, mut worst) = (major_faults(), 0f64);
        for _ in 0..n {
            let t = Instant::now();
            core.render(&mut out);
            worst = worst.max(t.elapsed().as_secs_f64() * 1e6);
        }
        let f = major_faults() - f;
        println!("[memory] {what}: {f} pages from disk, slowest callback {worst:.0} µs");
        f
    };
    load(&mut h, 0, sine(220.0, 60.0, 0.3), Some(126.0));
    h.command(Command::Play { deck: 0 }).unwrap();
    run(&mut core, "playing", 2000);
    println!("[memory] the engine's own buffers: {} KB", USED.load(SeqCst) / 1024);
    assert_eq!(unsafe { libc::msync(p, LEN, libc::MS_SYNC | libc::MS_INVALIDATE) }, 0);
    run(&mut core, "what plays all the time, once", 200);
    h.command(Command::ColourSelect { kind: ColourKind::Space }).unwrap();
    h.command(Command::Colour { deck: 0, value: 0.7 }).unwrap();
    for (unit, kind) in [(0, FxKind::Reverb), (1, FxKind::Echo), (2, FxKind::Roll)] {
        h.command(Command::FxSelect { unit, kind }).unwrap();
        h.command(Command::FxChannel { unit, channel: MASTER }).unwrap();
        h.command(Command::FxOn { unit, on: true }).unwrap();
    }
    let fx = run(&mut core, "effects switched on", 6000);
    load(&mut h, 1, sine(330.0, 60.0, 0.3), Some(126.0));
    for c in [Command::Keylock { deck: 1, on: true }, Command::Pitch { deck: 1, value: 0.03 }, Command::Play { deck: 1 }] {
        h.command(c).unwrap();
    }
    run(&mut core, "a deck not used before", 2000);
    // The delay lines (20 MB, 471 pages before they were wired). A few small buffers are still ordinary memory.
    assert!(fx <= 40, "the audio thread waited for {fx} pages of the effects' memory");
}
