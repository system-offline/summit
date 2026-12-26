//! Pro DJ Link players as a lighting deck source (`perform_lighting::DeckSource`): Summit's
//! lights follow other DJs on CDJs/XDJs. Contract documented in perform/LIGHTING.md
//! ("Pro DJ Link deck source").
//!
//! - Up to four Summit lighting decks ← players ([`DeckAssign`], automatic = lowest numbers in
//!   order). No deck is reserved: the mix brain (`perform_lighting::mix`) works out who leads
//!   from what the link reports (on air = audible).
//! - With an absolute position (CDJ-3000) the deck position is the real playhead, so a show
//!   generated for the matched Summit track lines up (bpm/beat offset from the matched track).
//! - Without it (older players, passive), position is a **beat clock**: whole beats counted from
//!   beat packets, bar-aligned by beat-in-bar, plus the phase since the last beat, at the track
//!   BPM with `beat_offset` 0. Beat-relative looks (Summit's autoloops) follow the music exactly;
//!   a track-timed show can't be positioned and is not used (the app shows why).
//! - Volume = 1 on air (or when no mixer reports on-air), 0 off air.

use std::sync::Arc;

use perform_lighting::{DeckInput, DeckSource, MixInput};

use crate::link::Player;
use crate::listener::{DeckAssign, Shared, DECKS};

pub struct LinkDeckSource {
    shared: Arc<Shared>,
    /// [perf] What the render thread last read (it never waits on the listener / UI: when either lock is held
    /// right now it plays on from the last-known state), and the deck assignment without its strings.
    last: MixInput,
    last_now: f64,
    lite: [Lite; DECKS],
}

/// [perf] A deck assignment's numbers (copied without allocating; the track id isn't needed here).
#[derive(Clone, Copy, Debug, Default)]
struct Lite {
    player: Option<u8>,
    bpm: Option<f64>,
    beat_offset: Option<f64>,
    matched: Option<(u8, u64)>,
    gen: u64,
}

impl LinkDeckSource {
    pub fn new(shared: Arc<Shared>) -> LinkDeckSource {
        let empty = DeckInput { loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
        LinkDeckSource { shared, last: MixInput { decks: [empty; perform_lighting::DECKS], crossfader: 0.5, published_at: 0.0 }, last_now: 0.0, lite: Default::default() }
    }

    /// The last-known input moved on to `now` (playing decks advance at their rate).
    fn extrapolated(&self, now: f64) -> MixInput {
        let mut m = self.last;
        let dt = (now - self.last_now).max(0.0);
        for d in m.decks.iter_mut() {
            if d.loaded && d.playing {
                d.position += dt * d.rate;
            }
        }
        m
    }
}

/// Deck input for one player at `now` (pure; tested).
pub fn deck_input(p: &Player, a: &DeckAssign, now: f64) -> DeckInput {
    let ok = a.holds_for(p.number, p.track_gen);
    deck_input_with(p, a.bpm.filter(|_| ok), a.beat_offset.filter(|_| ok), a.gen, now)
}

fn deck_input_with(p: &Player, a_bpm: Option<f64>, a_offset: Option<f64>, a_gen: u64, now: f64) -> DeckInput {
    let rate = if p.pitch > 0.0 { p.pitch } else { 1.0 };
    let volume = if p.on_air == Some(false) { 0.0 } else { 1.0 };
    let load_gen = ((p.number as u64) << 48) ^ (p.track_gen << 16) ^ a_gen;
    if let Some(pos) = p.position_at_time(now) {
        return DeckInput {
            loaded: true,
            load_gen,
            playing: p.playing,
            position: pos,
            rate,
            volume,
            bpm: a_bpm.unwrap_or(p.bpm),
            beat_offset: a_offset.unwrap_or(0.0),
            loop_start: f64::NAN,
            loop_end: f64::NAN,
            // every deck straight through (the DJM owns the crossfader; on-air already says who is heard)
            mix: perform_lighting::DeckMix { xf_side: perform_lighting::XfSide::Thru, ..Default::default() },
        };
    }
    // Beat clock.
    let bpm = if p.bpm > 0.0 { p.bpm } else { 120.0 };
    let beat_len = 60.0 / bpm;
    let beats = if p.beats_seen == 0 {
        0.0
    } else {
        let whole = (p.beats_seen - 1) / 4 * 4 + (p.beat_in_bar.clamp(1, 4) as u64 - 1);
        let phase = if p.playing { p.beat_phase(now).unwrap_or(0.0) } else { 0.0 };
        whole as f64 + phase
    };
    DeckInput {
        loaded: p.beats_seen > 0,
        load_gen,
        playing: p.playing,
        position: beats * beat_len,
        rate,
        volume,
        bpm,
        beat_offset: 0.0,
        loop_start: f64::NAN,
        loop_end: f64::NAN,
        // every deck straight through (the DJM owns the crossfader; on-air already says who is heard)
        mix: perform_lighting::DeckMix { xf_side: perform_lighting::XfSide::Thru, ..Default::default() },
    }
}

impl DeckSource for LinkDeckSource {
    /// Runs on the lighting render thread: no allocation, no waiting ([perf]). The assignment is refreshed when its
    /// lock is free; when the link's is held (a packet being applied) the last-known input plays on.
    fn read(&mut self) -> MixInput {
        let now = self.shared.now();
        if let Ok(a) = self.shared.decks.try_lock() {
            for (l, d) in self.lite.iter_mut().zip(a.iter()) {
                *l = Lite { player: d.player, bpm: d.bpm, beat_offset: d.beat_offset, matched: d.matched, gen: d.gen };
            }
        }
        let Ok(link) = self.shared.link.try_lock() else { return self.extrapolated(now) };
        // players: chosen, else the lowest-numbered ones not chosen elsewhere (as `Shared::deck_players`)
        let lite = &self.lite;
        let mut auto = link.players.keys().copied().filter(|n| !lite.iter().any(|d| d.player == Some(*n)));
        let mut decks = [DeckInput { loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() }; perform_lighting::DECKS];
        for i in 0..perform_lighting::DECKS.min(DECKS) {
            let a = lite[i];
            if let Some(p) = a.player.or_else(|| auto.next()).and_then(|n| link.players.get(&n)) {
                let ok = a.matched.is_none_or(|m| m == (p.number, p.track_gen));
                decks[i] = deck_input_with(p, a.bpm.filter(|_| ok), a.beat_offset.filter(|_| ok), a.gen, now);
            }
        }
        drop(link);
        // The link reports no faders or EQ: on air = audible. The crossfader is not known (centre).
        self.last = MixInput { decks, crossfader: 0.5, published_at: 0.0 };
        self.last_now = now;
        self.last
    }
    fn now(&mut self) -> f64 {
        self.shared.now()
    }
}
