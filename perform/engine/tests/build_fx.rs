//! Build (fx/build.rs): as loud as the track all along, no clicks, and a drop that is the track itself on the beat.
use perform_engine::fx::{Build, BuildKind, Clock};
use std::f64::consts::PI;

const SR: u32 = 48000;
const BPM: f64 = 125.0;

fn clock(i: usize, sr: u32, locked: bool) -> Clock {
    let bpf = BPM / 60.0 / sr as f64;
    Clock { beat: if locked { i as f64 * bpf } else { f64::NAN }, bpf, bpm: BPM, locked }
}
struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}
/// A house loop: kick on the beat, hat between, bass line, chord, a little noise. `drums`: with what clicks by itself.
fn song(beats: usize, sr: u32, drums: bool) -> Vec<f32> {
    let per = 60.0 / BPM * sr as f64;
    let n = (beats as f64 * per) as usize;
    let mut r = Rng(0x1357_9BDF);
    let mut out = Vec::with_capacity(2 * n);
    let (mut ph, mut hz_) = (0.0f64, 0.0);
    for i in 0..n {
        let t = i as f64 / sr as f64;
        let beat = i as f64 / per;
        let b = beat.fract() * per / sr as f64;
        let h = (beat + 0.5).fract() * per / sr as f64;
        let hz = 48.0 + 160.0 * (-b / 0.02).exp();
        ph += 2.0 * PI * hz / sr as f64;
        if beat.fract() < hz_ {
            ph = 0.0;
        }
        hz_ = beat.fract();
        let kick = 0.55 * (-b / 0.12).exp() * ph.sin();
        let hat = 0.12 * (-h / 0.03).exp() * r.next() as f64;
        let bass = 0.16 * (2.0 * PI * 65.4 * t).sin();
        let chord: f64 = [261.6, 311.1, 392.0, 523.3, 1046.5, 2093.0].iter().enumerate().map(|(k, f)| 0.05 / (1.0 + 0.3 * k as f64) * (2.0 * PI * f * t).sin()).sum();
        let v = if drums { kick + hat } else { 0.0 } + bass + chord;
        out.extend([(v + 0.01 * (2.0 * PI * 700.0 * t).sin()) as f32, v as f32]);
    }
    out
}
/// Mean square of the K-weighted sound over a stretch, dB.
fn loud(x: &[f32], sr: u32) -> f32 {
    use perform_engine::dsp::Svf;
    let mut hp = Svf::new(38.0, 0.5, sr as f32);
    let mut sh = Svf::new(1680.0, 0.71, sr as f32);
    let mut e = 0f64;
    for f in x.chunks(2) {
        for c in 0..2 {
            let v = hp.tick(c, f[c]).high;
            let s = sh.tick(c, v);
            let v = v + 0.58 * s.high;
            e += (v * v) as f64;
        }
    }
    10.0 * (e / (x.len() / 2) as f64 + 1e-12).log10() as f32
}
fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0f32, |m, v| m.max(v.abs()))
}
fn at(beat: f64, sr: u32) -> usize {
    (beat * 60.0 / BPM * sr as f64) as usize
}
/// Run with the knob as `knob(beat)` says; `None` = the button.
fn run(kind: BuildKind, x: &[f32], sr: u32, block: usize, locked: bool, mut knob: impl FnMut(f64) -> Option<f64>) -> Vec<f32> {
    let mut b = Build::new(sr, 7);
    b.set_kind(kind);
    let mut y = x.to_vec();
    let mut i = 0;
    let mut was = Some(0.5);
    for c in y.chunks_mut(2 * block) {
        let n = c.len() / 2;
        let k = knob(i as f64 * BPM / 60.0 / sr as f64);
        if k != was {
            match k {
                Some(v) => b.set_value(v),
                None => b.release(),
            }
            was = k;
        }
        b.process(c, n, clock(i, sr, locked), locked, true);
        i += n;
    }
    y
}

#[test]
fn every_position_is_as_loud_as_the_track() {
    let x = song(40, SR, true);
    for kind in BuildKind::ALL {
        for side in [1.0, -1.0] {
            let mut line = String::new();
            let mut worst = 0f32;
            for k in 1..=10 {
                let v = 0.5 + side * (0.02 + 0.48 * k as f64 / 10.0);
                let y = run(kind, &x, SR, 256, true, |_| Some(v));
                let (a, b) = (2 * at(16.0, SR), 2 * at(40.0, SR));
                let d = loud(&y[a..b], SR) - loud(&x[a..b], SR);
                let p = 20.0 * (peak(&y[a..b]) / peak(&x[a..b])).log10();
                line += &format!(" {d:+.1}({p:+.0})");
                worst = worst.max(d.abs());
            }
            println!("[build] {} {}: loudness by knob, dB (peak):{line}", kind.name(), if side > 0.0 { "right" } else { "left" });
            assert!(worst < 2.2, "{} {side}: {worst} dB", kind.name());
        }
    }
}

