//! Slip mode, memory cues and CALL, instant doubles and four decks (XDJ-AZ / rekordbox features).
mod common;
use std::sync::Arc;

use common::*;
use perform_engine::command::{MemoryAction, XfSide};
use perform_engine::core::Msg;
use perform_engine::{Command, JogMode};

fn playing_deck(secs_in: f64) -> (perform_engine::core::Core, perform_engine::core::CoreHandle) {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, clicks(120.0, 0.0, 120.0), Some(120.0));
    render(&mut core, 256);
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(secs_in));
    (core, h)
}

fn pos(h: &mut perform_engine::core::CoreHandle, d: usize) -> f64 {
    snap(h).decks[d].position
}

#[test]
fn slip_scratch_returns_to_the_shadow_playhead() {
    let (mut core, mut h) = playing_deck(2.0);
    h.command(Command::Slip { deck: 0, on: true }).unwrap();
    let t0 = pos(&mut h, 0);
    // Hand on the platter for 1 s, dragging it back half a revolution.
    h.command(Command::JogTouch { deck: 0, down: true }).unwrap();
    render(&mut core, secs(0.1));
    h.command(Command::Jog { deck: 0, delta: -124.0, mode: JogMode::Scratch }).unwrap();
    render(&mut core, secs(0.9));
    let s = snap(&mut h).decks[0];
    assert!(s.slip && !s.slip_position.is_nan(), "shadow runs during the scratch");
    assert!((s.slip_position - (t0 + 1.0)).abs() < 0.02, "shadow {} vs {}", s.slip_position, t0 + 1.0);
    assert!(s.position < t0, "the audible playhead went back: {} < {t0}", s.position);
    // Let go: playback continues from the shadow.
    h.command(Command::JogTouch { deck: 0, down: false }).unwrap();
    render(&mut core, secs(0.05));
    let s = snap(&mut h).decks[0];
    assert!(s.slip_position.is_nan());
    assert!((s.position - (t0 + 1.05)).abs() < 0.03, "back on the shadow: {} vs {}", s.position, t0 + 1.05);
    assert!(s.playing);
}

#[test]
fn slip_loop_and_pause() {
    let (mut core, mut h) = playing_deck(1.0);
    h.command(Command::Slip { deck: 0, on: true }).unwrap();
    let t0 = pos(&mut h, 0);
    // A 1-beat loop (0.5 s) for 2 s, then exit: the deck is 2 s further than the loop start.
    h.command(Command::Loop { deck: 0, beats: 1.0 }).unwrap();
    render(&mut core, secs(2.0));
    let s = snap(&mut h).decks[0];
    assert!(s.position < t0 + 0.6, "looping");
    assert!((s.slip_position - (t0 + 2.0)).abs() < 0.03);
    h.command(Command::Loop { deck: 0, beats: 0.0 }).unwrap();
    render(&mut core, secs(0.01));
    let p = pos(&mut h, 0);
    assert!((p - (t0 + 2.01)).abs() < 0.03, "after the loop: {p} vs {}", t0 + 2.01);

    // Slip pause (XDJ-AZ rule): PAUSE stops normally and settles slip; PLAY resumes in place.
    let t1 = pos(&mut h, 0);
    h.command(Command::Pause { deck: 0 }).unwrap();
    render(&mut core, secs(1.0));
    let s = snap(&mut h).decks[0];
    assert!(!s.playing && s.slip_position.is_nan(), "paused with slip settled, shadow {}", s.slip_position);
    assert!((s.position - t1).abs() < 0.03, "stayed at pause position: {} vs {t1}", s.position);
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(0.01));
    let p = pos(&mut h, 0);
    assert!((p - (t1 + 0.01)).abs() < 0.03, "resumed in place: {p} vs {}", t1 + 0.01);

    // Slip off: scratch no longer jumps back.
    h.command(Command::Slip { deck: 0, on: false }).unwrap();
    h.command(Command::JogTouch { deck: 0, down: true }).unwrap();
    render(&mut core, secs(0.5));
    let held = pos(&mut h, 0);
    h.command(Command::JogTouch { deck: 0, down: false }).unwrap();
    render(&mut core, secs(0.01));
    assert!((pos(&mut h, 0) - held).abs() < 0.05, "no slip jump");
}

