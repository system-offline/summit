//! [perf] The worst-case live rig (one engine core; DECKS = 8 since 2026-12-20), shared by the engine's budget tests (tests/perf_audio.rs) and
//! the stems crate's separation-vs-audio test (`#[path]` include).
//!
//! Per deck: pseudo-music with 3 stems attached and per-stem mute / level moving, key lock on at
//! +3 % pitch (the stretcher really works), sync on (decks follow deck 1), EQ (one band per
//! callback) and filter sweeping every callback, colour FX (Space: reverb-type) on every channel.
//! Beat FX: FX1 reverb on the master (long tail), FX2 echo on deck 2's drums (stem FX), PAD FX on
//! deck 1's vocals (stem FX) stepping through every beat FX type, a new one every 100 callbacks.
//! Meters on. Controls go through the command queue, as a controller sends them.
#![allow(dead_code)]
use std::sync::Arc;
use std::time::Instant;

use super::common::{render, unity_mixer};
use std::sync::atomic::{AtomicU32, Ordering};

/// [perf] The rig's engine rate (tracks are decoded at the engine rate, as in the app).
pub static RIG_SR: AtomicU32 = AtomicU32::new(48000);
pub fn rig_sr() -> u32 {
    RIG_SR.load(Ordering::Relaxed)
}
fn secs(s: f64) -> usize {
    (s * rig_sr() as f64) as usize
}
use perform_engine::command::EqBand;
use perform_engine::core::{Core, CoreHandle, Msg};
use perform_engine::fx::{ColourKind, FxKind, MASTER, PART_DRUMS, PART_VOCALS};
use perform_engine::stems::{StemAction, StemSet};
use perform_engine::Command;

pub const BPM: f64 = 126.0;
pub const LEN_S: f64 = 40.0;

/// Deterministic pseudo-music: a 4/4 kick, a bass line, a detuned pad, noise hats; and its
/// three stems (vocals = pad, drums = kick + hats, bass).
pub fn music(seed: u32) -> (Vec<f32>, [Vec<f32>; 3]) {
    let n = secs(LEN_S);
    let sr = rig_sr() as f64;
    let beat = 60.0 / BPM;
    let mut x = 0x9E37_79B9u32 ^ seed.wrapping_mul(2654435761);
    let (mut voc, mut drm, mut bas) = (vec![0f32; 2 * n], vec![0f32; 2 * n], vec![0f32; 2 * n]);
    let mut hp = 0f32;
    for i in 0..n {
        let t = i as f64 / sr;
        let ph = (t / beat).fract();
        let kick = (-(ph * beat) * 30.0).exp() * (2.0 * std::f64::consts::PI * (50.0 + 80.0 * (-(ph * beat) * 40.0).exp()) * ph * beat).sin();
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        let w = (x as f32 / u32::MAX as f32) * 2.0 - 1.0;
        let hat = w - hp;
        hp = w;
        let hat = hat * (-(((t / beat + 0.5).fract()) * beat) as f32 * 60.0).exp() * 0.15;
        let note = [55.0, 55.0, 65.4, 49.0][((t / (4.0 * beat)) as usize) % 4];
        let bass = 0.25 * (2.0 * std::f64::consts::PI * note * t).sin() as f32;
        let pad = 0.06 * ((2.0 * std::f64::consts::PI * 440.0 * t).sin() + (2.0 * std::f64::consts::PI * 443.0 * t).sin() + (2.0 * std::f64::consts::PI * 659.0 * t).sin()) as f32;
        let d = 0.6 * kick as f32 + hat;
        for c in 0..2 {
            let pan = if c == 0 { 1.0 } else { 0.9 };
            voc[2 * i + c] = pad * pan;
            drm[2 * i + c] = d;
            bas[2 * i + c] = bass;
        }
    }
    let mix: Vec<f32> = (0..2 * n).map(|i| voc[i] + drm[i] + bas[i]).collect();
    (mix, [voc, drm, bas])
}

