//! Virtual controller harness: scripted MIDI input, recorded output, assertions. Shared by every
//! controller map (Hercules DJControl MIX, XDJ-AZ, DDJ maps from rekordbox CSVs) so a map can be
//! tested, and a bug reproduced, without the hardware.
//!
//! - [`Script`]: timed MIDI input. Parse it from a capture (`"  12.345 MIDI 90 1F 7F"` lines, as
//!   written by `perform_xdjaz`'s `xdjaz_listen` example) or build it in code.
//! - [`MidiPort`]: where input goes and output comes from. Implemented for the engine's own MIDI
//!   path (`Engine::midi_in` / `take_midi_out`, the DJControl map) and for a virtual XDJ-AZ
//!   (`Engine::start_virtual_xdjaz` + `perform_xdjaz::sim`).
//! - [`LedState`]: folds output bytes into (status, note) → value, to assert on LEDs.
//!
//! - [`units`]: virtual DDJ-FLX10, XDJ-AZ and DDJ-FLX4, byte by byte from documents, and [`booth`]:
//!   a whole set played on one of them by physical actions, offline.
//!
//! Playback is in real time (the engine's threads run as in the app), or as fast as possible with
//! `Script::play(.., realtime = false)` when only the mapping matters.

pub mod booth;
pub mod units;

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// One timed input message.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub at: Duration,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Script {
    pub steps: Vec<Step>,
}

impl Script {
    pub fn new() -> Script {
        Script::default()
    }

    /// Add a message `at` seconds from the start.
    pub fn at(mut self, secs: f64, bytes: &[u8]) -> Script {
        self.steps.push(Step { at: Duration::from_secs_f64(secs), bytes: bytes.to_vec() });
        self
    }

    /// Parse capture lines `"<seconds> MIDI <hex bytes>"`; other lines (HID, notes) are skipped.
    /// Times are made relative to the first message from `from` seconds on.
    pub fn from_capture(text: &str, from: f64, to: f64) -> Script {
        let mut steps = Vec::new();
        let mut t0 = None;
        for line in text.lines() {
            let mut it = line.split_whitespace();
            let (Some(t), Some("MIDI")) = (it.next().and_then(|t| t.parse::<f64>().ok()), it.next()) else {
                continue;
            };
            if t < from || t > to {
                continue;
            }
            let bytes: Vec<u8> = it.filter_map(|h| u8::from_str_radix(h, 16).ok()).collect();
            if bytes.is_empty() || bytes[0] == 0xF0 {
                continue;
            }
            let base = *t0.get_or_insert(t);
            steps.push(Step { at: Duration::from_secs_f64(t - base), bytes });
        }
        Script { steps }
    }

    pub fn duration(&self) -> Duration {
        self.steps.last().map(|s| s.at).unwrap_or_default()
    }

    /// Send every step to `port`, in real time or back to back. Calls `each` after each step.
    pub fn play(&self, port: &mut dyn MidiPort, realtime: bool, mut each: impl FnMut(&Step)) {
        let start = Instant::now();
        for s in &self.steps {
            if realtime {
                let due = start + s.at;
                let now = Instant::now();
                if due > now {
                    std::thread::sleep(due - now);
                }
            }
            port.send(&s.bytes);
            each(s);
        }
    }
}

/// A controller's MIDI as the engine sees it.
pub trait MidiPort {
    /// Bytes "from the controller".
    fn send(&mut self, bytes: &[u8]);
    /// Bytes the engine sent to the controller since the last call (LEDs).
    fn take_output(&mut self) -> Vec<u8>;
}

/// The engine's own MIDI path (DJControl MIX map; any map behind `Engine::midi_in`).
pub struct EngineMidi<'a>(pub &'a crate::Engine);

impl MidiPort for EngineMidi<'_> {
    fn send(&mut self, bytes: &[u8]) {
        self.0.midi_in(bytes);
    }
    fn take_output(&mut self) -> Vec<u8> {
        self.0.take_midi_out()
    }
}

/// A virtual XDJ-AZ attached with `Engine::start_virtual_xdjaz`.
#[cfg(all(feature = "xdjaz", not(target_os = "android")))]
pub struct VirtualAzPort {
    pub sim: perform_xdjaz::sim::SimHandle,
    pub midi: crate::xdjaz::MidiInlet,
    taken: usize,
}

#[cfg(all(feature = "xdjaz", not(target_os = "android")))]
impl VirtualAzPort {
    /// Attach a fresh virtual unit to `engine` (created without MIDI autoconnect).
    pub fn attach(engine: &crate::Engine) -> Result<VirtualAzPort, String> {
        let sim = perform_xdjaz::sim::SimHandle::default();
        let midi = engine.start_virtual_xdjaz(sim.clone())?;
        Ok(VirtualAzPort { sim, midi, taken: 0 })
    }

    /// Wait until the engine holds a live session with the virtual unit.
    pub fn wait_live(&self, engine: &crate::Engine, timeout: Duration) -> bool {
        let end = Instant::now() + timeout;
        while Instant::now() < end {
            if engine.xdjaz_state().live {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }
}

#[cfg(all(feature = "xdjaz", not(target_os = "android")))]
impl MidiPort for VirtualAzPort {
    fn send(&mut self, bytes: &[u8]) {
        self.midi.send(crate::state::host_seconds(crate::state::host_ticks()), bytes);
    }
    fn take_output(&mut self) -> Vec<u8> {
        let l = self.sim.lock();
        let mut out = Vec::new();
        for (_, b) in &l.midi_out[self.taken.min(l.midi_out.len())..] {
            if b.first() != Some(&0xF0) {
                out.extend_from_slice(b);
            }
        }
        let n = l.midi_out.len();
        drop(l);
        self.taken = n;
        out
    }
}

/// LED state folded from output bytes.
#[derive(Default, Debug, Clone)]
pub struct LedState(pub HashMap<(u8, u8), u8>);

impl LedState {
    pub fn apply(&mut self, bytes: &[u8]) {
        for c in bytes.chunks(3) {
            if c.len() == 3 && matches!(c[0] & 0xF0, 0x90 | 0xB0) {
                self.0.insert((c[0], c[1]), c[2]);
            }
        }
    }
    pub fn get(&self, status: u8, note: u8) -> Option<u8> {
        self.0.get(&(status, note)).copied()
    }
    pub fn lit(&self, status: u8, note: u8) -> bool {
        self.get(status, note).is_some_and(|v| v > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_captures() {
        let cap = "   1.0 ready\n  19.200 MIDI 90 47 7F\n  19.5 HID [0x19]00->20\n  20.595 MIDI 90 47 00\n  21 MIDI F0 00 F7\n";
        let s = Script::from_capture(cap, 0.0, 100.0);
        assert_eq!(s.steps.len(), 2);
        assert_eq!(s.steps[0], Step { at: Duration::ZERO, bytes: vec![0x90, 0x47, 0x7F] });
        assert!((s.steps[1].at.as_secs_f64() - 1.395).abs() < 1e-9);
    }

    #[test]
    fn led_state() {
        let mut l = LedState::default();
        l.apply(&[0x90, 0x00, 0x7F, 0x90, 0x01, 0x00, 0xBD, 0x00, 37]);
        assert!(l.lit(0x90, 0x00) && !l.lit(0x90, 0x01));
        assert_eq!(l.get(0xBD, 0x00), Some(37));
    }
}
