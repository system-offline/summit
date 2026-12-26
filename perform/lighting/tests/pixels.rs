//! Pixel bars: the 53-ch venue variant and its address plan, parity with the 8-ch MAIN for old
//! shows, every pattern rendering per cell, deck mix + live overrides on cells, live triggers,
//! the Build fill meter, the generator pass.
use std::sync::Arc;

use perform_lighting::analysis::{Analysis, BeatCurves, Segment};
use perform_lighting::live::{LiveCmd, Override, OverrideKind};
use perform_lighting::pixels::live::{PixelCmd, PxTrigger};
use perform_lighting::pixels::venue::{address_plan, pixel_bars_venue};
use perform_lighting::pixels::{Pattern, PixelFx};
use perform_lighting::render::DeckShow;
use perform_lighting::show::*;
use perform_lighting::soundswitch::venues;
use perform_lighting::{DeckInput, MixInput, Renderer, Settings, Venue};

fn main_venue() -> Venue {
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/SoundSwitchVenues.bin")).unwrap();
    venues::import(&b, "MAIN", "test").unwrap()
}

fn deck(pos: f64) -> DeckInput {
    DeckInput { loaded: true, load_gen: 1, playing: true, position: pos, rate: 1.0, volume: 1.0, bpm: 120.0, beat_offset: 0.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() }
}

fn with_show(v: Venue, show: Option<Show>) -> Renderer {
    let mut r = Renderer::new(v);
    if let Some(s) = show {
        let ps = Arc::new(r.prepare(s));
        r.decks[0] = Some(DeckShow { show: ps, gen: Some(1) });
    }
    r
}

fn input(pos: f64) -> MixInput {
    MixInput { decks: perform_lighting::render::pad2([deck(pos), DeckInput::default()]), crossfader: 0.5, published_at: 0.0 }
}

fn beats_show(tracks: Vec<GroupTrack>) -> Show {
    let mut s = Show::new(ShowMeta { track_id: "px".into(), bpm: 120.0, generator: "t".into(), ..Default::default() });
    s.timebase = Timebase::Beats;
    s.tracks = tracks;
    s
}

fn pixel_cue(start: f64, end: f64, fx: PixelFx) -> Cue {
    Cue { start, end, color: Color::rgb(255, 0, 80), intensity: 1.0, effect: Some(Effect::Pixel(Box::new(fx))), ..Default::default() }
}

fn bar_ids(v: &Venue) -> Vec<usize> {
    v.resolve_group("bars")
}

/// DMX of one bar's 16 cells (R, G, B) and its dimmer.
fn bar_cells(r: &Renderer, fi: usize) -> (u8, Vec<[u8; 3]>) {
    let f = &r.venue.fixtures[fi];
    let u = &r.universes.iter().find(|(n, _)| *n == f.universe).unwrap().1;
    let a = f.address as usize - 1;
    let cells = (0..16).map(|c| [u[a + 1 + 3 * c], u[a + 2 + 3 * c], u[a + 3 + 3 * c]]).collect();
    (u[a], cells)
}

#[test]
fn address_plan_keeps_four_bars_and_moves_the_centre() {
    let main = main_venue();
    let plan = address_plan(&main);
    let addrs: Vec<(u32, u16, u16)> = plan.iter().map(|p| (p.0, p.2, p.3)).collect();
    assert_eq!(addrs, vec![(1404, 101, 101), (1403, 154, 154), (1402, 207, 207), (1401, 260, 260), (1400, 268, 313)]);
    let v = pixel_bars_venue(&main).unwrap();
    assert!(v.check().is_empty(), "{:?}", v.check());
    assert_eq!(v.universes(), vec![0, 1]);
    for fi in bar_ids(&v) {
        let f = &v.fixtures[fi];
        assert_eq!((f.cells, f.footprint()), (16, 53));
        assert!(perform_lighting::pixels::is_pixel_fixture(f));
        assert!(f.address + 52 <= 512);
    }
    // wedges untouched
    for (a, b) in main.fixtures.iter().zip(&v.fixtures).filter(|(a, _)| a.kind == "wedge") {
        assert_eq!(a, b);
    }
}

