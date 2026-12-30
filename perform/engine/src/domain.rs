//! Single-authority domain rules shared by the audio core, snapshots, UI, and controllers.

/// Tolerance (seconds) within which a playhead counts as parked at the cue point (CDJ/XDJ-AZ: 10 ms).
pub const AT_CUE_TOL_S: f64 = 0.010;

/// Hardware/software tempo fader ranges.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TempoRange {
    #[default]
    Pct6 = 0,
    Pct8 = 1,
    Pct10 = 2,
    Pct16 = 3,
    Pct50 = 4,
    Wide = 5,
}

impl TempoRange {
    pub const ALL: &'static [TempoRange] = &[
        Self::Pct6,
        Self::Pct8,
        Self::Pct10,
        Self::Pct16,
        Self::Pct50,
        Self::Wide,
    ];
    pub const AZ_CYCLE: &'static [TempoRange] = &[Self::Pct6, Self::Pct10, Self::Pct16, Self::Wide];
    pub const SOFTWARE_CYCLE: &'static [TempoRange] = &[Self::Pct6, Self::Pct10, Self::Pct16, Self::Wide];

    pub const fn percent(self) -> f64 {
        match self {
            Self::Pct6 => 6.0,
            Self::Pct8 => 8.0,
            Self::Pct10 => 10.0,
            Self::Pct16 => 16.0,
            Self::Pct50 => 50.0,
            Self::Wide => 100.0,
        }
    }

    pub fn from_percent_nearest(pct: f64) -> Self {
        if !pct.is_finite() {
            return Self::Pct6;
        }
        Self::ALL
            .iter()
            .copied()
            .min_by(|a, b| (a.percent() - pct).abs().total_cmp(&(b.percent() - pct).abs()))
            .unwrap_or(Self::Pct6)
    }

    pub fn next_in(self, cycle: &[TempoRange]) -> Self {
        if cycle.is_empty() {
            return self;
        }
        cycle
            .iter()
            .copied()
            .find(|r| r.percent() > self.percent() + 1e-9)
            .unwrap_or(cycle[0])
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub enum TransportState {
    #[default]
    Empty = 0,
    Loading = 1,
    Playing = 2,
    Previewing = 3,
    PausedAtCue = 4,
    PausedElsewhere = 5,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub enum MasterEligibility {
    #[default]
    Allowed,
    NoTrack,
    NoBpm,
    AnotherDeckPlaying { leader: u8 },
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize)]
pub enum ControlId {
    Play = 0,
    Cue = 1,
    Sync = 2,
    Master = 3,
    KeySync = 4,
    Keylock = 5,
    PitchReset = 6,
    PitchRange = 7,
    Quantize = 8,
    Slip = 9,
    LoopIn = 10,
    LoopOut = 11,
    Reloop = 12,
    BeatLoop = 13,
    BeatJump = 14,
    Hotcue = 15,
    NeedleSearch = 16,
    JogSeek = 17,
    InstantDouble = 18,
    Load = 19,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub enum RefusalReason {
    #[default]
    None = 0,
    DeckEmpty = 1,
    NoBpm = 2,
    OtherDeckPlaying = 3,
    OtherDeckEmpty = 4,
    PauseFirstToSeek = 5,
    StemsNotReady = 6,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum CommandOutcome {
    Applied,
    Refused { deck: u8, control: ControlId, reason: RefusalReason },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeckRules {
    pub transport: TransportState,
    pub master: MasterEligibility,
}

/// True when a loaded deck's playhead sits within `AT_CUE_TOL_S` (10 ms) of its cue point.
#[inline]
pub fn is_at_cue(loaded: bool, position_s: f64, cue_point_s: f64) -> bool {
    loaded && position_s.is_finite() && cue_point_s.is_finite() && (position_s - cue_point_s).abs() <= AT_CUE_TOL_S
}

/// Evaluate whether `deck` is eligible to become tempo master on `snap`.
///
/// A loaded gridded deck may take master if it is playing, or if no other loaded gridded deck is
/// currently playing. When blocked, prefers reporting the current `snap.master` if it is playing,
/// else the lowest-index playing gridded deck.
pub fn master_eligibility(snap: &crate::state::Snapshot, deck: usize) -> MasterEligibility {
    let Some(d) = snap.decks.get(deck) else {
        return MasterEligibility::NoTrack;
    };
    if !d.loaded {
        return MasterEligibility::NoTrack;
    }
    if !(d.bpm.is_finite() && d.bpm > 0.0) {
        return MasterEligibility::NoBpm;
    }
    let is_active = |x: &crate::state::DeckSnap| {
        x.playing || (x.rules_bits & 0x07) == TransportState::Previewing as u8
    };
    if is_active(d) {
        return MasterEligibility::Allowed;
    }
    let is_playing_gridded = |j: usize| {
        snap.decks
            .get(j)
            .is_some_and(|x| x.loaded && x.bpm.is_finite() && x.bpm > 0.0 && is_active(x))
    };
    if snap.master >= 0 {
        let m = snap.master as usize;
        if m != deck && is_playing_gridded(m) {
            return MasterEligibility::AnotherDeckPlaying { leader: m as u8 };
        }
    }
    if let Some(j) = (0..snap.decks.len()).find(|&j| j != deck && is_playing_gridded(j)) {
        return MasterEligibility::AnotherDeckPlaying { leader: j as u8 };
    }
    MasterEligibility::Allowed
}

/// Evaluate transport state and master eligibility for `deck` from `snap`.
pub fn eval_deck(snap: &crate::state::Snapshot, deck: usize) -> DeckRules {
    let Some(d) = snap.decks.get(deck) else {
        return DeckRules {
            transport: TransportState::Empty,
            master: MasterEligibility::NoTrack,
        };
    };
    let transport = if !d.loaded {
        TransportState::Empty
    } else if d.playing {
        TransportState::Playing
    } else if is_at_cue(true, d.position, d.cue_point) {
        TransportState::PausedAtCue
    } else {
        TransportState::PausedElsewhere
    };
    DeckRules {
        transport,
        master: master_eligibility(snap, deck),
    }
}

/// bits 0..=2 = TransportState (0..=5), bits 3..=4 = MasterEligibility tag (0=Allowed, 1=NoTrack, 2=NoBpm, 3=AnotherDeckPlaying).
/// Second tuple element = leader deck (0..DECKS as i8, or -1).
pub fn pack_deck_rules(r: DeckRules) -> (u8, i8) {
    let (m_tag, leader) = match r.master {
        MasterEligibility::Allowed => (0u8, -1i8),
        MasterEligibility::NoTrack => (1u8, -1i8),
        MasterEligibility::NoBpm => (2u8, -1i8),
        MasterEligibility::AnotherDeckPlaying { leader } => (3u8, leader as i8),
    };
    (((r.transport as u8) & 0x07) | (m_tag << 3), leader)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Snapshot;

    #[test]
    fn tempo_range_cycle_and_nearest() {
        assert_eq!(TempoRange::Pct6.next_in(TempoRange::AZ_CYCLE), TempoRange::Pct10);
        assert_eq!(TempoRange::Pct10.next_in(TempoRange::AZ_CYCLE), TempoRange::Pct16);
        assert_eq!(TempoRange::Pct16.next_in(TempoRange::AZ_CYCLE), TempoRange::Wide);
        assert_eq!(TempoRange::Wide.next_in(TempoRange::AZ_CYCLE), TempoRange::Pct6);
        assert_eq!(TempoRange::from_percent_nearest(8.0), TempoRange::Pct8);
        assert_eq!(TempoRange::from_percent_nearest(9.5), TempoRange::Pct10);
        assert_eq!(TempoRange::from_percent_nearest(100.0), TempoRange::Wide);
        assert_eq!(TempoRange::from_percent_nearest(f64::NAN), TempoRange::Pct6);
    }

    #[test]
    fn at_cue_respects_10ms_tolerance() {
        assert!(!is_at_cue(false, 0.0, 0.0));
        assert!(is_at_cue(true, 10.005, 10.0));
        assert!(is_at_cue(true, 9.990, 10.0));
        assert!(!is_at_cue(true, 10.015, 10.0));
        assert!(!is_at_cue(true, f64::NAN, 0.0));
    }

    #[test]
    fn master_eligibility_and_pack_rules() {
        let mut s = Snapshot::default();
        assert_eq!(master_eligibility(&s, 0), MasterEligibility::NoTrack);
        s.decks[0].loaded = true;
        assert_eq!(master_eligibility(&s, 0), MasterEligibility::NoBpm);
        s.decks[0].bpm = 128.0;
        assert_eq!(master_eligibility(&s, 0), MasterEligibility::Allowed);

        s.decks[1].loaded = true;
        s.decks[1].bpm = 126.0;
        s.decks[1].playing = true;
        s.master = 1;
        assert_eq!(master_eligibility(&s, 0), MasterEligibility::AnotherDeckPlaying { leader: 1 });

        let r = eval_deck(&s, 0);
        assert_eq!(r.transport, TransportState::PausedAtCue);
        let (bits, leader) = pack_deck_rules(r);
        assert_eq!(bits & 0x07, TransportState::PausedAtCue as u8);
        assert_eq!((bits >> 3) & 0x03, 3);
        assert_eq!(leader, 1);

        s.decks[0].playing = true;
        assert_eq!(master_eligibility(&s, 0), MasterEligibility::Allowed);
    }
}
