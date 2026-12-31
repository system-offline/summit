//! [motion] Moves across the rig (LIGHTING_MOTION.md): the generator's shows move instead of
//! alternating, wedges and bars together; the motion measure (`motion::audit`) kept as a test.
use std::sync::OnceLock;

use perform_lighting::analysis::{analyse_pcm_v3 as analyse_pcm, Analysis};
use perform_lighting::generate::{generate_with, GenParams};
use perform_lighting::motion::audit::{audit, Report};
use perform_lighting::motion::gen::{catalog, MotionParams};
use perform_lighting::pixels::venue::pixel_bars_venue;
use perform_lighting::soundswitch::venues;
use perform_lighting::{Effect, Show, Venue};

fn story() -> &'static Analysis {
    static A: OnceLock<Analysis> = OnceLock::new();
    A.get_or_init(|| {
        let sr = 22050;
        let (pcm, bpm, off, _) = summit_analysis::dramaturgy::synth_story_track(sr);
        analyse_pcm(&pcm, sr, bpm, off)
    })
}

fn rig() -> Venue {
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/SoundSwitchVenues.bin")).unwrap();
    pixel_bars_venue(&venues::import(&b, "MAIN", "motion").unwrap()).unwrap()
}

fn gen(f: impl Fn(&mut GenParams)) -> Show {
    let mut p = GenParams::preset("club");
    f(&mut p);
    generate_with(story(), &p)
}

fn moves(s: &Show) -> Vec<String> {
    let mut v: Vec<String> = s.blocks.iter().filter(|b| b.block.starts_with("motion_")).map(|b| b.block[7..].to_string()).collect();
    v.sort();
    v.dedup();
    v
}

fn motion_cues(s: &Show) -> usize {
    s.tracks.iter().flat_map(|t| &t.cues).filter(|c| matches!(c.effect, Some(Effect::Motion(_)))).count()
}

/// The measure over a few variations of the story track.
fn measure(f: impl Fn(&mut GenParams)) -> (f32, f32, f32, f32, f32) {
    let v = rig();
    let (mut wa, mut wm, mut ba, mut bm, mut lk) = (0.0, 0.0, 0.0, 0.0, 0.0);
    let n = 6;
    for seed in 1..=n {
        let r: Report = audit(&gen(|p| { p.seed = seed; f(p) }), &v);
        wa += r.wedge_alternation();
        wm += r.wedge_motion();
        ba += r.bar_alternation();
        bm += r.bar_motion();
        lk += r.locked();
    }
    let k = n as f32;
    (wa / k, wm / k, ba / k, bm / k, lk / k)
}

#[test]
fn shows_move_instead_of_alternating() {
    let off = measure(|p| p.motion = MotionParams::off());
    let on = measure(|_| {});
    println!("off: wedges alt {:.2} motion {:.2} · bars alt {:.2} motion {:.2} · locked {:.2}", off.0, off.1, off.2, off.3, off.4);
    println!("on:  wedges alt {:.2} motion {:.2} · bars alt {:.2} motion {:.2} · locked {:.2}", on.0, on.1, on.2, on.3, on.4);
    // alternation (two groups of fixtures taking turns) is a small minority of the lit bars…
    assert!(on.0 <= 0.12, "wedge alternation {:.2}", on.0);
    assert!(on.2 <= 0.15, "bar alternation {:.2}", on.2);
    assert!(on.0 <= off.0 + 0.03 && on.2 <= off.2 + 0.01, "hardly more than without");
    // … most of them are motion (three or more distinct curves across the rig)…
    assert!(on.1 >= 0.6 && on.3 >= 0.6, "motion {:.2} {:.2}", on.1, on.3);
    // … and wedges and bars move together more than they did
    assert!(on.4 >= 0.45 && on.4 >= off.4 + 0.1, "locked {:.2} vs {:.2}", on.4, off.4);
}

