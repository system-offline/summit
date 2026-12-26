//! [mixlight] Lights that follow the mix by themselves, on up to four decks, from what the mixer
//! knows (faders, EQ, filter, stems, loops, crossfader where it really removes a deck). No
//! crossfader babysitting, no hardware requirements: Summit is the mixer. See LIGHTING.md › Mix.
//!
//! Every frame [`MixBrain::step`] decides, purely from the per-deck [`DeckFacts`]:
//! - **roles**: the *lead* (drives the look: colours, sections, builds, drops, movement), the
//!   *second* primary (the other full track in the blend), *layers* (loops, samples, acapellas);
//! - **handover**: the lead follows the low end (the bass swap), with a margin, a dwell and a
//!   snap to the next beat, so it never flickers; both basses up = the lead stays;
//! - **blend**: the second primary's show enters on a share of the fixtures (outside in,
//!   symmetric), brightest-wins on those, so the rig never gets darker than the lead alone;
//! - **drive**: the lead's show runs at the level of the loudest thing in the mix, not at its own
//!   fader, so the energy never sags mid-transition;
//! - **layers**: pulses on their own beat, in the lead's colours, on top;
//! - decks you can't hear (fader down, crossfaded out, killed) contribute nothing.
//!
//! Pure, deterministic, allocation-free: state is a few numbers per deck.

use crate::render::{DeckInput, XfSide};
use crate::show::Look;

pub const DECKS: usize = 8;

/// How the lights follow the decks.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FollowMode {
    /// Follows the mix: roles, bass-swap handover, blend, layers (this module).
    #[default]
    Auto = 0,
    /// Every deck's show weighted by channel fader² × crossfader (the old behaviour).
    Faders = 1,
    /// Only the loudest deck (the old "master deck").
    Loudest = 2,
}

impl FollowMode {
    pub fn name(self) -> &'static str {
        match self {
            FollowMode::Auto => "auto",
            FollowMode::Faders => "faders",
            FollowMode::Loudest => "loudest",
        }
    }
    pub fn parse(s: &str) -> Option<FollowMode> {
        Some(match s {
            "auto" => FollowMode::Auto,
            "faders" | "crossfader" => FollowMode::Faders,
            "loudest" | "master" => FollowMode::Loudest,
            _ => return None,
        })
    }
}

/// The user's say on a deck's role (default: inferred).
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RoleChoice {
    #[default]
    Auto = 0,
    Primary = 1,
    Layer = 2,
    /// Keep this deck out of the lights altogether.
    Off = 3,
}

/// What a deck is doing in the light mix this frame.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    /// Not audible (or no lights): contributes nothing.
    #[default]
    Off = 0,
    /// Drives the look.
    Lead = 1,
    /// The other full track of the blend: its show on a share of the fixtures.
    Second = 2,
    /// Loop / sample / acapella: pulses on top.
    Layer = 3,
}

/// Crossfader curve of the engine (`dsp::crossfader_gains`): gain of a deck on `side`.
pub fn xf_gain(crossfader: f64, side: XfSide, deck: usize) -> f32 {
    let side = match side {
        XfSide::ByIndex => {
            if deck % 2 == 0 {
                XfSide::A
            } else {
                XfSide::B
            }
        }
        s => s,
    };
    let x = match side {
        XfSide::Thru | XfSide::ByIndex => return 1.0,
        XfSide::A => crossfader,
        XfSide::B => 1.0 - crossfader,
    };
    if x <= 0.5 {
        1.0
    } else if x >= 1.0 {
        0.0
    } else {
        ((x - 0.5) * std::f64::consts::PI).cos().max(0.0) as f32
    }
}

