//! Building blocks, batch 2 (LIGHTING_BLOCKS_2.md; `src/blocks2/`): each block on a synthetic track
//! with a story (`synth_story_track`: groove A, drop B, an exposed lead after the first drop, a
//! riser, drop B again), parity for shows that don't use them, renderer output tuning.
use std::sync::{Arc, OnceLock};

use perform_lighting::analysis::{analyse_pcm_v3 as analyse_pcm, Analysis}; // [fuse] generator fixtures: v3 sections
use perform_lighting::blocks2::gen::{simulate_body, PhysicsBody};
use perform_lighting::blocks2::output::{CalibrationFile, DitherMode, OutputTuning, ProfileCal};
use perform_lighting::blocks2::{oklab, SectionMark};
use perform_lighting::generate::{generate, generate_with, sample_rig, GenParams, STYLES};
use perform_lighting::render::DeckShow;
use perform_lighting::show::*;
use perform_lighting::venue::{ChannelKind, Venue};
use perform_lighting::{DeckInput, MixInput, Renderer, Settings};

fn story() -> &'static Analysis {
    static A: OnceLock<Analysis> = OnceLock::new();
    A.get_or_init(|| {
        let sr = 22050;
        let (pcm, bpm, off, _) = summit_analysis::dramaturgy::synth_story_track(sr);
        analyse_pcm(&pcm, sr, bpm, off)
    })
}

fn club_with(f: impl Fn(&mut GenParams)) -> (GenParams, Show) {
    let mut p = GenParams::preset("club");
    f(&mut p);
    let s = generate_with(story(), &p);
    (p, s)
}

fn sec(show: &Show, kind: SectionKind, nth: usize) -> Section {
    show.sections.iter().filter(|s| s.kind == kind).nth(nth).cloned().unwrap_or_else(|| panic!("no {kind:?} #{nth}: {:#?}", show.sections))
}

fn mean_level(show: &Show, p: &GenParams, b0: f64, b1: f64) -> f32 {
    let cs = CompiledShow::new(show.clone());
    let (mut s, mut n) = (0.0, 0.0);
    let mut b = b0;
    while b < b1 {
        for l in sample_rig(&cs, p, 10, 5, show.to_ms(b)) {
            s += l.intensity;
            n += 1.0;
        }
        b += 0.25;
    }
    s / n
}

fn main_venue() -> Venue {
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/SoundSwitchVenues.bin")).unwrap();
    perform_lighting::soundswitch::venues::import(&b, "MAIN", "test").unwrap()
}

// ------------------------------------------------------------------ parity

#[test]
fn classic_styles_unchanged_with_blocks_off() {
    let a = story();
    for style in STYLES.iter().filter(|s| **s != "restraint") {
        let p = GenParams::preset(style);
        assert_eq!(p.emotion, 0.0);
        assert!(!p.blocks2.any_on(), "{style}: batch-2 blocks must be off by default");
        let s = generate(a, style);
        assert!(s.marks.is_empty(), "{style}");
        let json = s.to_json();
        for k in ["\"marks\"", "\"scroll\"", "\"path\"", "\"envelope\"", "\"drift\""] {
            assert!(!json.contains(k), "{style}: {k} in a classic show");
        }
        // the pass is a no-op: blocks off ≡ the show without the pass (same params, all blocks default)
        let mut q = p.clone();
        q.blocks2 = Default::default();
        assert_eq!(generate_with(a, &q), s);
    }
}

