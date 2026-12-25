//! Wave 2A Audio Standards Audit tests: H6, M4, M5, M6, L3, L5.
mod common;
use std::sync::Arc;

use common::*;
use perform_engine::command::XfSide;
use perform_engine::controller::rekordbox::import_csv;
use perform_engine::core::Msg;
use perform_engine::djfilter::{DjFilter, Shape};
use perform_engine::dsp::{high_pass_hz, low_pass_hz};
use perform_engine::fx::{Clock, ColourKind, FxKind, FxUnit, BEATS, CF_A, CF_B, MASTER, PART_VOCALS, SAMPLER};
use perform_engine::sampler::{SampleAudio, SampleMode};
use perform_engine::stems::StemSet;
use perform_engine::Command;

const BPM: f64 = 128.0;

fn goertzel(x: &[f32], f: f64) -> f64 {
    let w = 2.0 * std::f64::consts::PI * f / SR as f64;
    let coeff = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f64, 0.0f64);
    for &v in x {
        let s = v as f64 + coeff * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    ((s1 * s1 + s2 * s2 - coeff * s1 * s2).max(0.0)).sqrt() / x.len().max(1) as f64
}

fn db(v: f64) -> f64 {
    20.0 * v.max(1e-12).log10()
}

/// Synthetic stems: vocals = 440 Hz pulsed on every beat, drums = clicks, bass = 55 Hz, inst = 1320 Hz.
fn synth_stems(len_s: f64) -> (Vec<f32>, [Vec<f32>; 3]) {
    let n = secs(len_s);
    let beat = 60.0 / BPM * SR as f64;
    let mut v = vec![0f32; 2 * n];
    let mut d = vec![0f32; 2 * n];
    let mut b = vec![0f32; 2 * n];
    let mut o = vec![0f32; 2 * n];
    let cl = clicks(BPM, 0.0, len_s);
    for i in 0..n {
        let t = i as f64 / SR as f64;
        let k = (i as f64 % beat) as f32 / SR as f32;
        let env = (k / 0.004).min(1.0) * (-k / 0.09).exp();
        let vs = 0.25 * env * (2.0 * std::f64::consts::PI * 440.0 * t).sin() as f32;
        let bs = 0.20 * (2.0 * std::f64::consts::PI * 55.0 * t).sin() as f32;
        let os = 0.15 * (2.0 * std::f64::consts::PI * 1320.0 * t).sin() as f32;
        for c in 0..2 {
            v[2 * i + c] = vs;
            d[2 * i + c] = 0.2 * cl[2 * i + c];
            b[2 * i + c] = bs;
            o[2 * i + c] = os;
        }
    }
    let mix: Vec<f32> = (0..2 * n).map(|i| v[i] + d[i] + b[i] + o[i]).collect();
    (mix, [v, d, b])
}

// ------------------------------------------------------------------ [H6] Stem Beat FX post-stretcher & post-fader

