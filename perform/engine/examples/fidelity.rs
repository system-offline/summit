//! XDJ-AZ fidelity harness (perform/FIDELITY.md).
//!
//!   cargo run --release -p perform_engine --example fidelity -- render SCRIPT.json OUTDIR [--legacy]
//!       Deterministic offline render: OUTDIR/master.wav, deck_a.wav, deck_b.wav (32-bit float).
//!   cargo run --release -p perform_engine --example fidelity -- signals OUTDIR
//!       The test-signal set (44.1 kHz / 24-bit WAV) to put on the XDJ-AZ's USB stick.
//!   cargo run --release -p perform_engine --example fidelity -- bench
//!       Audio-thread CPU per deck: plain play, pitched play, keylock, scratch/backspin.

use std::path::Path;

use perform_engine::core::{Core, Msg};
use perform_engine::script::{self, Script, Signal};
use perform_engine::{Command, JogMode, Track};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(|s| s.as_str()) {
        Some("render") if args.len() >= 3 => {
            let text = std::fs::read_to_string(&args[1]).expect("read script");
            let mut s: Script = serde_json::from_str(&text).expect("parse script");
            if args.iter().any(|a| a == "--legacy") {
                s.legacy_resampler = true;
            }
            let out = Path::new(&args[2]);
            std::fs::create_dir_all(out).expect("mkdir");
            let r = script::render(&s).expect("render");
            script::write_wav_f32(&out.join("master.wav"), &r.master, r.sample_rate).unwrap();
            script::write_wav_f32(&out.join("deck_a.wav"), &r.decks[0], r.sample_rate).unwrap();
            script::write_wav_f32(&out.join("deck_b.wav"), &r.decks[1], r.sample_rate).unwrap();
            let mut csv = String::from("t,speed_a,speed_b\n");
            for (t, a, b) in &r.speed {
                csv.push_str(&format!("{t:.6},{a:.6},{b:.6}\n"));
            }
            std::fs::write(out.join("speed.csv"), csv).unwrap();
            println!(
                "rendered {:.2} s in {:.3} s CPU ({:.2}% of real time) → {}",
                s.duration,
                r.render_secs,
                100.0 * r.render_secs / s.duration,
                out.display()
            );
        }
        Some("signals") if args.len() >= 2 => signals(Path::new(&args[1])),
        Some("bench") => bench(),
        _ => eprintln!("usage: fidelity render SCRIPT.json OUTDIR [--legacy] | signals OUTDIR | bench"),
    }
}

/// The files the AZ plays during captures. Names sort in capture order.
fn signals(out: &Path) {
    std::fs::create_dir_all(out).unwrap();
    let sr = 44100;
    let set: Vec<(&str, Signal, Option<f64>)> = vec![
        ("01_sweep_20-20k_10s", Signal::Sweep { f0: 20.0, f1: 20000.0, secs: 10.0, amp: 0.5 }, None),
        ("02_tone_1k_60s", Signal::Tone { freq: 1000.0, secs: 60.0, amp: 0.5 }, None),
        ("03_tone_8k_60s", Signal::Tone { freq: 8000.0, secs: 60.0, amp: 0.5 }, None),
        ("04_saw_220_60s", Signal::Saw { freq: 220.0, secs: 60.0, amp: 0.4 }, None),
        ("05_clicks_120bpm_120s", Signal::Clicks { bpm: 120.0, secs: 120.0, amp: 0.7 }, Some(120.0)),
        ("06_noise_60s", Signal::Noise { secs: 60.0, amp: 0.3, seed: 1 }, None),
        // Repeated sweeps, so EQ/filter/FX captures always have a full sweep in them.
        ("07_sweep_loop_2s_x60", Signal::Sweep { f0: 20.0, f1: 20000.0, secs: 2.0, amp: 0.5 }, None),
    ];
    for (name, sig, _) in set {
        let mut s = script::synth(&sig, sr);
        if name.starts_with("07") {
            let one = s.clone();
            for _ in 1..60 {
                s.extend_from_slice(&one);
            }
        }
        let p = out.join(format!("{name}.wav"));
        script::write_wav_24(&p, &s, sr).unwrap();
        println!("{}", p.display());
    }
}

fn bench() {
    let sr = 44100;
    let secs = 20.0;
    let music = {
        // Broadband "music-like" source: saw + noise.
        let mut a = script::synth(&Signal::Saw { freq: 110.0, secs, amp: 0.3 }, sr);
        let n = script::synth(&Signal::Noise { secs, amp: 0.1, seed: 3 }, sr);
        for (x, y) in a.iter_mut().zip(n) {
            *x += y;
        }
        a
    };
    let run = |name: &str, legacy: bool, setup: &dyn Fn(&mut perform_engine::core::CoreHandle), per_block: &dyn Fn(&mut perform_engine::core::CoreHandle, usize)| {
        let (mut core, mut h) = Core::new(sr);
        core.set_measure(false);
        core.set_legacy_resampler(legacy);
        let t = std::sync::Arc::new(Track::from_samples(music.clone(), sr, Some(120.0)));
        h.send(Msg::Load { deck: 0, track: t, gen: 1 }).unwrap();
        let mut buf = vec![0f32; 2 * 256];
        core.render(&mut buf);
        setup(&mut h);
        let blocks = (5.0 * sr as f64 / 256.0) as usize;
        let mut times = Vec::with_capacity(blocks);
        for b in 0..blocks {
            per_block(&mut h, b);
            let t0 = std::time::Instant::now();
            core.render(&mut buf);
            times.push(t0.elapsed().as_secs_f64());
        }
        times.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        let budget = 256.0 / sr as f64;
        println!(
            "{name:<38} legacy={legacy:<5}  mean {:6.1} µs  p99 {:6.1} µs  = {:5.2}% of one core per deck",
            mean * 1e6,
            times[times.len() * 99 / 100] * 1e6,
            100.0 * mean / budget
        );
    };
    let play = |h: &mut perform_engine::core::CoreHandle| {
        h.command(Command::Play { deck: 0 }).unwrap();
    };
    for legacy in [true, false] {
        run("play 1× (bit-exact path)", legacy, &play, &|_, _| {});
        run("play +6.3% pitch", legacy, &|h| {
            play(h);
            h.command(Command::Pitch { deck: 0, value: 0.79 }).unwrap();
        }, &|_, _| {});
        run("scratch ±4× (baby scratch)", legacy, &|h| {
            play(h);
            h.command(Command::JogTouch { deck: 0, down: true }).unwrap();
        }, &|h, b| {
            let d = if (b / 20) % 2 == 0 { 6.0 } else { -6.0 };
            h.command(Command::Jog { deck: 0, delta: d, mode: JogMode::Scratch }).unwrap();
        });
        run("backspin −8× (worst case taps)", legacy, &|h| {
            play(h);
            h.command(Command::JogTouch { deck: 0, down: true }).unwrap();
        }, &|h, _| {
            h.command(Command::Jog { deck: 0, delta: -12.0, mode: JogMode::Scratch }).unwrap();
        });
    }
    run("keylock +6.3%", false, &|h| {
        play(h);
        h.command(Command::Keylock { deck: 0, on: true }).unwrap();
        h.command(Command::Pitch { deck: 0, value: 0.79 }).unwrap();
    }, &|_, _| {});
}
