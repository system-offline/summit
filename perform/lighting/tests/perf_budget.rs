//! [perf] Lighting render budgets (perf program, perflight): the live render thread at 44 and 120 fps
//! with 2, 4 and 8 decks followed (`render::DECKS` = 8),
//! a theme active, a theme crossfade running, a live Scheme override and pixel bars.
//! - µs per frame (p50 / p99 / max) stay far under one 120 Hz frame;
//! - after warm-up the render thread never allocates (a counting allocator watches it, including
//!   the publish step and the status copy the UI reads);
//! - the DMX frame interval holds 44 Hz under CPU load (p99 jitter);
//! - generating a track's show (High + Low + every theme of a colour set) stays in budget.
//!
//! Run: cargo test --profile fasttest -p perform_lighting --test perf_budget -- --nocapture --test-threads=1
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use perform_lighting::analysis::{analyse_pcm_v3 as analyse_pcm, Analysis};
use perform_lighting::colorsets::{self, live::Active, store};
use perform_lighting::energy::EnergyLevel;
use perform_lighting::generate::{generate_with, GenParams};
use perform_lighting::live::{LiveCmd, Override, OverrideKind};
use perform_lighting::output::DmxOutput;
use perform_lighting::pixels::venue::pixel_bars_venue;
use perform_lighting::render::{DeckShow, DECKS};
use perform_lighting::soundswitch::venues;
use perform_lighting::{DeckInput, DeckSource, LightingSystem, MixInput, Renderer, Settings, Show, Venue};

struct Counting;
/// The allocation count is process-wide and the budgets are timing: tests in this file take turns.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static S: std::sync::Mutex<()> = std::sync::Mutex::new(());
    S.lock().unwrap_or_else(|e| e.into_inner())
}
thread_local! {
    static WATCH: Cell<bool> = const { Cell::new(false) };
}
static ALLOCS: AtomicU64 = AtomicU64::new(0);
static TRACED: AtomicBool = AtomicBool::new(false);
static TRACE_ON: AtomicBool = AtomicBool::new(false);
/// PERF_ALLOC_TRACE=1: print where the first few watched allocations come from.
fn trace() {
    if TRACE_ON.load(Ordering::Relaxed) && !TRACED.load(Ordering::Relaxed) {
        let was = WATCH.with(|w| w.replace(false));
        static N: AtomicU64 = AtomicU64::new(0);
        if N.fetch_add(1, Ordering::Relaxed) >= 40 {
            TRACED.store(true, Ordering::Relaxed);
        }
        eprintln!("---- alloc ----\n{}", std::backtrace::Backtrace::force_capture());
        WATCH.with(|w| w.set(was));
    }
}
fn watched() -> bool {
    WATCH.try_with(|w| w.get()).unwrap_or(false)
}
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if watched() {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
            trace();
        }
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        if watched() {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
            trace();
        }
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        if watched() {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
            trace();
        }
        unsafe { System.realloc(p, l, n) }
    }
}
#[global_allocator]
static A: Counting = Counting;

fn scratch() {
    static D: OnceLock<()> = OnceLock::new();
    D.get_or_init(|| {
        let d = std::env::temp_dir().join(format!("summit-perf-light-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::env::set_var("SUMMIT_LIGHTING_DIR", &d);
    });
}

fn story() -> &'static Analysis {
    static S: OnceLock<Analysis> = OnceLock::new();
    scratch();
    S.get_or_init(|| {
        let sr = 22050;
        let (pcm, bpm, off, _) = summit_analysis::dramaturgy::synth_story_track(sr);
        analyse_pcm(&pcm, sr, bpm, off)
    })
}

fn rig() -> Venue {
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/SoundSwitchVenues.bin")).unwrap();
    pixel_bars_venue(&venues::import(&b, "MAIN", "test").unwrap()).unwrap()
}

fn shows() -> &'static Vec<Show> {
    static S: OnceLock<Vec<Show>> = OnceLock::new();
    S.get_or_init(|| {
        [1u64, 2, 3, 4]
            .iter()
            .enumerate()
            .map(|(i, &seed)| {
                let mut a = story().clone();
                a.track_id = format!("perf-{i}");
                generate_with(&a, &GenParams { seed, ..GenParams::preset("club") })
            })
            .collect()
    })
}

fn deck(pos: f64, bpm: f64, gen: u64) -> DeckInput {
    DeckInput { loaded: true, load_gen: gen, playing: true, position: pos, rate: 1.0, volume: 1.0, bpm, beat_offset: 0.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() }
}

fn pct(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() as f64 - 1.0) * p).round() as usize]
}

