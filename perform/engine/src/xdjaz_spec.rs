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

/// Mirror of `PerformColors.pads` in `mac/Sources/Summit/Perform/WaveRenderer.swift`.
/// Kept in lockstep by `scripts/contract-check.sh`.
pub const SUMMIT_HOT_CUE_RGB: [u32; 8] = [
    0xE6487E, // A: Pink
    0x32A6EA, // B: Sky Blue
    0x8ED628, // C: Lime
    0x9E60EA, // D: Purple
    0x32C458, // E: Green
    0xEB7C2A, // F: Orange
    0x28C4C4, // G: Cyan
    0xE8C828, // H: Yellow
];

/// Pioneer XDJ-AZ hardware pad RGB table decoded from rekordbox 7 `djplay::getDevicePadColor`
/// (MIDI velocities `0x01..=0x3E`, indexed as `vel - 1`).
pub const PIONEER_DEVICE_PAD_RGB: [(u8, u8, u8); 62] = [
    // 0x01..=0x09
    (0, 0, 255), (0, 28, 255), (0, 56, 255), (0, 84, 255), (0, 112, 255), (0, 140, 255), (0, 168, 255), (0, 196, 255), (0, 224, 255),
    // 0x0A..=0x15
    (0, 255, 255), (0, 255, 232), (0, 255, 209), (0, 255, 186), (0, 255, 163), (0, 255, 140), (0, 255, 117), (0, 255, 94), (0, 255, 71), (0, 255, 48), (0, 255, 26), (0, 255, 0),
    // 0x16..=0x1F
    (26, 255, 0), (51, 255, 0), (77, 255, 0), (102, 255, 0), (128, 255, 0), (153, 255, 0), (179, 255, 0), (204, 255, 0), (230, 255, 0), (255, 255, 0),
    // 0x20..=0x2A
    (255, 232, 0), (255, 209, 0), (255, 186, 0), (255, 163, 0), (255, 140, 0), (255, 117, 0), (255, 94, 0), (255, 71, 0), (255, 48, 0), (255, 26, 0), (255, 0, 0),
    // 0x2B..=0x35
    (255, 0, 23), (255, 0, 46), (255, 0, 69), (255, 0, 92), (255, 0, 115), (255, 0, 138), (255, 0, 161), (255, 0, 184), (255, 0, 207), (255, 0, 230), (255, 0, 255),
    // 0x36..=0x3E
    (230, 0, 255), (204, 0, 255), (179, 0, 255), (153, 0, 255), (128, 0, 255), (102, 0, 255), (77, 0, 255), (51, 0, 255), (26, 0, 255),
];

/// Pioneer XDJ-AZ Hot Cue pad MIDI velocities matching `SUMMIT_HOT_CUE_RGB` (verified against
/// rekordbox 7 `djplay::getDevicePadColor` and `djplay::getPadColor`).
pub const HOT_CUE_COLORS: [u8; 8] = [
    0x2E, // A: Pink     (LED #FF005C hue 338.4°, target #E6487E hue 339.5°)
    0x07, // B: Sky Blue (LED #00A8FF hue 200.5°, target #32A6EA hue 202.2°)
    0x1B, // C: Lime     (LED #99FF00 hue  84.0°, target #8ED628 hue  84.8°)
    0x3B, // D: Purple   (LED #6600FF hue 264.0°, target #9E60EA hue 267.0°)
    0x13, // E: Green    (LED #00FF30 hue 131.3°, target #32C458 hue 135.6°)
    0x25, // F: Orange   (LED #FF7500 hue  27.5°, target #EB7C2A hue  25.5°)
    0x0A, // G: Cyan     (LED #00FFFF hue 180.0°, target #28C4C4 hue 180.0°)
    0x20, // H: Yellow   (LED #FFE800 hue  54.6°, target #E8C828 hue  50.0°)
];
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

#[cfg(test)]
mod tests {
    use super::*;

    fn hue_deg(r: u8, g: u8, b: u8) -> f64 {
        let (rf, gf, bf) = (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
        let max = rf.max(gf).max(bf);
        let min = rf.min(gf).min(bf);
        let d = max - min;
        if d < 1e-12 {
            return 0.0;
        }
        let h = if (max - rf).abs() < 1e-12 {
            ((gf - bf) / d).rem_euclid(6.0)
        } else if (max - gf).abs() < 1e-12 {
            (bf - rf) / d + 2.0
        } else {
            (rf - gf) / d + 4.0
        };
        h * 60.0
    }

    #[test]
    fn hot_cue_colors_match_summit_rgb_hues() {
        let mut seen = std::collections::HashSet::new();
        for (i, &vel) in HOT_CUE_COLORS.iter().enumerate() {
            assert!((0x01..=0x3B).contains(&vel), "pad {i} velocity {vel:#x} out of RGB range");
            assert!(seen.insert(vel), "pad {i} duplicates velocity {vel:#x}");
            let (lr, lg, lb) = PIONEER_DEVICE_PAD_RGB[(vel - 1) as usize];
            let rgb = SUMMIT_HOT_CUE_RGB[i];
            let (tr, tg, tb) = (((rgb >> 16) & 0xFF) as u8, ((rgb >> 8) & 0xFF) as u8, (rgb & 0xFF) as u8);
            let led_hue = hue_deg(lr, lg, lb);
            let target_hue = hue_deg(tr, tg, tb);
            let diff = (led_hue - target_hue).abs().rem_euclid(360.0);
            let circ = diff.min(360.0 - diff);
            assert!(
                circ < 6.0,
                "pad {i} vel {vel:#x} LED hue {led_hue:.1}° differs from target #{rgb:06X} hue {target_hue:.1}° by {circ:.1}°"
            );
        }
    }
}
