//! Backspin physics and burst-aware jog velocity observer tests.
mod common;
use common::*;
use perform_engine::deck::{JOG_SECONDS_PER_REV, JOG_TICKS_PER_REV, MAX_SCRATCH};
use perform_engine::xdjaz_map::{rel40, JOG_TICKS_PER_REV as AZ_JOG_TICKS_PER_REV};
use perform_engine::{Command, JogMode};

fn delta_for_vel(target_vel: f64, period_s: f64) -> f64 {
    let sec_per_tick = JOG_SECONDS_PER_REV / JOG_TICKS_PER_REV;
    target_vel * period_s / sec_per_tick
}

/// Replay the real XDJ-AZ MIDI backspin/scratch burst stream from `fixtures/xdjaz_batch3.txt`
/// (~lines 4933-5800) and verify pitch ripple stays smooth without 139 Hz FM warble.
#[test]
fn xdjaz_fixture_backspin_ripple_is_smooth() {
    let path = format!("{}/tests/fixtures/xdjaz_batch3.txt", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).expect("fixture file");
    let az_scale = JOG_TICKS_PER_REV / AZ_JOG_TICKS_PER_REV;
    let mut events: Vec<(f64, Command)> = Vec::new();
    let mut touched = false;
    let mut t_start: Option<f64> = None;

    for (line_no, line) in text.lines().enumerate() {
        let ln = line_no + 1;
        if !(4933..=5800).contains(&ln) {
            continue;
        }
        let p: Vec<&str> = line.split_whitespace().collect();
        if p.len() < 5 || p[1] != "MIDI" {
            continue;
        }
        let Ok(ts) = p[0].parse::<f64>() else { continue };
        let Ok(st) = u8::from_str_radix(p[2], 16) else { continue };
        let Ok(d1) = u8::from_str_radix(p[3], 16) else { continue };
        let Ok(d2) = u8::from_str_radix(p[4], 16) else { continue };

        match (st, d1) {
            (0x90, 0x20) => {
                let down = d2 != 0;
                touched = down;
                let t0 = *t_start.get_or_insert(ts);
                events.push((ts - t0, Command::JogTouch { deck: 0, down }));
            }
            (0xB0, 0x22) if t_start.is_some() => {
                let t0 = t_start.unwrap();
                let mode = if touched { JogMode::Scratch } else { JogMode::Nudge };
                events.push((ts - t0, Command::Jog { deck: 0, delta: rel40(d2) * az_scale, mode }));
            }
            _ => {}
        }
    }
    assert!(events.len() > 500, "expected real XDJ-AZ burst stream, got {} events", events.len());

    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(300.0, 30.0, 0.5), None);
    render(&mut core, 256);
    h.command(Command::Seek { deck: 0, seconds: 15.0 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(0.2));

    let block = 64usize;
    let period = block as f64 / SR as f64;
    let t_base = 1000.0;
    let mut ev_idx = 0usize;
    let mut vels: Vec<(f64, f64)> = Vec::new();
    let mut out = Vec::new();
    let mut buf = vec![0f32; 2 * block];
    let total_s = events.last().unwrap().0 + 0.3;
    let total_blocks = (total_s / period).ceil() as usize;

    for k in 0..total_blocks {
        let blk_end = (k + 1) as f64 * period;
        while ev_idx < events.len() && events[ev_idx].0 < blk_end {
            let (rel_t, cmd) = events[ev_idx].clone();
            h.command_at(cmd, t_base + rel_t).unwrap();
            ev_idx += 1;
        }
        core.set_host_time(t_base + k as f64 * period);
        core.render(&mut buf);
        out.extend(left(&buf));
        vels.push((blk_end, core.decks[0].vel));
    }

    // Measure high-frequency ripple during the steady fast backward window (t = 0.25..0.55 s).
    // Compare each sample against its ~25 ms (19-block) moving average to isolate 139 Hz FM warble
    // from the human hand's smooth macro acceleration/deceleration.
    let mut max_hf_ripple_st = 0.0f64;
    let mut samples = 0usize;
    for i in 9..vels.len().saturating_sub(9) {
        let (t, v) = vels[i];
        if !(0.25..=0.55).contains(&t) {
            continue;
        }
        let avg = vels[i - 9..=i + 9].iter().map(|&(_, x)| x).sum::<f64>() / 19.0;
        assert!(v < -0.5 && avg < -0.5, "expected steady backward spin at t={t:.3}, got v={v:.3}, avg={avg:.3}");
        let st = (12.0 * (v.abs() / avg.abs()).log2()).abs();
        max_hf_ripple_st = max_hf_ripple_st.max(st);
        samples += 1;
    }
    assert!(samples > 50, "too few samples in steady window: {samples}");
    assert!(
        max_hf_ripple_st < 0.6,
        "XDJ-AZ fixture high-frequency FM ripple too high: {max_hf_ripple_st:.3} st"
    );

    let peak_bound = 2.0 * std::f32::consts::PI * 300.0 * 6.0 / SR as f32 * 0.5 * 1.5;
    let md = max_delta(&out);
    assert!(md <= peak_bound, "unexpected click during XDJ-AZ replay: max_delta {md} > {peak_bound}");
}

