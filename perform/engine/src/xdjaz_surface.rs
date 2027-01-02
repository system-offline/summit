//! Single-source-of-truth LED surface definition, refusal flash timing, and pure state projection
//! for the AlphaTheta XDJ-AZ MIDI surface.
//!
//! Every physical MIDI LED address is represented by [`PhysicalLed`]; [`PhysicalLed::assert_unique_addresses`]
//! proves no two logical LEDs collide on the same `(status, data1)` pair.

use std::collections::BTreeMap;

use crate::domain::ControlId;
use crate::state::Snapshot;
use crate::xdjaz_map::{PadMode, DECKS, PAD_KEY_SHIFT, PAD_LOOP_BEATS, PAD_STEMS, PAD_STEMS_MODE, PAD_STEMS_RESET};
use crate::xdjaz_spec::{
    BEAT_JUMP_COLORS, BEAT_LOOP_DIM, BEAT_LOOP_ON, HOT_CUE_COLORS, KEY_SHIFT_DIM, KEY_SHIFT_ON, LOAD_DEFAULT,
    MODE_PRIMARY_DIM, MODE_PRIMARY_ON, MODE_SHIFT_OFF, MODE_SHIFT_ON, PAD_FX_DIM, PAD_FX_ON, SAMPLER_EMPTY_DIM,
    SAMPLER_LOADED, SAMPLER_PLAYING, STEM_ACTIVE_COLORS, STEM_MUTED_DIM, UNLOADED_STANDBY,
};

/// Total duration of a refusal double-blink in seconds (450 ms).
pub const REFUSAL_FLASH_DURATION_S: f64 = 0.45;
const REFUSAL_STEP_S: f64 = 0.09;

/// All MIDI LEDs driven by Summit on the AlphaTheta XDJ-AZ.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PhysicalLed {
    Play(u8),
    Cue(u8),
    LoopIn(u8),
    LoopOut(u8),
    ReloopExit(u8),
    MasterTempo(u8),
    Vinyl(u8),
    TempoReset(u8),
    KeySync(u8),
    Quantize(u8),
    Master(u8),
    Sync(u8),
    PadModeHotCue(u8),
    PadModeBeatLoop(u8),
    PadModePadFx(u8),
    PadModeBeatJump(u8),
    PadModeKeyboard(u8),
    PadModeStems(u8),
    PadModeKeyShift(u8),
    PadModeSampler(u8),
    SlipReverse(u8),
    Slip(u8),
    Load(u8),
    LoadedIndicator(u8),
    PadFxBank1(u8),
    PadFxBank2(u8),
    HotCuePad { deck: u8, pad: u8 },
    BeatLoopPad { deck: u8, pad: u8 },
    BeatLoopShiftPad { deck: u8, pad: u8 },
    PadFxPad { deck: u8, page_off: u8, pad: u8 },
    BeatJumpPad { deck: u8, pad: u8 },
    StemsPad { deck: u8, pad: u8 },
    KeyShiftPad { deck: u8, pad: u8 },
    SamplerPad { deck: u8, pad: u8 },
}

#[inline]
const fn pad_addr(deck: u8, pad: u8, off: u8) -> (u8, u8) {
    let pch = if pad < 4 { 0x95 + deck } else { 0x99 + deck };
    let base = (pad % 4) * 0x13;
    (pch, base + off)
}

