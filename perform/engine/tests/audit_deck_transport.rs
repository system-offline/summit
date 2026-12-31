//! Wave 1B Audio Standards Audit tests: H5 (Hot Cue Gate + Quantized Trigger), H7 (Pioneer Tempo
//! Ranges + WIDE 0% safety), H8 (FLX10 jog resolution, gentler pitch bend, tight scratch servo,
//! CDJ paused frame-stutter), M7 (Quantize consistency, Auto-Cue, Active Loop, Loop In/Out Adjust),
//! L4 (Vinyl Speed Adjust + 0.00% Keylock transparent bypass).
mod common;
use common::*;
use perform_engine::controller::rekordbox;
use perform_engine::{AutoCueMode, Command, HotcueAction, JogMode, VinylMethod};

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

// ------------------------------------------------------------------ H5

#[test]
fn h5_hotcue_gate_paused_and_latch() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 20.0, 0.5), Some(120.0));
    render(&mut core, 256);

    h.command(Command::HotcueGate { on: true }).unwrap();
    h.command(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Set, seconds: Some(4.0) }).unwrap();
    render(&mut core, 256);

    // Paused: trigger hot cue -> plays while held.
    h.command(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Trigger, seconds: None }).unwrap();
    let held_out = left(&render(&mut core, secs(0.25)));
    assert!(rms(&held_out) > 0.2, "gate preview should produce audio");
    let s = snap(&mut h).decks[0];
    assert!(s.playing, "preview reports playing while held");
    assert!(s.position > 4.15, "advanced while held: {}", s.position);

    // Release -> stops and returns to the hot cue.
    h.command(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Release, seconds: None }).unwrap();
    render(&mut core, secs(0.05));
    let s = snap(&mut h).decks[0];
    assert!(!s.playing && !s.running, "released gate stops playback");
    assert!((s.position - 4.0).abs() < 0.005, "returned to hot cue: {}", s.position);

    // Press hot cue again, then press PLAY while holding -> latches continuous playback.
    h.command(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Trigger, seconds: None }).unwrap();
    render(&mut core, secs(0.1));
    h.command(Command::TogglePlay { deck: 0 }).unwrap();
    h.command(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Release, seconds: None }).unwrap();
    render(&mut core, secs(0.25));
    let s = snap(&mut h).decks[0];
    assert!(s.playing && s.running, "PLAY latched continuous playback after pad release");
    assert!(s.position > 4.3, "continued playing past 4.3s: {}", s.position);
}

#[test]
fn h5_quantized_hotcue_trigger_while_playing() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    // 120 BPM = 0.5 s/beat, 1/4 beat = 0.125 s.
    load(&mut h, 0, clicks(120.0, 0.0, 30.0), Some(120.0));
    render(&mut core, 256);

    h.command(Command::Quantize { deck: 0, on: true }).unwrap();
    h.command(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Set, seconds: Some(10.0) }).unwrap();

    // Case 1: slightly early (~30 ms before beat 2.0 at 1.0 s -> at 0.97 s).
    h.command(Command::Seek { deck: 0, seconds: 0.97 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, 64);
    h.command(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Trigger, seconds: None }).unwrap();
    // Immediately after trigger (10 ms later, ~0.98 s): still waiting for the 1.0 s beat grid line!
    render(&mut core, secs(0.01));
    assert!(snap(&mut h).decks[0].position < 2.0, "early hit waits for beat grid tick");
    // 40 ms later (~1.02 s): jumped cleanly at 1.0 s to 10.0 s, now at ~10.02 s (locked to grid!).
    render(&mut core, secs(0.04));
    let p = snap(&mut h).decks[0].position;
    let phase_err = ((p - 10.0) - 0.02).abs();
    assert!(p >= 10.0 && phase_err < 0.005, "early quantized trigger landed locked to beat: p={p}");

    // Case 2: slightly late (~25 ms after beat at 2.025 s).
    h.command(Command::Seek { deck: 0, seconds: 2.025 }).unwrap();
    render(&mut core, 64);
    h.command(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Trigger, seconds: None }).unwrap();
    render(&mut core, secs(0.02));
    let p2 = snap(&mut h).decks[0].position;
    // Jumped immediately to 10.0 + 0.025 + render time -> stays locked to beat phase (~10.045)!
    assert!((p2 - 10.045).abs() < 0.008, "late quantized trigger preserved beat phase: p2={p2}");
}

