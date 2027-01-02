//! Executable conformance matrix for the AlphaTheta XDJ-AZ surface, `domain`,
//! `xdjaz_spec`, `xdjaz_surface`, `control_codec`, and `Core`.
#![cfg(all(feature = "xdjaz", not(target_os = "android")))]

use std::sync::Arc;

use perform_engine::command::{AutoCueMode, Command, HotcueAction, JogMode};
use perform_engine::core::{Core, CoreHandle, Msg};
use perform_engine::domain::{
    eval_deck, is_at_cue, master_eligibility, pack_deck_rules, MasterEligibility, TempoRange,
    TransportState, AT_CUE_TOL_S,
};
use perform_engine::perform_xdjaz::{
    decode_control_deck, protocol, DeckState as AzDeckState, PlayStatus,
};
use perform_engine::state::{DeckSnap, Snapshot};
use perform_engine::xdjaz_map::{AzMapper, PadMode, PAD_LOOP_BEATS};
use perform_engine::xdjaz_spec::{
    BEAT_JUMP_COLORS, BEAT_LOOP_DIM, BEAT_LOOP_ON, HOT_CUE_COLORS, LOAD_DEFAULT, MODE_PRIMARY_DIM,
    MODE_PRIMARY_ON, MODE_SHIFT_OFF, MODE_SHIFT_ON, PAD_FX_DIM, PAD_FX_ON, SAMPLER_EMPTY_DIM,
    SAMPLER_LOADED, STEM_MUTED_DIM, UNLOADED_STANDBY,
};
use perform_engine::xdjaz_surface::PhysicalLed;
use perform_engine::Track;

const SR: u32 = 48_000;

fn new_core() -> (Core, CoreHandle) {
    let (mut c, h) = Core::new(SR);
    c.set_measure(false);
    (c, h)
}

fn clicks(bpm: f64, secs: f64) -> Vec<f32> {
    let n = (secs * SR as f64) as usize;
    let mut v = vec![0f32; 2 * n];
    let beat = 60.0 / bpm;
    let mut t = 0.0;
    while t < secs {
        let i0 = (t * SR as f64) as usize;
        for k in 0..200.min(n - i0) {
            let s = (1.0 - k as f32 / 200.0) * 0.5;
            v[2 * (i0 + k)] = s;
            v[2 * (i0 + k) + 1] = s;
        }
        t += beat;
    }
    v
}

fn load_deck(h: &mut CoreHandle, deck: u8, bpm: Option<f64>, secs: f64) {
    let t = Arc::new(Track::from_samples(clicks(bpm.unwrap_or(120.0), secs), SR, bpm));
    h.send(Msg::Load { deck, track: t, gen: deck as u64 + 1 }).unwrap();
}

fn render_frames(core: &mut Core, frames: usize) {
    let mut out = vec![0f32; 2 * frames];
    for chunk in out.chunks_mut(2 * 256) {
        core.render(chunk);
    }
}

fn loaded_snap() -> Snapshot {
    let mut s = Snapshot::default();
    for d in s.decks.iter_mut() {
        d.loaded = true;
        d.bpm = 128.0;
        d.duration = 120.0;
        d.cue_point = 0.0;
        d.position = 0.0;
        d.at_cue = true;
        d.pitch_range = 8.0;
        d.volume = 1.0;
        d.hotcues = [f64::NAN; 8];
        d.loop_start = f64::NAN;
        d.loop_end = f64::NAN;
        d.slip_position = f64::NAN;
        d.memory = [f64::NAN; perform_engine::deck::MEMORY_CUES];
    }
    s.crossfader = 0.5;
    s
}

fn led_val(leds: &[(u8, u8, u8)], status: u8, note: u8) -> Option<u8> {
    leds.iter().rev().find(|&&(st, n, _)| st == status && n == note).map(|&(_, _, v)| v)
}