#[test]
fn old_shows_render_the_same_on_pixel_bars() {
    // a v1 show + the autoloop: every bar cell = the 8-ch bar's RGB, dimmer equal, wedges byte-identical
    let main = main_venue();
    let px = pixel_bars_venue(&main).unwrap();
    let mut show = beats_show(vec![]);
    show.tracks.push(GroupTrack {
        group: "bars".into(),
        cues: vec![Cue { start: 0.0, end: 16.0, color: Color::rgb(10, 200, 90), intensity: 0.7, effect: Some(Effect::Chase { colors: vec![Color::rgb(255, 0, 0), Color::rgb(0, 0, 255)], step_beats: 1.0, spread: 1.0, direction: Direction::Forward, fade: 0.3 }), ..Default::default() }],
    });
    show.tracks.push(GroupTrack { group: "wedges".into(), cues: vec![Cue { start: 0.0, end: 16.0, color: Color::rgb(255, 40, 0), intensity: 0.5, intensity_to: Some(1.0), ..Default::default() }] });
    for s in [Some(show), None] {
        let mut a = with_show(main.clone(), s.clone());
        let mut b = with_show(px.clone(), s.clone());
        let set = Settings { master: 0.8, ..Default::default() };
        for k in 0..60 {
            let t = k as f64 * 0.117;
            a.render(&input(t), t, &set);
            b.render(&input(t), t, &set);
            for (fa, fb) in main.fixtures.iter().zip(&px.fixtures) {
                let ua = &a.universes.iter().find(|(n, _)| *n == fa.universe).unwrap().1;
                let ub = &b.universes.iter().find(|(n, _)| *n == fb.universe).unwrap().1;
                let ia = fa.address as usize - 1;
                let ib = fb.address as usize - 1;
                if fa.kind == "wedge" {
                    assert_eq!(&ua[ia..ia + 10], &ub[ib..ib + 10]);
                } else {
                    assert_eq!(ua[ia], ub[ib], "dimmer t={t}");
                    for c in 0..16 {
                        assert_eq!(&ua[ia + 1..ia + 4], &ub[ib + 1 + 3 * c..ib + 4 + 3 * c], "bar {} cell {c} t={t}", fa.id);
                    }
                    assert_eq!(&ub[ib + 49..ib + 53], &[0, 0, 0, 0], "programs / strobe rest at 0");
                }
            }
        }
    }
}

#[test]
fn every_pattern_renders_per_cell_and_moves() {
    let v = pixel_bars_venue(&main_venue()).unwrap();
    let bars = bar_ids(&v);
    for p in Pattern::ALL {
        let mut fx = PixelFx::preset(p);
        if p == Pattern::Particles {
            fx.direction = perform_lighting::pixels::PxDir::Out;
        }
        let show = beats_show(vec![GroupTrack { group: "bars".into(), cues: vec![pixel_cue(0.0, 32.0, fx)] }]);
        let mut r = with_show(v.clone(), Some(show));
        let set = Settings { autoloop: None, ..Default::default() };
        let mut frames: Vec<Vec<[u8; 3]>> = vec![];
        let mut lit_any = false;
        let mut varied = false;
        for k in 0..64 {
            let t = 0.05 + k as f64 * 0.1; // beats 0.1 … 12.7 at 120 BPM
            r.render(&input(t), t, &set);
            let mut all = vec![];
            for &fi in &bars {
                let (dim, cells) = bar_cells(&r, fi);
                if dim > 0 && cells.iter().any(|c| c.iter().any(|&x| x > 0)) {
                    lit_any = true;
                }
                all.extend(cells);
            }
            if all.iter().any(|c| c != &all[0]) {
                varied = true;
            }
            frames.push(all);
        }
        assert!(lit_any, "{p:?} never lights");
        assert!(varied, "{p:?} never differs between cells");
        let changes = frames.windows(2).filter(|w| w[0] != w[1]).count();
        let min = if p == Pattern::Lightning { 2 } else { 5 }; // a few strikes in 12 beats
        assert!(changes > min, "{p:?} barely moves ({changes} changes)");
    }
}

#[test]
fn pixel_cues_on_the_8ch_rig_render_per_bar() {
    let v = main_venue();
    let show = beats_show(vec![GroupTrack { group: "all".into(), cues: vec![pixel_cue(0.0, 32.0, PixelFx::preset(Pattern::Shockwave))] }]);
    let mut r = with_show(v.clone(), Some(show));
    let set = Settings { autoloop: None, ..Default::default() };
    let mut seen = std::collections::HashSet::new();
    for k in 0..40 {
        let t = k as f64 * 0.05;
        r.render(&input(t), t, &set);
        let w: Vec<u32> = r.looks.iter().map(|l| (l.intensity * 10.0) as u32).collect();
        seen.insert(w);
    }
    assert!(seen.len() > 5, "the ring sweeps across bars and wedges");
}

