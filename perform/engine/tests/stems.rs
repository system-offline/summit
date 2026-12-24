//! Stems on a deck (engine/src/stems.rs, perform/STEMS.md): stems sum to the mix, stay in sync
//! through seeks, loops, scratching and keylock, switch click-free, and cost little CPU.
mod common;
use std::sync::Arc;

use common::*;
use perform_engine::core::{Core, CoreHandle, Msg};
use perform_engine::stems::{StemAction, StemSet};
use perform_engine::{Command, JogMode};

const LEN_S: f64 = 30.0;

/// Synthetic stems: vocals (a gliding tone), drums (clicks), bass (low tone), other (noise-ish
/// chord). The mix is their sum, so inst (= mix − the other three) is exactly `other` up to the
/// 16-bit storage of the stems.
fn synth() -> (Vec<f32>, [Vec<f32>; 3]) {
    let n = (LEN_S * SR as f64) as usize;
    let mut v = vec![0f32; 2 * n];
    let mut d = vec![0f32; 2 * n];
    let mut b = vec![0f32; 2 * n];
    let mut o = vec![0f32; 2 * n];
    let cl = clicks(124.0, 0.05, LEN_S);
    let mut seed = 1u32;
    for i in 0..n {
        let t = i as f64 / SR as f64;
        let vf = 440.0 + 60.0 * (t * 0.7).sin();
        let vs = 0.15 * (2.0 * std::f64::consts::PI * vf * t).sin() as f32;
        let bs = 0.15 * (2.0 * std::f64::consts::PI * 55.0 * t).sin() as f32;
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let noise = (seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5;
        let os = 0.08 * (2.0 * std::f64::consts::PI * 1320.0 * t).sin() as f32 + 0.02 * noise;
        for c in 0..2 {
            v[2 * i + c] = vs;
            d[2 * i + c] = 0.2 * cl[2 * i + c];
            b[2 * i + c] = bs * if c == 0 { 1.0 } else { 0.9 };
            o[2 * i + c] = os;
        }
    }
    let mix: Vec<f32> = (0..2 * n).map(|i| v[i] + d[i] + b[i] + o[i]).collect();
    (mix, [v, d, b])
}

struct Rig {
    core: Core,
    h: CoreHandle,
}

fn rig(mix: &[f32], stems: &[Vec<f32>; 3], with_stems: bool) -> Rig {
    let (mut core, mut h) = common::core();
    unity_mixer(&mut h);
    load(&mut h, 0, mix.to_vec(), None); // no BPM: loops and jumps use 120, the same for every rig
    render(&mut core, 256);
    if with_stems {
        let set = Arc::new(StemSet::from_f32([&stems[0], &stems[1], &stems[2]], SR, "synth"));
        h.send(Msg::Stems { deck: 0, gen: 1, set }).unwrap();
    }
    // Same warm-up either way (mixer smoothers settle), so renders compare sample for sample.
    render(&mut core, secs(0.1));
    assert_eq!(snap(&mut h).decks[0].stems.ready, with_stems);
    Rig { core, h }
}

fn stem(s: usize, action: StemAction) -> Command {
    Command::Stem { deck: 0, stem: s as u8, action, level: None }
}

/// Play the same performance on several rigs: seek, play, a loop, a beat jump, a scratch, pitch.
fn perform(r: &mut Rig, keylock: bool) -> Vec<f32> {
    let h = &mut r.h;
    let mut out = Vec::new();
    h.command(Command::Seek { deck: 0, seconds: 3.0 }).unwrap();
    h.command(Command::Keylock { deck: 0, on: keylock }).unwrap();
    h.command(Command::Pitch { deck: 0, value: 0.4 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    out.extend(render(&mut r.core, secs(1.0)));
    r.h.command(Command::Loop { deck: 0, beats: 1.0 }).unwrap();
    out.extend(render(&mut r.core, secs(1.5)));
    r.h.command(Command::Loop { deck: 0, beats: 0.0 }).unwrap();
    r.h.command(Command::Seek { deck: 0, seconds: 12.0 }).unwrap();
    out.extend(render(&mut r.core, secs(0.7)));
    r.h.command(Command::BeatJump { deck: 0, beats: -4.0 }).unwrap();
    out.extend(render(&mut r.core, secs(0.5)));
    if !keylock {
        r.h.command(Command::JogTouch { deck: 0, down: true }).unwrap();
        for k in 0..60 {
            let d = if (k / 10) % 2 == 0 { 8.0 } else { -8.0 };
            r.h.command(Command::Jog { deck: 0, delta: d, mode: JogMode::Scratch }).unwrap();
            out.extend(render(&mut r.core, 256));
        }
        r.h.command(Command::JogTouch { deck: 0, down: false }).unwrap();
        out.extend(render(&mut r.core, secs(0.5)));
    }
    out
}

fn max_abs_diff(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
}

/// With every stem on, a deck with stems attached plays the mix bit for bit (same path).
#[test]
fn all_stems_on_is_the_mix_bit_exact() {
    let (mix, stems) = synth();
    let a = perform(&mut rig(&mix, &stems, false), false);
    let b = perform(&mut rig(&mix, &stems, true), false);
    assert_eq!(max_abs_diff(&a, &b), 0.0);
    let a = perform(&mut rig(&mix, &stems, false), true);
    let b = perform(&mut rig(&mix, &stems, true), true);
    assert_eq!(max_abs_diff(&a, &b), 0.0, "keylock");
}

/// The four stems, each soloed and played through the same seek / loop / jump / scratch / pitch
/// performance, sum back to the mix: nothing drifts, every stem gets identical transport.
#[test]
fn soloed_stems_sum_to_the_mix_through_seek_loop_and_scratch() {
    let (mix, stems) = synth();
    let reference = perform(&mut rig(&mix, &stems, false), false);
    let mut sum = vec![0f32; reference.len()];
    let mut energy = [0f32; 4];
    for s in 0..4 {
        let mut r = rig(&mix, &stems, true);
        r.h.command(stem(s, StemAction::Solo)).unwrap();
        render(&mut r.core, secs(0.05)); // let the solo ramp finish before the performance
        let out = perform(&mut r, false);
        energy[s] = rms(&out);
        for (a, b) in sum.iter_mut().zip(&out) {
            *a += b;
        }
    }
    let err = max_abs_diff(&sum, &reference);
    let res_db = 20.0 * (rms(&sum.iter().zip(&reference).map(|(a, b)| a - b).collect::<Vec<_>>()) / rms(&reference)).log10();
    assert!(err < 2e-4, "sum of solos differs from the mix by {err} (residual {res_db:.1} dB)");
    assert!(energy.iter().all(|&e| e > 1e-3), "every stem audible: {energy:?}");
}

/// Under keylock the stretcher sees one mixed stream: a deck with vocals muted plays exactly what
/// a deck loaded with an instrumental (mix − vocals) plays, through the same keylock, loop, seek and
/// jump performance. (Time-stretching isn't linear, so this, not a sum of solos, is the check.)
#[test]
fn keylock_plays_the_mixed_stream() {
    let (mix, stems) = synth();
    let mut r = rig(&mix, &stems, true);
    r.h.command(stem(0, StemAction::Off)).unwrap();
    render(&mut r.core, secs(0.05));
    let novox = perform(&mut r, true);
    // The vocals as the deck holds them (16-bit), so both decks feed the stretcher the same numbers.
    let set = StemSet::from_f32([&stems[0], &stems[1], &stems[2]], SR, "synth");
    let instrumental: Vec<f32> = mix.iter().zip(&set.data[0]).map(|(m, &v)| m + (-set.unit) * v as f32).collect();
    let mut r = rig(&instrumental, &stems, false);
    render(&mut r.core, secs(0.05));
    let want = perform(&mut r, true);
    let err: Vec<f32> = novox.iter().zip(&want).map(|(a, b)| a - b).collect();
    let rel_db = 20.0 * (rms(&err) / rms(&want)).log10();

    assert!(rel_db < -100.0, "keylock stems vs instrumental: {rel_db:.1} dB");
}

/// Toggling a stem while playing ramps (no step in the output) and lands on the right level.
#[test]
fn stem_toggle_is_click_free() {
    let n = secs(4.0);
    // A loud low tone as the "bass" stem, so a hard cut would be a big step.
    let bass = sine(60.0, 4.0, 0.6);
    let zero = vec![0f32; 2 * n];
    let mix = bass.clone();
    let stems = [zero.clone(), zero.clone(), bass.clone()];
    let mut r = rig(&mix, &stems, true);
    r.h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut r.core, secs(0.5));
    let steady = max_delta(&left(&render(&mut r.core, secs(0.2))));
    // Toggle at the worst moment (any): the step stays at the sine's own slope.
    r.h.command(stem(2, StemAction::Toggle)).unwrap();
    let off = left(&render(&mut r.core, secs(0.2)));
    assert!(max_delta(&off) <= steady * 1.05, "mute step {} vs steady {}", max_delta(&off), steady);
    assert!(rms(&off[secs(0.05)..]) < 1e-4, "bass muted");
    r.h.command(stem(2, StemAction::Toggle)).unwrap();
    let on = left(&render(&mut r.core, secs(0.2)));
    assert!(max_delta(&on) <= steady * 1.05);
    assert!((rms(&on[secs(0.05)..]) - 0.6 / 2f32.sqrt()).abs() < 0.01, "back at full level");
    let s = snap(&mut r.h).decks[0].stems;
    assert!(s.ready && s.on[2]);
}

/// Loading another track drops the stems and resets the pads; stale stems (old load generation)
/// are ignored.
#[test]
fn stems_follow_the_load() {
    let (mix, stems) = synth();
    let mut r = rig(&mix, &stems, true);
    r.h.command(stem(0, StemAction::Off)).unwrap();
    render(&mut r.core, 256);
    load(&mut r.h, 0, mix.clone(), None); // gen 1 again in the helper: use a new gen below
    let t = Arc::new(perform_engine::Track::from_samples(mix.clone(), SR, None));
    r.h.send(Msg::Load { deck: 0, track: t, gen: 7 }).unwrap();
    render(&mut r.core, 2048);
    let s = snap(&mut r.h).decks[0].stems;
    assert!(!s.ready && s.on == [true; 4], "{s:?}");
    let set = Arc::new(StemSet::from_f32([&stems[0], &stems[1], &stems[2]], SR, "old"));
    r.h.send(Msg::Stems { deck: 0, gen: 1, set }).unwrap();
    render(&mut r.core, 256);
    assert!(!snap(&mut r.h).decks[0].stems.ready, "stale stems ignored");
}

/// Commands parse from JSON as the UI sends them.
#[test]
fn stem_command_json() {
    let c = Command::from_json(r#"{"type":"stem","deck":1,"stem":3,"action":"solo"}"#).unwrap();
    assert_eq!(c, Command::Stem { deck: 1, stem: 3, action: StemAction::Solo, level: None });
    let c = Command::from_json(r#"{"type":"stem","deck":0,"stem":0,"action":"on","level":0.5}"#).unwrap();
    assert_eq!(c, Command::Stem { deck: 0, stem: 0, action: StemAction::On, level: Some(0.5) });
    assert!(Command::from_json(r#"{"type":"stem","deck":0,"stem":4,"action":"on"}"#).is_err());
}

/// CPU: stems with mutes cost about as much as the mix (one read head, mixed at the source).
/// Loose bound so debug builds pass; release numbers are in perform/STEMS.md.
#[test]
fn stems_cpu_is_small() {
    let (mix, stems) = synth();
    let time = |with: bool| {
        let mut r = rig(&mix, &stems, with);
        r.core.set_measure(false);
        if with {
            r.h.command(stem(0, StemAction::Off)).unwrap();
            r.h.command(stem(2, StemAction::Off)).unwrap();
        }
        r.h.command(Command::Pitch { deck: 0, value: 0.5 }).unwrap();
        r.h.command(Command::Play { deck: 0 }).unwrap();
        render(&mut r.core, 4096);
        let t0 = std::time::Instant::now();
        render(&mut r.core, secs(5.0));
        t0.elapsed().as_secs_f64() / 5.0
    };
    let base = time(false);
    let st = time(true);
    assert!(st < 0.25, "stems deck uses {:.1} % of a core", st * 100.0);
    eprintln!("varispeed deck: mix {:.2} %, stems {:.2} % of a core", base * 100.0, st * 100.0);
}

/// [review] An effect on a stem while the key is an octave down and the deck runs as fast as it goes: the stretcher
/// reads two frames per frame, the lane's buffer holds them all (it was half as long: a panic in the callback).
#[test]
fn stem_fx_an_octave_down_at_full_speed() {
    let (mix, stems) = synth();
    let mut r = rig(&mix, &stems, true);
    for c in [
        Command::Seek { deck: 0, seconds: 1.0 },
        Command::Keylock { deck: 0, on: true },
        Command::KeyShift { deck: 0, semitones: -12.0 },
        Command::PitchRange { deck: 0, percent: 100.0 },
        Command::Pitch { deck: 0, value: 1.0 },
        Command::FxSelect { unit: 0, kind: perform_engine::fx::FxKind::Echo },
        Command::FxChannel { unit: 0, channel: 0 },
        Command::FxPart { unit: 0, part: 1 },
        Command::FxDepth { unit: 0, value: 1.0 },
        Command::FxOn { unit: 0, on: true },
        Command::Play { deck: 0 },
    ] {
        r.h.command(c).unwrap();
    }
    for _ in 0..200 {
        r.h.command(Command::Jog { deck: 0, delta: 20.0, mode: JogMode::Nudge }).unwrap();
        let out = render(&mut r.core, 256);
        assert!(out.iter().all(|x| x.is_finite()));
    }
    assert!(snap(&mut r.h).decks[0].playing);
}
