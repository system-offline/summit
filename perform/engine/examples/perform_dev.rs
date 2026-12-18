//! Dev harness for manual checks.
//!
//!   cargo run --release --example perform_dev -- play A.mp3 B.mp3 [--null] [--mute]   fixed two-deck script
//!   cargo run --release --example perform_dev -- bench [file.mp3 file.aiff]   load + render timings
//!   cargo run --release --example perform_dev -- render A.mp3 B.aiff out.wav  offline mix of the script to a WAV
//!   cargo run --release --example perform_dev -- midi                         print controller traffic
//!
//! Library files are only ever opened for reading.
use std::sync::Arc;
use std::time::{Duration, Instant};

use perform_engine::core::{Core, Msg};
use perform_engine::track::{decode_file, load_track};
use perform_engine::{Command, Engine, EqBand, OutputConfig};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(|s| s.as_str()) {
        Some("play") if args.len() >= 3 => {
            play(&args[1], &args[2], args.iter().any(|a| a == "--null"), args.iter().any(|a| a == "--mute"))
        }
        Some("bench") => bench(args.get(1).cloned(), args.get(2).cloned()),
        Some("render") if args.len() >= 4 => render_wav(&args[1], &args[2], &args[3]),
        Some("midi") => midi(),
        _ => eprintln!("usage: perform_dev play A B [--null] [--mute] | bench [mp3 aiff] | render A B out.wav | midi"),
    }
}

