//! Sound-fidelity behaviour (perform/FIDELITY.md): band-limited varispeed, platter physics,
//! click-free seams, reverse, and the deterministic script renderer.
mod common;
use common::*;
use perform_engine::script::{self, Script};
use perform_engine::{Command, JogMode, VinylMethod};

fn pos(h: &mut perform_engine::core::CoreHandle) -> f64 {
    snap(h).decks[0].position
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// A 14 kHz tone played at 2× would sit at 28 kHz, above the 24 kHz Nyquist: the old Hermite
/// path folded it back to 20 kHz; the sinc path removes it.
#[test]
fn fast_varispeed_does_not_alias() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(14000.0, 20.0, 0.5), None);
    render(&mut core, 256);
    h.command(Command::PitchRange { deck: 0, percent: 100.0 }).unwrap();
    h.command(Command::Pitch { deck: 0, value: 1.0 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(0.2));
    let new = rms(&left(&render(&mut core, secs(0.5))));
    core.set_legacy_resampler(true);
    render(&mut core, secs(0.05));
    let old = rms(&left(&render(&mut core, secs(0.5))));
    assert!(new < 0.5 * 1e-3, "aliased tone at {new} RMS (tone 0.35)");
    assert!(old > 0.01, "legacy path should alias (sanity), got {old}");
}

/// Passband: at +8 % a 1 kHz tone comes out at 1.08 kHz, at full level.
#[test]
fn pitched_playback_keeps_level() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(1000.0, 20.0, 0.5), None);
    render(&mut core, 256);
    h.command(Command::Pitch { deck: 0, value: 1.0 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(0.2));
    let out = left(&render(&mut core, secs(0.5)));
    let r = rms(&out);
    assert!((r - 0.5 / 2f32.sqrt()).abs() < 0.003, "rms {r}");
}

/// Scratching back and forth through zero speed never steps faster than the sine at top speed.
#[test]
fn scratch_reversals_are_click_free() {
    let amp = 0.5f32;
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(200.0, 30.0, amp), None);
    render(&mut core, 256);
    h.command(Command::Seek { deck: 0, seconds: 10.0 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(0.2));
    h.command(Command::JogTouch { deck: 0, down: true }).unwrap();
    let mut out = Vec::new();
    for k in 0..400 {
        let d = if (k / 25) % 2 == 0 { 3.0 } else { -3.0 };
        h.command(Command::Jog { deck: 0, delta: d, mode: JogMode::Scratch }).unwrap();
        out.extend(left(&render(&mut core, 64)));
    }
    let top = perform_engine::deck::MAX_SCRATCH as f32;
    let bound = 2.0 * std::f32::consts::PI * 200.0 * top / SR as f32 * amp * 1.05;
    let md = max_delta(&out);
    assert!(md <= bound, "max step {md} > {bound}");
}

/// Loop seams: a 1/4-beat loop on a tone that doesn't fit the loop is a phase splice every
/// 122 ms; with the seam crossfade no step exceeds the sine's own (plus the fade's slope).
#[test]
fn loop_seams_are_click_free() {
    let amp = 0.5f32;
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(437.0, 30.0, amp), Some(123.0));
    render(&mut core, 256);
    h.command(Command::Quantize { deck: 0, on: true }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(0.3));
    h.command(Command::Quantize { deck: 0, on: true }).unwrap(); // (from the beat: where this tone's seam is widest)
    h.command(Command::Loop { deck: 0, beats: 0.25 }).unwrap();
    let out = left(&render(&mut core, secs(1.5)));
    let bound = 2.0 * std::f32::consts::PI * 437.0 / SR as f32 * amp * 1.3;
    let md = max_delta(&out);
    assert!(md <= bound, "loop seam step {md} > {bound}");
    // Old hard splice clicks (sanity check that the test can see a seam).
    core.set_legacy_resampler(true);
    let out = left(&render(&mut core, secs(1.0)));
    assert!(max_delta(&out) > 3.0 * bound);
}

/// Vinyl brake: with a 0.5 s brake, pausing travels 0.25 s more (area under 1×→0) and stops.
/// Start: playing from stop loses 0.25 s against instant start.
#[test]
fn vinyl_brake_and_start() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 30.0, 0.5), None);
    render(&mut core, 256);
    h.command(Command::VinylTimes { deck: 0, touch: 0.5, release: 0.5, brake: 0.5, start: 0.5 }).unwrap();
    h.command(Command::Seek { deck: 0, seconds: 10.0 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(1.0));
    // 1 s of playing with a 0.5 s start ramp: 0.75 s of track.
    let p = pos(&mut h);
    assert!((p - 10.75).abs() < 0.01, "after start {p}");
    h.command(Command::Pause { deck: 0 }).unwrap();
    render(&mut core, secs(0.25));
    let mid = snap(&mut h).decks[0].running;
    assert!(mid, "still turning during the brake");
    render(&mut core, secs(0.5));
    let s = snap(&mut h);
    assert!(!s.decks[0].running && !s.decks[0].playing);
    assert!((s.decks[0].position - 11.0).abs() < 0.01, "after brake {}", s.decks[0].position);
}