#[test]
fn h6_stem_beat_fx_tail_survives_channel_fader_and_crossfader() {
    let (mix, stems) = synth_stems(12.0);
    for keylock in [false, true] {
        for kind in [FxKind::Echo, FxKind::Reverb] {
            for way in ["fader", "crossfader"] {
                let (mut c, mut h) = core();
                unity_mixer(&mut h);
                load(&mut h, 0, mix.clone(), Some(BPM));
                render(&mut c, 256);
                let set = Arc::new(StemSet::from_f32([&stems[0], &stems[1], &stems[2]], SR, "h6"));
                h.send(Msg::Stems { deck: 0, gen: 1, set }).unwrap();
                for cmd in [
                    Command::Keylock { deck: 0, on: keylock },
                    Command::CrossfaderAssign { deck: 0, side: XfSide::A },
                    Command::Crossfader { value: 0.0 },
                    Command::Volume { deck: 0, value: 1.0 },
                    Command::FxSelect { unit: 0, kind },
                    Command::FxBeats { unit: 0, beats: if kind == FxKind::Reverb { 8.0 } else { 0.5 } },
                    Command::FxDepth { unit: 0, value: 0.85 },
                    Command::FxChannel { unit: 0, channel: 0 },
                    Command::FxPart { unit: 0, part: PART_VOCALS },
                    Command::FxOn { unit: 0, on: true },
                    Command::Play { deck: 0 },
                ] {
                    h.command(cmd).unwrap();
                }
                render(&mut c, secs(2.5));
                // Pull the fader or sweep crossfader to B: dry stems must vanish while the vocal FX tail rings on!
                match way {
                    "fader" => h.command(Command::Volume { deck: 0, value: 0.0 }).unwrap(),
                    _ => h.command(Command::Crossfader { value: 1.0 }).unwrap(),
                }
                let out = render(&mut c, secs(1.2));
                let l = left(&out);
                let after = &l[secs(0.15)..secs(0.95)];
                let vocal_tail = if kind == FxKind::Reverb {
                    db(rms(after) as f64)
                } else {
                    db(goertzel(after, 440.0))
                };
                let bass_bleed = db(goertzel(after, 55.0));
                let inst_bleed = db(goertzel(after, 1320.0));
                println!("[H6] keylock={keylock} {kind:?} {way}: vocal tail {vocal_tail:.1} dB, bass {bass_bleed:.1} dB, inst {inst_bleed:.1} dB");
                assert!(vocal_tail > -40.0, "keylock={keylock} {kind:?} {way}: vocal tail killed by fader ({vocal_tail:.1} dB)");
                assert!(bass_bleed < -65.0, "keylock={keylock} {kind:?} {way}: dry bass leaked ({bass_bleed:.1} dB)");
                assert!(inst_bleed < -65.0, "keylock={keylock} {kind:?} {way}: dry inst leaked ({inst_bleed:.1} dB)");
            }
        }
    }
    // PFL cue still hears BOTH vocals and non-target stems with the fader down.
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, mix, Some(BPM));
    render(&mut c, 256);
    let set = Arc::new(StemSet::from_f32([&stems[0], &stems[1], &stems[2]], SR, "h6-cue"));
    h.send(Msg::Stems { deck: 0, gen: 1, set }).unwrap();
    for cmd in [
        Command::Keylock { deck: 0, on: true },
        Command::Volume { deck: 0, value: 0.0 },
        Command::Pfl { deck: 0, on: true },
        Command::CueMix { value: 0.0 },
        Command::FxSelect { unit: 0, kind: FxKind::Echo },
        Command::FxChannel { unit: 0, channel: 0 },
        Command::FxPart { unit: 0, part: PART_VOCALS },
        Command::FxOn { unit: 0, on: true },
        Command::Play { deck: 0 },
    ] {
        h.command(cmd).unwrap();
    }
    render(&mut c, secs(0.5));
    let cue = left(&render(&mut c, secs(1.0)));
    assert!(db(goertzel(&cue, 440.0)) > -40.0, "PFL cue missing vocals stem");
    assert!(db(goertzel(&cue, 55.0)) > -30.0, "PFL cue missing bass stem");
}