impl PhysicalLed {
    /// Returns the MIDI `(status, data1)` address for this physical LED.
    pub const fn address(self) -> (u8, u8) {
        match self {
            PhysicalLed::Play(d) => (0x90 + d, 0x00),
            PhysicalLed::Cue(d) => (0x90 + d, 0x01),
            PhysicalLed::LoopIn(d) => (0x90 + d, 0x06),
            PhysicalLed::LoopOut(d) => (0x90 + d, 0x07),
            PhysicalLed::ReloopExit(d) => (0x90 + d, 0x08),
            PhysicalLed::MasterTempo(d) => (0x90 + d, 0x11),
            PhysicalLed::Vinyl(d) => (0x90 + d, 0x12),
            PhysicalLed::TempoReset(d) => (0x90 + d, 0x13),
            PhysicalLed::KeySync(d) => (0x90 + d, 0x14),
            PhysicalLed::Quantize(d) => (0x90 + d, 0x1A),
            PhysicalLed::Master(d) => (0x90 + d, 0x1E),
            PhysicalLed::Sync(d) => (0x90 + d, 0x1F),
            PhysicalLed::PadModeHotCue(d) => (0x90 + d, 0x22),
            PhysicalLed::PadModeBeatLoop(d) => (0x90 + d, 0x23),
            PhysicalLed::PadModePadFx(d) => (0x90 + d, 0x24),
            PhysicalLed::PadModeBeatJump(d) => (0x90 + d, 0x25),
            PhysicalLed::PadModeKeyboard(d) => (0x90 + d, 0x26),
            PhysicalLed::PadModeStems(d) => (0x90 + d, 0x27),
            PhysicalLed::PadModeKeyShift(d) => (0x90 + d, 0x28),
            PhysicalLed::PadModeSampler(d) => (0x90 + d, 0x29),
            PhysicalLed::SlipReverse(d) => (0x90 + d, 0x21),
            PhysicalLed::Slip(d) => (0x90 + d, 0x2C),
            PhysicalLed::Load(d) => (0x90 + d, 0x51),
            PhysicalLed::LoadedIndicator(d) => (0x9D, d),
            PhysicalLed::PadFxBank1(d) => (0x99 + d, 0x08),
            PhysicalLed::PadFxBank2(d) => (0x99 + d, 0x1B),
            PhysicalLed::HotCuePad { deck, pad } => pad_addr(deck, pad, 0x00),
            PhysicalLed::BeatLoopPad { deck, pad } => pad_addr(deck, pad, 0x02),
            PhysicalLed::BeatLoopShiftPad { deck, pad } => pad_addr(deck, pad, 0x03),
            PhysicalLed::PadFxPad { deck, page_off, pad } => pad_addr(deck, pad, page_off),
            PhysicalLed::BeatJumpPad { deck, pad } => pad_addr(deck, pad, 0x09),
            PhysicalLed::StemsPad { deck, pad } => pad_addr(deck, pad, 0x0D),
            PhysicalLed::KeyShiftPad { deck, pad } => pad_addr(deck, pad, 0x0F),
            PhysicalLed::SamplerPad { deck, pad } => pad_addr(deck, pad, 0x11),
        }
    }

    /// Map a deck + logical [`ControlId`] to its physical LED, if one exists.
    pub const fn for_control(deck: u8, control: ControlId) -> Option<Self> {
        match control {
            ControlId::Play => Some(PhysicalLed::Play(deck)),
            ControlId::Cue => Some(PhysicalLed::Cue(deck)),
            ControlId::Sync => Some(PhysicalLed::Sync(deck)),
            ControlId::Master => Some(PhysicalLed::Master(deck)),
            ControlId::KeySync => Some(PhysicalLed::KeySync(deck)),
            ControlId::Keylock => Some(PhysicalLed::MasterTempo(deck)),
            ControlId::PitchReset => Some(PhysicalLed::TempoReset(deck)),
            ControlId::Quantize => Some(PhysicalLed::Quantize(deck)),
            ControlId::Slip => Some(PhysicalLed::Slip(deck)),
            ControlId::LoopIn => Some(PhysicalLed::LoopIn(deck)),
            ControlId::LoopOut => Some(PhysicalLed::LoopOut(deck)),
            ControlId::Reloop => Some(PhysicalLed::ReloopExit(deck)),
            ControlId::Load => Some(PhysicalLed::Load(deck)),
            _ => None,
        }
    }

