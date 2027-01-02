//! Proof-of-correctness tests for Wave 2/3 audio DSP, event-queue ordering, external-mixer
//! soft clipping, backspin physics, Slip+HotCue+Quantize ordering, and 4-deck + XDJ-AZ stress.
mod common;
use common::*;
use std::time::{Duration, Instant};

use perform_engine::command::{Command, HotcueAction, JogMode};
use perform_engine::controller_sim::{MidiPort, Script, VirtualAzPort};
use perform_engine::deck::{JOG_SECONDS_PER_REV, JOG_TICKS_PER_REV};
use perform_engine::{Engine, OutputConfig, Track, TrackInfo};

fn delta_for_vel(target_vel: f64, period_s: f64) -> f64 {
    let sec_per_tick = JOG_SECONDS_PER_REV / JOG_TICKS_PER_REV;
    target_vel * period_s / sec_per_tick
}

#[test]
fn quick_backspin_flick_does_not_abort_on_block_1() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(330.0, 20.0, 0.5), None);
    render(&mut core, 256);
    h.command(Command::Seek { deck: 0, seconds: 10.0 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(0.1));

    let block = 64usize;
    let period = block as f64 / SR as f64;
    let t_base = 1000.0;
    let mut buf = vec![0f32; 2 * block];
    // Brief touch + single fast backward flick + release (tests seeding vel/est_vel/scratch_vel).
    h.command_at(Command::JogTouch { deck: 0, down: true }, t_base).unwrap();
    h.command_at(Command::Jog { deck: 0, delta: delta_for_vel(-4.5, 0.0075), mode: JogMode::Scratch }, t_base + 0.002).unwrap();
    h.command_at(Command::Jog { deck: 0, delta: delta_for_vel(-4.5, 0.0075), mode: JogMode::Scratch }, t_base + 0.009).unwrap();
    h.command_at(Command::JogTouch { deck: 0, down: false }, t_base + 0.012).unwrap();

    let mut entered_backspin = false;
    let mut min_vel = 0.0f64;
    for k in 0..80 {
        core.set_host_time(t_base + k as f64 * period);
        core.render(&mut buf);
        if core.decks[0].in_backspin() {
            entered_backspin = true;
        }
        min_vel = min_vel.min(core.decks[0].vel);
    }
    assert!(entered_backspin, "quick backward flick must enter backspin without aborting on block 1");
    assert!(min_vel < -1.0, "expected negative backspin velocity, got min_vel={min_vel}");
}

#[test]
fn touch_stop_monotonic_no_reverse_clamp() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 20.0, 0.5), None);
    render(&mut core, 256);
    h.command(Command::Seek { deck: 0, seconds: 5.0 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(0.1));

    // Touch down and hold still: playhead must stop monotonically and never drift backward.
    h.command(Command::JogTouch { deck: 0, down: true }).unwrap();
    let mut buf = vec![0f32; 2 * 64];
    let mut prev_pos = core.decks[0].pos;
    let mut first = true;
    for _ in 0..60 {
        core.render(&mut buf);
        if !first {
            assert!(
                core.decks[0].pos + 1e-6 >= prev_pos,
                "touch stop reversed playhead: {} < {}",
                core.decks[0].pos,
                prev_pos
            );
        }
        first = false;
        prev_pos = core.decks[0].pos;
    }
    assert!(core.decks[0].vel.abs() < 1e-3, "held platter should settle to 0, got {}", core.decks[0].vel);
}

