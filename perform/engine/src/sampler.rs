//! [sampler] The sampler: banks of 16 slots played from pads and the screen (one-shots, held sounds, loops).
//!
//! - Everything is decoded, converted to the engine's rate and prepared off the audio thread ([`SampleAudio`]); a pad
//!   press only starts a voice. No allocation, lock or free here: a non-real-time list ([`keep`]) holds a reference to
//!   every sound the audio thread may have, so it never drops the last one.
//! - A press restarts a one-shot at once: the old voice fades out in `FADE_S` under the new one, so no click.
//! - A loop runs at the tempo master's tempo (its pitch moves with it, like a deck without key lock). With the master's
//!   quantize on it starts on the master's next beat, and it stays in phase the way a synced deck does: small errors
//!   are bent in, large ones (the master jumped) are taken by a short crossfade.
//! - Slots 0..63 = 4 banks of 16. The output joins the master before the master effects and the limiter. With an
//!   external mixer (XDJ-AZ) it plays on the channel whose pad was pressed.
use std::path::Path;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::core::MAX_BLOCK;
use crate::dsp::{fader_gain, Smooth};
use crate::interp::{SincTable, MAX_TAPS};

pub const BANKS: usize = 4;
pub const BANK_SLOTS: usize = 16;
pub const SLOTS: usize = BANKS * BANK_SLOTS;
/// "No deck" / "every slot" in commands.
pub const NONE: u8 = 255;
/// Fade when a voice is stopped, restarted or moved (s), and the short rise at a start.
const FADE_S: f64 = 0.004;
const RISE_S: f64 = 0.0005;
/// Sounds at once; beyond `SOUNDING` the oldest is let go.
const VOICES: usize = 64;
const SOUNDING: usize = 32;
/// Frames of audio a loop keeps on both sides of its seam (the interpolation reads around the playhead).
const GUARD: usize = 256;
/// Fastest and slowest a loop is played.
const RATE: (f64, f64) = (0.25, 4.0);
/// A press this soon after a beat (beats) still counts as on it: the loop comes in at once, in phase.
const LATE: f64 = 0.1;
/// Longest sound (s), and most audio in all slots together (bytes).
pub const MAX_SECONDS: f64 = 600.0;
pub const MAX_BYTES: usize = 768 << 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SampleMode {
    /// Plays to its end; a press starts it again.
    #[default]
    OneShot,
    /// Plays while the pad is held.
    Hold,
    /// Goes round at the master's tempo; a press starts, the next one stops.
    Loop,
}

/// One slot's sound, ready to play.
pub struct SampleAudio {
    /// Interleaved stereo at the engine's rate.
    pub samples: Vec<f32>,
    pub frames: usize,
    pub sample_rate: u32,
    /// Loop length in beats (0 = its own tempo) and frames (0 = too short to loop).
    pub beats: f64,
    pub loop_frames: usize,
    /// The audio around the loop's seam: 2 × GUARD frames before it, 2 × GUARD after.
    seam: Vec<f32>,
    wired: bool,
}

impl Drop for SampleAudio {
    fn drop(&mut self) {
        if self.wired {
            crate::resident::release(&self.samples);
        }
    }
}

/// A whole number of beats at a dance tempo: what a cut loop almost always is. 85–170 BPM is one octave, so exactly
/// one power of two fits; ½ and ×2 are a click in the app.
pub fn guess_beats(seconds: f64) -> f64 {
    if !(seconds > 0.0) {
        return 0.0;
    }
    let mut b = 1.0 / 4.0;
    while b < 512.0 && b * 60.0 / seconds < 85.0 {
        b *= 2.0;
    }
    b
}