// ------------------------------------------------------------------ H7

#[test]
fn h7_pioneer_tempo_ranges_and_wide_zero_rate() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 20.0, 0.5), Some(120.0));
    render(&mut core, 256);

    assert!((snap(&mut h).decks[0].pitch_range - 6.0).abs() < 1e-9, "default Pioneer range ±6%");
    for pct in [6.0, 10.0, 16.0, 100.0] {
        h.command(Command::PitchRange { deck: 0, percent: pct }).unwrap();
        h.command(Command::Pitch { deck: 0, value: 1.0 }).unwrap();
        render(&mut core, 128);
        let expect = 1.0 + pct / 100.0;
        assert!((snap(&mut h).decks[0].rate - expect).abs() < 1e-9, "range {pct}%");
    }

    // WIDE (-100% -> rate == 0.0) with keylock ON: zero NaNs, clean silence, clean resume.
    h.command(Command::Keylock { deck: 0, on: true }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(0.15));
    h.command(Command::Pitch { deck: 0, value: -1.0 }).unwrap();
    let trans = left(&render(&mut core, secs(0.1)));
    assert!(trans.iter().all(|v| v.is_finite()), "no NaNs at WIDE -100%");
    let silent = left(&render(&mut core, secs(0.1)));
    assert!(rms(&silent) < 1e-5, "clean silence at rate 0.0 (no DC hold): rms={}", rms(&silent));
    assert!(snap(&mut h).decks[0].playing, "deck stays in playing state at WIDE -100%");

    // Move fader back off -100% -> audio resumes cleanly.
    h.command(Command::Pitch { deck: 0, value: 0.0 }).unwrap();
    let resumed = left(&render(&mut core, secs(0.15)));
    assert!(resumed.iter().all(|v| v.is_finite()) && rms(&resumed) > 0.2, "audio resumed cleanly");
}

// ------------------------------------------------------------------ H8

