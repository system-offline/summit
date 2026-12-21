//! [mixlight] The lights follow the mix by themselves (src/mix.rs): the brain against the
//! transition yardstick (tests/mixeval), and what it does in the renderer on four decks.
#[path = "mixeval/mod.rs"]
#[allow(dead_code)]
mod mixeval;
#[path = "mixpolicy/mod.rs"]
#[allow(dead_code)]
mod mixpolicy;
#[path = "show_model.rs"]
#[allow(dead_code)]
mod common;

use std::sync::Arc;

use common::{cue, test_venue};
use mixeval::{corpus, score, ScoreOpts};
use perform_lighting::mix::{FollowMode, Role, RoleChoice};
use perform_lighting::render::{pad2, DeckShow};
use perform_lighting::show::*;
use perform_lighting::{DeckInput, MixInput, Renderer, Settings};

#[test]
fn beats_todays_renderer_on_every_scenario() {
    let scenes = corpus();
    for hints in [false, true] {
        let opts = ScoreOpts { hints, jitter: 0 };
        let today = score(&scenes, &opts, || mixeval::baseline::Today::new(false));
        let master = score(&scenes, &opts, || mixeval::baseline::Today::new(true));
        let brain = score(&scenes, &opts, mixpolicy::Brain::new);
        for ((b, t), m) in brain.scenes.iter().zip(&today.scenes).zip(&master.scenes) {
            assert!(b.cost <= t.cost.min(m.cost) + 1e-9, "{} (hints {hints}): brain {:.2} vs today {:.2} / follow master {:.2}\n{}", b.name, b.cost, t.cost, m.cost, brain.violations(0.0));
            assert!(b.cost < 0.5, "{} (hints {hints}): {:.2}\n{}", b.name, b.cost, brain.violations(0.0));
        }
        assert!(brain.cost < 1.0 && today.cost > 1000.0, "{} vs {}", brain.cost, today.cost);
    }
}

#[test]
fn holds_up_when_played_by_hand() {
    // every key ±¼ beat, every value ±0.03, 8 variants of each scenario
    let scenes = corpus();
    let opts = ScoreOpts { hints: false, jitter: 8 };
    let today = score(&scenes, &opts, || mixeval::baseline::Today::new(false));
    let brain = score(&scenes, &opts, mixpolicy::Brain::new);
    let per = brain.cost / brain.scenes.len() as f64;
    assert!(per < 0.5 && brain.cost < today.cost / 100.0, "brain {:.1} ({per:.2} per run) vs today {:.1}\n{}", brain.cost, today.cost, brain.violations(0.25));
    // the worst a sloppy hand gets: a chop held open for a beat flips the look there and back
    for s in &brain.scenes {
        assert!(s.metrics.extra_flips <= 2.0 && s.cost < 12.0, "{}: {:?}", s.name, s.metrics);
    }
    let costly = brain.scenes.iter().filter(|s| s.cost > 1.0).count();
    assert!(costly * 20 <= brain.scenes.len(), "{costly} of {} runs cost more than 1\n{}", brain.scenes.len(), brain.violations(0.25));
}

#[test]
fn hold_pins_the_lead() {
    let s = corpus().into_iter().find(|s| s.name == "bass_swap_16").unwrap();
    let r = s.render(false);
    let mut p = mixpolicy::Brain::new();
    p.hold = Some(0);
    use mixeval::MixPolicy;
    for f in &r.frames {
        let o = p.step(f);
        if f.decks[0].playing {
            assert_eq!(o.lead, Some(0));
        }
    }
}

// ------------------------------------------------------------------ in the renderer

fn solid(id: &str, c: Color, kind: SectionKind) -> Show {
    let mut s = Show::new(ShowMeta { track_id: id.into(), bpm: 120.0, generator: "t".into(), ..Default::default() });
    s.tracks.push(GroupTrack { group: "all".into(), cues: vec![cue(0.0, 600_000.0, c)] });
    s.sections.push(Section { start: 0.0, end: 600_000.0, kind, label: String::new(), energy: 1.0, why: String::new() });
    s
}

fn deck(pos: f64) -> DeckInput {
    DeckInput { loaded: true, load_gen: 1, playing: true, position: pos, rate: 1.0, volume: 1.0, bpm: 120.0, beat_offset: 0.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() }
}

fn rig(shows: [Option<Show>; 4], fixtures: usize) -> Renderer {
    let mut r = Renderer::new(test_venue(fixtures));
    for (i, s) in shows.into_iter().enumerate() {
        r.decks[i] = s.map(|s| DeckShow { show: Arc::new(r.prepare(s)), gen: Some(1) });
    }
    r
}

/// Run `secs` of frames at 44 Hz; `set` edits the input at time t.
fn run(r: &mut Renderer, inp: &mut MixInput, s: &Settings, t0: f64, secs: f64, mut set: impl FnMut(f64, &mut MixInput), mut see: impl FnMut(f64, &Renderer)) -> f64 {
    let n = (secs * 44.0) as usize;
    let mut t = t0;
    for _ in 0..n {
        t += 1.0 / 44.0;
        for d in inp.decks.iter_mut() {
            if d.loaded && d.playing {
                d.position += 1.0 / 44.0;
            }
        }
        set(t, inp);
        r.render(inp, t, s);
        see(t, r);
    }
    t
}