/// Old shows (no batch-2 fields) through the renderer: every DMX byte equals plain rounding of the
/// evaluated look (calibration identity, no dithering) — the pre-batch-2 output.
#[test]
fn old_shows_render_byte_identically() {
    let v = main_venue();
    let show = generate(story(), "club");
    let mut r = Renderer::new(v.clone());
    r.tuning = OutputTuning::with_calibration(&v, &CalibrationFile::default());
    let ps = Arc::new(r.prepare(show.clone()));
    assert!(!ps.b2.smooth && ps.b2.levels.is_empty());
    r.decks[0] = Some(DeckShow { show: ps.clone(), gen: Some(1) });
    let s = Settings { autoloop: None, ..Default::default() };
    let mut checked = 0;
    let mut t = 0.0;
    while t < story().duration {
        let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: t, rate: 1.0, volume: 1.0, bpm: show.meta.bpm, beat_offset: 0.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
        let inp = MixInput { decks: perform_lighting::render::pad2([d, DeckInput::default()]), crossfader: 0.5, published_at: 0.0 };
        let u = r.render(&inp, 0.0, &s).to_vec();
        for (fi, f) in v.fixtures.iter().enumerate() {
            let l = r.looks[fi];
            let univ = &u.iter().find(|x| x.0 == f.universe).unwrap().1;
            let scale = if f.has(ChannelKind::Intensity) { 1.0 } else { l.intensity };
            for ch in &f.channels {
                let want = match ch.kind {
                    ChannelKind::Intensity => (l.intensity * 255.0).round().clamp(0.0, 255.0) as u8,
                    ChannelKind::Red => (l.color[0] * scale).round().clamp(0.0, 255.0) as u8,
                    ChannelKind::Green => (l.color[1] * scale).round().clamp(0.0, 255.0) as u8,
                    ChannelKind::Blue => (l.color[2] * scale).round().clamp(0.0, 255.0) as u8,
                    ChannelKind::White => (l.color[3] * scale).round().clamp(0.0, 255.0) as u8,
                    ChannelKind::Amber => (l.color[4] * scale).round().clamp(0.0, 255.0) as u8,
                    ChannelKind::Uv => (l.color[5] * scale).round().clamp(0.0, 255.0) as u8,
                    _ => continue,
                };
                assert_eq!(univ[f.address as usize - 1 + ch.offset as usize], want, "t {t} fixture {} {:?}", f.id, ch.kind);
                checked += 1;
            }
        }
        t += 0.37;
    }
    assert!(checked > 10_000);
}

#[test]
fn white_folds_into_rgb_only_fixtures() {
    let v = main_venue();
    let t = OutputTuning::with_calibration(&v, &CalibrationFile::default());
    let wedge = v.fixtures.iter().position(|f| f.has(ChannelKind::White)).unwrap();
    let bar = v.fixtures.iter().position(|f| !f.has(ChannelKind::White)).unwrap();
    let white = [0.0, 0.0, 0.0, 255.0, 0.0, 0.0];
    assert_eq!(t.colour(wedge, white), white, "the wedge has a real white");
    let b = t.colour(bar, white);
    assert!(b[0] > 240.0 && b[1] > 220.0 && b[2] > 200.0, "bar white {b:?}");
    // a measured matrix per profile
    let mut file = CalibrationFile::default();
    file.profiles.insert(v.fixtures[bar].profile.clone(), ProfileCal { matrix: [[1.0, 0.0, 0.0], [0.0, 0.8, 0.0], [0.0, 0.0, 1.0]], ..Default::default() });
    let t = OutputTuning::with_calibration(&v, &file);
    assert_eq!(t.colour(bar, [100.0, 100.0, 100.0, 0.0, 0.0, 0.0])[1], 80.0);
    assert_eq!(t.colour(wedge, [100.0, 100.0, 100.0, 0.0, 0.0, 0.0])[1], 100.0);
    let mut t = t;
    t.dither = DitherMode::Auto;
    assert!(!t.dithering());
}

// ------------------------------------------------------------------ B2-11 Leitmotif

