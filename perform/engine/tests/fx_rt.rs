//! [fx] Real-time rules with every effect running: the audio thread never allocates or frees
//! (a counting global allocator watches the render), and the CPU cost of 4 decks with stems,
//! three Beat FX units (two of them on stems) and colour FX on every channel.
mod common;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;
use std::time::Instant;

use common::*;
use perform_engine::core::{Core, CoreHandle, Msg};
use perform_engine::fx::{ColourKind, FxKind, MASTER, PART_DRUMS, PART_VOCALS};
use perform_engine::stems::StemSet;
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

const BPM: f64 = 126.0;

/// 4 decks, stems on all, everything on: FX1 echo on deck 1's vocals, FX2 roll on deck 2's
/// drums, PAD FX flanger on deck 3, colour FX on every channel; keylock on decks 2 and 4.
fn busy_core() -> (Core, CoreHandle) {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    let len = 20.0;
    let n = secs(len);
    let tone = |f: f64, a: f32| -> Vec<f32> {
        (0..2 * n).map(|i| a * (2.0 * std::f64::consts::PI * f * (i / 2) as f64 / SR as f64).sin() as f32).collect()
    };
    let (v, d, b) = (tone(440.0, 0.1), clicks(BPM, 0.0, len), tone(55.0, 0.1));
    let mix: Vec<f32> = (0..2 * n).map(|i| v[i] + 0.3 * d[i] + b[i]).collect();
    for deck in 0..4u8 {
        load(&mut h, deck, mix.clone(), Some(BPM + deck as f64));
    }
    render(&mut core, 256);
    let d3: Vec<f32> = d.iter().map(|x| 0.3 * x).collect();
    for deck in 0..4u8 {
        let set = Arc::new(StemSet::from_f32([&v, &d3, &b], SR, "t"));
        h.send(Msg::Stems { deck, gen: deck as u64 + 1, set }).unwrap();
    }
    let mut cmds = vec![
        Command::ColourSelect { kind: ColourKind::Space },
        Command::FxSelect { unit: 0, kind: FxKind::Echo },
        Command::FxChannel { unit: 0, channel: 0 },
        Command::FxPart { unit: 0, part: PART_VOCALS },
        Command::FxSelect { unit: 1, kind: FxKind::Roll },
        Command::FxChannel { unit: 1, channel: 1 },
        Command::FxPart { unit: 1, part: PART_DRUMS },
        Command::FxSelect { unit: 2, kind: FxKind::Flanger },
        Command::FxChannel { unit: 2, channel: 2 },
        Command::Keylock { deck: 1, on: true },
        Command::Keylock { deck: 3, on: true },
    ];
    for u in 0..3 {
        cmds.push(Command::FxDepth { unit: u, value: 0.8 });
        cmds.push(Command::FxOn { unit: u, on: true });
    }
    for deck in 0..4u8 {
        cmds.push(Command::Play { deck });
        cmds.push(Command::Colour { deck, value: 0.8 });
    }
    for c in cmds {
        h.command(c).unwrap();
    }
    render(&mut core, secs(0.5));
    (core, h)
}

#[test]
fn audio_thread_never_allocates_with_every_effect_on() {
    let (mut core, mut h) = busy_core();
    let mut out = vec![0f32; 2 * 256];
    // Through every effect type and a reverb on the master, with on/off/beat changes in between.
    let mut allocs = 0;
    for (k, kind) in FxKind::ALL.iter().enumerate() {
        let cs = [
            Command::FxSelect { unit: 2, kind: *kind },
            Command::FxBeatStep { unit: 0, dir: if k % 2 == 0 { 1 } else { -1 } },
            Command::FxOn { unit: 1, on: k % 3 != 0 },
            Command::FxChannel { unit: 2, channel: if k % 4 == 0 { MASTER } else { 2 } },
            Command::ColourSelect { kind: ColourKind::from_index(1 + k % 7) },
        ];
        for c in cs {
            h.command(c).unwrap();
        }
        WATCH.with(|w| w.set(true));
        for _ in 0..100 {
            core.render(&mut out);
        }
        WATCH.with(|w| w.set(false));
        allocs += COUNT.with(|c| c.replace(0));
    }
    assert_eq!(allocs, 0, "the audio thread allocated or freed {allocs} times");
}

