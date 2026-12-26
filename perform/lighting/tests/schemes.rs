//! Colour schemes (LIGHTING_SCHEMES.md; `src/schemes/`): parity for shows without schemes, the
//! automatic choice (coherent, explained, effects chosen with it), colour on the real MAIN
//! fixtures (amber, UV, true red; RGB bars), the live Scheme override, generation time.
use std::sync::{Arc, OnceLock};

use perform_lighting::analysis::{analyse_pcm_v3 as analyse_pcm, Analysis}; // [fuse] generator fixtures: v3 sections
use perform_lighting::blocks2::output::{CalibrationFile, OutputTuning};
use perform_lighting::generate::{generate_with, GenParams, STYLES};
use perform_lighting::live::{LiveCmd, Override, OverrideKind};
use perform_lighting::render::DeckShow;
use perform_lighting::schemes::{self, by_id, hue_family, LIBRARY};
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

fn main_venue() -> Venue {
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/SoundSwitchVenues.bin")).unwrap();
    perform_lighting::soundswitch::venues::import(&b, "MAIN", "test").unwrap()
}

fn with(style: &str, f: impl Fn(&mut GenParams)) -> (GenParams, Show) {
    let mut p = GenParams::preset(style);
    f(&mut p);
    let s = generate_with(story(), &p);
    (p, s)
}

/// Render `show` on MAIN at track time `t` (s) → universes.
fn dmx(show: &Show, t: f64, ov: Option<Override>) -> (Renderer, Vec<(u16, [u8; 512])>) {
    let v = main_venue();
    let mut r = Renderer::new(v.clone());
    r.tuning = OutputTuning::with_calibration(&v, &CalibrationFile::default());
    let ps = Arc::new(r.prepare(show.clone()));
    r.decks[0] = Some(DeckShow { show: ps, gen: Some(1) });
    let s = Settings { autoloop: None, ..Default::default() };
    if let Some(o) = ov {
        r.command(LiveCmd::Press(o), 0.0);
    }
    let mut u = vec![];
    // a few frames so override envelopes settle
    for k in 0..60 {
        let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: t + k as f64 * 0.001, rate: 1.0, volume: 1.0, bpm: show.meta.bpm, beat_offset: 0.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
        let inp = MixInput { decks: perform_lighting::render::pad2([d, DeckInput::default()]), crossfader: 0.5, published_at: 0.0 };
        u = r.render(&inp, k as f64 * 0.05, &s).to_vec();
    }
    (r, u)
}

fn channel(v: &Venue, u: &[(u16, [u8; 512])], fi: usize, k: ChannelKind) -> Option<u8> {
    let f = &v.fixtures[fi];
    let ch = f.channels.iter().find(|c| c.kind == k)?;
    let univ = &u.iter().find(|x| x.0 == f.universe)?.1;
    Some(univ[f.address as usize - 1 + ch.offset as usize])
}

// ------------------------------------------------------------------ parity

#[test]
fn parity_scheme_off_and_old_shows() {
    let a = story();
    for style in STYLES {
        let mut p = GenParams::preset(style);
        p.scheme = "off".into();
        let s = generate_with(a, &p);
        assert!(s.schemes.is_empty() && !s.to_json().contains("\"schemes\""), "{style}: off = no schemes");
        assert!(!s.sections.iter().any(|x| x.why.starts_with("Scheme")));
        // an explicit palette with "auto" keeps the classic palettes too
        let mut q = GenParams::preset(style);
        q.palette = "warm".into();
        let mut q2 = q.clone();
        q2.scheme = "off".into();
        let looks = |p: &GenParams| Show { params: None, ..generate_with(a, p) }; // [seeds] the stored params differ by design
        assert_eq!(looks(&q), looks(&q2), "{style}: explicit palette wins over auto");
    }
    // a v1 show (before schemes) loads, renders and re-serialises without the new field
    let v1 = r#"{"version":1,"meta":{"track_id":"x","bpm":128,"generator":"summit-autoscript"},"timebase":"beats",
        "tracks":[{"group":"wedges","cues":[{"start":0,"end":64,"color":{"r":255,"g":40,"b":0},"intensity":0.8,
        "effect":{"type":"chase","colors":[{"r":255,"g":0,"b":0},{"r":0,"g":0,"b":255}],"step_beats":1,"fade":0.2}}]}]}"#;
    let s = Show::from_json(v1).unwrap();
    assert!(s.schemes.is_empty() && !s.to_json().contains("schemes"));
    // the renderer ignores `schemes`: a show with and without the record renders identically
    let (_, gen) = with("club", |_| {});
    assert!(!gen.schemes.is_empty());
    let mut bare = gen.clone();
    bare.schemes.clear();
    for t in [20.0, 70.0, 130.0] {
        assert_eq!(dmx(&gen, t, None).1, dmx(&bare, t, None).1);
    }
}

