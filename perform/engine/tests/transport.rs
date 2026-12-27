mod common;
use common::*;
use perform_engine::{Command, HotcueAction, JogMode};

fn pos(h: &mut perform_engine::core::CoreHandle, d: usize) -> f64 {
    snap(h).decks[d].position
}

#[test]
fn cdj_cue() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 30.0, 0.5), None);
    render(&mut core, 256);
    // Stopped away from the cue: pressing cue sets it here.
    h.command(Command::Seek { deck: 0, seconds: 10.0 }).unwrap();
    render(&mut core, 256);
    h.command(Command::Cue { deck: 0, down: true }).unwrap();
    render(&mut core, 256);
    let s = snap(&mut h);
    assert!((s.decks[0].cue_point - 10.0).abs() < 1e-6);
    assert!(!s.decks[0].playing, "setting the cue does not start playback");
    h.command(Command::Cue { deck: 0, down: false }).unwrap();
    render(&mut core, 256);
    // Stopped at the cue: held = preview.
    h.command(Command::Cue { deck: 0, down: true }).unwrap();
    render(&mut core, secs(0.5));
    let s = snap(&mut h);
    assert!(s.decks[0].playing, "preview while held");
    assert!((s.decks[0].position - 10.5).abs() < 0.02, "pos {}", s.decks[0].position);
    // Release: back to the cue point, stopped.
    h.command(Command::Cue { deck: 0, down: false }).unwrap();
    render(&mut core, secs(0.05));
    let s = snap(&mut h);
    assert!(!s.decks[0].playing);
    assert!((s.decks[0].position - 10.0).abs() < 1e-6, "pos {}", s.decks[0].position);
    // Preview, then play pressed while held: keeps playing after release.
    h.command(Command::Cue { deck: 0, down: true }).unwrap();
    render(&mut core, secs(0.2));
    h.command(Command::TogglePlay { deck: 0 }).unwrap();
    h.command(Command::Cue { deck: 0, down: false }).unwrap();
    render(&mut core, secs(0.3));
    let s = snap(&mut h);
    assert!(s.decks[0].playing);
    assert!(s.decks[0].position > 10.45);
    // Playing: cue = back to cue point and stop.
    h.command(Command::Cue { deck: 0, down: true }).unwrap();
    render(&mut core, secs(0.05));
    h.command(Command::Cue { deck: 0, down: false }).unwrap();
    render(&mut core, secs(0.05));
    let s = snap(&mut h);
    assert!(!s.decks[0].playing);
    assert!((s.decks[0].position - 10.0).abs() < 1e-6);
}

#[test]
fn hot_cues() {
    let (mut core, mut h) = core();
    load(&mut h, 0, sine(440.0, 30.0, 0.5), None);
    render(&mut core, 256);
    h.command(Command::Seek { deck: 0, seconds: 5.0 }).unwrap();
    h.command(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Set, seconds: None }).unwrap();
    h.command(Command::Hotcue { deck: 0, index: 7, action: HotcueAction::Set, seconds: Some(12.5) }).unwrap();
    h.command(Command::Seek { deck: 0, seconds: 20.0 }).unwrap();
    render(&mut core, 256);
    let s = snap(&mut h);
    assert!((s.decks[0].hotcues[0] - 5.0).abs() < 1e-9);
    assert!((s.decks[0].hotcues[7] - 12.5).abs() < 1e-9);
    assert!(s.decks[0].hotcues[1].is_nan());
    assert!((s.decks[0].position - 20.0).abs() < 1e-9);
    // Trigger: jump there and play.
    h.command(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Trigger, seconds: None }).unwrap();
    render(&mut core, secs(1.0));
    let s = snap(&mut h);
    assert!(s.decks[0].playing);
    assert!((s.decks[0].position - 6.0).abs() < 0.02, "pos {}", s.decks[0].position);
    // While playing: trigger another (fade, jump).
    h.command(Command::Hotcue { deck: 0, index: 7, action: HotcueAction::Trigger, seconds: None }).unwrap();
    render(&mut core, secs(0.5));
    assert!((pos(&mut h, 0) - 13.0).abs() < 0.02);
    // Trigger an empty pad: sets it.
    h.command(Command::Hotcue { deck: 0, index: 3, action: HotcueAction::Trigger, seconds: None }).unwrap();
    render(&mut core, 256);
    assert!(!snap(&mut h).decks[0].hotcues[3].is_nan());
    h.command(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Clear, seconds: None }).unwrap();
    render(&mut core, 256);
    assert!(snap(&mut h).decks[0].hotcues[0].is_nan());
}