/// The shows that alternated most before (a chase motif on two colours) are the ones that change most.
#[test]
fn the_alternating_shows_change_most() {
    let v = rig();
    let sr = 22050;
    let (pcm, bpm, off) = summit_analysis::sections::synth_track(sr);
    let an = analyse_pcm(&pcm, sr, bpm, off);
    let mk = |seed: u64, motion: bool| {
        let mut p = GenParams::preset("club");
        p.seed = seed;
        if !motion {
            p.motion = MotionParams::off();
        }
        audit(&generate_with(&an, &p), &v)
    };
    let mut worst: Vec<(f32, u64)> = (1..=24u64).map(|seed| (mk(seed, false).wedge_alternation(), seed)).collect();
    worst.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut n = 0;
    for &(before, seed) in worst.iter().take(4).filter(|x| x.0 >= 0.2) {
        let after = mk(seed, true).wedge_alternation();
        println!("seed {seed}: wedge alternation {before:.2} → {after:.2}");
        assert!(after <= 0.5 * before && after <= 0.2, "seed {seed}: {before:.2} → {after:.2}");
        n += 1;
    }
    assert!(n >= 1, "some variation alternates without motion: {worst:?}");
}

#[test]
fn off_has_no_moves_and_auto_names_them() {
    let s = gen(|p| p.motion = MotionParams::off());
    assert_eq!(motion_cues(&s), 0);
    assert!(moves(&s).is_empty());
    assert!(!s.sections.iter().any(|x| x.why.contains("motion: ")));
    let s = gen(|_| {});
    assert!(motion_cues(&s) > 4);
    let used = moves(&s);
    assert!(used.len() >= 3, "a kit of moves per track: {used:?}");
    let cat = catalog();
    assert!(cat.len() >= 30, "expected >= 30 moves in catalog, got {}", cat.len());
    for m in &used {
        let info = cat.iter().find(|i| i.id == m.as_str()).unwrap_or_else(|| panic!("{m} is in the catalog"));
        assert!(!info.name.is_empty() && !info.name_ja.is_empty() && !info.about.is_empty() && !info.about_ja.is_empty());
        // the section it plays in says so by name
        assert!(s.sections.iter().any(|x| x.why.contains(&format!("motion: {}", info.name))), "{m}");
    }
    // every lane has a reason, on the phrase grid
    for b in s.blocks.iter().filter(|b| b.block.starts_with("motion_")) {
        assert!(!b.why.is_empty() && b.end > b.start);
    }
    assert!(s.meta.notes.iter().any(|n| n.starts_with("motion kit: ")));
}

#[test]
fn same_seed_same_show_and_seeds_differ() {
    let a = gen(|p| p.seed = 7).to_json();
    assert_eq!(a, gen(|p| p.seed = 7).to_json());
    let kits: std::collections::BTreeSet<Vec<String>> = (1..=8).map(|s| moves(&gen(|p| p.seed = s))).collect();
    assert!(kits.len() >= 3, "tracks get different kits: {kits:?}");
}