impl SampleAudio {
    /// `bpm`: the track's own tempo when known. `beats`: the loop's length, else worked out.
    pub fn new(mut samples: Vec<f32>, sample_rate: u32, bpm: Option<f64>, beats: Option<f64>) -> SampleAudio {
        samples.truncate(samples.len() & !1);
        let frames = samples.len() / 2;
        let sr = sample_rate as f64;
        let bpm = bpm.filter(|b| b.is_finite() && (20.0..=400.0).contains(b));
        let secs = frames as f64 / sr;
        let mut loop_frames = frames;
        let beats = match (beats.filter(|b| b.is_finite() && *b >= 0.0), bpm) {
            (Some(b), _) => b,
            (None, Some(bpm)) => {
                // A piece of a track: whole beats if it is that already, else whole bars from its start.
                let b = secs * bpm / 60.0;
                let whole = b.round().max(1.0);
                if (b - whole).abs() < 0.05 {
                    whole
                } else {
                    let bars = (b / 4.0).floor() * 4.0;
                    let b = if bars >= 4.0 { bars } else { b.floor().max(0.0) };
                    if b > 0.0 {
                        loop_frames = ((b * 60.0 / bpm * sr).round() as usize).min(frames);
                    }
                    b
                }
            }
            (None, None) => guess_beats(secs),
        };
        if loop_frames < 4 * GUARD {
            loop_frames = 0;
        }
        let mut seam = Vec::new();
        if loop_frames > 0 {
            let l = loop_frames;
            seam.extend_from_slice(&samples[2 * (l - 2 * GUARD)..2 * l]);
            seam.extend_from_slice(&samples[..4 * GUARD]);
            // Ends that don't meet would click on every pass: a millisecond down and up again. Ends that do are left alone.
            let jump = |k: usize| (samples[2 * (l - 1) + k] - samples[k]).abs();
            let near = |k: usize| (0..32).map(|i| (samples[2 * (i + 1) + k] - samples[2 * i + k]).abs()).chain((l - 33..l - 1).map(|i| (samples[2 * (i + 1) + k] - samples[2 * i + k]).abs())).fold(0.0, f32::max);
            if (0..2).any(|k| jump(k) > 0.02 + 2.0 * near(k)) {
                let m = ((0.001 * sr) as usize).clamp(8, GUARD);
                for i in 0..m {
                    let g = (i as f32 + 0.5) / m as f32;
                    for f in [2 * GUARD - 1 - i, 2 * GUARD + i] {
                        seam[2 * f] *= g;
                        seam[2 * f + 1] *= g;
                    }
                }
            }
        }
        let wired = crate::resident::hold(&samples);
        SampleAudio { samples, frames, sample_rate, beats, loop_frames, seam, wired }
    }

    pub fn bytes(&self) -> usize {
        self.samples.len() * 4
    }

    /// Decode (read only), convert and prepare.
    pub fn load(path: &Path, sample_rate: u32, bpm: Option<f64>, beats: Option<f64>) -> Result<SampleAudio, String> {
        let d = crate::track::decode_file(path)?;
        if d.samples.len() < 2 {
            return Err("no sound in this file".into());
        }
        if d.samples.len() as f64 / 2.0 / d.sample_rate as f64 > MAX_SECONDS {
            return Err(format!("longer than {:.0} minutes: load it on a deck", MAX_SECONDS / 60.0));
        }
        let s = if d.sample_rate == sample_rate { d.samples } else { crate::track::resample_stereo_parallel(&d.samples, d.sample_rate, sample_rate)? };
        Ok(SampleAudio::new(s, sample_rate, bpm, beats))
    }

    /// Loudest sample per bin, 0..1: the little picture on a pad.
    pub fn peaks(&self, bins: usize) -> Vec<f32> {
        (0..bins)
            .map(|b| {
                let at = |b: usize| 2 * (b * self.frames / bins.max(1));
                self.samples[at(b)..at(b + 1)].iter().fold(0f32, |a, x| a.max(x.abs())).min(1.0)
            })
            .collect()
    }

    #[inline]
    fn read(&self, t: &SincTable, pos: f64, rate: f64, round: bool, looped: bool, w: &mut [f32]) -> [f32; 2] {
        let l = self.loop_frames;
        let (buf, frames, p): (&[f32], usize, f64) = if looped && pos >= (l - GUARD) as f64 {
            (&self.seam, 4 * GUARD, pos - (l - 2 * GUARD) as f64)
        } else if looped && round && pos < GUARD as f64 {
            (&self.seam, 4 * GUARD, pos + 2.0 * GUARD as f64)
        } else {
            (&self.samples, self.frames, pos)
        };
        if rate == 1.0 && p.fract() == 0.0 {
            let i = p as usize;
            return if i < frames { [buf[2 * i], buf[2 * i + 1]] } else { [0.0; 2] };
        }
        crate::interp::read(t, buf, frames, p, rate, w)
    }
}

