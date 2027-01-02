//! Bit-field codec for the 80-byte per-deck blocks inside XDJ-AZ `0x21` (`DataId::Control`) reports.
//!
//! Every field descriptor is defined once as a [`BitField`] and shared between [`encode_deck`] and
//! [`decode_control_deck`] so encoder and decoder cannot drift apart.

use crate::protocol::{
    beat_loop_beats, beat_loop_code, bpm_parts, decode_bpm, decode_time_ms, decode_u24_le, tempo_bytes, time_bytes,
    u24_le, DataId, DeckState, Key, PlayStatus, SyncMode, TempoRange,
};

pub const DECK_BLOCK_LEN: usize = 80;

/// Descriptor for a packed bit field within an 80-byte `0x21` deck block.
#[derive(Clone, Copy, Debug)]
struct BitField {
    byte: usize,
    mask: u8,
    shift: u8,
}

impl BitField {
    const fn new(byte: usize, mask: u8, shift: u8) -> Self {
        Self { byte, mask, shift }
    }

    #[inline]
    fn read(self, blk: &[u8]) -> u8 {
        (blk[self.byte] & self.mask) >> self.shift
    }

    #[inline]
    fn write(self, blk: &mut [u8], value: u8) {
        blk[self.byte] = (blk[self.byte] & !self.mask) | ((value << self.shift) & self.mask);
    }
}

const SLIP: BitField = BitField::new(4, 0x01, 0);
const PLAY_PAUSED: BitField = BitField::new(4, 0x02, 1);
const PLAY_CUED: BitField = BitField::new(4, 0x04, 2);

const AUTO_CUE: BitField = BitField::new(5, 0x04, 2);
const JOG_TOUCH: BitField = BitField::new(5, 0x10, 4);

const MASTER_TEMPO: BitField = BitField::new(6, 0x04, 2);
const TEMPO_RANGE: BitField = BitField::new(6, 0x70, 4);

const SYNC_MODE: BitField = BitField::new(7, 0x30, 4);
const MASTER: BitField = BitField::new(7, 0x80, 7);

const LOAD_PRESENCE: BitField = BitField::new(8, 0x01, 0);
const KEY_SYNC: BitField = BitField::new(8, 0x04, 2);
const QUANTIZE: BitField = BitField::new(8, 0x08, 3);

const LOADED_TAG: BitField = BitField::new(9, 0xFF, 0);
const SLIP_ACTIVE: BitField = BitField::new(10, 0x04, 2);

const LOOP_LOADED_TAG: BitField = BitField::new(11, 0xB4, 0);
const LOOP_ACTIVE: BitField = BitField::new(11, 0x08, 3);

const LOOP_CODE: BitField = BitField::new(12, 0x7F, 0);
const LOOP_INACTIVE: BitField = BitField::new(12, 0x80, 7);

const EFF_HUNDREDTHS_LO: BitField = BitField::new(50, 0x0F, 0);
const EFF_HUNDREDTHS_HI: BitField = BitField::new(50, 0xF0, 4);
const ORIG_HUNDREDTHS: BitField = BitField::new(51, 0xF0, 4);

const DECK_FLAG_59: BitField = BitField::new(59, 0xFF, 0);
const JOG_CUE_COLOR: BitField = BitField::new(60, 0xFF, 0);
const KEY_CODE: BitField = BitField::new(62, 0xFF, 0);
const KEY_SHIFT: BitField = BitField::new(63, 0xFF, 0);

const CURRENT_MS_RANGE: core::ops::Range<usize> = 13..17;
const TOTAL_MS_RANGE: core::ops::Range<usize> = 17..21;
const EFF_BPM_A_RANGE: core::ops::Range<usize> = 24..26;
const TEMPO_PCT_RANGE: core::ops::Range<usize> = 26..28;
const LOOP_IN_RANGE: core::ops::Range<usize> = 28..31;
const LOOP_OUT_RANGE: core::ops::Range<usize> = 31..34;
const CUE_MS_RANGE: core::ops::Range<usize> = 34..37;
const SLIP_MS_RANGE: core::ops::Range<usize> = 37..41;
const EFF_BPM_B_RANGE: core::ops::Range<usize> = 42..44;
const SENTINEL_44_RANGE: core::ops::Range<usize> = 44..48;
const ORIG_BPM_RANGE: core::ops::Range<usize> = 48..50;
const JOG_FL_CUE_MS_RANGE: core::ops::Range<usize> = 56..59;