/// What runs (all on = the festival load; the attribution test turns parts off).
#[derive(Clone, Copy)]
pub struct Load {
    pub keylock: bool,
    pub fx: bool,
    pub stems: bool,
    pub sync: bool,
    pub colour: bool,
    pub meters: bool,
    pub twiddle: bool,
    /// Key-lock stagger (engine default on; off = the A/B "before").
    pub stagger: bool,
    /// The output limiter in the path, as in the app.
    pub limiter: bool,
}
pub const FULL: Load = Load { keylock: true, fx: true, stems: true, sync: true, colour: true, meters: true, twiddle: true, stagger: true, limiter: true };

/// One core with `decks` (1..=DECKS) playing under `load`; the rest empty.
pub fn loaded_core(decks: usize, seed: u32, load_: Load) -> (Core, CoreHandle) {
    let (mut core, mut h) = Core::new(rig_sr());
    core.set_measure(false);
    core.set_output_limiter(load_.limiter);
    unity_mixer(&mut h);
    let mut tracks = Vec::new();
    for d in 0..decks {
        let (mix, stems) = music(seed + d as u32);
        let t = Arc::new(perform_engine::Track::from_samples(mix, rig_sr(), Some(BPM + 2.0 * d as f64)));
        h.send(Msg::Load { deck: d as u8, track: t, gen: d as u64 + 1 }).unwrap();
        tracks.push(stems);
    }
    render(&mut core, 256);
    core.set_meters(load_.meters);
    core.set_keylock_stagger(load_.stagger);
    for (d, s) in tracks.iter().enumerate().filter(|_| load_.stems) {
        let set = Arc::new(StemSet::from_f32([&s[0], &s[1], &s[2]], rig_sr(), "t"));
        h.send(Msg::Stems { deck: d as u8, gen: d as u64 + 1, set }).unwrap();
    }
    let mut cmds = vec![Command::ColourSelect { kind: ColourKind::Space }];
    let fx = [
        Command::FxSelect { unit: 0, kind: FxKind::Reverb },
        Command::FxChannel { unit: 0, channel: MASTER },
        Command::FxSelect { unit: 1, kind: FxKind::Echo },
        Command::FxChannel { unit: 1, channel: decks.min(2) as u8 - 1 },
        Command::FxPart { unit: 1, part: PART_DRUMS },
        Command::FxSelect { unit: 2, kind: FxKind::Roll },
        Command::FxChannel { unit: 2, channel: 0 },
        Command::FxPart { unit: 2, part: PART_VOCALS },
    ];
    if load_.fx {
        cmds.extend(fx);
        for u in 0..3 {
            cmds.push(Command::FxDepth { unit: u, value: 0.6 });
            cmds.push(Command::FxOn { unit: u, on: true });
        }
    }
    for deck in 0..decks as u8 {
        cmds.push(Command::Keylock { deck, on: load_.keylock });
        cmds.push(Command::Pitch { deck, value: 0.03 });
        cmds.push(Command::Play { deck });
        if load_.colour {
            cmds.push(Command::Colour { deck, value: 0.7 });
        }
    }
    for deck in (1..decks as u8).filter(|_| load_.sync) {
        cmds.push(Command::SyncMode { deck, on: true });
    }
    for c in cmds {
        h.command(c).unwrap();
    }
    render(&mut core, secs(0.5));
    (core, h)
}

/// A rig: 1, 2, 4 decks on one core; 8 on two cores.
pub struct Rig {
    pub cores: Vec<(Core, CoreHandle)>,
    decks: usize,
    tick: u64,
    twiddle: bool,
    fx: bool,
    stems: bool,
}

