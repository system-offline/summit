//! [perf] Sample-accurate controller events: a command stamped with its MIDI/HID event's host
//! time lands at the matching sample, so input-to-audio latency is a constant one buffer. Before,
//! commands applied at the next buffer edge: latency varied by a whole buffer with when in the
//! period the event arrived.
mod common;
use common::*;
use perform_engine::core::MAX_SPLITS;
use perform_engine::Command;

const PLAY: Command = Command::Play { deck: 0 };

/// Event-to-onset latency in frames for a Play at fraction `u` of a period, timed or not.
fn trial(n: usize, u: f64, timed: bool) -> f64 {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 1.0, 0.5), None);
    let period = n as f64 / SR as f64;
    let t0 = 1000.0;
    let mut buf = vec![0f32; 2 * n];
    let mut onset = None;
    let k_event = 8; // the event happens during period k_event - 1, before render k_event
    let e_frame = (k_event - 1) as f64 * n as f64 + u * n as f64;
    for k in 0..24 {
        if k == k_event {
            let t = t0 + e_frame / SR as f64;
            if timed { h.command_at(PLAY, t).unwrap() } else { h.command(PLAY).unwrap() }
        }
        c.set_host_time(t0 + k as f64 * period);
        c.render(&mut buf);
        if onset.is_none() {
            if let Some(i) = buf.chunks(2).position(|f| f[0].abs() > 1e-6) {
                onset = Some(k * n + i);
            }
        }
    }
    onset.expect("deck played") as f64 - e_frame
}

fn jitter(n: usize, timed: bool) -> (f64, f64, f64) {
    let lat: Vec<f64> = (0..32).map(|i| trial(n, (i as f64 + 0.37) / 32.0, timed)).collect();
    let lo = lat.iter().cloned().fold(f64::MAX, f64::min);
    let hi = lat.iter().cloned().fold(f64::MIN, f64::max);
    (lo, hi, lat.iter().sum::<f64>() / lat.len() as f64)
}

#[test]
fn timed_events_land_on_their_sample() {
    for n in [64usize, 128] {
        let (tlo, thi, tmean) = jitter(n, true);
        let (blo, bhi, bmean) = jitter(n, false);
        let ms = |f: f64| f * 1000.0 / SR as f64;
        println!(
            "[perf] {n} frames @48k: input→audio (engine) timed {:.2} ms ± jitter {:.2} frames | buffer-edge {:.2}..{:.2} ms (jitter {:.1} frames, mean {:.2} ms)",
            ms(tmean), thi - tlo, ms(blo), ms(bhi), bhi - blo, ms(bmean)
        );
        assert!(thi - tlo <= 1.0, "{n} frames: timed jitter {} frames", thi - tlo);
        assert!((tmean - n as f64).abs() <= 2.0, "{n} frames: constant one-buffer latency, got {tmean}");
        assert!(bhi - blo > n as f64 * 0.8, "baseline: buffer-edge application jitters by a buffer");
    }
}

/// More events in one buffer than `MAX_SPLITS`: all applied, in order, in this buffer, and the
/// render is split at most `MAX_SPLITS` times (beyond that they share the last split).
#[test]
fn split_cap_merges_and_keeps_order() {
    let n = 256;
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 1.0, 0.5), None);
    let mut buf = vec![0f32; 2 * n];
    let t0 = 50.0;
    let period = n as f64 / SR as f64;
    c.set_host_time(t0);
    c.render(&mut buf);
    // 3 × MAX_SPLITS events spread over the previous period, ending with a known volume.
    let m = 3 * MAX_SPLITS;
    for i in 0..m {
        let t = t0 + (i as f64 + 0.5) / m as f64 * period;
        let v = if i + 1 == m { 0.25 } else { (i % 2) as f64 };
        h.command_at(Command::Volume { deck: 0, value: v }, t).unwrap();
    }
    h.command(PLAY).unwrap(); // untimed after timed: kept after them
    c.set_host_time(t0 + period);
    c.render(&mut buf);
    let s = snap(&mut h);
    assert!(s.decks[0].playing, "the untimed command applied in this buffer");
    assert!((s.decks[0].volume - 0.25).abs() < 1e-9, "the last timed command wins: {}", s.decks[0].volume);
}

/// An event stamped after the current buffer started (it raced the callback) is held for the next
/// buffer and still lands exactly one buffer after it happened.
#[test]
fn events_stamped_after_the_buffer_start_keep_constant_latency() {
    for n in [64usize, 256] {
        let lat: Vec<f64> = (0..16).map(|i| trial(n, 1.0 + (i as f64 + 0.37) / 16.0, true)).collect();
        let (lo, hi) = lat.iter().fold((f64::MAX, f64::MIN), |(a, b), &x| (a.min(x), b.max(x)));
        println!("[perf] {n} frames, stamped after the buffer start: latency {lo:.2}..{hi:.2} frames");
        assert!(hi - lo <= 1.0 && (lo - n as f64).abs() <= 2.0, "{n}: {lo}..{hi}");
    }
}

/// [r35] The whole way inside the engine at the app's buffer: event to the first sound at the output, with the
/// limiter in the path, without and with key lock (the stretcher is primed ahead: it must add nothing).
#[test]
fn the_delay_from_a_button_to_the_output() {
    let n = perform_engine::buffer::DEFAULT_FRAMES as usize;
    let onset = |keylock: bool, u: f64| {
        let (mut c, mut h) = core();
        c.set_output_limiter(true);
        unity_mixer(&mut h);
        load(&mut h, 0, sine(1000.0, 1.0, 0.5), None);
        h.command(Command::Keylock { deck: 0, on: keylock }).unwrap();
        h.command(Command::Pitch { deck: 0, value: 0.03 }).unwrap();
        let mut buf = vec![0f32; 2 * n];
        let (t0, period) = (1000.0, n as f64 / SR as f64);
        let at = 200.0 * n as f64 + u * n as f64;
        for k in 0..260 {
            if k == 201 {
                h.command_at(PLAY, t0 + at / SR as f64).unwrap();
            }
            c.set_host_time(t0 + k as f64 * period);
            c.render(&mut buf);
            if let Some(i) = buf.chunks(2).position(|f| f[0].abs() > 0.01) {
                return ((k * n + i) as f64 - at) / SR as f64 * 1e3;
            }
        }
        panic!("never played");
    };
    for keylock in [false, true] {
        let v: Vec<f64> = (0..8).map(|i| onset(keylock, (i as f64 + 0.3) / 8.0)).collect();
        let (lo, hi) = v.iter().fold((f64::MAX, 0f64), |(a, b), x| (a.min(*x), b.max(*x)));
        println!("[perf] {n} frames, limiter in, key lock {}: button to output {lo:.2}..{hi:.2} ms", if keylock { "on " } else { "off" });
        assert!(hi < 6.0, "{hi:.2} ms");
    }
}
