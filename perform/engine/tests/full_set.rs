//! A whole set from the first track to the last: two hours, a track every three minutes, each with stems, mixed into the
//! next with SYNC, EQ, the filter, an effect, a hot cue and a loop. The music never stops between the first PLAY and the
//! last, the two tracks of every mix stay on the beat, and the memory does not grow from one track to the next.
//! `SET_TRACKS=8` makes it shorter. The analysis' and the separation's memory: `ml/tests/memory.rs`.
mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicI64, Ordering::Relaxed};
use std::sync::Arc;

use common::*;
use perform_engine::command::{EqBand, HotcueAction};
use perform_engine::core::Msg;
use perform_engine::fx::{FxKind, MASTER};
use perform_engine::stems::{StemAction, StemSet};
use perform_engine::{Command::*, Track};

/// What the program holds, counted at the allocator (the system's figures miss blocks that are used again).
struct Counting;
static LIVE: AtomicI64 = AtomicI64::new(0);
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        LIVE.fetch_add(l.size() as i64, Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        LIVE.fetch_add(l.size() as i64, Relaxed);
        unsafe { System.alloc_zeroed(l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        LIVE.fetch_add(n as i64 - l.size() as i64, Relaxed);
        unsafe { System.realloc(p, l, n) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size() as i64, Relaxed);
        unsafe { System.dealloc(p, l) }
    }
}
#[global_allocator]
static A: Counting = Counting;

const LEN: f64 = 210.0;
const EVERY: f64 = 180.0;

/// Kick, bass and a pad: never silent.
fn song(bpm: f64, k: usize) -> Vec<f32> {
    let mut v = clicks(bpm, 0.0, LEN);
    let f = 55.0 * (1.0 + (k % 7) as f64 / 12.0);
    let (a, b) = ((f * std::f64::consts::TAU / SR as f64) as f32, (f * 5.0 * std::f64::consts::TAU / SR as f64) as f32);
    for (i, s) in v.chunks_exact_mut(2).enumerate() {
        let x = 0.1 * (a * (i % (SR as usize * 40)) as f32).sin() + 0.06 * (b * (i % (SR as usize * 40)) as f32).sin();
        s[0] = 0.6 * s[0] + x;
        s[1] = 0.6 * s[1] + x;
    }
    v
}

#[test]
fn two_hours_track_after_track() {
    let tracks: usize = std::env::var("SET_TRACKS").ok().and_then(|s| s.parse().ok()).unwrap_or(40);
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    let effects = [FxKind::Echo, FxKind::Reverb, FxKind::Delay, FxKind::Flanger, FxKind::PingPong, FxKind::Phaser];
    let mut buf = vec![0f32; 512];
    let (mut quiet, mut worst_quiet, mut peak, mut started) = (0usize, 0usize, 0f32, false);
    let mut memory = Vec::new();
    let mut off = Vec::new();
    let t0 = std::time::Instant::now();
    macro_rules! run {
        ($secs:expr) => {
            for _ in 0..(secs($secs) / 256) {
                c.render(&mut buf);
                h.collect_garbage();
                let p = buf.iter().fold(0f32, |m, x| if x.is_finite() { m.max(x.abs()) } else { f32::INFINITY });
                peak = peak.max(p);
                quiet = if p < 0.005 && started { quiet + 256 } else { 0 };
                worst_quiet = worst_quiet.max(quiet);
            }
        };
    }
    for n in 0..tracks {
        let (d, old) = ((n % 4) as u8, ((n + 3) % 4) as u8);
        let bpm = 122.0 + (n % 5) as f64;
        let mix = song(bpm, n);
        let part: Vec<f32> = mix.iter().map(|x| x * 0.25).collect();
        let set = Arc::new(StemSet::from_f32([&part, &part, &part], SR, "set"));
        drop(part);
        h.send(Msg::Load { deck: d, track: Arc::new(Track::from_samples(mix, SR, Some(bpm))), gen: n as u64 + 1 }).unwrap();
        run!(0.1);
        perform_engine::stems::keep(&set);
        h.send(Msg::Stems { deck: d, gen: n as u64 + 1, set }).unwrap();
        let mut cmd = |x| h.command(x).unwrap();
        cmd(Volume { deck: d, value: 1.0 });
        cmd(Keylock { deck: d, on: true });
        cmd(Quantize { deck: d, on: true });
        cmd(Hotcue { deck: d, index: 0, action: HotcueAction::Set, seconds: Some(0.0) });
        if n > 0 {
            cmd(Eq { deck: d, band: EqBand::Low, value: 0.0 });
            cmd(SyncMode { deck: d, on: true });
        }
        cmd(Play { deck: d });
        run!(1.0);
        started = true;
        if n > 0 {
            // The mix: 28 seconds with both, the bass handed over, an effect out of the old one.
            run!(10.0);
            let s = snap(&mut h);
            let beat = |k: u8| {
                let x = &s.decks[k as usize];
                (x.position * (122.0 + ((if k == d { n } else { n - 1 }) % 5) as f64) / 60.0).rem_euclid(1.0)
            };
            let e = (beat(d) - beat(old) + 0.5).rem_euclid(1.0) - 0.5;
            off.push((e.abs() * 60.0 / bpm * 1000.0, n));
            let unit = (n % 2) as u8;
            for x in [
                Eq { deck: old, band: EqBand::Low, value: 0.0 },
                Eq { deck: d, band: EqBand::Low, value: 0.5 },
                FxSelect { unit, kind: effects[n % effects.len()] },
                FxChannel { unit, channel: if n % 3 == 0 { MASTER } else { old } },
                FxDepth { unit, value: 0.5 },
                FxOn { unit, on: true },
                Filter { deck: old, value: 0.8 },
                Stem { deck: old, stem: 0, action: StemAction::Off, level: None },
            ] {
                h.command(x).unwrap();
            }
            run!(12.0);
            h.command(FxOn { unit, on: false }).unwrap();
            h.command(Volume { deck: old, value: 0.0 }).unwrap();
            run!(3.0);
            h.command(Eject { deck: old }).unwrap();
            for x in [Eq { deck: old, band: EqBand::Low, value: 0.5 }, Filter { deck: old, value: 0.5 }] {
                h.command(x).unwrap();
            }
        }
        h.command(Loop { deck: d, beats: 4.0 }).unwrap();
        run!(4.0);
        h.command(Loop { deck: d, beats: 0.0 }).unwrap();
        run!(EVERY - 31.0);
        perform_engine::stems::sweep_keep();
        memory.push(LIVE.load(Relaxed) >> 20);
    }
    let hours = c.frames_rendered() as f64 / SR as f64 / 3600.0;
    off.sort_by(|a, b| b.0.total_cmp(&a.0));
    println!("[set] {tracks} tracks, {hours:.2} h played in {:.0} s; longest quiet {:.0} ms, peak {peak:.3}", t0.elapsed().as_secs_f64(), worst_quiet as f64 / SR as f64 * 1000.0);
    println!("[set] beats apart, worst mixes (ms, track): {:?}", &off[..off.len().min(5)]);
    println!("[set] memory after each track (MB): {memory:?}");
    assert!(peak <= 1.0, "peak {peak}");
    assert!(worst_quiet < secs(0.6), "the music stopped");
    assert!(off.first().is_none_or(|o| o.0 < 10.0), "off the beat: {off:?}");
    if memory.len() > 6 {
        let (a, b) = (*memory[2..6].iter().max().unwrap(), memory[memory.len() - 1]);
        assert!(b < a + 20, "memory grew from {a} to {b} MB");
    }
}