fn pad_addr(deck: u8, pad: usize, off: u8) -> (u8, u8) {
    let ch = if pad < 4 { 0x95 + deck } else { 0x99 + deck };
    let base = (pad % 4) as u8 * 0x13;
    (ch, base + off)
}

fn apply_all(h: &mut CoreHandle, cmds: Vec<Command>) {
    for c in cmds {
        h.command(c).unwrap();
    }
}

fn parse_led_bytes(bytes: &[u8]) -> Vec<(u8, u8, u8)> {
    bytes.chunks_exact(3).map(|c| (c[0], c[1], c[2])).collect()
}

fn az_state_from_snap(d: &DeckSnap) -> AzDeckState {
    let play_status = if !d.loaded {
        PlayStatus::Unloaded
    } else if d.playing {
        PlayStatus::Playing
    } else if is_at_cue(d.loaded, d.position, d.cue_point) {
        PlayStatus::Cued
    } else {
        PlayStatus::Paused
    };
    AzDeckState {
        loaded: d.loaded,
        play_status,
        tempo_range: perform_engine::perform_xdjaz::TempoRange::from_percent(d.pitch_range),
        current_ms: (d.position * 1000.0).round() as i64,
        total_ms: (d.duration * 1000.0).round() as u32,
        bpm: d.bpm as f32,
        original_bpm: d.bpm as f32,
        cue_ms: d.cue_point.is_finite().then(|| (d.cue_point.max(0.0) * 1000.0).round() as u32),
        ..Default::default()
    }
}

#[test]
fn physical_led_addresses_are_unique() {
    PhysicalLed::assert_unique_addresses();
}

#[test]
fn cold_boot_empty_deck_standby_and_toggles() {
    let snap = Snapshot::default();
    let mut m = AzMapper::new();
    let leds = m.leds(&snap, false);

    // Empty deck PLAY (0x00) and CUE (0x01) emit dim standby (0x01), never dark (0x00).
    let play = led_val(&leds, 0x90, 0x00).expect("PLAY LED emitted");
    let cue = led_val(&leds, 0x90, 0x01).expect("CUE LED emitted");
    assert_eq!(play, UNLOADED_STANDBY);
    assert_ne!(play, 0x00);
    assert_eq!(cue, UNLOADED_STANDBY);
    assert_ne!(cue, 0x00);

    // LOAD (0x51) defaults to 0x7F on cold boot.
    assert_eq!(led_val(&leds, 0x90, 0x51), Some(LOAD_DEFAULT));

    // Active mode 0x22 emits MODE_PRIMARY_ON (0x3B), not 0x7F.
    let hot_cue_mode = led_val(&leds, 0x90, 0x22).expect("HOT CUE mode LED emitted");
    assert_eq!(hot_cue_mode, MODE_PRIMARY_ON);
    assert_ne!(hot_cue_mode, 0x7F);

    // VINYL (0x12), QUANTIZE (0x1A), and SLIP (0x2C) follow live toggles.
    assert_eq!(led_val(&leds, 0x90, 0x12), Some(0x7F));
    assert_eq!(led_val(&leds, 0x90, 0x1A), Some(0x00));
    assert_eq!(led_val(&leds, 0x90, 0x2C), Some(0x00));

    let _ = m.feed(&[0x90, 0x12, 0x7F], &snap);
    let mut toggled = snap;
    toggled.decks[0].quantize = true;
    toggled.decks[0].slip = true;
    let leds_after = m.leds(&toggled, false);
    assert_eq!(led_val(&leds_after, 0x90, 0x12), Some(0x00));
    assert_eq!(led_val(&leds_after, 0x90, 0x1A), Some(0x7F));
    assert_eq!(led_val(&leds_after, 0x90, 0x2C), Some(0x7F));
}