fn loop_test(keylock: bool) {
    let (mut core, mut h) = core();
    // 120 BPM clicks from 0: beats every 0.5 s.
    let t = load(&mut h, 0, clicks(120.0, 0.0, 30.0), Some(120.0));
    assert!(t.beat_offset < 0.004 || t.beat_offset > 0.496, "grid offset {}", t.beat_offset);
    render(&mut core, 256);
    h.command(Command::Quantize { deck: 0, on: true }).unwrap();
    h.command(Command::Keylock { deck: 0, on: keylock }).unwrap();
    h.command(Command::Quantize { deck: 0, on: true }).unwrap();
    h.command(Command::Seek { deck: 0, seconds: 1.1 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, 256);
    h.command(Command::Loop { deck: 0, beats: 4.0 }).unwrap();
    render(&mut core, 256);
    let s = snap(&mut h);
    let (ls, le) = (s.decks[0].loop_start, s.decks[0].loop_end);
    assert!((ls - 1.0).abs() < 0.005, "loop start snapped to the beat: {ls}");
    assert!((le - ls - 2.0).abs() < 1e-6, "4 beats at 120 BPM = 2 s");
    let mut min_p = f64::MAX;
    let mut max_p = f64::MIN;
    for _ in 0..(secs(5.0) / 256) {
        core.render(&mut vec![0f32; 512]);
        let p = pos(&mut h, 0);
        min_p = min_p.min(p);
        max_p = max_p.max(p);
    }
    assert!(min_p >= ls - 0.01 && max_p <= le + 0.01, "stayed in loop: {min_p}..{max_p}");
    assert!(max_p > le - 0.05, "reached the loop end");
    assert!(min_p < ls + 0.2, "wrapped to the start");
    // Exit.
    h.command(Command::Loop { deck: 0, beats: 0.0 }).unwrap();
    render(&mut core, secs(2.5));
    let s = snap(&mut h);
    assert!(s.decks[0].loop_start.is_nan());
    assert!(s.decks[0].position > le);
}

#[test]
fn beat_loop_varispeed() {
    loop_test(false);
}

#[test]
fn beat_loop_keylock() {
    loop_test(true);
}

#[test]
fn beat_offset_estimate() {
    for (bpm, off) in [(120.0, 0.0), (124.0, 0.1234), (128.0, 0.31), (174.0, 0.2)] {
        let t = perform_engine::Track::from_samples(clicks(bpm, off, 20.0), SR, Some(bpm));
        let beat = 60.0 / bpm;
        let mut err = (t.beat_offset - off).abs();
        err = err.min(beat - err);
        assert!(err < 0.004, "{bpm} BPM: offset {} vs {off}", t.beat_offset);
    }
}

#[test]
fn sync_tempo_and_phase() {
    let (mut core, mut h) = core();
    load(&mut h, 0, clicks(120.0, 0.0, 60.0), Some(120.0));
    load(&mut h, 1, clicks(125.0, 0.0, 60.0), Some(125.0));
    render(&mut core, 256);
    h.command(Command::Play { deck: 0 }).unwrap();
    h.command(Command::Seek { deck: 1, seconds: 3.3 }).unwrap();
    h.command(Command::Play { deck: 1 }).unwrap();
    render(&mut core, secs(1.13));
    h.command(Command::Sync { deck: 1 }).unwrap();
    render(&mut core, secs(0.5));
    let s = snap(&mut h);
    let eff_b = s.decks[1].bpm * s.decks[1].rate;
    // [sync] The phase lock trims the rate by a few ppm (the realign jump lands on a whole frame; the PI takes
    // up the sub-sample rest), so the tempo is exact to 0.01 BPM and the phase to 0.1 ms, not bit-exact.
    assert!((eff_b - 120.0).abs() < 0.01, "effective BPM {eff_b}");
    assert!((s.decks[1].rate - 0.96).abs() < 1e-4);
    assert!(s.decks[1].sync_error_ms.abs() < 0.1, "sync error {} ms", s.decks[1].sync_error_ms);
    assert!(s.decks[1].synced);
    let phase = |p: f64, off: f64, bpm: f64| ((p - off) * bpm / 60.0).rem_euclid(1.0);
    let pa = phase(s.decks[0].position, s.decks[0].beat_offset, 120.0);
    let pb = phase(s.decks[1].position, s.decks[1].beat_offset, 125.0);
    let mut d = (pa - pb).abs();
    d = d.min(1.0 - d);
    assert!(d < 0.01, "phase A {pa:.3} B {pb:.3}");
    // A synced follower's fader is ignored (CDJ); SYNC again turns sync off and keeps the tempo.
    h.command(Command::Pitch { deck: 1, value: 0.1 }).unwrap();
    render(&mut core, 256);
    let s = snap(&mut h);
    assert!(s.decks[1].synced && (s.decks[1].rate - 0.96).abs() < 1e-4, "fader ignored: rate {}", s.decks[1].rate);
    h.command(Command::Sync { deck: 1 }).unwrap();
    render(&mut core, 256);
    let s = snap(&mut h);
    assert!(!s.decks[1].synced && (s.decks[1].rate - 0.96).abs() < 1e-4, "kept tempo: rate {}", s.decks[1].rate);
    h.command(Command::Pitch { deck: 1, value: 0.1 }).unwrap();
    render(&mut core, 256);
    assert!((snap(&mut h).decks[1].rate - 1.006).abs() < 1e-9);
    // Half/double time: 70 BPM track syncs to 140 at ×2 → rate 1.0.
    let (mut core, mut h) = common::core();
    load(&mut h, 0, clicks(140.0, 0.0, 10.0), Some(140.0));
    load(&mut h, 1, clicks(70.0, 0.0, 10.0), Some(70.0));
    render(&mut core, 256);
    h.command(Command::Sync { deck: 1 }).unwrap();
    render(&mut core, 256);
    assert!((snap(&mut h).decks[1].rate - 1.0).abs() < 1e-4);   // [sync] PLL trim, see above
}

#[test]
fn pitch_and_range() {
    let (mut core, mut h) = core();
    load(&mut h, 0, sine(440.0, 10.0, 0.5), Some(120.0));
    render(&mut core, 256);
    h.command(Command::Pitch { deck: 0, value: 1.0 }).unwrap();
    render(&mut core, 256);
    assert!((snap(&mut h).decks[0].rate - 1.06).abs() < 1e-9, "default range ±6%");
    h.command(Command::PitchRange { deck: 0, percent: 10.0 }).unwrap();
    render(&mut core, 256);
    assert!((snap(&mut h).decks[0].rate - 1.10).abs() < 1e-9);
    h.command(Command::PitchRange { deck: 0, percent: 16.0 }).unwrap();
    render(&mut core, 256);
    assert!((snap(&mut h).decks[0].rate - 1.16).abs() < 1e-9);
    h.command(Command::PitchRange { deck: 0, percent: 100.0 }).unwrap();
    h.command(Command::Pitch { deck: 0, value: -0.5 }).unwrap();
    render(&mut core, 256);
    assert!((snap(&mut h).decks[0].rate - 0.5).abs() < 1e-9);
}

fn rendered_freq(keylock: bool, pitch: f64, range: f64) -> (f64, f64) {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 10.0, 0.5), None);
    render(&mut core, 256);
    h.command(Command::PitchRange { deck: 0, percent: range }).unwrap();
    h.command(Command::Pitch { deck: 0, value: pitch }).unwrap();
    h.command(Command::Keylock { deck: 0, on: keylock }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(0.5));
    let p0 = pos(&mut h, 0);
    let out = left(&render(&mut core, secs(1.0)));
    let p1 = pos(&mut h, 0);
    (dominant_freq(&out, 300.0, 700.0, 1.0), p1 - p0)
}

