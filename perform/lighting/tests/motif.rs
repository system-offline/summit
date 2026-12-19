//! [motif] One motif per track, sections as its variations (LIGHTING_SCHEMES.md › Motif).
use std::sync::OnceLock;

use perform_lighting::analysis::{analyse_pcm_v3 as analyse_pcm, Analysis}; // [fuse] generator fixtures: v3 sections
use perform_lighting::generate::{generate_with, GenParams};
use perform_lighting::motif::{self, Family, MotifFx, Shape, VarKind};
use perform_lighting::{Color, Effect, SectionKind, Show};

fn story() -> &'static Analysis {
    static A: OnceLock<Analysis> = OnceLock::new();
    A.get_or_init(|| {
        let sr = 22050;
        let (pcm, bpm, off, _) = summit_analysis::dramaturgy::synth_story_track(sr);
        analyse_pcm(&pcm, sr, bpm, off)
    })
}

fn gen(f: impl Fn(&mut GenParams)) -> Show {
    let mut p = GenParams::preset("club");
    f(&mut p);
    generate_with(story(), &p)
}

/// Movement families on the wedges (cues of 2+ beats, lit).
fn families(s: &Show) -> std::collections::BTreeSet<String> {
    s.tracks
        .iter()
        .filter(|t| t.group == "wedges")
        .flat_map(|t| &t.cues)
        .filter(|c| c.intensity > 0.02 && c.end - c.start >= 2.0)
        .filter_map(|c| match &c.effect {
            Some(Effect::Motif(fx)) => Some(fx.family.id().to_string()),
            Some(Effect::Chase { .. }) => Some("chase".into()),
            Some(Effect::Alternate { .. }) => Some("alternate".into()),
            Some(Effect::Run { .. }) => Some("run".into()),
            Some(Effect::Pulse { .. }) => Some("pulse".into()),
            Some(Effect::Sparkle { .. }) => Some("sparkle".into()),
            None if c.color != Color::BLACK => Some("wash".into()),
            _ => None,
        })
        .collect()
}

#[test]
fn one_motif_every_section_a_variation() {
    for seed in 1..6 {
        let s = gen(|p| p.seed = seed);
        let m = s.motif.as_ref().expect("motif report");
        assert!(!m.name.is_empty() && !m.name_ja.is_empty() && m.why.starts_with("Motif: ") && m.why_ja.starts_with("モチーフ："));
        assert_eq!(m.sections.len(), s.sections.len());
        // one movement family on the wedges (the Build accent and fills are the motif's too)
        let f = families(&s);
        assert_eq!(f.len(), 1, "seed {seed}: {f:?}");
        assert!(f.contains(m.family.id()));
        // each section's why names its variation
        for (sec, v) in s.sections.iter().zip(&m.sections) {
            if sec.energy >= 0.06 {
                assert!(sec.why.contains(&v.label), "{}: {}", sec.label, sec.why);
            }
        }
    }
    // the classic pools toss several ideas together
    let classic = gen(|p| p.cohesion = 0.0);
    assert!(classic.motif.is_none());
    assert!(!classic.tracks.iter().flat_map(|t| &t.cues).any(|c| matches!(c.effect, Some(Effect::Motif(_)))));
    assert!(families(&classic).len() >= 2, "{:?}", families(&classic));
}

#[test]
fn grammar_states_develops_escalates() {
    let s = gen(|_| {});
    let m = s.motif.as_ref().unwrap();
    let mut drops = 0;
    for (sec, v) in s.sections.iter().zip(&m.sections) {
        match sec.kind {
            SectionKind::Drop | SectionKind::Chorus => {
                drops += 1;
                if drops == 1 {
                    assert_eq!(v.kind, VarKind::Statement);
                } else {
                    // drop 2 develops drop 1: same motif, escalated (faster)
                    assert_eq!(v.kind, VarKind::Escalated, "{}", sec.label);
                    assert!(v.speed.0 > 1.0 && v.label.contains("2× speed"));
                }
            }
            SectionKind::Build => assert_eq!(v.kind, VarKind::Develop),
            SectionKind::Outro => assert_eq!(v.kind, VarKind::Resolve),
            _ => {}
        }
    }
    assert!(drops >= 2);
    // the escalated drop's motif cues step faster than the first drop's
    let step_in = |si: usize| -> f32 {
        let sec = &s.sections[si];
        s.tracks.iter().filter(|t| t.group == "wedges").flat_map(|t| &t.cues).filter(|c| c.start >= sec.start && c.end <= sec.end && c.end - c.start > 4.0).find_map(|c| if let Some(Effect::Motif(fx)) = &c.effect { Some(fx.step_beats) } else { None }).unwrap()
    };
    let d: Vec<usize> = (0..s.sections.len()).filter(|&i| s.sections[i].kind == SectionKind::Drop).collect();
    assert!(step_in(d[1]) < step_in(d[0]), "{} vs {}", step_in(d[1]), step_in(d[0]));
    // repeated material returns as the earlier section's variation
    for (i, v) in m.sections.iter().enumerate() {
        if let Some(j) = v.repeats {
            assert!(j < i);
            assert_eq!(v.kind, m.sections[j].kind);
        }
    }
}

