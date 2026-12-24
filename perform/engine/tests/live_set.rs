//! A live set at random: six decks, stems, sampler, every command in any order and at any rate, blocks of 1..2048
//! frames, 44.1 / 48 / 96 kHz. After every block: finite, under the limiter's ceiling, nothing allocated or freed on the
//! audio thread, no click the music doesn't have, stopped decks silent, decks move as their tempo says. At the end
//! everything goes home: the tails die, and the engine plays a track bit for bit as a new one does.
//!
//! `SET_SEED=7 SET_MODE=wild` (or `smooth`, `wide`) replays one run; `SET_RUNS=300 ... -- --ignored --nocapture` is the long hunt (every
//! failure is shrunk to the few commands that make it).
mod common;
#[path = "live_set/rig.rs"]
mod rig;
use rig::*;

fn env(k: &str) -> Option<u64> {
    std::env::var(k).ok().and_then(|s| s.parse().ok())
}

fn hunt(runs: std::ops::RangeInclusive<u64>, steps: usize, shrink: bool) -> Vec<String> {
    let only = std::env::var("SET_MODE").ok();
    let mut out: Vec<(String, String)> = Vec::new();
    for seed in runs {
        for mode in [Mode::Wild, Mode::Smooth, Mode::Wide] {
            if only.as_ref().is_some_and(|m| *m != format!("{mode:?}").to_lowercase()) {
                continue;
            }
            let s = Script::random(seed, mode, steps);
            let Err(f) = s.play() else { continue };
            println!("seed {seed} {mode:?} {} Hz: {f}", s.sr);
            // (One of each kind is worth shrinking.)
            let kind = format!("{mode:?} {}", f.kind);
            if out.iter().any(|(k, _)| *k == kind) {
                continue;
            }
            let told = if shrink { s.shrink(&f) } else { f.to_string() };
            println!("  {told}");
            out.push((kind, format!("seed {seed} {mode:?} {} Hz: {told}", s.sr)));
        }
    }
    out.into_iter().map(|x| x.1).collect()
}

