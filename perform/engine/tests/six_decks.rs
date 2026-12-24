//! Six decks at once: the file's samples come out exactly, the sum is exact below the limiter, and no
//! transport or mixer action done on all six in one buffer clicks (effects: fx_switch_clicks.rs).
mod common;
use common::*;
use perform_engine::core::{Core, CoreHandle, Msg};
use perform_engine::stems::{StemAction, StemSet};
use perform_engine::Command as C;
use std::sync::Arc;

fn dbv(x: f64) -> f64 {
    20.0 * x.max(1e-15).log10()
}

fn noise(secs_: f64, amp: f32, mut s: u32) -> Vec<f32> {
    (0..2 * secs(secs_)).map(|_| {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        // 24-bit values, as a file has.
        ((s as i32 as f32 / 2147483648.0) * amp * 8388608.0).round() / 8388608.0
    }).collect()
}

fn six(tracks: &[Vec<f32>], bpm: Option<f64>, limiter: bool) -> (Core, CoreHandle) {
    let (mut c, mut h) = core();
    c.set_output_limiter(limiter);
    unity_mixer(&mut h);
    for (d, t) in tracks.iter().enumerate() {
        load(&mut h, d as u8, t.clone(), bpm);
        h.command(C::Volume { deck: d as u8, value: 1.0 }).unwrap();
        h.command(C::Keylock { deck: d as u8, on: false }).unwrap();
    }
    render(&mut c, 4096 * 4);
    (c, h)
}

#[test]
fn unity_and_sum_are_exact() {
    for lim in [false, true] {
        let tracks: Vec<Vec<f32>> = (0..6).map(|d| noise(2.0, 0.12, 77 + d)).collect();
        for n in [1usize, 6] {
            let (mut c, mut h) = six(&tracks[..n], None, lim);
            for d in 0..n {
                h.command(C::Play { deck: d as u8 }).unwrap();
            }
            let y = render(&mut c, secs(1.0));
            let dl = c.output_delay();
            let (mut worst, mut differ) = (0f64, 0);
            for i in secs(0.1)..secs(0.9) {
                for ch in 0..2 {
                    let want: f64 = tracks[..n].iter().map(|t| t[2 * i + ch] as f64).sum();
                    let e = (y[2 * (i + dl) + ch] as f64 - want).abs();
                    worst = worst.max(e);
                    differ += (e != 0.0) as usize;
                }
            }
            println!("[sum] {n} deck(s), limiter {lim}: worst error {:.1} dBFS, {differ} samples differ", dbv(worst));
            assert!(worst < 1e-6);
            if n == 1 {
                assert_eq!(differ, 0);
            }
        }
    }
}

/// Click level around an action: the output's peak above ~10 kHz (4th difference / 16), dBFS.
fn hf(y: &[f32]) -> f64 {
    let mut m = 0f64;
    for c in 0..2 {
        let v: Vec<f64> = y.iter().skip(c).step_by(2).map(|&x| x as f64).collect();
        for w in v.windows(5) {
            m = m.max((w[0] - 4.0 * w[1] + 6.0 * w[2] - 4.0 * w[3] + w[4]).abs() / 16.0);
        }
    }
    dbv(m)
}

