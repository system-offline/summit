//! AlphaTheta XDJ-AZ hardware specification constants and physical slot/gating enums.
//!
//! LED velocity values are taken directly from rekordbox 7's `MidiMapXDJAZ` tables (every RGB
//! performance pad and mode button uses its exact Pioneer velocity instead of generic full-white).

/// Physical momentary control slots tracked by [`crate::xdjaz_hold::HoldLedger`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PhysSlot {
    /// Platter capacitive touch (`9n 20`).
    JogTouch(u8),
    /// SHIFT + platter touch (`9n 48`) — kept distinct from [`PhysSlot::JogTouch`].
    ShiftJogTouch(u8),
    /// CUE button (`9n 01`).
    Cue(u8),
    /// SHIFT button (`9n 3F`).
    Shift(u8),
    /// Performance pad in HOT CUE mode (offset `0x00`).
    Hotcue { deck: u8, index: u8 },
    /// Momentary PAD FX pad (offsets `0x04..=0x07`).
    FxPad { deck: u8, slot: u8 },
    /// SHIFT + pad 1..4 build hold in PAD FX (offset `0x08`).
    BuildHold(u8),
    /// Momentary SAMPLER pad (offset `0x11`).
    SamplerPad { deck: u8, slot: u8 },
}

/// How an indicator LED behaves when its deck has no track loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadGate {
    /// Off (`0x00`) while unloaded.
    DarkWhenEmpty,
    /// Dim standby value (e.g. `UNLOADED_STANDBY = 0x01`) while unloaded.
    DimStandbyWhenEmpty(u8),
    /// Always reflects session/deck state even when no track is loaded.
    AlwaysLive,
}

// Primary pad mode buttons (`0x22..=0x25`: HotCue, BeatLoop, PadFx, BeatJump).
pub const MODE_PRIMARY_ON: u8 = 0x3B;
pub const MODE_PRIMARY_DIM: u8 = 0x01;

// Shifted pad mode buttons (`0x26..=0x29`: Keyboard, Stems, KeyShift, Sampler).
pub const MODE_SHIFT_ON: u8 = 0x1E;
pub const MODE_SHIFT_OFF: u8 = 0x00;

/// Default velocity for LOAD (`0x9051..=0x9351`) from `MidiMapXDJAZ::getLedDefaultValue`.
pub const LOAD_DEFAULT: u8 = 0x7F;

/// Dim standby velocity emitted on PLAY (`0x00`) and CUE (`0x01`) when no track is loaded.
pub const UNLOADED_STANDBY: u8 = 0x01;

/// Performance pad RGB velocities verified from rekordbox 7 `MidiMapXDJAZ`.
pub const HOT_CUE_COLORS: [u8; 8] = [0x15, 0x24, 0x05, 0x34, 0x0D, 0x1E, 0x2E, 0x30];
pub const BEAT_LOOP_ON: u8 = 0x24;
pub const BEAT_LOOP_DIM: u8 = 0x64;
/// Exact `BeatJumpView::PADCOLOR_FULL` colour table for pads 1..=8.
pub const BEAT_JUMP_COLORS: [u8; 8] = [0x25, 0x25, 0x2A, 0x2A, 0x2A, 0x2A, 0x25, 0x25];
pub const PAD_FX_ON: u8 = 0x34;
pub const PAD_FX_DIM: u8 = 0x74;
pub const KEY_SHIFT_ON: u8 = 0x3B;
pub const KEY_SHIFT_DIM: u8 = 0x45;
pub const STEM_ACTIVE_COLORS: [u8; 4] = [0x24, 0x05, 0x15, 0x34];
pub const STEM_MUTED_DIM: u8 = 0x40;
/// `SamplerControlPanel::PADCOLOR_FIXED_FULL` (bright magenta) and dim standby (+0x40).
pub const SAMPLER_PLAYING: u8 = 0x38;
pub const SAMPLER_LOADED: u8 = 0x38;
pub const SAMPLER_EMPTY_DIM: u8 = 0x78;
