//! Self-generated XDJ-AZ test: `cargo run -p perform_xdjaz --example xdjaz_demo -- deck1.jpg deck2.jpg [seconds]`
//!
//! Loads two synthetic tracks (different titles, artists, BPM, keys, artwork, waveforms) on decks 1
//! and 2, then runs both playheads (deck 2 starts 30 s in) and prints session/input events and the
//! achieved send rates.
use perform_xdjaz::{protocol, Key, OverviewCol, Track, XdjAz};
use std::time::{Duration, Instant};

fn rgb565(r: u8, g: u8, b: u8) -> u16 {
    ((r as u16 >> 3) << 11) | ((g as u16 >> 2) << 5) | (b as u16 >> 3)
}

/// Synthetic track: loudness envelope with `bumps` sections; colours from `tint`.
fn track(title: &str, artist: &str, bpm: f32, key: Key, secs: u32, bumps: f32, tint: (u8, u8, u8), art: Vec<u8>) -> Track {
    let total_ms = secs * 1000;
    let env = |x: f32| (x * std::f32::consts::PI * bumps).sin().abs() * 0.75 + 0.25; // x in 0..1
    let overview = (0..protocol::OVERVIEW_COLS)
        .map(|i| {
            let e = env(i as f32 / protocol::OVERVIEW_COLS as f32);
            OverviewCol {
                color1: rgb565(tint.0, tint.1, tint.2),
                color2: rgb565(255, 255, 255),
                h1: (e * 63.0) as u8,
                h2: (e * 30.0) as u8,
                kind: 0,
            }
        })
        .collect();
    let n = secs as usize * protocol::DETAIL_PER_SECOND;
    let beat = 60.0 / bpm;
    let detail = (0..n)
        .map(|i| {
            let t = i as f32 / protocol::DETAIL_PER_SECOND as f32;
            let kick = 1.0 - ((t % beat) / beat).min(1.0); // decays over each beat
            let h = (env(t / secs as f32) * (0.4 + 0.6 * kick) * 31.0) as u8;
            protocol::detail_entry(tint.0 >> 5, tint.1 >> 5, tint.2 >> 5, h)
        })
        .collect();
    Track {
        title: title.into(),
        artist: artist.into(),
        album: "Summit".into(),
        bpm,
        key: Some(key),
        total_ms,
        art_jpeg: art,
        overview,
        detail,
        grid: protocol::even_grid(bpm, 0.0, total_ms),
        ..Default::default()
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let usage = "usage: xdjaz_demo deck1.jpg deck2.jpg [seconds]";
    let a1 = std::fs::read(args.first().ok_or(usage)?)?;
    let a2 = std::fs::read(args.get(1).ok_or(usage)?)?;
    let secs: f64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(120.0);

    let t1 = track("Summit Test One", "Summit Deck 1", 124.0, Key { tonic: 9, minor: true }, 300, 6.0, (255, 64, 64), a1);
    let t2 = track("Summit Test Two", "Summit Deck 2", 128.0, Key { tonic: 0, minor: false }, 240, 3.0, (64, 128, 255), a2);

    let mut az = XdjAz::open()?;
    let first = az.pump(Duration::from_secs(3));
    println!("session: {} input reports in 3 s, live = {}", first.len(), az.is_live());
    let t = Instant::now();
    az.set_app_name("SUMMIT")?;
    az.load(1, &t1)?;
    az.load(2, &t2)?;
    println!("loaded 2 decks in {:?}", t.elapsed());

    let start = Instant::now();
    let (mut frames, mut sessions) = (0u32, az.sessions);
    let mut last_in: Option<Vec<u8>> = None;
    while start.elapsed().as_secs_f64() < secs {
        let ms = start.elapsed().as_millis() as i64;
        az.set_position(1, ms);
        az.set_position(2, ms + 30_000);
        if az.send_state().is_ok() {
            frames += 1;
        }
        for r in az.pump(Duration::from_millis(33)) {
            // print only changes outside the 0x80 toggle at byte 16
            let mut k = r.clone();
            if k.len() > 16 {
                k[16] = 0;
            }
            if last_in.as_ref() != Some(&k) {
                println!("{:7.2}s input {:?}", start.elapsed().as_secs_f64(), protocol::parse_input(&r));
                last_in = Some(k);
            }
        }
        if az.sessions != sessions {
            println!("{:7.2}s session (re)established (#{})", start.elapsed().as_secs_f64(), az.sessions);
            sessions = az.sessions;
        }
    }
    println!("{frames} state packets in {secs:.0} s = {:.1} Hz", frames as f64 / secs);
    Ok(())
}
