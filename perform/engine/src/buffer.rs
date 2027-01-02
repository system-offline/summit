//! [r35] The device buffer: what Summit asks for, and a larger one when real dropouts keep coming.
//!
//! A control is heard one buffer after it is moved (`core.rs`: timed events) plus the buffer the device plays, so the
//! buffer counts twice: 256 frames cost 10.7 ms, 128 cost 5.3. tests/cadence.rs: 6 decks at full load on a busy Mac
//! need under a quarter of a 128-frame buffer. A device that still drops out gets the next size up, once per run of
//! dropouts, and the user is told. The user's own choice is never overwritten: a raise lasts until the app closes,
//! another size is picked or another device is.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// What the app asks for when nobody picked a size.
pub const DEFAULT_FRAMES: u32 = 128;
/// The sizes offered. The last one is as far as Summit raises the buffer by itself.
pub const SIZES: [u32; 4] = [64, 128, 256, 512];

/// Dropouts at `TROUBLE` separate looks (100 ms apart) within `WINDOW` ask for a larger buffer: a lone gap
/// (the Mac woke up, a cable moved) never does.
const TROUBLE: usize = 3;
const WINDOW: Duration = Duration::from_secs(10);
/// A new stream may stumble as it starts.
const SETTLE: Duration = Duration::from_secs(2);

/// The size to ask the device for. Shared by the engine (the user's pick) and the output thread.
#[derive(Default)]
pub struct BufferChoice {
    /// 0 = nothing picked: the engine's `OutputConfig`.
    picked: AtomicU32,
    /// 0 = not raised.
    raised: AtomicU32,
    note: Mutex<Option<String>>,
}

impl BufferChoice {
    /// The user's size (0 = Summit's default). True when the stream has to reopen.
    pub fn pick(&self, frames: u32, cfg: Option<u32>) -> bool {
        let before = self.frames(cfg);
        let f = if frames == 0 { DEFAULT_FRAMES } else { frames.clamp(32, 4096) };
        self.picked.store(f, Ordering::SeqCst);
        self.forget_raise();
        self.frames(cfg) != before
    }
    pub fn frames(&self, cfg: Option<u32>) -> Option<u32> {
        let base = match self.picked.load(Ordering::SeqCst) {
            0 => cfg,
            f => Some(f),
        };
        base.map(|b| b.max(self.raised.load(Ordering::SeqCst)))
    }
    /// Another device: its own chance at the picked size.
    pub fn forget_raise(&self) {
        self.raised.store(0, Ordering::SeqCst);
        *self.note.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    /// The next size above `live`, and why, for the user. None at the top.
    pub fn raise(&self, live: u32, rate: u32) -> Option<String> {
        let f = SIZES.into_iter().find(|&s| s > live)?;
        let why = format!("Audio buffer raised to {f} frames ({:.1} ms) after dropouts", f as f64 * 1000.0 / rate.max(1) as f64);
        self.raised.store(f, Ordering::SeqCst);
        *self.note.lock().unwrap_or_else(|e| e.into_inner()) = Some(why.clone());
        Some(why)
    }
    pub fn note(&self) -> Option<String> {
        self.note.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// Hardware buffer floor for high-latency virtual/Bluetooth audio bridges.
/// USB multi-channel and external-mixer hardware (XDJ-AZ, DDJ-FLX10) default to 128 frames
/// matching rekordbox 7; `StepUp` still auto-raises to 256/512 if real dropouts occur.
pub fn usb_safe_floor(safety_plus_lat: u32, _is_usb_multich: bool, _is_external: bool) -> Option<u32> {
    if safety_plus_lat < 256 {
        return None;
    }
    Some(safety_plus_lat.next_power_of_two().min(512))
}

/// Watches the dropout + xrun counter (`Health::dropouts + Health::xruns`) of one stream.
#[derive(Default)]
pub struct StepUp {
    seen: u64,
    hits: VecDeque<Instant>,
}

impl StepUp {
    /// One look at `events` (`dropouts + xruns`); true when the stream needs a larger buffer.
    pub fn look(&mut self, now: Instant, opened: Instant, events: u64) -> bool {
        let new = events > self.seen;
        self.seen = events; // (goes back to 0 when the user resets the counters)
        if now.saturating_duration_since(opened) < SETTLE {
            return false;
        }
        if new {
            self.hits.push_back(now);
        }
        while self.hits.front().is_some_and(|t| now.saturating_duration_since(*t) > WINDOW) {
            self.hits.pop_front();
        }
        let due = self.hits.len() >= TROUBLE;
        if due {
            self.hits.clear();
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lone_gap_or_a_stumble_at_the_start_changes_nothing() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut s = StepUp::default();
        for i in 0..15 {
            assert!(!s.look(at(100 * i), t0, i), "settling");
        }
        assert!(!s.look(at(3000), t0, 40), "one burst");
        for i in 0..200 {
            assert!(!s.look(at(3100 + 100 * i), t0, 40));
        }
        assert!(!s.look(at(24_000), t0, 41));
        assert!(!s.look(at(29_000), t0, 0), "the counters were reset");
        assert!(!s.look(at(36_000), t0, 1), "two in ten seconds");
        assert!(!s.look(at(37_000), t0, 2));
        assert!(s.look(at(38_000), t0, 3), "the third asks for more");
    }

    #[test]
    fn the_pick_stays_and_a_raise_goes_step_by_step() {
        let b = BufferChoice::default();
        assert_eq!(b.frames(Some(128)), Some(128));
        assert!(b.pick(64, Some(128)));
        assert!(!b.pick(64, Some(128)));
        assert_eq!(b.raise(64, 48000).as_deref(), Some("Audio buffer raised to 128 frames (2.7 ms) after dropouts"));
        assert_eq!(b.frames(Some(128)), Some(128));
        assert!(b.raise(480, 48000).unwrap().contains("512"), "from what the device really runs at");
        assert_eq!(b.raise(512, 48000), None);
        b.forget_raise();
        assert_eq!((b.frames(Some(128)), b.note()), (Some(64), None));
        assert!(b.pick(0, Some(256)));
        assert_eq!(b.frames(Some(256)), Some(DEFAULT_FRAMES));
    }

    #[test]
    fn step_up_counts_xruns_and_survives_watchdog_reopen() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut s = StepUp::default();
        // Two hits after settle before a watchdog reopen.
        assert!(!s.look(at(3_000), t0, 1));
        assert!(!s.look(at(4_000), t0, 2));
        // Watchdog reopens the stream at 5 s: during the 2 s settle window, new events are ignored
        // without clearing the two prior hits.
        let reopen = at(5_000);
        assert!(!s.look(at(5_500), reopen, 3));
        assert!(!s.look(at(6_500), reopen, 4));
        // First event after settle triggers the step-up using the preserved hits.
        assert!(s.look(at(7_500), reopen, 5));
    }

    #[test]
    fn usb_safe_floor_cases() {
        // USB multi-channel (XDJ-AZ / DDJ-FLX10) stays at low-latency default 128 frames.
        assert_eq!(usb_safe_floor(69 + 68, true, false), None);
        assert_eq!(usb_safe_floor(14 + 12, false, false), None);
        assert_eq!(usb_safe_floor(14 + 12, false, true), None);
        assert_eq!(usb_safe_floor(200, false, false), None);
        // Only genuinely high-latency bridges (>= 256 frames safety+latency) raise the floor, capped at 512.
        assert_eq!(usb_safe_floor(300, false, false), Some(512));
        assert_eq!(usb_safe_floor(600, false, false), Some(512));
    }
}
