//! A loop's seam under key lock: the two ends are crossfaded before they reach the stretcher.
mod common;
use common::*;
use perform_engine::Command;

/// A 110 Hz tone looped off its period (the worst seam): the energy above 3 kHz in the output,
/// relative to the tone, dB.
fn click_db(legacy: bool) -> f64 {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    c.decks[0].legacy_latency = legacy; // (the old hard splice)
    load(&mut h, 0, sine(110.0, 30.0, 0.5), Some(125.0));
    render(&mut c, 256);
    h.command(Command::Keylock { deck: 0, on: true }).unwrap();
    h.command(Command::Pitch { deck: 0, value: 0.3 }).unwrap();
    h.command(Command::Seek { deck: 0, seconds: 5.0 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut c, secs(1.0));
    h.command(Command::Loop { deck: 0, beats: 0.5 }).unwrap();
    render(&mut c, secs(0.5));
    let x = left(&render(&mut c, secs(4.0)));
    // 4th-order high-pass at 3 kHz.
    let mut f1 = perform_engine::dsp::Svf::new(3000.0, 0.7, SR as f32);
    let mut f2 = f1;
    let y: Vec<f32> = x.iter().map(|&v| f2.tick(0, f1.tick(0, v).high).high).collect();
    20.0 * ((rms(&y[2000..]) / rms(&x)) as f64).log10()
}

#[test]
fn a_loops_seam_under_key_lock_does_not_click() {
    let (hard, soft) = (click_db(true), click_db(false));
    println!("[sound] key-lock loop seam, energy above 3 kHz: {hard:.1} dB hard splice, {soft:.1} dB crossfaded");
    assert!(soft < hard - 12.0, "{soft:.1} dB vs {hard:.1} dB");
}