// ------------------------------------------------------------------ keeper (non-real-time)

static KEEP: Mutex<Vec<Arc<SampleAudio>>> = Mutex::new(Vec::new());

/// Hold a reference to a sound that goes to the audio thread, so that one never frees it. Also frees those nobody
/// else has any more. Off the audio thread only.
pub fn keep(a: &Arc<SampleAudio>) {
    sweep_keep();
    let mut k = KEEP.lock().unwrap_or_else(|e| e.into_inner());
    if !k.iter().any(|s| Arc::ptr_eq(s, a)) {
        k.push(a.clone());
    }
}

pub fn sweep_keep() {
    let Ok(mut k) = KEEP.try_lock() else { return };
    if k.iter().all(|s| Arc::strong_count(s) > 1) {
        return;
    }
    let (dead, live): (Vec<_>, Vec<_>) = std::mem::take(&mut *k).into_iter().partition(|s| Arc::strong_count(s) == 1);
    *k = live;
    drop(k);
    drop(dead);
}

// ------------------------------------------------------------------ audio thread

/// The master deck's beat at the start of a block.
#[derive(Clone, Copy, Debug)]
pub struct BeatNow {
    pub beat: f64,
    /// Beats per output frame at its set tempo.
    pub bpf: f64,
    /// It plays steadily (not stopped, scratched, braking or in reverse): there is a phase to follow.
    pub steady: bool,
    pub quantize: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SamplerSnap {
    pub bank: u8,
    pub volume: f64,
    pub cue: bool,
    /// One bit per slot: has a sound, is sounding, waits for the beat.
    pub loaded: u64,
    pub playing: u64,
    pub waiting: u64,
    /// How far each slot's newest voice is (0..1).
    pub progress: [[f32; BANK_SLOTS]; BANKS],
}

/// The slot under pad `index` of controller deck `deck`: decks 1 and 3 have slots 1–8 of the bank, 2 and 4 have 9–16, so
/// two decks' pads reach all sixteen without changing pages.
pub fn pad_slot(bank: u8, deck: u8, index: u8) -> u8 {
    (bank as usize % BANKS * BANK_SLOTS + (deck as usize % 2 * 8 + index as usize) % BANK_SLOTS) as u8
}

/// A pad's light: on with a sound in it, blinking while it plays, faster while it waits for the beat.
pub fn pad_light(s: &crate::state::Snapshot, slot: u8) -> bool {
    let (bit, m) = (1u64 << (slot as u32 % 64), &s.sampler);
    if m.waiting & bit != 0 {
        (s.time * 12.0) as u64 % 2 == 0
    } else if m.playing & bit != 0 {
        (s.time * 4.0) as u64 % 2 == 0
    } else {
        m.loaded & bit != 0
    }
}

struct Slot {
    audio: Option<Arc<SampleAudio>>,
    mode: SampleMode,
    level: f64,
    /// A loop waiting for the master's beat with this number, and the channel its pad is on.
    wait: Option<(f64, u8)>,
}

struct Voice {
    audio: Arc<SampleAudio>,
    slot: u8,
    chan: u8,
    mode: SampleMode,
    age: u64,
    /// Frames before it starts (inside this block).
    delay: usize,
    pos: f64,
    round: bool,
    rate: f64,
    /// ½ / ×2 against the master, and the beats between its phase and the master's.
    mult: f64,
    offset: f64,
    env: f32,
    step: f32,
    level: Smooth,
}

pub struct Sampler {
    sr: f64,
    slots: [Slot; SLOTS],
    voices: [Option<Voice>; VOICES],
    pub bank: u8,
    volume: f64,
    volume_s: Smooth,
    pub cue: bool,
    cue_s: Smooth,
    count: u64,
    table: Arc<SincTable>,
    w: Vec<f32>,
    one: Vec<f32>,
    bus: Vec<f32>,
    /// Per frame: the sampler's level, and its headphone switch.
    gains: Vec<f32>,
    cues: Vec<f32>,
    /// Channels that carried a sample in the last block (external mixer).
    pub on_channel: [bool; crate::command::DECKS],
}

impl Sampler {
    pub fn new(sample_rate: u32) -> Sampler {
        let sr = sample_rate as f32;
        Sampler {
            sr: sample_rate as f64,
            slots: std::array::from_fn(|_| Slot { audio: None, mode: SampleMode::OneShot, level: 1.0, wait: None }),
            voices: std::array::from_fn(|_| None),
            bank: 0,
            volume: 1.0,
            volume_s: Smooth::new(1.0, sr, 8.0),
            cue: false,
            cue_s: Smooth::new(0.0, sr, 8.0),
            count: 0,
            table: SincTable::get(),
            w: vec![0.0; MAX_TAPS],
            one: vec![0.0; 2 * MAX_BLOCK],
            bus: vec![0.0; 2 * MAX_BLOCK],
            gains: vec![0.0; MAX_BLOCK],
            cues: vec![0.0; MAX_BLOCK],
            on_channel: [false; crate::command::DECKS],
        }
    }

