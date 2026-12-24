//! [sampler] Pads play sounds: at once, without clicks, in time, and never over the master's ceiling.
mod common;
use std::sync::Arc;

use common::*;
use perform_engine::core::{Core, CoreHandle, Msg};
use perform_engine::sampler::{cut_loop, guess_beats, keep, SampleAudio, SampleMode};
use perform_engine::Command;

fn put(h: &mut CoreHandle, slot: u8, samples: Vec<f32>, mode: SampleMode, beats: Option<f64>) -> Arc<SampleAudio> {
    let a = Arc::new(SampleAudio::new(samples, SR, None, beats));
    keep(&a);
    h.send(Msg::Sample { slot, audio: Some(a.clone()), mode, level: 1.0 }).unwrap();
    a
}
fn pad(h: &mut CoreHandle, slot: u8, down: bool) {
    h.command(Command::SamplerPad { slot, down, deck: 255 }).unwrap();
}
fn ready() -> (Core, CoreHandle) {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    render(&mut c, secs(0.3));
    (c, h)
}
/// Where |x| first passes `t`.
fn first(v: &[f32], t: f32) -> Option<usize> {
    left(v).iter().position(|x| x.abs() > t)
}
/// A loop with a click on each of its beats.
fn beats_loop(bpm: f64, beats: f64) -> Vec<f32> {
    clicks(bpm, 0.0, beats * 60.0 / bpm)
}

#[test]
fn one_shot_is_the_file_from_the_first_frame() {
    let (mut c, mut h) = ready();
    let src = sine(440.0, 0.5, 0.5);
    put(&mut h, 3, src.clone(), SampleMode::OneShot, None);
    render(&mut c, 256);
    pad(&mut h, 3, true);
    let out = render(&mut c, secs(1.0));
    for i in 200..src.len() - 2 {
        assert!((out[i] - src[i]).abs() < 1e-6, "frame {}: {} is not {}", i / 2, out[i], src[i]);
    }
    assert!(out[src.len()..].iter().all(|x| *x == 0.0), "silent after its end");
    assert_eq!(snap(&mut h).sampler.playing, 0);
    pad(&mut h, 4, true); // an empty slot
    assert!(render(&mut c, 512).iter().all(|x| *x == 0.0));
}

#[test]
fn starts_on_the_sample_inside_a_buffer() {
    let (mut c, mut h) = ready();
    put(&mut h, 0, vec![0.5; 9600], SampleMode::OneShot, None);
    render(&mut c, 256);
    c.set_host_time(100.0);
    // 100 frames before this 512-frame buffer began: 412 frames into it (one buffer of latency, always).
    h.command_at(Command::SamplerPad { slot: 0, down: true, deck: 0 }, 100.0 - 100.0 / SR as f64).unwrap();
    let mut out = vec![0f32; 1024];
    c.render(&mut out);
    assert_eq!(first(&out, 0.0), Some(412));
}

#[test]
fn stutter_and_stop_make_no_click() {
    let (mut c, mut h) = ready();
    put(&mut h, 0, sine(220.0, 3.0, 0.5), SampleMode::OneShot, None);
    let mut out = Vec::new();
    for k in 0..12 {
        pad(&mut h, 0, true);
        out.extend(render(&mut c, 256 * (3 + k % 4)));
    }
    h.command(Command::SamplerStop { slot: 0 }).unwrap();
    out.extend(render(&mut c, secs(0.05)));
    let d = max_delta(&left(&out));
    let own = max_delta(&left(&sine(220.0, 0.1, 0.5)));
    assert!(d < own + 0.03, "largest step {d}, the tone's own {own}");
    assert!(out[out.len() - 512..].iter().all(|x| *x == 0.0), "stopped");
}