    /// Enumerate every XDJ-AZ physical LED driven across all 4 decks.
    pub fn all() -> Vec<PhysicalLed> {
        let mut out = Vec::with_capacity(DECKS * 113);
        for d in 0..DECKS as u8 {
            out.extend_from_slice(&[
                PhysicalLed::Play(d),
                PhysicalLed::Cue(d),
                PhysicalLed::LoopIn(d),
                PhysicalLed::LoopOut(d),
                PhysicalLed::ReloopExit(d),
                PhysicalLed::MasterTempo(d),
                PhysicalLed::Vinyl(d),
                PhysicalLed::TempoReset(d),
                PhysicalLed::KeySync(d),
                PhysicalLed::Quantize(d),
                PhysicalLed::Master(d),
                PhysicalLed::Sync(d),
                PhysicalLed::PadModeHotCue(d),
                PhysicalLed::PadModeBeatLoop(d),
                PhysicalLed::PadModePadFx(d),
                PhysicalLed::PadModeBeatJump(d),
                PhysicalLed::PadModeKeyboard(d),
                PhysicalLed::PadModeStems(d),
                PhysicalLed::PadModeKeyShift(d),
                PhysicalLed::PadModeSampler(d),
                PhysicalLed::SlipReverse(d),
                PhysicalLed::Slip(d),
                PhysicalLed::Load(d),
                PhysicalLed::LoadedIndicator(d),
                PhysicalLed::PadFxBank1(d),
                PhysicalLed::PadFxBank2(d),
            ]);
            for pad in 0..8u8 {
                out.push(PhysicalLed::HotCuePad { deck: d, pad });
                out.push(PhysicalLed::BeatLoopPad { deck: d, pad });
                out.push(PhysicalLed::BeatLoopShiftPad { deck: d, pad });
                for page_off in 0x04u8..=0x07 {
                    out.push(PhysicalLed::PadFxPad { deck: d, page_off, pad });
                }
                out.push(PhysicalLed::BeatJumpPad { deck: d, pad });
                out.push(PhysicalLed::StemsPad { deck: d, pad });
                out.push(PhysicalLed::KeyShiftPad { deck: d, pad });
                out.push(PhysicalLed::SamplerPad { deck: d, pad });
            }
        }
        out
    }

    /// Panics if any two [`PhysicalLed`] variants share the same MIDI `(status, data1)` address.
    pub fn assert_unique_addresses() {
        let mut seen: BTreeMap<(u8, u8), PhysicalLed> = BTreeMap::new();
        for led in Self::all() {
            let addr = led.address();
            if let Some(prev) = seen.insert(addr, led) {
                panic!(
                    "XDJ-AZ LED address collision at ({:#04x}, {:#04x}): {:?} vs {:?}",
                    addr.0, addr.1, prev, led
                );
            }
        }
    }
}

/// Active refusal double-blink tracker (`450 ms`: ON 0..90, OFF 90..180, ON 180..270, OFF 270..360, ON 360..450 ms).
#[derive(Clone, Debug, Default)]
pub struct RefusalFlash {
    started_at: BTreeMap<PhysicalLed, f64>,
}

impl RefusalFlash {
    pub fn new() -> Self {
        Self::default()
    }

    /// Start (or restart) a 450 ms refusal double-blink on `led`.
    pub fn trigger_led(&mut self, led: PhysicalLed, now_s: f64) {
        self.started_at.insert(led, now_s);
    }

    /// Start (or restart) a 450 ms refusal double-blink for `(deck, control)`.
    pub fn trigger_control(&mut self, deck: u8, control: ControlId, now_s: f64) {
        if let Some(led) = PhysicalLed::for_control(deck, control) {
            self.trigger_led(led, now_s);
        }
    }

    /// Sample the override velocity for `led` at `now_s`, or `None` when inactive/expired.
    pub fn sample(&self, led: PhysicalLed, now_s: f64) -> Option<u8> {
        let &start = self.started_at.get(&led)?;
        let dt = now_s - start;
        if !(0.0..REFUSAL_FLASH_DURATION_S).contains(&dt) {
            return None;
        }
        let step = (dt / REFUSAL_STEP_S).floor() as u32;
        Some(if step % 2 == 0 { 0x7F } else { 0x00 })
    }

    /// True if `led` currently has an active refusal flash at `now_s`.
    pub fn is_active(&self, led: PhysicalLed, now_s: f64) -> bool {
        self.sample(led, now_s).is_some()
    }

    /// Drop flashes that have completed.
    pub fn prune(&mut self, now_s: f64) {
        self.started_at
            .retain(|_, &mut start| (0.0..REFUSAL_FLASH_DURATION_S).contains(&(now_s - start)));
    }

