#![allow(dead_code)]
use std::path::Path;

/// A tiny mono 16-bit PCM WAV: `secs` of a sine at `freq` Hz, sample rate 8 kHz (≈ 16 KB per second).
pub fn write_wav(path: &Path, secs: f64, freq: f64) {
    let sr = 8000u32;
    let n = (secs * sr as f64) as u32;
    let mut b = Vec::with_capacity(44 + n as usize * 2);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + n * 2).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&1u16.to_le_bytes()); // mono
    b.extend_from_slice(&sr.to_le_bytes());
    b.extend_from_slice(&(sr * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(n * 2).to_le_bytes());
    for i in 0..n {
        let s = ((i as f64 / sr as f64 * freq * std::f64::consts::TAU).sin() * 12000.0) as i16;
        b.extend_from_slice(&s.to_le_bytes());
    }
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(path, b).unwrap();
}