#[test]
fn h8_jog_resolution_nudge_scratch_and_cdj_stutter() {
    assert_eq!(rekordbox::pioneer_jog_ticks_for("DDJ-FLX10"), 2048.0);
    assert_eq!(rekordbox::pioneer_jog_ticks_for("DDJ-1000"), 2048.0);
    assert_eq!(rekordbox::pioneer_jog_ticks_for("DDJ-FLX4"), 720.0);
    assert_eq!(rekordbox::pioneer_jog_ticks_for("DDJ-400"), 720.0);
    assert_eq!(rekordbox::pioneer_jog_ticks_for("XDJ-AZ"), 3240.0);

    // Nudge is gentler and clamped to ±18% (never ±50%).
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 30.0, 0.5), Some(120.0));
    render(&mut core, 256);
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(0.1));
    for _ in 0..20 {
        h.command(Command::Jog { deck: 0, delta: 20.0, mode: JogMode::Nudge }).unwrap();
    }
    render(&mut core, 64);
    let speed = snap(&mut h).decks[0].speed;
    assert!(speed <= 1.19 && speed >= 1.10, "nudge clamped near +18%, got {speed}");

    // CDJ-mode (Vinyl OFF / non-scratch) paused jog audition: audible ~13.3 ms frame-stutter, then fades cleanly.
    h.command(Command::Pause { deck: 0 }).unwrap();
    render(&mut core, secs(0.05));
    h.command(Command::Seek { deck: 0, seconds: 5.0 }).unwrap();
    render(&mut core, 256);
    h.command(Command::Jog { deck: 0, delta: 4.0, mode: JogMode::Nudge }).unwrap();
    let stutter_out = left(&render(&mut core, secs(0.05)));
    assert!(rms(&stutter_out) > 0.15, "paused CDJ jog should audition audio: rms={}", rms(&stutter_out));
    assert!(!snap(&mut h).decks[0].playing, "paused CDJ jog must not set playing=true");
    // Wait for TTL (~80ms) + fade (~4ms) -> stops cleanly to silence.
    let tail = left(&render(&mut core, secs(0.12)));
    assert!(tail.iter().all(|v| v.is_finite()));
    let after = left(&render(&mut core, secs(0.05)));
    assert!(rms(&after) < 1e-5, "CDJ stutter faded cleanly to silence: rms={}", rms(&after));
    // Position stayed at the jogged point (5.0 + 4 * 1.8 / 248 ≈ 5.029 s).
    let expected_pos = 5.0 + 4.0 * 1.8 / 248.0;
    assert!((snap(&mut h).decks[0].position - expected_pos).abs() < 0.002);

    // Zero-delta paused Nudge ticks produce silence and keep at_cue intact.
    h.command(Command::SetCue { deck: 0, seconds: 5.0 }).unwrap();
    h.command(Command::Seek { deck: 0, seconds: 5.0 }).unwrap();
    render(&mut core, 256);
    assert!(snap(&mut h).decks[0].at_cue);
    h.command(Command::Jog { deck: 0, delta: 0.0, mode: JogMode::Nudge }).unwrap();
    let silent_zero = left(&render(&mut core, secs(0.05)));
    assert_eq!(rms(&silent_zero), 0.0, "zero-delta paused jog must stay silent");
    assert!(snap(&mut h).decks[0].at_cue, "zero-delta paused jog must stay at cue");

    // Small intentional CDJ-mode paused Nudge ticks (e.g. XDJ-AZ 1..=6 MIDI ticks = 0.0765..0.46 engine ticks) still audition.
    h.command(Command::Jog { deck: 0, delta: 0.306, mode: JogMode::Nudge }).unwrap();
    let cdj_small = left(&render(&mut core, secs(0.05)));
    assert!(rms(&cdj_small) > 0.15, "small intentional CDJ paused nudge must still audition: rms={}", rms(&cdj_small));

    // Vinyl-mode paused SilentScrub moves the playhead silently with zero 75 Hz stutter buzz.
    h.command(Command::Seek { deck: 0, seconds: 5.0 }).unwrap();
    render(&mut core, secs(0.12));
    h.command(Command::Jog { deck: 0, delta: 4.0, mode: JogMode::SilentScrub }).unwrap();
    let silent_scrub = left(&render(&mut core, secs(0.05)));
    assert_eq!(rms(&silent_scrub), 0.0, "SilentScrub must not emit 75 Hz stutter buzz");
    assert!((snap(&mut h).decks[0].position - expected_pos).abs() < 0.002);
}

// ------------------------------------------------------------------ M7