/// [audioout] The controller layout's render (master and phones apart) and the device-frame
/// writer allocate nothing either.
/// [build] Four decks building, every flavor, let go and picked up again, with colour and beat FX on.
#[test]
fn builds_never_allocate() {
    let (mut core, mut h) = busy_core();
    let mut out = vec![0f32; 4 * 256];
    for (k, kind) in perform_engine::fx::BuildKind::ALL.into_iter().cycle().take(9).enumerate() {
        for deck in 0..4u8 {
            h.command(Command::BuildSelect { kind }).unwrap();
            h.command(Command::Build { deck, value: if k % 2 == 0 { 0.5 + 0.12 * (deck + 1) as f64 } else { 0.1 } }).unwrap();
        }
        let watch = |core: &mut Core, out: &mut [f32], blocks: usize| {
            COUNT.with(|c| c.set(0));
            for _ in 0..blocks {
                WATCH.with(|w| w.set(true));
                core.render(out);
                WATCH.with(|w| w.set(false));
            }
            COUNT.with(|c| c.get())
        };
        assert_eq!(watch(&mut core, &mut out, 120), 0, "{kind:?} building");
        for deck in 0..4u8 {
            h.command(Command::BuildRelease { deck }).unwrap();
        }
        assert_eq!(watch(&mut core, &mut out, 120), 0, "{kind:?} letting go");
    }
}

#[test]
fn split_output_render_never_allocates() {
    use perform_engine::output::{interleave_quad, plan_layout, write_frame};
    use perform_engine::OutputLayout;
    let (mut core, mut h) = busy_core();
    h.command(Command::Pfl { deck: 1, on: true }).unwrap();
    let (mut ph, mut ms, mut q) = (vec![0f32; 2 * 256], vec![0f32; 2 * 256], vec![0f32; 4 * 256]);
    let mut dev = vec![0f32; 4 * 256];
    let plan = plan_layout(OutputLayout::Split { master: 0, phones: 2 }, 4);
    core.render_split(&mut ph, &mut ms);
    WATCH.with(|w| w.set(true));
    for _ in 0..200 {
        core.render_split(&mut ph, &mut ms);
        interleave_quad(&mut q, &ph, &ms);
        for (f, o) in dev.chunks_exact_mut(4).enumerate() {
            write_frame(o, plan, [q[4 * f], q[4 * f + 1]], [q[4 * f + 2], q[4 * f + 3]]);
        }
    }
    WATCH.with(|w| w.set(false));
    let allocs = COUNT.with(|c| c.replace(0));
    assert_eq!(allocs, 0, "the split render allocated or freed {allocs} times");
    assert!(ms.iter().any(|x| x.abs() > 0.0) && ph.iter().any(|x| x.abs() > 0.0));
}

#[test]
fn cpu_with_every_effect_on_four_decks() {
    let (mut core, _h) = busy_core();
    let mut out = vec![0f32; 2 * 256];
    let block_s = 256.0 / SR as f64;
    let blocks = (10.0 / block_s) as usize;
    let mut worst = 0f64;
    let t0 = Instant::now();
    for _ in 0..blocks {
        let t = Instant::now();
        core.render(&mut out);
        worst = worst.max(t.elapsed().as_secs_f64());
    }
    let total = t0.elapsed().as_secs_f64();
    let load = total / (blocks as f64 * block_s);
    let peak = worst / block_s;
    // Same decks with FX off, for the FX share.
    let (mut core2, mut h2) = busy_core();
    for u in 0..3 {
        h2.command(Command::FxOn { unit: u, on: false }).unwrap();
    }
    for deck in 0..4 {
        h2.command(Command::Colour { deck, value: 0.5 }).unwrap();
    }
    core2.render(&mut out);
    for _ in 0..secs(12.0) / 256 {
        core2.render(&mut out); // let the tails ring out
    }
    let t1 = Instant::now();
    for _ in 0..blocks {
        core2.render(&mut out);
    }
    let base = t1.elapsed().as_secs_f64() / (blocks as f64 * block_s);
    println!(
        "FX CPU (one core, {} build): all FX on {:.2}% of real time (worst 256-frame block {:.1}%), FX off {:.2}%, FX share {:.2}%",
        if cfg!(debug_assertions) { "debug" } else { "optimised" },
        load * 100.0,
        peak * 100.0,
        base * 100.0,
        (load - base) * 100.0
    );
    // Budget: everything on (4 decks, stems, keylock on two, 3 units, 4 colour FX) under 10 % of
    // one core in the test profile (opt-level as the dev profile sets it).
    assert!(load < 0.10, "all FX on: {:.1}% of real time", load * 100.0);
}