#[test]
fn five_deck_states_and_other_deck_playing() {
    let m = AzMapper::new();

    // 1. Empty
    let empty_snap = Snapshot::default();
    let empty_eval = eval_deck(&empty_snap, 0);
    assert_eq!(empty_eval.transport, TransportState::Empty);
    assert_eq!(master_eligibility(&empty_snap, 0), MasterEligibility::NoTrack);
    let empty_leds = m.leds(&empty_snap, false);
    assert_eq!(led_val(&empty_leds, 0x90, 0x00), Some(UNLOADED_STANDBY));
    assert_eq!(led_val(&empty_leds, 0x90, 0x01), Some(UNLOADED_STANDBY));

    // 2. LoadedNoGrid
    let mut no_grid = loaded_snap();
    no_grid.decks[0].bpm = 0.0;
    no_grid.decks[0].at_cue = true;
    let no_grid_eval = eval_deck(&no_grid, 0);
    assert_eq!(no_grid_eval.master, MasterEligibility::NoBpm);
    assert_eq!(master_eligibility(&no_grid, 0), MasterEligibility::NoBpm);
    let ng_off = m.leds(&no_grid, false);
    let ng_on = m.leds(&no_grid, true);
    assert_eq!(led_val(&ng_off, 0x90, 0x00), Some(UNLOADED_STANDBY));
    assert_eq!(led_val(&ng_on, 0x90, 0x00), Some(0x7F));
    assert_eq!(led_val(&ng_off, 0x90, 0x01), Some(0x7F));

    // 3. PausedAtCue
    let mut at_cue = loaded_snap();
    at_cue.decks[0].position = 4.0;
    at_cue.decks[0].cue_point = 4.0;
    at_cue.decks[0].at_cue = true;
    let at_cue_eval = eval_deck(&at_cue, 0);
    assert_eq!(at_cue_eval.transport, TransportState::PausedAtCue);
    let (bits, leader) = pack_deck_rules(at_cue_eval);
    assert_eq!(bits & 0x07, TransportState::PausedAtCue as u8);
    assert_eq!((bits >> 3) & 0x03, 0);
    assert_eq!(leader, -1);
    let ac_off = m.leds(&at_cue, false);
    let ac_on = m.leds(&at_cue, true);
    assert_eq!(led_val(&ac_off, 0x90, 0x00), Some(UNLOADED_STANDBY));
    assert_eq!(led_val(&ac_on, 0x90, 0x00), Some(0x7F));
    assert_eq!(led_val(&ac_off, 0x90, 0x01), Some(0x7F));
    assert_eq!(led_val(&ac_on, 0x90, 0x01), Some(0x7F));

    // 4. PausedElsewhere
    let mut elsewhere = at_cue;
    elsewhere.decks[0].position = 12.0;
    elsewhere.decks[0].at_cue = false;
    let ew_eval = eval_deck(&elsewhere, 0);
    assert_eq!(ew_eval.transport, TransportState::PausedElsewhere);
    let ew_off = m.leds(&elsewhere, false);
    let ew_on = m.leds(&elsewhere, true);
    assert_eq!(led_val(&ew_off, 0x90, 0x00), Some(UNLOADED_STANDBY));
    assert_eq!(led_val(&ew_on, 0x90, 0x00), Some(0x7F));
    assert_eq!(led_val(&ew_off, 0x90, 0x01), Some(UNLOADED_STANDBY));
    assert_eq!(led_val(&ew_on, 0x90, 0x01), Some(0x7F));

    // 5. Playing + OtherDeckPlaying on deck 1
    let mut playing = loaded_snap();
    playing.decks[0].playing = true;
    playing.decks[0].position = 8.0;
    playing.decks[0].at_cue = false;
    let pl_eval = eval_deck(&playing, 0);
    assert_eq!(pl_eval.transport, TransportState::Playing);
    assert_eq!(master_eligibility(&playing, 0), MasterEligibility::Allowed);
    assert_eq!(master_eligibility(&playing, 1), MasterEligibility::AnotherDeckPlaying { leader: 0 });
    let pl_leds = m.leds(&playing, false);
    assert_eq!(led_val(&pl_leds, 0x90, 0x00), Some(0x7F));
    assert_eq!(led_val(&pl_leds, 0x90, 0x01), Some(0x7F));

    // TempoRange mapping check keeps domain enum wired.
    assert_eq!(TempoRange::from_percent_nearest(6.0), TempoRange::Pct6);
}