#[test]
fn leitmotif_returns_get_the_first_look() {
    let (_, s) = club_with(|p| {
        p.blocks2.leitmotif.on = true;
        p.blocks2.leitmotif.variation = 0.0;
        p.cohesion = 0.0; // the copy is the classic path; with the motif the grammar recalls (below)
    });
    // [motif] with the motif on, the return keeps the motif's escalation (nothing copied over it)
    let (_, m) = club_with(|p| {
        p.blocks2.leitmotif.on = true;
        p.blocks2.leitmotif.variation = 0.0;
    });
    let md2 = sec(&m, SectionKind::Drop, 1);
    assert!(md2.why.contains("motif again — Motif escalated"), "{}", md2.why);
    let (d1, d2) = (sec(&s, SectionKind::Drop, 0), sec(&s, SectionKind::Drop, 1));
    assert!(d2.why.contains("returns as motif"), "{}", d2.why);
    assert!(s.marks.iter().any(|m| m.start == d2.start && m.occurrence == Some(2)), "{:?}", s.marks);
    assert!(s.blocks.iter().any(|b| b.block == "leitmotif"));
    // drop 2's wedge cues are drop 1's, shifted
    let w = &s.tracks[0];
    let shift = d2.start - d1.start;
    let one: Vec<&Cue> = w.cues.iter().filter(|c| c.start >= d1.start && c.start < d1.end).collect();
    let two: Vec<&Cue> = w.cues.iter().filter(|c| c.start >= d2.start && c.start < d2.end).collect();
    assert_eq!(one.len(), two.len());
    for (x, y) in one.iter().zip(&two) {
        assert_eq!((x.start + shift, x.color, &x.effect), (y.start, y.color, &y.effect));
    }
    // the groove is other music: not a return
    let v = sec(&s, SectionKind::Verse, 0);
    assert!(!v.why.contains("returns as motif"), "{}", v.why);
    let label = SectionMark { start: 0.0, end: 1.0, motif: Some(1), occurrence: Some(2), level: 1.0 }.motif_label();
    assert_eq!(label.as_deref(), Some("B·2"));
}

// ------------------------------------------------------------------ B2-12 Emotional Temperature

#[test]
fn emotion_cools_minor_and_warms_major() {
    use perform_lighting::blocks2::gen::emotional_colour;
    // hue distance to blue (0.58) / amber (0.11)
    let hue = |c: Color| {
        let lab = oklab([c.r as f32, c.g as f32, c.b as f32]);
        lab[2].atan2(lab[1])
    };
    let orange = Color::rgb(255, 90, 0);
    let blue = Color::rgb(0, 60, 255);
    let blue_h = hue(Color::rgb(0, 80, 255));
    let amber_h = hue(Color::rgb(255, 160, 0));
    let d = |a: f32, b: f32| ((a - b + std::f32::consts::PI).rem_euclid(2.0 * std::f32::consts::PI) - std::f32::consts::PI).abs();
    assert!(d(hue(emotional_colour(orange, -1.0, 0.0, 1.0)), blue_h) < d(hue(orange), blue_h), "minor → cooler");
    assert!(d(hue(emotional_colour(blue, 1.0, 0.0, 1.0)), amber_h) < d(hue(blue), amber_h), "major → warmer");
    // tension and minor dim, they never grey a color (a greyed red is pink); whites go warm / cool
    let sat = |c: Color| 1.0 - c.r.min(c.g).min(c.b) as f32 / c.r.max(c.g).max(c.b) as f32;
    assert!(sat(emotional_colour(orange, -1.0, 1.0, 1.0)) >= sat(orange) - 0.01, "minor and tense: dimmer, never greyer");
    let red = emotional_colour(Color::rgb(255, 0, 0), -1.0, 1.0, 1.0);
    assert!(red.r > 180 && red.g == 0 && red.b == 0, "a red stays red: {red:?}");
    let w = Color::rgb(255, 255, 255);
    let warm = emotional_colour(w, 1.0, 0.0, 1.0);
    let cool = emotional_colour(w, -1.0, 0.0, 1.0);
    assert!(warm.b < warm.r && cool.b >= cool.r, "{warm:?} {cool:?}");
    // in a show: the minor drop's colours change, its why says so; emotion 0 changes nothing
    let (_, off) = club_with(|_| {});
    let (_, on) = club_with(|p| p.emotion = 1.0);
    let drop = sec(&on, SectionKind::Drop, 0);
    assert!(drop.why.contains("minor") && drop.why.contains("cooler"), "{}", drop.why);
    assert!(sec(&on, SectionKind::Verse, 0).why.contains("major"));
    assert_ne!(on.tracks[0].cues, off.tracks[0].cues);
}

// ------------------------------------------------------------------ B2-13 Listening Dark