/// Turned up over 16 beats: never a jump in loudness from one beat to the next beyond what the track does, never far off.
#[test]
fn nothing_jumps_on_the_way_up() {
    let x = song(24, SR, true);
    for kind in BuildKind::ALL {
        for side in [1.0, -1.0] {
            let y = run(kind, &x, SR, 128, true, |b| Some(0.5 + side * 0.5 * ((b - 4.0) / 16.0).clamp(0.0, 1.0)));
            let d: Vec<f32> = (4..23).map(|b| { let r = 2 * at(b as f64, SR)..2 * at(b as f64 + 1.0, SR); loud(&y[r.clone()], SR) - loud(&x[r], SR) }).collect();
            println!("[build] {} {side}: going up, by beat {d:.1?}", kind.name());
            assert!(d.iter().all(|v| v.abs() < 3.0), "{} {side}: {d:?}", kind.name());
        }
    }
}

#[test]
fn the_drop_is_the_track() {
    let x = song(24, SR, true);
    for kind in BuildKind::ALL {
        for (how, late) in [("button", 0.0), ("flick", 0.0), ("flick", 0.1)] {
            let y = run(kind, &x, SR, 200, true, |b| {
                if b < 4.0 { Some(0.5) }
                else if b < 15.4 + late { Some(0.5 + 0.5 * ((b - 4.0) / 11.0).min(1.0)) }
                else if how == "button" { None }
                else { Some((1.0 - (b - 15.4 - late) / 0.4 * 0.5).max(0.5)) } // home in under 200 ms
            });
            let drop = at(16.0, SR);
            let ms = SR as usize / 1000;
            // Still built just before.
            let before = 2 * (drop - 40 * ms)..2 * (drop - 14 * ms);
            let off: Vec<f32> = y[before.clone()].iter().zip(&x[before]).map(|(a, b)| a - b).collect();
            assert!(peak(&off) > 0.02, "{} let go early", kind.name());
            // The kick: what is not the track itself, in the 100 ms from 6 ms before the beat.
            let kick = 2 * (drop - 6 * ms)..2 * (drop + 100 * ms);
            let rest: Vec<f32> = y[kick.clone()].iter().zip(&x[kick.clone()]).map(|(a, b)| a - b).collect();
            let under = 20.0 * (peak(&rest).max(1e-9) / peak(&x[kick.clone()])).log10();
            let lvl = loud(&rest, SR) - loud(&x[kick], SR);
            let gone = (drop..x.len() / 2).rev().find(|&f| (y[2 * f] - x[2 * f]).abs() > 0.001).map_or(0.0, |f| (f - drop) as f64 / SR as f64 * BPM / 60.0);
            println!("[build] {} {how} {late}: over the first kick {under:.1} dB peak, {lvl:.1} dB loudness; tail over (-60) after {gone:.1} beats", kind.name());
            if matches!(kind, BuildKind::Roll | BuildKind::Pump) && under > -100.0 {
                // Its short room fades out within 20 ms.
                assert!(gone < 0.1, "{}: {gone}", kind.name());
            }
            assert!(under < -8.0 && lvl < -9.0, "{} {how}: {under} {lvl}", kind.name());
            assert!(gone < 8.0, "{}: tail {gone} beats", kind.name());
        }
    }
}