    /// Something sounds or waits.
    pub fn active(&self) -> bool {
        self.voices.iter().any(|v| v.is_some()) || self.slots.iter().any(|s| s.wait.is_some())
    }

    /// Put a sound into a slot (None empties it). What it was playing fades out.
    pub fn set(&mut self, slot: usize, audio: Option<Arc<SampleAudio>>, mode: SampleMode, level: f64) {
        self.stop(slot);
        let s = &mut self.slots[slot];
        s.audio = audio; // (the old one: `keep` has another reference, nothing is freed here)
        s.mode = mode;
        s.level = level.clamp(0.0, 1.0);
    }

    pub fn set_mode(&mut self, slot: usize, mode: SampleMode) {
        if self.slots[slot].mode != mode {
            self.stop(slot);
            self.slots[slot].mode = mode;
        }
    }

    pub fn set_level(&mut self, slot: usize, v: f64) {
        self.slots[slot].level = v.clamp(0.0, 1.0);
        let g = fader_gain(v);
        for v in self.voices.iter_mut().flatten().filter(|v| v.slot as usize == slot) {
            v.level.set(g);
        }
    }

    pub fn set_volume(&mut self, v: f64) {
        self.volume = v.clamp(0.0, 1.0);
        self.volume_s.set(fader_gain(v));
    }

    pub fn set_cue(&mut self, on: bool) {
        self.cue = on;
        self.cue_s.set(on as u8 as f32);
    }

    fn fade(&self) -> f32 {
        (-1.0 / (FADE_S * self.sr)) as f32
    }

    pub fn stop(&mut self, slot: usize) {
        self.slots[slot].wait = None;
        let step = self.fade();
        for v in self.voices.iter_mut() {
            if v.as_ref().is_some_and(|v| v.slot as usize == slot && v.delay > 0) {
                *v = None; // not begun
            } else if let Some(v) = v.as_mut().filter(|v| v.slot as usize == slot) {
                v.step = step;
            }
        }
    }

    pub fn stop_all(&mut self) {
        (0..SLOTS).for_each(|s| self.stop(s));
    }

    fn sounding(&self, slot: usize) -> bool {
        self.voices.iter().flatten().any(|v| v.slot as usize == slot && v.step >= 0.0)
    }

    /// A pad goes down or up. `chan`: the deck whose pad it is.
    pub fn pad(&mut self, slot: usize, down: bool, chan: u8, now: Option<BeatNow>) {
        let s = &self.slots[slot];
        if !down {
            if s.mode == SampleMode::Hold {
                self.stop(slot);
            }
            return;
        }
        if s.audio.is_none() {
            return;
        }
        if s.mode != SampleMode::Loop {
            self.stop(slot);
            self.start(slot, chan, 0, 0.0, None);
            return;
        }
        if s.wait.is_some() || self.sounding(slot) {
            self.stop(slot);
            return;
        }
        match now.filter(|b| b.steady && b.quantize) {
            Some(b) => {
                let late = b.beat - b.beat.floor();
                if late < LATE {
                    self.start(slot, chan, 0, late, now);
                } else {
                    self.slots[slot].wait = Some((b.beat.floor() + 1.0, chan));
                }
            }
            None => self.start(slot, chan, 0, 0.0, now),
        }
    }