/// AZ mapping: off = instant; Touch method = brake only; Touch&Release = both, longer at 5.
#[test]
fn az_vinyl_speed_mapping() {
    use perform_engine::deck::Vinyl;
    assert_eq!(Vinyl::az(false, VinylMethod::TouchRelease, 3.0), Vinyl::INSTANT);
    let t = Vinyl::az(true, VinylMethod::Touch, 3.0);
    assert!(t.touch > 0.0 && t.brake > 0.0 && t.release == 0.0 && t.start == 0.0);
    let r = Vinyl::az(true, VinylMethod::Release, 3.0);
    assert!(r.touch == 0.0 && r.release > 0.0);
    assert!(Vinyl::az(true, VinylMethod::TouchRelease, 5.0).brake > Vinyl::az(true, VinylMethod::TouchRelease, 1.0).brake);
    assert!(Command::from_json(r#"{"type":"vinyl_speed","deck":0,"on":true,"method":"touch_release","time":3}"#).is_ok());
    assert!(Command::from_json(r#"{"type":"vinyl_speed","deck":0,"on":true,"method":"touch","time":9}"#).is_err());
}

/// Backspin: let go while spinning backwards; the platter comes back up through zero at the
/// release rate and plays on at 1×.
#[test]
fn backspin_release_ramps_back() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 60.0, 0.5), None);
    render(&mut core, 256);
    h.command(Command::VinylTimes { deck: 0, touch: 0.0, release: 0.25, brake: 0.0, start: 0.0 }).unwrap();
    h.command(Command::Seek { deck: 0, seconds: 30.0 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(0.2));
    h.command(Command::JogTouch { deck: 0, down: true }).unwrap();
    for _ in 0..30 {
        h.command(Command::Jog { deck: 0, delta: -12.0, mode: JogMode::Scratch }).unwrap();
        render(&mut core, 128);
    }
    let v_release = core.decks[0].vel;
    assert!(v_release < -3.0, "spinning back at {v_release}");
    h.command(Command::JogTouch { deck: 0, down: false }).unwrap();
    // From v to +1 at 4×/s.
    let t_back = (1.0 - v_release) * 0.25;
    render(&mut core, secs(t_back * 0.5));
    assert!(core.decks[0].vel < 1.0 && core.decks[0].vel > v_release, "ramping: {}", core.decks[0].vel);
    render(&mut core, secs(t_back * 0.5 + 0.1));
    assert!((core.decks[0].vel - 1.0).abs() < 1e-6, "back to 1×: {}", core.decks[0].vel);
    assert!(snap(&mut h).decks[0].playing);
}

/// Reverse plays backwards at the set tempo and stops at the track start.
#[test]
fn reverse_playback() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 30.0, 0.5), None);
    render(&mut core, 256);
    h.command(Command::Seek { deck: 0, seconds: 1.0 }).unwrap();
    h.command(Command::Reverse { deck: 0, on: true }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(0.5));
    assert!((pos(&mut h) - 0.5).abs() < 0.01, "pos {}", pos(&mut h));
    render(&mut core, secs(1.0));
    let s = snap(&mut h);
    assert!(!s.decks[0].playing && s.decks[0].position < 0.01);
}

/// Script renders are deterministic, commands land on their sample, and the master is the sum
/// of the per-deck stems at unity.
#[test]
fn script_render_is_deterministic() {
    let json = r#"{
        "sample_rate": 44100, "duration": 1.5,
        "decks": [ { "signal": { "kind": "saw", "freq": 110, "secs": 10, "amp": 0.2 } },
                   { "signal": { "kind": "noise", "secs": 10, "amp": 0.1, "seed": 7 } } ],
        "events": [
            { "t": 0.0, "cmd": { "type": "play", "deck": 0 } },
            { "t": 0.1, "cmd": { "type": "play", "deck": 1 } },
            { "t": 0.5, "gesture": { "kind": "backspin", "deck": 0, "revs": -0.3, "secs": 0.15 } },
            { "t": 1.0, "gesture": { "kind": "scratch", "deck": 1, "revs": 0.2, "period": 0.1, "cycles": 2 } }
        ] }"#;
    let s: Script = serde_json::from_str(json).unwrap();
    let a = script::render(&s).unwrap();
    let b = script::render(&s).unwrap();
    assert_eq!(a.master, b.master);
    assert_eq!(a.decks[0], b.decks[0]);
    // (after the mixer smoothers have settled from their defaults onto unity)
    let settle = 2 * 4410;
    let worst = a.master[settle..]
        .iter()
        .zip(a.decks[0][settle..].iter().zip(&a.decks[1][settle..]))
        .map(|(m, (x, y))| (m - (x + y)).abs())
        .fold(0f32, f32::max);
    assert!(worst < 1e-6, "master ≠ sum of stems by {worst}");
    // Deck B starts exactly at 0.1 s (4410 frames; the 4 ms fade-in starts there).
    let first = a.decks[1].chunks(2).position(|f| f[0] != 0.0).unwrap();
    assert_eq!(first, 4410);
}