/// Band centres (Hz) of the low / mid / high bands.
const BAND_HZ: [f32; 3] = [80.0, 1000.0, 6000.0];
/// Share of each band a stem carries (rows: low, mid, high; columns: vocals, drums, bass, inst).
const STEM_SHARE: [[f32; 4]; 3] = [[0.0, 0.45, 0.55, 0.0], [0.3, 0.2, 0.1, 0.4], [0.1, 0.55, 0.0, 0.35]];
/// Weight of each band in loudness (dance music: the lows carry half of it)…
const LOUD_W: [f32; 3] = [0.5, 0.3, 0.2];
/// …and in who owns the mix (mostly who owns the bass).
const DOM_W: [f32; 3] = [0.7, 0.2, 0.1];

/// What the mixer lets through of a deck, per band (low, mid, high), as a gain 0..1: fader² ×
/// crossfader × platter speed × EQ × filter × stems. The laws are the engine's (`dsp.rs`).
pub fn band_gains(d: &DeckInput, xf: f32) -> [f32; 3] {
    let m = &d.mix;
    let ok = |v: f32, def: f32| if v.is_finite() { v } else { def };
    let chan = (d.volume.clamp(0.0, 1.0) as f32).powi(2) * xf.clamp(0.0, 1.0) * ok(m.speed, 1.0).abs().min(1.0);
    if chan <= 0.0 {
        return [0.0; 3];
    }
    // filter knob: low-pass 18 kHz → 60 Hz below 0, high-pass 20 Hz → 9 kHz above (12 dB / octave)
    let f = ok(m.filter, 0.0).clamp(-1.0, 1.0);
    let mut out = [0.0; 3];
    for b in 0..3 {
        let filt = if f < 0.0 {
            let fc = 18000.0 * (60.0f32 / 18000.0).powf(-f);
            1.0 / (1.0 + (BAND_HZ[b] / fc).powi(4)).sqrt()
        } else if f > 0.0 {
            let fc = 20.0 * (9000.0f32 / 20.0).powf(f);
            1.0 / (1.0 + (fc / BAND_HZ[b]).powi(4)).sqrt()
        } else {
            1.0
        };
        let stem: f32 = (0..4).map(|k| STEM_SHARE[b][k] * ok(m.stems[k], 1.0).clamp(0.0, 1.0)).sum();
        out[b] = chan * ok(m.eq[b], 1.0).max(0.0) * filt * stem;
    }
    out
}

/// What a section of a track has in each band (low, mid, high), 0..1: a breakdown has no bass
/// whatever the EQ says. From the show's sections (the analysis); `None` = unknown.
pub fn section_content(kind: Option<crate::show::SectionKind>) -> [f32; 3] {
    use crate::show::SectionKind as K;
    match kind {
        Some(K::Drop) => [1.0, 0.85, 0.8],
        Some(K::Chorus) => [0.9, 0.8, 0.7],
        Some(K::Verse) => [0.8, 0.6, 0.5],
        Some(K::Intro) | Some(K::Outro) => [0.8, 0.3, 0.5],
        Some(K::Build) => [0.25, 0.8, 0.9],
        Some(K::Break) => [0.1, 0.7, 0.4],
        Some(K::Bridge) => [0.5, 0.6, 0.5],
        _ => [0.7, 0.6, 0.6],
    }
}

/// One deck as the brain sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeckFacts {
    /// Loaded, has lights (show or autoloop) and is running (or the paused preview).
    pub active: bool,
    pub load_gen: u64,
    /// Mixer gain per band ([`band_gains`]; all 0 when not active).
    pub band: [f32; 3],
    /// What the track has per band where it is now ([`section_content`]).
    pub content: [f32; 3],
    /// The show's intensity at the playhead, 0..1.
    pub energy: f32,
    /// Grid beat at the playhead (NaN = unknown).
    pub beat: f64,
    /// Evidence for a layer: no generated show (while another deck has one), a short file
    /// (sample, one-shot), a short active loop, stems with neither bass nor instruments.
    pub has_show: bool,
    pub short: bool,
    pub looping: bool,
    pub stems_only: bool,
}