#[test]
fn hold_plays_while_held() {
    let (mut c, mut h) = ready();
    put(&mut h, 0, sine(220.0, 3.0, 0.5), SampleMode::Hold, None);
    pad(&mut h, 0, true);
    assert!(rms(&render(&mut c, secs(0.5))) > 0.3);
    pad(&mut h, 0, false);
    render(&mut c, 512);
    assert!(render(&mut c, 512).iter().all(|x| *x == 0.0));
}

/// Slots sound together: the sum of each alone.
#[test]
fn sixteen_at_once() {
    let (mut c, mut h) = ready();
    for s in 0..16u8 {
        put(&mut h, s, sine(100.0 + 50.0 * s as f64, 1.0, 0.03), SampleMode::OneShot, None);
        pad(&mut h, s, true);
    }
    let out = render(&mut c, secs(0.5));
    assert_eq!(snap(&mut h).sampler.playing.count_ones(), 16);
    let at = 5000;
    let want: f32 = (0..16).map(|s| sine(100.0 + 50.0 * s as f64, 0.2, 0.03)[2 * at]).sum();
    assert!((out[2 * at] - want).abs() < 1e-4);
}

fn deck_at(h: &mut CoreHandle, bpm: f64, quantize: bool) {
    load(h, 0, clicks(bpm, 0.0, 60.0), Some(bpm));
    h.command(Command::Quantize { deck: 0, on: quantize }).unwrap();
}
/// Loudness onsets, seconds (at least 0.1 s apart).
fn onsets(v: &[f32]) -> Vec<f64> {
    let (mut o, mut last) = (Vec::new(), -10000i64);
    for (i, x) in left(v).iter().enumerate() {
        if x.abs() > 0.2 && i as i64 - last > 4800 {
            o.push(i as f64 / SR as f64);
            last = i as i64;
        }
    }
    o
}

/// The deck (120 BPM) is muted: what is heard is a loop made at 100 BPM. Every one of its beats lies on the deck's.
#[test]
fn a_loop_follows_the_master_and_starts_on_the_beat() {
    let (mut c, mut h) = ready();
    deck_at(&mut h, 120.0, true);
    h.command(Command::Volume { deck: 0, value: 0.0 }).unwrap();
    put(&mut h, 0, beats_loop(100.0, 4.0), SampleMode::Loop, Some(4.0));
    render(&mut c, 256);
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut c, secs(1.0) + 9000); // somewhere in a beat
    pad(&mut h, 0, true);
    render(&mut c, 256);
    assert_eq!(snap(&mut h).sampler.waiting, 1, "waits for the beat");
    let from = c.frames_rendered();
    let out = render(&mut c, secs(20.0));
    let s = snap(&mut h);
    let beat0 = s.decks[0].beat_offset;
    let started = s.decks[0].position - secs(20.0) as f64 / SR as f64;
    assert!(from > 0);
    let on = onsets(&out);
    assert!(on.len() >= 38, "{} beats in 20 s", on.len());
    let mut worst = 0f64;
    for t in &on {
        let b = (started + t - beat0) / 0.5;
        worst = worst.max((b - b.round()).abs() * 500.0);
    }
    assert!(worst < 2.5, "a beat of the loop is {worst:.2} ms off the deck's");
    // The next press stops it.
    pad(&mut h, 0, true);
    render(&mut c, 512);
    assert!(render(&mut c, secs(1.0)).iter().all(|x| x.abs() < 1e-6));
}

/// The master's tempo moves and it jumps: the loop is with it again within a second, without a click.
#[test]
fn a_loop_stays_with_a_moving_master() {
    let (mut c, mut h) = ready();
    deck_at(&mut h, 120.0, true);
    h.command(Command::Volume { deck: 0, value: 0.0 }).unwrap();
    put(&mut h, 0, beats_loop(120.0, 4.0), SampleMode::Loop, Some(4.0));
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut c, secs(1.2));
    pad(&mut h, 0, true);
    render(&mut c, secs(2.0));
    h.command(Command::Pitch { deck: 0, value: 0.5 }).unwrap(); // +4 %
    render(&mut c, secs(2.0));
    h.command(Command::Seek { deck: 0, seconds: 20.23 }).unwrap();
    render(&mut c, secs(1.0));
    let out = render(&mut c, secs(5.0));
    let s = snap(&mut h).decks[0];
    let start = s.position - 5.0 * s.rate;
    let on = onsets(&out);
    assert!(on.len() >= 9);
    for t in on {
        let b = (start + t * s.rate - s.beat_offset) / 0.5;
        assert!((b - b.round()).abs() * 500.0 < 3.0, "beat at {t:.3} s is {:.2} ms off", (b - b.round()).abs() * 500.0);
    }
}