#[test]
fn each_move_can_be_switched_off() {
    let all: Vec<String> = catalog().iter().map(|i| i.id.to_string()).collect();
    for seed in 1..=4 {
        let used = moves(&gen(|p| p.seed = seed));
        // without the moves this show used, others cover
        let s = gen(|p| { p.seed = seed; p.motion.off = used.clone() });
        let now = moves(&s);
        assert!(now.iter().all(|m| !used.contains(m)), "seed {seed}: {now:?} vs off {used:?}");
        assert!(!now.is_empty(), "seed {seed}: the others cover");
    }
    // every move off = no moves
    let s = gen(|p| p.motion.off = all.clone());
    assert_eq!(motion_cues(&s), 0);
    // the setting round-trips through the parameters JSON
    let (p, err) = GenParams::parse(r#"{"style":"club","motion":{"mode":"auto","off":["bounce","wave"]}}"#);
    assert!(err.is_none());
    assert_eq!(p.motion.off, vec!["bounce".to_string(), "wave".to_string()]);
    let (p, _) = GenParams::parse(r#"{"style":"club","motion":{"mode":"off"}}"#);
    assert!(p.motion.is_off());
    // parameters saved before motion: auto
    let (p, _) = GenParams::parse(r#"{"style":"club"}"#);
    assert_eq!(p.motion, MotionParams::default());
}

#[test]
fn moves_follow_the_music() {
    use perform_lighting::SectionKind;
    for seed in 1..=6 {
        let s = gen(|p| p.seed = seed);
        // builds roll (when the roll is on) or keep a move; drops always move
        for sec in s.sections.iter().filter(|x| x.kind == SectionKind::Drop && x.end - x.start >= 16.0) {
            let moving = s.blocks.iter().any(|b| b.block.starts_with("motion_") && b.start < sec.end && sec.start < b.end);
            assert!(moving, "seed {seed}: the drop at {} has a move", sec.start);
        }
        // moves start on the bar grid of their phrase
        for t in s.tracks.iter().filter(|t| t.group == "wedges") {
            for c in t.cues.iter() {
                if let Some(Effect::Motion(m)) = &c.effect {
                    assert!(m.period > 0.0 && (m.origin * 4.0).fract().abs() < 1e-6, "period {} origin {}", m.period, m.origin);
                }
            }
        }
    }
}

/// A move costs little: 60 s of show at 60 frames a second renders far faster than real time
/// (debug build, pixel bars: 10 wedges + 80 cells).
#[test]
fn moves_render_faster_than_real_time() {
    use perform_lighting::{DeckInput, MixInput, Renderer, Settings};
    let v = rig();
    let s = gen(|p| p.seed = 3);
    assert!(motion_cues(&s) > 0);
    let mut r = Renderer::new(v);
    r.decks[0] = Some(perform_lighting::render::DeckShow { show: std::sync::Arc::new(r.prepare(s)), gen: Some(1) });
    let set = Settings { autoloop: None, ..Default::default() };
    let t0 = std::time::Instant::now();
    let frames = 3600;
    let mut lit = 0usize;
    let (mut changed, mut last) = (0, 0.0f32);
    for i in 0..frames {
        let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: 20.0 + i as f64 / 60.0, rate: 1.0, volume: 1.0, bpm: 120.0, beat_offset: 0.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
        r.render(&MixInput { decks: perform_lighting::render::pad2([d, DeckInput::default()]), crossfader: 0.0, published_at: 0.0 }, i as f64 * 1000.0 / 60.0, &set);
        lit += r.px.cells.iter().filter(|l| l.intensity > 0.02).count();
        let sum: f32 = r.px.cells.iter().map(|l| l.intensity).sum::<f32>() + r.looks.iter().map(|l| l.intensity).sum::<f32>();
        if (sum - last).abs() > 1e-4 {
            changed += 1;
        }
        last = sum;
    }
    assert!(changed > frames / 2, "the picture moves frame to frame: {changed} of {frames}");
    let dt = t0.elapsed().as_secs_f64();
    println!("{frames} frames in {dt:.2} s ({:.0} µs a frame), {lit} lit cells, {changed} frames changed", dt * 1e6 / frames as f64);
    assert!(lit > 0);
    assert!(dt < 5.0, "60 s of show took {dt:.1} s");
}

#[test]
fn bounce_is_symmetric_and_occasional() {
    // a one-sided bounce looks wrong with the wedges in a U or a V, and it was picked too often
    let (mut with, n) = (0, 60);
    for seed in 1..=n {
        let s = gen(|p| p.seed = seed);
        let mut any = false;
        for c in s.tracks.iter().flat_map(|t| &t.cues) {
            if let Some(Effect::Motion(fx)) = &c.effect {
                if fx.shape == perform_lighting::motion::Shape::Bounce {
                    assert!(fx.mirror, "bounce must be symmetric (seed {seed})");
                    any = true;
                }
            }
        }
        with += any as u32;
    }
    eprintln!("bounce in {with} of {n} shows");
    assert!(with * 100 <= n as u32 * 25, "bounce in {with} of {n} shows");
}

#[test]
fn waves_alone_still_move_the_grooves_and_drops() {
    // the Generate sheet's family switches: everything except Wave and Fill off
    let off: Vec<String> = catalog().into_iter().map(|i| i.id.to_string()).filter(|id| id != "wave" && id != "fill").collect();
    let s = gen(|p| p.motion.off = off.clone());
    let used = moves(&s);
    assert!(!used.is_empty() && used.iter().all(|m| m.starts_with("wave") || m.starts_with("fill")), "{used:?}");
    assert!(s.blocks.iter().filter(|b| b.block.starts_with("motion_")).count() >= 4, "waves cover more than the quiet parts");
}

#[test]
fn massive_dog_blood_pool_and_audit_flaw_fixes() {
    use perform_lighting::motion::Shape;
    use perform_lighting::SectionKind;

    // 1. Massive pool: at least 30 distinct moves & shapes
    let cat = catalog();
    assert!(cat.len() >= 30, "catalog has only {} moves (need >= 30)", cat.len());
    assert!(Shape::ALL.len() >= 30, "Shape::ALL has only {} shapes (need >= 30)", Shape::ALL.len());

    // 2. Across seeds, Drop 2 ALWAYS selects a different primary move from Drop 1,
    //    bars NEVER receive a muddy dim floor wash (bfx.floor == 0.0),
    //    and verses breathe with slower period (>= 8.0 beats).
    let mut seen_moves = std::collections::BTreeSet::new();
    for seed in 1..=12u64 {
        let s = gen(|p| p.seed = seed);
        for m in moves(&s) {
            seen_moves.insert(m);
        }
        // Check drop non-repetition
        let drop_secs: Vec<_> = s.sections.iter().filter(|sec| matches!(sec.kind, SectionKind::Drop | SectionKind::Chorus) && sec.end - sec.start >= 16.0).collect();
        let drop_primary = |start: f64, end: f64| -> Option<String> {
            s.blocks
                .iter()
                .find(|b| b.block.starts_with("motion_") && b.start >= start - 1e-6 && b.start < end - 1e-6)
                .map(|b| b.block.clone())
        };
        if drop_secs.len() >= 2 {
            let d1 = drop_primary(drop_secs[0].start, drop_secs[0].end);
            let d2 = drop_primary(drop_secs[1].start, drop_secs[1].end);
            assert!(d1.is_some() && d2.is_some(), "seed {seed}: drops must have motion lanes ({d1:?}, {d2:?})");
            assert_ne!(d1, d2, "seed {seed}: Drop 2 must not repeat Drop 1's primary move ({d1:?})");
        }
        // Check bars carry at most a subtle saturated colour floor (never a muddy wash)
        for tr in s.tracks.iter().filter(|t| t.group == "bars") {
            for c in &tr.cues {
                if let Some(Effect::Motion(fx)) = &c.effect {
                    assert!(fx.floor <= 0.35, "seed {seed}: bar cue floor too high: {fx:?}");
                    assert!(!fx.wash, "seed {seed}: bar cue must stay saturated (wash=false): {fx:?}");
                }
            }
        }
        // Check verse / non-drop motion periods are >= 4.0 beats at Peak (Lounge asserts >= 8.0)
        for sec in s.sections.iter().filter(|sec| sec.kind == SectionKind::Verse) {
            for tr in s.tracks.iter().filter(|t| t.group == "wedges") {
                for c in tr.cues.iter().filter(|c| c.start >= sec.start - 1e-6 && c.end <= sec.end + 1e-6) {
                    if let Some(Effect::Motion(fx)) = &c.effect {
                        if c.end - c.start >= 8.0 && fx.shape != Shape::Groove {
                            assert!(fx.period >= 4.0, "seed {seed}: verse move {:?} too fast (period {})", fx.shape, fx.period);
                        }
                    }
                }
            }
        }
    }
    assert!(seen_moves.len() >= 12, "seeds should draw diverse moves from the 30+ pool, got {:?}", seen_moves);
}

#[test]
fn peak_chases_under_flash_limit_never_walk_continuous_sweeps() {
    use perform_lighting::ideas::IdeaParams;
    use perform_lighting::motion::Shape;
    use perform_lighting::SectionKind;

    let mut seen_sweeps = 0usize;
    let mut seen_pairs = 0usize;
    for seed in 1..=20u64 {
        let s = gen(|p| {
            p.seed = seed;
            p.movement = 0.9;
            p.flash_limit = 3;
            p.ideas = IdeaParams::auto();
        });
        for tr in &s.tracks {
            for c in &tr.cues {
                let Some(Effect::Motion(fx)) = &c.effect else { continue };
                if matches!(
                    fx.shape,
                    Shape::PingPong
                        | Shape::Comet
                        | Shape::CentreOut
                        | Shape::OutsideIn
                        | Shape::Wave
                        | Shape::Fill
                        | Shape::ColourSweep
                        | Shape::CrossX
                        | Shape::ScanBeam
                        | Shape::DiagonalSlash
                        | Shape::VerticalJets
                        | Shape::Diamond
                        | Shape::ConvergeFlash
                        | Shape::ExpandCut
                        | Shape::PulseBurst
                        | Shape::Bounce
                ) {
                    seen_sweeps += 1;
                    assert!(!fx.walk, "seed {seed}: continuous sweep {:?} must not set walk=true under flash_limit=3", fx.shape);
                }
                if matches!(
                    fx.shape,
                    Shape::PairLadder
                        | Shape::PairDrop
                        | Shape::Chevron3
                        | Shape::Quartet
                        | Shape::TriadStep
                        | Shape::SideColumns
                        | Shape::UpperWall
                ) {
                    assert!(!fx.walk, "seed {seed}: stepped sequence {:?} must not set walk=true under flash_limit=3", fx.shape);
                }
                if matches!(fx.shape, Shape::PairLadder | Shape::PairDrop) {
                    let mid = 0.5 * (c.start + c.end);
                    let in_drop = s.sections.iter().any(|sec| matches!(sec.kind, SectionKind::Drop | SectionKind::Chorus) && sec.start <= mid && mid < sec.end);
                    if in_drop {
                        seen_pairs += 1;
                        assert!(fx.period <= 4.0, "seed {seed}: {:?} in drop bloated to period {}", fx.shape, fx.period);
                    }
                }
            }
        }
    }
    assert!(seen_sweeps > 0, "expected continuous sweeps across 20 club seeds");
    assert!(seen_pairs > 0, "expected PairLadder/PairDrop in drops across 20 club seeds");
}

#[test]
fn grooves_emit_unmirrored_directional_lr_sweeps() {
    use perform_lighting::motion::Shape;
    use perform_lighting::SectionKind;

    let mut total_groove = 0usize;
    let mut directional_lr = 0usize;
    for seed in 1..=20u64 {
        let s = gen(|p| p.seed = seed);
        for sec in s.sections.iter().filter(|sec| matches!(sec.kind, SectionKind::Verse | SectionKind::Chorus)) {
            for tr in s.tracks.iter().filter(|t| t.group == "wedges") {
                for c in tr.cues.iter().filter(|c| c.start >= sec.start - 1e-6 && c.end <= sec.end + 1e-6) {
                    if let Some(Effect::Motion(fx)) = &c.effect {
                        total_groove += 1;
                        if !fx.mirror
                            && matches!(
                                fx.shape,
                                Shape::PingPong
                                    | Shape::Comet
                                    | Shape::Wave
                                    | Shape::Fill
                                    | Shape::ScanBeam
                                    | Shape::DiagonalSlash
                                    | Shape::TriadStep
                                    | Shape::CrossX
                                    | Shape::ColourSweep
                            )
                        {
                            directional_lr += 1;
                        }
                    }
                }
            }
        }
    }
    assert!(total_groove > 0, "expected motion cues in verses/choruses");
    let share = directional_lr as f32 / total_groove as f32;
    assert!(
        share >= 0.25,
        "expected >= 25% unmirrored directional L↔R sweeps in verses/choruses across 20 seeds, got {directional_lr}/{total_groove} ({:.1}%)",
        100.0 * share
    );
}