/// The largest 4th difference in smooth music: a click.
#[test]
fn no_clicks() {
    let x = song(24, SR, false);
    let click = |y: &[f32], a: usize, b: usize| {
        let l: Vec<f32> = y[2 * a..2 * b].iter().step_by(2).copied().collect();
        20.0 * l.windows(5).map(|w| ((w[0] + w[4] - 4.0 * (w[1] + w[3]) + 6.0 * w[2]) / 16.0).abs()).fold(1e-9, f32::max).log10()
    };
    let dry = click(&x, 0, x.len() / 2);
    for kind in [BuildKind::Echo, BuildKind::Roll, BuildKind::Pump, BuildKind::Lift] {
        // On, up, thrown about, off with the button without a grid beat near, on again.
        let y = run(kind, &x, SR, 128, true, |b| match b {
            b if b < 2.3 => Some(0.5),
            b if b < 10.0 => Some(0.5 + 0.35 * (b - 2.3) / 7.7),
            b if b < 11.0 => Some(1.0),
            b if b < 12.0 => Some(0.6),
            b if b < 13.0 => Some(0.95),
            b if b < 16.0 => None,
            b if b < 17.0 => Some(0.5),
            _ => Some(0.1),
        });
        let c = click(&y, 0, y.len() / 2);
        println!("[build] {}: click {c:.1} dB (track {dry:.1})", kind.name());
        // (Lift and Pump have noise in them, which is all clicks: only the rest can be held to this.)
        if matches!(kind, BuildKind::Echo | BuildKind::Roll) {
            assert!(c < -58.0, "{}: {c}", kind.name());
        }
    }
}

#[test]
fn off_is_off_and_letting_go_works_anywhere() {
    let x = song(16, SR, true);
    for kind in BuildKind::ALL {
        assert_eq!(run(kind, &x, SR, 256, true, |_| Some(0.51)), x, "off");
        // No grid: at once.
        let y = run(kind, &x, SR, 64, false, |b| if b < 6.0 { Some(0.9) } else { None });
        let r = 2 * at(6.06, SR)..2 * at(6.3, SR);
        let d: Vec<f32> = y[r.clone()].iter().zip(&x[r.clone()]).map(|(a, b)| a - b).collect();
        let l = loud(&d, SR) - loud(&x[r], SR);
        assert!(l < -8.0, "{}: {l}", kind.name());
        // Just after the beat: at once, too. And the knob, still turned, does nothing more.
        let y = run(kind, &x, SR, 64, true, |b| if b < 6.1 { Some(0.9) } else { None });
        let r = 2 * at(6.16, SR)..2 * at(6.4, SR);
        let d: Vec<f32> = y[r.clone()].iter().zip(&x[r.clone()]).map(|(a, b)| a - b).collect();
        assert!(loud(&d, SR) - loud(&x[r], SR) < -8.0, "{}", kind.name());
        let end = 2 * at(14.5, SR);
        let d: Vec<f32> = y[end..].iter().zip(&x[end..]).map(|(a, b)| a - b).collect();
        assert!(peak(&d) < 1e-3, "{}: {}", kind.name(), peak(&d));
        // The deck stops: it goes with it.
        let mut b = Build::new(SR, 7);
        b.set_kind(kind);
        b.set_value(1.0);
        let mut z = x.clone();
        for (i, c) in z.chunks_mut(2 * 256).enumerate() {
            let n = c.len() / 2;
            b.process(c, n, clock(i * 256, SR, true), true, i < 200);
        }
        assert!(!b.sounding() && z[2 * 256 * 1000..] == x[2 * 256 * 1000..], "{}", kind.name());
    }
}

#[test]
fn tame_and_cheap() {
    for sr in [44100, 48000, 96000] {
        let mut x = song(16, sr, true);
        x.iter_mut().for_each(|v| *v = (*v * 3.0).clamp(-1.0, 1.0));
        let mut b = Build::new(sr, 3);
        let mut r = Rng(99);
        let mut y = x.clone();
        let mut i = 0;
        for (k, c) in y.chunks_mut(2 * 333).enumerate() {
            let n = c.len() / 2;
            if k % 9 == 0 {
                b.set_value((r.next() as f64 * 0.7 + 0.5).clamp(0.0, 1.0));
            }
            if k % 31 == 0 {
                b.set_kind(BuildKind::ALL[k / 31 % 4]);
            }
            if k % 47 == 0 {
                b.release();
            }
            b.process(c, n, clock(i * if k % 100 > 90 { 3 } else { 1 }, sr, k % 200 < 150), true, k % 120 != 0);
            i += n;
        }
        println!("[build] {sr}: thrown about, peak {:.2}", peak(&y));
        assert!(peak(&y).is_finite() && peak(&y) < 4.0);
    }
    let x = song(40, SR, true);
    for kind in BuildKind::ALL {
        for v in [0.75, 1.0] {
            let t = std::time::Instant::now();
            std::hint::black_box(run(kind, &x, SR, 256, true, |_| Some(v)));
            println!("[cpu] build {} at {v}: {:.2} % of a core", kind.name(), t.elapsed().as_secs_f64() / (40.0 * 60.0 / BPM) * 100.0);
        }
    }
}