#[test]
fn h6_stem_beat_fx_under_keylock_never_stretches_wet_tails() {
    // One 440 Hz vocal burst at 0.5 s + continuous 55 Hz bass. Play under keylock at +8% tempo.
    // After the burst enters the Echo, pull the fader down and shift KeyShift by +7 semitones:
    // because the Echo runs POST-stretcher, the ringing wet repeats stay at 440 Hz (never shifted to ~659 Hz)
    // and land on the output-tempo beat grid.
    let n = secs(8.0);
    let mut v = vec![0f32; 2 * n];
    let d = vec![0f32; 2 * n];
    let mut b = vec![0f32; 2 * n];
    let burst_at = secs(0.5);
    let burst_len = secs(0.08);
    for i in 0..n {
        let t = i as f64 / SR as f64;
        let bs = 0.1 * (2.0 * std::f64::consts::PI * 55.0 * t).sin() as f32;
        b[2 * i] = bs;
        b[2 * i + 1] = bs;
        if i >= burst_at && i < burst_at + burst_len {
            let k = (i - burst_at) as f32 / burst_len as f32;
            let w = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * k).cos();
            let vs = 0.5 * w * (2.0 * std::f64::consts::PI * 440.0 * t).sin() as f32;
            v[2 * i] = vs;
            v[2 * i + 1] = vs;
        }
    }
    let mix: Vec<f32> = (0..2 * n).map(|i| v[i] + d[i] + b[i]).collect();

    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, mix, Some(BPM));
    render(&mut c, 256);
    let set = Arc::new(StemSet::from_f32([&v, &d, &b], SR, "h6-kl"));
    h.send(Msg::Stems { deck: 0, gen: 1, set }).unwrap();
    for cmd in [
        Command::Keylock { deck: 0, on: true },
        Command::PitchRange { deck: 0, percent: 10.0 },
        Command::Pitch { deck: 0, value: 0.8 }, // +8% tempo
        Command::FxSelect { unit: 0, kind: FxKind::Echo },
        Command::FxBeats { unit: 0, beats: 1.0 },
        Command::FxDepth { unit: 0, value: 0.85 },
        Command::FxChannel { unit: 0, channel: 0 },
        Command::FxPart { unit: 0, part: PART_VOCALS },
        Command::FxOn { unit: 0, on: true },
        Command::Play { deck: 0 },
    ] {
        h.command(cmd).unwrap();
    }
    // Wait until the burst has played and entered the Echo (0.5 s / 1.08 ≈ 0.463 s).
    render(&mut c, secs(0.75));
    // Now pull fader to 0 and shift deck key by +7 semitones (440 Hz → 659.25 Hz if stretched!).
    h.command(Command::Volume { deck: 0, value: 0.0 }).unwrap();
    h.command(Command::KeyShift { deck: 0, semitones: 7.0 }).unwrap();
    let tail = left(&render(&mut c, secs(2.0)));
    let at_440 = db(goertzel(&tail, 440.0));
    let at_659 = db(goertzel(&tail, 659.255));
    println!("[H6-keylock] ringing vocal echo after +7 st KeyShift: 440 Hz = {at_440:.1} dB, 659 Hz = {at_659:.1} dB");
    assert!(at_440 > -45.0, "expected 440 Hz vocal echo tail, got {at_440:.1} dB");
    assert!(at_440 > at_659 + 15.0, "wet echo tail was pitch-shifted by stretcher! 440={at_440:.1} vs 659={at_659:.1}");
}

// ------------------------------------------------------------------ [M4] Extended Filter LP/HP Sweep Ranges

#[test]
fn m4_filter_extended_lp_hp_ranges_clear_extremes_and_preserve_taste() {
    assert!((20.0..=25.0).contains(&low_pass_hz(1.0)), "LP min Hz: {}", low_pass_hz(1.0));
    assert!((14000.0..=16000.0).contains(&high_pass_hz(1.0)), "HP max Hz: {}", high_pass_hz(1.0));
    let taste = Shape { resonance: 0.9, width: 1.0, drive: 0.5 };
    let level_at = |knob: f64, hz: f64, sr: u32| {
        let mut f = DjFilter::new(sr as f32);
        f.set_shape(taste);
        f.set_knob(knob);
        let n = sr as usize;
        let mut x: Vec<f32> = (0..n)
            .flat_map(|i| {
                let s = 0.4 * (2.0 * std::f64::consts::PI * hz * i as f64 / sr as f64).sin() as f32;
                [s, s]
            })
            .collect();
        x.chunks_mut(128).for_each(|b| f.process(b));
        assert!(x.iter().all(|v| v.is_finite() && v.abs() < 4.0), "blow-up at knob={knob} hz={hz} sr={sr}");
        let out = left(&x[n..]); // second half, settled
        20.0 * (rms(&out) / (0.4 * std::f32::consts::FRAC_1_SQRT_2)).max(1e-9).log10() as f64
    };
    // Full CCW LP clears 45 Hz sub-bass on club subs (no +3 dB boost!).
    let sub45 = level_at(0.0, 45.0, 48_000);
    // Full CW HP washes out 8 kHz hi-hats and 4 kHz upper mids cleanly.
    let hat8k = level_at(1.0, 8000.0, 48_000);
    let mid4k = level_at(1.0, 4000.0, 48_000);
    println!("[M4] taste filter extremes: LP(0.0) @ 45 Hz = {sub45:.1} dB; HP(1.0) @ 8 kHz = {hat8k:.1} dB, @ 4 kHz = {mid4k:.1} dB");
    assert!(sub45 < -45.0, "45 Hz sub-bass not cleared at full CCW LP: {sub45:.1} dB");
    assert!(hat8k < -20.0, "8 kHz hi-hat not washed out at full CW HP: {hat8k:.1} dB");
    assert!(mid4k < -30.0, "4 kHz not cleared at full CW HP: {mid4k:.1} dB");
    // Sweep across 44.1 / 48 / 96 kHz at high resonance: finite, bounded, no blow-up.
    for sr in [44_100u32, 48_000, 96_000] {
        let mut f = DjFilter::new(sr as f32);
        f.set_shape(taste);
        let n = sr as usize;
        let mut x: Vec<f32> = (0..n)
            .flat_map(|i| {
                let s = 0.5 * (2.0 * std::f64::consts::PI * 110.0 * i as f64 / sr as f64).sin() as f32;
                [s, s]
            })
            .collect();
        for (k, b) in x.chunks_mut(128).enumerate() {
            f.set_knob(k as f64 / (n / 64) as f64);
            f.process(b);
        }
        assert!(x.iter().all(|v| v.is_finite() && v.abs() < 4.0), "sweep blew up at {sr} Hz");
    }
}

