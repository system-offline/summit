//! Key lock on and off while a deck plays: no hole, no click.
mod common;
use common::*;
use perform_engine::Command as C;

/// The quietest 3 ms around the switch against the level before (dB), and the click (dBFS).
fn switch(decks: u8, on: bool, pitch: f64, stems: bool) -> (f64, f64) {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    let mut rms_db = 0f64;
    let mut click = -200f64;
    let mut hole = 0f64;
    for d in 0..decks {
        // 1 kHz: its level over 3 ms is steady, so a hole shows.
        load(&mut h, d, sine(1000.0 + 7.0 * d as f64, 12.0, 0.1), None);
        for m in [C::Volume { deck: d, value: if d == 0 { 1.0 } else { 0.0 } }, C::Keylock { deck: d, on: !on }, C::Pitch { deck: d, value: pitch }, C::Play { deck: d }] {
            h.command(m).unwrap();
        }
        if stems {
            let x = sine(1000.0 + 7.0 * d as f64, 12.0, 0.05);
            let z = vec![0f32; x.len()];
            let set = std::sync::Arc::new(perform_engine::stems::StemSet::from_f32([&x, &z, &z], SR, "synth"));
            h.send(perform_engine::core::Msg::Stems { deck: d, gen: d as u64 + 1, set }).unwrap();
            h.command(C::Stem { deck: d, stem: 0, action: perform_engine::stems::StemAction::Off, level: None }).unwrap();
        }
    }
    for k in 0..12 {
        let before = left(&render(&mut c, 256 * 80 + 64 * k));
        for d in 0..decks {
            h.command(C::Keylock { deck: d, on }).unwrap();
        }
        let y = left(&render(&mut c, 256 * 20));
        rms_db = 20.0 * (rms(&before[before.len() - 4800..]) as f64).log10();
        hole = hole.min(y.chunks_exact(144).map(|w| 20.0 * (rms(w).max(1e-9) as f64).log10()).fold(0.0, f64::min) - rms_db);
        // 2nd difference over what the tone itself makes.
        let d2 = |v: &[f32]| v.windows(3).map(|w| (w[0] - 2.0 * w[1] + w[2]).abs()).fold(0f32, f32::max);
        click = click.max(20.0 * ((d2(&y) - d2(&before[before.len() - 4800..])).max(1e-9) as f64 / 4.0).log10());
        for d in 0..decks {
            h.command(C::Keylock { deck: d, on: !on }).unwrap();
        }
    }
    let _ = rms_db;
    (hole, click)
}

#[test]
fn no_hole_when_key_lock_goes_on_or_off() {
    let mut bad = vec![];
    for decks in [1u8, 6] {
        for on in [true, false] {
            for (pitch, stems) in [(0.0, false), (0.5, false), (-1.0, false), (0.5, true)] {
                let (hole, click) = switch(decks, on, pitch, stems);
                println!("[key] {decks} deck(s), key lock -> {on}, pitch {pitch}, stems {stems}: quietest 3 ms {hole:.1} dB, click {click:.1} dBFS");
                if hole < -4.5 || click > -60.0 {
                    bad.push((decks, on, pitch, stems));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}