#[test]
fn pad_colors_mode_buttons_and_mode_switch_clearing() {
    let mut s = loaded_snap();
    s.decks[0].hotcues = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    s.decks[0].loop_start = 10.0;
    s.decks[0].loop_end = 12.0;
    s.decks[0].loop_beats = PAD_LOOP_BEATS[4]; // 4 beats

    let mut m = AzMapper::new();
    let hc_leds = m.leds(&s, false);

    // Primary mode buttons 0x22..=0x25 use 0x3B active / 0x01 inactive.
    assert_eq!(led_val(&hc_leds, 0x90, 0x22), Some(MODE_PRIMARY_ON));
    for note in 0x23..=0x25 {
        assert_eq!(led_val(&hc_leds, 0x90, note), Some(MODE_PRIMARY_DIM));
    }
    // Shift mode buttons 0x26..=0x29 use 0x1E active / 0x00 inactive.
    for note in 0x26..=0x29 {
        assert_eq!(led_val(&hc_leds, 0x90, note), Some(MODE_SHIFT_OFF));
    }

    // Hot Cue pads emit distinct RGB colors in 0x01..=0x3B matching HOT_CUE_COLORS.
    for pad in 0..8 {
        let (st, n) = pad_addr(0, pad, 0x00);
        let color = led_val(&hc_leds, st, n).expect("hot cue pad LED");
        assert_eq!(color, HOT_CUE_COLORS[pad]);
        assert!((0x01..=0x3B).contains(&color), "pad {pad} color {color:#x} out of RGB range");
    }

    // All pad modes are populated simultaneously even while HotCue is active.
    for pad in 0..8 {
        let (st_bl, n_bl) = pad_addr(0, pad, 0x02);
        let (st_bl_sh, n_bl_sh) = pad_addr(0, pad, 0x03);
        let want_bl = if pad == 4 { BEAT_LOOP_ON } else { BEAT_LOOP_DIM };
        assert_eq!(led_val(&hc_leds, st_bl, n_bl), Some(want_bl));
        assert_eq!(led_val(&hc_leds, st_bl_sh, n_bl_sh), Some(want_bl));

        let (st_bj, n_bj) = pad_addr(0, pad, 0x09);
        assert_eq!(led_val(&hc_leds, st_bj, n_bj), Some(BEAT_JUMP_COLORS[pad]));
        assert!((0x01..=0x3B).contains(&BEAT_JUMP_COLORS[pad]), "BeatJump uses bright PADCOLOR_FULL");

        let (st_sm, n_sm) = pad_addr(0, pad, 0x11);
        assert_eq!(led_val(&hc_leds, st_sm, n_sm), Some(SAMPLER_EMPTY_DIM));
    }

    // Output order: Deck 1 & 2 buttons + active pads precede Deck 3 & 4 buttons,
    // which precede remaining inactive pad registers.
    let first_deck3_btn = hc_leds
        .iter()
        .position(|&(st, n, _)| st == 0x92 && n == 0x00)
        .expect("deck 3 PLAY present");
    let first_deck1_inactive_pad = hc_leds
        .iter()
        .position(|&(st, n, _)| (st, n) == pad_addr(0, 0, 0x02))
        .expect("deck 1 inactive BeatLoop pad present");
    let deck1_active_pad = hc_leds
        .iter()
        .position(|&(st, n, _)| (st, n) == pad_addr(0, 0, 0x00))
        .expect("deck 1 active HotCue pad present");
    assert!(deck1_active_pad < first_deck3_btn);
    assert!(first_deck3_btn < first_deck1_inactive_pad);

    // Loaded sampler slot lights bright SAMPLER_LOADED (0x38).
    let mut s_samp = s;
    let slot0 = perform_engine::sampler::pad_slot(s_samp.sampler.bank, 0, 0);
    s_samp.sampler.loaded |= 1u64 << (slot0 as u32 % 64);
    let samp_leds = m.leds(&s_samp, false);
    let (st_s0, n_s0) = pad_addr(0, 0, 0x11);
    let (st_s1, n_s1) = pad_addr(0, 1, 0x11);
    assert_eq!(led_val(&samp_leds, st_s0, n_s0), Some(SAMPLER_LOADED));
    assert_eq!(led_val(&samp_leds, st_s1, n_s1), Some(SAMPLER_EMPTY_DIM));

    // Prime LED cache so switching mode updates mode buttons without wiping inactive pad tables.
    let _ = m.led_updates(&s, false, true);

    // Switch to BeatLoop (0x23): HotCue pad tables remain populated (re-asserted at their color, never zeroed).
    let _ = m.feed(&[0x90, 0x23, 0x7F], &s);
    assert_eq!(m.pad_mode[0], PadMode::BeatLoop);
    let delta = parse_led_bytes(&m.led_updates(&s, false, false));
    for pad in 0..8 {
        let (st, n) = pad_addr(0, pad, 0x00);
        assert_eq!(led_val(&delta, st, n), Some(HOT_CUE_COLORS[pad]), "HotCue pad {pad} stays populated across mode switch");
    }
    let bl_leds = m.leds(&s, false);
    assert_eq!(led_val(&bl_leds, 0x90, 0x22), Some(MODE_PRIMARY_DIM));
    assert_eq!(led_val(&bl_leds, 0x90, 0x23), Some(MODE_PRIMARY_ON));
    for pad in 0..8 {
        let (st, n) = pad_addr(0, pad, 0x02);
        let (st_sh, n_sh) = pad_addr(0, pad, 0x03);
        let want = if pad == 4 { BEAT_LOOP_ON } else { BEAT_LOOP_DIM };
        assert_eq!(led_val(&bl_leds, st, n), Some(want));
        assert_eq!(led_val(&bl_leds, st_sh, n_sh), Some(want));
    }

    // Switch to BeatJump (0x25).
    let _ = m.feed(&[0x90, 0x25, 0x7F], &s);
    let bj_leds = m.leds(&s, false);
    for pad in 0..8 {
        let (st, n) = pad_addr(0, pad, 0x09);
        assert_eq!(led_val(&bj_leds, st, n), Some(BEAT_JUMP_COLORS[pad]));
    }

    // Switch to PadFx (0x24).
    let _ = m.feed(&[0x90, 0x24, 0x7F], &s);
    let pfx_leds = m.leds(&s, false);
    for pad in 0..8 {
        let (st, n) = pad_addr(0, pad, 0x04);
        assert_eq!(led_val(&pfx_leds, st, n), Some(PAD_FX_DIM));
    }
    // Activate Pad FX slot 0 on deck 0 and check PAD_FX_ON (0x34).
    let (name, beats) = perform_engine::controller::rekordbox::PAD_FX1[0];
    s.fx[perform_engine::fx::PAD_UNIT].on = true;
    s.fx[perform_engine::fx::PAD_UNIT].channel = 0;
    s.fx[perform_engine::fx::PAD_UNIT].beats = beats;
    s.fx[perform_engine::fx::PAD_UNIT].kind =
        serde_json::from_value(serde_json::Value::String(name.into())).unwrap();
    let pfx_on_leds = m.leds(&s, false);
    let (st, n) = pad_addr(0, 0, 0x04);
    assert_eq!(led_val(&pfx_on_leds, st, n), Some(PAD_FX_ON));

    // Shifted mode button Stems (0x27) emits MODE_SHIFT_ON (0x1E), and muted stem emits STEM_MUTED_DIM (0x40).
    let _ = m.feed(&[0x90, 0x27, 0x7F], &s);
    s.decks[0].stems.ready = true;
    s.decks[0].stems.on[0] = false;
    let stem_leds = m.leds(&s, false);
    assert_eq!(led_val(&stem_leds, 0x90, 0x27), Some(MODE_SHIFT_ON));
    let (st, n) = pad_addr(0, 0, 0x0D);
    assert_eq!(led_val(&stem_leds, st, n), Some(STEM_MUTED_DIM));
}