/// SoundSwitch import (the user's "Good Time", skipped when the project isn't here): no scheme
/// record, and the renderer output equals the plain evaluation (the pre-scheme path).
#[test]
fn parity_soundswitch_import() {
    let Some(home) = std::env::var("HOME").ok() else { return };
    let file = std::path::PathBuf::from(home).join("Music/SoundSwitch/grant-sarah-2027 export.ssproj/{DC471288-4CE4-49F9-8BB2-DA8092BCA68A}.ssfile");
    if !file.exists() {
        eprintln!("SoundSwitch project not found: skipped");
        return;
    }
    let v = main_venue();
    let show = perform_lighting::soundswitch::ssfile::import_file(&file, &v, "0524ab2ce9404baa", 126.0).unwrap();
    assert!(show.schemes.is_empty());
    let json = show.to_json();
    let back = Show::from_json(&json).unwrap();
    assert_eq!(back, show);
    for t in [30.0, 90.0, 150.0] {
        assert_eq!(dmx(&show, t, None).1, dmx(&back, t, None).1);
    }
}

// ------------------------------------------------------------------ the automatic choice

#[test]
fn auto_picks_coherent_explained_schemes() {
    for style in STYLES {
        let (p, s) = with(style, |_| {});
        assert!(!s.schemes.is_empty(), "{style}");
        let distinct: std::collections::BTreeSet<&str> = s.schemes.iter().map(|x| x.scheme.as_str()).collect();
        let max = if p.colour_variety < 0.5 { 1 } else if p.colour_variety < 0.85 { 2 } else { 3 };
        assert!(distinct.len() <= max, "{style}: {distinct:?}");
        // changes only on section boundaries
        for sp in &s.schemes {
            assert!(s.sections.iter().any(|x| (x.start - sp.start).abs() < 1e-6), "{style}: span starts off a section");
            assert!(by_id(&sp.scheme).is_some());
        }
        for sec in &s.sections {
            assert!(sec.why.starts_with("Scheme · "), "{style}: {}", sec.why);
            let name = by_id(&s.schemes.iter().find(|x| x.start <= sec.start + 1e-6 && sec.start < x.end).unwrap().scheme).unwrap().name;
            assert!(sec.why.contains(name), "{}", sec.why);
        }
        eprintln!("{style}: {:?} · {}", distinct, s.sections[0].why);
    }
}