#[test]
fn m7_quantize_consistency_autocue_active_loop_and_adjust() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);

    // 1. Auto-Cue: 1.0 s leading silence then 440 Hz tone.
    let mut track = vec![0f32; 2 * secs(1.0)];
    track.extend(sine(440.0, 15.0, 0.5));
    h.command(Command::AutoCue { mode: AutoCueMode::FirstAudio }).unwrap();
    load(&mut h, 0, track.clone(), Some(120.0));
    render(&mut core, 256);
    let s = snap(&mut h).decks[0];
    assert!((s.position - 1.0).abs() < 0.005 && (s.cue_point - 1.0).abs() < 0.005, "Auto-Cue FirstAudio skipped 1s silence: pos={}, cue={}", s.position, s.cue_point);

    // Auto-Cue Off cues at 0.0.
    h.command(Command::AutoCue { mode: AutoCueMode::Off }).unwrap();
    load(&mut h, 0, track, Some(120.0));
    render(&mut core, 256);
    assert!(snap(&mut h).decks[0].position < 1e-3, "Auto-Cue Off stays at 0.0");

    // 2. Cue set & Loop start both respect Quantize consistently.
    load(&mut h, 0, clicks(120.0, 0.0, 30.0), Some(120.0));
    render(&mut core, 256);

    // Quantize ON: cue set at 1.12 s snaps to 1.0 s; beat loop at 2.12 s snaps to 2.0 s.
    h.command(Command::Quantize { deck: 0, on: true }).unwrap();
    h.command(Command::Seek { deck: 0, seconds: 1.12 }).unwrap();
    h.command(Command::Cue { deck: 0, down: true }).unwrap();
    h.command(Command::Cue { deck: 0, down: false }).unwrap();
    render(&mut core, 128);
    assert!((snap(&mut h).decks[0].cue_point - 1.0).abs() < 0.005, "quantized cue set snapped to 1.0");

    h.command(Command::Seek { deck: 0, seconds: 2.12 }).unwrap();
    h.command(Command::Loop { deck: 0, beats: 4.0 }).unwrap();
    render(&mut core, 128);
    assert!((snap(&mut h).decks[0].loop_start - 2.0).abs() < 0.005, "quantized loop snapped to 2.0");

    // Quantize OFF: cue set at 1.12 s stays 1.12 s; off-grid beat loop at 2.12 s stays 2.12 s!
    h.command(Command::Loop { deck: 0, beats: 0.0 }).unwrap();
    h.command(Command::Quantize { deck: 0, on: false }).unwrap();
    h.command(Command::Seek { deck: 0, seconds: 1.12 }).unwrap();
    h.command(Command::Cue { deck: 0, down: true }).unwrap();
    h.command(Command::Cue { deck: 0, down: false }).unwrap();
    render(&mut core, 128);
    assert!((snap(&mut h).decks[0].cue_point - 1.12).abs() < 0.005, "unquantized cue set kept 1.12");

    h.command(Command::Seek { deck: 0, seconds: 2.12 }).unwrap();
    h.command(Command::Loop { deck: 0, beats: 4.0 }).unwrap();
    render(&mut core, 128);
    assert!((snap(&mut h).decks[0].loop_start - 2.12).abs() < 0.005, "unquantized loop allowed off-grid 2.12");

    // 3. Loop In/Out Adjust with jog wheel.
    let (s0, e0) = (snap(&mut h).decks[0].loop_start, snap(&mut h).decks[0].loop_end);
    h.command(Command::LoopIn { deck: 0 }).unwrap();
    render(&mut core, 64);
    assert_eq!(snap(&mut h).decks[0].loop_adjust, 1, "entered Loop In Adjust");
    h.command(Command::Jog { deck: 0, delta: 20.0, mode: JogMode::Nudge }).unwrap();
    render(&mut core, 64);
    let s1 = snap(&mut h).decks[0].loop_start;
    assert!(s1 > s0 + 0.1, "Loop In trimmed forward: {s0} -> {s1}");
    h.command(Command::LoopIn { deck: 0 }).unwrap();
    render(&mut core, 64);
    assert_eq!(snap(&mut h).decks[0].loop_adjust, 0, "locked Loop In Adjust");

    h.command(Command::LoopOut { deck: 0 }).unwrap();
    render(&mut core, 64);
    assert_eq!(snap(&mut h).decks[0].loop_adjust, 2, "entered Loop Out Adjust");
    h.command(Command::Jog { deck: 0, delta: -20.0, mode: JogMode::Nudge }).unwrap();
    render(&mut core, 64);
    let e1 = snap(&mut h).decks[0].loop_end;
    assert!(e1 < e0 - 0.1, "Loop Out trimmed backward: {e0} -> {e1}");
    h.command(Command::LoopOut { deck: 0 }).unwrap();
    render(&mut core, 64);
    assert_eq!(snap(&mut h).decks[0].loop_adjust, 0, "locked Loop Out Adjust");

    // 4. Active Loop: auto-engages when playhead enters [6.0, 7.0), exits cleanly, re-arms before 6.0.
    h.command(Command::Loop { deck: 0, beats: 0.0 }).unwrap();
    h.command(Command::ActiveLoop { deck: 0, on: true, start: Some(6.0), end: Some(7.0) }).unwrap();
    h.command(Command::Seek { deck: 0, seconds: 5.8 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(0.1));
    assert!(snap(&mut h).decks[0].loop_start.is_nan(), "not looping before active loop");
    assert!(snap(&mut h).decks[0].active_loop, "active_loop flag set");
    render(&mut core, secs(1.8));
    let s = snap(&mut h).decks[0];
    assert!((s.loop_start - 6.0).abs() < 0.01 && (s.loop_end - 7.0).abs() < 0.01, "active loop auto-engaged");
    assert!(s.position >= 5.99 && s.position <= 7.01, "trapped inside active loop: {}", s.position);

    // Exiting active loop lets playhead pass 7.0 without re-engaging.
    h.command(Command::Reloop { deck: 0 }).unwrap();
    render(&mut core, secs(1.5));
    assert!(snap(&mut h).decks[0].loop_start.is_nan() && snap(&mut h).decks[0].position > 7.2, "exited active loop cleanly");
}