impl Default for DeckFacts {
    fn default() -> Self {
        DeckFacts { active: false, load_gen: 0, band: [0.0; 3], content: [0.7, 0.6, 0.6], energy: 0.6, beat: f64::NAN, has_show: false, short: false, looping: false, stems_only: false }
    }
}

impl DeckFacts {
    pub fn of(d: &DeckInput, xf: f32, active: bool, beat: f64) -> DeckFacts {
        let m = &d.mix;
        let loop_len = d.loop_end - d.loop_start;
        let looping = loop_len.is_finite() && loop_len > 0.0 && {
            let beats = if d.bpm > 0.0 { loop_len * d.bpm / 60.0 } else { loop_len * 2.0 };
            beats <= LAYER_LOOP_BEATS
        };
        DeckFacts {
            active,
            load_gen: d.load_gen,
            band: if active { band_gains(d, xf) } else { [0.0; 3] },
            beat,
            short: m.duration > 0.0 && m.duration < LAYER_SHORT_S,
            looping,
            stems_only: m.stems[2] < 0.05 && m.stems[3] < 0.05 && (m.stems[0] > 0.05 || m.stems[1] > 0.05),
            ..Default::default()
        }
    }

    /// How present the deck is in the room, 0..1 (loudness: gain on its content, ^0.6).
    pub fn presence(&self) -> f32 {
        let (mut num, mut den) = (0.0, 0.0);
        for b in 0..3 {
            num += LOUD_W[b] * self.band[b] * self.content[b];
            den += LOUD_W[b] * self.content[b];
        }
        if den > 0.0 && num > 0.0 {
            (num / den).powf(0.6).min(1.0)
        } else {
            0.0
        }
    }

    /// How much of the mix the deck owns: its bands in the room, the bass first.
    pub fn dominance(&self) -> f32 {
        (0..3).map(|b| DOM_W[b] * self.band[b] * self.content[b]).sum()
    }
}

/// A loop this long or shorter, running when the deck comes into the mix, makes it a layer.
pub const LAYER_LOOP_BEATS: f64 = 16.5;
/// Files shorter than this are samples / loops.
pub const LAYER_SHORT_S: f64 = 40.0;
/// Presence gate (on / off: hysteresis).
const AUD_ON: f32 = 0.06;
const AUD_OFF: f32 = 0.03;
/// The challenger takes over when it owns this many times more of the mix than the lead (and a
/// pending handover is called off under `RATIO_CANCEL`). Both basses up = ratio 1 = the lead stays.
pub const RATIO: f32 = 1.25;
const RATIO_CANCEL: f32 = 1.1;
/// No second handover within this long of the last (unless the lead went silent).
const DWELL_S: f64 = 2.0;
/// A silent lead hands over after this many beats (fader chops don't flip the look; a cut
/// still lands within the beat), or this long when no grid is known.
const SILENT_BEATS: f64 = 0.7;
/// …a little longer when what would take over has no low end of its own (a track riding
/// underneath without its bass while the lead's fader is chopped).
const SILENT_BEATS_THIN: f64 = 0.92;
const THIN_LOW: f32 = 0.25;
const SILENT_S: f64 = 0.35;
/// A handover waits for the challenger's next beat, at most this long; one that becomes due
/// within this much of a beat after it goes at once (a swap on the one).
const SNAP_MAX_S: f64 = 0.6;
const SNAP_NOW: f64 = 0.2;
/// Fixture share of the second primary when fully in.
pub const SHARE_MAX: f32 = 0.5;
/// …up to this when its show carries more of the room than the lead's (by `SHARE_MORE`).
pub const SHARE_TOP: f32 = 1.0;
const SHARE_MORE: f32 = 0.3;
/// Share slew, per second.
const SHARE_RATE: f32 = 1.5;
/// On its fixtures the second primary's colour takes over once its show is lit this bright there
/// (below, it fades towards the lead's colour: a dim tail does not repaint a bright fixture).
const LIT_FULL: f32 = 0.15;
const LIT: f32 = 1.0;
/// Peak level of a layer's pulses.
pub const LAYER_GAIN: f32 = 0.5;