#[test]
fn keylock_keeps_pitch() {
    let (f, adv) = rendered_freq(false, 1.0, 8.0);
    assert!((f - 475.2).abs() < 3.0, "varispeed +8%: {f} Hz");
    assert!((adv - 1.08).abs() < 0.01);
    for (pitch, range) in [(1.0, 8.0), (-1.0, 8.0), (1.0, 16.0), (-0.6, 50.0)] {
        let (f, adv) = rendered_freq(true, pitch, range);
        let rate = 1.0 + pitch * range / 100.0;
        assert!((f - 440.0).abs() < 3.0, "keylock at rate {rate}: {f} Hz");
        assert!((adv - rate).abs() < 0.01, "keylock tempo {adv} vs {rate}");
    }
}

/// With keylock on, the reported position matches what is heard: a click at a known spot in the
/// track comes out when the position says so.
#[test]
fn keylock_position_is_audible_position() {
    for rate_pitch in [0.0, 1.0, -1.0] {
        let (mut core, mut h) = core();
        unity_mixer(&mut h);
        let mut src = vec![0f32; 2 * secs(10.0)];
        let click_at = secs(4.0);
        for k in 0..48 {
            let s = if k % 2 == 0 { 0.8 } else { -0.8 };
            src[2 * (click_at + k)] = s;
            src[2 * (click_at + k) + 1] = s;
        }
        load(&mut h, 0, src, None);
        render(&mut core, secs(0.3));
        h.command(Command::Keylock { deck: 0, on: true }).unwrap();
        h.command(Command::Pitch { deck: 0, value: rate_pitch }).unwrap();
        h.command(Command::Seek { deck: 0, seconds: 3.0 }).unwrap();
        render(&mut core, 256);
        h.command(Command::Play { deck: 0 }).unwrap();
        let mut heard_pos = None;
        for _ in 0..(secs(2.0) / 64) {
            let p = pos(&mut h, 0);
            let mut b = vec![0f32; 128];
            core.render(&mut b);
            if heard_pos.is_none() && b.iter().any(|x| x.abs() > 0.1) {
                heard_pos = Some(p);
            }
        }
        let p = heard_pos.expect("click heard");
        assert!((p - 4.0).abs() < 0.015, "pitch {rate_pitch}: click heard at reported position {p:.4}");
    }
}

