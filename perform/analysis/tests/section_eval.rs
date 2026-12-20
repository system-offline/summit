//! The section scorer on hand-made cases (perform/SECTIONS_EVAL.md).
use summit_analysis::section_eval::*;

fn truth() -> TruthTrack {
    // 120 BPM: a beat is 500 ms, a bar 2 s. intro 0-8, build 8-16, drop 16-32, breakdown 32-40, drop 40-56
    let bars: Vec<f64> = (0..56).map(|b| b as f64 * 2000.0).collect();
    let sec = |bar: i64, label: &str, c: LClass| TruthSection { start_ms: bar as f64 * 2000.0, start_bar: bar, label: label.into(), lclass: c, alt: None, uncertain: false, note: String::new(), must_hit: false };
    TruthTrack {
        id: 1,
        uid: "t".into(),
        title: "t".into(),
        artist: "a".into(),
        genre: String::new(),
        group: "house".into(),
        path: String::new(),
        duration_ms: 112_000.0,
        grid: TruthGrid { source: "test".into(), bpm: 120.0, first_downbeat_ms: 0.0, markers: vec![] },
        bars_ms: bars,
        sections: vec![sec(0, "intro", LClass::Groove), sec(8, "build", LClass::Build), sec(16, "drop", LClass::Peak), sec(32, "breakdown", LClass::Low), sec(40, "drop", LClass::Peak)],
        end_ms: 112_000.0,
        events: vec![],
        vocal_spans_ms: vec![],
        confidence: "high".into(),
        evidence: String::new(),
        version_group: String::new(),
        labelled_by: "test".into(),
    }
}

#[test]
fn the_truth_scores_perfectly() {
    let t = truth();
    let s = score_track(&t, &truth_as_pred(&t));
    assert_eq!(s.hit_1beat.f1, 1.0);
    assert_eq!(s.peak_hit_1beat, 1.0);
    assert!(s.cost_s == 0.0 && s.acc4 == 1.0 && s.over_seg == 0.0 && s.under_seg == 0.0);
}

#[test]
fn a_drop_one_bar_late_is_a_miss_at_a_beat_and_a_hit_at_a_bar() {
    let t = truth();
    let mut p = truth_as_pred(&t);
    p[2].start_ms += 2000.0; // the first drop, one bar (4 beats) late
    p[1].end_ms += 2000.0;
    let s = score_track(&t, &p);
    assert!(s.hit_1beat.recall < 1.0 && s.hit_half_bar.recall < 1.0);
    assert_eq!(s.hit_1bar.recall, 1.0);
    assert_eq!(s.peak_hit_1beat, 0.5);
    assert!(s.peak_offsets_beats.contains(&4.0), "{:?}", s.peak_offsets_beats);
    // two seconds of build lit during the drop: the worst kind, weight 1
    assert!((s.build_in_peak_s - 2.0).abs() < 0.11, "{}", s.build_in_peak_s);
    assert!((s.cost_s - 2.0).abs() < 0.11);
}

#[test]
fn a_drop_lit_during_the_breakdown_is_counted() {
    let t = truth();
    let mut p = truth_as_pred(&t);
    p[3].lclass = LClass::Peak;
    let s = score_track(&t, &p);
    assert!((s.peak_in_low_s - 16.0).abs() < 0.11);
    assert!(s.acc3 < 0.9);
}

#[test]
fn uncertain_boundaries_and_second_classes_are_free() {
    let mut t = truth();
    t.sections[3].uncertain = true;
    t.sections[0].alt = Some(LClass::Low);
    let mut p = truth_as_pred(&t);
    p[0].lclass = LClass::Low;
    let merged: Vec<PredSection> = vec![p[0].clone(), p[1].clone(), PredSection { start_ms: p[2].start_ms, end_ms: p[4].start_ms, label: "drop".into(), lclass: LClass::Peak }, p[4].clone()];
    let s = score_track(&t, &merged);
    assert_eq!(s.hit_1beat.recall, 1.0, "an uncertain boundary is not required");
    assert_eq!(s.wrong_s as i64, 16, "only the breakdown lit as a drop is wrong");
}