#[test]
fn named_scheme_holds_its_hues_and_strobes() {
    for id in ["blood_red", "sodium", "congo", "uv_punch", "techno_rw", "ice_fire"] {
        let sc = by_id(id).unwrap();
        let (p, s) = with("club", |p| p.scheme = id.into());
        assert!(s.schemes.iter().all(|x| x.scheme == id));
        // the rendered rig keeps the scheme's hue limit (+ white punctuation)
        let cs = CompiledShow::new(s.clone());
        let mut fams = std::collections::BTreeSet::new();
        let mut b = 0.0;
        while b < s.sections.last().unwrap().end {
            for l in perform_lighting::generate::sample_rig(&cs, &p, 10, 5, s.to_ms(b)) {
                if l.intensity > 0.05 {
                    if let Some(f) = hue_family(&l.color) {
                        fams.insert(f);
                    }
                }
            }
            b += 1.0;
        }
        // every colour stays within 60° of the scheme's base or contrast hue (white aside)
        let anchors: Vec<u8> = [sc.base, sc.contrast].iter().filter_map(|w| hue_family(&w.wedge.to_f())).filter(|f| *f != 12).collect();
        for f in fams.iter().filter(|f| **f != 12) {
            let near = anchors.iter().any(|a| {
                let d = (*f as i32 - *a as i32).rem_euclid(12);
                d.min(12 - d) <= 2
            });
            assert!(near, "{id}: hue family {f} off-scheme ({fams:?}, anchors {anchors:?})");
        }
        // strobe accents: the scheme's strobe colour realised for the whole rig
        let strobes: Vec<&Cue> = s.tracks.iter().filter(|t| t.group == "all").flat_map(|t| &t.cues).filter(|c| c.strobe.is_some()).collect();
        for c in strobes {
            let want = sc.strobe().bar;
            assert_eq!((c.color.r, c.color.g, c.color.b), (want.r, want.g, want.b), "{id}");
        }
    }
}

#[test]
fn effects_are_chosen_with_the_scheme() {
    // a monochrome scheme gets fewer two-colour chases than a complementary one
    let count = |id: &str| {
        let mut chase = 0;
        let mut n = 0;
        for seed in 1..12 {
            let (_, s) = with("club", |p| {
                p.scheme = id.into();
                p.seed = seed;
                p.cohesion = 0.0; // the classic per-phrase pools (the motif takes affinity once per track)
            });
            for c in s.tracks.iter().filter(|t| t.group == "wedges").flat_map(|t| &t.cues) {
                n += 1;
                let motif_chase = matches!(&c.effect, Some(Effect::Motif(fx)) if matches!(fx.family, perform_lighting::motif::Family::Chase | perform_lighting::motif::Family::Alternate));
                if matches!(c.effect, Some(Effect::Chase { .. }) | Some(Effect::Alternate { .. })) || motif_chase {
                    chase += 1;
                }
            }
        }
        chase as f32 / n.max(1) as f32
    };
    let mono = count("blood_red");
    let pair = count("ice_fire");
    assert!(pair > mono, "chases: complementary {pair:.2} vs monochrome {mono:.2}");
    // no complementary RGB fades
    let (_, s) = with("club", |p| p.scheme = "ice_fire".into());
    for c in s.tracks.iter().flat_map(|t| &t.cues) {
        if let Some(to) = c.color_to {
            let d = schemes::hue_deg(c.color, to);
            assert!(d <= 100.0, "fade across complements {:?} → {:?}", c.color, to);
        }
    }
}

#[test]
fn emotion_shifts_inside_the_scheme() {
    let (_, off) = with("club", |p| p.scheme = "sunset".into());
    let (_, on) = with("club", |p| {
        p.scheme = "sunset".into();
        p.emotion = 1.0;
    });
    assert!(on.blocks.iter().any(|b| b.block == "emotional_temperature"));
    assert!(on.sections.iter().any(|x| x.why.contains("within the scheme")));
    assert_ne!(on.tracks[0].cues, off.tracks[0].cues);
    assert!(on.schemes.iter().all(|x| x.scheme == "sunset"), "emotion never changes the scheme");
}

// ------------------------------------------------------------------ colour on the real fixtures

