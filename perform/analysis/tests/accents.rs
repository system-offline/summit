//! Accent markers on a synthetic track with known events (perform/ACCENTS.md).

use summit_analysis::accents::{self, Accents, GridInfo, Input};
use summit_analysis::PcmView;

const SR: u32 = 44100;
const BPM: f64 = 120.0;
const PERIOD: f64 = 0.5;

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

struct Truth {
    stabs: Vec<f64>,
    gap: (f64, f64),
    boom: f64,
    riser_end: f64,
    roll_end: f64,
    sub_drop: f64,
    stutter: (f64, f64),
    crash: f64,
}

/// 72 bars at 120 BPM: kick on every beat, hat on every off-beat, and one of each accent.
fn track() -> (Vec<f32>, Truth) {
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
    (x, Truth { stabs, gap, boom, riser_end, roll_end: last, sub_drop, stutter, crash })
}

fn run(x: &[f32]) -> Accents {
    let beats: Vec<f64> = (0..).map(|i| i as f64 * PERIOD).take_while(|&t| t < x.len() as f64 / SR as f64).collect();
    accents::analyse(&Input {
        pcm: PcmView { sample_rate: SR, channels: 1, samples: x },
        beats: &beats,
        downbeat: 0,
        beats_per_bar: 4,
        sections: &[(0.0, 60.0), (60.0, 200.0)],
        stems: None,
        grid: GridInfo { bpm: BPM, first_beat_ms: 0.0, beats_per_bar: 4, source: "active".into() },
    })
}

fn of<'a>(a: &'a Accents, kind: &str) -> Vec<&'a accents::Accent> {
    a.accents.iter().filter(|x| x.kind == kind).collect()
}

#[test]
fn finds_each_kind_on_the_synthetic_track() {
    let (x, tr) = track();
    let a = run(&x);
    let dump: Vec<String> = a.accents.iter().map(|x| format!("{:.3} {} ph {:.2} conf {:.2} {:?}", x.t_ms / 1000.0, x.kind, x.beat_phase, x.confidence, x.group)).collect();
    let dump = dump.join("\n");

    // --- off-beat stabs: every one found within 15 ms, off-beat at phase 0.75, all in one group
    let stabs = of(&a, "synth_stab");
    let mut groups = std::collections::BTreeSet::new();
    for &t in &tr.stabs {
        let m = stabs.iter().find(|s| (s.t_ms / 1000.0 - t).abs() < 0.015).unwrap_or_else(|| panic!("stab at {t} missing\n{dump}"));
        assert!(m.offbeat && (m.beat_phase - 0.75).abs() < 0.04, "stab at {t}: phase {}", m.beat_phase);
        assert!(m.confidence >= 0.6, "stab at {t}: confidence {}", m.confidence);
        assert_eq!(m.band, "mid");
        groups.insert(m.group.clone());
    }
    assert_eq!(groups.len(), 1, "the repeats are one group: {groups:?}");
    assert!(groups.iter().next().unwrap().is_some());
    assert!(stabs.len() <= tr.stabs.len() + 2, "{} stabs for {} real ones\n{dump}", stabs.len(), tr.stabs.len());
    let sig = &a.summary.signature[0];
    assert_eq!((sig.kind.as_str(), sig.count >= tr.stabs.len(), sig.label.as_str()), ("synth_stab", true, "off-beat synth stab"));
    assert_eq!(sig.bar_pattern, ".......x........");
    assert!(a.summary.line.starts_with("Signature: off-beat synth stab ×"), "{}", a.summary.line);
    // section index from the given sections
    assert_eq!(stabs[0].section_idx, 0);

    let one = |kind: &str, t: f64, tol: f64| {
        let v = of(&a, kind);
        let m = v.iter().find(|e| (e.t_ms / 1000.0 - t).abs() <= tol).unwrap_or_else(|| panic!("{kind} at {t} missing\n{dump}"));
        assert!(v.len() <= 2, "{} × {kind}\n{dump}", v.len());
        (*m).clone()
    };
    // the gap starts once the last hit has died away (before the missing beat) and ends on the return
    let gap = one("silence_gap", tr.gap.0, 0.25);
    assert!(((gap.t_ms + gap.dur_ms) / 1000.0 - tr.gap.1).abs() < 0.06, "gap {gap:?}");
    one("impact", tr.boom, 0.04);
    let riser = one("riser_peak", tr.riser_end, 0.06);
    assert!(riser.lead_ms.unwrap() >= 1500.0, "{riser:?}");
    let roll = one("snare_roll_end", tr.roll_end, 0.04);
    assert!(roll.lead_ms.unwrap() >= 1200.0, "{roll:?}");
    let sub = one("sub_drop", tr.sub_drop, 0.25);
    assert_eq!(sub.band, "sub");
    let st = one("stutter", tr.stutter.0, 0.08);
    assert!((st.dur_ms / 1000.0 - (tr.stutter.1 - tr.stutter.0)).abs() < 0.2, "{st:?}");
    one("crash", tr.crash, 0.04);
    assert!(a.elapsed_ms < 1000.0);
}

#[test]
fn phase_follows_the_grid_on_rederive() {
    let (x, _) = track();
    let mut a = run(&x);
    // the same accents against a grid shifted by a quarter beat: the stab is now on phase 0.5
    let beats: Vec<f64> = (0..400).map(|i| 0.125 + i as f64 * PERIOD).collect();
    accents::derive(&mut a.accents, &accents::Beats { t: &beats, downbeat: 0, bpb: 4 }, &[]);
    let s = a.accents.iter().find(|x| x.kind == "synth_stab").unwrap();
    assert!((s.beat_phase - 0.5).abs() < 0.04 && s.offbeat && s.section_idx == -1);
}

#[test]
fn json_round_trip_and_taxonomy() {
    let (x, _) = track();
    let a = run(&x);
    let back: Accents = serde_json::from_slice(&serde_json::to_vec(&a).unwrap()).unwrap();
    assert_eq!(a, back);
    let t = accents::taxonomy();
    assert!(t.len() >= 25 && t.iter().filter(|k| k.implemented).count() >= 8);
    // every emitted kind is in the taxonomy and marked implemented
    for acc in &a.accents {
        assert!(t.iter().any(|k| k.kind == acc.kind && k.implemented), "{}", acc.kind);
    }
    assert_eq!(accents::group::letter(0), "A");
    assert_eq!(accents::group::letter(26), "AA");
}

#[test]
fn silence_and_short_input_are_fine() {
    let a = run(&vec![0f32; SR as usize * 20]);
    assert!(a.accents.is_empty());
    assert_eq!(a.summary.line, "No accents found");
    let b = run(&vec![0f32; 1000]);
    assert!(b.accents.is_empty());
}