    /// Clear all active flashes (e.g. on disconnect).
    pub fn clear(&mut self) {
        self.started_at.clear();
    }
}

/// Controller-side state needed to project the XDJ-AZ LED surface.
#[derive(Clone, Debug)]
pub struct SurfaceState<'a> {
    pub vinyl: &'a [bool; DECKS],
    pub tempo_reset: &'a [bool; DECKS],
    pub pad_mode: &'a [PadMode; DECKS],
    pub prev_pad_mode: &'a [PadMode; DECKS],
    pub pad_fx_bank: &'a [u8; DECKS],
    pub pad_fx_page: &'a [u8; DECKS],
    pub stem_solo: &'a [bool; DECKS],
    pub slip_reverse: &'a [bool; DECKS],
    pub refusal: &'a RefusalFlash,
}

fn pad_mode_offset(mode: PadMode, bank: u8, page: u8) -> Option<u8> {
    match mode {
        PadMode::HotCue => Some(0x00),
        PadMode::BeatLoop => Some(0x02),
        PadMode::PadFx => Some(match (bank, page) {
            (0, 0) => 0x04,
            (0, 1) => 0x05,
            (1, 0) => 0x06,
            _ => 0x07,
        }),
        PadMode::BeatJump => Some(0x09),
        PadMode::Stems => Some(0x0D),
        PadMode::KeyShift => Some(0x0F),
        PadMode::Sampler => Some(0x11),
        PadMode::Keyboard => None,
    }
}

const ALL_PAD_OFFSETS: [u8; 11] = [0x00, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x09, 0x0D, 0x0F, 0x11];

fn pad_mode_velocity(snap: &Snapshot, state: &SurfaceState<'_>, deck: u8, pad: usize, off: u8) -> u8 {
    let i = deck as usize;
    let p = pad as u8;
    let s = &snap.decks[i];
    match off {
        0x00 => {
            if !s.hotcues[pad].is_nan() {
                HOT_CUE_COLORS[pad]
            } else {
                0x00
            }
        }
        0x02 | 0x03 => {
            if s.loop_is(PAD_LOOP_BEATS[pad]) {
                BEAT_LOOP_ON
            } else if s.loaded {
                BEAT_LOOP_DIM
            } else {
                0x00
            }
        }
        0x04..=0x07 => {
            let bank = if off <= 0x05 { 0 } else { 1 };
            let page = off % 2;
            let table = if bank == 0 {
                &crate::controller::rekordbox::PAD_FX1
            } else {
                &crate::controller::rekordbox::PAD_FX2
            };
            let (name, beats) = table[pad + 8 * page as usize];
            let fx = &snap.fx[crate::fx::PAD_UNIT];
            let active = fx.on
                && fx.channel == deck
                && serde_json::from_value::<crate::fx::FxKind>(serde_json::Value::String(name.into()))
                    .is_ok_and(|k| k == fx.kind)
                && (fx.beats - beats).abs() < 1e-9;
            if active {
                PAD_FX_ON
            } else {
                PAD_FX_DIM
            }
        }
        0x09 => {
            if s.loaded {
                BEAT_JUMP_COLORS[pad]
            } else {
                0x00
            }
        }
        0x0D => {
            if !s.stems.ready {
                0x00
            } else {
                match PAD_STEMS[pad] {
                    Some(st) => {
                        if s.stems.on[st as usize] {
                            STEM_ACTIVE_COLORS[st as usize]
                        } else {
                            STEM_MUTED_DIM
                        }
                    }
                    None if pad == PAD_STEMS_MODE => {
                        if state.stem_solo[i] {
                            0x34
                        } else {
                            STEM_MUTED_DIM
                        }
                    }
                    None if pad == PAD_STEMS_RESET => STEM_ACTIVE_COLORS[0],
                    None => 0x00,
                }
            }
        }
        0x0F => {
            if (s.key_shift - PAD_KEY_SHIFT[pad]).abs() < 1e-6 {
                KEY_SHIFT_ON
            } else if s.loaded {
                KEY_SHIFT_DIM
            } else {
                0x00
            }
        }
        0x11 => {
            let slot = crate::sampler::pad_slot(snap.sampler.bank, deck, p);
            let bit = 1u64 << (slot as u32 % 64);
            if snap.sampler.waiting & bit != 0 {
                if (snap.time * 12.0) as u64 % 2 == 0 {
                    SAMPLER_PLAYING
                } else {
                    SAMPLER_EMPTY_DIM
                }
            } else if snap.sampler.playing & bit != 0 {
                if (snap.time * 4.0) as u64 % 2 == 0 {
                    SAMPLER_PLAYING
                } else {
                    SAMPLER_EMPTY_DIM
                }
            } else if snap.sampler.loaded & bit != 0 {
                SAMPLER_LOADED
            } else {
                SAMPLER_EMPTY_DIM
            }
        }
        _ => 0x00,
    }
}

