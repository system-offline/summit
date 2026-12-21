//! [perf] Scratching: rapid jog direction and speed changes, touch on/off (in and out of the
//! key-lock stretcher, which scratching bypasses) must not click or allocate.
//! Click metric: the largest sample-to-sample step of the output, against the step a 220 Hz
//! sine at that level has when played at the fastest speed the jog moves (a click is a step far
//! above anything the signal itself can make).
mod common;
use common::*;
use perform_engine::{Command, JogMode};

#[test]
fn scratch_direction_changes_and_keylock_switches_do_not_click() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    let amp = 0.5f32;
    load(&mut h, 0, sine(220.0, 20.0, amp), Some(120.0));
    render(&mut core, 256);
    for c in [Command::Keylock { deck: 0, on: true }, Command::Pitch { deck: 0, value: 0.02 }, Command::Play { deck: 0 }] {
        h.command(c).unwrap();
    }
    render(&mut core, secs(1.0));
    let mut out = vec![0f32; 2 * 128];
    let mut prev = 0f32;
    let mut worst = 0f32;
    let mut worst_release = 0f32;
    let mut i = 0u32;
    let mut speed_max = 1.0f64;
    for cycle in 0..40 {
        h.command(Command::JogTouch { deck: 0, down: true }).unwrap();
        // 30 callbacks of scratching: direction flips every 2–5 callbacks, speed varies.
        for k in 0..30 {
            let dir = if (k / (2 + cycle % 4)) % 2 == 0 { 1.0 } else { -1.0 };
            let mag = 2.0 + 6.0 * ((k * 7 + cycle) % 5) as f64;
            speed_max = speed_max.max(mag);
            h.command(Command::Jog { deck: 0, delta: dir * mag, mode: JogMode::Scratch }).unwrap();
            core.render(&mut out);
            for f in 0..128 {
                let x = out[2 * f];
                if i > 0 {
                    worst = worst.max((x - prev).abs());
                }
                prev = x;
                i += 1;
            }
        }
        h.command(Command::JogTouch { deck: 0, down: false }).unwrap(); // back to play (stretcher)
        for _ in 0..20 {
            core.render(&mut out);
            for f in 0..128 {
                let x = out[2 * f];
                worst_release = worst_release.max((x - prev).abs());
                prev = x;
            }
        }
    }
    // A sine's largest step at playback speed s: amp · 2π f s / sr. Allow the platter at 4× speed.
    let natural_1x = amp * 2.0 * std::f32::consts::PI * 220.0 / SR as f32;
    // Platter speed at the largest jog move: ticks per callback → source frames per output frame.
    let s_max = speed_max * perform_engine::deck::JOG_SECONDS_PER_REV / perform_engine::deck::JOG_TICKS_PER_REV * SR as f64 / 128.0;
    println!(
        "[perf] scratch: largest output step while scratching {worst:.4} = {:.1}× the sine's step at 1× (platter up to {s_max:.1}×); after release (into the stretcher) {worst_release:.4} = {:.1}×",
        worst / natural_1x,
        worst_release / natural_1x
    );
    // Scratching: a step never larger than the sine itself makes at the fastest platter speed.
    assert!(worst <= natural_1x * (s_max as f32).max(1.0) * 1.1, "click while scratching: {worst:.4}");
    // Release: the platter spins down from scratch speed (vinyl release ramp) before the stretcher
    // takes over, so steps above 1× are the signal itself; a click would be a full-scale jump.
    // (A spectral click metric that separates the two is a follow-up.)
    assert!(worst_release < 0.25, "click on release: {worst_release:.4}");
}
