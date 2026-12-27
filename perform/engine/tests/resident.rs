//! [memory] The decks' audio stays in RAM (src/resident.rs). The tracks live in a file mapping, so the test can throw
//! their pages out of memory on demand (`msync(MS_INVALIDATE)`; wired pages stay): what an hour on a loaded deck or a
//! Mac short of memory does to them, without putting the Mac under pressure.
#![cfg(target_vendor = "apple")]
mod common;
use std::os::fd::AsRawFd;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use perform_engine::command::{Command, HotcueAction};
use perform_engine::core::{Core, CoreHandle, Msg};
use perform_engine::resident::{DeckAudio, Keeper};
use perform_engine::stems::{StemAction, StemSet};
use perform_engine::{Engine, OutputConfig, Track};

const DECKS: usize = 6;
const SECS: usize = 360;
const N: usize = SECS * SR as usize;
/// One deck: the mix (f32 stereo) and three stems (i16 stereo).
const DECK_BYTES: usize = N * 8 + 3 * N * 4;

struct Map {
    p: *mut u8,
    len: usize,
}
impl Map {
    fn new(len: usize) -> Map {
        let path = std::env::temp_dir().join(format!("summit-resident-{}-{len}", std::process::id()));
        let f = std::fs::File::options().read(true).write(true).create(true).truncate(true).open(&path).unwrap();
        std::fs::remove_file(&path).unwrap(); // gone when the test ends, however it ends
        f.set_len(len as u64).unwrap();
        let p = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, f.as_raw_fd(), 0) };
        assert_ne!(p, libc::MAP_FAILED);
        Map { p: p as *mut u8, len }
    }
    /// The memory as a Vec. Its owner must never be dropped (see `leak`).
    fn vec<T>(&self, at: usize, n: usize) -> Vec<T> {
        assert!(at + n * size_of::<T>() <= self.len);
        unsafe { Vec::from_raw_parts(self.p.add(at) as *mut T, n, n) }
    }
    /// Throw out every page that isn't wired.
    fn evict(&self) {
        assert_eq!(unsafe { libc::msync(self.p as *mut _, self.len, libc::MS_SYNC | libc::MS_INVALIDATE) }, 0);
    }
}

fn leak<T>(a: &Arc<T>) {
    std::mem::forget(a.clone());
}

fn decks(map: &Map) -> Vec<(Arc<Track>, Arc<StemSet>)> {
    let cycle: Vec<f32> = (0..2 * 48_000).map(|i| (i as f32 * 0.01).sin() * 0.2).collect();
    (0..DECKS)
        .map(|d| {
            let at = d * DECK_BYTES;
            let mut samples: Vec<f32> = map.vec(at, 2 * N);
            samples.chunks_mut(cycle.len()).for_each(|c| c.copy_from_slice(&cycle));
            let stem = |k: usize| {
                let mut v: Vec<i16> = map.vec(at + N * 8 + k * N * 4, 2 * N);
                v.iter_mut().enumerate().for_each(|(i, x)| *x = ((i * 37) % 4000) as i16);
                v
            };
            let t = Arc::new(Track {
                samples,
                frames: N,
                sample_rate: SR,
                bpm: Some(126.0),
                beat_offset: 0.0,
                waveform: Vec::new(),
                grid: Some(perform_engine::grid::Grid::constant(126.0, 0.0, 1, 4, SR)),
                source_rate: SR,
                gain_db: 0.0, gain_over_db: 0.0,
                peak: 1.0,
                damaged: 0.0,
                first_audio_frame: 0,
            });
            let s = Arc::new(StemSet { data: [stem(0), stem(1), stem(2)], frames: N, sample_rate: SR, unit: 1.0 / 32768.0, label: "t".into() });
            leak(&t);
            leak(&s);
            (t, s)
        })
        .collect()
}

fn major_faults() -> i64 {
    let mut r: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut r) };
    r.ru_majflt as i64
}

/// (pages read back from disk, slowest 64-frame callback in µs) over `n` callbacks.
fn run(core: &mut Core, n: usize) -> (i64, f64) {
    let mut out = [0f32; 128];
    let (f, mut worst) = (major_faults(), 0f64);
    for _ in 0..n {
        let t = Instant::now();
        core.render(&mut out);
        worst = worst.max(t.elapsed().as_secs_f64() * 1e6);
    }
    (major_faults() - f, worst)
}