/// Synthetic steady 7.2 ms and 8.0 ms USB MIDI bursts at -2.5× and -5.0× must stay under
/// 0.3 semitones peak-to-peak pitch ripple after settling (~50 ms).
#[test]
fn steady_bursts_7p2ms_and_8p0ms_have_low_pitch_ripple() {
    for &burst_ms in &[7.2, 8.0] {
        for &target_vel in &[-2.5, -5.0] {
            let (mut core, mut h) = core();
            unity_mixer(&mut h);
            load(&mut h, 0, sine(440.0, 20.0, 0.5), None);
            render(&mut core, 256);
            h.command(Command::Seek { deck: 0, seconds: 10.0 }).unwrap();
            h.command(Command::Play { deck: 0 }).unwrap();
            render(&mut core, secs(0.15));

            let burst_s = burst_ms * 0.001;
            let delta = delta_for_vel(target_vel, burst_s);
            let block = 64usize;
            let period = block as f64 / SR as f64;
            let t_base = 1000.0;

            h.command_at(Command::JogTouch { deck: 0, down: true }, t_base).unwrap();
            let mut next_burst = 0.0;
            let mut min_abs = f64::MAX;
            let mut max_abs = 0.0f64;
            let mut sum_v = 0.0f64;
            let mut count = 0usize;
            let mut buf = vec![0f32; 2 * block];
            let total_blocks = (0.50 / period).ceil() as usize;

            for k in 0..total_blocks {
                let blk_end = (k + 1) as f64 * period;
                while next_burst < blk_end {
                    h.command_at(Command::Jog { deck: 0, delta, mode: JogMode::Scratch }, t_base + next_burst).unwrap();
                    next_burst += burst_s;
                }
                core.set_host_time(t_base + k as f64 * period);
                core.render(&mut buf);
                if blk_end >= 0.30 && blk_end <= 0.50 {
                    let v = core.decks[0].vel;
                    min_abs = min_abs.min(v.abs());
                    max_abs = max_abs.max(v.abs());
                    sum_v += v;
                    count += 1;
                }
            }
            let mean_v = sum_v / count.max(1) as f64;
            let ripple_st = 12.0 * (max_abs / min_abs.max(1e-9)).log2();
            assert!(
                (mean_v - target_vel).abs() / target_vel.abs() < 0.05,
                "burst={burst_ms}ms target={target_vel}: mean={mean_v:.3}"
            );
            assert!(
                ripple_st < 0.3,
                "burst={burst_ms}ms target={target_vel}: p2p ripple {ripple_st:.3} st (min={min_abs:.3}, max={max_abs:.3})"
            );
        }
    }
}

