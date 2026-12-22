//! [perf] The moments that cost most in one callback, and the cost of doing nothing.
//! `cargo test --profile fasttest -p perform_engine --test worst_moments -- --nocapture --test-threads=1`
mod common;
mod perf_rig;
use perf_rig::*;
use perform_engine::Command;

/// Every deck jumps at once (or the master jumps and every synced follower lands with it), key
/// lock + stems on, 64-frame callbacks: worst callback, µs of CPU (best of `tries`).
/// Also: callbacks until the last deck has landed.
fn jump_worst(decks: usize, sync: bool, frames: usize, tries: usize) -> (f64, usize) {
    let mut best = f64::MAX;
    let mut landed = 0;
    for _ in 0..tries {
        let mut rig = Rig::with(decks, Load { sync, twiddle: false, ..FULL });
        let mut out = vec![0f32; 2 * frames];
        for _ in 0..1000 {
            rig.callback(&mut out);
            rig.gc();
        }
        let mut worst = Vec::new();
        for k in 0..12 {
            for d in 0..(if sync { 1 } else { decks as u8 }) {
                rig.cores[0].1.command(Command::BeatJump { deck: d, beats: if k % 2 == 0 { 4.25 } else { -4.25 } }).unwrap();
            }
            let mut w = 0f64;
            let from: Vec<f64> = (0..decks).map(|d| rig.cores[0].0.decks[d].pos).collect();
            let mut all = false;
            for i in 0..(4800 / frames) {
                let c0 = cpu_us();
                rig.callback(&mut out);
                w = w.max(cpu_us() - c0);
                rig.gc();
                if !all {
                    all = sync || (0..decks).all(|d| (rig.cores[0].0.decks[d].pos - from[d]).abs() > 48000.0);
                    landed = landed.max(i + 1);
                }
            }
            assert!(all, "every deck jumped");
            worst.push(w);
        }
        worst.sort_by(|a, b| a.total_cmp(b));
        best = best.min(worst[worst.len() / 2]);
    }
    (best, landed)
}

#[test]
fn all_decks_jump_in_one_callback() {
    if cfg!(debug_assertions) {
        return;
    }
    let b = 64.0 / 48000.0 * 1e6;
    for (decks, sync) in [(1, false), (2, false), (4, false), (8, false), (4, true), (8, true)] {
        let (w, landed) = jump_worst(decks, sync, 64, 2);
        println!("[perf] {decks} decks jump at once (sync {sync}), 64 frames: worst callback {w:.0} µs = {:.0} % of {b:.0} µs; the last lands {:.1} ms late", 100.0 * w / b, (landed - 1) as f64 * 64.0 / 48.0);
        // Measured (M4 Pro, 2026-12-22): 8 decks 564-609 µs; 925 µs while the budget counted
        // primings instead of their FFT bursts, 1996 µs (a dropout) without a budget.
        assert!(landed <= 9, "{decks} decks: the last landed after {landed} callbacks");
        assert!(w < 0.65 * b, "{decks} decks jumping at once (sync {sync}): {w:.0} µs of {b:.0}");
    }
}

/// µs of CPU per 256-frame callback when nothing plays.
fn idle_us(loaded: usize) -> f64 {
    let (mut core, mut h) = common::core();
    for d in 0..loaded {
        let (mix, _) = music(d as u32 + 1);
        common::load(&mut h, d as u8, mix, Some(126.0));
    }
    common::render(&mut core, 48000 * 4);
    let mut out = vec![0f32; 512];
    let n = 20_000;
    let c0 = cpu_us();
    for _ in 0..n {
        core.render(&mut out);
    }
    (cpu_us() - c0) / n as f64
}

/// Decks that jump together stay together, though they come back in a few callbacks apart.
#[test]
fn a_shared_jump_keeps_the_decks_in_step() {
    let mut rig = Rig::with(8, Load { twiddle: false, fx: false, colour: false, ..FULL });
    let mut out = vec![0f32; 128];
    for _ in 0..3000 {
        rig.callback(&mut out);
    }
    rig.cores[0].1.command(Command::BeatJump { deck: 0, beats: 4.25 }).unwrap();
    for _ in 0..1500 {
        rig.callback(&mut out);
    }
    let s = rig.cores[0].1.snapshot();
    for d in 1..8 {
        assert!(s.decks[d].sync_error_ms.abs() < 0.5, "deck {}: {} ms", d + 1, s.decks[d].sync_error_ms);
    }
}

#[test]
fn idle_costs_almost_nothing() {
    if cfg!(debug_assertions) {
        return;
    }
    for loaded in [0, 2, 4] {
        let us = (0..3).map(|_| idle_us(loaded)).fold(f64::MAX, f64::min);
        println!("[perf] idle, {loaded} loaded: {us:.2} µs per 256-frame callback = {:.3} % of a core", us * 187.5 / 1e4);
        // Measured (M4 Pro, 2026-12-22): 4.1-5.9 µs; 10.6-13.4 µs before.
        assert!(us < 9.5, "idle with {loaded} loaded: {us:.2} µs per callback");
    }
}
