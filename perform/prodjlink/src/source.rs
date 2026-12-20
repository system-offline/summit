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
use crate::listener::{DeckAssign, Shared};

pub struct LinkDeckSource {
    shared: Arc<Shared>,
}

impl LinkDeckSource {
    pub fn new(shared: Arc<Shared>) -> LinkDeckSource {
        LinkDeckSource { shared }
    }
}

/// Deck input for one player at `now` (pure; tested).
pub fn deck_input(p: &Player, a: &DeckAssign, now: f64) -> DeckInput {
    let rate = if p.pitch > 0.0 { p.pitch } else { 1.0 };
    let volume = if p.on_air == Some(false) { 0.0 } else { 1.0 };
    let load_gen = ((p.number as u64) << 48) ^ (p.track_gen << 16) ^ a.gen;
    if let Some(pos) = p.position_at_time(now) {
        return DeckInput {
            loaded: true,
            load_gen,
            playing: p.playing,
            position: pos,
            rate,
            volume,
            bpm: a.bpm.unwrap_or(p.bpm),
            beat_offset: a.beat_offset.unwrap_or(0.0),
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
    fn read(&mut self) -> MixInput {
        let now = self.shared.now();
        let players = self.shared.deck_players();
        let assign = self.shared.decks.lock().unwrap().clone();
        let link = self.shared.link.lock().unwrap();
        let mut decks = [DeckInput { loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() }; perform_lighting::DECKS];
        for i in 0..perform_lighting::DECKS.min(players.len()) {
            if let Some(p) = players[i].and_then(|n| link.players.get(&n)) {
                decks[i] = deck_input(p, &assign[i], now);
            }
        }
        // The link reports no faders or EQ: on air = audible. The crossfader is not known (centre).
        MixInput { decks, crossfader: 0.5, published_at: 0.0 }
    }
    fn now(&mut self) -> f64 {
        self.shared.now()
    }
}
