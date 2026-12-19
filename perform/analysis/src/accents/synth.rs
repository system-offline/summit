//! A synthetic track with known accents (tests here, in the core adapter and in lighting).

pub const SYNTH_SR: u32 = 44100;
pub const SYNTH_BPM: f64 = 120.0;
const SR: u32 = SYNTH_SR;
const PERIOD: f64 = 60.0 / SYNTH_BPM;

struct Rng(u64);
impl Rng {
    fn f(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
    }
}

fn add(x: &mut [f32], at: f64, len: f64, mut f: impl FnMut(f64) -> f32) {
    let a = (at * SR as f64) as usize;
    let n = (len * SR as f64) as usize;
    for i in 0..n {
        if a + i < x.len() {
            x[a + i] += f(i as f64 / SR as f64);
        }
    }
}

fn kick(x: &mut [f32], at: f64) {
    add(x, at, 0.22, |t| {
        let f = 45.0 + 110.0 * (-t * 35.0).exp();
        (0.8 * (2.0 * std::f64::consts::PI * f * t).sin() * (-t * 14.0).exp()) as f32
    });
}

fn hat(x: &mut [f32], at: f64, r: &mut Rng) {
    // high-passed noise: difference of consecutive samples
    let mut prev = 0f32;
    add(x, at, 0.04, |t| {
        let n = r.f();
        let v = (n - prev) * 0.12 * (-t * 90.0).exp() as f32;
        prev = n;
        v
    });
}

/// A three-note saw chord, 130 ms, fast decay.
fn stab(x: &mut [f32], at: f64, root: f64) {
    add(x, at, 0.13, |t| {
        let mut v = 0.0;
        for m in [1.0, 1.26, 1.5] {
            let f = root * m;
            for h in 1..8 {
                v += (2.0 * std::f64::consts::PI * f * h as f64 * t).sin() / h as f64;
            }
        }
        (0.09 * v * (1.0 - (-t * 2000.0).exp()) * (-t * 9.0).exp() * if t > 0.11 { (0.13 - t) / 0.02 } else { 1.0 }) as f32
    });
}

/// Where the synthetic track's accents are (seconds).
#[derive(Clone, Debug)]
pub struct AccentTruth {
    pub stabs: Vec<f64>,
    pub gap: (f64, f64),
    pub boom: f64,
    pub riser_end: f64,
    pub roll_end: f64,
    pub sub_drop: f64,
    pub stutter: (f64, f64),
    pub crash: f64,
}

