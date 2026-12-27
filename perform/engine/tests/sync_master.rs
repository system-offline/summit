//! Master deck, latched beat sync, key sync, beat jump, manual loops, quantize (XDJ-AZ buttons).
mod common;
use common::*;
use perform_engine::Command;

#[test]
fn auto_master_follows_the_playing_deck() {
    let (mut core, mut h) = core();
    load(&mut h, 0, clicks(120.0, 0.0, 30.0), Some(120.0));
    load(&mut h, 1, clicks(125.0, 0.0, 30.0), Some(125.0));
    render(&mut core, 256);
    // Nothing playing: the first deck with a grid is master.
    let s = snap(&mut h);
    assert_eq!(s.master, 0);
    assert!(s.decks[0].master && !s.decks[1].master);
    // Deck 1 plays alone: master hands over.
    h.command(Command::Play { deck: 1 }).unwrap();
    render(&mut core, 256);
    assert_eq!(snap(&mut h).master, 1);
    // Both play: master stays.
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, 256);
    assert_eq!(snap(&mut h).master, 1);
    // MASTER on deck 0 takes it.
    h.command(Command::Master { deck: 0 }).unwrap();
    render(&mut core, 256);
    assert_eq!(snap(&mut h).master, 0);
    // Master stops while the other plays: hand over.
    h.command(Command::Pause { deck: 0 }).unwrap();
    render(&mut core, 256);
    assert_eq!(snap(&mut h).master, 1);
}

#[test]
fn latched_sync_follows_master_tempo_and_phase() {
    let (mut core, mut h) = core();
    load(&mut h, 0, clicks(120.0, 0.0, 60.0), Some(120.0));
    load(&mut h, 1, clicks(126.0, 0.1, 60.0), Some(126.0));
    render(&mut core, 256);
    h.command(Command::Play { deck: 0 }).unwrap();
    h.command(Command::Master { deck: 0 }).unwrap();
    h.command(Command::Seek { deck: 1, seconds: 2.37 }).unwrap();
    h.command(Command::Play { deck: 1 }).unwrap();
    render(&mut core, secs(0.7));
    h.command(Command::SyncMode { deck: 1, on: true }).unwrap();
    render(&mut core, secs(0.3));
    let s = snap(&mut h);
    assert!(s.decks[1].synced);
    // [sync] Tempo matches up to the phase loop's small, bounded correction (±1 % at most; here a
    // few µs of residual error after the alignment jump).
    assert!((s.decks[1].bpm * s.decks[1].rate - 120.0).abs() < 0.01, "{}", s.decks[1].bpm * s.decks[1].rate);
    assert!(s.decks[1].sync_error_ms.abs() < 0.1, "sync error {} ms", s.decks[1].sync_error_ms);
    let phase = |p: f64, off: f64, bpm: f64| ((p - off) * bpm / 60.0).rem_euclid(1.0);
    let mut d = (phase(s.decks[0].position, s.decks[0].beat_offset, 120.0)
        - phase(s.decks[1].position, s.decks[1].beat_offset, 126.0))
    .abs();
    d = d.min(1.0 - d);
    assert!(d < 0.01, "phase diff {d}");
    // Master tempo moves: the synced deck follows.
    h.command(Command::Pitch { deck: 0, value: 0.5 }).unwrap(); // +3 % → 123.6 (default ±6%)
    // [sync] The follower tracks the master's played speed (its 8 ms pitch glide included).
    render(&mut core, secs(0.1));
    let s = snap(&mut h);
    assert!((s.decks[1].bpm * s.decks[1].rate - 123.6).abs() < 0.05, "{}", s.decks[1].bpm * s.decks[1].rate);
    // Sync off: stays where it is, stops following.
    h.command(Command::SyncMode { deck: 1, on: false }).unwrap();
    h.command(Command::Pitch { deck: 0, value: 0.0 }).unwrap();
    render(&mut core, 256);
    let s = snap(&mut h);
    assert!(!s.decks[1].synced);
    assert!((s.decks[1].bpm * s.decks[1].rate - 123.6).abs() < 0.05);
}

#[test]
fn sync_on_the_master_itself_does_nothing() {
    let (mut core, mut h) = core();
    load(&mut h, 0, clicks(120.0, 0.0, 10.0), Some(120.0));
    load(&mut h, 1, clicks(126.0, 0.0, 10.0), Some(126.0));
    render(&mut core, 256);
    h.command(Command::Master { deck: 1 }).unwrap();
    h.command(Command::SyncMode { deck: 1, on: true }).unwrap();
    render(&mut core, 256);
    assert!((snap(&mut h).decks[1].rate - 1.0).abs() < 1e-12);
}