#[test]
fn live_overrides_apply_to_whole_bars() {
    let v = pixel_bars_venue(&main_venue()).unwrap();
    let show = beats_show(vec![GroupTrack { group: "bars".into(), cues: vec![pixel_cue(0.0, 64.0, PixelFx::preset(Pattern::Plasma))] }]);
    let mut r = with_show(v.clone(), Some(show));
    let set = Settings { autoloop: None, ..Default::default() };
    r.render(&input(1.0), 1.0, &set);
    let fi = bar_ids(&v)[2];
    let (_, before) = bar_cells(&r, fi);
    r.command(LiveCmd::Press(Override::new("bo", OverrideKind::Blackout)), 1.0);
    r.render(&input(1.02), 1.02, &set);
    r.render(&input(1.5), 1.5, &set);
    let (dim, cells) = bar_cells(&r, fi);
    assert!(dim == 0 || cells.iter().all(|c| c == &[0, 0, 0]), "blackout darkens every cell");
    r.command(LiveCmd::Release("bo".into()), 1.5);
    r.command(LiveCmd::Press(Override::new("c", OverrideKind::Color { color: Color::rgb(0, 0, 255) })), 1.5);
    for k in 0..20 {
        let t = 2.0 + k as f64 * 0.05;
        r.render(&input(t), t, &set);
    }
    let (_, cells) = bar_cells(&r, fi);
    assert!(cells.iter().all(|c| c[0] == 0 && c[1] == 0), "colour override recolours the cells: {cells:?}");
    let ints: std::collections::HashSet<u8> = cells.iter().map(|c| c[2]).collect();
    assert!(ints.len() > 1, "…keeping the pattern's per-cell levels");
    assert_ne!(before, cells);
    let master = Settings { autoloop: None, master: 0.0, ..Default::default() };
    r.render(&input(3.0), 3.0, &master);
    let (dim, _) = bar_cells(&r, fi);
    assert_eq!(dim, 0);
}

#[test]
fn live_triggers_layer_on_top_and_end() {
    let v = pixel_bars_venue(&main_venue()).unwrap();
    let mut r = with_show(v.clone(), None);
    let set = Settings { autoloop: None, ..Default::default() };
    r.render(&input(0.0), 0.0, &set);
    assert!(r.looks.iter().all(|l| l.intensity == 0.0));
    for p in [Pattern::Shockwave, Pattern::Waterfall, Pattern::Bounce] {
        r.command(LiveCmd::Pixel(PixelCmd::Trigger(PxTrigger::signature(p))), 0.0);
        let mut lit = 0;
        let mut t = 0.0;
        // 120 BPM: run 6 s = 12 beats (longer than every signature trigger)
        while t < 6.0 {
            t += 1.0 / 44.0;
            r.render(&input(0.0), t, &set);
            if bar_ids(&v).iter().any(|&fi| bar_cells(&r, fi).1.iter().any(|c| c.iter().any(|&x| x > 0)) && bar_cells(&r, fi).0 > 0) {
                lit += 1;
            }
        }
        assert!(lit > 20, "{p:?} lit {lit} frames");
        assert!(r.px.live.is_empty(), "{p:?} ended");
        r.render(&input(0.0), t + 0.1, &set);
        assert!(r.looks.iter().all(|l| l.intensity == 0.0), "{p:?} leaves the rig dark");
    }
    // held + release
    let mut tr = PxTrigger::signature(Pattern::Waterfall);
    tr.hold = true;
    r.command(LiveCmd::Pixel(PixelCmd::Trigger(tr)), 10.0);
    for k in 0..200 {
        r.render(&input(0.0), 10.0 + k as f64 / 44.0, &set);
    }
    assert!(!r.px.live.is_empty());
    r.command(LiveCmd::Pixel(PixelCmd::Release("waterfall".into())), 15.0);
    for k in 0..30 {
        r.render(&input(0.0), 15.0 + k as f64 / 44.0, &set);
    }
    assert!(r.px.live.is_empty());
}

#[test]
fn build_cue_is_a_fill_meter_on_pixel_bars() {
    let v = pixel_bars_venue(&main_venue()).unwrap();
    let bp = perform_lighting::build::BuildParams { strobe: 0.0, movement: 0.0, ..Default::default() };
    let show = beats_show(vec![GroupTrack { group: "all".into(), cues: vec![Cue { start: 0.0, end: 32.0, color: Color::rgb(255, 0, 0), intensity: 1.0, effect: Some(Effect::Build(bp)), ..Default::default() }] }]);
    let mut r = with_show(v.clone(), Some(show));
    let set = Settings { autoloop: None, ..Default::default() };
    let fi = bar_ids(&v)[0];
    let lit_rows = |r: &Renderer| bar_cells(r, fi).1.iter().filter(|c| c.iter().map(|&x| x as u32).sum::<u32>() > 120).count();
    r.render(&input(2.0), 2.0, &set); // beat 4 of 32
    let early = lit_rows(&r);
    r.render(&input(12.0), 12.0, &set); // beat 24 of 32
    let late = lit_rows(&r);
    assert!(early < late && late < 16, "fills up: {early} → {late}");
}