#[test]
fn memory_cues_and_call() {
    let (mut core, mut h) = core();
    load(&mut h, 0, clicks(120.0, 0.0, 60.0), Some(120.0));
    render(&mut core, 256);
    for t in [30.0, 10.0, 20.0, 10.001] {
        h.command(Command::MemoryCue { deck: 0, action: MemoryAction::Set, seconds: Some(t) }).unwrap();
    }
    render(&mut core, 256);
    let m: Vec<f64> = snap(&mut h).decks[0].memory.iter().copied().filter(|x| !x.is_nan()).collect();
    assert_eq!(m.len(), 3, "sorted, duplicates within 10 ms dropped: {m:?}");
    assert!((m[0] - 10.0).abs() < 1e-6 && (m[1] - 20.0).abs() < 1e-6 && (m[2] - 30.0).abs() < 1e-6);
    // CALL ►: from the start to 10, 20, 30, then stays; CALL ◄ back to 20.
    for want in [10.0, 20.0, 30.0, 30.0] {
        h.command(Command::CallCue { deck: 0, direction: 1 }).unwrap();
        render(&mut core, 256);
        let s = snap(&mut h).decks[0];
        assert!((s.cue_point - want).abs() < 1e-3 && (s.position - want).abs() < 1e-3, "call ► {want}: {}", s.cue_point);
    }
    h.command(Command::CallCue { deck: 0, direction: -1 }).unwrap();
    render(&mut core, 256);
    assert!((snap(&mut h).decks[0].cue_point - 20.0).abs() < 1e-3);
    // Calling while playing stops at the cue (cue standby).
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(0.5));
    h.command(Command::CallCue { deck: 0, direction: 1 }).unwrap();
    render(&mut core, secs(0.1));
    let s = snap(&mut h).decks[0];
    assert!(!s.playing && (s.cue_point - 30.0).abs() < 1e-3);
    // MEMORY with no time stores the cue point (paused); DELETE removes the called one.
    h.command(Command::MemoryCue { deck: 0, action: MemoryAction::Delete, seconds: None }).unwrap();
    render(&mut core, 256);
    assert_eq!(snap(&mut h).decks[0].memory.iter().filter(|x| !x.is_nan()).count(), 2);
    h.command(Command::Seek { deck: 0, seconds: 42.0 }).unwrap();
    h.command(Command::Cue { deck: 0, down: true }).unwrap();
    h.command(Command::Cue { deck: 0, down: false }).unwrap();
    h.command(Command::MemoryCue { deck: 0, action: MemoryAction::Set, seconds: None }).unwrap();
    render(&mut core, 256);
    let m: Vec<f64> = snap(&mut h).decks[0].memory.iter().copied().filter(|x| !x.is_nan()).collect();
    assert!(m.iter().any(|x| (x - 42.0).abs() < 1e-3), "{m:?}");
    // A new track clears them.
    load(&mut h, 0, clicks(120.0, 0.0, 10.0), Some(120.0));
    render(&mut core, 256);
    assert!(snap(&mut h).decks[0].memory.iter().all(|x| x.is_nan()));
}

#[test]
fn instant_double_copies_track_position_and_state() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    let t = load(&mut h, 0, clicks(124.0, 0.0, 60.0), Some(124.0));
    render(&mut core, 256);
    h.command(Command::Pitch { deck: 0, value: 0.5 }).unwrap();
    h.command(Command::Hotcue { deck: 0, index: 2, action: perform_engine::HotcueAction::Set, seconds: Some(5.0) }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(3.0));
    h.send(Msg::Double { deck: 1, from: 0, track: t.clone(), gen: 99 }).unwrap();
    render(&mut core, 256);
    let s = snap(&mut h);
    let (a, b) = (s.decks[0], s.decks[1]);
    assert_eq!(b.gen, 99);
    assert!(b.loaded && b.playing, "plays at once");
    assert!((a.position - b.position).abs() < 0.002, "same position: {} vs {}", a.position, b.position);
    assert!((a.rate - b.rate).abs() < 1e-12);
    assert!((b.hotcues[2] - 5.0).abs() < 1e-9);
    // They stay together.
    render(&mut core, secs(2.0));
    let s = snap(&mut h);
    assert!((s.decks[0].position - s.decks[1].position).abs() < 0.002);
    // Refused onto a playing deck (the source track Arc is the shared one, nothing decoded).
    assert_eq!(Arc::strong_count(&t) >= 3, true);
    h.send(Msg::Double { deck: 1, from: 0, track: t.clone(), gen: 100 }).unwrap();
    render(&mut core, 256);
    assert_eq!(snap(&mut h).decks[1].gen, 99);
}