/// A test track with one of each implemented accent at a known time: 72 bars at 120 BPM (mono, 44.1 kHz,
/// first beat at 0), kick on every beat, hat on every off-beat, a soft pad; an off-beat stab on the "a" of
/// beat 2 in bars 4–15 and 20–27, a dead stop and a boom at bar 17, a riser into bar 24, a snare roll through
/// bar 31, a sub drop at bar 40, a stutter at bar 48 and a crash at bar 56.
pub fn synth_accent_track() -> (Vec<f32>, AccentTruth) {
    let bars = 72;
    let dur = bars as f64 * 4.0 * PERIOD + 1.0;
    let mut x = vec![0f32; (dur * SR as f64) as usize];
    let mut r = Rng(7);
    let bar = |b: usize| b as f64 * 4.0 * PERIOD;
    let gap = (bar(16) + 3.0 * PERIOD, bar(17));
    let stutter = (bar(48), bar(48) + 2.0 * PERIOD);
    let roll = (bar(31), bar(32));
    for beat in 0..bars * 4 {
        let t = beat as f64 * PERIOD;
        let in_gap = t >= gap.0 - 1e-6 && t < gap.1 - 1e-6;
        let in_stutter = t >= stutter.0 - 1e-6 && t < stutter.1 - 1e-6;
        if in_gap || in_stutter {
            continue;
        }
        if !(t >= roll.0 && t < roll.1) && !(t >= bar(40) && t < bar(41)) {
            kick(&mut x, t);
        }
        hat(&mut x, t + 0.5 * PERIOD, &mut r);
    }
    // a soft pad so the track is never silent outside the gap (and so stabs have company)
    for i in 0..x.len() {
        let t = i as f64 / SR as f64;
        if !(t >= gap.0 && t < gap.1) {
            x[i] += (0.06 * (2.0 * std::f64::consts::PI * 220.0 * t).sin() + 0.045 * (2.0 * std::f64::consts::PI * 331.0 * t).sin()) as f32;
        }
    }
    // the signature stab: the "a" of beat 2 (phase 0.75) in every bar from bar 4 to 15 and 20 to 27
    let mut stabs = vec![];
    for b in (4..16).chain(20..28) {
        let t = bar(b) + 1.75 * PERIOD;
        stab(&mut x, t, 349.2);
        stabs.push(t);
    }
    // boom after the gap
    let boom = gap.1;
    add(&mut x, boom, 1.5, |t| (0.7 * (2.0 * std::f64::consts::PI * 50.0 * t).sin() * (-t * 2.5).exp()) as f32);
    let mut rb = Rng(11);
    add(&mut x, boom, 0.8, |t| rb.f() * 0.25 * (-t * 6.0).exp() as f32);
    // riser: high-passed noise swelling over 8 beats into bar 24
    let riser_end = bar(24);
    let mut rr = Rng(13);
    let mut prev = 0f32;
    add(&mut x, riser_end - 8.0 * PERIOD, 8.0 * PERIOD, |t| {
        let n = rr.f();
        let v = (n - prev) * 0.3 * 10f64.powf(-2.0 + 2.0 * t / (8.0 * PERIOD)) as f32;
        prev = n;
        v
    });
    // snare roll: 16ths through bar 31
    let mut rs = Rng(17);
    let mut last = 0.0;
    for k in 0..16 {
        let t = roll.0 + k as f64 * PERIOD / 4.0;
        add(&mut x, t, 0.07, |u| rs.f() * 0.35 * (-u * 45.0).exp() as f32 + (0.2 * (2.0 * std::f64::consts::PI * 190.0 * u).sin() * (-u * 40.0).exp()) as f32);
        last = t;
    }
    // sub drop at bar 40: 130 → 38 Hz over 1.4 s
    let sub_drop = bar(40);
    let mut ph = 0.0f64;
    add(&mut x, sub_drop, 1.4, |t| {
        let f = 130.0 * (38.0f64 / 130.0).powf(t / 1.4);
        ph += 2.0 * std::f64::consts::PI * f / SR as f64;
        (0.6 * ph.sin() * (1.0 - (-t * 200.0).exp()) * if t > 1.3 { (1.4 - t) / 0.1 } else { 1.0 }) as f32
    });
    // stutter at bar 48: one 1/4-beat slice (a kick + a chord blip), 8 times
    for k in 0..8 {
        let t = stutter.0 + k as f64 * PERIOD / 4.0;
        add(&mut x, t, 0.1, |u| (0.6 * (2.0 * std::f64::consts::PI * 70.0 * u).sin() * (-u * 30.0).exp()) as f32);
        add(&mut x, t, 0.1, |u| (0.2 * ((2.0 * std::f64::consts::PI * 523.0 * u).sin() + (2.0 * std::f64::consts::PI * 784.0 * u).sin()) * (-u * 25.0).exp()) as f32);
    }
    // crash at bar 56
    let crash = bar(56);
    let mut rc = Rng(19);
    let (mut p1, mut p2) = (0f32, 0f32);
    add(&mut x, crash, 2.5, |t| {
        let n = rc.f();
        let v = (n - 2.0 * p1 + p2) * 0.2 * (-t * 1.6).exp() as f32;
        p2 = p1;
        p1 = n;
        v
    });
    (x, AccentTruth { stabs, gap, boom, riser_end, roll_end: last, sub_drop, stutter, crash })
}