/// Full backspin with `Vinyl::INSTANT` and `Keylock ON`:
/// - Continues spinning backwards smoothly after touch up (never snaps to +1×);
/// - Reaches speeds faster than 8× (up to 16×);
/// - Keeps keylock/stretcher disengaged until back near +rate;
/// - No click/discontinuity in output audio;
/// - Recovers smoothly to forward playback at +rate.
#[test]
fn full_backspin_vinyl_instant_keylock_on() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    let amp = 0.45f32;
    let freq = 220.0;
    load(&mut h, 0, sine(freq, 60.0, amp), None);
    render(&mut core, 256);

    h.command(Command::VinylTimes { deck: 0, touch: 0.0, release: 0.0, brake: 0.0, start: 0.0 }).unwrap();
    h.command(Command::PitchRange { deck: 0, percent: 10.0 }).unwrap();
    h.command(Command::Pitch { deck: 0, value: 0.5 }).unwrap(); // rate = 1.05
    h.command(Command::Keylock { deck: 0, on: true }).unwrap();
    h.command(Command::Seek { deck: 0, seconds: 30.0 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(0.3));
    assert!(snap(&mut h).decks[0].stretching, "keylock should be engaged before backspin");

    let target_rate = 1.05;
    let block = 64usize;
    let period = block as f64 / SR as f64;
    let burst_s = 0.0072;
    let t_base = 1000.0;
    let mut buf = vec![0f32; 2 * block];
    let mut out = Vec::new();
    let mut min_vel = 0.0f64;
    let mut saw_backspin = false;
    let mut t = 0.0;
    let mut k = 0usize;

    // 1. Touch down and spin hard at -10× for ~150 ms.
    h.command_at(Command::JogTouch { deck: 0, down: true }, t_base).unwrap();
    let mut next_burst = 0.0;
    let mut released = false;
    let mut vel_after_release = 0.0;

    while t < 2.2 {
        let blk_end = (k + 1) as f64 * period;
        if t < 0.15 {
            while next_burst < blk_end {
                let d = delta_for_vel(-10.0, burst_s);
                h.command_at(Command::Jog { deck: 0, delta: d, mode: JogMode::Scratch }, t_base + next_burst).unwrap();
                next_burst += burst_s;
            }
        } else if !released {
            released = true;
            h.command_at(Command::JogTouch { deck: 0, down: false }, t_base + t).unwrap();
            next_burst = t + burst_s;
        } else if t < 0.35 {
            // Decelerating tail of Scratch/Nudge bursts after touch up.
            while next_burst < blk_end {
                let frac = (next_burst - 0.15) / 0.20;
                let v = -9.0 + 7.0 * frac;
                let mode = if (next_burst * 1000.0) as usize % 2 == 0 { JogMode::Scratch } else { JogMode::Nudge };
                let d = delta_for_vel(v, burst_s);
                h.command_at(Command::Jog { deck: 0, delta: d, mode }, t_base + next_burst).unwrap();
                next_burst += burst_s;
            }
        }
        core.set_host_time(t_base + k as f64 * period);
        core.render(&mut buf);
        out.extend(left(&buf));

        let v = core.decks[0].vel;
        min_vel = min_vel.min(v);
        if released && !saw_backspin && core.decks[0].in_backspin() {
            saw_backspin = true;
            vel_after_release = v;
        }
        let s = snap(&mut h);
        if released && v < target_rate - 0.15 {
            assert!(!s.decks[0].stretching, "stretcher re-engaged mid-backspin/recovery at t={t:.3}, vel={v:.3}");
        }
        t = blk_end;
        k += 1;
    }

    assert!(saw_backspin, "expected free-spin backspin to engage on touch-up");
    assert!(vel_after_release < -5.0, "velocity snapped on release: {vel_after_release:.3}");
    assert!(min_vel < -8.0 && min_vel >= -MAX_SCRATCH - 1e-6, "expected speed past 8× (got {min_vel:.3})");

    let bound = 2.0 * std::f32::consts::PI * freq as f32 * MAX_SCRATCH as f32 / SR as f32 * amp * 1.3;
    let md = max_delta(&out);
    assert!(md <= bound, "discontinuity during backspin: max_delta {md} > {bound}");

    let final_s = snap(&mut h);
    assert!(!core.decks[0].in_backspin(), "backspin should have exited");
    assert!(final_s.decks[0].playing, "deck should still be playing");
    assert!((core.decks[0].vel - target_rate).abs() < 0.01, "did not recover to {target_rate}: {}", core.decks[0].vel);
    assert!(final_s.decks[0].stretching, "keylock should re-engage once back at +rate");
}