struct Frames {
    p50: f64,
    p99: f64,
    max: f64,
    allocs: u64,
}

/// `n` decks playing their shows, a theme, a live Scheme override; renders `frames` at `fps`
/// (simulated clock) and switches theme half way (crossfade in the measured window).
fn bench(n: usize, fps: f64, frames: usize) -> Frames {
    TRACE_ON.store(std::env::var_os("PERF_ALLOC_TRACE").is_some(), Ordering::Relaxed);
    let venue = rig();
    let set = colorsets::example();
    let mut r = Renderer::new(venue.clone());
    r.energy.inline = true;
    r.theme.inline = true;
    r.theme.target = Some(Arc::new(Active::new(set.clone(), set.themes[0].clone())));
    for i in 0..n {
        let s = &shows()[i % shows().len()];
        r.decks[i] = Some(DeckShow { show: Arc::new(r.prepare(s.clone())), gen: Some(1) });
    }
    let bpm = shows()[0].meta.bpm;
    let mut ov = Override::new("perf-scheme", OverrideKind::Scheme { scheme: "congo".into(), params: None, realised: vec![] });
    ov.latched = true;
    r.command(LiveCmd::Press(ov), 0.0);
    let s = Settings::default();
    let dt = 1.0 / fps;
    let t0 = 60.0;
    let input = |k: usize| MixInput {
        decks: std::array::from_fn(|i| if i < n { deck(t0 + i as f64 * 7.0 + k as f64 * dt, bpm, 1) } else { DeckInput::default() }),
        crossfader: 0.5,
        published_at: 0.0,
    };
    // warm-up: variants made (inline), buffers grown
    for k in 0..200 {
        r.render(&input(k), 100.0 + k as f64 * dt, &s);
    }
    // a theme switch whose variants are ready (made inline, like a worker that finished): the
    // measured window then holds the two-bar crossfade
    r.theme.target = Some(Arc::new(Active::new(set.clone(), set.themes[2].clone())));
    r.render(&input(200), 100.0 + 200.0 * dt, &s);
    let mut us = Vec::with_capacity(frames);
    let a0 = ALLOCS.load(Ordering::Relaxed);
    for k in 201..201 + frames {
        let inp = input(k);
        let t = Instant::now();
        WATCH.with(|w| w.set(true));
        r.render(&inp, 100.0 + k as f64 * dt, &s);
        WATCH.with(|w| w.set(false));
        us.push(t.elapsed().as_secs_f64() * 1e6);
    }
    let allocs = ALLOCS.load(Ordering::Relaxed) - a0;
    Frames { p50: pct(&mut us, 0.5), p99: pct(&mut us, 0.99), max: pct(&mut us, 1.0), allocs }
}

#[test]
fn render_frame_budget_2_and_4_decks_at_44_and_120_fps() {
    let _serial = serial();
    let _ = shows();
    println!("render::DECKS = {DECKS}");
    for fps in [44.0, 120.0] {
        for n in [2usize, 4, DECKS] {
            let f = bench(n, fps, 400);
            println!("{n} decks @ {fps} fps: p50 {:.1} µs  p99 {:.1} µs  max {:.1} µs  allocs {}", f.p50, f.p99, f.max, f.allocs);
            // one 120 Hz frame is 8333 µs; the render thread must stay a small slice of it
            assert!(f.p99 < 400.0, "{n} decks @ {fps}: p99 {:.0} µs over budget", f.p99);
        }
    }
}

#[test]
fn render_never_allocates_in_steady_state() {
    let _serial = serial();
    let _ = shows();
    for n in [1usize, 2, 4, DECKS] {
        let f = bench(n, 44.0, 600);
        assert_eq!(f.allocs, 0, "{n} decks: {} allocations / frees in 600 frames on the render path", f.allocs);
    }
}

