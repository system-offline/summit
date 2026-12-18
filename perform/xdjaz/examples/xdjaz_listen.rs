//! Input capture: `cargo run -p perform_xdjaz --example xdjaz_listen -- [seconds] [art.jpg]`
//!
//! Holds the HID session (keep-alive), loads a demo track on decks 1 and 2 so the unit treats them
//! as loaded, and prints every MIDI message from the unit and every change in the HID input report
//! (byte 16's 0x80 toggle ignored), with a timestamp. For mapping controls by pressing them.
use perform_xdjaz::{protocol, Key, Track, XdjAz};
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let secs: f64 = args.first().and_then(|s| s.parse().ok()).unwrap_or(120.0);
    let art = args.get(1).and_then(|p| std::fs::read(p).ok()).unwrap_or_default();
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let mi = midir::MidiInput::new("summit-xdjaz-listen")?;
    let port = mi
        .ports()
        .into_iter()
        .find(|p| mi.port_name(p).map(|n| n.contains("XDJ-AZ")).unwrap_or(false))
        .ok_or("no XDJ-AZ MIDI input")?;
    let mut mi = mi;
    mi.ignore(midir::Ignore::None);
    let _conn = mi.connect(&port, "in", move |_, m, _| { let _ = tx.send(m.to_vec()); }, ())?;
    let mut az = XdjAz::open()?;
    let start = Instant::now();
    let t = |s: &Instant| s.elapsed().as_secs_f64();
    let mk = |title: &str, bpm: f32| Track {
        title: title.into(),
        artist: "Summit listen".into(),
        bpm,
        key: Some(Key { tonic: 9, minor: true }),
        total_ms: 300_000,
        art_jpeg: art.clone(),
        overview: vec![protocol::OverviewCol { color1: 0xf800, color2: 0xffff, h1: 40, h2: 20, kind: 0 }; 600],
        detail: vec![protocol::detail_entry(7, 2, 2, 20); 300 * 150],
        grid: protocol::even_grid(bpm, 0.0, 300_000),
        ..Default::default()
    };
    az.pump(Duration::from_millis(800));
    az.load(1, &mk("Listen Deck 1", 124.0))?;
    az.load(2, &mk("Listen Deck 2", 128.0))?;
    println!("{:8.3} ready, live={}", t(&start), az.is_live());
    let mut last: Option<Vec<u8>> = None;
    while t(&start) < secs {
        for r in az.pump(Duration::from_millis(5)) {
            let mut k = r.clone();
            if k.len() > 16 { k[16] &= 0x7f; }
            match &last {
                Some(p) if p.len() == k.len() => {
                    let d: Vec<String> = k.iter().zip(p).enumerate().filter(|(_, (a, b))| a != b)
                        .map(|(i, (a, b))| format!("[{i:#04x}]{b:02x}->{a:02x}")).collect();
                    if !d.is_empty() { println!("{:8.3} HID {}", t(&start), d.join(" ")); }
                }
                _ => println!("{:8.3} HID first {}", t(&start), k.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")),
            }
            last = Some(k);
        }
        while let Ok(m) = rx.try_recv() {
            if m.first() == Some(&0xF0) && m.get(9) == Some(&0x50) { continue; }
            println!("{:8.3} MIDI {}", t(&start), m.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" "));
        }
        az.set_position(1, (t(&start) * 1000.0) as i64);
        let _ = az.send_state();
    }
    println!("{:8.3} done", t(&start));
    Ok(())
}