// ------------------------------------------------------------------ L4

#[test]
fn l4_keylock_bypass_at_exact_zero_pitch_is_bit_exact_and_click_free() {
    let src = sine(440.0, 10.0, 0.5);

    // Reference: plain varispeed at 0.00% pitch.
    let (mut c_ref, mut h_ref) = core();
    unity_mixer(&mut h_ref);
    load(&mut h_ref, 0, src.clone(), Some(120.0));
    render(&mut c_ref, 256);
    h_ref.command(Command::Play { deck: 0 }).unwrap();
    let out_ref = left(&render(&mut c_ref, secs(0.5)));

    // Keylock ON at 0.00% pitch, 0 semitones key_shift -> bypassed (stretching == false), bit-exact!
    let (mut c_kl, mut h_kl) = core();
    unity_mixer(&mut h_kl);
    load(&mut h_kl, 0, src, Some(120.0));
    render(&mut c_kl, 256);
    h_kl.command(Command::Keylock { deck: 0, on: true }).unwrap();
    h_kl.command(Command::Play { deck: 0 }).unwrap();
    let out_kl = left(&render(&mut c_kl, secs(0.5)));

    let s0 = snap(&mut h_kl).decks[0];
    assert!(s0.keylock && !s0.stretching, "stretcher bypassed at 0.00% pitch");
    assert_eq!(out_ref, out_kl, "0.00% keylock output must be bit-exact with plain playback");

    // Move pitch off 0.00% (+4%) -> stretcher engages with click-free crossfade!
    h_kl.command(Command::Pitch { deck: 0, value: 0.67 }).unwrap();
    let trans_in = left(&render(&mut c_kl, secs(0.15)));
    assert!(snap(&mut h_kl).decks[0].stretching, "stretcher engaged when pitch moved off 0.00%");
    let bound = 2.0 * std::f32::consts::PI * 440.0 / SR as f32 * 0.5 * 2.5;
    assert!(max_delta(&trans_in) <= bound, "engaging stretcher clicked: max_delta={} > {bound}", max_delta(&trans_in));

    // Move pitch back to exact 0.00% -> stretcher disengages cleanly without click!
    h_kl.command(Command::Pitch { deck: 0, value: 0.0 }).unwrap();
    let trans_out = left(&render(&mut c_kl, secs(0.15)));
    assert!(!snap(&mut h_kl).decks[0].stretching, "stretcher disengaged back at 0.00%");
    assert!(max_delta(&trans_out) <= bound, "disengaging stretcher clicked: max_delta={} > {bound}", max_delta(&trans_out));
}