#[test]
fn listening_dark_blacks_out_the_exposed_lead_after_the_peak() {
    let (p, s) = club_with(|p| p.blocks2.listening_dark.on = true);
    let lane = s.blocks.iter().find(|b| b.block == "listening_dark").unwrap_or_else(|| panic!("no listening dark: {:#?}", s.sections));
    let d1 = sec(&s, SectionKind::Drop, 0);
    assert!(lane.start >= d1.end - 1e-6, "after the peak");
    assert!(lane.end - lane.start >= 16.0 && lane.end - lane.start <= 64.0);
    // everything dark but the ember (≤ 2 %) inside
    let cs = CompiledShow::new(s.clone());
    let mid = s.to_ms((lane.start + lane.end) / 2.0);
    let looks = sample_rig(&cs, &p, 10, 5, mid);
    assert!(looks.iter().all(|l| l.intensity <= 0.021), "{looks:?}");
    assert_eq!(looks.iter().filter(|l| l.intensity > 0.0).count(), 1, "one ember");
}

// ------------------------------------------------------------------ B2-14 Pianissimo Drop

#[test]
fn pianissimo_holds_back_the_first_drop() {
    let (p0, off) = club_with(|_| {});
    let (p, on) = club_with(|p| p.blocks2.pianissimo.on = true);
    let d1 = sec(&on, SectionKind::Drop, 0);
    let d2 = sec(&on, SectionKind::Drop, 1);
    assert!(on.marks.iter().any(|m| m.start == d1.start && (m.level - 0.12).abs() < 1e-6));
    let ratio = mean_level(&on, &p, d1.start, d1.end) / mean_level(&off, &p0, d1.start, d1.end);
    assert!((ratio - 0.12).abs() < 0.01, "{ratio}");
    assert!((mean_level(&on, &p, d2.start, d2.end) - mean_level(&off, &p0, d2.start, d2.end)).abs() < 1e-4);
    // motion kept: the pattern still changes over time inside the quiet drop
    let cs = CompiledShow::new(on.clone());
    let frames: Vec<Vec<Look>> = (0..32).map(|k| sample_rig(&cs, &p, 10, 5, on.to_ms(d1.start + 4.0 + k as f64 * 0.25))).collect();
    assert!(frames.windows(2).any(|w| w[0].iter().zip(&w[1]).any(|(x, y)| (x.intensity - y.intensity).abs() > 1e-3 || x.color != y.color)), "no motion");
    // the renderer applies it too
    let v = main_venue();
    let r = Renderer::new(v.clone());
    let ps = r.prepare(on.clone());
    assert!(ps.b2.smooth && (ps.b2.level_at(on.to_ms(d1.start + 1.0)) - 0.12).abs() < 1e-6);
}

// ------------------------------------------------------------------ B2-15 Timbre Light

#[test]
fn timbre_light_textures_the_riser() {
    let (p, s) = club_with(|p| p.blocks2.timbre_light.on = true);
    let lane = s.blocks.iter().find(|b| b.block == "timbre_light").unwrap_or_else(|| panic!("no timbre light {:#?}", s.sections));
    assert!(lane.why.contains("riser") || lane.why.contains("noisy"), "{}", lane.why);
    let tex = s.tracks.iter().find(|t| t.cues.iter().any(|c| matches!(c.effect, Some(Effect::Envelope(_))))).unwrap();
    assert_eq!(tex.group, "all");
    // inside the noisiest part, fixtures flicker independently
    let b = sec(&s, SectionKind::Build, 0);
    let cs = CompiledShow::new(s.clone());
    let (p0, plain) = club_with(|_| {});
    let csp = CompiledShow::new(plain.clone());
    let mut diff = 0;
    let mut t = b.end - 6.0;
    while t < b.end - 1.0 {
        let x = sample_rig(&cs, &p, 10, 5, s.to_ms(t));
        let y = sample_rig(&csp, &p0, 10, 5, plain.to_ms(t));
        diff += x.iter().zip(&y).filter(|(a, b)| (a.intensity - b.intensity).abs() > 0.02).count();
        t += 0.25;
    }
    assert!(diff > 20, "grain barely visible: {diff}");
}

// ------------------------------------------------------------------ B2-16 Physics Body

