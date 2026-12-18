//! XDJ-AZ end-to-end on the hardware, without the Mac app:
//! `cargo run --release -p perform_engine --example xdjaz_live -- A.mp3 B.mp3 [seconds] [artA.jpg] [artB.jpg]`
//!
//! Analyses both files (BPM, key; read-only), starts the real engine (default output, controllers
//! on), loads them on decks 1/2 with title/artist/key/artwork, then prints the XDJ-AZ status, the
//! controller-check log (every message from the unit and what it did) and the deck state once a
//! second. Audio goes to the AZ's channels while the unit is live.
use std::path::Path;
use std::time::{Duration, Instant};

use perform_engine::{Engine, OutputConfig, TrackInfo};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let usage = "usage: xdjaz_live A B [seconds] [artA.jpg] [artB.jpg]";
    let paths = [a.first().ok_or(usage)?.clone(), a.get(1).ok_or(usage)?.clone()];
    let secs: f64 = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(120.0);
    let arts = [a.get(3), a.get(4)];
    let e = Engine::new(OutputConfig::default())?;
    for d in 0..2 {
        let p = Path::new(&paths[d]);
        let an = summit_analysis::analyze_file(p, &Default::default())?;
        let bpm = an.grid.as_ref().map(|g| g.bpm);
        let key = an.key.as_ref().map(|k| k.tonic as i8 + if k.minor { 12 } else { 0 }).unwrap_or(-1);
        let title = p.file_stem().unwrap().to_string_lossy().to_string();
        let artist = p.parent().and_then(|x| x.parent()).and_then(|x| x.file_name()).map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
        println!("deck {}: {title} / {artist}: bpm {bpm:?}, key {:?}", d + 1, an.key.as_ref().map(|k| k.camelot.clone()));
        e.load(d as u8, &paths[d], bpm)?;
        let art = arts[d].and_then(|f| std::fs::read(f).ok()).unwrap_or_default();
        e.set_track_info(d as u8, TrackInfo { title, artist, album: String::new(), key, artwork_jpeg: art })?;
    }
    let t0 = Instant::now();
    let mut seen = 0usize;
    let mut last_bytes = String::new();
    while t0.elapsed().as_secs_f64() < secs {
        std::thread::sleep(Duration::from_millis(250));
        let s = e.state();
        let az = &s.xdjaz;
        for ev in e.take_controller_events() {
            println!("{:6.1} event {}", t0.elapsed().as_secs_f64(), serde_json::to_string(&ev)?);
        }
        // new log lines (the log is a ring of 50)
        let start = az.recent.iter().rposition(|x| x.bytes == last_bytes).map(|i| i + 1).unwrap_or(0);
        let start = if seen == 0 { 0 } else { start };
        for x in &az.recent[start..] {
            println!(
                "{:6.1} {}  {}  {}",
                t0.elapsed().as_secs_f64(),
                x.bytes,
                x.command.as_ref().map(|c| c.to_string()).unwrap_or_default(),
                x.note.clone().unwrap_or_default()
            );
        }
        if let Some(l) = az.recent.last() {
            last_bytes = l.bytes.clone();
        }
        seen += 1;
        if seen % 4 == 0 {
            let d = |i: usize| {
                let k = &s.decks[i];
                format!(
                    "{} {:6.1}s {} bpm {:5.1} {}{}{}{}",
                    k.status,
                    k.position,
                    if k.playing { "PLAY" } else { "    " },
                    k.effective_bpm.unwrap_or(0.0),
                    if k.master { "M" } else { "-" },
                    if k.synced { "S" } else { "-" },
                    if k.key_sync { "K" } else { "-" },
                    if k.keylock { "L" } else { "-" },
                )
            };
            println!(
                "{:6.1} az conn={} live={} audio={} state {:.1} Hz p99 jitter {:.2} ms out={:?} | A {} | B {}",
                t0.elapsed().as_secs_f64(),
                az.connected,
                az.live,
                az.audio,
                az.state_hz,
                az.state_jitter_ms,
                s.output.device,
                d(0),
                d(1)
            );
        }
    }
    Ok(())
}
