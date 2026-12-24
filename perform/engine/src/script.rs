//! Deterministic offline renders of scripted actions: the Perform half of the XDJ-AZ fidelity
//! rig (perform/FIDELITY.md). A script loads test signals or files onto the decks, fires
//! timestamped commands and jog gestures at exact sample positions, and renders the master plus
//! each deck's own output (what an external mixer receives) to 32-bit float WAVs. Same script,
//! same output, bit for bit: no device, no threads in the render, no clocks.
//!
//! Not real-time code: runs on the caller's thread.

use std::path::Path;
use std::sync::Arc;

use serde::Deserialize;

use crate::command::{Command, JogMode};
use crate::core::{Core, Msg};
use crate::deck::{JOG_SECONDS_PER_REV, JOG_TICKS_PER_REV};
use crate::track::{load_track, Track};

#[derive(Debug, Clone, Deserialize)]
pub struct Script {
    #[serde(default = "default_sr")]
    pub sample_rate: u32,
    pub duration: f64,
    /// Render with the old Hermite resampler (A/B against the new one).
    #[serde(default)]
    pub legacy_resampler: bool,
    #[serde(default)]
    pub decks: Vec<DeckSource>,
    #[serde(default)]
    pub events: Vec<Event>,
    /// Neutral mixer (unity master/headphones, master only in the headphones). Default true.
    #[serde(default = "yes")]
    pub unity_mixer: bool,
    /// [audit] Put the master's look-ahead limiter in the path, as a real output has it. Default false.
    #[serde(default)]
    pub output_limiter: bool,
}

fn default_sr() -> u32 {
    44100 // the XDJ-AZ's rate
}
fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
pub struct DeckSource {
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub signal: Option<Signal>,
    #[serde(default)]
    pub bpm: Option<f64>,
}