/// Pure projection from engine snapshot + controller surface state to `(status, data1, velocity)` MIDI LED messages.
///
/// Matches rekordbox 7 `MidiMapXDJAZ`: emits deck buttons and ONLY the active pad mode's 8 pads
/// per deck (prioritizing decks 1 & 2 ahead of decks 3 & 4), cutting full surface refreshes from
/// 452 LEDs down to ~136 LEDs so mode switches and track loads illuminate immediately.
pub fn project(snap: &Snapshot, state: &SurfaceState<'_>, blink: bool, now_s: f64) -> Vec<(u8, u8, u8)> {
    let mut out = Vec::with_capacity(DECKS * 36);
    let mut buttons_34 = Vec::with_capacity(56);
    let mut active_pads_34 = Vec::with_capacity(32);
    let push = |dst: &mut Vec<(u8, u8, u8)>, led: PhysicalLed, vel: u8| {
        let (st, n) = led.address();
        dst.push((st, n, vel));
    };
    let on = |b: bool| if b { 0x7F } else { 0x00 };

    for d in 0..DECKS as u8 {
        let i = d as usize;
        let s = &snap.decks[i];
        let btn = if d < 2 { &mut out } else { &mut buttons_34 };

        // Transport: never pitch-dark when unloaded (`UNLOADED_STANDBY = 0x01`).
        let play_vel = if !s.loaded {
            UNLOADED_STANDBY
        } else if s.playing || blink {
            0x7F
        } else {
            UNLOADED_STANDBY
        };
        let cue_vel = if !s.loaded {
            UNLOADED_STANDBY
        } else if s.at_cue || s.playing || blink {
            0x7F
        } else {
            UNLOADED_STANDBY
        };
        push(btn, PhysicalLed::Play(d), play_vel);
        push(btn, PhysicalLed::Cue(d), cue_vel);

        // MASTER and SYNC: honor active 450 ms refusal double-blink override.
        let master_vel = state
            .refusal
            .sample(PhysicalLed::Master(d), now_s)
            .unwrap_or_else(|| on(s.master));
        let sync_vel = state
            .refusal
            .sample(PhysicalLed::Sync(d), now_s)
            .unwrap_or_else(|| on(s.synced));
        push(btn, PhysicalLed::Master(d), master_vel);
        push(btn, PhysicalLed::Sync(d), sync_vel);

        push(btn, PhysicalLed::KeySync(d), on(s.key_sync));
        // AlwaysLive indicators reflect session/deck state even when unloaded.
        push(btn, PhysicalLed::MasterTempo(d), on(s.keylock));
        push(btn, PhysicalLed::Vinyl(d), on(state.vinyl[i]));
        push(btn, PhysicalLed::Quantize(d), on(s.quantize));
        push(btn, PhysicalLed::SlipReverse(d), on(state.slip_reverse[i]));
        push(btn, PhysicalLed::Slip(d), on(s.slip));

        // TEMPO RESET lights iff the toggle-to-0% lock is engaged.
        push(btn, PhysicalLed::TempoReset(d), on(state.tempo_reset[i]));

        // Loop controls (no 0x45 write — zero collision with 0x06).
        let looping = !s.loop_start.is_nan();
        let in_led = if s.loop_in_marked || s.loop_adjust == 1 { blink } else { looping };
        let out_led = if s.loop_adjust == 2 { blink } else { looping };
        let reloop_vel = if looping {
            on(blink)
        } else if s.has_last_loop {
            0x7F
        } else {
            0x00
        };
        push(btn, PhysicalLed::LoopIn(d), on(in_led));
        push(btn, PhysicalLed::LoopOut(d), on(out_led));
        push(btn, PhysicalLed::ReloopExit(d), reloop_vel);

        // Primary pad mode buttons (`0x22..=0x25`): 0x3B active, 0x01 dim inactive.
        for (led, mode) in [
            (PhysicalLed::PadModeHotCue(d), PadMode::HotCue),
            (PhysicalLed::PadModeBeatLoop(d), PadMode::BeatLoop),
            (PhysicalLed::PadModePadFx(d), PadMode::PadFx),
            (PhysicalLed::PadModeBeatJump(d), PadMode::BeatJump),
        ] {
            push(
                btn,
                led,
                if state.pad_mode[i] == mode { MODE_PRIMARY_ON } else { MODE_PRIMARY_DIM },
            );
        }

        // Shifted pad mode buttons (`0x26..=0x29`): 0x1E active, 0x00 inactive.
        for (led, mode) in [
            (PhysicalLed::PadModeKeyboard(d), PadMode::Keyboard),
            (PhysicalLed::PadModeStems(d), PadMode::Stems),
            (PhysicalLed::PadModeKeyShift(d), PadMode::KeyShift),
            (PhysicalLed::PadModeSampler(d), PadMode::Sampler),
        ] {
            push(
                btn,
                led,
                if state.pad_mode[i] == mode { MODE_SHIFT_ON } else { MODE_SHIFT_OFF },
            );
        }

        push(btn, PhysicalLed::LoadedIndicator(d), on(s.loaded));
        push(btn, PhysicalLed::Load(d), LOAD_DEFAULT);

        push(
            btn,
            PhysicalLed::PadFxBank1(d),
            on(state.pad_mode[i] == PadMode::PadFx && state.pad_fx_bank[i] == 0),
        );
        push(
            btn,
            PhysicalLed::PadFxBank2(d),
            on(state.pad_mode[i] == PadMode::PadFx && state.pad_fx_bank[i] == 1),
        );

        let active_off = pad_mode_offset(state.pad_mode[i], state.pad_fx_bank[i], state.pad_fx_page[i]);
        if let Some(off) = active_off {
            for pad in 0..8usize {
                let p = pad as u8;
                let vel = pad_mode_velocity(snap, state, d, pad, off);
                let (pch, note) = pad_addr(d, p, off);
                if d < 2 {
                    out.push((pch, note, vel));
                } else {
                    active_pads_34.push((pch, note, vel));
                }
            }
            if state.pad_mode[i] == PadMode::BeatLoop {
                for pad in 0..8usize {
                    let p = pad as u8;
                    let vel = pad_mode_velocity(snap, state, d, pad, 0x03);
                    let (pch, note) = pad_addr(d, p, 0x03);
                    if d < 2 {
                        out.push((pch, note, vel));
                    } else {
                        active_pads_34.push((pch, note, vel));
                    }
                }
            }
        }
    }

    out.extend(buttons_34);
    out.extend(active_pads_34);

    let _ = ALL_PAD_OFFSETS;
    // Touch prev_pad_mode so callers can inspect mode transitions via SurfaceState.
    let _ = state.prev_pad_mode;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_led_addresses_are_unique() {
        PhysicalLed::assert_unique_addresses();
    }

    #[test]
    fn refusal_flash_double_blinks_over_450ms() {
        let mut rf = RefusalFlash::new();
        rf.trigger_control(0, ControlId::Master, 10.0);
        assert_eq!(rf.sample(PhysicalLed::Master(0), 10.01), Some(0x7F));
        assert_eq!(rf.sample(PhysicalLed::Master(0), 10.12), Some(0x00));
        assert_eq!(rf.sample(PhysicalLed::Master(0), 10.20), Some(0x7F));
        assert_eq!(rf.sample(PhysicalLed::Master(0), 10.30), Some(0x00));
        assert_eq!(rf.sample(PhysicalLed::Master(0), 10.40), Some(0x7F));
        assert_eq!(rf.sample(PhysicalLed::Master(0), 10.46), None);
    }
}