fn red() -> Color {
    Color::rgb(255, 0, 0)
}
fn green() -> Color {
    Color::rgb(0, 255, 0)
}
fn blue() -> Color {
    Color::rgb(0, 0, 255)
}

#[test]
fn bass_swap_hands_the_look_over_on_the_beat_and_never_goes_darker() {
    let mut r = rig([Some(solid("a", red(), SectionKind::Drop)), Some(solid("b", green(), SectionKind::Drop)), None, None], 8);
    let s = Settings { autoloop: None, ..Default::default() };
    let mut inp = MixInput { decks: pad2([deck(10.0), deck(20.0)]), crossfader: 0.0, published_at: 0.0 };
    // the crossfader is parked hard on A's side with B on THRU: it removes nothing, so it is ignored
    inp.decks[1].mix.xf_side = perform_lighting::XfSide::Thru;
    inp.decks[1].volume = 0.0;
    inp.decks[1].mix.eq[0] = 0.0;
    let mut dark = 0;
    let mut leads = Vec::new();
    let mut see = |_t: f64, r: &Renderer| {
        if r.looks.iter().any(|l| l.intensity < 0.99) {
            dark += 1;
        }
        if leads.last() != Some(&r.mix.lead) {
            leads.push(r.mix.lead);
        }
    };
    // A alone: all red
    let t = run(&mut r, &mut inp, &s, 0.0, 2.0, |_, _| {}, &mut see);
    assert!(r.looks.iter().all(|l| l.color[0] == 255.0 && l.color[1] == 0.0));
    assert_eq!((r.mix.lead, r.mix.second, r.mix.roles[1]), (0, -1, Role::Off));
    // B comes in without lows: A still leads; B's show is on the outer half of the rig
    let t = run(&mut r, &mut inp, &s, t, 4.0, |_, i| i.decks[1].volume = (i.decks[1].volume + 0.01).min(1.0), &mut see);
    assert_eq!((r.mix.lead, r.mix.second), (0, 1));
    assert!(r.mix.share > 0.3 && r.mix.share <= 0.5, "{}", r.mix.share);
    let g: Vec<bool> = r.looks.iter().map(|l| l.color[1] > l.color[0]).collect();
    assert!(g.iter().any(|&x| x) && !g[3] && !g[4], "B on the wings, A keeps the centre: {g:?}");
    assert_eq!(g, g.iter().rev().cloned().collect::<Vec<_>>(), "symmetric");
    // the swap, off the beat: the handover waits for B's next beat (120 BPM: beats every 0.5 s of position)
    let mut at = None;
    let t = run(
        &mut r,
        &mut inp,
        &s,
        t,
        0.3,
        |_, i| {
            i.decks[0].mix.eq[0] = 0.0;
            i.decks[1].mix.eq[0] = 1.0;
        },
        |t, r| {
            see(t, r);
            if r.mix.lead == 1 && at.is_none() {
                at = Some(r.positions[1]);
            }
        },
    );
    let t = run(&mut r, &mut inp, &s, t, 1.0, |_, _| {}, |t, r| {
        see(t, r);
        if r.mix.lead == 1 && at.is_none() {
            at = Some(r.positions[1]);
        }
    });
    let at = at.expect("B takes the lead");
    assert!((at * 2.0).fract() < 0.06, "handover on B's beat, at {at}");
    assert_eq!((r.mix.lead, r.mix.second), (1, 0));
    assert!(!(r.looks[3].color[0] > r.looks[3].color[1]), "the centre is B's now");
    // A fades out: B has the whole rig; nothing ever got darker, one handover
    run(&mut r, &mut inp, &s, t, 4.0, |_, i| i.decks[0].volume = (i.decks[0].volume - 0.01).max(0.0), &mut see);
    assert!(r.looks.iter().all(|l| l.color[1] == 255.0 && l.color[0] == 0.0));
    assert_eq!(r.mix.roles[0], Role::Off);
    assert_eq!(dark, 0, "the rig never dipped");
    assert_eq!(leads, vec![0, 1]);
}

#[test]
fn both_basses_up_keeps_the_lead_and_a_wiggle_never_flickers() {
    let mut r = rig([Some(solid("a", red(), SectionKind::Drop)), Some(solid("b", green(), SectionKind::Drop)), None, None], 8);
    let s = Settings { autoloop: None, ..Default::default() };
    let mut inp = MixInput { decks: pad2([deck(10.0), deck(20.0)]), crossfader: 0.5, published_at: 0.0 };
    let mut flips = 0;
    let mut last = -1;
    run(
        &mut r,
        &mut inp,
        &s,
        0.0,
        30.0,
        // B's low EQ and fader wobble around A's level for half a minute
        |t, i| {
            i.decks[1].mix.eq[0] = 1.0 + 0.08 * (t * 7.0).sin() as f32;
            i.decks[1].volume = 0.97 + 0.03 * (t * 3.1).sin();
            i.decks[0].volume = 0.97 + 0.03 * (t * 2.3).cos();
        },
        |_, r| {
            if r.mix.lead != last {
                flips += 1;
                last = r.mix.lead;
            }
        },
    );
    assert_eq!((flips, last), (1, 0), "A leads from the start and keeps the lead");
}