#[test]
fn fixtures_make_the_colours_with_the_right_emitters() {
    let v = main_venue();
    let wedge = v.fixtures.iter().position(|f| f.has(ChannelKind::Amber) && f.has(ChannelKind::Uv)).unwrap();
    let bar = v.fixtures.iter().position(|f| !f.has(ChannelKind::White)).unwrap();
    // a held look in each scheme, mid-drop
    let probe = |id: &str| {
        let (_, s) = with("club", |p| {
            p.scheme = id.into();
            p.movement = 0.0; // washes: every fixture lit
            p.pixels.amount = 0.0;
            p.strobe = 0.0;
        });
        let drop = s.sections.iter().find(|x| x.kind == SectionKind::Drop).unwrap();
        let t = s.to_ms(drop.start + 9.0) / 1000.0;
        dmx(&s, t, None).1
    };
    let u = probe("sodium");
    assert!(channel(&v, &u, wedge, ChannelKind::Amber).unwrap() > 100, "sodium: the amber die");
    assert_eq!(channel(&v, &u, bar, ChannelKind::Blue).unwrap(), 0, "sodium bar: RGB orange, no blue");
    let u = probe("uv_punch");
    let uv = channel(&v, &u, wedge, ChannelKind::Uv).unwrap();
    assert!(uv > 100, "UV: the U channel ({uv})");
    assert!(channel(&v, &u, bar, ChannelKind::Blue).unwrap() > 100, "UV bars: RGB violet");
    let u = probe("blood_red");
    assert!(channel(&v, &u, wedge, ChannelKind::Red).unwrap() > 100);
    assert_eq!(channel(&v, &u, wedge, ChannelKind::Amber).unwrap(), 0, "true red: no amber");
    assert_eq!(channel(&v, &u, wedge, ChannelKind::Green).unwrap(), 0);
}

#[test]
fn live_scheme_override_recolours_and_keeps_intensity() {
    let v = main_venue();
    let (_, s) = with("club", |p| p.scheme = "ice_fire".into());
    let drop = s.sections.iter().find(|x| x.kind == SectionKind::Drop).unwrap();
    let t = s.to_ms(drop.start + 9.0) / 1000.0;
    let (r0, _) = dmx(&s, t, None);
    let ov = Override::new("scheme", OverrideKind::Scheme { scheme: "blood_red".into(), params: None, realised: vec![] });
    let (r1, u1) = dmx(&s, t, Some(ov));
    let wedges: Vec<usize> = (0..v.fixtures.len()).filter(|&i| v.fixtures[i].has(ChannelKind::Uv)).collect();
    let mut lit = 0;
    for &i in &wedges {
        assert!((r0.looks[i].intensity - r1.looks[i].intensity).abs() < 1e-3, "intensity kept");
        // lit = level and a colour (the dark half of a one-hue look is black at full level)
        if r1.looks[i].intensity > 0.05 && r1.looks[i].color.iter().cloned().fold(0.0f32, f32::max) > 1.0 {
            let red = by_id("blood_red").unwrap();
            let c = r1.looks[i].color;
            assert!(c[1] < 1.0 && c[4] < 1.0, "blood red: no green, no amber ({c:?})");
            assert!(c[0] > 100.0 || c[3] > 100.0, "red or white punctuation {c:?} {red:?}");
            lit += 1;
        }
    }
    assert!(lit > 0);
    assert!(channel(&v, &u1, wedges[0], ChannelKind::Intensity).is_some());
    // the scheme exists in the library and JSON round-trips without the realised cache
    let j = serde_json::to_string(&OverrideKind::Scheme { scheme: "congo".into(), params: None, realised: vec![[[1.0; 6]; 4]] }).unwrap();
    assert!(!j.contains("realised"), "{j}");
}

#[test]
fn generation_stays_fast() {
    let a = story();
    let p = GenParams::preset("club");
    let _ = generate_with(a, &p);
    let t0 = std::time::Instant::now();
    for _ in 0..5 {
        let _ = generate_with(a, &p);
    }
    let ms = t0.elapsed().as_secs_f64() * 1e3 / 5.0;
    eprintln!("club with auto scheme: {ms:.2} ms per show (debug build)");
    assert!(ms < 60.0, "{ms} ms (debug); release target < 5 ms");
    assert_eq!(LIBRARY.len(), 33);
}

// ------------------------------------------------------------------ [redfix] saturated stays saturated