fn wait_ready(e: &Engine) {
    let t0 = Instant::now();
    loop {
        let s = e.state();
        if s.decks.iter().all(|d| d.status != "loading") {
            for (i, d) in s.decks.iter().enumerate() {
                println!("deck {i}: {} {:?} {:.1}s bpm {:?} grid {:.3}s load {:?} ms", d.status, d.error, d.duration, d.bpm, d.beat_offset, d.load_ms);
            }
            return;
        }
        if t0.elapsed() > Duration::from_secs(60) {
            panic!("load timeout");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn play(a: &str, b: &str, null: bool, mute: bool) {
    let cfg = if null { OutputConfig::null(48000) } else { OutputConfig::default() };
    let e = Engine::new(cfg).expect("engine");
    if mute {
        e.command(Command::HeadphoneVolume { value: 0.0 }).unwrap();
    }
    let st = e.state();
    println!("output: {:?} {} Hz, buffer {:?}, error {:?}", st.output.device, st.sample_rate, st.output.buffer_frames, st.output.error);
    e.load(0, a, Some(124.0)).unwrap();
    e.load(1, b, Some(126.0)).unwrap();
    wait_ready(&e);
    let script: Vec<(f64, Command)> = vec![
        (0.0, Command::Crossfader { value: 0.0 }),
        (0.0, Command::Seek { deck: 0, seconds: 30.0 }),
        (0.0, Command::Play { deck: 0 }),
        (0.0, Command::Pfl { deck: 1, on: true }),
        (0.0, Command::CueMix { value: 0.5 }),
        (2.0, Command::Seek { deck: 1, seconds: 30.0 }),
        (2.0, Command::Keylock { deck: 1, on: true }),
        (2.0, Command::Sync { deck: 1 }),
        (2.0, Command::Play { deck: 1 }),
        (4.0, Command::Eq { deck: 1, band: EqBand::Low, value: 0.0 }),
        (6.0, Command::Crossfader { value: 0.5 }),
        (8.0, Command::Eq { deck: 0, band: EqBand::Low, value: 0.0 }),
        (8.0, Command::Eq { deck: 1, band: EqBand::Low, value: 0.5 }),
        (10.0, Command::Filter { deck: 0, value: 0.25 }),
        (12.0, Command::Crossfader { value: 1.0 }),
        (12.0, Command::Pfl { deck: 1, on: false }),
        (13.0, Command::Loop { deck: 1, beats: 4.0 }),
        (17.0, Command::Loop { deck: 1, beats: 0.0 }),
        (18.0, Command::Pause { deck: 0 }),
        (20.0, Command::Pause { deck: 1 }),
    ];
    let t0 = Instant::now();
    let mut i = 0;
    let mut last_print = 0.0;
    while t0.elapsed().as_secs_f64() < 21.0 {
        let t = t0.elapsed().as_secs_f64();
        while i < script.len() && script[i].0 <= t {
            println!("{t:6.2}s  {}", script[i].1.to_json());
            e.command(script[i].1).unwrap();
            i += 1;
        }
        if t - last_print >= 1.0 {
            last_print = t;
            let s = e.state();
            println!(
                "{t:6.2}s  A {:.2}s x{:.3}  B {:.2}s x{:.3} ({:?} BPM)  master {:.2} cue {:.2}  load {:.1}% (max {:.1}%)",
                s.decks[0].position, s.decks[0].rate, s.decks[1].position, s.decks[1].rate, s.decks[1].effective_bpm,
                s.levels.master[0], s.levels.cue[0], s.output.load * 100.0, s.output.load_max * 100.0
            );
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn find_long(ext: &str, min_s: f64, max_s: f64) -> Option<String> {
    let home = std::env::var("HOME").ok()?;
    let out = std::process::Command::new("find")
        .arg(format!("{home}/Music/Music/Media.localized"))
        .arg("-iname")
        .arg(format!("*.{ext}"))
        .output()
        .ok()?;
    for line in String::from_utf8_lossy(&out.stdout).lines().take(300) {
        // cheap duration probe with afinfo
        let o = std::process::Command::new("afinfo").arg(line).output().ok()?;
        let s = String::from_utf8_lossy(&o.stdout);
        if let Some(d) = s.lines().find(|l| l.starts_with("estimated duration:")) {
            let secs: f64 = d.split_whitespace().nth(2).and_then(|x| x.parse().ok()).unwrap_or(0.0);
            if secs >= min_s && secs <= max_s {
                return Some(line.to_string());
            }
        }
    }
    None
}

fn bench(mp3: Option<String>, aiff: Option<String>) {
    let sr = 48000;
    let mp3 = mp3.or_else(|| find_long("mp3", 330.0, 420.0)).expect("no ~6 min mp3");
    let aiff = aiff.or_else(|| find_long("aiff", 330.0, 420.0)).expect("no ~6 min aiff");
    let mut tracks = Vec::new();
    for p in [&mp3, &aiff] {
        let t0 = Instant::now();
        let d = decode_file(std::path::Path::new(p)).unwrap();
        let dec = t0.elapsed();
        let secs = d.samples.len() as f64 / 2.0 / d.sample_rate as f64;
        drop(d);
        let t1 = Instant::now();
        let t = load_track(std::path::Path::new(p), sr, Some(124.0)).unwrap();
        let full = t1.elapsed();
        println!("{p}\n  {secs:.0} s of audio: decode {dec:?}; decode + resample to {sr} + waveform + grid {full:?}; {:.0} MB in RAM", t.samples.len() as f64 * 4.0 / 1e6);
        stages(p);
        tracks.push(Arc::new(t));
    }
    // Offline render timing, both decks playing, keylock on, EQ and filter engaged.
    for keylock in [false, true] {
        let (mut core, mut h) = Core::new(sr);
        core.set_measure(false);
        for (d, t) in tracks.iter().enumerate() {
            h.send(Msg::Load { deck: d as u8, track: t.clone(), gen: d as u64 + 1 }).unwrap();
        }
        let mut buf = vec![0f32; 2 * 256];
        core.render(&mut buf);
        for d in 0..2u8 {
            for c in [
                Command::Seek { deck: d, seconds: 60.0 },
                Command::Keylock { deck: d, on: keylock },
                Command::Pitch { deck: d, value: 0.4 },
                Command::Eq { deck: d, band: EqBand::Low, value: 0.3 },
                Command::Filter { deck: d, value: 0.3 },
                Command::Pfl { deck: d, on: true },
                Command::Play { deck: d },
            ] {
                h.command(c).unwrap();
            }
        }
        let n = 4000; // ~21 s
        let mut times = Vec::with_capacity(n);
        for _ in 0..n {
            let t0 = Instant::now();
            core.render(&mut buf);
            times.push(t0.elapsed().as_secs_f64() * 1e6);
        }
        times.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mean = times.iter().sum::<f64>() / n as f64;
        let budget = 256.0 / sr as f64 * 1e6;
        println!(
            "render 256 frames, 2 decks, keylock {keylock}: mean {mean:.1} µs, p99 {:.1} µs, max {:.1} µs (budget {budget:.0} µs → {:.1}% CPU)",
            times[n * 99 / 100],
            times[n - 1],
            mean / budget * 100.0
        );
    }
}

fn midi() {
    let e = Engine::new(OutputConfig::default()).expect("engine");
    println!("ports: {:?}", e.midi_ports());
    match e.connect_midi(None) {
        Ok(()) => println!("connected"),
        Err(err) => println!("not connected: {err} (will keep looking)"),
    }
    let mut seen = 0usize;
    loop {
        let s = e.state();
        if s.midi.recent.len() != seen || seen == 50 {
            for m in s.midi.recent.iter().skip(seen.min(s.midi.recent.len())) {
                println!("{}  →  {}  {}", m.bytes, m.command.as_ref().map(|c| c.to_string()).unwrap_or("-".into()), m.note.clone().unwrap_or_default());
            }
            seen = s.midi.recent.len();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[allow(dead_code)]
fn stages(p: &str) {
    let t0 = Instant::now();
    let d = decode_file(std::path::Path::new(p)).unwrap();
    let t1 = Instant::now();
    let s = perform_engine::track::resample(d.samples, d.sample_rate, 48000).unwrap();
    let t2 = Instant::now();
    let _w = perform_engine::track::waveform(&s, 48000);
    let t3 = Instant::now();
    let _g = perform_engine::track::estimate_beat_offset(&s, 48000, 124.0);
    let t4 = Instant::now();
    println!("  decode {:?} resample {:?} waveform {:?} grid {:?}", t1 - t0, t2 - t1, t3 - t2, t4 - t3);
}

/// Offline: the same kind of transition as `play`, rendered straight to a 16-bit WAV (no device).
fn render_wav(a: &str, b: &str, out: &str) {
    let sr = 48000u32;
    let ta = Arc::new(load_track(std::path::Path::new(a), sr, Some(124.0)).unwrap());
    let tb = Arc::new(load_track(std::path::Path::new(b), sr, Some(126.0)).unwrap());
    let (mut core, mut h) = Core::new(sr);
    core.set_measure(false);
    h.send(Msg::Load { deck: 0, track: ta, gen: 1 }).unwrap();
    h.send(Msg::Load { deck: 1, track: tb, gen: 2 }).unwrap();
    let script: Vec<(f64, Command)> = vec![
        (0.0, Command::MasterVolume { value: 0.9 }),
        (0.0, Command::HeadphoneVolume { value: 0.9 }),
        (0.0, Command::CueMix { value: 1.0 }),
        (0.0, Command::Crossfader { value: 0.0 }),
        (0.0, Command::Seek { deck: 0, seconds: 30.0 }),
        (0.0, Command::Play { deck: 0 }),
        (2.0, Command::Seek { deck: 1, seconds: 30.0 }),
        (2.0, Command::Keylock { deck: 1, on: true }),
        (2.0, Command::Sync { deck: 1 }),
        (2.0, Command::Eq { deck: 1, band: EqBand::Low, value: 0.0 }),
        (2.0, Command::Play { deck: 1 }),
        (4.0, Command::Crossfader { value: 0.5 }),
        (8.0, Command::Eq { deck: 0, band: EqBand::Low, value: 0.0 }),
        (8.0, Command::Eq { deck: 1, band: EqBand::Low, value: 0.5 }),
        (10.0, Command::Filter { deck: 0, value: 0.2 }),
        (12.0, Command::Crossfader { value: 1.0 }),
        (13.0, Command::Loop { deck: 1, beats: 4.0 }),
        (17.0, Command::Loop { deck: 1, beats: 0.0 }),
        (20.0, Command::Pause { deck: 1 }),
    ];
    let total = 21.0;
    let block = 256usize;
    let mut buf = vec![0f32; 2 * block];
    let mut pcm: Vec<i16> = Vec::new();
    let mut t = 0.0;
    let mut i = 0;
    while t < total {
        while i < script.len() && script[i].0 <= t {
            h.command(script[i].1).unwrap();
            i += 1;
        }
        core.render(&mut buf);
        pcm.extend(buf.iter().map(|x| (x.clamp(-1.0, 1.0) * 32767.0) as i16));
        t += block as f64 / sr as f64;
    }
    let mut f = Vec::with_capacity(44 + pcm.len() * 2);
    let data_len = (pcm.len() * 2) as u32;
    f.extend_from_slice(b"RIFF");
    f.extend_from_slice(&(36 + data_len).to_le_bytes());
    f.extend_from_slice(b"WAVEfmt ");
    f.extend_from_slice(&16u32.to_le_bytes());
    f.extend_from_slice(&1u16.to_le_bytes());
    f.extend_from_slice(&2u16.to_le_bytes());
    f.extend_from_slice(&sr.to_le_bytes());
    f.extend_from_slice(&(sr * 4).to_le_bytes());
    f.extend_from_slice(&4u16.to_le_bytes());
    f.extend_from_slice(&16u16.to_le_bytes());
    f.extend_from_slice(b"data");
    f.extend_from_slice(&data_len.to_le_bytes());
    for s in pcm {
        f.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(out, f).unwrap();
    println!("wrote {out}");
}