#[test]
fn key_sync_matches_master_key() {
    let (mut core, mut h) = core();
    load(&mut h, 0, sine(440.0, 10.0, 0.3), Some(120.0));
    load(&mut h, 1, sine(440.0, 10.0, 0.3), Some(120.0));
    render(&mut core, 256);
    // Master deck 0 in A minor (8A = 9 + 12), deck 1 in C minor (5A = 0 + 12).
    h.command(Command::Key { deck: 0, key: 21 }).unwrap();
    h.command(Command::Key { deck: 1, key: 12 }).unwrap();
    h.command(Command::Master { deck: 0 }).unwrap();
    h.command(Command::KeySync { deck: 1, on: true }).unwrap();
    render(&mut core, 256);
    let s = snap(&mut h);
    assert!(s.decks[1].key_sync && s.decks[1].keylock);
    // C minor → A minor: −3 semitones (nearest way round).
    assert!((s.decks[1].key_shift + 3.0).abs() < 1e-9, "{}", s.decks[1].key_shift);
    // Relative keys count as a match: A minor master, C major follower → 0.
    h.command(Command::Key { deck: 1, key: 0 }).unwrap();
    render(&mut core, 256);
    assert!(snap(&mut h).decks[1].key_shift.abs() < 1e-9);
    // Unknown key: no shift. Key sync off: shift back to 0.
    h.command(Command::Key { deck: 1, key: 14 }).unwrap(); // D minor → A minor = −5
    render(&mut core, 256);
    assert!((snap(&mut h).decks[1].key_shift + 5.0).abs() < 1e-9);
    h.command(Command::KeySync { deck: 1, on: false }).unwrap();
    render(&mut core, 256);
    assert_eq!(snap(&mut h).decks[1].key_shift, 0.0);
}

#[cfg(feature = "keylock")]
#[test]
fn key_shift_changes_pitch_not_tempo() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 10.0, 0.5), Some(120.0));
    render(&mut core, 256);
    h.command(Command::KeyShift { deck: 0, semitones: 2.0 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(1.0));
    let out = render(&mut core, secs(1.0));
    let f = dominant_freq(&left(&out), 400.0, 560.0, 1.0);
    let want = 440.0 * 2f64.powf(2.0 / 12.0); // 493.9
    assert!((f - want).abs() < 4.0, "freq {f}, want {want}");
    let s = snap(&mut h);
    assert!((s.decks[0].position - 2.0).abs() < 0.05, "tempo unchanged: pos {}", s.decks[0].position);
}

#[test]
fn beat_jump_loops_and_quantize() {
    let (mut core, mut h) = core();
    load(&mut h, 0, clicks(120.0, 0.0, 60.0), Some(120.0));
    render(&mut core, 256);
    h.command(Command::Seek { deck: 0, seconds: 10.0 }).unwrap();
    h.command(Command::BeatJump { deck: 0, beats: 4.0 }).unwrap();
    render(&mut core, 256);
    assert!((snap(&mut h).decks[0].position - 12.0).abs() < 1e-3);
    h.command(Command::BeatJump { deck: 0, beats: -8.0 }).unwrap();
    render(&mut core, 256);
    assert!((snap(&mut h).decks[0].position - 8.0).abs() < 1e-3);
    // Manual loop with quantize: in at 8.1 → 8.0, out at 9.9 → 10.0 (4 beats).
    h.command(Command::Quantize { deck: 0, on: true }).unwrap();
    h.command(Command::Seek { deck: 0, seconds: 8.1 }).unwrap();
    h.command(Command::LoopIn { deck: 0 }).unwrap();
    h.command(Command::Seek { deck: 0, seconds: 9.9 }).unwrap();
    h.command(Command::LoopOut { deck: 0 }).unwrap();
    render(&mut core, 256);
    let s = snap(&mut h);
    assert!(s.decks[0].quantize);
    assert!((s.decks[0].loop_start - 8.0).abs() < 1e-3 && (s.decks[0].loop_end - 10.0).abs() < 1e-3);
    assert!((s.decks[0].loop_beats - 4.0).abs() < 1e-9);
    // Play through: stays inside.
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(3.0));
    let p = snap(&mut h).decks[0].position;
    assert!((8.0..10.0).contains(&p), "pos {p}");
    // Reloop/exit, then re-enter.
    h.command(Command::Reloop { deck: 0 }).unwrap();
    render(&mut core, 256);
    assert!(snap(&mut h).decks[0].loop_start.is_nan());
    h.command(Command::Reloop { deck: 0 }).unwrap();
    render(&mut core, 256);
    let s = snap(&mut h);
    assert!((s.decks[0].loop_start - 8.0).abs() < 1e-3);
    // Quantized hot cue.
    h.command(Command::Pause { deck: 0 }).unwrap();
    h.command(Command::Reloop { deck: 0 }).unwrap();
    h.command(Command::Seek { deck: 0, seconds: 20.2 }).unwrap();
    h.command(Command::Hotcue { deck: 0, index: 0, action: perform_engine::HotcueAction::Set, seconds: None })
        .unwrap();
    render(&mut core, 256);
    assert!((snap(&mut h).decks[0].hotcues[0] - 20.0).abs() < 1e-3);
}

