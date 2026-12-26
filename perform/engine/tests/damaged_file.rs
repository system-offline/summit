//! A float file with samples that are no numbers plays, with silence in their place.
use perform_engine::track::decode_file;

#[test]
fn damaged_samples_become_silence() {
    let mut data: Vec<f32> = (0..9600).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
    for (i, x) in [(100, f32::NAN), (201, f32::INFINITY), (302, -f32::INFINITY), (403, 1e30)] {
        data[i] = x;
    }
    let bytes = data.len() as u32 * 4;
    let mut b: Vec<u8> = Vec::new();
    b.extend(b"RIFF");
    b.extend((36 + bytes).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(3u16.to_le_bytes()); // float
    b.extend(2u16.to_le_bytes());
    b.extend(48000u32.to_le_bytes());
    b.extend((48000u32 * 8).to_le_bytes());
    b.extend(8u16.to_le_bytes());
    b.extend(32u16.to_le_bytes());
    b.extend(b"data");
    b.extend(bytes.to_le_bytes());
    data.iter().for_each(|x| b.extend(x.to_le_bytes()));
    let path = std::env::temp_dir().join(format!("summit-damaged-{}.wav", std::process::id()));
    std::fs::write(&path, b).unwrap();
    let d = decode_file(&path);
    let _ = std::fs::remove_file(&path);
    let d = d.unwrap();
    assert_eq!(d.samples.len(), data.len());
    assert!(d.samples.iter().all(|x| x.is_finite() && x.abs() <= 0.5));
    assert_eq!(d.samples[500], data[500]);
}