/// The double sounds like its source: stems attached, the same ones muted.
#[test]
fn instant_double_takes_the_stems_along() {
    use perform_engine::stems::{StemAction, StemSet};
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    let (vocals, rest) = (sine(880.0, 30.0, 0.2), sine(110.0, 30.0, 0.2));
    let mix: Vec<f32> = vocals.iter().zip(&rest).map(|(a, b)| a + b).collect();
    let silent = vec![0f32; mix.len()];
    let t = load(&mut h, 0, mix, Some(120.0));
    render(&mut core, 256);
    let set = Arc::new(StemSet::from_f32([&vocals, &silent, &rest], SR, "t"));
    perform_engine::stems::keep(&set);
    h.send(Msg::Stems { deck: 0, gen: 1, set }).unwrap();
    h.command(Command::Stem { deck: 0, stem: 0, action: StemAction::Off, level: None }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(1.0));
    h.send(Msg::Double { deck: 1, from: 0, track: t, gen: 99 }).unwrap();
    // Only the double in the master.
    h.command(Command::Crossfader { value: 1.0 }).unwrap();
    render(&mut core, secs(0.2));
    let s = snap(&mut h).decks[1].stems;
    assert!(s.ready && !s.on[0] && s.on[2], "{s:?}");
    let x = left(&render(&mut core, secs(0.5)));
    let vocal: f32 = {
        let (mut a, mut b) = (0f32, 0f32);
        for (i, v) in x.iter().enumerate() {
            let w = 2.0 * std::f32::consts::PI * 880.0 * i as f32 / SR as f32;
            a += v * w.cos();
            b += v * w.sin();
        }
        2.0 * (a * a + b * b).sqrt() / x.len() as f32
    };
    assert!(rms(&x) > 0.05 && vocal < 0.002, "vocals muted on the double too: {vocal}");
}

#[test]
fn four_decks_mix_with_crossfader_assign() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    // Each deck a different tone; only deck 3 (index 2) plays.
    for (d, f) in [(0u8, 220.0), (1, 330.0), (2, 440.0), (3, 550.0)] {
        load(&mut h, d, sine(f, 20.0, 0.3), Some(120.0));
    }
    render(&mut core, 256);
    h.command(Command::Play { deck: 2 }).unwrap();
    render(&mut core, secs(0.3));
    let out = left(&render(&mut core, secs(0.5)));
    let f = dominant_freq(&out, 150.0, 700.0, 5.0);
    assert!((f - 440.0).abs() < 10.0, "deck 3 heard: {f}");
    // Deck 3 is on side A: crossfader to B silences it; THRU brings it back.
    h.command(Command::Crossfader { value: 1.0 }).unwrap();
    render(&mut core, secs(0.1));
    assert!(rms(&render(&mut core, secs(0.2))) < 1e-3, "side A cut");
    h.command(Command::CrossfaderAssign { deck: 2, side: XfSide::Thru }).unwrap();
    render(&mut core, secs(0.1));
    assert!(rms(&render(&mut core, secs(0.2))) > 0.05, "thru");
    let s = snap(&mut h);
    assert!(s.decks[2].playing && !s.decks[3].playing);
    assert_eq!(s.decks[2].xf_assign, 1);
    // Sync deck 4 to deck 3 (the only playing deck is the master).
    h.command(Command::SyncMode { deck: 3, on: true }).unwrap();
    render(&mut core, 256);
    let s = snap(&mut h);
    assert_eq!(s.master, 2);
    assert!(s.decks[3].synced);
    // Out-of-range decks are refused.
    assert!(h.command(Command::Play { deck: perform_engine::command::DECKS as u8 }).is_err());
}