fn set(map: &Map, keep: bool) -> (i64, f64) {
    let d = decks(map);
    let (mut core, mut h): (Core, CoreHandle) = core();
    unity_mixer(&mut h);
    for (i, (t, s)) in d.iter().enumerate() {
        let (deck, gen) = (i as u8, i as u64 + 1);
        h.send(Msg::Load { deck, track: t.clone(), gen }).unwrap();
        render(&mut core, 256);
        h.send(Msg::Stems { deck, gen, set: s.clone() }).unwrap();
        h.command(Command::Stem { deck, stem: 0, action: StemAction::Off, level: None }).unwrap();
        h.command(Command::Hotcue { deck, index: 0, action: HotcueAction::Set, seconds: Some(200.0) }).unwrap();
        render(&mut core, 256);
    }
    let mut keeper = Keeper::with_budget(3 << 30);
    let mut look = |h: &mut CoreHandle, whole: bool| {
        let snap = h.snapshot();
        let v: Vec<_> = d.iter().enumerate().map(|(i, (t, s))| DeckAudio::new(t.clone(), Some(s.clone()), &snap.decks[i])).collect();
        while keep && keeper.tick(&v, whole) {}
        keeper.wired()
    };
    let (mut faults, mut worst) = (0, 0f64);
    let mut add = |what: &str, r: (i64, f64)| {
        println!("[memory] kept in RAM: {keep:5}, {what}: {} pages from disk, slowest callback {:.0} µs", r.0, r.1);
        faults += r.0;
        worst = worst.max(r.1);
    };
    // Loaded and left: only what the next moves can reach is wired.
    let w = look(&mut h, false);
    assert!(!keep || (w.bytes > 100 << 20 && w.bytes < 1000 << 20 && !w.refused), "{w:?}");
    map.evict();
    (0..DECKS as u8).for_each(|deck| h.command(Command::Play { deck }).unwrap());
    add("play after a long pause", run(&mut core, 1500));
    look(&mut h, false);
    map.evict();
    for deck in 0..DECKS as u8 {
        h.command(Command::Hotcue { deck, index: 0, action: HotcueAction::Trigger, seconds: None }).unwrap();
    }
    add("hot cue 200 s on", run(&mut core, 1500));
    // Playing: whole tracks, so a click anywhere in the waveform too.
    let w = look(&mut h, true);
    assert!(!keep || w.bytes == DECKS * DECK_BYTES, "{w:?}");
    map.evict();
    (0..DECKS as u8).for_each(|deck| h.command(Command::Seek { deck, seconds: 300.0 }).unwrap());
    add("a jump anywhere", run(&mut core, 1500));
    (faults, worst)
}

#[test]
fn six_decks_of_audio_paged_out_never_stall_the_callback() {
    let map = Map::new(DECKS * DECK_BYTES);
    let (faults, worst) = set(&map, false);
    assert!(faults > 100, "the test must reproduce the stall: {faults} pages, {worst:.0} µs");
    let (faults, _) = set(&map, true);
    assert_eq!(faults, 0, "the audio thread waited for the disk");
}

#[test]
fn a_small_budget_is_shared_and_a_dropped_track_is_let_go() {
    let n = 120 * SR as usize;
    let mk = || Arc::new(Track::from_samples(vec![0.1; 2 * n], SR, None));
    let (a, b) = (mk(), mk());
    let snap = perform_engine::state::DeckSnap { position: 60.0, ..Default::default() };
    let views = |v: &[&Arc<Track>]| v.iter().map(|t| DeckAudio::new((*t).clone(), None, &snap)).collect::<Vec<_>>();
    let mut k = Keeper::with_budget(20 << 20);
    while k.tick(&views(&[&a, &b]), true) {}
    assert!(k.wired().bytes <= 20 << 20 && k.wired().bytes >= 18 << 20, "{:?}", k.wired());
    drop(k);
    let mut k = Keeper::with_budget(1 << 30);
    while k.tick(&views(&[&a, &b]), true) {}
    assert_eq!(k.wired().bytes, 2 * 8 * n);
    let gone = Arc::downgrade(&b);
    drop(b);
    k.tick(&views(&[&a]), true);
    assert_eq!(k.wired().bytes, 8 * n);
    assert!(gone.upgrade().is_none(), "the keeper must not keep an ejected track alive");
}