// ------------------------------------------------------------------ [M5] Prevent Dual In-Series Double-Filtering

#[test]
fn m5_color_filter_never_double_filters_deck_filter() {
    let measure_db = |cmds: &[Command]| {
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        load(&mut h, 0, sine(2500.0, 3.0, 0.4), None);
        render(&mut c, 256);
        for cmd in cmds {
            h.command(*cmd).unwrap();
        }
        h.command(Command::Play { deck: 0 }).unwrap();
        render(&mut c, secs(0.4));
        let y = left(&render(&mut c, secs(0.6)));
        (20.0 * rms(&y).max(1e-9).log10() as f64, snap(&mut h))
    };
    let (single_deck, _) = measure_db(&[Command::Filter { deck: 0, value: 0.25 }]);
    let (single_col, _) = measure_db(&[
        Command::ColourSelect { kind: ColourKind::Filter },
        Command::Colour { deck: 0, value: 0.25 },
    ]);
    assert!((single_deck - single_col).abs() < 0.3, "deck vs color filter mismatch: {single_deck:.2} vs {single_col:.2}");

    // 1) Deck filter moved off-center, then Color Filter knob turned → deck.filter auto-centers, single filter only!
    let (both_cfx_last, s1) = measure_db(&[
        Command::Filter { deck: 0, value: 0.25 },
        Command::ColourSelect { kind: ColourKind::Filter },
        Command::Colour { deck: 0, value: 0.25 },
    ]);
    assert_eq!(s1.decks[0].filter, 0.5, "deck.filter should auto-center when Color Filter moves");
    assert!((both_cfx_last - single_col).abs() < 0.5, "double-filtered! single={single_col:.2} dB vs both={both_cfx_last:.2} dB");

    // 2) Color Filter moved first, then Deck Filter turned → colour[0] auto-centers, single filter only!
    let (both_deck_last, s2) = measure_db(&[
        Command::ColourSelect { kind: ColourKind::Filter },
        Command::Colour { deck: 0, value: 0.25 },
        Command::Filter { deck: 0, value: 0.25 },
    ]);
    assert_eq!(s2.colour.value[0], 0.5, "colour[0] should auto-center when deck.filter moves in Filter mode");
    assert!((both_deck_last - single_deck).abs() < 0.5, "double-filtered! single={single_deck:.2} dB vs both={both_deck_last:.2} dB");

    // 3) Switching from Space (where both knobs were off-center) into Color Filter → auto-centers deck.filter!
    let (switched, s3) = measure_db(&[
        Command::ColourSelect { kind: ColourKind::Space },
        Command::Filter { deck: 0, value: 0.25 },
        Command::Colour { deck: 0, value: 0.25 },
        Command::ColourSelect { kind: ColourKind::Filter },
    ]);
    assert_eq!(s3.decks[0].filter, 0.5, "deck.filter should auto-center when switching into Color Filter");
    assert!((switched - single_col).abs() < 0.5, "double-filtered after switch! single={single_col:.2} vs {switched:.2}");
}