#[test]
fn quantize_off_starts_a_loop_at_once() {
    let (mut c, mut h) = ready();
    deck_at(&mut h, 120.0, false);
    h.command(Command::Volume { deck: 0, value: 0.0 }).unwrap();
    put(&mut h, 0, beats_loop(120.0, 4.0), SampleMode::Loop, Some(4.0));
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut c, secs(1.3));
    pad(&mut h, 0, true);
    let out = render(&mut c, 2048);
    assert!(first(&out, 0.2).unwrap() < 64);
    // No track at all: its own tempo, over and over.
    let (mut c, mut h) = ready();
    put(&mut h, 0, beats_loop(120.0, 2.0), SampleMode::Loop, Some(2.0));
    pad(&mut h, 0, true);
    let on = onsets(&render(&mut c, secs(4.9)));
    assert_eq!(on.len(), 10);
    assert!(on.iter().enumerate().all(|(i, t)| (t - 0.5 * i as f64).abs() < 0.001), "{on:?}");
}

/// A 70 BPM master takes a 140 BPM loop at its own speed, not at half.
#[test]
fn half_tempo_masters_keep_the_loop_natural() {
    let (mut c, mut h) = ready();
    deck_at(&mut h, 70.0, true);
    h.command(Command::Volume { deck: 0, value: 0.0 }).unwrap();
    put(&mut h, 0, beats_loop(140.0, 4.0), SampleMode::Loop, Some(4.0));
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut c, secs(1.1));
    pad(&mut h, 0, true);
    render(&mut c, secs(2.0));
    let n = onsets(&render(&mut c, secs(6.0))).len();
    assert!((13..=15).contains(&n), "{n} beats in 6 s (140 BPM: 14)");
}

/// Sixteen full-scale sounds over a loud deck: the limiter holds the master at its ceiling.
#[test]
fn never_over_the_ceiling() {
    let (mut c, mut h) = ready();
    c.set_output_limiter(true);
    load(&mut h, 0, sine(60.0, 5.0, 0.95), Some(120.0));
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut c, secs(0.5));
    for s in 0..16u8 {
        put(&mut h, s, sine(200.0 + 13.0 * s as f64, 1.0, 1.0), SampleMode::OneShot, None);
        pad(&mut h, s, true);
    }
    let n = secs(1.0);
    let (mut ph, mut ms) = (vec![0f32; 2 * n], vec![0f32; 2 * n]);
    c.render_split(&mut ph, &mut ms);
    let peak = ms.iter().chain(&ph).fold(0f32, |a, x| a.max(x.abs()));
    assert!(peak < 0.9, "peak {peak}");
    assert!(rms(&ms) > 0.3);
}

/// The sampler's cue: in the headphones before its level, so a sound can be checked with the level down.
#[test]
fn cue_and_level() {
    let (mut c, mut h) = ready();
    put(&mut h, 0, sine(220.0, 5.0, 0.5), SampleMode::OneShot, None);
    h.command(Command::SamplerVolume { value: 0.0 }).unwrap();
    h.command(Command::CueMix { value: 0.0 }).unwrap();
    render(&mut c, secs(0.2));
    pad(&mut h, 0, true);
    assert!(render(&mut c, secs(0.5)).iter().all(|x| x.abs() < 1e-6), "cue off, level down: silent");
    h.command(Command::SamplerCue { on: true }).unwrap();
    render(&mut c, secs(0.2));
    let (mut ph, mut ms) = (vec![0f32; 9600], vec![0f32; 9600]);
    c.render_split(&mut ph, &mut ms);
    assert!(rms(&ph) > 0.3 && rms(&ms) < 1e-6);
}

