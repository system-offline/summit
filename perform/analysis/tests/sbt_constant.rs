//! Constant-tempo regression fixtures for the Summit Beat Tracker: a plain constant track must
//! come out as one machine-tight tempo, on the beat, to a fraction of a millisecond.
//!
//! The audio is synthesised here (the recipes of `perform/beatlab/algo/constgen.py`): the
//! hand-made track that once came out `live_drifting` at 130.25 BPM (sine-sweep kick with almost
//! nothing above 1 kHz, sustained A-minor chord, off-beat noise hat), kick and click tracks at
//! 120 / 128 / 140 / 174 BPM starting on the first beat and with a pickup, and the kick track
//! with the off-beat hat four and eleven times its usual level. No neural model: the coarse
//! beats are the true beats as a 50 fps tracker reports them (20 ms grid, a frame of jitter on a
//! fifth of them), on the beat and - for the kick tracks - half a beat late, which is what Beat
//! This does on kick + off-beat hat.

use summit_analysis::sbt::{analyze_with_coarse_raw, Coarse, Params, SbtResult};

const SR: u32 = 44100;

struct Lcg(u64);

impl Lcg {
    /// Uniform in [0, 1).
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Kick on every beat from `t0` (sine sweep 150 -> 50 Hz), noise hat on the off-beats, chord.
/// `tail_bpm`: the original recipe scales the time since the beat by 60/125 whatever the tempo.
fn kick_track(bpm: f64, t0: f64, dur: f64, hat: f64, tail_bpm: f64) -> Vec<f32> {
    let sr = SR as f64;
    let two_pi = 2.0 * std::f64::consts::PI;
    let mut rng = Lcg(1);
    (0..(sr * dur) as usize)
        .map(|i| {
            let t = i as f64 / sr;
            let bt = (t - t0) * bpm / 60.0;
            let noise = rng.next() * 2.0 - 1.0;
            let mut v = [220.0, 261.63, 329.63].iter().map(|f| 0.06 * (two_pi * f * t).sin()).sum::<f64>() + 0.15 * (two_pi * 55.0 * t).sin();
            if bt >= 0.0 {
                let ph = (bt - bt.floor()) * 60.0 / tail_bpm;
                v += 0.7 * (two_pi * (50.0 + 100.0 * (-ph * 30.0).exp()) * ph).sin() * (-ph * 15.0).exp();
                let hp = ((bt + 0.5) - (bt + 0.5).floor()) * 60.0 / tail_bpm;
                if hp < 0.03 {
                    v += hat * noise;
                }
            }
            (v.clamp(-1.0, 1.0) * 30000.0).trunc() as f32 / 32768.0
        })
        .collect()
}

/// A 2 ms decaying 2.5 kHz click on every beat from `t0`, louder on the downbeats.
fn click_track(bpm: f64, t0: f64, dur: f64, first_downbeat: usize) -> Vec<f32> {
    let sr = SR as f64;
    let n = (sr * dur) as usize;
    let len = (0.002 * sr) as usize;
    let mut x = vec![0f64; n];
    let mut j = 0usize;
    loop {
        let s = ((t0 + j as f64 * 60.0 / bpm) * sr).round() as usize;
        if s + len >= n {
            break;
        }
        let amp = if (j + 4 - first_downbeat % 4) % 4 == 0 { 0.8 } else { 0.5 };
        for k in 0..len {
            x[s + k] += amp * (2.0 * std::f64::consts::PI * 2500.0 * k as f64 / sr).sin() * (-(k as f64) / (0.0005 * sr)).exp();
        }
        j += 1;
    }
    x.into_iter().map(|v| (v.clamp(-1.0, 1.0) * 30000.0).trunc() as f32 / 32768.0).collect()
}

fn truth(bpm: f64, t0: f64, dur: f64) -> Vec<f64> {
    (0..).map(|j| t0 + j as f64 * 60.0 / bpm).take_while(|&t| t < dur - 0.05).collect()
}

/// The true beats as a 50 fps tracker would report them, `off` beats late.
fn coarse(truth: &[f64], bpm: f64, first_downbeat: usize, off: f64, dur: f64) -> Coarse {
    let mut rng = Lcg(7);
    let beats: Vec<f64> = truth
        .iter()
        .map(|&t| t + off * 60.0 / bpm)
        .filter(|&t| t < dur - 0.05)
        .map(|t| {
            let (u, v) = (rng.next(), rng.next());
            let j = if u < 0.2 { if v < 0.5 { -0.02 } else { 0.02 } } else { 0.0 };
            ((t + j) / 0.02).round() * 0.02
        })
        .collect();
    let downbeats = beats.iter().enumerate().filter(|(k, _)| (k + 4 - first_downbeat % 4) % 4 == 0).map(|(_, &t)| t).collect();
    Coarse { beats, downbeats }
}

fn accept(name: &str, r: &SbtResult, bpm: f64, t0: f64, truth: &[f64]) {
    assert_eq!(r.klass, "machine_tight", "{name}: class (bpm {}, {} markers)", r.bpm, r.markers.len());
    assert!((r.bpm - bpm).abs() < 0.01, "{name}: bpm {}", r.bpm);
    assert_eq!(r.markers.len(), 1, "{name}: markers");
    assert_eq!(r.segments.len(), 1, "{name}: segments");
    let p = 60.0 / bpm;
    let worst = r.beats.iter().map(|&b| (b - (t0 + ((b - t0) / p).round() * p)).abs()).fold(0.0, f64::max) * 1000.0;
    assert!(worst <= 0.2, "{name}: a beat is {worst} ms off the true lattice");
    let missing = truth.iter().map(|&t| r.beats.iter().map(|&b| (b - t).abs()).fold(f64::INFINITY, f64::min)).fold(0.0, f64::max) * 1000.0;
    assert!(missing <= 0.2, "{name}: a true beat is {missing} ms from the nearest grid beat");
    // the static grid is the same grid
    assert_eq!(r.static_grid.beats.len(), r.beats.len(), "{name}: static beat count");
    let sd = r.static_grid.beats.iter().zip(&r.beats).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
    assert!(sd < 1e-9, "{name}: static grid differs by {sd} s");
    assert!((r.static_grid.bpm - bpm).abs() < 0.01, "{name}: static bpm {}", r.static_grid.bpm);
}

struct Fixture {
    name: String,
    bpm: f64,
    t0: f64,
    first_downbeat: usize,
    dur: f64,
    kick: bool,
    audio: Vec<f32>,
}

fn fixtures() -> Vec<Fixture> {
    let mut out = vec![Fixture { name: "bug128".into(), bpm: 128.0, t0: 0.25, first_downbeat: 0, dur: 170.0, kick: true, audio: kick_track(128.0, 0.25, 170.0, 0.08, 125.0) }];
    for bpm in [120.0, 128.0, 140.0, 174.0] {
        for (tag, t0, fd) in [("p0", 0.0, 0usize), ("pk", 0.37, 3)] {
            out.push(Fixture { name: format!("kick{bpm}_{tag}"), bpm, t0, first_downbeat: fd, dur: 90.0, kick: true, audio: kick_track(bpm, t0, 90.0, 0.08, bpm) });
            out.push(Fixture { name: format!("click{bpm}_{tag}"), bpm, t0, first_downbeat: fd, dur: 90.0, kick: false, audio: click_track(bpm, t0, 90.0, fd) });
        }
    }
    out.push(Fixture { name: "kick128_loudhat".into(), bpm: 128.0, t0: 0.37, first_downbeat: 3, dur: 90.0, kick: true, audio: kick_track(128.0, 0.37, 90.0, 0.3, 128.0) });
    out.push(Fixture { name: "kick128_hugehat".into(), bpm: 128.0, t0: 0.37, first_downbeat: 3, dur: 90.0, kick: true, audio: kick_track(128.0, 0.37, 90.0, 0.9, 128.0) });
    out
}

#[test]
fn constant_tracks_are_one_tight_tempo_on_the_beat() {
    for f in fixtures() {
        let tr = truth(f.bpm, f.t0, f.dur);
        let r = analyze_with_coarse_raw(&f.audio, SR, &coarse(&tr, f.bpm, f.first_downbeat, 0.0, f.dur), &Params::default());
        assert!(!r.kick_phase_shift, "{}: beats on the kick must stay", f.name);
        accept(&f.name, &r, f.bpm, f.t0, &tr);
    }
}

#[test]
fn a_coarse_tracker_on_the_off_beat_hat_is_moved_onto_the_kick() {
    for f in fixtures().into_iter().filter(|f| f.kick) {
        let tr = truth(f.bpm, f.t0, f.dur);
        let r = analyze_with_coarse_raw(&f.audio, SR, &coarse(&tr, f.bpm, f.first_downbeat, 0.5, f.dur), &Params::default());
        assert!(r.kick_phase_shift, "{}: not moved onto the kick", f.name);
        accept(&format!("{} (coarse on the off-beat)", f.name), &r, f.bpm, f.t0, &tr);
    }
}

#[cfg(feature = "core")]
#[test]
fn the_stored_row_of_a_constant_track_is_constant() {
    use summit_analysis::core_adapter::sbt_to_core;
    let f = fixtures().remove(0);
    let tr = truth(f.bpm, f.t0, f.dur);
    let r = analyze_with_coarse_raw(&f.audio, SR, &coarse(&tr, f.bpm, f.first_downbeat, 0.5, f.dur), &Params::default());
    let g = sbt_to_core(&r).expect("grid");
    assert!(g.markers.is_empty() && g.static_grid.is_none(), "constant row: {} markers, static {:?}", g.markers.len(), g.static_grid);
    assert!((g.bpm - 128.0).abs() < 0.01, "bpm {}", g.bpm);
    let p = 60.0 / 128.0;
    let off = (g.first_beat_ms / 1000.0 - f.t0) / p;
    assert!((off - off.round()).abs() * p * 1000.0 < 0.2, "first beat {} ms", g.first_beat_ms);
    assert!(g.confidence.unwrap() > 0.9);
}