#[test]
fn physics_body_is_thrown_by_kicks() {
    let pb = PhysicsBody::default();
    // no kicks: it rests near where it started; kicks every beat: it travels and stays inside
    // without kicks it only drifts slowly towards the middle (no jumps)
    let still = simulate_body(&pb, &[], 0.0, 32.0, 0.0625);
    assert!(still.windows(2).all(|w| (w[0] as i32 - w[1] as i32).abs() <= 2));
    let kicks: Vec<(f64, f32)> = (0..32).map(|b| (b as f64, 1.0)).collect();
    let moved = simulate_body(&pb, &kicks, 0.0, 32.0, 0.0625);
    let (mn, mx) = (*moved.iter().min().unwrap(), *moved.iter().max().unwrap());
    assert!(mx as i32 - mn as i32 > 150, "{mn}..{mx}");
    let mean = moved.iter().map(|&x| x as f32).sum::<f32>() / moved.len() as f32;
    assert!((60.0..200.0).contains(&mean), "pinned to a wall: {mean}");

    let (p, s) = club_with(|p| p.blocks2.physics_body.on = true);
    let lane = s.blocks.iter().find(|b| b.block == "physics_body").unwrap_or_else(|| panic!("no body {:#?}", s.sections));
    let cs = CompiledShow::new(s.clone());
    // the brightest wedge moves across the section
    let mut peaks = std::collections::BTreeSet::new();
    let mut t = lane.start;
    while t < lane.end {
        let l = sample_rig(&cs, &p, 10, 5, s.to_ms(t));
        let i = (0..10).max_by(|&a, &b| l[a].intensity.total_cmp(&l[b].intensity)).unwrap();
        peaks.insert(i);
        t += 0.5;
    }
    assert!(peaks.len() >= 5, "body hardly moves: {peaks:?}");
}

// ------------------------------------------------------------------ B2-17 Data Scroll

#[test]
fn data_scroll_shifts_kicks_and_respects_8hz() {
    let (p, s) = club_with(|p| p.blocks2.data_scroll.on = true);
    let lane = s.blocks.iter().find(|b| b.block == "data_scroll").unwrap_or_else(|| panic!("no scroll {:#?}", s.sections));
    assert_eq!(perform_lighting::blocks2::gen::scroll_step(124.0), 0.5, "16ths at 124 BPM toggle > 8 Hz");
    assert_eq!(perform_lighting::blocks2::gen::scroll_step(118.0), 0.25);
    let cs = CompiledShow::new(s.clone());
    let step = 0.5;
    // fixture i at step k shows what fixture 0 showed at step k − i
    let t0 = lane.start + 8.0;
    let at = |b: f64, i: usize| sample_rig(&cs, &p, 10, 5, s.to_ms(b + 0.01))[i].intensity > 0.3;
    let mut agree = 0;
    for k in 0..16 {
        let b = t0 + k as f64 * step;
        if at(b, 0) == at(b + 3.0 * step, 3) {
            agree += 1;
        }
    }
    assert_eq!(agree, 16);
    // a fixture never toggles more than 8 times a second
    let mpb = s.ms_per_beat();
    let mut toggles = 0;
    let mut last = at(lane.start, 2);
    let mut b = lane.start;
    while b < lane.start + 1000.0 / mpb * 4.0 {
        let x = at(b, 2);
        if x != last {
            toggles += 1;
            last = x;
        }
        b += 0.05;
    }
    assert!(toggles <= 32, "{toggles} toggles in 4 s");
}

// ------------------------------------------------------------------ B2-18 Ganzfeld Drift

#[test]
fn ganzfeld_drifts_uniformly_below_notice() {
    let (p, s) = club_with(|p| {
        p.blocks2.ganzfeld.on = true;
        p.blocks2.ganzfeld.min_bars = 4.0; // the story track has one short quiet passage (the lit half of its intro)
    });
    let lane = s.blocks.iter().find(|b| b.block == "ganzfeld").unwrap_or_else(|| panic!("no ganzfeld {:#?}", s.sections));
    let cs = CompiledShow::new(s.clone());
    let mut prev: Option<[f32; 3]> = None;
    let mut b = lane.start + 2.0;
    let mpb = s.ms_per_beat();
    while b < lane.end - 0.5 {
        let l = sample_rig(&cs, &p, 10, 5, s.to_ms(b));
        // uniform: every fixture the same colour and level
        assert!(l.iter().all(|x| x.color == l[0].color && (x.intensity - l[0].intensity).abs() < 1e-6), "not uniform at {b}");
        let lab = oklab([l[0].color[0], l[0].color[1], l[0].color[2]]);
        if let Some(q) = prev {
            let de = ((lab[0] - q[0]).powi(2) + (lab[1] - q[1]).powi(2) + (lab[2] - q[2]).powi(2)).sqrt();
            let per_s = de / (mpb as f32 / 1000.0);
            assert!(per_s < 0.01, "drift too fast: {per_s}/s");
        }
        prev = Some(lab);
        b += 1.0;
    }
    // the renderer dithers this show
    let r = Renderer::new(main_venue());
    assert!(r.prepare(s).b2.smooth);
}