/// [flash] The flash limit runs on every frame of every show: what it adds, with a live strobe it has to hold back.
#[test]
fn the_flash_limit_is_cheap_and_never_allocates() {
    let _serial = serial();
    let run = |limit: u8| {
        let mut r = Renderer::new(rig());
        r.decks[0] = Some(DeckShow { show: Arc::new(r.prepare(shows()[0].clone())), gen: Some(1) });
        let bpm = shows()[0].meta.bpm;
        let s = Settings { flash_limit: limit, ..Default::default() };
        let mut ov = Override::new("s", serde_json::from_str::<OverrideKind>(r#"{"type":"strobe","hz":10.0}"#).unwrap());
        ov.latched = true;
        r.command(LiveCmd::Press(ov), 0.0);
        let (mut us, mut held, mut a0) = (vec![0.0; 1500], 0, 0);
        for k in 0..1700usize {
            let mut m = MixInput { decks: std::array::from_fn(|_| DeckInput::default()), crossfader: 0.5, published_at: 0.0 };
            m.decks[0] = deck(60.0 + k as f64 / 44.0, bpm, 1);
            if k == 200 {
                a0 = ALLOCS.load(Ordering::Relaxed);
            }
            let t = Instant::now();
            WATCH.with(|w| w.set(true));
            r.render(&m, 100.0 + k as f64 / 44.0, &s);
            WATCH.with(|w| w.set(false));
            if k >= 200 {
                us[k - 200] = t.elapsed().as_secs_f64() * 1e6;
                held += r.flash.status().limiting as usize;
            }
        }
        (pct(&mut us, 0.5), pct(&mut us, 0.99), ALLOCS.load(Ordering::Relaxed) - a0, held)
    };
    let (off, on) = (run(0), run(3));
    println!("flash limit: p50 {:.2} -> {:.2} us a frame, p99 {:.1} -> {:.1}, held {} of 1500 frames, allocs {}", off.0, on.0, off.1, on.1, on.3, on.2);
    assert!(on.3 > 1000, "the strobe is held back for this to mean anything: {}", on.3);
    assert_eq!(on.2, 0, "allocations on the render path");
    assert!(on.0 - off.0 < 25.0, "the limit costs {:.1} us a frame", on.0 - off.0);
}

// ---- the real render thread: publish step, jitter under load ----

struct Src {
    t0: Instant,
    bpm: f64,
    n: usize,
    armed: bool,
}
impl DeckSource for Src {
    fn read(&mut self) -> MixInput {
        if !self.armed {
            // runs on the render thread: watch its allocations from here on
            WATCH.with(|w| w.set(true));
            self.armed = true;
        }
        let t = self.t0.elapsed().as_secs_f64();
        MixInput {
            decks: std::array::from_fn(|i| if i < self.n { deck(60.0 + i as f64 * 7.0 + t, self.bpm, 1) } else { DeckInput::default() }),
            crossfader: 0.5,
            published_at: 0.0,
        }
    }
    fn now(&mut self) -> f64 {
        self.t0.elapsed().as_secs_f64()
    }
}

#[derive(Clone, Default)]
struct Stamps(Arc<Mutex<Vec<Instant>>>);
struct StampOut(Stamps);
impl DmxOutput for StampOut {
    fn name(&self) -> String {
        "stamp".into()
    }
    fn send(&mut self, _u: &[(u16, [u8; 512])]) -> Result<(), String> {
        let was = WATCH.with(|w| w.replace(false));
        if let Ok(mut v) = self.0 .0.try_lock() {
            if v.len() < v.capacity() {
                v.push(Instant::now());
            }
        }
        WATCH.with(|w| w.set(was));
        Ok(())
    }
}

#[test]
fn render_thread_jitter_and_allocs_under_load() {
    let _serial = serial();
    let _ = shows();
    let venue = rig();
    let set = colorsets::example();
    let n = DECKS;
    let sys = LightingSystem::start(venue, Box::new(Src { t0: Instant::now(), bpm: shows()[0].meta.bpm, n, armed: false }), Settings::default()).unwrap();
    // themed variants are prepared on the system's worker threads; store them first so they load
    let mut ov = Override::new("perf-scheme", OverrideKind::Scheme { scheme: "congo".into(), params: None, realised: vec![] });
    ov.latched = true;
    sys.send(LiveCmd::Press(ov));
    for i in 0..n {
        sys.load_show(i, Some(shows()[i % shows().len()].clone()), Some(1));
    }
    sys.set_theme(Some(Active::new(set.clone(), set.themes[0].clone())));
    let stamps = Stamps::default();
    sys.set_output_boxed(Some(Box::new(StampOut(stamps.clone()))));
    // UI side: hammer status / looks like a 120 Hz screen would
    let stop = Arc::new(AtomicBool::new(false));
    let sys = Arc::new(sys);
    let ui = {
        let (sys, stop) = (sys.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut looks = vec![perform_lighting::Look::DARK; 512];
            while !stop.load(Ordering::Relaxed) {
                let _ = sys.status();
                sys.looks(&mut looks);
                let _ = sys.universes();
                std::thread::sleep(Duration::from_millis(8));
            }
        })
    };
    // CPU load: every core busy
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(8);
    let burners: Vec<_> = (0..cores)
        .map(|_| {
            let stop = stop.clone();
            std::thread::spawn(move || {
                let mut x = 1u64;
                while !stop.load(Ordering::Relaxed) {
                    x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
                    std::hint::black_box(x);
                }
            })
        })
        .collect();
    std::thread::sleep(Duration::from_millis(1500)); // warm-up: variants arrive, buffers grow
    TRACE_ON.store(std::env::var_os("PERF_ALLOC_TRACE").is_some(), Ordering::Relaxed);
    let a0 = ALLOCS.load(Ordering::Relaxed);
    *stamps.0.lock().unwrap() = Vec::with_capacity(4096);
    std::thread::sleep(Duration::from_secs(4));
    let v = std::mem::take(&mut *stamps.0.lock().unwrap());
    let allocs = ALLOCS.load(Ordering::Relaxed) - a0;
    let render_us = sys.status().render_us;
    stop.store(true, Ordering::Relaxed);
    ui.join().unwrap();
    for b in burners {
        b.join().unwrap();
    }
    let mut d: Vec<f64> = v.windows(2).map(|w| (w[1] - w[0]).as_secs_f64() * 1e3).collect();
    let period = 1000.0 / 44.0;
    let mut jit: Vec<f64> = d.iter().map(|x| (x - period).abs()).collect();
    let (p50, p99, max) = (pct(&mut jit.clone(), 0.5), pct(&mut jit, 0.99), pct(&mut d, 1.0));
    println!("render thread, {n} decks + theme + scheme, {cores} cores burning: {} frames, render {render_us:.0} µs, jitter p50 {p50:.2} ms p99 {p99:.2} ms, max interval {max:.2} ms, allocs/frees {allocs}", v.len());
    assert!(v.len() > 150, "only {} frames in 4 s", v.len());
    assert!(p99 < 2.0, "DMX frame jitter p99 {p99:.2} ms");
    assert_eq!(allocs, 0, "render thread allocated / freed {allocs} times in 4 s of steady state");
}

#[test]
fn generate_high_low_and_themes_per_track() {
    let _serial = serial();
    let a = story().clone();
    let set = colorsets::example();
    let venue = rig();
    let t = Instant::now();
    let p = GenParams::preset("club");
    let high = generate_with(&a, &p);
    let mut lo = p.clone();
    lo.energy = EnergyLevel::Low;
    let _low = generate_with(&a, &lo);
    let base_ms = t.elapsed().as_secs_f64() * 1e3;
    let t = Instant::now();
    for th in &set.themes {
        let _ = store::variants_for(&high, &set, th, Some(&venue));
    }
    let theme_ms = t.elapsed().as_secs_f64() * 1e3;
    let t = Instant::now();
    let r = Renderer::new(venue.clone());
    let _ = r.prepare(high.clone());
    let prep_ms = t.elapsed().as_secs_f64() * 1e3;
    println!("generate High+Low {base_ms:.1} ms, {} themes {theme_ms:.1} ms, prepare {prep_ms:.2} ms", set.themes.len());
    assert!(base_ms < 1500.0, "High+Low generation {base_ms:.0} ms");
    assert!(theme_ms < 3000.0, "theme variants {theme_ms:.0} ms");
    assert!(prep_ms < 50.0, "PreparedShow::new {prep_ms:.1} ms (runs where shows are swapped)");
}

fn thread_count() -> usize {
    let out = std::process::Command::new("ps").args(["-M", "-p", &std::process::id().to_string()]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).lines().count().saturating_sub(1)
}

/// [perf] Theme clicks reuse the night's one variant worker: no thread per click (the render thread used to start
/// one, and copy the venue, for every deck on every switch).
#[test]
fn theme_switches_reuse_one_worker() {
    let _serial = serial();
    let _ = shows();
    let set = colorsets::example();
    let sys = LightingSystem::start(rig(), Box::new(Src { t0: Instant::now(), bpm: shows()[0].meta.bpm, n: 4, armed: true }), Settings::default()).unwrap();
    for i in 0..4 {
        sys.load_show(i, Some(shows()[i].clone()), Some(1));
    }
    sys.set_theme(Some(Active::new(set.clone(), set.themes[0].clone())));
    assert!(sys.wait_frames(20, Duration::from_secs(3)));
    std::thread::sleep(Duration::from_millis(300));
    let base = thread_count();
    let mut peak = base;
    for k in 1..8 {
        sys.set_theme(Some(Active::new(set.clone(), set.themes[k % set.themes.len()].clone())));
        for _ in 0..10 {
            std::thread::sleep(Duration::from_millis(15));
            peak = peak.max(thread_count());
        }
    }
    let theme = sys.status().theme;
    println!("threads with a theme: {base}, peak over 7 switches: {peak}, sources {:?}", theme.source);
    assert!(peak <= base, "theme switches started threads: {base} -> {peak}");
}