/// Max sample-to-sample step on a sine never exceeds the sine's own, across play, pause, seek,
/// hot cue jumps and keylock toggles.
#[test]
fn no_clicks() {
    let amp = 0.5f32;
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 30.0, amp), Some(120.0));
    render(&mut core, secs(0.5));
    // A sine's own largest step, plus 5 dB for the filter's resonance (it lifts 440 Hz while
    // the low-pass sits near it). An unfaded jump would be ~15× this.
    let bound = 2.0 * std::f32::consts::PI * 440.0 / SR as f32 * amp * 1.75;
    let mut all = Vec::new();
    let steps: Vec<Command> = vec![
        Command::Play { deck: 0 },
        Command::Pause { deck: 0 },
        Command::Play { deck: 0 },
        Command::Seek { deck: 0, seconds: 7.123 },
        Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Set, seconds: Some(3.3301) },
        Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Trigger, seconds: None },
        Command::Jog { deck: 0, delta: 3.0, mode: JogMode::Seek },
        Command::Cue { deck: 0, down: true },
        Command::Cue { deck: 0, down: false },
        Command::Play { deck: 0 },
        Command::Volume { deck: 0, value: 0.3 },
        Command::Volume { deck: 0, value: 1.0 },
        Command::Crossfader { value: 1.0 },
        Command::Crossfader { value: 0.5 },
        Command::Filter { deck: 0, value: 0.2 },
        Command::Filter { deck: 0, value: 0.5 },
    ];
    for c in steps {
        h.command(c).unwrap();
        let part = left(&render(&mut core, secs(0.15)));
        let md = max_delta(&part);
        assert!(md <= bound, "after {c:?}: max step {md} > bound {bound}");
        all.extend(part);
    }
    let md = max_delta(&all);
    assert!(md <= bound, "max step {md} > bound {bound}");
}