#[test]
fn master_allowed_and_refusal_double_blink() {
    let (mut core, mut h) = new_core();
    load_deck(&mut h, 0, Some(128.0), 30.0);
    load_deck(&mut h, 1, Some(124.0), 30.0);
    load_deck(&mut h, 2, None, 30.0);
    render_frames(&mut core, 512);

    // Sole stopped gridded deck is allowed to become MASTER.
    let mut m = AzMapper::new();
    let s0 = h.snapshot();
    assert_eq!(master_eligibility(&s0, 0), MasterEligibility::Allowed);
    let cmds = m.feed_at(&[0x90, 0x1E, 0x7F], &s0, 1.0);
    assert_eq!(cmds, vec![Command::Master { deck: 0 }]);
    apply_all(&mut h, cmds);
    render_frames(&mut core, 256);

    // Start playing deck 0 and confirm MASTER stays allowed on deck 0.
    h.command(Command::Play { deck: 0 }).unwrap();
    render_frames(&mut core, 256);
    let s1 = h.snapshot();
    assert_eq!(master_eligibility(&s1, 0), MasterEligibility::Allowed);

    // Stopped gridded deck 1 while deck 0 plays -> refused with AnotherDeckPlaying + RefusalFlash.
    assert_eq!(master_eligibility(&s1, 1), MasterEligibility::AnotherDeckPlaying { leader: 0 });
    let refused = m.feed_at(&[0x91, 0x1E, 0x7F], &s1, 2.0);
    assert!(refused.is_empty(), "MASTER on stopped deck must be refused while another plays");
    let mut saw_on = false;
    let mut saw_off = false;
    for dt in [0.01, 0.12, 0.24, 0.36, 0.46] {
        let _ = m.feed_at(&[], &s1, 2.0 + dt);
        match led_val(&m.leds(&s1, false), 0x91, 0x1E) {
            Some(v) if v > 0 => saw_on = true,
            Some(0) => saw_off = true,
            _ => {}
        }
    }
    assert!(saw_on && saw_off, "MASTER refusal must double-blink over 450 ms");

    // Gridless deck 2 -> refused with NoBpm.
    assert_eq!(master_eligibility(&s1, 2), MasterEligibility::NoBpm);
    let refused_ng = m.feed_at(&[0x92, 0x1E, 0x7F], &s1, 3.0);
    assert!(refused_ng.is_empty(), "MASTER on gridless deck must be refused");
}