fn synth_analysis() -> Analysis {
    // 128 beats at 120 BPM: intro 16, groove 32, build 16, drop 48, outro 16; kicks every beat, snares on 2 and 4
    let bpm = 120.0;
    let n = 128;
    let beats: Vec<f64> = (0..n).map(|i| i as f64 * 0.5).collect();
    let seg = |kind, s: usize, e: usize, energy: f32| Segment { kind, start: s as f64 * 0.5, end: e as f64 * 0.5, start_beat: s, end_beat: e, bars: (e - s) / 4, energy, low: 0.8, high: 0.5, trend: 0.0, reason: "test".into(), cuts: vec![] };
    let mut a = Analysis::default();
    a.bpm = bpm;
    a.bpm_given = true;
    a.beats_per_bar = 4;
    a.duration = n as f64 * 0.5;
    a.duration_ms = a.duration * 1000.0;
    a.beats = beats.clone();
    a.bars = beats.iter().step_by(4).copied().collect();
    a.sections = vec![
        seg(SectionKind::Intro, 0, 16, 0.3),
        seg(SectionKind::Verse, 16, 48, 0.6),
        seg(SectionKind::Build, 48, 64, 0.7),
        seg(SectionKind::Drop, 64, 112, 0.95),
        seg(SectionKind::Outro, 112, 128, 0.4),
    ];
    a.curves = BeatCurves { low: vec![0.8; n], mid: vec![0.5; n], high: vec![0.6; n], loudness: vec![0.7; n], loudness_db: vec![-10.0; n], novelty: vec![0.0; n] };
    a.kicks = beats.clone();
    a.onsets = beats.iter().map(|b| b + 0.25).collect();
    a
}

#[test]
fn generator_adds_pixel_patterns_with_reasons() {
    let a = synth_analysis();
    // busy club params (the retired Party preset's values): bars run patterns in the drops
    let mut p = perform_lighting::generate::GenParams {
        intensity: 0.95,
        colour_variety: 0.85,
        strobe: 0.6,
        movement: 0.85,
        build_drama: 0.8,
        pixels: perform_lighting::pixels::gen::PixelStyle { amount: 0.9, variety: 0.9 },
        ..perform_lighting::generate::GenParams::preset("club")
    };
    // [motif] with the motif on, the drop's pixel pattern is the motif's peak pattern
    let ms = perform_lighting::generate::generate_with(&a, &p);
    let m = ms.motif.as_ref().expect("a motif");
    let ds = ms.sections.iter().find(|s| s.kind == SectionKind::Drop).unwrap().start;
    let dp: Vec<Pattern> = ms.tracks.iter().flat_map(|t| &t.cues).filter(|c| c.start >= ds && c.start < ds + 48.0).filter_map(|c| if let Some(Effect::Pixel(f)) = &c.effect { Some(f.pattern) } else { None }).collect();
    assert!(!dp.is_empty() && dp.iter().all(|x| Some(*x) == m.px_peak || *x == Pattern::Spectrum), "{dp:?} vs {:?}", m.px_peak);
    // the classic pools (cohesion 0): the drop opens with the shockwave
    p.cohesion = 0.0;
    p.pixels.amount = 1.0;
    let show = perform_lighting::generate::generate_with(&a, &p);
    let px: Vec<&Cue> = show.tracks.iter().flat_map(|t| &t.cues).filter(|c| matches!(c.effect, Some(Effect::Pixel(_)))).collect();
    assert!(px.len() >= 3, "{} pixel cues", px.len());
    assert!(show.sections.iter().any(|s| s.why.contains("pixel bars:")));
    // the drop's first phrase is the shockwave, with the kicks as events
    let drop_start = show.sections.iter().find(|s| s.kind == SectionKind::Drop).unwrap().start;
    let first = px.iter().find(|c| c.start == drop_start).expect("a pixel cue on the drop");
    match &first.effect {
        Some(Effect::Pixel(f)) => {
            assert_eq!(f.pattern, Pattern::Shockwave);
            assert!(f.events.as_ref().unwrap().kicks.len() >= 16);
        }
        _ => unreachable!(),
    }
    // the pixel track sits on the bars above their regular cues, under the accents
    let gi: Vec<&str> = show.tracks.iter().map(|t| t.group.as_str()).collect();
    let pi = show.tracks.iter().position(|t| t.cues.iter().any(|c| matches!(c.effect, Some(Effect::Pixel(_))))).unwrap();
    assert_eq!(gi[pi], "bars");
    assert!(gi[..pi].contains(&"bars"));
    // round trip + amount 0 = no pixel cues
    let back = Show::from_json(&show.to_json()).unwrap();
    assert_eq!(back, show);
    p.pixels.amount = 0.0;
    let none = perform_lighting::generate::generate_with(&a, &p);
    assert!(!none.tracks.iter().flat_map(|t| &t.cues).any(|c| matches!(c.effect, Some(Effect::Pixel(_)))));
}