#[test]
fn the_engine_wires_what_is_loaded_and_frees_what_is_ejected() {
    let e = Engine::new(OutputConfig::null(SR)).unwrap();
    let n = 100 * SR as usize;
    let until = |what: &str, ok: &dyn Fn() -> bool| {
        let t = Instant::now();
        while !ok() {
            assert!(t.elapsed() < Duration::from_secs(5), "timed out: {what}, {:?}", e.wired());
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    e.load_track(0, Track::from_samples(vec![0.1; 2 * n], SR, None), "a").unwrap();
    until("track wired", &|| e.wired().bytes == 8 * n);
    let stem = vec![0.1f32; 2 * n];
    let set = Arc::new(StemSet::from_f32([&stem, &stem, &stem], SR, "s"));
    let (_, _, gen) = e.deck_load_info(0);
    e.attach_stems(0, gen, set.clone()).unwrap();
    let gone = Arc::downgrade(&set);
    drop(set);
    until("stems wired", &|| e.wired().bytes == 20 * n);
    e.command(Command::Eject { deck: 0 }).unwrap();
    until("let go", &|| e.wired().bytes == 0 && gone.upgrade().is_none());
}

/// Wiring 2 GB over and over while the decks play, on a real-time thread at a sound card's pace: what it does to the
/// callback (measurement; run on its own).
#[test]
#[ignore = "timing, 2 GB: --ignored --nocapture --test-threads=1"]
fn wiring_beside_the_callback() {
    use std::sync::atomic::{AtomicBool, Ordering};
    extern "C" {
        fn mach_absolute_time() -> u64;
        fn mach_wait_until(t: u64) -> i32;
        fn pthread_mach_thread_np(t: libc::pthread_t) -> u32;
        fn thread_policy_set(thread: u32, flavor: u32, info: *const [u32; 4], count: u32) -> i32;
    }
    let one = 1.0 / perform_engine::state::host_seconds(1); // ticks a second
    let period = (one * 64.0 / SR as f64) as u64;
    let d: Vec<_> = (0..DECKS)
        .map(|i| {
            let mix = sine(110.0 + 20.0 * i as f64, SECS as f64, 0.2);
            let set = Arc::new(StemSet::from_f32([&mix, &mix, &mix], SR, "t"));
            (Arc::new(Track::from_samples(mix, SR, Some(126.0))), set)
        })
        .collect();
    let (mut core, mut h) = core();
    for (i, (t, _)) in d.iter().enumerate() {
        h.send(Msg::Load { deck: i as u8, track: t.clone(), gen: i as u64 + 1 }).unwrap();
        render(&mut core, 256);
        h.command(Command::Play { deck: i as u8 }).unwrap();
    }
    let mut dist = |what: &str| {
        std::thread::scope(|sc| {
            sc.spawn(|| {
                let c = [period as u32, period as u32 / 2, period as u32, 1];
                assert_eq!(unsafe { thread_policy_set(pthread_mach_thread_np(libc::pthread_self()), 2, &c, 4) }, 0);
                let mut out = [0f32; 128];
                let mut next = unsafe { mach_absolute_time() } + period;
                let mut v: Vec<f64> = (0..5000)
                    .map(|_| {
                        unsafe { mach_wait_until(next) };
                        core.render(&mut out);
                        // From the moment the buffer was due: waking up late counts too.
                        let us = (unsafe { mach_absolute_time() } - next) as f64 / one * 1e6;
                        next = (next + period).max(unsafe { mach_absolute_time() });
                        us
                    })
                    .collect();
                v.sort_by(f64::total_cmp);
                println!("[memory] {what}: median {:.0} p99.9 {:.0} max {:.0} µs of 1333", v[2500], v[4995], v[4999]);
            });
        });
    };
    for _ in 0..3 {
        dist("no wiring");
        let stop = AtomicBool::new(false);
        std::thread::scope(|sc| {
            sc.spawn(|| {
                let snap = perform_engine::state::DeckSnap::default();
                let v: Vec<_> = d.iter().map(|(t, s)| DeckAudio::new(t.clone(), Some(s.clone()), &snap)).collect();
                while !stop.load(Ordering::SeqCst) {
                    let mut k = Keeper::with_budget(3 << 30);
                    while k.tick(&v, true) && !stop.load(Ordering::SeqCst) {}
                }
            });
            dist("wiring non-stop");
            stop.store(true, Ordering::SeqCst);
        });
    }
}