// ------------------------------------------------------------------ [M6] CF.A / CF.B / SAMPLER, 1/32, Natural Echo Spillover

#[test]
fn m6_beat_fx_cfa_cfb_and_sampler_targets() {
    // CF.A processes decks assigned to A (0 and 2), leaving B (1) untouched; CF.B processes B only.
    let run_cf = |target: u8| {
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        load(&mut h, 0, sine(440.0, 4.0, 0.2), Some(BPM));
        load(&mut h, 1, sine(1000.0, 4.0, 0.2), Some(BPM));
        load(&mut h, 2, sine(660.0, 4.0, 0.2), Some(BPM));
        render(&mut c, 256);
        for cmd in [
            Command::CrossfaderAssign { deck: 0, side: XfSide::A },
            Command::CrossfaderAssign { deck: 2, side: XfSide::A },
            Command::CrossfaderAssign { deck: 1, side: XfSide::B },
            Command::Crossfader { value: 0.5 },
            Command::Volume { deck: 0, value: 1.0 },
            Command::Volume { deck: 1, value: 1.0 },
            Command::Volume { deck: 2, value: 1.0 },
            Command::Play { deck: 0 },
            Command::Play { deck: 1 },
            Command::Play { deck: 2 },
        ] {
            h.command(cmd).unwrap();
        }
        if target != 0 {
            for cmd in [
                Command::FxSelect { unit: 0, kind: FxKind::Pitch },
                Command::FxDepth { unit: 0, value: 1.0 }, // +12 st: shifts target tones up an octave!
                Command::FxChannel { unit: 0, channel: target },
                Command::FxOn { unit: 0, on: true },
            ] {
                h.command(cmd).unwrap();
            }
        }
        render(&mut c, secs(0.3));
        left(&render(&mut c, secs(1.0)))
    };
    let dry = run_cf(0);
    let cfa = run_cf(CF_A);
    let cfb = run_cf(CF_B);
    let diff_a: Vec<f32> = cfa.iter().zip(&dry).map(|(a, b)| a - b).collect();
    let diff_b: Vec<f32> = cfb.iter().zip(&dry).map(|(a, b)| a - b).collect();
    // CF.A shifted 440 Hz and 660 Hz, spared 1000 Hz.
    assert!(goertzel(&diff_a, 440.0) > 0.05 && goertzel(&diff_a, 660.0) > 0.05, "CF.A did not process both side-A decks");
    assert!(goertzel(&diff_a, 1000.0) < 1e-4, "CF.A leaked onto side-B deck: {}", goertzel(&diff_a, 1000.0));
    // CF.B shifted 1000 Hz, spared 440 Hz and 660 Hz.
    assert!(goertzel(&diff_b, 1000.0) > 0.05, "CF.B did not process side-B deck");
    assert!(goertzel(&diff_b, 440.0) < 1e-4 && goertzel(&diff_b, 660.0) < 1e-4, "CF.B leaked onto side-A decks");

    // SAMPLER Beat FX target: processes sampler bus, leaves decks untouched, rings out after one-shot ends!
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    let hit = sine(880.0, 0.12, 0.5);
    let audio = Arc::new(SampleAudio::new(hit, SR, None, None));
    h.send(Msg::Sample { slot: 0, audio: Some(audio), mode: SampleMode::OneShot, level: 1.0 }).unwrap();
    for cmd in [
        Command::SamplerVolume { value: 1.0 },
        Command::FxSelect { unit: 0, kind: FxKind::Echo },
        Command::FxBeats { unit: 0, beats: 0.5 }, // 0.25 s at 120 BPM
        Command::FxDepth { unit: 0, value: 0.85 },
        Command::FxChannel { unit: 0, channel: SAMPLER },
        Command::FxOn { unit: 0, on: true },
        Command::SamplerPad { slot: 0, down: true, deck: 255 },
    ] {
        h.command(cmd).unwrap();
    }
    let out = left(&render(&mut c, secs(1.2)));
    // One-shot ends at 0.12 s; Echo repeats must ring well past 0.4 s!
    let tail_energy = db(goertzel(&out[secs(0.35)..secs(1.0)], 880.0));
    println!("[M6-sampler] one-shot sampler Echo tail 0.35..1.0 s: {tail_energy:.1} dB");
    assert!(tail_energy > -35.0, "SAMPLER Beat FX did not process/ring out ({tail_energy:.1} dB)");

    // Rekordbox CSV mapping for LEFT (CF.A), RIGHT (CF.B), SAMPLER, MASTER.
    let csv = "@file,1,TEST-CH,,,,,,,,,,,,\n\
#name,function,type,input,deck1,deck2,deck3,deck4,output,deck1,deck2,deck3,deck4,option,comment\n\
FX1Assign.LEFT,,Button,9417,,,,,,,,,,,cf a\n\
FX1Assign.RIGHT,,Button,9418,,,,,,,,,,,cf b\n\
FX1Assign.SAMPLER,,Button,9416,,,,,,,,,,,sampler\n\
FX1Assign.MASTER,,Button,9414,,,,,,,,,,,master\n";
    let m = import_csv(csv, "TEST-CH.midi.csv").map;
    let ch_for = |midi: &str| m.inputs.iter().find(|b| b.midi == midi).unwrap().params["channel"].as_u64().unwrap() as u8;
    assert_eq!(ch_for("94 17"), CF_A);
    assert_eq!(ch_for("94 18"), CF_B);
    assert_eq!(ch_for("94 16"), SAMPLER);
    assert_eq!(ch_for("94 14"), MASTER);
}