/// Every lit fixture over a whole rendered show: (wedge?, rgb, w, a) per frame (DMX values on MAIN).
fn sweep(show: &Show, mut each: impl FnMut(bool, [u8; 3], u8, u8, f64)) {
    let v = main_venue();
    let mut r = Renderer::new(v.clone());
    r.tuning = OutputTuning::with_calibration(&v, &CalibrationFile::default());
    r.decks[0] = Some(DeckShow { show: Arc::new(r.prepare(show.clone())), gen: Some(1) });
    let st = Settings { autoloop: None, ..Default::default() };
    let end = show.to_ms(show.sections.last().unwrap().end) / 1000.0;
    let (mut t, mut k) = (0.0, 0);
    while t < end {
        let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: t, rate: 1.0, volume: 1.0, bpm: show.meta.bpm, beat_offset: 0.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
        let inp = MixInput { decks: perform_lighting::render::pad2([d, DeckInput::default()]), crossfader: 0.5, published_at: 0.0 };
        let u = r.render(&inp, k as f64 / 15.0, &st).to_vec();
        for fi in 0..v.fixtures.len() {
            let ch = |kind| channel(&v, &u, fi, kind).unwrap_or(0);
            if ch(ChannelKind::Intensity) < 8 {
                continue;
            }
            each(v.fixtures[fi].has(ChannelKind::Uv), [ch(ChannelKind::Red), ch(ChannelKind::Green), ch(ChannelKind::Blue)], ch(ChannelKind::White), ch(ChannelKind::Amber), t);
        }
        t += 1.0 / 15.0;
        k += 1;
    }
}

/// User report: blood red looked pinkish. A build's wash to white turned the scheme's red into a pink over its
/// last bars (255,90,90), and the build strobe's flashes were part-white blends. Now: red stays red, white only
/// as white (strobe flashes, hits).
#[test]
fn blood_red_never_goes_pink() {
    for style in ["club"] {
        let (_, s) = with(style, |p| p.scheme = "blood_red".into());
        let (mut lit, mut white) = (0, 0);
        sweep(&s, |wedge, [r, g, b], w, a, t| {
            if r.max(g).max(b).max(w) < 8 {
                return;
            }
            lit += 1;
            let is_white = (g > 200 && b > 200) || w > 200;
            if is_white {
                white += 1;
                return;
            }
            assert!(g <= 2 && w <= 2 && a <= 2 && b <= 40 && r >= 100, "{style} t={t:.2} wedge={wedge}: blood red sent {r} {g} {b} w{w} a{a}");
        });
        assert!(lit > 1000 && (white as f32) < 0.20 * lit as f32, "{style}: white is punctuation ({white} of {lit})");
    }
}

/// The other one-hue schemes: no pastels (a saturated colour washed part-way to white) on any frame.
#[test]
fn monochrome_schemes_stay_saturated() {
    for id in ["congo", "sodium", "mono_teal", "mono_magenta", "uv_punch"] {
        let (_, s) = with("club", |p| p.scheme = id.into());
        sweep(&s, |wedge, c, w, _a, t| {
            let (hi, lo) = (*c.iter().max().unwrap() as f32, *c.iter().min().unwrap() as f32);
            // (rose, the magenta scheme's accent, is 255,55,125 by design)
            if hi < 8.0 || lo > 180.0 || w > 150 {
                return; // dark, or a white / warm-white punctuation
            }
            assert!(lo <= 0.25 * hi, "{id} t={t:.2} wedge={wedge}: pastel {c:?} w{w}");
        });
    }
}

/// A colour-set theme over a show without a scheme: its generated builds keep the theme's colours.
#[test]
fn themed_builds_do_not_wash_to_white() {
    use perform_lighting::colorsets::{derive, ColorSet, ColorTheme};
    let (_, s) = with("club", |p| p.scheme = "off".into());
    let builds = |s: &Show| s.tracks.iter().flat_map(|t| &t.cues).filter_map(|c| if let Some(Effect::Build(b)) = &c.effect { Some(b.desaturate) } else { None }).collect::<Vec<_>>();
    assert!(builds(&s).iter().any(|d| *d > 0.1), "classic shows still wash");
    let theme = ColorTheme { id: "red".into(), name: "Red".into(), colors: vec![[255, 0, 0], [170, 0, 10]] };
    let set = ColorSet { id: "x".into(), name: "x".into(), themes: vec![theme.clone()] };
    let d = derive(&s, &set, &theme, Some(&main_venue()));
    assert!(builds(&d).iter().all(|d| *d == 0.0));
}