#[test]
fn second_movement_language_is_one_moment() {
    for seed in 1..8 {
        let s = gen(|p| {
            p.seed = seed;
            p.ideas = perform_lighting::ideas::IdeaParams::auto();
            p.ideas.boldness = 1.0;
        });
        let motion: Vec<&str> = s.blocks.iter().filter(|b| motif::MOTION_IDEAS.contains(&b.block.as_str())).map(|b| b.block.as_str()).collect();
        assert!(motion.len() <= 1, "seed {seed}: {motion:?}");
        if !motion.is_empty() {
            assert!(s.motif.as_ref().unwrap().contrast.is_some());
        }
    }
}

#[test]
fn renderer_shapes_spread_and_mirror() {
    let fx = MotifFx { family: Family::Run, shape: Shape::CentreOut, colors: vec![Color::rgb(255, 0, 0)], step_beats: 1.0, reverse: false, width: 1.0, floor: 0.0, soft: 0.0, stagger: 1.0 };
    let base = [0.0; 6];
    let lv = |fx: &MotifFx, beat: f64, i: usize| motif::motif_look(fx, beat, i, 10, base).1;
    // centre-out: the two middle fixtures light together, then the next pair out
    assert_eq!((lv(&fx, 0.5, 4), lv(&fx, 0.5, 5), lv(&fx, 0.5, 0)), (1.0, 1.0, 0.0));
    assert_eq!((lv(&fx, 1.5, 3), lv(&fx, 1.5, 6), lv(&fx, 1.5, 4)), (1.0, 1.0, 0.0));
    // mirrored: from the edges
    let rv = MotifFx { reverse: true, ..fx.clone() };
    assert_eq!((lv(&rv, 0.5, 0), lv(&rv, 0.5, 9), lv(&rv, 0.5, 4)), (1.0, 1.0, 0.0));
    // spread: a narrow statement keeps the edges dark
    let wash = MotifFx { family: Family::Wash, width: 0.3, ..fx.clone() };
    assert_eq!(lv(&wash, 0.0, 0), 0.0);
    assert_eq!(lv(&wash, 0.0, 4), 1.0);
    // chase: neighbours one step apart
    let ch = MotifFx { family: Family::Chase, shape: Shape::Linear, colors: vec![Color::rgb(255, 0, 0), Color::BLACK], ..fx };
    let c = |i| motif::motif_look(&ch, 0.0, i, 10, base).0[0];
    assert!(c(0) > 0.0 && c(1) == 0.0 && c(2) > 0.0);
    // the effect round-trips as JSON
    let j = serde_json::to_string(&Effect::Motif(ch.clone())).unwrap();
    assert!(j.contains("\"type\":\"motif\""));
    assert_eq!(serde_json::from_str::<Effect>(&j).unwrap(), Effect::Motif(ch));
}

#[test]
fn set_memory_and_regenerate_vary_the_motif() {
    let ids: std::collections::BTreeSet<String> = (1..16).map(|seed| gen(|p| p.seed = seed).motif.unwrap().id).collect();
    let base = gen(|_| {}).motif.unwrap().id;
    let next = gen(|p| p.ideas.recent_motifs = vec![base.clone()]).motif.unwrap().id;
    assert!(next != base || ids.len() == 1, "{base} repeated despite the set memory");
    assert!(!ids.is_empty());
}

#[test]
fn generation_stays_fast() {
    let t = std::time::Instant::now();
    for seed in 0..20 {
        let _ = gen(|p| {
            p.seed = seed;
            p.ideas = perform_lighting::ideas::IdeaParams::auto();
        });
    }
    let ms = t.elapsed().as_secs_f64() * 1e3 / 20.0;
    // debug build; the release median is ≈ 0.5 ms
    assert!(ms < 50.0, "{ms:.1} ms per show");
}