#[test]
fn at_cue_10ms_exact_agreement_across_domain_core_leds_and_0x21() {
    assert!((AT_CUE_TOL_S - 0.010).abs() < 1e-9);
    let (mut core, mut h) = new_core();
    load_deck(&mut h, 0, Some(120.0), 30.0);
    render_frames(&mut core, 256);
    h.command(Command::SetCue { deck: 0, seconds: 5.0 }).unwrap();
    render_frames(&mut core, 256);

    let m = AzMapper::new();

    // cue + 0.005 s: every surface agrees true / Cued.
    h.command(Command::Seek { deck: 0, seconds: 5.005 }).unwrap();
    render_frames(&mut core, 256);
    let s_in = h.snapshot();
    let d_in = &s_in.decks[0];
    assert!(is_at_cue(d_in.loaded, d_in.position, d_in.cue_point));
    assert!(d_in.at_cue);
    assert_eq!(led_val(&m.leds(&s_in, false), 0x90, 0x01), Some(0x7F));
    assert_eq!(led_val(&m.leds(&s_in, true), 0x90, 0x01), Some(0x7F));
    let report_in = protocol::control(&[
        az_state_from_snap(d_in),
        AzDeckState::default(),
        AzDeckState::default(),
        AzDeckState::default(),
    ]);
    assert_eq!(decode_control_deck(&report_in, 1).unwrap().play_status, PlayStatus::Cued);

    // cue + 0.015 s: every surface agrees false / Paused (no silent cue overwrite mismatch).
    h.command(Command::Seek { deck: 0, seconds: 5.015 }).unwrap();
    render_frames(&mut core, 256);
    let s_out = h.snapshot();
    let d_out = &s_out.decks[0];
    assert!(!is_at_cue(d_out.loaded, d_out.position, d_out.cue_point));
    assert!(!d_out.at_cue);
    assert_eq!(led_val(&m.leds(&s_out, false), 0x90, 0x01), Some(UNLOADED_STANDBY));
    assert_eq!(led_val(&m.leds(&s_out, true), 0x90, 0x01), Some(0x7F));
    let report_out = protocol::control(&[
        az_state_from_snap(d_out),
        AzDeckState::default(),
        AzDeckState::default(),
        AzDeckState::default(),
    ]);
    assert_eq!(decode_control_deck(&report_out, 1).unwrap().play_status, PlayStatus::Paused);
}