const LOADED_TAG_VALUE: u8 = 0xB2;
const LOOP_LOADED_TAG_VALUE: u8 = 0xB4;
const KEY_SHIFT_BIAS: i16 = 13;

/// Encode one deck's state into its 80-byte block inside a `0x21` packet (pre-seeded with `CONTROL_TEMPLATE`).
pub(crate) fn encode_deck(blk: &mut [u8; DECK_BLOCK_LEN], d: &DeckState) {
    blk[4] = 0x00;
    SLIP.write(blk, d.slip as u8);
    blk[5] = 0x00;
    AUTO_CUE.write(blk, d.auto_cue as u8);
    JOG_TOUCH.write(blk, d.jog_touch as u8);
    TEMPO_RANGE.write(blk, d.tempo_range as u8);
    MASTER_TEMPO.write(blk, d.master_tempo as u8);
    blk[7] = 0x00;
    MASTER.write(blk, d.master as u8);
    SYNC_MODE.write(blk, d.sync_mode as u8);
    blk[8] = 0x00;
    QUANTIZE.write(blk, d.quantize as u8);
    KEY_SYNC.write(blk, d.key_sync as u8);
    LOAD_PRESENCE.write(blk, 1);
    blk[TEMPO_PCT_RANGE].copy_from_slice(&tempo_bytes(d.tempo_pct));

    if !d.loaded {
        blk[11] = 0x00;
        blk[12] = 0x80;
        blk[LOOP_IN_RANGE].copy_from_slice(&[0, 0, 0x80]);
        blk[LOOP_OUT_RANGE].copy_from_slice(&[0, 0, 0]);
        KEY_SHIFT.write(blk, KEY_SHIFT_BIAS as u8);
        return;
    }

    let status = if d.play_status == PlayStatus::Unloaded { PlayStatus::Cued } else { d.play_status };
    blk[4] = 0x00;
    PLAY_CUED.write(blk, (status == PlayStatus::Cued) as u8);
    PLAY_PAUSED.write(blk, (status == PlayStatus::Paused) as u8);
    SLIP.write(blk, d.slip as u8);

    LOADED_TAG.write(blk, LOADED_TAG_VALUE);
    blk[10] = 0x00;
    SLIP_ACTIVE.write(blk, d.slip_active as u8);

    blk[11] = 0x00;
    LOOP_LOADED_TAG.write(blk, LOOP_LOADED_TAG_VALUE);
    LOOP_ACTIVE.write(blk, d.loop_active as u8);
    LOOP_INACTIVE.write(blk, (!d.loop_active) as u8);
    LOOP_CODE.write(blk, beat_loop_code(d.loop_active, d.loop_beats));

    blk[CURRENT_MS_RANGE].copy_from_slice(&time_bytes(d.current_ms));
    blk[TOTAL_MS_RANGE].copy_from_slice(&time_bytes(d.total_ms as i64));

    let (eff_b, eff_h) = bpm_parts(d.bpm);
    let (orig_b, orig_h) = bpm_parts(if d.original_bpm > 0.0 { d.original_bpm } else { d.bpm });
    blk[EFF_BPM_A_RANGE].copy_from_slice(&eff_b);
    blk[EFF_BPM_B_RANGE].copy_from_slice(&eff_b);
    blk[ORIG_BPM_RANGE].copy_from_slice(&orig_b);
    blk[50] = 0x00;
    EFF_HUNDREDTHS_HI.write(blk, eff_h);
    EFF_HUNDREDTHS_LO.write(blk, eff_h);
    blk[51] = 0x00;
    ORIG_HUNDREDTHS.write(blk, orig_h);

    if d.loop_active {
        let mut li = u24_le(d.loop_in_ms.unwrap_or(0));
        li[2] &= 0x7f;
        blk[LOOP_IN_RANGE].copy_from_slice(&li);
        blk[LOOP_OUT_RANGE].copy_from_slice(&u24_le(d.loop_out_ms.unwrap_or(0)));
    } else {
        blk[LOOP_IN_RANGE].copy_from_slice(&[0, 0, 0x80]);
        blk[LOOP_OUT_RANGE].copy_from_slice(&[0, 0, 0]);
    }

    if let Some(ms) = d.cue_ms {
        let b = u24_le(ms);
        blk[CUE_MS_RANGE].copy_from_slice(&b);
        blk[JOG_FL_CUE_MS_RANGE].copy_from_slice(&b);
        DECK_FLAG_59.write(blk, if d.cue_kind != 0 { d.cue_kind.min(3) } else { 1 });
        JOG_CUE_COLOR.write(blk, d.cue_color.min(0x40));
    } else {
        blk[CUE_MS_RANGE].copy_from_slice(&[0; 3]);
        blk[JOG_FL_CUE_MS_RANGE].copy_from_slice(&[0; 3]);
        DECK_FLAG_59.write(blk, 0);
        JOG_CUE_COLOR.write(blk, 0);
    }
    if let Some(ms) = d.slip_ms {
        blk[SLIP_MS_RANGE].copy_from_slice(&time_bytes(ms as i64));
    }

    blk[SENTINEL_44_RANGE].copy_from_slice(&[0xff; 4]);
    KEY_CODE.write(blk, d.key.map(|k| k.code()).unwrap_or(0));
    KEY_SHIFT.write(blk, (KEY_SHIFT_BIAS + d.key_shift.clamp(-12, 12) as i16) as u8);
}