// ------------------------------------------------------------------ B2-19 / B2-20 (opt-in)

#[test]
fn contrast_and_afterimage_are_opt_in() {
    for style in STYLES {
        let p = GenParams::preset(style);
        assert!(!p.blocks2.contrast.on && !p.blocks2.afterimage.on, "{style}");
    }
    let (p, s) = club_with(|p| p.blocks2.contrast.on = true);
    let lane = s.blocks.iter().find(|b| b.block == "contrast").unwrap();
    assert!(lane.why.contains("bars appear"), "{}", lane.why);
    let cs = CompiledShow::new(s.clone());
    let a = sample_rig(&cs, &p, 10, 5, s.to_ms(lane.start + 4.0));
    let b = sample_rig(&cs, &p, 10, 5, s.to_ms(lane.start + 36.0));
    assert_eq!(a[12].color, b[12].color, "bars fixed");
    assert_ne!(a[0].color, b[0].color, "surround changes");

    let (p, s) = club_with(|p| p.blocks2.afterimage.on = true);
    let lane = s.blocks.iter().find(|b| b.block == "afterimage").unwrap_or_else(|| panic!("no afterimage {:#?}", s.sections));
    assert_eq!(s.blocks.iter().filter(|b| b.block == "afterimage").count(), 1, "once per track");
    let cs = CompiledShow::new(s.clone());
    let mpb = s.ms_per_beat();
    let drop = s.sections.iter().find(|x| x.kind == SectionKind::Drop && x.start > lane.start).unwrap().start;
    assert!((drop - lane.start) * mpb >= 19_000.0, "adaptation ≥ 20 s");
    let hold = sample_rig(&cs, &p, 10, 5, s.to_ms(drop - 4.0));
    let hold2 = sample_rig(&cs, &p, 10, 5, s.to_ms(drop - 20.0));
    assert_eq!(hold, hold2, "unchanging");
    let rel = sample_rig(&cs, &p, 10, 5, s.to_ms(drop + 1.0));
    assert!(rel.iter().all(|l| (0.4..=0.7).contains(&l.intensity) && l.color[0] == l.color[1] && l.color[1] == l.color[2]), "{rel:?}");
}

// ------------------------------------------------------------------ restraint, speed

#[test]
fn restraint_uses_its_blocks_and_generation_is_fast() {
    let a = story();
    let s = generate(a, "restraint");
    let lanes: Vec<&str> = s.blocks.iter().map(|b| b.block.as_str()).collect();
    for want in ["leitmotif", "emotional_temperature", "listening_dark", "pianissimo"] {
        assert!(lanes.contains(&want), "restraint without {want}: {lanes:?}");
    }
    let mut all = GenParams::preset("club");
    perform_lighting::blocks2::gen::use_suggested(&mut all);
    all.blocks2.ganzfeld.on = true;
    all.blocks2.listening_dark.on = true;
    let t0 = std::time::Instant::now();
    for _ in 0..10 {
        let _ = generate_with(a, &all);
    }
    let ms = t0.elapsed().as_secs_f64() * 100.0;
    eprintln!("generation with batch-2 blocks: {ms:.2} ms per show");
    assert!(ms < 50.0, "{ms} ms");
    let back = Show::from_json(&generate_with(a, &all).to_json()).unwrap();
    assert_eq!(back, generate_with(a, &all), "JSON roundtrip (base64 curves)");
}