#[test]
fn new_commands_round_trip_json() {
    for j in [
        r#"{"type":"sync_mode","deck":0,"on":true}"#,
        r#"{"type":"master","deck":1}"#,
        r#"{"type":"key_sync","deck":0,"on":true}"#,
        r#"{"type":"key","deck":0,"key":21}"#,
        r#"{"type":"key_shift","deck":0,"semitones":-2}"#,
        r#"{"type":"beat_jump","deck":0,"beats":-4}"#,
        r#"{"type":"loop_in","deck":0}"#,
        r#"{"type":"loop_out","deck":0}"#,
        r#"{"type":"reloop","deck":0}"#,
        r#"{"type":"quantize","deck":1,"on":false}"#,
    ] {
        Command::from_json(j).unwrap_or_else(|e| panic!("{j}: {e}"));
    }
    assert!(Command::from_json(r#"{"type":"key","deck":0,"key":24}"#).is_err());
    assert!(Command::from_json(r#"{"type":"key_shift","deck":0,"semitones":13}"#).is_err());
}

/// [fourdeck × sync] A synced follower's played tempo is the master's tempo times the phase loop's
/// correction (bounded to ±1 %, near zero once locked): assert the locked tempo to 0.05 BPM (0.04 %,
/// far inside the bound and far from any fader move) and, while both play, the beat phase within 1 ms.
#[track_caller]
fn locked(s: &perform_engine::state::Snapshot, d: usize, bpm: f64) {
    let x = &s.decks[d];
    assert!(x.synced, "deck {d} synced");
    let eff = x.bpm * x.rate;
    assert!((eff - bpm).abs() < 0.05, "deck {d} at {eff} BPM, want {bpm}");
    if x.playing && x.sync_error_ms.is_finite() {
        assert!(x.sync_error_ms.abs() < 1.0, "deck {d} phase error {} ms", x.sync_error_ms);
    }
}

/// The user's report: two synced decks playing, MASTER on the other deck, then its fader must drive
/// the old master (CDJ hand-over). Also: SYNC pressed on the master itself latches (lit), so it
/// follows once it loses master.
#[test]
fn master_hand_over_between_two_synced_decks() {
    let (mut core, mut h) = core();
    load(&mut h, 0, clicks(120.0, 0.0, 60.0), Some(120.0));
    load(&mut h, 1, clicks(126.0, 0.1, 60.0), Some(126.0));
    render(&mut core, 256);
    h.command(Command::Play { deck: 0 }).unwrap();
    h.command(Command::Play { deck: 1 }).unwrap();
    render(&mut core, 256);
    assert_eq!(snap(&mut h).master, 0);
    // SYNC on both (the one-shot button the app and the DJControl send).
    h.command(Command::Sync { deck: 1 }).unwrap();
    h.command(Command::Sync { deck: 0 }).unwrap();
    render(&mut core, secs(0.2));
    let s = snap(&mut h);
    assert!(s.decks[0].synced && s.decks[1].synced, "SYNC on the master latches too");
    assert!((s.decks[0].rate - 1.0).abs() < 1e-9, "the master keeps its tempo");
    locked(&s, 1, 120.0);
    // The master's own fader drives the follower and keeps its sync latched.
    h.command(Command::Pitch { deck: 0, value: 0.25 }).unwrap(); // +1.5 % → 121.8 (default ±6%)
    render(&mut core, secs(0.1));
    let s = snap(&mut h);
    assert!(s.decks[0].synced);
    locked(&s, 1, 121.8);
    // Hand over: MASTER on deck 1.
    h.command(Command::Master { deck: 1 }).unwrap();
    render(&mut core, secs(0.1));
    let s = snap(&mut h);
    assert_eq!(s.master, 1);
    assert!(s.decks[1].master && !s.decks[0].master);
    // The new master's fader drives the old one, which stays synced.
    h.command(Command::Pitch { deck: 1, value: 0.0 }).unwrap(); // deck 1 back to 126
    render(&mut core, secs(0.1));
    let s = snap(&mut h);
    assert_eq!(s.master, 1, "master stays on deck 1 while both play");
    assert!(s.decks[0].synced && s.decks[1].synced);
    assert!((s.decks[1].bpm * s.decks[1].rate - 126.0).abs() < 1e-6);
    locked(&s, 0, 126.0);
    // Phase stays aligned after the hand-over.
    let phase = |p: f64, off: f64, bpm: f64| ((p - off) * bpm / 60.0).rem_euclid(1.0);
    let mut d = (phase(s.decks[0].position, s.decks[0].beat_offset, 120.0)
        - phase(s.decks[1].position, s.decks[1].beat_offset, 126.0))
    .abs();
    d = d.min(1.0 - d);
    assert!(d < 0.02, "phase diff {d}");
    // And back again.
    h.command(Command::Master { deck: 0 }).unwrap();
    h.command(Command::Pitch { deck: 0, value: 0.0 }).unwrap(); // 120
    render(&mut core, secs(1.5)); // the phase loop settles after a hand-over (τ 0.35 s)
    let s = snap(&mut h);
    assert_eq!(s.master, 0);
    locked(&s, 1, 120.0);
}

/// 4-deck mode: master, sync, beat jump and quantized hot cues on decks C and D (2, 3).
#[test]
fn decks_c_and_d_sync_master_and_beat_jump() {
    let (mut core, mut h) = core();
    load(&mut h, 2, clicks(120.0, 0.0, 60.0), Some(120.0));
    load(&mut h, 3, clicks(124.0, 0.0, 60.0), Some(124.0));
    render(&mut core, 256);
    h.command(Command::Play { deck: 2 }).unwrap();
    h.command(Command::Play { deck: 3 }).unwrap();
    h.command(Command::Master { deck: 3 }).unwrap();
    h.command(Command::Sync { deck: 2 }).unwrap();
    render(&mut core, secs(0.3));
    let s = snap(&mut h);
    assert_eq!(s.master, 3);
    locked(&s, 2, 124.0);
    h.command(Command::Pitch { deck: 3, value: -0.25 }).unwrap(); // 124 × 0.985 (default ±6%)
    render(&mut core, secs(0.1));
    let s = snap(&mut h);
    locked(&s, 2, 124.0 * 0.985);
    for d in [2u8, 3] {
        h.command(Command::Pause { deck: d }).unwrap();
        h.command(Command::Seek { deck: d, seconds: 10.0 }).unwrap();
        h.command(Command::BeatJump { deck: d, beats: 4.0 }).unwrap();
        render(&mut core, 256);
        let s = snap(&mut h);
        let beat = 60.0 / s.decks[d as usize].bpm;
        assert!((s.decks[d as usize].position - (10.0 + 4.0 * beat)).abs() < 1e-3, "deck {d}");
        h.command(Command::BeatJump { deck: d, beats: -8.0 }).unwrap();
        render(&mut core, 256);
        let s = snap(&mut h);
        assert!((s.decks[d as usize].position - (10.0 - 4.0 * beat)).abs() < 1e-3, "deck {d}");
        // Quantized hot cue on C/D lands on the grid.
        h.command(Command::Quantize { deck: d, on: true }).unwrap();
        h.command(Command::Seek { deck: d, seconds: 20.1 }).unwrap();
        h.command(Command::Hotcue { deck: d, index: 7, action: perform_engine::HotcueAction::Set, seconds: None })
            .unwrap();
        render(&mut core, 256);
        let s = snap(&mut h);
        let at = s.decks[d as usize].hotcues[7];
        assert!(((at / beat) - (at / beat).round()).abs() < 0.01, "deck {d} pad 8 at {at}");
    }
}

/// CDJ: a synced follower's tempo fader is ignored (it used to jump off tempo while still showing
/// synced). SYNC off gives the fader back; MASTER on that deck makes its fader lead.
#[test]
fn synced_follower_fader_is_ignored_until_it_leads() {
    let (mut core, mut h) = core();
    load(&mut h, 0, clicks(120.0, 0.0, 60.0), Some(120.0));
    load(&mut h, 1, clicks(126.0, 0.0, 60.0), Some(126.0));
    render(&mut core, 256);
    h.command(Command::Play { deck: 0 }).unwrap();
    h.command(Command::Play { deck: 1 }).unwrap();
    h.command(Command::Master { deck: 0 }).unwrap();
    h.command(Command::SyncMode { deck: 1, on: true }).unwrap();
    render(&mut core, secs(0.3));
    h.command(Command::Pitch { deck: 1, value: -0.8 }).unwrap();
    render(&mut core, secs(0.1));
    let s = snap(&mut h);
    assert!(s.decks[1].synced, "still synced");
    locked(&s, 1, 120.0);
    // MASTER here: now this fader leads and deck 0 (not synced) keeps its own tempo.
    h.command(Command::Master { deck: 1 }).unwrap();
    h.command(Command::SyncMode { deck: 0, on: true }).unwrap();
    h.command(Command::Pitch { deck: 1, value: 0.5 }).unwrap(); // 126 × 1.03 = 129.78 (default ±6%)
    render(&mut core, secs(1.5)); // the phase loop settles after a hand-over (τ 0.35 s)
    let s = snap(&mut h);
    assert!((s.decks[1].bpm * s.decks[1].rate - 129.78).abs() < 1e-6);
    locked(&s, 0, 129.78);
    // Deck 0's fader is now the ignored one; SYNC off hands it back.
    h.command(Command::Pitch { deck: 0, value: 0.0 }).unwrap();
    render(&mut core, secs(0.1));
    locked(&snap(&mut h), 0, 129.78);
    h.command(Command::SyncMode { deck: 0, on: false }).unwrap();
    h.command(Command::Pitch { deck: 0, value: 0.0 }).unwrap();
    render(&mut core, 256);
    let s = snap(&mut h);
    assert!(!s.decks[0].synced && (s.decks[0].rate - 1.0).abs() < 1e-9);
}

/// SYNC is a deck setting: the next track loaded there keeps it, at the master's tempo (×½ / ×2 picked anew), starting
/// from its own start; and off stays off.
#[test]
fn sync_stays_on_for_the_next_track() {
    let (mut core, mut h) = core();
    load(&mut h, 0, clicks(120.0, 0.0, 60.0), Some(120.0));
    load(&mut h, 1, clicks(126.0, 0.1, 60.0), Some(126.0));
    render(&mut core, 256);
    h.command(Command::Play { deck: 0 }).unwrap();
    h.command(Command::SyncMode { deck: 1, on: true }).unwrap();
    render(&mut core, secs(0.2));
    for (bpm, plays) in [(128.0, 120.0), (62.0, 60.0)] {
        load(&mut h, 1, clicks(bpm, 0.1, 60.0), Some(bpm));
        render(&mut core, secs(0.2));
        let s = snap(&mut h);
        assert!(s.decks[1].synced, "{bpm}: SYNC went off with the load");
        assert!((s.decks[1].bpm * s.decks[1].rate - plays).abs() < 0.05, "{bpm}: {}", s.decks[1].bpm * s.decks[1].rate);
        assert!(s.decks[1].position < 1e-3, "{bpm}: the load moved it to {}", s.decks[1].position);
        h.command(Command::Play { deck: 1 }).unwrap();
        render(&mut core, secs(0.4));
        let s = snap(&mut h);
        assert!(s.decks[1].sync_error_ms.abs() < 0.5, "{bpm}: {} ms off the beat", s.decks[1].sync_error_ms);
        h.command(Command::Pause { deck: 1 }).unwrap();
        render(&mut core, secs(0.3));
    }
    h.command(Command::SyncMode { deck: 1, on: false }).unwrap();
    render(&mut core, 256);
    load(&mut h, 1, clicks(126.0, 0.1, 60.0), Some(126.0));
    render(&mut core, 256);
    assert!(!snap(&mut h).decks[1].synced);
}