impl Rig {
    pub fn new(decks: usize) -> Rig {
        Rig::with(decks, FULL)
    }
    pub fn with(decks: usize, l: Load) -> Rig {
        let max = perform_engine::command::DECKS;
        let cores = if decks <= max { vec![loaded_core(decks, 1, l)] } else { vec![loaded_core(max, 1, l), loaded_core(decks - max, 101, l)] };
        // [zerocopy] every core publishes its resolved frame like the app's (FFI) region does, so the
        // alloc / budget tests cover the publisher on the audio thread
        for (_, h) in &cores {
            let r = std::sync::Arc::new(perform_engine::seqlock::SeqLock::new(perform_engine::state::Frame::default()));
            h.frame_pub.set_hook(Box::new(move |f: &perform_engine::state::Frame| r.write(*f)));
        }
        Rig { cores, decks, tick: 0, twiddle: l.twiddle, fx: l.fx, stems: l.stems }
    }
    /// Moving controls (a DJ riding every channel at once), sent before the callback: every
    /// callback one EQ band and the filter of each deck; every 8th callback a stem level, every
    /// 64th a stem mute flip; every 100th the PAD FX moves to the next beat FX type.
    pub fn twiddle(&mut self) {
        self.tick += 1;
        if !self.twiddle {
            return;
        }
        let t = self.tick as f64 * 0.01;
        for (ci, (_, h)) in self.cores.iter_mut().enumerate() {
            let max = perform_engine::command::DECKS;
            let n = if ci == 0 { self.decks.min(max) } else { self.decks - max };
            for d in 0..n as u8 {
                let band = [EqBand::Low, EqBand::Mid, EqBand::High][(self.tick as usize + d as usize) % 3];
                let v = 0.5 + 0.4 * (t + d as f64).sin();
                h.command(Command::Eq { deck: d, band, value: v }).unwrap();
                h.command(Command::Filter { deck: d, value: 0.5 + 0.3 * (1.3 * t + d as f64).sin() }).unwrap();
                if self.stems && self.tick % 8 == 0 {
                    let stem = ((self.tick / 8) % 3) as u8;
                    h.command(Command::Stem { deck: d, stem, action: StemAction::On, level: Some(0.6 + 0.4 * (0.7 * t).sin().abs()) }).unwrap();
                }
                if self.stems && self.tick % 64 == 0 {
                    h.command(Command::Stem { deck: d, stem: 2, action: StemAction::Toggle, level: None }).unwrap();
                }
            }
            if self.fx && self.tick % 100 == 0 {
                let kind = FxKind::ALL[(self.tick / 100) as usize % FxKind::ALL.len()];
                h.command(Command::FxSelect { unit: 2, kind }).unwrap();
            }
        }
    }
    pub fn callback(&mut self, out: &mut [f32]) {
        for (c, _) in self.cores.iter_mut() {
            c.render(out);
        }
    }
    pub fn gc(&mut self) {
        for (_, h) in self.cores.iter_mut() {
            h.collect_garbage();
        }
    }
}

/// This thread's CPU time, µs: what the render costs, without the time the scheduler gave other
/// processes (the machine runs other builds; wall-clock spikes there are not ours).
pub fn cpu_us() -> f64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    ts.tv_sec as f64 * 1e6 + ts.tv_nsec as f64 / 1e3
}

#[derive(Default)]
pub struct Stats {
    pub p50: f64,
    pub p99: f64,
    pub max: f64,
    pub mean: f64,
    /// Wall clock p99 (includes preemption by other processes).
    pub wall_p99: f64,
}

/// µs of thread CPU per callback of `frames` frames, over `secs_audio` seconds of audio.
pub fn measure(decks: usize, frames: usize, secs_audio: f64) -> Stats {
    measure_with(decks, frames, secs_audio, FULL)
}

pub fn measure_with(decks: usize, frames: usize, secs_audio: f64, l: Load) -> Stats {
    let mut rig = Rig::with(decks, l);
    let mut out = vec![0f32; 2 * frames];
    for _ in 0..200 {
        rig.twiddle();
        rig.callback(&mut out);
    }
    let blocks = (secs_audio * rig_sr() as f64 / frames as f64) as usize;
    let mut t = Vec::with_capacity(blocks);
    let mut w = Vec::with_capacity(blocks);
    for _ in 0..blocks {
        rig.twiddle();
        let t0 = Instant::now();
        let c0 = cpu_us();
        rig.callback(&mut out);
        t.push(cpu_us() - c0);
        w.push(t0.elapsed().as_secs_f64() * 1e6);
        rig.gc();
    }
    let mean = t.iter().sum::<f64>() / t.len() as f64;
    t.sort_by(|a, b| a.partial_cmp(b).unwrap());
    w.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let q = |v: &[f64], p: f64| v[((v.len() - 1) as f64 * p) as usize];
    Stats { p50: q(&t, 0.5), p99: q(&t, 0.99), max: *t.last().unwrap(), mean, wall_p99: q(&w, 0.99) }
}