#[test]
fn external_mixer_soft_clip_continuity_with_loud_deck() {
    let (mut core, mut h) = core();
    core.set_bypass_fx(true);
    unity_mixer(&mut h);
    // 200 Hz sine at 0.7 amplitude with trim ramping 0.0 -> 4.5 dB across blocks so the peak
    // crosses the 0.9 soft-clip knee across block boundaries (max analytic slope ~0.031).
    load(&mut h, 0, sine(200.0, 5.0, 0.7), None);
    render(&mut core, 256);
    h.command(Command::Volume { deck: 0, value: 1.0 }).unwrap();
    h.command(Command::Trim { deck: 0, db: 0.0, knob: false }).unwrap();
    h.command(Command::Limiter { on: true }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();

    let mut out = vec![0f32; 2 * 256];
    let mut stems = [
        vec![0f32; 2 * 256],
        vec![0f32; 2 * 256],
        vec![0f32; 2 * 256],
        vec![0f32; 2 * 256],
    ];
    let mut prev_end = 0.0f32;
    let mut worst_jump = 0.0f32;
    for b in 0..20 {
        let db = b as f64 * (4.5 / 19.0);
        h.command(Command::Trim { deck: 0, db, knob: false }).unwrap();
        let mut refs: [&mut [f32]; 4] = {
            let (s0, rest) = stems.split_at_mut(1);
            let (s1, rest) = rest.split_at_mut(1);
            let (s2, s3) = rest.split_at_mut(1);
            [&mut s0[0][..], &mut s1[0][..], &mut s2[0][..], &mut s3[0][..]]
        };
        core.render_with_stems(&mut out, Some(&mut refs));
        for (i, &x) in stems[0].iter().step_by(2).enumerate() {
            assert!(x.is_finite(), "non-finite sample in external mixer stem");
            assert!(x.abs() <= 1.0001, "external mixer sample exceeded soft-clip bound: {x}");
            if b > 2 && i > 0 {
                let prev = stems[0][(i - 1) * 2];
                worst_jump = worst_jump.max((x - prev).abs());
            } else if b > 2 && i == 0 {
                worst_jump = worst_jump.max((x - prev_end).abs());
            }
        }
        prev_end = stems[0][2 * 255];
    }
    assert!(worst_jump < 0.05, "discontinuous step in external mixer soft-clip: {worst_jump}");
}

#[test]
fn short_manual_loop_crossfade_has_no_hard_splice() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    // Low 220 Hz sine so smooth raised-cosine wrap stays well under 0.12; a hoisted-xl
    // denominator bug produces Nyquist oscillation (~1.4 peak-to-peak) on the very first wrap.
    load(&mut h, 0, sine(220.0, 5.0, 0.7), None);
    render(&mut core, 256);
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(0.05));
    // Manual ~600-sample loop (12.5 ms > 10 ms minimum at 48 kHz) on a fresh deck (xf_total == 0).
    h.command(Command::LoopIn { deck: 0 }).unwrap();
    render(&mut core, 700);
    h.command(Command::LoopOut { deck: 0 }).unwrap();
    let out = left(&render(&mut core, 2400));
    assert!(core.decks[0].loop_.is_some(), "manual loop must actually activate");
    let md = max_delta(&out);
    assert!(md < 0.12, "first loop wrap crossfade clicked (xf_total/xl regression): max_delta={md}");
}

#[test]
fn ev_cap_overflow_preserves_chronological_order() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(220.0, 20.0, 0.4), None);
    render(&mut core, 256);

    // Queue 300 timed commands (> EV_CAP = 256) spanning 20 ms ending with Play on deck 0.
    // Even after coalescing/overflow handling, chronological order must leave deck 0 playing
    // at the latest seek target rather than reverting to an earlier seek.
    let t_base = 500.0;
    for i in 0..299u32 {
        let s = 1.0 + i as f64 * 0.01;
        h.command_at(Command::Seek { deck: 0, seconds: s }, t_base + i as f64 * 0.00001).unwrap();
    }
    let last_seek = 12.5;
    h.command_at(Command::Seek { deck: 0, seconds: last_seek }, t_base + 0.004).unwrap();
    h.command_at(Command::Play { deck: 0 }, t_base + 0.0045).unwrap();

    let mut buf = vec![0f32; 2 * 512];
    core.set_host_time(t_base + 0.005);
    core.render(&mut buf);
    core.render(&mut buf);
    let pos_s = core.decks[0].pos / SR as f64;
    assert!(core.decks[0].is_running(), "final Play must win chronologically after >256 events");
    assert!((pos_s - last_seek).abs() < 0.1, "final Seek {last_seek}s lost under overflow: got {pos_s:.3}s");

    // Also prove EV_CAP overflow never folds a Jog tick across an intervening JogTouch(false)/Seek.
    let (mut c2, mut h2) = common::core();
    unity_mixer(&mut h2);
    load(&mut h2, 0, sine(220.0, 20.0, 0.4), None);
    render(&mut c2, 256);
    h2.command(Command::Play { deck: 0 }).unwrap();
    render(&mut c2, 128);
    let t2 = 600.0;
    for i in 0..250u32 {
        h2.command_at(
            Command::Jog { deck: 0, delta: 0.1, mode: JogMode::PitchBend },
            t2 + i as f64 * 0.00001,
        )
        .unwrap();
    }
    h2.command_at(Command::JogTouch { deck: 0, down: true }, t2 + 0.0030).unwrap();
    h2.command_at(Command::Seek { deck: 0, seconds: 7.0 }, t2 + 0.0031).unwrap();
    h2.command_at(Command::JogTouch { deck: 0, down: false }, t2 + 0.0032).unwrap();
    for i in 0..10u32 {
        h2.command_at(
            Command::Jog { deck: 0, delta: -0.5, mode: JogMode::Scratch },
            t2 + 0.0033 + i as f64 * 0.00001,
        )
        .unwrap();
    }
    let mut b2 = vec![0f32; 2 * 512];
    c2.set_host_time(t2 + 0.005);
    c2.render(&mut b2);
    let p2 = c2.decks[0].pos / SR as f64;
    assert!((p2 - 7.0).abs() < 0.25, "Seek(7.0) must not be reordered past Jog overflow: got {p2:.3}s");
}

