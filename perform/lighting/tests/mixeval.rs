//! The mix → lighting yardstick itself: the corpus loads, the audio model gives the handovers
//! each scenario is about, the properties can all be met at once (the oracle), and today's
//! renderer falls short where expected. See tests/mixeval/mod.rs.
#[path = "mixeval/mod.rs"]
#[allow(dead_code)]
mod mixeval;
use mixeval::*;

fn scene(name: &str) -> Scene {
    corpus().into_iter().find(|s| s.name == name).unwrap_or_else(|| panic!("no scenario {name}"))
}

/// (from, to, bar the old leader stops, bar the new one is clear) of each handover.
fn handovers(name: &str) -> Vec<(usize, usize, f64, f64)> {
    let r = scene(name).render(false);
    let t = truth(&r);
    t.handovers.iter().map(|h| (h.from, h.to, h.f0 as f64 / t.fpb / 4.0, h.f1 as f64 / t.fpb / 4.0)).collect()
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.1
}

#[test]
fn corpus_loads_and_is_sane() {
    let c = corpus();
    assert!(c.len() >= 20);
    for s in &c {
        let r = s.render(false);
        assert_eq!(r.frames.len(), r.audio.len());
        assert!(!s.about.is_empty(), "{}", s.name);
        for (f, a) in r.frames.iter().zip(&r.audio) {
            for d in 0..DECKS {
                assert!(a[d].audib >= 0.0 && a[d].audib <= 1.0 && a[d].audib.is_finite(), "{}", s.name);
                assert!(f.decks[d].loaded || a[d].audib == 0.0);
            }
        }
    }
}

#[test]
fn handovers_come_from_the_audio() {
    // a bass swap on the one: the handover is the swap, zero wide
    let h = handovers("bass_swap_16");
    assert_eq!(h.len(), 1, "{h:?}");
    assert!(h[0].0 == 0 && h[0].1 == 1 && near(h[0].2, 24.0) && near(h[0].3, 24.0), "{h:?}");
    // by hand over two bars: somewhere inside them
    let h = handovers("bass_swap_gradual");
    assert!(h.len() == 1 && h[0].2 > 23.0 && h[0].3 < 25.0 && h[0].3 > h[0].2, "{h:?}");
    // faders only: a wide window while both are up
    let h = handovers("long_blend_32");
    assert!(h.len() == 1 && h[0].3 - h[0].2 > 3.0, "{h:?}");
    // the stem swap, not a fader
    let h = handovers("vocal_stem_swap");
    assert!(h.len() == 1 && near(h[0].2, 24.0) && near(h[0].3, 24.0), "{h:?}");
    // both basses for two bars: free until A's lows go
    let h = handovers("double_bass_mistake");
    assert!(h.len() == 1 && near(h[0].2, 24.0) && near(h[0].3, 26.0), "{h:?}");
    // cuts
    for n in ["quick_cut_phrase", "echo_out", "crossfader_cut", "spinback", "goofy_loop_roll_build", "goofy_fader_chops"] {
        let h = handovers(n);
        assert!(h.len() == 1 && h[0].0 == 0 && h[0].1 == 1 && h[0].3 < 16.3 && h[0].3 > 15.4, "{n}: {h:?}");
    }
    // no handover at all
    for n in ["drum_loop_deck3", "samples_deck4", "acapella_over", "headphone_cue"] {
        assert!(handovers(n).is_empty(), "{n}");
    }
    assert_eq!(handovers("goofy_three_way").iter().map(|h| (h.0, h.1)).collect::<Vec<_>>(), vec![(0, 1), (1, 2)]);
    assert_eq!(handovers("goofy_decks_3_4").iter().map(|h| (h.0, h.1)).collect::<Vec<_>>(), vec![(2, 3)]);
    assert_eq!(handovers("goofy_layer_on_deck2").iter().map(|h| (h.0, h.1)).collect::<Vec<_>>(), vec![(0, 2)]);
}