#[test]
fn layers_pulse_in_the_leads_colours_and_cued_decks_show_nothing() {
    // deck 3: a drum loop file (no show → autoloop) in a 4-beat loop; deck 4: cued, fader down
    let mut r = rig([Some(solid("a", red(), SectionKind::Drop)), None, None, Some(solid("d", blue(), SectionKind::Drop))], 8);
    let s = Settings::default();
    let mut inp = MixInput { decks: four([deck(10.0), DeckInput::default(), deck(0.0), deck(30.0)]), crossfader: 0.5, published_at: 0.0 };
    inp.decks[2].loop_start = 0.0;
    inp.decks[2].loop_end = 2.0;
    inp.decks[2].volume = 0.9;
    inp.decks[3].volume = 0.0;
    let mut hue_ok = true;
    run(
        &mut r,
        &mut inp,
        &s,
        0.0,
        8.0,
        |_, i| {
            if i.decks[2].position >= 2.0 {
                i.decks[2].position -= 2.0;
            }
        },
        |_, r| {
            hue_ok &= r.looks.iter().all(|l| l.intensity < 0.02 || (l.color[0] > 200.0 && l.color[1] < 30.0 && l.color[2] < 30.0));
            assert_eq!(r.mix.lead, 0);
            assert_eq!(r.mix.roles[..4], [Role::Lead, Role::Off, Role::Layer, Role::Off]);
            assert_eq!(r.weights[3], 0.0);
            assert!(r.weights[2] > 0.0 && r.weights[2] <= 0.5);
        },
    );
    assert!(hue_ok, "the loop never changed the colours");
    // the user can say otherwise: deck 3 is a primary → it blends in as the second track
    let s2 = Settings { roles: std::array::from_fn(|i| if i == 2 { RoleChoice::Primary } else { RoleChoice::Auto }), ..Default::default() };
    run(&mut r, &mut inp, &s2, 8.0, 1.0, |_, i| if i.decks[2].position >= 2.0 { i.decks[2].position -= 2.0 }, |_, _| {});
    assert_eq!(r.mix.roles[2], Role::Second);
    // and Hold pins the lead wherever the user says, whatever the mixer does
    let s3 = Settings { hold: Some(3), ..Default::default() };
    inp.decks[3].volume = 0.3;
    run(&mut r, &mut inp, &s3, 9.0, 1.0, |_, i| if i.decks[2].position >= 2.0 { i.decks[2].position -= 2.0 }, |_, _| {});
    assert_eq!(r.mix.lead, 3);
}

#[test]
fn decks_three_and_four_mix_like_one_and_two() {
    let mut r = rig([None, None, Some(solid("c", red(), SectionKind::Drop)), Some(solid("d", green(), SectionKind::Drop))], 4);
    let s = Settings { autoloop: None, ..Default::default() };
    let mut inp = MixInput { decks: four([DeckInput::default(), DeckInput::default(), deck(10.0), deck(20.0)]), crossfader: 0.5, published_at: 0.0 };
    inp.decks[3].volume = 0.0;
    let t = run(&mut r, &mut inp, &s, 0.0, 1.0, |_, _| {}, |_, _| {});
    assert_eq!(r.mix.lead, 2);
    assert!(r.looks.iter().all(|l| l.color[0] == 255.0 && l.intensity == 1.0));
    // a cut to deck 4
    let t = run(&mut r, &mut inp, &s, t, 1.0, |_, i| { i.decks[2].volume = 0.0; i.decks[3].volume = 1.0; }, |_, _| {});
    assert_eq!(r.mix.lead, 3);
    assert!(r.looks.iter().all(|l| l.color[1] == 255.0 && l.color[0] == 0.0 && l.intensity == 1.0));
    assert_eq!(r.clock.deck, 3);
    // Faders mode still mixes all four by volume
    let f = Settings { follow: FollowMode::Faders, autoloop: None, ..Default::default() };
    inp.decks[2].volume = 1.0;
    run(&mut r, &mut inp, &f, t, 0.1, |_, _| {}, |_, _| {});
    assert_eq!(r.weights[..4], [0.0, 0.0, 1.0, 1.0]);
    assert_eq!((r.mix.lead, r.mix.share), (-1, 0.0));
}

/// Four decks (A..D) → every deck the renderer follows (the rest empty).
fn four(d: [DeckInput; 4]) -> [DeckInput; perform_lighting::render::DECKS] {
    std::array::from_fn(|i| if i < 4 { d[i] } else { DeckInput::default() })
}