#[test]
fn hotcue_and_cue_release_with_trailing_jog_vibration_never_buzzes() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 20.0, 0.5), Some(120.0));
    h.command(Command::HotcueGate { on: true }).unwrap();
    h.command(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Set, seconds: Some(4.0) }).unwrap();
    h.command(Command::SetCue { deck: 0, seconds: 4.0 }).unwrap();
    render(&mut core, 256);

    let mut m = perform_engine::xdjaz_map::AzMapper::new();

    for c in m.feed_at(&[0x95, 0x00, 0x7F], &snap(&mut h), 1.00) {
        h.command(c).unwrap();
    }
    let _ = render(&mut core, secs(0.1));
    let stale_hc = snap(&mut h);
    assert!(stale_hc.decks[0].playing, "hot cue gate preview reports playing");
    for msg in [[0x95, 0x00, 0x00], [0xB0, 0x21, 0x3F], [0xB0, 0x21, 0x41]] {
        for c in m.feed_at(&msg, &stale_hc, 1.10) {
            h.command(c).unwrap();
        }
    }
    let hc_out = left(&render(&mut core, secs(0.05)));
    let hc_tail = &hc_out[secs(0.01)..];
    let hc_snap = snap(&mut h).decks[0];
    assert_eq!(hc_snap.stutter_count, 0, "hot cue release vibration triggered stutter_count={}", hc_snap.stutter_count);
    assert!(rms(hc_tail) < 1e-5, "hot cue release vibration buzzed: rms={}", rms(hc_tail));
    assert!((hc_snap.position - 4.0).abs() < 1e-4, "hot cue release drifted playhead: {}", hc_snap.position);

    for c in m.feed_at(&[0x90, 0x01, 0x7F], &snap(&mut h), 2.00) {
        h.command(c).unwrap();
    }
    let _ = render(&mut core, secs(0.1));
    let stale_cue = snap(&mut h);
    assert!(stale_cue.decks[0].playing, "cue preview reports playing");
    for msg in [[0x90, 0x01, 0x00], [0xB0, 0x21, 0x41]] {
        for c in m.feed_at(&msg, &stale_cue, 2.10) {
            h.command(c).unwrap();
        }
    }
    let cue_out = left(&render(&mut core, secs(0.05)));
    let cue_tail = &cue_out[secs(0.01)..];
    let cue_snap = snap(&mut h).decks[0];
    assert_eq!(cue_snap.stutter_count, 0, "cue release vibration triggered stutter_count={}", cue_snap.stutter_count);
    assert!(rms(cue_tail) < 1e-5, "cue release vibration buzzed: rms={}", rms(cue_tail));
    assert!(cue_snap.at_cue, "cue release drifted off cue: {}", cue_snap.position);

    h.command(Command::JogTouch { deck: 0, down: true }).unwrap();
    render(&mut core, 64);
    h.command(Command::JogTouch { deck: 0, down: false }).unwrap();
    h.command(Command::Jog { deck: 0, delta: 0.5, mode: JogMode::Scratch }).unwrap();
    let scratch_out = left(&render(&mut core, secs(0.05)));
    let scratch_tail = &scratch_out[secs(0.01)..];
    let scratch_snap = snap(&mut h).decks[0];
    assert_eq!(scratch_snap.stutter_count, 0, "paused scratch release triggered stutter_count={}", scratch_snap.stutter_count);
    assert!(rms(scratch_tail) < 1e-5, "paused scratch release buzzed: rms={}", rms(scratch_tail));
    assert!((scratch_snap.position - 4.0).abs() < 1e-4, "paused scratch release drifted playhead: {}", scratch_snap.position);
}