/// The frame's decision.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixOut {
    /// Leading deck (−1 = none).
    pub lead: i8,
    /// The other primary in the blend (−1 = none).
    pub second: i8,
    pub roles: [Role; DECKS],
    /// Inferred (or chosen) kind per deck, audible or not: true = layer.
    pub layer: [bool; DECKS],
    /// Intensity gain of each deck's show (lead: the mix's drive; second: its own level; layers:
    /// their pulse level this frame; 0 = contributes nothing).
    pub w: [f32; DECKS],
    /// Share of the fixtures the second primary's show enters on, 0..`SHARE_MAX`.
    pub share: f32,
    /// A handover to this deck waits for its beat (−1 = none).
    pub pending: i8,
    /// The lead changed this frame.
    pub handover: bool,
}

impl MixOut {
    /// The decision in plain numbers, for readouts and the yardstick (tests/mixeval): how much of
    /// each deck's show is in the look (the second primary only where it is on the rig and
    /// brighter than the lead: brightest wins on its share of the fixtures), and each layer's
    /// level as an accent on top.
    pub fn effective(&self, f: &[DeckFacts; DECKS]) -> ([f32; DECKS], [f32; DECKS]) {
        let mut weights = [0.0; DECKS];
        let mut accents = [0.0; DECKS];
        for i in 0..DECKS {
            match self.roles[i] {
                Role::Lead => weights[i] = self.w[i],
                Role::Layer => accents[i] = self.w[i],
                _ => {}
            }
        }
        if let (Ok(l), Ok(s)) = (usize::try_from(self.lead), usize::try_from(self.second)) {
            if self.roles[s] == Role::Second && self.roles[l] == Role::Lead {
                let (a, b) = (self.w[l] * f[l].energy, self.w[s] * f[s].energy);
                let wins = ((b - a) / 0.2 + 0.5).clamp(0.0, 1.0);
                weights[l] = self.w[l] * (1.0 - self.share * wins);
                weights[s] = self.w[s] * self.share * wins;
            }
        }
        (weights, accents)
    }
}