#[test]
fn gridless_sync_refuses_and_keeps_tempo_fader_live() {
    let (mut core, mut h) = new_core();
    load_deck(&mut h, 0, None, 30.0);
    render_frames(&mut core, 256);

    let mut m = AzMapper::new();
    let s = h.snapshot();
    assert!(!s.decks[0].synced);

    // SYNC press on gridless deck is refused and does not enable synced.
    let sync_cmds = m.feed_at(&[0x90, 0x1F, 0x7F], &s, 1.0);
    assert!(sync_cmds.is_empty(), "gridless SYNC must be refused");
    apply_all(&mut h, sync_cmds);
    render_frames(&mut core, 256);
    let after = h.snapshot();
    assert!(!after.decks[0].synced);

    // Tempo fader keeps emitting Command::Pitch.
    let fader_cmds = m.feed_at(&[0xB0, 0x00, 0x60, 0xB0, 0x20, 0x00], &after, 1.1);
    assert!(
        matches!(fader_cmds.as_slice(), [Command::Pitch { deck: 0, value }] if *value > 0.0),
        "unexpected fader cmds: {fader_cmds:?}"
    );
}

#[test]
fn shift_jog_touch_on_playing_deck_does_not_scratch_or_stop() {
    let (mut core, mut h) = new_core();
    load_deck(&mut h, 0, Some(128.0), 30.0);
    render_frames(&mut core, 256);
    h.command(Command::Play { deck: 0 }).unwrap();
    render_frames(&mut core, 256);

    let mut m = AzMapper::new();
    let s = h.snapshot();
    assert!(s.decks[0].playing);

    let cmds = m.feed_at(&[0x90, 0x48, 0x7F], &s, 1.0);
    assert!(
        !cmds.iter().any(|c| matches!(c, Command::JogTouch { deck: 0, down: true })),
        "SHIFT + JogTouch must not engage scratch on a playing deck: {cmds:?}"
    );
    apply_all(&mut h, cmds);
    let jog_cmds = m.feed_at(&[0xB0, 0x22, 0x41], &h.snapshot(), 1.01);
    assert!(
        !jog_cmds.iter().any(|c| matches!(c, Command::Jog { mode: JogMode::Scratch, .. })),
        "jog move after SHIFT + JogTouch must not scratch: {jog_cmds:?}"
    );
    render_frames(&mut core, 1024);
    let after = h.snapshot();
    assert!(after.decks[0].playing);
    assert!(!after.decks[0].scratch);
}