    /// Start a voice `delay` frames into the next block, `beats` of the master's into the loop.
    fn start(&mut self, slot: usize, chan: u8, delay: usize, beats: f64, now: Option<BeatNow>) {
        let s = &self.slots[slot];
        let Some(a) = s.audio.clone() else { return };
        let looped = s.mode == SampleMode::Loop && a.loop_frames > 0;
        let (level, mode) = (s.level, if looped { SampleMode::Loop } else if s.mode == SampleMode::Loop { SampleMode::OneShot } else { s.mode });
        let mut v = Voice {
            audio: a,
            slot: slot as u8,
            chan,
            mode,
            age: self.count,
            delay,
            pos: 0.0,
            round: false,
            rate: 1.0,
            mult: 1.0,
            offset: 0.0,
            env: 0.0,
            step: (1.0 / (RISE_S * self.sr)) as f32,
            level: Smooth::new(fader_gain(level), self.sr as f32, 8.0),
        };
        if let (true, Some(b)) = (looped, now) {
            v.tempo(b.bpf);
            let l = v.audio.loop_frames as f64;
            if v.audio.beats > 0.0 {
                v.pos = (beats * v.mult * l / v.audio.beats).rem_euclid(l);
                if !b.quantize {
                    v.offset = b.beat * v.mult; // it starts where it is pressed, and keeps that place
                }
            }
        }
        self.count += 1;
        let step = self.fade();
        let live = self.voices.iter().flatten().filter(|v| v.step >= 0.0).count();
        if live >= SOUNDING {
            if let Some(o) = self.voices.iter_mut().flatten().filter(|v| v.step >= 0.0).min_by_key(|v| v.age) {
                o.step = step;
            }
        }
        if let Some(free) = self.voices.iter_mut().find(|v| v.is_none()) {
            *free = Some(v);
        } else if let Some(o) = self.voices.iter_mut().min_by(|a, b| {
            let e = |v: &Option<Voice>| v.as_ref().map_or(0.0, |v| v.env);
            e(a).total_cmp(&e(b))
        }) {
            *o = Some(v); // (64 at once, each fading within 4 ms: the quietest)
        }
    }

    /// Render `n` frames. True: `out()` and, with an external mixer, `channels` have something in them.
    pub fn render(&mut self, n: usize, now: Option<BeatNow>, mut channels: Option<&mut [Vec<f32>; crate::command::DECKS]>, home: usize) -> bool {
        self.on_channel = [false; crate::command::DECKS];
        for s in 0..SLOTS {
            let Some((target, chan)) = self.slots[s].wait else { continue };
            let Some(b) = now.filter(|b| b.steady) else {
                self.slots[s].wait = None; // the master stopped: nothing to wait for
                self.start(s, chan, 0, 0.0, now);
                continue;
            };
            // (The master jumped: its next beat from here.)
            let target = if target - b.beat > 1.0 || b.beat - target > 0.5 { b.beat.ceil() } else { target };
            let delay = ((target - b.beat) / b.bpf.max(1e-12)).max(0.0).round() as usize;
            if delay < n {
                self.slots[s].wait = None;
                self.start(s, chan, delay, 0.0, now);
            } else {
                self.slots[s].wait = Some((target, chan));
            }
        }
        self.volume_s.fill(&mut self.gains[..n]);
        self.cue_s.fill(&mut self.cues[..n]);
        if self.voices.iter().all(|v| v.is_none()) {
            return false;
        }
        self.bus[..2 * n].fill(0.0);
        for i in 0..VOICES {
            let Some(mut v) = self.voices[i].take() else { continue };
            if let Some(b) = now.filter(|_| v.mode == SampleMode::Loop && v.step >= 0.0) {
                if let Some(pos) = v.follow(b, self.sr) {
                    // The master jumped: go on at the new place, the old one fades out under it.
                    let mut old = Voice { audio: v.audio.clone(), level: Smooth::new(v.level.value, self.sr as f32, 8.0), step: self.fade(), ..v };
                    old.delay = 0;
                    if let Some(free) = (0..VOICES).find(|&k| k != i && self.voices[k].is_none()) {
                        // (One that lands behind this index is rendered from the next block on: mix it now.)
                        let on = old.render(&self.table, &mut self.w, &mut self.one[..2 * n]);
                        self.mix(&old, n, &mut channels, home);
                        if on {
                            self.later(free, old, i);
                        }
                    }
                    v.pos = pos;
                    v.round = true;
                    v.env = 0.0;
                    v.step = -self.fade();
                }
            }
            let on = v.render(&self.table, &mut self.w, &mut self.one[..2 * n]);
            self.mix(&v, n, &mut channels, home);
            if on {
                self.voices[i] = Some(v);
            }
        }
        true
    }