#[test]
fn cued_and_cut_decks_are_silent() {
    let r = scene("headphone_cue").render(false);
    assert!(r.audio.iter().all(|a| a[1].audib == 0.0 && a[2].audib == 0.0));
    assert!(r.frames.iter().any(|f| f.decks[1].playing && f.decks[1].pfl));
    // crossfader on the far side cuts an assigned channel, and does nothing to THRU channels
    let r = scene("crossfader_cut").render(false);
    let f = (10.0 * 4.0 * 60.0 / 132.0 * FPS) as usize;
    assert!(r.frames[f].decks[1].playing && r.frames[f].decks[1].fader == 1.0 && r.audio[f][1].audib == 0.0);
    let r = scene("forgot_crossfader").render(false);
    let f = (30.0 * 4.0 * 60.0 / 126.0 * FPS) as usize;
    assert!(r.frames[f].crossfader == 0.0 && r.audio[f][1].audib > 0.9);
}

#[test]
fn the_properties_can_be_met() {
    // the oracle (reads the audio and the future) breaks nothing, plain and human-played
    for base in corpus() {
        for v in 0..3 {
            let s = if v == 0 { base.clone() } else { jittered(&base, v) };
            let r = s.render(false);
            let t = truth(&r);
            let sc = score_outputs(&s.name, &r, &t, &oracle(&r, &t));
            assert!(sc.cost < 0.5, "{}: oracle costs {:.2}\n{}", s.name, sc.cost, sc.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n"));
        }
    }
}

#[test]
fn todays_renderer_is_the_baseline_to_beat() {
    let rep = score(&corpus(), &ScoreOpts::default(), || baseline::Today::new(false));
    let get = |n: &str| rep.scenes.iter().find(|s| s.name == n).unwrap();
    // blind to EQ: the bass swap is not a handover for it
    assert!(get("bass_swap_16").metrics.lead_late > 4.0, "{}", rep.table());
    // follows a crossfader that does nothing
    assert!(get("forgot_crossfader").metrics.drive_dip > 4.0, "{}", rep.table());
    // decks 3 and 4 don't exist
    assert!(get("goofy_decks_3_4").metrics.drive_dip > 20.0, "{}", rep.table());
    // but it does get a cued deck (fader down) and a real crossfader cut right
    assert!(get("headphone_cue").cost < 0.5 && get("crossfader_cut").cost < 2.0, "{}", rep.table());
    assert!(rep.cost > 200.0, "{}", rep.table());
}

#[test]
fn scorer_catches_each_kind() {
    let s = scene("drum_loop_deck3");
    let r = s.render(false);
    let t = truth(&r);
    // everything on the loop deck: steal + colour
    let outs: Vec<MixOut> = r.frames.iter().map(|_| MixOut { weights: [0.0, 0.0, 1.0, 0.0], lead: Some(2), accents: [0.0; 4] }).collect();
    let sc = score_outputs("x", &r, &t, &outs);
    assert!(sc.metrics.steal > 10.0 && sc.metrics.layer_colour > 5.0 && sc.metrics.leak > 5.0 && sc.metrics.drive_dip > 5.0, "{:?}", sc.metrics);
    // right lead, but the weight flickers every beat
    let fpb = t.fpb;
    let outs: Vec<MixOut> = (0..r.frames.len()).map(|f| MixOut { weights: [if (f as f64 / fpb) as usize % 2 == 0 { 1.0 } else { 0.5 }, 0.0, 0.0, 0.0], lead: Some(0), accents: [0.0; 4] }).collect();
    let sc = score_outputs("x", &r, &t, &outs);
    assert!(sc.metrics.flicker > 50.0 && sc.metrics.steal == 0.0, "{:?}", sc.metrics);
    assert!(sc.metrics.layer_ignored > 10.0, "{:?}", sc.metrics);
    // lead flapping between two main decks during a blend
    let s = scene("long_blend_32");
    let r = s.render(false);
    let t = truth(&r);
    let outs: Vec<MixOut> = (0..r.frames.len()).map(|f| MixOut { weights: [0.5, 0.5, 0.0, 0.0], lead: Some((f as f64 / t.fpb / 4.0) as usize % 2), accents: [0.0; 4] }).collect();
    let sc = score_outputs("x", &r, &t, &outs);
    assert!(sc.metrics.extra_flips > 20.0 && sc.metrics.lead_wrong + sc.metrics.lead_late + sc.metrics.lead_early > 20.0, "{:?}", sc.metrics);
    // hints reach the policy only when asked for
    let hinted = scene("drum_loop_deck3").render(true);
    assert!(hinted.frames.iter().all(|f| f.decks[2].hint == Hint::Layer && f.decks[0].hint == Hint::Auto));
    assert!(r.frames.iter().all(|f| f.decks.iter().all(|d| d.hint == Hint::Auto)));
}