#[test]
fn slip_hotcue_quantize_on_preserves_slip_origin() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, clicks(120.0, 0.0, 20.0), Some(120.0));
    render(&mut core, 256);

    h.command(Command::Quantize { deck: 0, on: true }).unwrap();
    h.command(Command::Slip { deck: 0, on: true }).unwrap();
    h.command(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Set, seconds: Some(2.0) }).unwrap();
    h.command(Command::Seek { deck: 0, seconds: 6.0 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(0.2));

    let before_s = core.decks[0].pos / SR as f64;
    h.command(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Trigger, seconds: None }).unwrap();
    render(&mut core, secs(0.2));
    h.command(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Release, seconds: None }).unwrap();
    render(&mut core, secs(0.15));

    let after_s = core.decks[0].pos / SR as f64;
    // Slip should return the playhead past before_s (~+0.35 s elapsed), never back at hot cue 2.0 s.
    assert!(
        after_s > before_s + 0.15 && (after_s - (before_s + 0.35)).abs() < 0.25,
        "Slip+HotCue+Quantize lost slip origin: before={before_s:.3}s after={after_s:.3}s"
    );
}

#[test]
fn backspin_hitting_zero_preramps_without_click() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 10.0, 0.7), None);
    render(&mut core, 256);
    h.command(Command::Seek { deck: 0, seconds: 0.4 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(0.05));

    let block = 64usize;
    let period = block as f64 / SR as f64;
    let t_base = 1000.0;
    let mut buf = vec![0f32; 2 * block];
    let mut out = Vec::new();
    h.command_at(Command::JogTouch { deck: 0, down: true }, t_base).unwrap();
    let mut next_burst = 0.0;
    let mut released = false;
    for k in 0..300 {
        let t = k as f64 * period;
        if t < 0.04 {
            while next_burst <= t {
                h.command_at(Command::Jog { deck: 0, delta: delta_for_vel(-9.0, 0.0075), mode: JogMode::Scratch }, t_base + next_burst).unwrap();
                next_burst += 0.0075;
            }
        } else if !released {
            released = true;
            h.command_at(Command::JogTouch { deck: 0, down: false }, t_base + t).unwrap();
        }
        core.set_host_time(t_base + t);
        core.render(&mut buf);
        out.extend(left(&buf));
    }
    assert!(out.iter().all(|s| s.is_finite()));
    let peak_bound = 2.0 * std::f32::consts::PI * 440.0 * 10.0 / SR as f32 * 0.7 * 1.5;
    let md = max_delta(&out);
    assert!(md <= peak_bound, "click at backspin start boundary: max_delta={md} > {peak_bound}");
}

#[cfg(all(feature = "xdjaz", not(target_os = "android")))]
#[test]
fn four_deck_keylock_hotcues_backspins_loops_xdjaz_stress() {
    let e = Engine::new(OutputConfig::null(SR)).unwrap();
    for d in 0u8..4 {
        let bpm = 124.0 + d as f64 * 2.0;
        e.load_track(d, Track::from_samples(clicks(bpm, 0.0, 30.0), SR, Some(bpm)), &format!("stress{d}")).unwrap();
        e.set_track_info(
            d,
            TrackInfo { title: format!("Stress {}", d + 1), artist: "Test".into(), key: 9 + 12, ..Default::default() },
        )
        .unwrap();
        e.command(Command::Keylock { deck: d, on: true }).unwrap();
        e.command(Command::Volume { deck: d, value: 0.8 }).unwrap();
        e.command(Command::Hotcue { deck: d, index: 0, action: HotcueAction::Set, seconds: Some(4.0) }).unwrap();
        e.command(Command::Hotcue { deck: d, index: 1, action: HotcueAction::Set, seconds: Some(8.0) }).unwrap();
        e.command(Command::Play { deck: d }).unwrap();
    }
    e.command(Command::Loop { deck: 1, beats: 4.0 }).unwrap();
    let mut az = VirtualAzPort::attach(&e).unwrap();
    assert!(az.wait_live(&e, Duration::from_secs(2)), "virtual XDJ-AZ live");

    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(800) {
        // Drive rapid hot cue jumps, loop resize, and backspin touches alongside 125 Hz HID.
        Script::new()
            .at(0.00, &[0x95, 0x00, 0x7F])
            .at(0.01, &[0x95, 0x00, 0x00])
            .at(0.02, &[0x96, 0x43, 0x7F])
            .at(0.03, &[0x90, 0x20, 0x7F])
            .at(0.04, &[0xB0, 0x22, 0x38])
            .at(0.05, &[0x90, 0x20, 0x00])
            .play(&mut az, true, |_| {});
        let _ = az.take_output();
        std::thread::sleep(Duration::from_millis(40));
    }

    let snap = e.state();
    assert_eq!(e.health().dropouts.load(std::sync::atomic::Ordering::Relaxed), 0, "zero audio dropouts under stress");
    assert!(
        snap.levels.master.iter().all(|x| x.is_finite()) && snap.levels.cue.iter().all(|x| x.is_finite()),
        "finite levels"
    );
    assert!(snap.decks.iter().all(|d| d.position.is_finite()), "finite deck positions");
    assert!(az.sim.lock().items().is_ok(), "well-formed HID stream under 4-deck stress");
}