// ------------------------------------------------------------------ [pool] 1 main + 1 secondary club pairs

#[test]
fn auto_stays_cohesive_on_one_pair_and_diversifies_across_keys_and_seeds() {
    let (_, s) = with("club", |p| p.scheme = "auto".into());
    assert_eq!(s.schemes.len(), 1, "auto stays cohesive on one 1+1 pair throughout the song: {:?}", s.schemes);
    assert!(s.schemes[0].scheme.starts_with("pair:"), "expected pool pair, got {}", s.schemes[0].scheme);
    let pr = schemes::pool::parse_pair(&s.schemes[0].scheme).expect("valid pool pair");
    assert!(schemes::pool::is_compatible(pr.main, pr.secondary));

    // Across 12 keys of the same track, auto yields diverse main colours without jumping mid-track.
    let mut key_mains = std::collections::BTreeSet::new();
    for k in 0..12u8 {
        let mut a = story().clone();
        for t in &mut a.traits {
            (t.tonic, t.mode, t.key_clarity) = (k, 1.0, 0.8);
        }
        let mut p = GenParams::preset("club");
        p.scheme = "auto".into();
        let sh = generate_with(&a, &p);
        assert_eq!(sh.schemes.len(), 1, "key {k}: must stay cohesive on one pair");
        let pr = schemes::pool::parse_pair(&sh.schemes[0].scheme).unwrap();
        key_mains.insert(pr.main.id);
    }
    assert!(key_mains.len() >= 4, "expected diverse main colours across 12 keys: {key_mains:?}");

    // Across 20 seeds, auto yields diverse compatible pairs.
    let mut seed_pairs = std::collections::BTreeSet::new();
    for seed in 1..=20u64 {
        let (_, sh) = with("club", |p| {
            p.scheme = "auto".into();
            p.seed = seed;
        });
        assert_eq!(sh.schemes.len(), 1);
        let pr = schemes::pool::parse_pair(&sh.schemes[0].scheme).unwrap();
        assert!(schemes::pool::is_compatible(pr.main, pr.secondary));
        seed_pairs.insert(sh.schemes[0].scheme.clone());
    }
    assert!(seed_pairs.len() >= 8, "expected diverse pairs across 20 seeds: {seed_pairs:?}");
}