#[test]
fn over_and_under_segmentation() {
    let t = truth();
    let p = truth_as_pred(&t);
    // every section cut in two
    let mut over = Vec::new();
    for s in &p {
        let mid = (s.start_ms + s.end_ms) / 2.0;
        over.push(PredSection { end_ms: mid, ..s.clone() });
        over.push(PredSection { start_ms: mid, ..s.clone() });
    }
    let so = score_track(&t, &over);
    assert!(so.over_seg > 0.4 && so.under_seg == 0.0 && so.seg_ratio > 1.5);
    let under = vec![PredSection::new(0.0, 112_000.0, "verse")];
    let su = score_track(&t, &under);
    assert!(su.under_seg == 1.0 && su.seg_ratio < 0.3);
}

#[test]
fn form_check_flags_an_unresolved_build_and_odd_lengths() {
    let t = truth();
    let ok = check_form(&truth_as_pred(&t), &t.bars_ms, 120.0);
    let mut p = truth_as_pred(&t);
    p[2].lclass = LClass::Groove; // the build now leads nowhere
    p[3].start_ms += 2000.0; // and a 17-bar section
    p[2].end_ms += 2000.0;
    let bad = check_form(&p, &t.bars_ms, 120.0);
    assert!(ok.score > bad.score, "{} vs {}", ok.score, bad.score);
    assert!(bad.flags.iter().any(|f| f.contains("build does not lead")));
}

/// A synthetic "track": quiet bars and loud bars with different spectra, on a 120 BPM grid.
fn synth(loud: &dyn Fn(usize) -> bool, bars: usize) -> Vec<f32> {
    let sr = 22_050usize;
    let mut out = Vec::with_capacity(bars * 2 * sr);
    for b in 0..bars {
        for i in 0..2 * sr {
            let t = i as f32 / sr as f32;
            let x = if loud(b) { 0.5 * (2.0 * std::f32::consts::PI * 60.0 * t).sin() + 0.3 * (2.0 * std::f32::consts::PI * 880.0 * t).sin() } else { 0.05 * (2.0 * std::f32::consts::PI * 440.0 * t).sin() };
            out.push(x);
        }
    }
    out
}

#[test]
fn energy_and_repetition_checks_see_a_late_drop() {
    let t = truth();
    let loud = |b: usize| (16..32).contains(&b) || b >= 40;
    let pcm = synth(&loud, 56);
    let f = bar_features(&pcm, 1, 22_050, &t.bars_ms);
    assert!(f.loud_db[20] > f.loud_db[4] + 10.0);
    let good = truth_as_pred(&t);
    let mut late = good.clone();
    late[2].start_ms += 2000.0;
    late[1].end_ms += 2000.0;
    late[4].start_ms += 2000.0;
    late[3].end_ms += 2000.0;
    assert!(check_energy(&good, &f).score > check_energy(&late, &f).score);
    assert!(check_repetition(&good, &f).score > check_repetition(&late, &f).score);
    assert!(check_energy(&late, &f).flags.iter().any(|x| x.contains("-1 bar")));
}

#[test]
fn stability_maps_perturbed_times_back() {
    let t = truth();
    let pcm = synth(&|b| b >= 16, 56);
    let p = perturb(Perturb::TrimBar, &pcm, 1, 22_050, 120.0, 0.0);
    assert!((p.shift_ms - 2000.0).abs() < 1.0 && p.samples.len() == pcm.len() - 2 * 22_050);
    let q = perturb(Perturb::Speed, &pcm, 1, 22_050, 120.0, 0.0);
    assert!((q.bpm - 122.4).abs() < 1e-9);
    // a boundary found at 31 372.5 ms in the 2 % faster audio is 32 000 ms in the original
    let back = map_times(&[PredSection::new(0.0, 32_000.0 / 1.02, "intro"), PredSection::new(32_000.0 / 1.02, 100_000.0, "drop")], q.scale, q.shift_ms);
    let a = agreement(&truth_as_pred(&t)[..3].to_vec(), &back, 500.0);
    assert!((back[1].start_ms - 32_000.0).abs() < 1e-6);
    assert!(a.f1_1beat > 0.6);
}

