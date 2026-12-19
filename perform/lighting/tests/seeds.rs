//! [seeds] Tweak keeps the variation: one seed, independent streams per subsystem, locks.
use std::sync::OnceLock;

use perform_lighting::analysis::{analyse_pcm_v3 as analyse_pcm, Analysis}; // [fuse] generator fixtures: v3 sections
use perform_lighting::generate::{generate_with, GenParams};
use perform_lighting::Show;

fn story() -> &'static Analysis {
    static A: OnceLock<Analysis> = OnceLock::new();
    A.get_or_init(|| {
        let sr = 22050;
        let (pcm, bpm, off, _) = summit_analysis::dramaturgy::synth_story_track(sr);
        analyse_pcm(&pcm, sr, bpm, off)
    })
}

fn params(seed: u64) -> GenParams {
    let mut p = GenParams::preset("club");
    p.seed = seed;
    p.ideas = perform_lighting::ideas::IdeaParams::auto();
    p
}

fn motif(s: &Show) -> String {
    s.motif.as_ref().unwrap().id.clone()
}
fn schemes(s: &Show) -> Vec<(f64, String)> {
    s.schemes.iter().map(|x| (x.start, x.scheme.clone())).collect()
}
fn ideas(s: &Show) -> Vec<String> {
    s.ideas.as_ref().map(|r| r.picked.iter().map(|x| x.id.clone()).collect()).unwrap_or_default()
}
fn group<'a>(s: &'a Show, g: &str) -> Vec<&'a perform_lighting::Cue> {
    s.tracks.iter().filter(|t| t.group == g).flat_map(|t| &t.cues).collect()
}

#[test]
fn strobe_tweak_changes_only_strobes() {
    for seed in [3, 48213, 777] {
        let p = params(seed);
        let mut q = p.clone();
        q.strobe = if p.strobe > 0.5 { 0.1 } else { 0.95 };
        let (a, b) = (generate_with(story(), &p), generate_with(story(), &q));
        assert_eq!(motif(&a), motif(&b), "seed {seed}");
        assert_eq!(schemes(&a), schemes(&b), "seed {seed}");
        assert_eq!(ideas(&a), ideas(&b), "seed {seed}");
        // the looks are the same; only the strobe / accent overlay differs
        for g in ["wedges", "bars"] {
            assert_eq!(group(&a, g), group(&b, g), "seed {seed}: {g} changed with Strobe");
        }
        assert_ne!(group(&a, "all"), group(&b, "all"), "seed {seed}: no strobe change at all");
    }
}

#[test]
fn boldness_changes_ideas_not_the_motif() {
    let mut differ = 0;
    for seed in 1..10 {
        let p = params(seed);
        let mut q = p.clone();
        q.ideas.boldness = if p.ideas.boldness > 0.5 { 0.0 } else { 1.0 };
        let (a, b) = (generate_with(story(), &p), generate_with(story(), &q));
        assert_eq!(motif(&a), motif(&b), "seed {seed}");
        differ += (ideas(&a) != ideas(&b)) as usize;
    }
    assert!(differ > 0, "Boldness never changed the ideas");
}

#[test]
fn locks_keep_motif_and_schemes_across_a_new_variation() {
    let a = generate_with(story(), &params(5));
    // a new variation that changes the motif (find one)
    let other = (6..60).find(|&s| motif(&generate_with(story(), &params(s))) != motif(&a)).expect("seeds give other motifs");
    let mut q = params(other);
    q.locks.motif = Some(motif(&a));
    let b = generate_with(story(), &q);
    assert_eq!(motif(&b), motif(&a));
    assert!(b.motif.as_ref().unwrap().why.contains("kept (locked)"));
    // schemes: one id per section
    let per_section: Vec<String> = a.sections.iter().map(|s| a.schemes.iter().find(|x| x.start <= s.start + 1e-6 && s.start < x.end).unwrap().scheme.clone()).collect();
    let mut q = params(other);
    q.scheme_params.saturation = q.scheme_params.saturation; // unchanged settings
    q.locks.schemes = per_section.clone();
    let c = generate_with(story(), &q);
    let got: Vec<String> = c.sections.iter().map(|s| c.schemes.iter().find(|x| x.start <= s.start + 1e-6 && s.start < x.end).unwrap().scheme.clone()).collect();
    assert_eq!(got, per_section);
}

#[test]
fn the_show_keeps_its_params_and_seed() {
    let mut p = params(48213);
    p.locks.seed = true;
    p.locks.motif = Some("pulse/centre_out".into());
    let s = generate_with(story(), &p);
    assert_eq!(s.meta.seed, 48213);
    let back: GenParams = serde_json::from_value(s.params.clone().expect("params stored")).unwrap();
    assert_eq!(back, p);
    // same params → the same show (deterministic), through JSON too
    let again = generate_with(story(), &back);
    assert_eq!(again.to_json(), s.to_json());
    let round = Show::from_json(&s.to_json()).unwrap();
    let rp: GenParams = serde_json::from_value(round.params.clone().unwrap()).unwrap();
    assert_eq!(rp, p);
}

#[test]
fn streams_are_independent() {
    use perform_lighting::seeds::*;
    let p = params(1);
    let all = [LOOKS, PALETTE, MOTIF, IDEAS, SCHEMES, PIXELS, SPATIAL, ACCENTS];
    let v: std::collections::BTreeSet<u64> = all.iter().map(|&s| stream(&p, s)).collect();
    assert_eq!(v.len(), all.len());
}