/// With an external mixer (XDJ-AZ) a sound plays on the channel whose pad was pressed, also on an empty deck.
#[test]
fn external_mixer_plays_on_the_pads_channel() {
    let (mut c, mut h) = ready();
    c.set_bypass_fx(true);
    put(&mut h, 0, sine(220.0, 0.5, 0.5), SampleMode::OneShot, None);
    h.command(Command::SamplerPad { slot: 0, down: true, deck: 2 }).unwrap();
    let mut run = |n: usize| {
        let mut out = vec![0f32; 2 * n];
        let mut st = vec![vec![0f32; 2 * n]; 4];
        for k in 0..n / 256 {
            let mut s: Vec<&mut [f32]> = st.iter_mut().map(|v| &mut v[512 * k..512 * (k + 1)]).collect();
            c.render_with_stems(&mut out[512 * k..512 * (k + 1)], Some(&mut s));
        }
        st
    };
    let st = run(20480);
    assert!(rms(&st[2]) > 0.3);
    assert!([0, 1, 3].iter().all(|&d| rms(&st[d]) == 0.0));
    assert!((max_delta(&left(&st[2])) - max_delta(&left(&sine(220.0, 0.1, 0.5)))).abs() < 0.02);
    run(4096);
    assert_eq!(rms(&run(4096)[2]), 0.0, "and it is silent again");
}

/// Nothing in it: the mix is what it was, bit for bit.
#[test]
fn an_unused_sampler_changes_nothing() {
    let run = |fill: bool| {
        let (mut c, mut h) = ready();
        load(&mut h, 0, sine(333.0, 3.0, 0.7), Some(120.0));
        if fill {
            put(&mut h, 0, sine(100.0, 1.0, 1.0), SampleMode::Loop, None);
            h.command(Command::SamplerVolume { value: 0.4 }).unwrap();
        }
        h.command(Command::Play { deck: 0 }).unwrap();
        render(&mut c, secs(1.0))
    };
    assert!(run(false) == run(true));
}

#[test]
fn odd_requests_are_harmless() {
    let (mut c, mut h) = ready();
    for bad in [Command::SamplerPad { slot: 64, down: true, deck: 0 }, Command::SamplerBank { bank: 4 }, Command::SamplerVolume { value: f64::NAN }] {
        assert!(h.command(bad).is_err());
    }
    // Tiny and empty sounds as loops, a storm of presses, a slot emptied while it plays.
    put(&mut h, 0, vec![0.9; 6], SampleMode::Loop, None);
    put(&mut h, 1, Vec::new(), SampleMode::Loop, None);
    put(&mut h, 2, sine(500.0, 2.0, 0.5), SampleMode::Loop, Some(1000.0));
    deck_at(&mut h, 120.0, true);
    h.command(Command::Play { deck: 0 }).unwrap();
    for k in 0..400u32 {
        pad(&mut h, (k % 3) as u8, k % 5 != 0);
        assert!(render(&mut c, 1 + (k as usize * 37) % 700).iter().all(|x| x.is_finite() && x.abs() <= 1.0));
    }
    h.send(Msg::Sample { slot: 2, audio: None, mode: SampleMode::OneShot, level: 1.0 }).unwrap();
    h.command(Command::SamplerStop { slot: 255 }).unwrap();
    render(&mut c, 1024);
    assert_eq!(snap(&mut h).sampler.playing, 0);
}