#[test]
fn no_clicks_keylock() {
    let amp = 0.5f32;
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 30.0, amp), Some(120.0));
    render(&mut core, secs(0.5));
    h.command(Command::Keylock { deck: 0, on: true }).unwrap();
    // Keylock output is not a perfect sine; allow some headroom over the sine's own step.
    let bound = 2.0 * std::f32::consts::PI * 440.0 / SR as f32 * amp * 1.5;
    let mut all = Vec::new();
    for c in [
        Command::Play { deck: 0 },
        Command::Pitch { deck: 0, value: 0.7 },
        Command::Pause { deck: 0 },
        Command::Play { deck: 0 },
        Command::Seek { deck: 0, seconds: 12.0 },
        Command::Keylock { deck: 0, on: false },
        Command::Keylock { deck: 0, on: true },
    ] {
        h.command(c).unwrap();
        all.extend(left(&render(&mut core, secs(0.3))));
    }
    let md = max_delta(&all);
    assert!(md <= bound, "max step {md} > bound {bound}");
}

#[test]
fn scratch_and_nudge() {
    let (mut core, mut h) = core();
    load(&mut h, 0, sine(440.0, 30.0, 0.5), None);
    render(&mut core, 256);
    h.command(Command::Seek { deck: 0, seconds: 10.0 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(0.5));
    // Touch: platter held, the deck stops moving.
    h.command(Command::JogTouch { deck: 0, down: true }).unwrap();
    render(&mut core, secs(0.2));
    let p0 = pos(&mut h, 0);
    render(&mut core, secs(0.2));
    assert!((pos(&mut h, 0) - p0).abs() < 0.002, "held platter");
    // Scratch back one revolution (248 ticks = 1.8 s).
    for _ in 0..62 {
        h.command(Command::Jog { deck: 0, delta: -4.0, mode: JogMode::Scratch }).unwrap();
        render(&mut core, 128);
    }
    render(&mut core, secs(0.6)); // scratch speed tops out at 4×
    assert!((pos(&mut h, 0) - (p0 - 1.8)).abs() < 0.01, "scratched back to {}", pos(&mut h, 0));
    // Release: plays on.
    h.command(Command::JogTouch { deck: 0, down: false }).unwrap();
    let p1 = pos(&mut h, 0);
    render(&mut core, secs(0.5));
    assert!((pos(&mut h, 0) - p1 - 0.5).abs() < 0.02);
    // Nudge forward: ends up slightly ahead of where plain playback would be.
    let p2 = pos(&mut h, 0);
    for _ in 0..10 {
        h.command(Command::Jog { deck: 0, delta: 2.0, mode: JogMode::Nudge }).unwrap();
        render(&mut core, 256);
    }
    render(&mut core, secs(0.5));
    let gained = pos(&mut h, 0) - p2 - (10.0 * 256.0 / SR as f64 + 0.5);
    assert!(gained > 0.005 && gained < 0.2, "nudge gained {gained}");
}

#[test]
fn end_of_track_stops_and_eject() {
    let (mut core, mut h) = core();
    load(&mut h, 0, sine(440.0, 1.0, 0.5), None);
    render(&mut core, 256);
    h.command(Command::Seek { deck: 0, seconds: 0.8 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(0.5));
    let s = snap(&mut h);
    assert!(!s.decks[0].playing);
    assert!((s.decks[0].position - 1.0).abs() < 0.01);
    h.command(Command::Eject { deck: 0 }).unwrap();
    render(&mut core, 256);
    assert!(!snap(&mut h).decks[0].loaded);
    h.collect_garbage();
}

/// [r37] Beat jump in a loop moves the loop: same length, same place in it, key lock on or off, and it keeps looping there.
#[test]
fn beat_jump_moves_the_loop() {
    for keylock in [false, true] {
        for beats in [4.0, -4.0, 1.0] {
            let (mut core, mut h) = core();
            unity_mixer(&mut h);
            load(&mut h, 0, clicks(120.0, 0.0, 40.0), Some(120.0));
            render(&mut core, 256);
            h.command(Command::Keylock { deck: 0, on: keylock }).unwrap();
            h.command(Command::Seek { deck: 0, seconds: 10.0 }).unwrap();
            h.command(Command::Play { deck: 0 }).unwrap();
            render(&mut core, 2048);
            h.command(Command::Loop { deck: 0, beats: 4.0 }).unwrap();
            render(&mut core, 4800);
            let a = snap(&mut h).decks[0].clone();
            h.command(Command::BeatJump { deck: 0, beats }).unwrap();
            render(&mut core, 480);
            let b = snap(&mut h).decks[0].clone();
            let by = beats * 0.5;
            assert!((b.loop_start - a.loop_start - by).abs() < 1e-3 && (b.loop_end - a.loop_end - by).abs() < 1e-3, "{beats}: loop {} to {}", a.loop_start, b.loop_start);
            assert!((b.position - a.position - by - 0.01).abs() < 0.004, "{beats}: from {} to {}", a.position, b.position);
            assert_eq!(b.loop_beats, 4.0);
            for _ in 0..500 {
                render(&mut core, 480);
                let p = pos(&mut h, 0);
                assert!(p >= b.loop_start - 0.02 && p <= b.loop_end + 0.02, "left the loop: {p}");
            }
            // No room: the loop stays where it is.
            h.command(Command::BeatJump { deck: 0, beats: -128.0 }).unwrap();
            render(&mut core, 480);
            assert_eq!(snap(&mut h).decks[0].loop_start, b.loop_start);
        }
    }
}

/// P3: a beat jump that would land at or past the end is ignored, playing, paused, in a loop or under slip: it stopped the
/// deck. Back past the start still goes to the start.
#[test]
fn a_beat_jump_past_the_end_is_ignored() {
    let at = |from: f64, setup: &[Command], play: bool, beats: f64| {
        let (mut core, mut h) = core();
        unity_mixer(&mut h);
        load(&mut h, 0, clicks(120.0, 0.0, 40.0), Some(120.0));
        render(&mut core, 256);
        h.command(Command::Keylock { deck: 0, on: false }).unwrap();
        h.command(Command::Seek { deck: 0, seconds: from }).unwrap();
        if play {
            h.command(Command::Play { deck: 0 }).unwrap();
        }
        render(&mut core, 4800);
        for c in setup {
            h.command(*c).unwrap();
        }
        render(&mut core, 4800);
        let a = snap(&mut h).decks[0];
        h.command(Command::BeatJump { deck: 0, beats }).unwrap();
        render(&mut core, 4800);
        (a, snap(&mut h).decks[0], core, h)
    };
    // Playing: far past the end, and just past it.
    for beats in [128.0, 21.0] {
        let (a, b, mut core, mut h) = at(30.0, &[], true, beats);
        assert!(b.playing && (b.position - a.position - 0.1).abs() < 0.005, "{beats}: from {} to {}", a.position, b.position);
        assert!(rms(&render(&mut core, secs(1.0))) > 1e-4, "it is heard on");
        assert!(snap(&mut h).decks[0].playing);
    }
    // Exactly the end, paused: it stands where it stood. One beat less is a jump as ever.
    let (a, b, ..) = at(30.0, &[], false, 20.0);
    assert_eq!((a.position, b.playing), (b.position, false));
    let (a, b, ..) = at(30.0, &[], false, 19.0);
    assert!((b.position - a.position - 9.5).abs() < 0.01, "{}", b.position);
    // A loop that would go past the end stays, and holds the deck.
    let (a, b, ..) = at(30.0, &[Command::Loop { deck: 0, beats: 4.0 }], true, 32.0);
    assert!(b.playing && !b.loop_start.is_nan() && a.loop_start == b.loop_start && b.position < b.loop_end, "{} {}", b.loop_start, b.position);
    // Under a slip action that went back: the deck itself would still fit, the song underneath would not.
    let (_, b, mut core, mut h) = at(38.5, &[Command::Slip { deck: 0, on: true }, Command::Reverse { deck: 0, on: true }], true, 0.0);
    assert!(b.playing);
    render(&mut core, secs(0.6));
    let s = snap(&mut h).decks[0];
    let (deck, song) = (s.position, s.slip_position);
    assert!(song > deck + 1.0, "deck {deck}, song {song}");
    h.command(Command::BeatJump { deck: 0, beats: 2.0 }).unwrap();
    render(&mut core, 480);
    assert!(snap(&mut h).decks[0].position < deck, "ignored: it goes on backwards");
    h.command(Command::Reverse { deck: 0, on: false }).unwrap();
    render(&mut core, 480);
    assert!(snap(&mut h).decks[0].playing, "the song goes on");
    // Back past the start: the start, as before.
    let (_, b, ..) = at(2.0, &[], true, -64.0);
    assert!(b.playing && (b.position - 0.1).abs() < 0.01, "{}", b.position);
}