/// Test signals (also written to WAV for the AZ's USB stick by `signals::write_set`).
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Signal {
    /// Exponential sine sweep f0 → f1 over `secs`.
    Sweep { f0: f64, f1: f64, secs: f64, #[serde(default = "half")] amp: f64 },
    Tone { freq: f64, secs: f64, #[serde(default = "half")] amp: f64 },
    /// One short click per beat.
    Clicks { bpm: f64, secs: f64, #[serde(default = "half")] amp: f64 },
    /// Seeded white noise.
    Noise { secs: f64, #[serde(default = "half")] amp: f64, #[serde(default)] seed: u64 },
    /// A harmonic-rich tone (sawtooth, band-limited by additive synthesis): shows aliasing clearly.
    Saw { freq: f64, secs: f64, #[serde(default = "half")] amp: f64 },
}

fn half() -> f64 {
    0.5
}

#[derive(Debug, Clone, Deserialize)]
pub struct Event {
    /// Seconds from the start of the render.
    pub t: f64,
    #[serde(default)]
    pub cmd: Option<Command>,
    #[serde(default)]
    pub gesture: Option<Gesture>,
}

/// Hand movements on the jog, expanded to touch + tick messages at `rate_hz` (the controller's
/// report rate; the DJControl MIX sends one CC per tick).
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Gesture {
    /// Touch, throw the platter `revs` (negative = backwards) over `secs`, speeding up steadily,
    /// and let go while it spins (release speed 2·revs/secs rev/s × 1.8 s/rev).
    Backspin {
        deck: u8,
        revs: f64,
        secs: f64,
        #[serde(default = "rate_default")]
        rate_hz: f64,
    },
    /// Back-and-forth "baby" scratch: `cycles` of ±`revs`, each `period` seconds, then let go.
    Scratch {
        deck: u8,
        revs: f64,
        period: f64,
        cycles: u32,
        #[serde(default = "rate_default")]
        rate_hz: f64,
    },
    /// Touch and hold still for `secs`, then let go (tests the touch brake and the release).
    Hold { deck: u8, secs: f64 },
}

fn rate_default() -> f64 {
    1000.0
}

/// A timed command list ready to render (gestures expanded).
fn expand(events: &[Event]) -> Vec<(f64, Command)> {
    let mut out = Vec::new();
    for e in events {
        if let Some(c) = e.cmd {
            out.push((e.t, c));
        }
        if let Some(g) = &e.gesture {
            expand_gesture(e.t, g, &mut out);
        }
    }
    out.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    out
}

fn ticks_along(t0: f64, deck: u8, secs: f64, rate_hz: f64, revs_at: impl Fn(f64) -> f64, out: &mut Vec<(f64, Command)>) {
    let n = (secs * rate_hz).ceil().max(1.0) as usize;
    let mut sent = 0.0f64;
    for k in 1..=n {
        let u = (k as f64 / n as f64).min(1.0);
        let want = (revs_at(u) * JOG_TICKS_PER_REV).round();
        let d = want - sent;
        if d != 0.0 {
            out.push((t0 + u * secs, Command::Jog { deck, delta: d, mode: JogMode::Scratch }));
            sent = want;
        }
    }
}

fn expand_gesture(t: f64, g: &Gesture, out: &mut Vec<(f64, Command)>) {
    match *g {
        Gesture::Backspin { deck, revs, secs, rate_hz } => {
            out.push((t, Command::JogTouch { deck, down: true }));
            // A throw: the hand speeds the platter up steadily (position ∝ u²) and lets go at the
            // end, at full speed (2·revs/secs revolutions per second).
            ticks_along(t, deck, secs, rate_hz, |u| revs * u * u, out);
            out.push((t + secs, Command::JogTouch { deck, down: false }));
        }
        Gesture::Scratch { deck, revs, period, cycles, rate_hz } => {
            out.push((t, Command::JogTouch { deck, down: true }));
            let secs = period * cycles as f64;
            ticks_along(t, deck, secs, rate_hz, |u| {
                let ph = u * cycles as f64;
                revs * 0.5 * (1.0 - (2.0 * std::f64::consts::PI * ph).cos())
            }, out);
            out.push((t + secs + 0.01, Command::JogTouch { deck, down: false }));
        }
        Gesture::Hold { deck, secs } => {
            out.push((t, Command::JogTouch { deck, down: true }));
            out.push((t + secs, Command::JogTouch { deck, down: false }));
        }
    }
}

pub fn synth(sig: &Signal, sr: u32) -> Vec<f32> {
    let sr_f = sr as f64;
    let two_pi = 2.0 * std::f64::consts::PI;
    let mono: Vec<f32> = match *sig {
        Signal::Sweep { f0, f1, secs, amp } => {
            let n = (secs * sr_f) as usize;
            let k = (f1 / f0).ln();
            (0..n)
                .map(|i| {
                    let t = i as f64 / sr_f;
                    let ph = two_pi * f0 * secs / k * ((t / secs * k).exp() - 1.0);
                    // 5 ms fades at both ends.
                    let e = (t / 0.005).min((secs - t) / 0.005).clamp(0.0, 1.0);
                    (amp * e * ph.sin()) as f32
                })
                .collect()
        }
        Signal::Tone { freq, secs, amp } => {
            let n = (secs * sr_f) as usize;
            (0..n).map(|i| (amp * (two_pi * freq * i as f64 / sr_f).sin()) as f32).collect()
        }
        Signal::Saw { freq, secs, amp } => {
            let n = (secs * sr_f) as usize;
            let harmonics = ((sr_f / 2.0 * 0.95) / freq).floor() as usize;
            (0..n)
                .map(|i| {
                    let t = i as f64 / sr_f;
                    let mut v = 0.0;
                    for h in 1..=harmonics {
                        v += (two_pi * freq * h as f64 * t).sin() / h as f64;
                    }
                    (amp * v * 2.0 / std::f64::consts::PI) as f32
                })
                .collect()
        }
        Signal::Clicks { bpm, secs, amp } => {
            let n = (secs * sr_f) as usize;
            let mut v = vec![0f32; n];
            let beat = 60.0 / bpm * sr_f;
            let mut b = 0.0;
            while (b as usize) < n {
                let i0 = b as usize;
                for k in 0..((0.004 * sr_f) as usize) {
                    if i0 + k < n {
                        let env = (-(k as f64) / (0.0008 * sr_f)).exp();
                        v[i0 + k] = (amp * env * (two_pi * 1000.0 * k as f64 / sr_f).sin()) as f32;
                    }
                }
                b += beat;
            }
            v
        }
        Signal::Noise { secs, amp, seed } => {
            let n = (secs * sr_f) as usize;
            let mut x = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) | 1;
            (0..n)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    let u = (x >> 11) as f64 / (1u64 << 53) as f64;
                    (amp * (2.0 * u - 1.0)) as f32
                })
                .collect()
        }
    };
    let mut st = Vec::with_capacity(mono.len() * 2);
    for s in mono {
        st.push(s);
        st.push(s);
    }
    st
}

pub struct Rendered {
    pub sample_rate: u32,
    pub master: Vec<f32>,
    pub decks: [Vec<f32>; 2],
    /// CPU seconds spent in `Core::render` (whole render).
    pub render_secs: f64,
    /// (seconds, deck A platter speed, deck B platter speed) after each rendered chunk.
    pub speed: Vec<(f64, f64, f64)>,
}

/// Render a script. Commands land on the exact sample of their timestamp.
pub fn render(script: &Script) -> Result<Rendered, String> {
    let sr = script.sample_rate;
    let (mut core, mut h) = Core::new(sr);
    core.set_measure(false);
    core.set_legacy_resampler(script.legacy_resampler);
    if script.output_limiter {
        core.set_output_limiter(true);
    }
    if script.unity_mixer {
        for c in [
            Command::MasterVolume { value: 1.0 },
            Command::HeadphoneVolume { value: 1.0 },
            Command::CueMix { value: 1.0 },
            Command::Crossfader { value: 0.5 },
        ] {
            h.command(c)?;
        }
    }
    for (i, d) in script.decks.iter().enumerate().take(2) {
        let track = if let Some(f) = &d.file {
            load_track(Path::new(f), sr, d.bpm)?
        } else if let Some(s) = &d.signal {
            Track::from_samples(synth(s, sr), sr, d.bpm)
        } else {
            continue;
        };
        h.send(Msg::Load { deck: i as u8, track: Arc::new(track), gen: i as u64 + 1 })?;
    }
    let total = (script.duration * sr as f64).round() as usize;
    let mut master = vec![0f32; 2 * total];
    let mut da = vec![0f32; 2 * total];
    let mut db = vec![0f32; 2 * total];
    let events = expand(&script.events);
    let mut next = 0;
    let mut at = 0usize;
    let mut cpu = 0.0;
    let mut speed = Vec::with_capacity(total / 64 + 1);
    const BLOCK: usize = 64;
    while at < total {
        while next < events.len() && ((events[next].0 * sr as f64).round() as usize) <= at {
            h.command(events[next].1)?;
            next += 1;
        }
        let ev_at = events.get(next).map(|e| (e.0 * sr as f64).round() as usize).unwrap_or(usize::MAX);
        let end = total.min(at + BLOCK).min(ev_at.max(at + 1));
        let t0 = std::time::Instant::now();
        core.render_with_stems(
            &mut master[2 * at..2 * end],
            Some(&mut [&mut da[2 * at..2 * end], &mut db[2 * at..2 * end]]),
        );
        cpu += t0.elapsed().as_secs_f64();
        h.collect_garbage();
        at = end;
        speed.push((at as f64 / sr as f64, core.decks[0].vel, core.decks[1].vel));
    }
    Ok(Rendered { sample_rate: sr, master, decks: [da, db], render_secs: cpu, speed })
}

/// Write interleaved stereo f32 as a 32-bit float WAV.
pub fn write_wav_f32(path: &Path, samples: &[f32], sr: u32) -> std::io::Result<()> {
    let data_len = (samples.len() * 4) as u32;
    let mut b = Vec::with_capacity(44 + data_len as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&3u16.to_le_bytes()); // IEEE float
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&sr.to_le_bytes());
    b.extend_from_slice(&(sr * 8).to_le_bytes());
    b.extend_from_slice(&8u16.to_le_bytes());
    b.extend_from_slice(&32u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        b.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(path, b)
}

/// Write interleaved stereo as 24-bit PCM WAV (for the AZ's USB stick: rekordbox-analysable).
pub fn write_wav_24(path: &Path, samples: &[f32], sr: u32) -> std::io::Result<()> {
    let data_len = (samples.len() * 3) as u32;
    let mut b = Vec::with_capacity(44 + data_len as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&sr.to_le_bytes());
    b.extend_from_slice(&(sr * 6).to_le_bytes());
    b.extend_from_slice(&6u16.to_le_bytes());
    b.extend_from_slice(&24u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        let v = (s.clamp(-1.0, 1.0) as f64 * 8_388_607.0).round() as i32;
        b.extend_from_slice(&v.to_le_bytes()[..3]);
    }
    std::fs::write(path, b)
}

/// Seconds of audio one jog revolution moves (re-exported for scripts' arithmetic).
pub const SECONDS_PER_REV: f64 = JOG_SECONDS_PER_REV;
