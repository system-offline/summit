//! bl_decode IN OUT.wav  → 32-bit float WAV at the file's own rate and channels, plus one JSON line
//! on stdout with the decode info (codec, backend, trim_start, frames). IN is only read.
use std::io::Write;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() != 3 {
        eprintln!("usage: bl_decode IN OUT.wav");
        std::process::exit(2);
    }
    let out = Path::new(&a[2]);
    let lib = "/Music/Music/Media.localized";
    assert!(!a[2].contains(lib), "refusing to write into the music library");
    let pcm = match summit_codec::decode(Path::new(&a[1]), &summit_codec::DecodeOptions::default()) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("decode failed: {e}");
            std::process::exit(1);
        }
    };
    let ch = pcm.channels as u32;
    let bytes = (pcm.samples.len() * 4) as u32;
    let mut f = std::io::BufWriter::new(std::fs::File::create(out).expect("create out"));
    f.write_all(b"RIFF").unwrap();
    f.write_all(&(36 + bytes).to_le_bytes()).unwrap();
    f.write_all(b"WAVEfmt ").unwrap();
    f.write_all(&16u32.to_le_bytes()).unwrap();
    f.write_all(&3u16.to_le_bytes()).unwrap(); // IEEE float
    f.write_all(&(ch as u16).to_le_bytes()).unwrap();
    f.write_all(&pcm.sample_rate.to_le_bytes()).unwrap();
    f.write_all(&(pcm.sample_rate * ch * 4).to_le_bytes()).unwrap();
    f.write_all(&((ch * 4) as u16).to_le_bytes()).unwrap();
    f.write_all(&32u16.to_le_bytes()).unwrap();
    f.write_all(b"data").unwrap();
    f.write_all(&bytes.to_le_bytes()).unwrap();
    for s in &pcm.samples {
        f.write_all(&s.to_le_bytes()).unwrap();
    }
    f.flush().unwrap();
    println!(
        "{{\"sample_rate\":{},\"channels\":{},\"frames\":{},\"codec\":\"{}\",\"backend\":\"{:?}\",\"bits\":{},\"trim_start\":{},\"valid_frames\":{}}}",
        pcm.sample_rate,
        pcm.channels,
        pcm.frames(),
        pcm.info.codec,
        pcm.info.backend,
        pcm.info.bits.map(|b| b.to_string()).unwrap_or("null".into()),
        pcm.info.trim_start,
        pcm.info.valid_frames.map(|b| b.to_string()).unwrap_or("null".into()),
    );
}