#[test]
fn held_hot_cue_gate_releases_across_mode_and_deck_switch() {
    let mut s = loaded_snap();
    s.decks[0].hotcues[0] = 2.0;

    // Case 1: switch pad mode from HotCue to BeatLoop while holding pad 1.
    let mut m = AzMapper::new();
    let press = m.feed(&[0x95, 0x00, 0x7F], &s);
    assert_eq!(press, vec![Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Trigger, seconds: None }]);
    let sw = m.feed(&[0x90, 0x23, 0x7F], &s);
    assert_eq!(sw, vec![Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Release, seconds: None }]);
    let rel = m.feed(&[0x95, 0x02, 0x00], &s);
    assert!(rel.is_empty(), "pad release after mode switch must not double-release: {rel:?}");
    assert!(m.let_go().is_empty());

    // Case 2: switch to DECK 3 (pad 1 release arrives on channel 7).
    let mut m2 = AzMapper::new();
    let press2 = m2.feed(&[0x95, 0x00, 0x7F], &s);
    assert_eq!(press2, vec![Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Trigger, seconds: None }]);
    let rel2 = m2.feed(&[0x97, 0x00, 0x00], &s);
    assert_eq!(rel2, vec![Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Release, seconds: None }]);
    assert!(m2.let_go().is_empty());
}

#[test]
fn slip_pause_stops_without_advancing_shadow() {
    let (mut core, mut h) = new_core();
    load_deck(&mut h, 0, Some(120.0), 30.0);
    render_frames(&mut core, 256);
    h.command(Command::Slip { deck: 0, on: true }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render_frames(&mut core, SR as usize);

    let before = h.snapshot().decks[0];
    assert!(before.playing && before.slip);
    let pause_pos = before.position;

    h.command(Command::Pause { deck: 0 }).unwrap();
    render_frames(&mut core, SR as usize);
    let after = h.snapshot().decks[0];
    assert!(!after.playing, "deck must stop on SLIP + PAUSE");
    assert!(
        after.slip_position.is_nan() || (after.slip_position - pause_pos).abs() < 0.05,
        "slip_position must not advance while paused: before={pause_pos} after={}",
        after.slip_position
    );
}

#[test]
fn cycle_auto_cue_updates_snapshot() {
    let (mut core, mut h) = new_core();
    let start = h.snapshot().auto_cue;
    h.command(Command::CycleAutoCue).unwrap();
    render_frames(&mut core, 256);
    let next = h.snapshot().auto_cue;
    assert_ne!(next, start);
    assert!(matches!(next, AutoCueMode::Off | AutoCueMode::FirstAudio | AutoCueMode::FirstBeat));
}

#[test]
fn deck_3_and_4_active_pads_precede_inactive_pad_registers() {
    let mut s = loaded_snap();
    for d in 0..4 {
        s.decks[d].hotcues[0] = 1.0 + d as f64;
    }
    let m = AzMapper::new();
    let leds = m.leds(&s, false);
    let pos_of = |st: u8, note: u8| {
        leds.iter().position(|&(s, n, _)| s == st && n == note).unwrap_or_else(|| {
            panic!("missing LED ({st:#04x}, {note:#04x})");
        })
    };
    let d3_btn = pos_of(0x92, 0x00);
    let d3_pad = pos_of(0x97, 0x00);
    let d4_pad = pos_of(0x98, 0x00);
    let inactive_beat_loop = pos_of(0x95, 0x02);
    let inactive_beat_jump = pos_of(0x95, 0x09);
    assert!(d3_btn < d3_pad, "deck 3 buttons must precede deck 3 active pads");
    assert!(d3_btn < d4_pad, "deck 3 buttons must precede deck 4 active pads");
    assert!(d3_pad < inactive_beat_loop, "deck 3 active pads must precede inactive BeatLoop register");
    assert!(d4_pad < inactive_beat_loop, "deck 4 active pads must precede inactive BeatLoop register");
    assert!(d4_pad < inactive_beat_jump, "deck 4 active pads must precede inactive BeatJump register");
}