    /// Keep a fading voice for the next block. In a slot this block has yet to reach it would be played twice.
    fn later(&mut self, free: usize, v: Voice, now_at: usize) {
        if free < now_at {
            self.voices[free] = Some(v);
        } else if let Some(k) = (0..now_at).find(|&k| self.voices[k].is_none()) {
            self.voices[k] = Some(v);
        } else {
            let mut v = v;
            v.delay = usize::MAX; // skipped once, see `Voice::render`
            self.voices[free] = Some(v);
        }
    }

    fn mix(&mut self, v: &Voice, n: usize, channels: &mut Option<&mut [Vec<f32>; crate::command::DECKS]>, home: usize) {
        let one = &self.one[..2 * n];
        crate::simd::add(&mut self.bus[..2 * n], one);
        if let Some(ch) = channels.as_deref_mut() {
            let c = if (v.chan as usize) < crate::command::DECKS { v.chan as usize } else { home };
            self.on_channel[c] = true;
            crate::simd::gain_add(&mut ch[c][..2 * n], one, &self.gains[..n]);
        }
    }

    /// Add this block to the master and cue buses (after `render` returned true).
    pub fn add_to(&mut self, master: &mut [f32], cue: &mut [f32]) {
        let n = master.len() / 2;
        crate::simd::gain_add(master, &self.bus[..2 * n], &self.gains[..n]);
        if self.cues[..n].iter().any(|&g| g != 0.0) {
            crate::simd::gain_add(cue, &self.bus[..2 * n], &self.cues[..n]);
        }
    }

    pub fn snap(&self) -> SamplerSnap {
        let mut s = SamplerSnap { bank: self.bank, volume: self.volume, cue: self.cue, ..Default::default() };
        for (i, slot) in self.slots.iter().enumerate() {
            s.loaded |= (slot.audio.is_some() as u64) << i;
            s.waiting |= (slot.wait.is_some() as u64) << i;
        }
        for v in self.voices.iter().flatten().filter(|v| v.step >= 0.0) {
            let i = v.slot as usize;
            s.playing |= 1 << i;
            let len = if v.mode == SampleMode::Loop { v.audio.loop_frames } else { v.audio.frames };
            s.progress[i / BANK_SLOTS][i % BANK_SLOTS] = (v.pos / len.max(1) as f64) as f32;
        }
        s
    }
}

impl Voice {
    /// Speed for the master's tempo, at ½ or ×2 where that is nearer the loop's own.
    fn tempo(&mut self, bpf: f64) {
        if self.audio.beats <= 0.0 {
            return;
        }
        let r = bpf * self.audio.loop_frames as f64 / self.audio.beats;
        if !(r > 0.0) || !r.is_finite() {
            return;
        }
        if !(0.65..=1.55).contains(&(r * self.mult)) {
            self.mult = 2f64.powi((-r.log2()).round().clamp(-3.0, 3.0) as i32);
        }
        self.rate = (r * self.mult).clamp(RATE.0, RATE.1);
    }

