//! Stems dev harness (measurements for perform/STEMS.md). Files are only read; the cache goes to
//! SUMMIT_STEMS_CACHE (default ~/summit/data/cache/stems).
//!
//!   cargo run --release -p perform_stems --example stems -- prepare FILE...   separate, print timings
//!   cargo run --release -p perform_stems --example stems -- check FILE [RATE] stem sum / alignment check
//!   cargo run --release -p perform_stems --example stems -- cpu FILE          CPU per deck with stems

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use perform_engine::core::Core;
use perform_engine::stems::{StemAction, StemSet};
use perform_engine::track::load_track;
use perform_engine::Command;
use perform_stems::{Config, Service};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let svc = Service::start(Config::default());
    match args.first().map(|s| s.as_str()) {
        Some("prepare") => {
            for f in &args[1..] {
                let p = PathBuf::from(f);
                if let Err(e) = svc.remove(&p) {
                    eprintln!("remove: {e}");
                }
                let t0 = Instant::now();
                svc.prepare(&p, true).expect("prepare");
                loop {
                    std::thread::sleep(Duration::from_millis(50));
                    let s = svc.track_status(&p);
                    match s.state.as_str() {
                        "ready" => {
                            let m = s.meta.unwrap();
                            println!(
                                "{:.1}s track ({} Hz): total {:.2}s wall {:.2}s = decode {:.2}s + separate {:.2}s + encode {:.2}s; {:.1} MB; residual {} dB; levels {:?}",
                                m.duration, m.source_rate, m.total_ms / 1e3, t0.elapsed().as_secs_f64(), m.decode_ms / 1e3,
                                m.separate_ms / 1e3, m.encode_ms / 1e3, m.bytes as f64 / 1e6, m.residual_db, m.levels_db
                            );
                            break;
                        }
                        "error" => {
                            println!("error: {:?}", s.error);
                            break;
                        }
                        _ => {}
                    }
                }
            }
            println!("worker: {:?}", svc.status().worker);
        }
        Some("check") => {
            let p = PathBuf::from(&args[1]);
            let rate: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(48000);
            check(&svc, &p, rate);
        }
        Some("cpu") => cpu(&svc, Path::new(&args[1])),
        _ => eprintln!("usage: stems prepare FILE... | check FILE [RATE] | cpu FILE"),
    }
}

fn db(x: f64) -> f64 {
    10.0 * x.max(1e-30).log10()
}

/// Inst (= mix − vocals − drums − bass) should carry about Demucs' "other" + residual energy. If
/// the stems were misaligned with the deck's decode, inst would be loud (the subtraction fails).
fn check(svc: &Service, p: &Path, rate: u32) {
    let t0 = Instant::now();
    let track = load_track(p, rate, None).expect("load");
    let tl = t0.elapsed();
    let t1 = Instant::now();
    let set = svc.load_set(p, rate).expect("stems");
    let sl = t1.elapsed();
    let meta = svc.cached(p).unwrap();
    let n = track.frames.min(set.frames);
    let (mut em, mut ei, mut es) = (0f64, 0f64, [0f64; 3]);
    for i in 0..2 * n {
        let m = track.samples[i] as f64;
        let mut inst = m;
        for k in 0..3 {
            let v = set.data[k][i] as f64 * set.unit as f64;
            es[k] += v * v;
            inst -= v;
        }
        em += m * m;
        ei += inst * inst;
    }
    println!(
        "{} @ {rate} Hz: track {} frames, stems {} frames; load track {:.0} ms, stems {:.0} ms ({:.0} MB in memory)",
        p.display(), track.frames, set.frames, tl.as_secs_f64() * 1e3, sl.as_secs_f64() * 1e3, set.bytes() as f64 / 1e6
    );
    println!(
        "energy vs mix: vocals {:.1} dB, drums {:.1} dB, bass {:.1} dB, inst (derived) {:.1} dB; demucs other {:?} dB, residual {} dB",
        db(es[0] / em), db(es[1] / em), db(es[2] / em), db(ei / em), meta.levels_db.get("inst"), meta.residual_db
    );
    // Alignment: correlate inst with each stem at small lags; a misaligned stem shows up as
    // energy that a lag would cancel.
    for k in 0..3 {
        let mut best = (0i64, f64::MAX);
        for lag in -64i64..=64 {
            let mut e = 0f64;
            let mut i = 100_000usize;
            while i + 64 < n.min(2_000_000) {
                let j = (i as i64 + lag) as usize;
                let m = track.samples[2 * i] as f64;
                let mut r = m;
                for q in 0..3 {
                    let idx = if q == k { j } else { i };
                    r -= set.data[q][2 * idx] as f64 * set.unit as f64;
                }
                e += r * r;
                i += 7;
            }
            if e < best.1 {
                best = (lag, e);
            }
        }
        println!("  {}: best lag {} frames", ["vocals", "drums", "bass"][k], best.0);
    }
}

