//! Soft takeover, one rule for every slider and knob (all maps and the XDJ-AZ): a control takes over only once it reaches
//! or crosses the value in use, however that value came about. One that already stands there answers at once.

use crate::state::{host_seconds, Snapshot};
use crate::xdjaz_map::CtlEvent;

/// How long after a control's own command the engine's state must show it (seconds). Later than that, another value there
/// is somebody else's: a load, SYNC, a double, an undo.
const SETTLED: f64 = 0.25;
/// The tempo range `Options::pitch_takeover` is meant for, %. A wider range narrows the window: the same step in tempo.
const PITCH_RANGE: f64 = 8.0;

#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct Takeover {
    pub last_hw: Option<f64>,
    pub needs_pickup: bool,
    /// The last value it set, and when (host seconds; 0 = no time known).
    sent: Option<(f64, f64)>,
}

/// One move of a control.
pub(crate) struct Move {
    pub hw: f64,
    pub engine: f64,
    pub thr: f64,
    /// Host time of the message, 0 = unknown.
    pub now: f64,
    /// Host time of the state `engine` comes from, 0 = unknown.
    pub seen: f64,
    /// Nobody hears it: it may take over where it stands.
    pub free: bool,
    /// The engine doesn't follow this control now (the tempo slider of a synced deck).
    pub ignored: bool,
    /// In the app. Off: the reference mapper's rule (`midi::Mapper`), which only knows crossing.
    pub live: bool,
}

impl Takeover {
    pub fn new(needs_pickup: bool) -> Takeover {
        Takeover { needs_pickup, ..Default::default() }
    }

    /// Whether the control sets the value now.
    pub fn takes(&mut self, m: &Move) -> bool {
        let far = |a: f64, b: f64| (a - b).abs() > m.thr;
        if self.sent.is_some_and(|(v, t)| t > 0.0 && m.seen > t + SETTLED && far(v, m.engine)) {
            self.needs_pickup = true;
        }
        let side = |v: f64| (v - m.engine).signum();
        let ok = !self.needs_pickup || m.free || !far(m.hw, m.engine) || self.last_hw.is_some_and(|p| (m.live && !far(p, m.engine)) || side(p) != side(m.hw));
        self.last_hw = Some(m.hw);
        if ok {
            self.needs_pickup = m.ignored;
            self.sent = (!m.ignored).then_some((m.hw, m.now));
        }
        ok
    }
}

/// Host time of a snapshot in seconds, 0 = not published by a running engine.
pub(crate) fn seen_at(snap: &Snapshot) -> f64 {
    if snap.host_ticks == 0 { 0.0 } else { host_seconds(snap.host_ticks) }
}

/// How near the tempo slider must come to take over, at this tempo range.
pub(crate) fn pitch_window(thr: f64, range: f64) -> f64 {
    thr * (PITCH_RANGE / range.max(PITCH_RANGE))
}

/// A synced deck that follows another one: its tempo slider does nothing.
pub(crate) fn follows(snap: &Snapshot, deck: usize) -> bool {
    if deck >= snap.decks.len() || !(snap.decks[deck].bpm > 0.0) {
        return false;
    }
    let other = |i: usize| i != deck && snap.decks[i].loaded && snap.decks[i].bpm > 0.0;
    snap.decks[deck].synced && if snap.master >= 0 { snap.master as usize != deck } else { (0..snap.decks.len()).any(other) }
}

/// The tempo in use lies outside the slider's range (a SYNC took it there), so the slider could never reach it: the
/// smallest of `ranges` that holds it, and where the tempo stands in that range.
pub(crate) fn reachable(pitch: f64, range: f64, ranges: &[f64]) -> Option<(f64, f64)> {
    let tempo = pitch * range;
    (pitch.abs() > 1.0 + 1e-6)
        .then(|| ranges.iter().copied().filter(|r| *r + 1e-6 >= tempo.abs()).fold(f64::INFINITY, f64::min))
        .filter(|r| r.is_finite())
        .map(|r| (r, tempo / r))
}

/// Queue "it waits" / "it has taken over" (`hardware` none) for the app: only the newest per control, a fast fader must
/// not fill the queue. `told`: the controls the app shows as waiting.
pub(crate) fn tell(events: &mut Vec<CtlEvent>, told: &mut Vec<String>, key: &str, deck: u8, hardware: Option<f64>, value: f64) {
    if hardware.is_none() && !told.iter().any(|k| k == key) {
        return;
    }
    let name = key.split('/').next().unwrap_or("");
    events.retain(|x| !matches!(x, CtlEvent::Pickup { control, deck: d, .. } if control == name && *d == deck));
    events.push(CtlEvent::Pickup { control: name.into(), deck, hardware, value });
    told.retain(|k| k != key);
    if hardware.is_some() {
        told.push(key.into());
    }
}

/// The controller is gone or starts afresh: nothing waits any more.
pub(crate) fn tell_none(events: &mut Vec<CtlEvent>, told: &mut Vec<String>) {
    for k in std::mem::take(told) {
        let deck = k.split('/').nth(1).and_then(|d| d.parse().ok()).unwrap_or(0);
        events.retain(|x| !matches!(x, CtlEvent::Pickup { control, deck: d, .. } if k.split('/').next() == Some(control) && *d == deck));
        events.push(CtlEvent::Pickup { control: k.split('/').next().unwrap_or("").into(), deck, hardware: None, value: 0.0 });
    }
}