    /// Tempo and phase for the next `n` frames. Some(position): too far off to bend, go there.
    fn follow(&mut self, b: BeatNow, sr: f64) -> Option<f64> {
        if self.audio.beats <= 0.0 {
            return None;
        }
        let was = self.mult;
        self.tempo(b.bpf);
        if was != self.mult {
            self.offset *= self.mult / was;
        }
        if !b.steady || self.delay > 0 {
            return None;
        }
        let per = self.audio.loop_frames as f64 / self.audio.beats; // frames of the loop per beat
        let w = self.mult.min(1.0).min(self.audio.beats);
        let e = self.pos / per - (b.beat * self.mult - self.offset);
        let e = e - w * (e / w).round();
        let secs = e * per / (self.rate * sr);
        if secs.abs() > crate::core::SYNC_REALIGN_S {
            return Some((self.pos - e * per).rem_euclid(self.audio.loop_frames as f64));
        }
        self.rate *= 1.0 - (secs / crate::core::SYNC_TAU_P).clamp(-crate::core::SYNC_U_MAX, crate::core::SYNC_U_MAX);
        None
    }

    /// Fills `out`; false when it is over.
    fn render(&mut self, t: &SincTable, w: &mut [f32], out: &mut [f32]) -> bool {
        out.fill(0.0);
        if self.delay == usize::MAX {
            self.delay = 0;
            return true;
        }
        let looped = self.mode == SampleMode::Loop;
        let end = if looped { self.audio.loop_frames } else { self.audio.frames } as f64;
        let n = out.len() / 2;
        let from = self.delay.min(n);
        self.delay -= from;
        for o in out[2 * from..].chunks_exact_mut(2) {
            if self.pos >= end {
                if !looped {
                    return false;
                }
                self.pos -= end;
                self.round = true;
            }
            self.env = (self.env + self.step).min(1.0);
            if self.env <= 0.0 {
                return false;
            }
            let g = self.env * self.level.next();
            let x = self.audio.read(t, self.pos, self.rate, self.round, looped, w);
            o[0] = x[0] * g;
            o[1] = x[1] * g;
            self.pos += self.rate;
        }
        true
    }
}

// ------------------------------------------------------------------ captures

/// Frames of blend that make a captured loop meet itself (s).
const BLEND_S: f64 = 0.003;

/// The frames [from, to) of `track` as a loop: its last 3 ms turn into what comes before its start, so the end runs into
/// the start as smoothly as the track does, and the first beat stays untouched. `gain`: the deck's automatic gain.
pub fn cut_loop(track: &[f32], sr: u32, from: usize, to: usize, gain: f32) -> Vec<f32> {
    let frames = track.len() / 2;
    let (from, to) = (from.min(frames), to.min(frames));
    if to <= from {
        return Vec::new();
    }
    let mut v: Vec<f32> = track[2 * from..2 * to].iter().map(|x| x * gain).collect();
    let n = to - from;
    let m = ((BLEND_S * sr as f64) as usize).min(n / 4);
    for i in 0..m {
        let w = (i + 1) as f32 / m as f32;
        let pre = (from + i).checked_sub(m);
        for k in 0..2 {
            let p = pre.map_or(0.0, |f| track[2 * f + k] * gain);
            let o = &mut v[2 * (n - m + i) + k];
            *o = *o * (1.0 - w) + p * w;
        }
    }
    v
}

/// A 32-bit float stereo WAV, never over an existing file.
pub fn write_wav(path: &Path, samples: &[f32], sr: u32) -> std::io::Result<()> {
    use std::io::Write;
    let data = (samples.len() * 4) as u32;
    let mut b = Vec::with_capacity(samples.len() * 4 + 58);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(50 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&18u32.to_le_bytes());
    b.extend_from_slice(&3u16.to_le_bytes()); // IEEE float
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&sr.to_le_bytes());
    b.extend_from_slice(&(sr * 8).to_le_bytes());
    b.extend_from_slice(&8u16.to_le_bytes());
    b.extend_from_slice(&32u16.to_le_bytes());
    b.extend_from_slice(&0u16.to_le_bytes());
    b.extend_from_slice(b"fact");
    b.extend_from_slice(&4u32.to_le_bytes());
    b.extend_from_slice(&(samples.len() as u32 / 2).to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    samples.iter().for_each(|x| b.extend_from_slice(&x.to_le_bytes()));
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    f.write_all(&b)?;
    f.sync_all()
}