#[test]
fn pair_scheme_surfaces_main_and_secondary_without_third_hue() {
    for spec in ["pair:cobalt+ice_cyan", "pair:crimson+amber_gold", "pair:crimson+stark_white", "pair:uv_violet+electric_cyan"] {
        let pr = schemes::pool::parse_pair(spec).unwrap();
        let (_, s) = with("club", |p| p.scheme = spec.into());
        assert_eq!(s.schemes.len(), 1);
        assert_eq!(s.schemes[0].scheme, spec);

        let main_fam = hue_family(&pr.main.swatch.bar.to_f()).unwrap();
        let sec_fam = hue_family(&pr.secondary.swatch.bar.to_f()).unwrap();
        let norm = |c: [f32; 3]| -> [f32; 3] {
            let m = c[0].max(c[1]).max(c[2]).max(1.0);
            [c[0] / m, c[1] / m, c[2] / m]
        };
        let dist3 = |a: [f32; 3], b: [f32; 3]| -> f32 {
            let (dr, dg, db) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
            (dr * dr + dg * dg + db * db).sqrt()
        };
        let main_w = norm(schemes::appearance(&pr.main.swatch.wedge.to_f()));
        let main_b = norm(schemes::appearance(&pr.main.swatch.bar.to_f()));
        let sec_w = norm(schemes::appearance(&pr.secondary.swatch.wedge.to_f()));
        let sec_b = norm(schemes::appearance(&pr.secondary.swatch.bar.to_f()));

        let mut main_hits = 0usize;
        let mut sec_hits = 0usize;
        let mut total_lit = 0usize;
        let mut third_hue = 0usize;
        let near = |f: u8, target: u8| {
            if f == 12 || target == 12 {
                return f == target;
            }
            let d = (f as i32 - target as i32).rem_euclid(12);
            d.min(12 - d) <= 1
        };
        sweep(&s, |wedge, [r, g, b], w, a, _t| {
            let col = [r as f32, g as f32, b as f32, w as f32, a as f32, 0.0];
            let Some(f) = hue_family(&col) else { return };
            total_lit += 1;
            let app = norm(schemes::appearance(&col));
            let dm = dist3(app, if wedge { main_w } else { main_b });
            let ds = dist3(app, if wedge { sec_w } else { sec_b });
            if f == sec_fam && f != main_fam {
                sec_hits += 1;
            } else if f == main_fam && f != sec_fam {
                main_hits += 1;
            } else if ds < dm && near(f, sec_fam) {
                sec_hits += 1;
            } else if near(f, main_fam) {
                main_hits += 1;
            } else if near(f, sec_fam) {
                sec_hits += 1;
            } else if f != 12 {
                third_hue += 1;
            }
        });
        assert!(total_lit > 1000, "{spec}: too few lit frames ({total_lit})");
        let main_share = main_hits as f32 / total_lit as f32;
        let sec_share = sec_hits as f32 / total_lit as f32;
        eprintln!("{spec}: main={:.1}% sec={:.1}% third={third_hue} (of {total_lit})", main_share * 100.0, sec_share * 100.0);
        assert!(main_share >= 0.60, "{spec}: main should dominate ({main_share:.2})");
        assert!(sec_hits > 0 && sec_share >= 0.08, "{spec}: secondary must visibly surface ({sec_share:.3})");
        assert_eq!(third_hue, 0, "{spec}: must never introduce a 3rd chromatic hue");
    }

    // Live Scheme override also accepts pair:<main>+<sec>
    let (_, s) = with("club", |p| p.scheme = "pair:cobalt+ice_cyan".into());
    let drop = s.sections.iter().find(|x| x.kind == SectionKind::Drop).unwrap();
    let t = s.to_ms(drop.start + 9.0) / 1000.0;
    let ov = Override::new("scheme", OverrideKind::Scheme { scheme: "pair:crimson+amber_gold".into(), params: None, realised: vec![] });
    let (r1, _) = dmx(&s, t, Some(ov));
    assert!(r1.looks.iter().any(|l| l.intensity > 0.05 && l.color[0] > 100.0), "live pair override applied");
}

#[test]
fn dim_gold_on_the_bars_is_amber_not_olive() {
    assert!(LIBRARY.iter().any(|s| s.base.id == "gold"), "a scheme with gold in it");
    for s in LIBRARY.iter().flat_map(|s| [&s.base, &s.contrast, &s.accent]).filter(|w| w.id == "gold") {
        assert!((s.bar.g as f32) < 0.6 * s.bar.r as f32, "{} {}", s.bar.r, s.bar.g);
    }
}

/// A voice alone gets the center spotlight, and says so; with Big moments off it does not.
#[test]
fn a_voice_alone_gets_the_center_light() {
    let mut a = story().clone();
    let i = a.sections.iter().position(|s| s.kind == perform_lighting::analysis::SectionKind::Break).expect("a break");
    a.sections[i].reason = "break: sung (voice on 100% of its bars) at 40% energy".into();
    (a.sections[i].low, a.sections[i].energy) = (0.1, 0.4);
    let on = |a: &Analysis, off: bool| {
        let mut p = GenParams::preset("club");
        p.ideas.mode = "auto".into();
        if off {
            p.rows = Some(serde_json::from_str(r#"{"moments":"off"}"#).unwrap());
        }
        generate_with(a, &p).blocks.iter().any(|b| b.why.contains("a voice alone"))
    };
    assert!(on(&a, false));
    assert!(!on(&a, true), "Big moments off");
    assert!(!on(story(), false), "nobody sings there");
}