#[test]
fn a_short_set_at_random() {
    let bad = match env("SET_SEED") {
        Some(s) => hunt(s..=s, env("SET_STEPS").unwrap_or(120) as usize, true),
        None => hunt(1..=6, 60, false),
    };
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
#[ignore = "long: the hunt itself"]
fn a_long_night() {
    let from = env("SET_FROM").unwrap_or(100);
    let bad = hunt(from..=from + env("SET_RUNS").unwrap_or(60) - 1, env("SET_STEPS").unwrap_or(120) as usize, true);
    assert!(bad.is_empty(), "{}", bad.join("\n\n"));
}

/// Written by hand: things that meet in a real set, with every check of the random one, at three rates.
#[test]
fn what_meets_in_a_real_set() {
    use perform_engine::fx::{BuildKind, FxKind, MASTER};
    use perform_engine::sampler::SampleMode;
    use perform_engine::stems::StemAction;
    use perform_engine::Command::*;
    let play = |blocks, n| Do::Play(blocks, n);
    let on = |unit, kind, channel| [Do::Cmd(FxSelect { unit, kind }), Do::Cmd(FxChannel { unit, channel }), Do::Cmd(FxDepth { unit, value: 1.0 }), Do::Cmd(FxOn { unit, on: true })];
    let two = || vec![Do::Load(0, 0), Do::Load(1, 1), Do::Stems(0), Do::Stems(1), Do::Cmd(Play { deck: 0 }), Do::Cmd(Play { deck: 1 }), play(100, 256)];
    let mut sets: Vec<(String, Vec<Do>)> = Vec::new();

    let mut s = two();
    s.extend([Do::Cmd(Keylock { deck: 0, on: true }), Do::Cmd(KeyShift { deck: 0, semitones: 3.0 }), Do::Cmd(Loop { deck: 0, beats: 0.25 })]);
    s.extend(on(0, FxKind::Echo, 0));
    s.extend([play(200, 128), Do::Cmd(Stem { deck: 0, stem: 1, action: StemAction::Off, level: None }), Do::Cmd(FxFreeze { unit: 0, on: true }), play(200, 128)]);
    s.extend([Do::Cmd(KeyShift { deck: 0, semitones: -5.0 }), play(50, 64), Do::Cmd(Loop { deck: 0, beats: 1.0 }), play(100, 441), Do::Cmd(FxFreeze { unit: 0, on: false }), Do::Cmd(Stem { deck: 0, stem: 1, action: StemAction::Reset, level: None }), play(100, 441)]);
    sets.push(("key shift, loop, stems, freeze".into(), s));

    for (kind, frozen) in [(FxKind::Echo, false), (FxKind::Echo, true), (FxKind::Reverb, true), (FxKind::PingPong, true), (FxKind::Delay, true)] {
        for load in [false, true] {
            for deck in [0u8, 3] {
                let mut s = two();
                s.extend([Do::Load(3, 2), Do::Cmd(Play { deck: 3 })]);
                s.extend(on(1, kind, deck));
                s.extend([play(200, 256), Do::Cmd(FxFreeze { unit: 1, on: frozen }), play(20, 256), Do::Cmd(FxOn { unit: 1, on: false }), play(20, 256)]);
                s.push(if load { Do::Load(deck, 3) } else { Do::Cmd(Eject { deck }) });
                s.extend([play(300, 256), Do::Cmd(Play { deck }), play(200, 256)]);
                sets.push((format!("{kind:?} frozen {frozen}, deck {deck} {}", if load { "loaded" } else { "ejected" }), s));
            }
        }
    }

    for k in FxKind::ALL.into_iter().filter(|k| !matches!(k, FxKind::Noise | FxKind::Trans | FxKind::Gate | FxKind::Mobius)) {
        for from in [FxKind::Echo, FxKind::Reverb] {
            let mut s = two();
            s.extend(on(0, from, MASTER));
            s.extend([play(200, 256), Do::Cmd(FxFreeze { unit: 0, on: true }), play(50, 256), Do::Cmd(FxSelect { unit: 0, kind: k }), Do::Cmd(FxFreeze { unit: 0, on: true }), play(100, 256)]);
            s.extend([Do::Cmd(FxSelect { unit: 0, kind: from }), play(1, 64), Do::Cmd(FxFreeze { unit: 0, on: true }), play(100, 256)]);
            sets.push((format!("frozen {from:?} to {k:?} and back"), s));
        }
    }

    let mut s = two();
    s.extend([Do::Sample(0, 1, SampleMode::Loop), Do::Sample(1, 0, SampleMode::OneShot), Do::Sample(2, 2, SampleMode::Loop), Do::Cmd(Quantize { deck: 0, on: true }), Do::Cmd(Quantize { deck: 1, on: true }), Do::Cmd(Master { deck: 0 })]);
    let pad = |slot| Do::Cmd(SamplerPad { slot, down: true, deck: 255 });
    s.extend([pad(0), pad(2), play(400, 256), Do::Cmd(Eject { deck: 0 }), play(300, 256), pad(1), play(10, 64), Do::Cmd(SamplerBank { bank: 2 }), Do::NoSample(1), play(10, 64), Do::NoSample(0), play(50, 64), Do::Sample(2, 1, SampleMode::Loop), play(50, 64), Do::Cmd(Eject { deck: 1 }), pad(2), play(300, 256)]);
    sets.push(("sampler loops, the master ejects, banks and sounds change".into(), s));

    for value in [1.0, -1.0] {
        let mut s = two();
        s.extend([0u8, 1].map(|deck| Do::Cmd(Keylock { deck, on: true })));
        s.extend([Do::Cmd(Master { deck: 0 }), Do::Cmd(SyncMode { deck: 1, on: true }), Do::Cmd(PitchRange { deck: 0, percent: 100.0 }), Do::Cmd(Pitch { deck: 0, value }), play(400, 256), Do::Cmd(KeyShift { deck: 1, semitones: 12.0 * value }), play(200, 256), Do::Cmd(Pitch { deck: 0, value: -0.5 * value }), play(300, 256)]);
        sets.push((format!("sync under key lock, pitch {value}"), s));
    }

    for kind in [BuildKind::Echo, BuildKind::Roll, BuildKind::Pump] {
        for deck in [0u8, 3] {
            let mut s = two();
            s.extend([Do::Load(3, 0), Do::Cmd(Play { deck: 3 }), Do::Cmd(BuildSelect { kind }), Do::Cmd(BuildHold { deck, beats: 4.0 }), play(300, 256), Do::Load(deck, 1), play(20, 256), Do::Cmd(Play { deck }), play(200, 256), Do::Cmd(BuildRelease { deck }), play(300, 256)]);
            sets.push((format!("{kind:?} build held through a load on deck {deck}"), s));
        }
    }

    for kind in [FxKind::Echo, FxKind::Reverb, FxKind::Spiral, FxKind::Helix, FxKind::Roll, FxKind::EndlessPhaser] {
        let mut s = two();
        s.extend((2..6).flat_map(|d| [Do::Load(d, d as u8 % 4), Do::Cmd(Play { deck: d })]));
        s.extend(on(0, kind, 1));
        s.push(play(200, 256));
        for ch in [5, 0, 4, MASTER, 2, 1] {
            s.extend([Do::Cmd(FxChannel { unit: 0, channel: ch }), play(3, 128), Do::Cmd(FxOn { unit: 0, on: ch % 2 == 0 }), play(40, 128)]);
        }
        s.extend([Do::Cmd(FxPart { unit: 0, part: 1 }), play(40, 128), Do::Cmd(FxOn { unit: 0, on: true }), play(60, 128), Do::Cmd(FxPart { unit: 0, part: 0 }), play(60, 128)]);
        sets.push((format!("{kind:?} from channel to channel"), s));
    }

    let mut bad = Vec::new();
    for (i, (name, steps)) in sets.into_iter().enumerate() {
        for mode in [Mode::Smooth, Mode::Wild] {
            let s = Script { sr: [48000, 44100, 96000][i % 3], mode, steps: steps.clone(), compare: i % 12 == 0 };
            if let Err(f) = s.play() {
                println!("{name}, {mode:?}: {f}");
                bad.push(format!("{name}, {mode:?}: {}", if std::env::var("SET_SHRINK").is_ok() { s.shrink(&f) } else { f.to_string() }));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
