//! Accent markers on a synthetic track with known events (perform/ACCENTS.md).

use summit_analysis::accents::{self, Accents, GridInfo, Input};
use summit_analysis::PcmView;

use summit_analysis::accents::synth::{synth_accent_track as track, SYNTH_BPM as BPM, SYNTH_SR as SR};

const PERIOD: f64 = 0.5;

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