/// Decode one deck (1-based: `1..=4`) from a `0x21` (`DataId::Control`) HID report.
pub fn decode_control_deck(report: &[u8], deck_1_based: u8) -> Option<DeckState> {
    if !(1..=4).contains(&deck_1_based) || report.len() < 2 || report[1] != DataId::Control as u8 {
        return None;
    }
    let o = DECK_BLOCK_LEN * (deck_1_based as usize - 1);
    let blk = report.get(o..o + DECK_BLOCK_LEN)?;

    let loaded = LOOP_LOADED_TAG.read(blk) != 0;
    let auto_cue = AUTO_CUE.read(blk) != 0;
    let jog_touch = JOG_TOUCH.read(blk) != 0;
    let tempo_range = TempoRange::from_code(TEMPO_RANGE.read(blk));
    let tempo_pct = i16::from_le_bytes([blk[TEMPO_PCT_RANGE.start], blk[TEMPO_PCT_RANGE.start + 1]]) as f32 / 100.0;
    let master_tempo = MASTER_TEMPO.read(blk) != 0;
    let master = MASTER.read(blk) != 0;
    let sync_mode = SyncMode::from_code(SYNC_MODE.read(blk));
    let quantize = QUANTIZE.read(blk) != 0;
    let key_sync = KEY_SYNC.read(blk) != 0;
    let slip = SLIP.read(blk) != 0;

    if !loaded {
        return Some(DeckState {
            loaded: false,
            play_status: PlayStatus::Unloaded,
            tempo_range,
            tempo_pct,
            master_tempo,
            master,
            sync_mode,
            quantize,
            key_sync,
            slip,
            auto_cue,
            jog_touch,
            ..Default::default()
        });
    }

    let play_status = if PLAY_CUED.read(blk) != 0 {
        PlayStatus::Cued
    } else if PLAY_PAUSED.read(blk) != 0 {
        PlayStatus::Paused
    } else {
        PlayStatus::Playing
    };

    let slip_active = SLIP_ACTIVE.read(blk) != 0;
    let loop_active = LOOP_ACTIVE.read(blk) != 0;
    let loop_code = LOOP_CODE.read(blk);
    let loop_beats = if loop_active { beat_loop_beats(loop_code) } else { 0.0 };

    let current_ms = decode_time_ms([blk[13], blk[14], blk[15], blk[16]]);
    let total_ms = decode_time_ms([blk[17], blk[18], blk[19], blk[20]]).max(0) as u32;
    let bpm = decode_bpm([blk[24], blk[25]], EFF_HUNDREDTHS_LO.read(blk));
    let original_bpm = decode_bpm([blk[48], blk[49]], ORIG_HUNDREDTHS.read(blk));

    let (loop_in_ms, loop_out_ms) = if loop_active {
        let li = decode_u24_le([blk[28], blk[29], blk[30] & 0x7f]);
        let lo = decode_u24_le([blk[31], blk[32], blk[33]]);
        (Some(li), Some(lo))
    } else {
        (None, None)
    };

    let cue_raw = decode_u24_le([blk[34], blk[35], blk[36]]);
    let cue_kind = DECK_FLAG_59.read(blk);
    let cue_color = JOG_CUE_COLOR.read(blk);
    let cue_ms = (cue_kind != 0 || cue_raw != 0).then_some(cue_raw);

    let slip_bytes = [blk[37], blk[38], blk[39], blk[40]];
    let slip_ms = if slip_bytes != [0, 0, 0, 0] {
        Some(decode_time_ms(slip_bytes).max(0) as u32)
    } else {
        None
    };

    let key = Key::from_code(KEY_CODE.read(blk));
    let key_shift = (KEY_SHIFT.read(blk) as i16 - KEY_SHIFT_BIAS).clamp(-12, 12) as i8;

    Some(DeckState {
        loaded: true,
        play_status,
        tempo_range,
        tempo_pct,
        current_ms,
        total_ms,
        bpm,
        original_bpm,
        master_tempo,
        master,
        sync_mode,
        quantize,
        key_sync,
        key,
        key_shift,
        slip,
        slip_active,
        slip_ms,
        cue_ms,
        cue_kind,
        cue_color,
        jog_touch,
        auto_cue,
        loop_active,
        loop_in_ms,
        loop_out_ms,
        loop_beats,
    })
}

