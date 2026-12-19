//! [ideas] Auto building blocks (`src/ideas/`): parity for explicit (manual) settings, picks that
//! fit, fire, explain themselves and respect the compatibility table and the dramatic budget,
//! the user's drops / additions, set variety, generation time.
use std::sync::OnceLock;

use perform_lighting::analysis::{analyse_pcm_v3 as analyse_pcm, Analysis}; // [fuse] generator fixtures: v3 sections
use perform_lighting::generate::{generate, generate_with, GenParams, STYLES};
use perform_lighting::ideas::{self, compat, IdeaParams};
use perform_lighting::show::Show;

fn story() -> &'static Analysis {
    static A: OnceLock<Analysis> = OnceLock::new();
    A.get_or_init(|| {
        let sr = 22050;
        let (pcm, bpm, off, _) = summit_analysis::dramaturgy::synth_story_track(sr);
        analyse_pcm(&pcm, sr, bpm, off)
    })
}

fn auto(style: &str, f: impl Fn(&mut IdeaParams)) -> Show {
    let mut p = GenParams::preset(style);
    p.ideas = IdeaParams::auto();
    f(&mut p.ideas);
    generate_with(story(), &p)
}

#[test]
fn parity_explicit_settings_are_untouched() {
    for st in STYLES {
        // a params JSON from before ideas (no `ideas` key) = manual = the blocks as given
        let old = generate(story(), &format!("{{\"style\":\"{st}\",\"blocks2\":{{\"leitmotif\":{{\"on\":true}}}}}}"));
        let mut p = GenParams::preset(st);
        p.blocks2.leitmotif.on = true;
        p.ideas.mode = "manual".into();
        let manual = generate_with(story(), &p);
        assert_eq!(serde_json::to_string(&old).unwrap(), serde_json::to_string(&manual).unwrap(), "{st}");
        assert!(old.ideas.is_none());
        let mut bare = old.clone();
        bare.params = None; // [seeds] the stored params carry the (manual) ideas settings
        assert!(!serde_json::to_string(&bare).unwrap().contains("\"ideas\""));
        assert!(GenParams::parse(&format!("{{\"style\":\"{st}\"}}")).0.ideas.mode == "manual");
    }
}

#[test]
fn auto_picks_fit_fire_and_explain() {
    for st in STYLES {
        let s = auto(st, |_| {});
        let r = s.ideas.clone().expect("auto writes show.ideas");
        assert!(!r.picked.is_empty(), "{st}: nothing picked");
        let sigs = r.picked.iter().filter(|x| x.signature).count();
        assert!(sigs <= r.budget, "{st}: {sigs} signatures over a budget of {}", r.budget);
        for x in &r.picked {
            // it fired: a lane (or pixel cues) exists, and the why names the idea and a time
            assert!(x.id == "pixel_patterns" || s.blocks.iter().any(|b| b.block == x.id), "{st}: {} picked but no lane", x.id);
            assert!(x.why.starts_with(&x.name) && x.why.contains(':'), "{st}: {}", x.why);
            assert!(!x.why.contains("{at}") && !x.why_ja.contains("{at}"), "{}", x.why);
            assert!(!x.why_ja.is_empty());
        }
        // no two picks conflict or repeat each other (nothing was forced)
        for a in &r.picked {
            for b in &r.picked {
                if a.id < b.id {
                    let rel = compat::rel(&a.id, &b.id).map(|r| r.0);
                    assert!(!matches!(rel, Some(compat::Rel::Conflict | compat::Rel::Redundant)), "{st}: {} with {}", a.id, b.id);
                }
            }
        }
        // "+" only offers ideas that don't conflict with a pick
        for o in &r.offer {
            assert!(!r.picked.iter().any(|x| x.id == o.id));
            assert!(r.picked.iter().all(|x| compat::rel(&x.id, &o.id).is_none_or(|r| r.0 != compat::Rel::Conflict)), "{st}: offers {}", o.id);
        }
    }
}

#[test]
fn boldness_scales_the_budget() {
    let quiet = auto("club", |i| i.boldness = 0.0).ideas.unwrap();
    let bold = auto("club", |i| i.boldness = 1.0).ideas.unwrap();
    assert_eq!(quiet.budget, 2);
    assert_eq!(bold.budget, 4);
    let n = |r: &ideas::IdeasReport| r.picked.iter().filter(|x| x.signature).count();
    assert!(n(&quiet) <= 2);
    assert!(n(&bold) >= n(&quiet), "bold {} < subtle {}", n(&bold), n(&quiet));
    // subtle never takes the loudest gestures
    assert!(!quiet.picked.iter().any(|x| x.id == "zoetrope" || x.id == "listening_dark"));
}

#[test]
fn drop_and_add_ideas() {
    let first = auto("club", |_| {}).ideas.unwrap();
    let victim = first.picked.iter().find(|x| x.signature).expect("a signature").id.clone();
    let without = auto("club", |i| i.without = vec![victim.clone()]).ideas.unwrap();
    assert!(!without.picked.iter().any(|x| x.id == victim), "{victim} still there");
    // an offered idea, added by hand, is used and marked
    if let Some(o) = first.offer.iter().find(|o| !o.id.is_empty()) {
        let s = auto("club", |i| i.with = vec![o.id.clone()]);
        let r = s.ideas.unwrap();
        if let Some(x) = r.picked.iter().find(|x| x.id == o.id) {
            assert!(x.forced && x.why.contains("asked for"));
        } else {
            assert!(r.notes.iter().any(|n| n.starts_with(&o.name)), "{} neither used nor explained", o.id);
        }
    }
    // dropping the pixel patterns turns the bars' patterns off
    let s = auto("club", |i| i.without = vec!["pixel_patterns".into()]);
    assert!(!s.tracks.iter().any(|t| t.cues.iter().any(|c| matches!(c.effect, Some(perform_lighting::show::Effect::Pixel(_))))));
}

#[test]
fn a_set_gets_different_signatures() {
    let first = auto("club", |_| {}).ideas.unwrap();
    let sig: Vec<String> = first.picked.iter().filter(|x| x.signature).map(|x| x.id.clone()).collect();
    let next = auto("club", |i| i.recent = sig.clone()).ideas.unwrap();
    let sig2: Vec<String> = next.picked.iter().filter(|x| x.signature).map(|x| x.id.clone()).collect();
    assert_ne!(sig, sig2, "the next track repeats the same signatures");
}

#[test]
fn catalog_lists_ideas_and_the_table() {
    let c = ideas::catalog();
    assert_eq!(c["ideas"].as_array().unwrap().len(), ideas::all().count());
    assert!(c["compat"].as_array().unwrap().len() >= 20);
}

#[test]
fn generation_stays_fast() {
    let mut p = GenParams::preset("club");
    p.ideas = IdeaParams::auto();
    let _ = generate_with(story(), &p);
    let mut ts = vec![];
    for k in 0..15 {
        p.seed = k;
        let t0 = std::time::Instant::now();
        let _ = generate_with(story(), &p);
        ts.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    ts.sort_by(|a, b| a.total_cmp(b));
    let med = ts[ts.len() / 2];
    // debug build: generous; the release eval prints the real number (< 1 ms median)
    assert!(med < 50.0, "median {med:.2} ms");
}