#[test]
fn versions_align_an_extended_mix_to_its_edit() {
    // every section has its own pitch, so the alignment is unambiguous; the edit = the extended mix
    // without its first 8 bars
    let sr = 22_050usize;
    let freq = |b: usize| match b {
        0..=7 => 330.0f32,
        8..=15 => 494.0,
        16..=31 => 660.0,
        32..=39 => 220.0,
        _ => 880.0,
    };
    let mut ext = Vec::new();
    for b in 0..56 {
        for i in 0..2 * sr {
            let t = i as f32 / sr as f32;
            let amp = if (16..32).contains(&b) || b >= 40 { 0.5 } else { 0.1 };
            ext.push(amp * (2.0 * std::f32::consts::PI * freq(b) * t).sin() + 0.02 * (2.0 * std::f32::consts::PI * (100.0 + 7.0 * (b % 4) as f32) * t).sin());
        }
    }
    let edit = ext[8 * 2 * sr..].to_vec();
    let bars_e: Vec<f64> = (0..56).map(|b| b as f64 * 2000.0).collect();
    let bars_s: Vec<f64> = (0..48).map(|b| b as f64 * 2000.0).collect();
    let (fe, fs) = (bar_features(&ext, 1, 22_050, &bars_e), bar_features(&edit, 1, 22_050, &bars_s));
    let t = truth();
    let pe = truth_as_pred(&t);
    let ps: Vec<PredSection> = pe.iter().skip(1).map(|s| PredSection { start_ms: s.start_ms - 16_000.0, end_ms: s.end_ms - 16_000.0, ..s.clone() }).collect();
    let v = check_versions(&pe, &fe, &ps, &fs, 0.55);
    assert!(v.coverage > 0.5 && v.n_boundaries >= 3, "{v:?}");
    assert!(v.class_agree > 0.8 && v.boundary_agree == 1.0, "{v:?}");
    // the edit's analysis two bars late: the two versions no longer agree
    let late: Vec<PredSection> = ps.iter().map(|s| PredSection { start_ms: s.start_ms + 4000.0, end_ms: s.end_ms + 4000.0, ..s.clone() }).collect();
    let w = check_versions(&pe, &fe, &late, &fs, 0.55);
    assert!(w.boundary_agree < 0.5 && w.class_agree < v.class_agree, "{v:?} {w:?}");
}

#[test]
fn every_truth_file_parses_and_is_consistent() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("eval/sections_truth");
    let mut n = 0;
    for e in std::fs::read_dir(&dir).unwrap().flatten() {
        let p = e.path();
        if p.extension().map(|x| x != "json").unwrap_or(true) || p.file_name().unwrap() == "index.json" {
            continue;
        }
        let t: TruthTrack = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        assert!(t.sections.len() >= 3, "{}", t.title);
        assert!(t.sections.windows(2).all(|w| w[0].start_ms < w[1].start_ms), "{}", t.title);
        assert!(t.end_ms > t.sections.last().unwrap().start_ms && t.end_ms <= t.duration_ms + 1.0, "{}", t.title);
        for s in &t.sections {
            let (_, d) = nearest_bar(&t.bars_ms, s.start_ms);
            assert!(d < 1.0, "{}: {} is not on a bar line", t.title, s.label);
            assert!(s.lclass != LClass::Edge);
        }
        let own = score_track(&t, &truth_as_pred(&t));
        assert!(own.hit_1beat.f1 == 1.0 && own.cost_s == 0.0, "{}", t.title);
        n += 1;
    }
    assert!(n >= 40, "{n} truth tracks");
}
