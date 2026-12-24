//! Sound audit, the parts the offline script can't reach (see fidelity/sound_audit.py):
//! stems (all on = the original? what a muted or soloed stem leaves behind) and automatic gain
//! (the loudness measure against the EBU Tech 3341 reference tones, and the gain it leads to).
//!
//!   cargo run --profile fasttest -p perform_engine --example stems_gain_audit
//!
//! Offline only: no audio device.

use std::sync::Arc;

use perform_engine::core::{Core, CoreHandle, Msg};
use perform_engine::stems::{StemAction, StemSet};
use perform_engine::{Command, Track};

const SR: u32 = 48000;

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}
fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|&v| v as f64 * v as f64).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

/// vocals, drums, bass, other: (mix, [v, d, b], other). `quiet`: scale of the vocal (a quiet tail).
fn synth(secs: f64, vocal: f32) -> (Vec<f32>, [Vec<f32>; 3], Vec<f32>) {
    let n = (secs * SR as f64) as usize;
    let (mut v, mut d, mut b, mut o) = (vec![0f32; 2 * n], vec![0f32; 2 * n], vec![0f32; 2 * n], vec![0f32; 2 * n]);
    let mut seed = 1u32;
    for i in 0..n {
        let t = i as f64 / SR as f64;
        let tp = 2.0 * std::f64::consts::PI * t;
        let vs = vocal * (0.6 * (tp * 440.0).sin() + 0.3 * (tp * 1320.0).sin()) as f32;
        let beat = (t * 128.0 / 60.0).fract() * 60.0 / 128.0;
        let ds = (0.5 * (-beat / 0.08).exp() * (tp * 60.0).sin()) as f32;
        let bs = 0.25 * (tp * 55.0).sin() as f32;
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let noise = (seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5;
        let os = 0.1 * (tp * 2200.0).sin() as f32 + 0.05 * noise;
        for c in 0..2 {
            v[2 * i + c] = vs;
            d[2 * i + c] = ds;
            b[2 * i + c] = bs * if c == 0 { 1.0 } else { 0.9 };
            o[2 * i + c] = os;
        }
    }
    let mix: Vec<f32> = (0..2 * n).map(|i| v[i] + d[i] + b[i] + o[i]).collect();
    (mix, [v, d, b], o)
}

fn rig(mix: &[f32], stems: Option<&[Vec<f32>; 3]>) -> (Core, CoreHandle) {
    let (mut core, mut h) = Core::new(SR);
    core.set_measure(false);
    for c in [Command::MasterVolume { value: 1.0 }, Command::HeadphoneVolume { value: 1.0 }, Command::CueMix { value: 1.0 }, Command::Crossfader { value: 0.5 }] {
        h.command(c).unwrap();
    }
    h.send(Msg::Load { deck: 0, track: Arc::new(Track::from_samples(mix.to_vec(), SR, None)), gen: 1 }).unwrap();
    let mut buf = vec![0f32; 512];
    core.render(&mut buf);
    if let Some(s) = stems {
        let set = Arc::new(StemSet::from_f32([&s[0], &s[1], &s[2]], SR, "audit"));
        perform_engine::stems::keep(&set);
        h.send(Msg::Stems { deck: 0, gen: 1, set }).unwrap();
    }
    for _ in 0..20 {
        core.render(&mut buf);
    }
    (core, h)
}

fn play(core: &mut Core, h: &mut CoreHandle, cmds: &[Command], secs: f64) -> Vec<f32> {
    for c in cmds {
        h.command(*c).unwrap();
    }
    h.command(Command::Seek { deck: 0, seconds: 1.0 }).unwrap();
    let mut warm = vec![0f32; 2 * 4800];
    core.render(&mut warm);
    h.command(Command::Seek { deck: 0, seconds: 1.0 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    let mut out = vec![0f32; 2 * (secs * SR as f64) as usize];
    for ch in out.chunks_mut(512) {
        core.render(ch);
    }
    out
}

fn stem(s: u8, action: StemAction) -> Command {
    Command::Stem { deck: 0, stem: s, action, level: None }
}

fn main() {
    println!("== stems ==");
    for (label, vocal) in [("vocal at -6 dBFS", 0.55f32), ("vocal at -60 dBFS (a quiet tail)", 0.0011), ("vocal at -80 dBFS", 0.00011)] {
        let (mix, st, _other) = synth(8.0, vocal);
        let (mut c0, mut h0) = rig(&mix, None);
        let plain = play(&mut c0, &mut h0, &[], 4.0);
        let (mut c1, mut h1) = rig(&mix, Some(&st));
        let all_on = play(&mut c1, &mut h1, &[], 4.0);
        let diff: Vec<f32> = plain.iter().zip(&all_on).map(|(a, b)| a - b).collect();
        let max = diff.iter().fold(0f32, |m, x| m.max(x.abs()));
        println!("{label}: all stems on vs no stems: max diff {max:e} ({})", if max == 0.0 { "bit exact" } else { "NOT bit exact" });
        // the source frames the render played: find by matching plain against the mix
        let off = (0..SR as usize * 2).find(|&o| (0..64).all(|i| mix[2 * o + i] == plain[4800 * 2 + i])).map(|o| o - 4800);
        let Some(off) = off else {
            println!("  (could not line the render up with the source)");
            continue;
        };
        let names = ["vocals", "drums", "bass"];
        for k in 0..3usize {
            // muted: ideal = mix - stem
            let (mut c, mut h) = rig(&mix, Some(&st));
            let y = play(&mut c, &mut h, &[stem(k as u8, StemAction::Off)], 4.0);
            let a = SR as usize; // skip the fade
            let err: Vec<f32> = (2 * a..y.len()).map(|i| y[i] - (mix[2 * off + i] - st[k][2 * off + i])).collect();
            let ideal: Vec<f32> = (2 * a..y.len()).map(|i| mix[2 * off + i] - st[k][2 * off + i]).collect();
            // solo: ideal = the stem
            let (mut c, mut h) = rig(&mix, Some(&st));
            let s = play(&mut c, &mut h, &[stem(k as u8, StemAction::Solo)], 4.0);
            let serr: Vec<f32> = (2 * a..s.len()).map(|i| s[i] - st[k][2 * off + i]).collect();
            let sideal: Vec<f32> = (2 * a..s.len()).map(|i| st[k][2 * off + i]).collect();
            println!(
                "  {:<7} muted: error {:7.1} dBFS ({:6.1} dB under what plays)   solo: error {:7.1} dBFS ({:6.1} dB under the stem)",
                names[k],
                db(rms(&err)),
                db(rms(&err) / rms(&ideal)),
                db(rms(&serr)),
                db(rms(&serr) / rms(&sideal).max(1e-12))
            );
        }
    }

    println!("== loudness measure (EBU Tech 3341 reference tones) and automatic gain ==");
    let tone = |dbfs: f64, secs: f64, sr: u32| -> Vec<f32> {
        let a = 10f64.powf(dbfs / 20.0);
        (0..(secs * sr as f64) as usize).flat_map(|i| {
            let v = (a * (2.0 * std::f64::consts::PI * 1000.0 * i as f64 / sr as f64).sin()) as f32;
            [v, v]
        }).collect()
    };
    for sr in [44100u32, 48000] {
        for (dbfs, want) in [(-23.0, -23.0), (-33.0, -33.0), (-6.0, -6.0)] {
            let l = summit_analysis::loudness::loudness(&tone(dbfs, 20.0, sr), 2, sr);
            println!("  1 kHz stereo sine {dbfs:6.1} dBFS at {sr}: {:.2} LUFS (should be {want:.1}, tolerance 0.1), true peak {:.2} dBTP (should be {dbfs:.1})", l.integrated_lufs, l.true_peak_db);
        }
    }
    println!("  target {} LUFS; the gain a track gets:", perform_engine::limiter::TARGET_LUFS);
    for (what, lufs, tp) in [
        ("modern loud master, -6 LUFS, peak +0.5 dBTP", -6.0, 0.5),
        ("club master, -9 LUFS, peak -0.3", -9.0, -0.3),
        ("at the target, -11 LUFS, peak -1", -11.0, -1.0),
        ("80s / dynamic master, -16 LUFS, peak -0.5", -16.0, -0.5),
        ("quiet vinyl rip, -20 LUFS, peak -6", -20.0, -6.0),
        ("quiet and peaky, -18 LUFS, peak -1", -18.0, -1.0),
    ] {
        let g = perform_engine::limiter::auto_gain_db(Some(lufs), Some(tp));
        println!("  {what:<46} gain {g:+5.1} dB -> plays at {:.1} LUFS ({:+.1} LU from the target)", lufs + g, lufs + g - perform_engine::limiter::TARGET_LUFS);
    }
}