#[test]
fn m6_beat_list_has_1_32_and_echo_fx_off_decays_naturally() {
    assert_eq!(BEATS[0], 1.0 / 32.0);
    for kind in [FxKind::Roll, FxKind::Trans, FxKind::Echo, FxKind::Delay, FxKind::Filter] {
        let mut u = FxUnit::new(0, SR);
        u.set_kind(kind);
        u.set_beats(1.0 / 16.0);
        u.beat_step(-1);
        assert_eq!(u.beats(), 1.0 / 32.0, "{kind:?} should step down to 1/32");
    }

    // Natural Echo FX-OFF spillover at high depth (0.95): should NOT be artificially forced -40 dB down in 8 beats!
    let mut u = FxUnit::new(0, SR);
    u.set_kind(FxKind::Echo);
    u.set_beats(0.5); // 0.234 s per repeat at 128 BPM
    u.set_depth(0.95); // feedback = 0.25 + 0.67 * 0.95 = 0.8865 (~ -1.05 dB / repeat)
    u.set_on(true);
    let bpf = BPM / 60.0 / SR as f64;
    let beat_f = (60.0 / BPM * SR as f64) as usize;
    let mut i = 0usize;
    let mut step = |u: &mut FxUnit, buf: &mut [f32]| {
        let n = buf.len() / 2;
        u.process(buf, n, Clock { beat: i as f64 * bpf, bpf, bpm: BPM, locked: true });
        i += n;
    };
    // Warm up smoothers.
    for _ in 0..40 {
        step(&mut u, &mut vec![0.0; 512]);
    }
    // Feed one short 700 Hz burst (0.1 s), then turn Echo OFF.
    let burst_n = secs(0.1);
    let mut burst = sine(700.0, 0.1, 0.5);
    for ch in burst.chunks_mut(512) {
        step(&mut u, ch);
    }
    u.set_on(false);
    // Measure first repeat (~0.5 beat later) vs 10 beats later (20 repeats later).
    // With the old 8-beat forced -40 dB clamp, 10 beats later would be < -50 dB below first repeat.
    // With natural feedback (~0.8865^19 ≈ -20 dB), 10 beats later is still clearly ringing (> -30 dB below first repeat)!
    let mut tail = vec![0.0f32; 2 * (12 * beat_f)];
    for ch in tail.chunks_mut(512) {
        step(&mut u, ch);
    }
    let l = left(&tail);
    let early = rms(&l[..beat_f]);
    let at_10_beats = rms(&l[9 * beat_f..11 * beat_f]);
    let drop_db = 20.0 * (at_10_beats / early.max(1e-9)).max(1e-9).log10() as f64;
    println!("[M6-echo] FX OFF natural spillover at depth=0.95: early={early:.4}, 10 beats={at_10_beats:.4}, drop={drop_db:.1} dB");
    assert!(drop_db > -32.0, "Echo FX OFF still artificially truncated! drop={drop_db:.1} dB at 10 beats");
    assert!(drop_db < -5.0, "Echo tail not decaying naturally! drop={drop_db:.1} dB");
    let _ = burst_n;
}