#[test]
fn cue_release_does_not_coast_past_cue_after_backspin_or_vinyl_brake() {
    // Case 1: Vinyl Speed Adjust OFF (default), after a short backspin (exit_backspin sets ramp_t = 0.08).
    let (mut core1, mut h1) = core();
    unity_mixer(&mut h1);
    load(&mut h1, 0, sine(440.0, 20.0, 0.5), Some(120.0));
    h1.command(Command::SetCue { deck: 0, seconds: 2.0 }).unwrap();
    render(&mut core1, 256);

    h1.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core1, secs(0.5));
    // Trigger a backspin so exit_backspin sets ramp_t = 0.08 even when Vinyl Speed Adjust is OFF.
    h1.command(Command::JogTouch { deck: 0, down: true }).unwrap();
    for _ in 0..8 {
        h1.command(Command::Jog { deck: 0, delta: -40.0, mode: JogMode::Scratch }).unwrap();
        render(&mut core1, 64);
    }
    h1.command(Command::JogTouch { deck: 0, down: false }).unwrap();
    render(&mut core1, secs(0.35));

    // Press CUE to return to cue and stop.
    h1.command(Command::Cue { deck: 0, down: true }).unwrap();
    h1.command(Command::Cue { deck: 0, down: false }).unwrap();
    render(&mut core1, secs(0.3));
    let s = snap(&mut h1).decks[0];
    assert!(!s.playing && s.at_cue, "returned to cue after backspin: playing={} at_cue={} pos={}", s.playing, s.at_cue, s.position);

    // 5 consecutive CUE press/release cycles must all start preview and return cleanly to cue.
    for cycle in 0..5 {
        h1.command(Command::Cue { deck: 0, down: true }).unwrap();
        render(&mut core1, secs(0.08));
        let down = snap(&mut h1).decks[0];
        assert!(down.playing, "case 1 cycle {cycle}: CUE press failed to start preview (pos={} cue={} at_cue={})", down.position, down.cue_point, down.at_cue);
        h1.command(Command::Cue { deck: 0, down: false }).unwrap();
        render(&mut core1, secs(0.15));
        let up = snap(&mut h1).decks[0];
        assert!(!up.playing && up.at_cue && (up.position - 2.0).abs() < 0.005, "case 1 cycle {cycle}: CUE release coasted past cue (playing={} at_cue={} pos={})", up.playing, up.at_cue, up.position);
    }

    // Case 2: Vinyl Speed Adjust ON (TouchRelease, time = 2.0).
    let (mut core2, mut h2) = core();
    unity_mixer(&mut h2);
    load(&mut h2, 0, sine(440.0, 20.0, 0.5), Some(120.0));
    h2.command(Command::VinylSpeed { deck: 0, on: true, method: VinylMethod::TouchRelease, time: 2.0 }).unwrap();
    h2.command(Command::SetCue { deck: 0, seconds: 2.0 }).unwrap();
    render(&mut core2, 256);

    h2.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core2, secs(0.5));
    // Pressing CUE while playing with vinyl brake ON must stop at cue without coasting.
    h2.command(Command::Cue { deck: 0, down: true }).unwrap();
    h2.command(Command::Cue { deck: 0, down: false }).unwrap();
    render(&mut core2, secs(0.4));
    let s = snap(&mut h2).decks[0];
    assert!(!s.playing && s.at_cue && (s.position - 2.0).abs() < 0.005, "case 2 stop from play coasted past cue (playing={} at_cue={} pos={})", s.playing, s.at_cue, s.position);

    for cycle in 0..3 {
        h2.command(Command::Cue { deck: 0, down: true }).unwrap();
        render(&mut core2, secs(0.08));
        let down = snap(&mut h2).decks[0];
        assert!(down.playing, "case 2 cycle {cycle}: CUE press failed to start preview (pos={} cue={} at_cue={})", down.position, down.cue_point, down.at_cue);
        h2.command(Command::Cue { deck: 0, down: false }).unwrap();
        render(&mut core2, secs(0.4));
        let up = snap(&mut h2).decks[0];
        assert!(!up.playing && up.at_cue && (up.position - 2.0).abs() < 0.005, "case 2 cycle {cycle}: CUE release coasted past cue (playing={} at_cue={} pos={})", up.playing, up.at_cue, up.position);
    }

    // Case 3: Rapid CUE re-press within the 4 ms fade-out window.
    h2.command(Command::Cue { deck: 0, down: true }).unwrap();
    render(&mut core2, secs(0.05));
    h2.command(Command::Cue { deck: 0, down: false }).unwrap();
    render(&mut core2, secs(0.001));
    h2.command(Command::Cue { deck: 0, down: true }).unwrap();
    render(&mut core2, secs(0.05));
    let rapid = snap(&mut h2).decks[0];
    assert!(rapid.playing, "case 3 rapid re-press inside 4ms fade failed to start preview (pos={} at_cue={})", rapid.position, rapid.at_cue);
}

#[test]
fn hotcue_gate_release_does_not_coast_after_backspin() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 20.0, 0.5), Some(120.0));
    h.command(Command::HotcueGate { on: true }).unwrap();
    h.command(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Set, seconds: Some(3.0) }).unwrap();
    render(&mut core, 256);

    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(0.3));
    h.command(Command::JogTouch { deck: 0, down: true }).unwrap();
    for _ in 0..8 {
        h.command(Command::Jog { deck: 0, delta: -40.0, mode: JogMode::Scratch }).unwrap();
        render(&mut core, 64);
    }
    h.command(Command::JogTouch { deck: 0, down: false }).unwrap();
    render(&mut core, secs(0.35));
    // Stop via CUE (not Pause) so exit_backspin's ramp_t = 0.08 remains active.
    h.command(Command::Cue { deck: 0, down: true }).unwrap();
    h.command(Command::Cue { deck: 0, down: false }).unwrap();
    render(&mut core, secs(0.15));

    h.command(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Trigger, seconds: None }).unwrap();
    render(&mut core, secs(0.06));
    assert!(snap(&mut h).decks[0].playing, "hot cue gate started preview");
    h.command(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Release, seconds: None }).unwrap();
    render(&mut core, secs(0.15));
    let s = snap(&mut h).decks[0];
    assert!(!s.playing && (s.position - 3.0).abs() < 0.005, "hot cue gate release coasted past cue (playing={} pos={})", s.playing, s.position);
}