/// Return the raw `BeatLoopSetting` byte (`bits 0..=6` of byte 12) for a deck in a `0x21` report.
pub fn decode_control_loop_code(report: &[u8], deck_1_based: u8) -> Option<u8> {
    if !(1..=4).contains(&deck_1_based) || report.len() < 2 || report[1] != DataId::Control as u8 {
        return None;
    }
    let o = DECK_BLOCK_LEN * (deck_1_based as usize - 1);
    let blk = report.get(o..o + DECK_BLOCK_LEN)?;
    Some(LOOP_CODE.read(blk))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::control;

    #[test]
    fn codec_round_trips_all_fields() {
        let statuses = [PlayStatus::Playing, PlayStatus::Paused, PlayStatus::Cued];
        let ranges = [TempoRange::Pct6, TempoRange::Pct10, TempoRange::Pct16, TempoRange::Wide];
        let syncs = [SyncMode::Off, SyncMode::On, SyncMode::Blink];
        let bpms = [0.0f32, 87.42, 128.0, 174.59, 255.99, 256.0, 312.75, 999.99];

        for (idx, (&play_status, (&tempo_range, &sync_mode))) in statuses
            .iter()
            .cycle()
            .zip(ranges.iter().cycle().zip(syncs.iter().cycle()))
            .take(12)
            .enumerate()
        {
            let bpm = bpms[idx % bpms.len()];
            let orig_bpm = bpms[(idx + 3) % bpms.len()].max(1.0);
            let tempo_pct = -16.25 + idx as f32 * 3.15;
            let key_shift = -6 + idx as i8;
            let loop_active = idx % 2 == 0;
            let loop_beats = if loop_active { 4.0 } else { 0.0 };
            let slip = idx % 3 != 0;
            let cue_ms = if idx == 0 { Some(0) } else if idx == 1 { None } else { Some(1250 + idx as u32 * 500) };
            let cue_kind = if cue_ms.is_some() { if idx % 2 == 0 { 1 } else { 3 } } else { 0 };
            let cue_color = if cue_kind == 3 { 0x2e } else { 0 };
            let slip_ms = slip.then_some(4000 + idx as u32 * 250);

            let input = DeckState {
                loaded: true,
                play_status,
                tempo_range,
                tempo_pct,
                current_ms: 12_345 + idx as i64 * 1000,
                total_ms: 240_000,
                bpm,
                original_bpm: orig_bpm,
                master_tempo: idx % 2 == 1,
                master: idx % 3 == 0,
                sync_mode,
                quantize: idx % 4 < 2,
                key_sync: idx % 3 == 1,
                key: Some(Key { tonic: (idx as u8) % 12, minor: idx % 2 == 0 }),
                key_shift,
                slip,
                slip_active: slip && (idx % 2 == 0),
                slip_ms,
                cue_ms,
                cue_kind,
                cue_color,
                jog_touch: idx % 2 == 1,
                auto_cue: idx % 3 == 1,
                loop_active,
                loop_in_ms: loop_active.then_some(8_000 + idx as u32 * 100),
                loop_out_ms: loop_active.then_some(10_000 + idx as u32 * 100),
                loop_beats,
            };

            let deck_num = (idx % 4) as u8 + 1;
            let mut decks: [DeckState; 4] = Default::default();
            decks[deck_num as usize - 1] = input.clone();
            let report = control(&decks);
            let got = decode_control_deck(&report, deck_num).expect("decode deck");

            assert!(got.loaded);
            assert_eq!(got.play_status, input.play_status);
            assert_eq!(got.tempo_range, input.tempo_range);
            assert!((got.tempo_pct - input.tempo_pct).abs() < 0.011, "tempo_pct {} vs {}", got.tempo_pct, input.tempo_pct);
            assert_eq!(got.current_ms, input.current_ms);
            assert_eq!(got.total_ms, input.total_ms);
            assert!((got.bpm - input.bpm).abs() < 0.011, "bpm {} vs {}", got.bpm, input.bpm);
            assert!((got.original_bpm - input.original_bpm).abs() < 0.011, "orig {} vs {}", got.original_bpm, input.original_bpm);
            assert_eq!(got.master_tempo, input.master_tempo);
            assert_eq!(got.master, input.master);
            assert_eq!(got.sync_mode, input.sync_mode);
            assert_eq!(got.quantize, input.quantize);
            assert_eq!(got.key_sync, input.key_sync);
            assert_eq!(got.key, input.key);
            assert_eq!(got.key_shift, input.key_shift);
            assert_eq!(got.slip, input.slip);
            assert_eq!(got.slip_active, input.slip_active);
            assert_eq!(got.slip_ms, input.slip_ms);
            assert_eq!(got.cue_ms, input.cue_ms);
            assert_eq!(got.cue_kind, input.cue_kind);
            assert_eq!(got.cue_color, input.cue_color);
            assert_eq!(got.jog_touch, input.jog_touch);
            assert_eq!(got.auto_cue, input.auto_cue);
            assert_eq!(got.loop_active, input.loop_active);
            assert_eq!(got.loop_in_ms, input.loop_in_ms);
            assert_eq!(got.loop_out_ms, input.loop_out_ms);
            assert!((got.loop_beats - input.loop_beats).abs() < 1e-4);

            // Other decks remain unloaded.
            for other in 1..=4u8 {
                if other != deck_num {
                    let o = decode_control_deck(&report, other).expect("decode unloaded");
                    assert!(!o.loaded);
                    assert_eq!(o.play_status, PlayStatus::Unloaded);
                }
            }
        }

        // Unloaded deck preserves control flags (tempo range, master tempo, sync, slip, tempo_pct).
        let unloaded = DeckState {
            loaded: false,
            play_status: PlayStatus::Unloaded,
            tempo_range: TempoRange::Wide,
            tempo_pct: 4.5,
            master_tempo: true,
            master: true,
            sync_mode: SyncMode::Blink,
            quantize: true,
            key_sync: true,
            slip: true,
            ..Default::default()
        };
        let report = control(&[unloaded.clone(), DeckState::default(), DeckState::default(), DeckState::default()]);
        let got = decode_control_deck(&report, 1).expect("decode unloaded deck 1");
        assert!(!got.loaded);
        assert_eq!(got.play_status, PlayStatus::Unloaded);
        assert_eq!(got.tempo_range, TempoRange::Wide);
        assert!((got.tempo_pct - 4.5).abs() < 0.011);
        assert!(got.master_tempo);
        assert!(got.master);
        assert_eq!(got.sync_mode, SyncMode::Blink);
        assert!(got.quantize);
        assert!(got.key_sync);
        assert!(got.slip);

        // Out-of-range deck indices and wrong data IDs return None.
        assert!(decode_control_deck(&report, 0).is_none());
        assert!(decode_control_deck(&report, 5).is_none());
        assert!(decode_control_deck(&[], 1).is_none());
        let mut wrong_id = report;
        wrong_id[1] = DataId::Title as u8;
        assert!(decode_control_deck(&wrong_id, 1).is_none());
    }
}