fn cpu(svc: &Service, p: &Path) {
    let rate = 48000;
    let track = Arc::new(load_track(p, rate, Some(124.0)).expect("load"));
    let set = Arc::new(svc.load_set(p, rate).expect("stems"));
    let bench = |label: &str, with_stems: bool, cmds: &[Command]| {
        let (mut core, mut h) = Core::new(rate);
        core.set_measure(false);
        h.send(perform_engine::core::Msg::Load { deck: 0, track: track.clone(), gen: 1 }).unwrap();
        let mut out = vec![0f32; 2 * 256];
        core.render(&mut out);
        if with_stems {
            h.send(perform_engine::core::Msg::Stems { deck: 0, gen: 1, set: set.clone() }).unwrap();
        }
        h.command(Command::Seek { deck: 0, seconds: 60.0 }).unwrap();
        for c in cmds {
            h.command(*c).unwrap();
        }
        h.command(Command::Play { deck: 0 }).unwrap();
        for _ in 0..50 {
            core.render(&mut out);
        }
        let blocks = 4000; // 256-frame blocks ≈ 21 s of audio
        let t0 = Instant::now();
        for b in 0..blocks {
            if cmds.iter().any(|c| matches!(c, Command::JogTouch { .. })) {
                let d = if (b / 40) % 2 == 0 { 6.0 } else { -6.0 };
                h.command(Command::Jog { deck: 0, delta: d, mode: perform_engine::JogMode::Scratch }).unwrap();
            }
            core.render(&mut out);
        }
        let dt = t0.elapsed().as_secs_f64();
        let audio = blocks as f64 * 256.0 / rate as f64;
        println!("{label:<44} {:.2} % of one core", 100.0 * dt / audio);
    };
    let mute = |s: usize| Command::Stem { deck: 0, stem: s as u8, action: StemAction::Off, level: None };
    bench("mix (no stems)", false, &[]);
    bench("stems attached, all on (= mix path)", true, &[]);
    bench("stems: vocals off", true, &[mute(0)]);
    bench("stems: vocals + bass off", true, &[mute(0), mute(2)]);
    bench("mix, +6% pitch (varispeed)", false, &[Command::Pitch { deck: 0, value: 0.75 }]);
    bench("stems vocals off, +6% pitch", true, &[mute(0), Command::Pitch { deck: 0, value: 0.75 }]);
    let kl = [Command::Keylock { deck: 0, on: true }, Command::Pitch { deck: 0, value: 0.75 }];
    bench("mix, keylock +6%", false, &kl);
    bench("stems vocals off, keylock +6%", true, &[kl[0], kl[1], mute(0)]);
    let sc = [Command::JogTouch { deck: 0, down: true }];
    bench("mix, scratching", false, &sc);
    bench("stems vocals+bass off, scratching", true, &[sc[0], mute(0), mute(2)]);
    let _ = StemSet::bytes;
}