/// Paused backspin coasts smoothly to 0.0 and stops without entering 75 Hz `render_stutter`.
#[test]
fn paused_backspin_coasts_to_stop_without_stutter() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(330.0, 40.0, 0.5), None);
    render(&mut core, 256);
    h.command(Command::Seek { deck: 0, seconds: 20.0 }).unwrap();
    render(&mut core, 256);
    assert!(!snap(&mut h).decks[0].playing);

    let block = 64usize;
    let period = block as f64 / SR as f64;
    let burst_s = 0.0072;
    let t_base = 1000.0;
    let mut buf = vec![0f32; 2 * block];
    let mut next_burst = 0.0;
    let mut released = false;
    let mut saw_backspin = false;
    let mut k = 0usize;
    let mut prev_pos = core.decks[0].pos;
    let mut tail_out = Vec::new();

    loop {
        let t = k as f64 * period;
        let blk_end = (k + 1) as f64 * period;
        if t >= 2.5 {
            break;
        }
        if k == 0 {
            h.command_at(Command::JogTouch { deck: 0, down: true }, t_base).unwrap();
        }
        if t < 0.12 {
            while next_burst < blk_end {
                let d = delta_for_vel(-8.0, burst_s);
                h.command_at(Command::Jog { deck: 0, delta: d, mode: JogMode::Scratch }, t_base + next_burst).unwrap();
                next_burst += burst_s;
            }
        } else if !released {
            released = true;
            h.command_at(Command::JogTouch { deck: 0, down: false }, t_base + t).unwrap();
            next_burst = t + burst_s;
        } else if t < 0.16 {
            // Residual decelerating Nudge ticks must be treated as backspin velocity, not stutter.
            while next_burst < blk_end {
                let d = delta_for_vel(-4.0, burst_s);
                h.command_at(Command::Jog { deck: 0, delta: d, mode: JogMode::Nudge }, t_base + next_burst).unwrap();
                next_burst += burst_s;
            }
        }

        core.set_host_time(t_base + t);
        core.render(&mut buf);
        if released {
            if core.decks[0].in_backspin() {
                saw_backspin = true;
            }
            // Playhead must only move backward or stay stopped (never jump forward into stutter).
            assert!(
                core.decks[0].pos <= prev_pos + 1e-6,
                "position moved forward during paused backspin at t={t:.3}: {} > {}",
                core.decks[0].pos,
                prev_pos
            );
        }
        prev_pos = core.decks[0].pos;
        if t >= 2.3 {
            tail_out.extend(left(&buf));
        }
        k += 1;
    }

    assert!(saw_backspin, "paused backward spin should enter free-spin backspin");
    assert!(!core.decks[0].in_backspin(), "paused backspin should have exited");
    assert!(!core.decks[0].is_running(), "paused backspin should have stopped");
    assert_eq!(core.decks[0].vel, 0.0, "velocity should settle to exact 0.0");
    assert!(core.decks[0].pos < 19.0 * SR as f64, "deck should have coasted backwards");
    assert!(rms(&tail_out) == 0.0, "tail audio should be silent, got rms {}", rms(&tail_out));
}

#[test]
fn playing_backspin_hitting_start_recovers_immediately() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 20.0, 0.5), None);
    render(&mut core, 256);
    h.command(Command::Seek { deck: 0, seconds: 0.9 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(0.05));

    let burst_s = 0.0075;
    let block = 64usize;
    let period = block as f64 / SR as f64;
    let t_base = 1000.0;
    let mut buf = vec![0f32; 2 * block];
    let mut hit_start = false;
    let mut released = false;

    h.command_at(Command::JogTouch { deck: 0, down: true }, t_base).unwrap();
    let mut next_burst = 0.0;
    for k in 0..500 {
        let t = k as f64 * period;
        if t < 0.06 {
            while next_burst <= t {
                h.command_at(Command::Jog { deck: 0, delta: delta_for_vel(-10.0, burst_s), mode: JogMode::Scratch }, t_base + next_burst).unwrap();
                next_burst += burst_s;
            }
        } else if !released {
            released = true;
            h.command_at(Command::JogTouch { deck: 0, down: false }, t_base + t).unwrap();
        }
        core.set_host_time(t_base + t);
        core.render(&mut buf);
        if released && core.decks[0].pos <= 0.0 && !core.decks[0].in_backspin() && !hit_start {
            hit_start = true;
            // Must not stay stuck at negative velocity when hitting sample 0 while playing.
            assert!(core.decks[0].vel >= 0.0, "negative vel {} pinned at start", core.decks[0].vel);
        }
    }
    assert!(hit_start, "backspin should have reached start of track");
    assert!(core.decks[0].vel > 0.9, "deck should recover forward immediately, got vel {}", core.decks[0].vel);
    assert!(core.decks[0].pos > 0.1 * SR as f64, "deck should have advanced forward, got pos {}", core.decks[0].pos);
}