#[test]
fn six_at_once_do_not_click() {
    type Act = (&'static str, bool, Vec<fn(u8) -> C>);
    let sync = |d: u8| C::SyncMode { deck: d, on: d != 0 };
    let acts: Vec<Act> = vec![
        ("pause", true, vec![|d| C::Pause { deck: d }]),
        ("play", false, vec![|d| C::Play { deck: d }]),
        ("cue", true, vec![|d| C::Cue { deck: d, down: true }]),
        ("seek", true, vec![|d| C::Seek { deck: d, seconds: 2.013 }]),
        ("beat jump", true, vec![|d| C::BeatJump { deck: d, beats: 4.0 }]),
        ("loop 1/4", true, vec![|d| C::Loop { deck: d, beats: 0.25 }]),
        ("loop 1/32", true, vec![|d| C::Loop { deck: d, beats: 0.03125 }]),
        ("stem mute", true, vec![|d| C::Stem { deck: d, stem: 0, action: StemAction::Off, level: None }]),
        ("stem solo", true, vec![|d| C::Stem { deck: d, stem: 1, action: StemAction::Solo, level: None }]),
        ("key lock on", true, vec![|d| C::Keylock { deck: d, on: true }]),
        ("key lock off", true, vec![|d| C::Keylock { deck: d, on: false }]),
        ("pitch step", true, vec![|d| C::Pitch { deck: d, value: 0.5 }]),
        ("sync", true, vec![sync]),
        ("eq", true, vec![|d| C::Eq { deck: d, band: perform_engine::EqBand::Low, value: 0.0 }]),
        ("filter", true, vec![|d| C::Filter { deck: d, value: 0.3 }]),
        ("reverse", true, vec![|d| C::Reverse { deck: d, on: true }]),
        ("trim", true, vec![|d| C::Trim { deck: d, db: 6.0, knob: false }]),
        ("eject", true, vec![|d| C::Eject { deck: d }]),
        ("jog touch", true, vec![|d| C::JogTouch { deck: d, down: true }]),
        ("volume", true, vec![|d| C::Volume { deck: d, value: 0.0 }]),
    ];
    let mut bad = vec![];
    for kl in [false, true] {
        for (name, playing, cmds) in &acts {
            let tones: Vec<Vec<f32>> = (0..6).map(|d| sine(61.0 + 23.7 * d as f64, 8.0, 0.14)).collect();
            let (mut c, mut h) = six(&tones, Some(120.0), false);
            for d in 0..6u8 {
                let t = &tones[d as usize];
                let part = |g: f32| t.iter().map(|x| x * g).collect::<Vec<_>>();
                let set = Arc::new(StemSet::from_f32([&part(0.4), &part(0.3), &part(0.2)], SR, "synth"));
                h.send(Msg::Stems { deck: d, gen: d as u64 + 1, set }).unwrap();
                h.command(C::Keylock { deck: d, on: kl != (*name == "key lock on") && *name != "key lock on" || *name == "key lock off" }).unwrap();
                h.command(C::Seek { deck: d, seconds: 0.31 + 0.017 * d as f64 }).unwrap();
                if *playing {
                    h.command(C::Play { deck: d }).unwrap();
                }
            }
            let mut y = render(&mut c, 256 * 200);
            let base = hf(&y[2 * 256 * 100..]);
            for mk in cmds {
                for d in 0..6 {
                    h.command(mk(d)).unwrap();
                }
            }
            y = render(&mut c, 256 * 100);
            if hf(&y) > -75.0 {
                bad.push((*name, kl, hf(&y)));
            }
            println!("[click] key lock {kl:5} {name:12} before {base:6.1} dBFS, during {:6.1} dBFS", hf(&y));
        }
    }
    assert!(bad.is_empty(), "{bad:.1?}");
}

/// Six decks from quiet to 14 dB over: up to the ceiling the limited master is the sum itself, and the
/// soft clip behind the limiter (from 0.9 up) never has a sample to bend, on the phones or the split master.
#[test]
fn the_soft_clip_rests_behind_the_limiter() {
    for amp in [0.1f32, 0.145, 0.25, 0.4, 0.8] {
        let tracks: Vec<Vec<f32>> = [55.0, 131.0, 329.6, 880.0, 2217.0, 5919.0].iter().map(|&f| sine(f, 4.0, amp)).collect();
        let (mut c, mut h) = six(&tracks, None, true);
        (0..6).for_each(|d| h.command(C::Play { deck: d }).unwrap());
        let mut phones = vec![0f32; 2 * secs(3.0)];
        let mut master = phones.clone();
        for (p, m) in phones.chunks_mut(512).zip(master.chunks_mut(512)) {
            c.render_split(p, m);
        }
        let peak = master.iter().chain(&phones).fold(0f32, |m, x| m.max(x.abs()));
        println!("[sum] six tones, {:+.1} dBFS together: out peaks at {:.2} dBFS", 20.0 * (6.0 * amp).log10(), 20.0 * peak.log10());
        assert!(peak < 0.9, "the soft clip works at {peak}");
        assert_eq!(phones, master);
        if 6.0 * amp < 0.8709 {
            let dl = c.output_delay();
            for i in secs(0.1)..secs(2.9) {
                let want: f64 = tracks.iter().map(|t| t[2 * i] as f64).sum();
                assert!((master[2 * (i + dl)] as f64 - want).abs() < 1e-6, "frame {i}");
            }
        }
    }
}