// ------------------------------------------------------------------ [L3] Noise Color FX on Empty Decks C/D

#[test]
fn l3_noise_color_fx_works_on_empty_decks_c_and_d() {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    h.command(Command::ColourSelect { kind: ColourKind::Noise }).unwrap();
    for deck in [2u8, 3u8] {
        h.command(Command::Volume { deck, value: 1.0 }).unwrap();
        h.command(Command::Colour { deck, value: if deck == 2 { 0.85 } else { 0.15 } }).unwrap();
        let out = render(&mut c, secs(0.3));
        let lvl = rms(&left(&out));
        println!("[L3] empty deck {} Noise Color FX rms={lvl:.4}", deck + 1);
        assert!(lvl > 0.01, "empty deck {} produced silence under Noise Color FX ({lvl})", deck + 1);
        assert!(!c.nothing_to_play(), "nothing_to_play should be false while Noise Color FX sounds on empty deck {}", deck + 1);
        // Back to center: returns to silence.
        h.command(Command::Colour { deck, value: 0.5 }).unwrap();
        render(&mut c, secs(0.2));
        let quiet = render(&mut c, secs(0.1));
        assert!(rms(&left(&quiet)) < 1e-5, "deck {} Noise did not silence at center", deck + 1);
    }
    // Wait for meter decay so nothing_to_play settles back to true.
    render(&mut c, secs(5.0));
    assert!(c.nothing_to_play(), "nothing_to_play should return to true once Noise is centered");
}

// ------------------------------------------------------------------ [L5] Build macro in external-mixer (bypass_fx) mode

#[test]
fn l5_build_knobs_blocked_in_bypass_fx_while_pad_hold_works() {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 8.0, 0.3), Some(BPM));
    render(&mut c, 256);
    h.command(Command::Play { deck: 0 }).unwrap();
    // Enabling BuildKnobs before bypass_fx turns it on; enabling bypass_fx then turns BuildKnobs off!
    h.command(Command::BuildKnobs { on: true }).unwrap();
    render(&mut c, 256);
    assert!(snap(&mut h).build.knobs);

    c.set_bypass_fx(true);
    render(&mut c, 256);
    assert!(!snap(&mut h).build.knobs, "set_bypass_fx(true) must disable BuildKnobs");

    // Trying to re-enable BuildKnobs while in bypass_fx mode is refused.
    h.command(Command::BuildKnobs { on: true }).unwrap();
    render(&mut c, 256);
    assert!(!snap(&mut h).build.knobs, "BuildKnobs must stay off in bypass_fx mode");

    // Pad-triggered BuildHold (e.g. XDJ-AZ SHIFT + PAD FX 1-4) still works cleanly in bypass_fx mode.
    h.command(Command::BuildHold { deck: 0, beats: 8.0 }).unwrap();
    render(&mut c, secs(0.5));
    assert!(snap(&mut h).build.active[0], "BuildHold should still work in bypass_fx mode");
    h.command(Command::BuildRelease { deck: 0 }).unwrap();
    render(&mut c, secs(5.0));
    assert!(!snap(&mut h).build.active[0], "BuildRelease should end the build cleanly");
}