/// A captured loop: its first beat untouched, and its end runs into its start.
#[test]
fn a_captured_loop_meets_itself() {
    let track = sine(97.3, 4.0, 0.5); // no whole number of waves in a beat
    let (a, b) = (secs(1.0) + 123, secs(3.0) + 123);
    let v = cut_loop(&track, SR, a, b, 1.0);
    assert_eq!(v.len(), 2 * (b - a));
    assert!(v[..2000] == track[2 * a..2 * a + 2000]);
    let own = max_delta(&left(&track));
    let n = v.len() / 2;
    assert!((v[2 * (n - 1)] - v[0]).abs() < own * 1.5, "the seam");
    assert!(max_delta(&left(&v)) < own * 2.0);
    assert_eq!(cut_loop(&track, SR, secs(9.0), secs(10.0), 1.0).len(), 0);
}

#[test]
fn loop_lengths_are_worked_out() {
    assert_eq!(guess_beats(2.0), 4.0); // 120 BPM
    assert_eq!(guess_beats(7.5), 16.0); // 128
    assert_eq!(guess_beats(60.0 / 174.0 * 16.0), 8.0); // 174 is heard as 87: ×2 in the app
    // A piece of a track at a known tempo: whole bars of it.
    let a = SampleAudio::new(sine(100.0, 9.1, 0.1), SR, Some(120.0), None);
    assert_eq!((a.beats, a.loop_frames), (16.0, secs(8.0)));
}

/// Four decks' worth of loops: what a render costs.
#[test]
fn cost() {
    let (mut c, mut h) = ready();
    let t = |c: &mut Core| {
        let t0 = std::time::Instant::now();
        render(c, secs(10.0));
        t0.elapsed().as_secs_f64() / 10.0 * 100.0
    };
    deck_at(&mut h, 121.0, true);
    h.command(Command::Play { deck: 0 }).unwrap();
    let idle = t(&mut c);
    for s in 0..16u8 {
        put(&mut h, s, beats_loop(120.0, 8.0), SampleMode::Loop, Some(8.0));
        pad(&mut h, s, true);
    }
    let loops = t(&mut c);
    for s in 0..16u8 {
        put(&mut h, s, sine(100.0, 20.0, 0.01), SampleMode::OneShot, None);
        pad(&mut h, s, true);
    }
    let shots = t(&mut c);
    println!("% of a core: idle {idle:.3}, 16 loops +{:.3}, 16 one-shots +{:.3}", loops - idle, shots - idle);
    assert!(loops - idle < 40.0);
}

/// An external mixer's channel after its deck was emptied in the middle of a loud track: silent, and a sample on it
/// is the sample alone.
#[test]
fn an_emptied_decks_channel_is_silent() {
    for n in [64usize, 200, 256, 512] {
        let (mut c, mut h) = ready();
        c.set_bypass_fx(true);
        load(&mut h, 2, vec![0.5; 2 * secs(5.0)], None);
        put(&mut h, 0, sine(220.0, 1.0, 0.25), SampleMode::OneShot, None);
        h.command(Command::Play { deck: 2 }).unwrap();
        let mut run = |c: &mut Core, blocks: usize| {
            let (mut out, mut all) = (vec![0f32; 2 * n], Vec::new());
            for _ in 0..blocks {
                let mut st = vec![vec![0f32; 2 * n]; 4];
                let mut s: Vec<&mut [f32]> = st.iter_mut().map(|v| &mut v[..]).collect();
                c.render_with_stems(&mut out, Some(&mut s));
                all.extend_from_slice(&st[2]);
            }
            all
        };
        assert!(rms(&run(&mut c, 48000 / n)) > 0.3);
        h.command(Command::Eject { deck: 2 }).unwrap();
        run(&mut c, 9600 / n);
        assert_eq!(rms(&run(&mut c, 9600 / n)), 0.0, "blocks of {n}");
        h.command(Command::SamplerPad { slot: 0, down: true, deck: 2 }).unwrap();
        let peak = run(&mut c, 4800 / n).iter().fold(0f32, |a, x| a.max(x.abs()));
        assert!(peak < 0.27, "blocks of {n}: {peak}");
    }
}