impl Default for MixOut {
    fn default() -> Self {
        MixOut { lead: -1, second: -1, roles: [Role::Off; DECKS], layer: [false; DECKS], w: [0.0; DECKS], share: 0.0, pending: -1, handover: false }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MixBrain {
    lead: i8,
    second: i8,
    share: f32,
    audible: [bool; DECKS],
    /// The deck came into the mix already looping (cleared when the loop ends or the track changes).
    loop_entry: [bool; DECKS],
    gens: [u64; DECKS],
    /// The lead is a layer that leads because nothing else is to be heard.
    fallback: bool,
    /// Seconds since the last handover / the lead has been silent / a handover is pending.
    since: f64,
    silent: f64,
    silent_beats: f64,
    last_beat: [f64; DECKS],
    pending: i8,
    pending_s: f64,
    pending_beat: f64,
    init: bool,
}

impl MixBrain {
    pub fn new() -> MixBrain {
        MixBrain { lead: -1, second: -1, pending: -1, since: 1e9, init: true, ..Default::default() }
    }

    pub fn lead(&self) -> i8 {
        self.lead
    }

    /// One frame. `dt` seconds since the last; `roles` the user's choices; `hold` pins the lead.
    pub fn step(&mut self, f: &[DeckFacts; DECKS], dt: f64, roles: &[RoleChoice; DECKS], hold: Option<usize>) -> MixOut {
        if !self.init {
            *self = MixBrain::new();
        }
        let dt = if dt.is_finite() { dt.clamp(0.0, 0.25) } else { 0.0 };
        self.since += dt;
        let mut out = MixOut::default();
        let on = |i: usize| f[i].active && roles[i] != RoleChoice::Off;
        let pres: [f32; DECKS] = std::array::from_fn(|i| if on(i) { f[i].presence() } else { 0.0 });
        let dom: [f32; DECKS] = std::array::from_fn(|i| if on(i) { f[i].dominance() } else { 0.0 });

        // audibility (hysteresis) and layer evidence
        for i in 0..DECKS {
            let was = self.audible[i];
            let now = pres[i] > if was { AUD_OFF } else { AUD_ON };
            if f[i].load_gen != self.gens[i] {
                self.gens[i] = f[i].load_gen;
                self.loop_entry[i] = false;
            }
            if now && !was {
                self.loop_entry[i] = f[i].looping;
            }
            if !f[i].looping {
                self.loop_entry[i] = false;
            }
            self.audible[i] = now;
        }
        let aud = self.audible;
        // a deck without a show next to one with a show: a loop, a sample, an acapella
        let shows = |not: usize| (0..DECKS).any(|j| j != not && aud[j] && f[j].has_show);
        let evidence = |b: &MixBrain, i: usize| f[i].short || b.loop_entry[i] || f[i].stems_only || (!f[i].has_show && shows(i));
        let kinds = |b: &MixBrain, shield: i8| -> [bool; DECKS] {
            std::array::from_fn(|i| match roles[i] {
                RoleChoice::Primary | RoleChoice::Off => false,
                RoleChoice::Layer => true,
                // the lead is not demoted by evidence that turns up while it leads (a loop set on
                // it, its stems cut down): only a handover takes the look away
                RoleChoice::Auto => i as i8 != shield && evidence(b, i),
            })
        };
        out.layer = kinds(self, if self.fallback { -1 } else { self.lead });
        let layer = out.layer;
        let best = |ok: &dyn Fn(usize) -> bool, key: &[f32; DECKS], not: i8| -> Option<usize> {
            let mut b: Option<usize> = None;
            for i in 0..DECKS {
                if i as i8 != not && ok(i) && b.map(|j| key[i] > key[j]).unwrap_or(true) {
                    b = Some(i);
                }
            }
            b
        };

        // ---- the lead
        let mut handover_to: Option<(usize, bool)> = None; // (deck, as a fallback layer)
        let held = hold.filter(|&h| h < DECKS);
        if let Some(h) = held {
            if self.lead != h as i8 {
                handover_to = Some((h, false));
            }
            self.pending = -1;
        } else {
            let lead_ok = self.lead >= 0 && on(self.lead as usize);
            let lead_aud = lead_ok && aud[self.lead as usize];
            let challenger = best(&|i| aud[i] && !layer[i], &dom, self.lead);
            let first = self.lead < 0 || !lead_ok;
            // how long the lead has been silent, in beats of whoever would take over
            let heir = challenger.or_else(|| best(&|i| aud[i], &pres, self.lead));
            if lead_aud {
                self.silent = 0.0;
                self.silent_beats = 0.0;
            } else {
                self.silent += dt;
                let db = heir.map(|c| f[c].beat - self.last_beat[c]).filter(|d| d.is_finite() && *d > 0.0 && *d < 0.5);
                self.silent_beats += db.unwrap_or(dt * SILENT_BEATS / SILENT_S);
            }
            let thin = heir.map(|c| f[c].band[0] * f[c].content[0] < THIN_LOW).unwrap_or(false);
            let gone = self.silent_beats >= if thin { SILENT_BEATS_THIN } else { SILENT_BEATS };
            if !lead_aud {
                self.pending = -1;
                // nothing was leading (start of the set): at once. A lead that fell silent: after a
                // moment, to the other track; failing that, to a layer that is all there is to hear
                // (it holds the fort: the next track in takes the look from it at once)
                if let Some(c) = challenger {
                    if first || gone {
                        handover_to = Some((c, false));
                    }
                } else if first || gone {
                    handover_to = best(&|i| aud[i], &pres, self.lead).map(|c| (c, true));
                }
            } else if let Some(c) = challenger {
                let l = self.lead as usize;
                if self.fallback {
                    // a layer was holding the fort: the track that comes in takes the look
                    handover_to = Some((c, false));
                } else {
                    let ratio = |k: f32| dom[c] > k * dom[l] + 0.01;
                    if self.pending >= 0 && (self.pending != c as i8 || !ratio(RATIO_CANCEL)) {
                        self.pending = -1;
                    }
                    if self.pending < 0 && ratio(RATIO) && self.since >= DWELL_S {
                        self.pending = c as i8;
                        self.pending_s = 0.0;
                        // just past a beat: that beat was the swap
                        let b = f[c].beat;
                        self.pending_beat = if b.is_finite() && b.rem_euclid(1.0) > SNAP_NOW { b.floor() } else { f64::NAN };
                    }
                    if self.pending >= 0 {
                        self.pending_s += dt;
                        let b = f[c].beat;
                        let on_beat = !b.is_finite() || !self.pending_beat.is_finite() || b.floor() != self.pending_beat;
                        if on_beat || self.pending_s >= SNAP_MAX_S {
                            handover_to = Some((c, false));
                        }
                    }
                }
            } else {
                self.pending = -1;
            }
        }
        if let Some((c, fallback)) = handover_to {
            out.handover = self.lead != c as i8 && self.lead >= 0;
            self.lead = c as i8;
            self.fallback = fallback && layer[c];
            self.pending = -1;
            self.since = 0.0;
            self.silent = 0.0;
            self.silent_beats = 0.0;
            if self.second == self.lead {
                self.second = -1;
            }
            // the old lead may now be a layer by evidence (it was shielded while it led)
            out.layer = kinds(self, if self.fallback { -1 } else { self.lead });
        }
        let layer = out.layer;
        for i in 0..DECKS {
            self.last_beat[i] = f[i].beat;
        }
        out.lead = self.lead;
        out.pending = self.pending;

        // ---- the second primary (sticky: a rival must be clearly more present)
        let lead = self.lead;
        let lead_heard = lead >= 0 && aud[lead as usize];
        let prim2 = |i: usize| i as i8 != lead && aud[i] && !layer[i];
        // while the lead cannot be heard and no other track is in, a layer stands in (the loop
        // that carries a cut keeps the rig alive until the lead is back or the title moves)
        let stand_in = |i: usize| i as i8 != lead && aud[i] && !lead_heard;
        let any_prim2 = (0..DECKS).any(prim2);
        let ok2 = |i: usize| prim2(i) || (!any_prim2 && stand_in(i));
        if self.second >= 0 && !ok2(self.second as usize) {
            self.second = -1;
        }
        if let Some(c) = best(&ok2, &pres, -1) {
            if self.second < 0 || pres[c] > pres[self.second as usize] + 0.2 {
                self.second = c as i8;
            }
        }
        out.second = self.second;

        // ---- blend: fixture share of the second primary. Half the rig when it is fully in; more
        // when its show carries more of the room than the lead's (a build coming in over a
        // breakdown); all of it while the lead cannot be heard (a cut, a chop: the lead keeps
        // the title for a moment, the fixtures are free at once). Slewed, and continuous through
        // a handover: the old lead inherits the share the new lead had.
        let target = match usize::try_from(self.second) {
            Err(_) => 0.0,
            Ok(_) if !lead_heard => 1.0,
            Ok(s2) => {
                let l = lead as usize;
                let more = ((pres[s2] * f[s2].energy - pres[l] * f[l].energy) / SHARE_MORE).clamp(0.0, 1.0);
                pres[s2] * (SHARE_MAX + (SHARE_TOP - SHARE_MAX) * more)
            }
        };
        let step = SHARE_RATE * dt as f32;
        self.share = if dt == 0.0 || !lead_heard { target } else { self.share.min(SHARE_TOP) + (target - self.share.min(SHARE_TOP)).clamp(-step, step) };
        out.share = self.share;

        // ---- weights. The drive: the lead's show runs at the level of the most present show in
        // the room, not at its own fader, so the energy does not sag while its fader comes down
        // under a track that is already carrying the floor.
        let mut room = 0.0f32;
        for i in 0..DECKS {
            if aud[i] {
                room = room.max(pres[i] * f[i].energy);
            }
        }
        for i in 0..DECKS {
            if i as i8 == lead {
                if on(i) {
                    out.roles[i] = Role::Lead;
                    let e = f[i].energy.max(0.05);
                    out.w[i] = (room / e).clamp(pres[i], 1.0);
                }
            } else if !aud[i] {
                continue;
            } else if i as i8 == self.second {
                out.roles[i] = Role::Second;
                out.w[i] = pres[i];
            } else {
                // layers, and a third full track (two primaries are already mixing): pulses on
                // the deck's own beat
                out.roles[i] = Role::Layer;
                let ph = if f[i].beat.is_finite() { f[i].beat.rem_euclid(1.0) as f32 } else { 0.0 };
                let env = 0.4 + 0.6 * (1.0 - ph) * (1.0 - ph);
                out.w[i] = LAYER_GAIN * pres[i] * env;
            }
        }
        out
    }
}

/// The show intensity to expect of a section kind when the show does not say (0..1).
pub fn section_energy(kind: crate::show::SectionKind) -> f32 {
    use crate::show::SectionKind as K;
    match kind {
        K::Drop => 1.0,
        K::Chorus => 0.8,
        K::Build => 0.7,
        K::Verse | K::Other => 0.6,
        K::Bridge => 0.5,
        K::Intro | K::Outro => 0.45,
        K::Break => 0.3,
    }
}

/// How the decks' looks become one look per fixture (or cell) this frame.
#[derive(Clone, Copy, Debug)]
pub struct Blend {
    /// Auto (roles) or plain weighted sum (Faders / Loudest).
    pub auto: bool,
    pub lead: i8,
    pub second: i8,
    pub w: [f32; DECKS],
    pub layer: [bool; DECKS],
    /// Colour the layers' pulses take where the lead is dark (the lead frame's mean colour).
    pub tint: [f32; 6],
}

impl Default for Blend {
    fn default() -> Self {
        Blend { auto: false, lead: -1, second: -1, w: [0.0; DECKS], layer: [false; DECKS], tint: [255.0; 6] }
    }
}

impl Blend {
    pub fn of(out: &MixOut) -> Blend {
        let mut layer = [false; DECKS];
        for i in 0..DECKS {
            layer[i] = out.roles[i] == Role::Layer;
        }
        Blend { auto: true, lead: out.lead, second: out.second, w: out.w, layer, tint: [255.0, 255.0, 255.0, 0.0, 0.0, 0.0] }
    }

    pub fn weighted(w: [f32; DECKS]) -> Blend {
        Blend { w, ..Default::default() }
    }

    /// One fixture / cell: `look(deck)` is that deck's look there; `own` is how much of this
    /// fixture belongs to the second primary (0..1, [`Shares`]).
    #[inline]
    pub fn mix(&self, own: f32, look: impl Fn(usize) -> Look) -> Look {
        if !self.auto {
            let mut inten = 0.0f32;
            let mut col = [0.0f32; 6];
            for i in 0..DECKS {
                if self.w[i] <= 0.0 {
                    continue;
                }
                let l = look(i);
                let k = self.w[i] * l.intensity;
                inten += k;
                for c in 0..6 {
                    col[c] += l.color[c] * k;
                }
            }
            if inten > 0.0 {
                for c in col.iter_mut() {
                    *c /= inten;
                }
            }
            return Look { color: col, intensity: inten.min(1.0) };
        }
        let mut o = Look::DARK;
        if self.lead >= 0 && self.w[self.lead as usize] > 0.0 {
            o = look(self.lead as usize);
            o.intensity *= self.w[self.lead as usize];
        }
        // the second primary, on its fixtures: its colours wherever its show is lit, at the
        // brighter of the two levels (never darker than the lead alone; the lead shows through
        // where the second is dark)
        if own > 0.0 && self.second >= 0 && self.w[self.second as usize] > 0.0 {
            let s = look(self.second as usize);
            let si = s.intensity * self.w[self.second as usize];
            if si > 0.0 {
                let k = own.min(1.0);
                let lit = LIT.min(si / LIT_FULL);
                // (what the second does not colour yet stays the lead's, on a fixture that is all the second's too)
                let a = o.intensity * (1.0 - k * lit);
                let b = si.max(o.intensity * lit) * k;
                for c in 0..6 {
                    o.color[c] = (o.color[c] * a + s.color[c] * b) / (a + b);
                }
                if si > o.intensity {
                    o.intensity += (si - o.intensity) * k;
                }
            }
        }
        // layers: their light on top, in the lead's colours
        for i in 0..DECKS {
            if self.layer[i] && self.w[i] > 0.0 {
                let add = look(i).intensity * self.w[i];
                if add > 0.0 {
                    if o.intensity < 0.02 {
                        o.color = self.tint;
                    }
                    o.intensity += add;
                }
            }
        }
        o.intensity = o.intensity.min(1.0);
        o
    }
}

/// Which fixtures the second primary's show enters on: outside in, symmetric, per fixture kind
/// (the wings of every row first), so the lead keeps the centre. `rank[f]` in 0..1 (0 = first).
#[derive(Clone, Debug, Default)]
pub struct Shares {
    rank: Vec<f32>,
    /// 1 / fixtures of this fixture's kind (width of one fixture in rank units).
    width: Vec<f32>,
}

impl Shares {
    pub fn new(venue: &crate::venue::Venue) -> Shares {
        let n = venue.fixtures.len();
        let mut rank = vec![0.0f32; n];
        let mut width = vec![1.0f32; n];
        let mut kinds: Vec<&str> = venue.fixtures.iter().map(|f| f.kind.as_str()).collect();
        kinds.sort_unstable();
        kinds.dedup();
        for k in kinds {
            let idx: Vec<usize> = (0..n).filter(|&i| venue.fixtures[i].kind == k).collect();
            let m = idx.len();
            // distance from the middle: stage x when every fixture of the kind has one, else the
            // place in the list
            let have_pos = idx.iter().all(|&i| venue.fixtures[i].position.is_some());
            let xs: Vec<f32> = if have_pos { idx.iter().map(|&i| venue.fixtures[i].position.unwrap()[0]).collect() } else { (0..m).map(|j| j as f32).collect() };
            let (lo, hi) = xs.iter().fold((f32::MAX, f32::MIN), |(a, b), &x| (a.min(x), b.max(x)));
            let mid = 0.5 * (lo + hi);
            let mut order: Vec<usize> = (0..m).collect();
            // farthest first; ties (a left/right pair) keep list order and share one rank
            order.sort_by(|&a, &b| (xs[b] - mid).abs().partial_cmp(&(xs[a] - mid).abs()).unwrap_or(std::cmp::Ordering::Equal).then(a.cmp(&b)));
            let mut r = 0usize;
            let mut j = 0;
            while j < m {
                let d = (xs[order[j]] - mid).abs();
                let mut e = j;
                while e < m && ((xs[order[e]] - mid).abs() - d).abs() < 1e-3 {
                    e += 1;
                }
                for &o in &order[j..e] {
                    rank[idx[o]] = r as f32 / m as f32;
                    width[idx[o]] = (e - j) as f32 / m as f32;
                }
                r += e - j;
                j = e;
            }
        }
        Shares { rank, width }
    }

    /// How much of fixture `f` belongs to the second primary at `share` (fixtures fade over one by one).
    #[inline]
    pub fn own(&self, f: usize, share: f32) -> f32 {
        if share <= 0.0 {
            return 0.0;
        }
        match (self.rank.get(f), self.width.get(f)) {
            (Some(&r), Some(&w)) => ((share - r) / w.max(1e-6)).clamp(0.0, 1.0),
            _ => 0.0,
        }
    }
}
