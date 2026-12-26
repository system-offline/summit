//! [colorsets] Colour sets (perform/LIGHTING_COLORSETS.md):
//! - with no colour set everything is as it was (shows, parameters, frames);
//! - every colour of a themed variant is one of the theme's inks (or white, or off), generated
//!   from the plan or derived from any show, and the theme's first colour leads;
//! - variants are stored beside the show, found again, and remade when the show changes;
//! - a change of theme crossfades every deck over two bars and never goes dark.
use std::sync::{Arc, OnceLock};

use perform_lighting::analysis::{analyse_pcm_v3 as analyse_pcm, Analysis};
use perform_lighting::colorsets::{self, live::Active, store, ColorTheme, Palette};
use perform_lighting::energy::EnergyLevel;
use perform_lighting::generate::{generate, generate_with, GenParams, STYLES};
use perform_lighting::pixels::venue::pixel_bars_venue;
use perform_lighting::render::{pad2, DeckShow};
use perform_lighting::show::SectionKind;
use perform_lighting::soundswitch::venues;
use perform_lighting::{Color, DeckInput, Look, MixInput, Renderer, Settings, Show};

fn scratch() -> &'static std::path::PathBuf {
    static D: OnceLock<std::path::PathBuf> = OnceLock::new();
    D.get_or_init(|| {
        let d = std::env::temp_dir().join(format!("summit-colorsets-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::env::set_var("SUMMIT_LIGHTING_DIR", &d);
        d
    })
}

fn story() -> &'static Analysis {
    static A: OnceLock<Analysis> = OnceLock::new();
    scratch();
    A.get_or_init(|| {
        let sr = 22050;
        let (pcm, bpm, off, _) = summit_analysis::dramaturgy::synth_story_track(sr);
        analyse_pcm(&pcm, sr, bpm, off)
    })
}

fn with_id(a: &Analysis, id: &str) -> Analysis {
    let mut a = a.clone();
    a.track_id = id.into();
    a
}

fn themed(p: &GenParams, t: &ColorTheme, level: EnergyLevel) -> GenParams {
    let mut q = p.clone();
    q.theme = Some(t.clone());
    q.energy = level;
    q
}

#[test]
fn no_colour_set_changes_nothing() {
    let a = story();
    for style in STYLES {
        let p = GenParams::preset(style);
        let show = generate_with(a, &p);
        let j = show.to_json();
        assert!(!j.contains("\"theme\"") && !j.contains("\"colorset\""), "{style}: a show without a set mentions one");
        // an empty set in the parameters is no set (the app always sends the field)
        let mut v = serde_json::to_value(&p).unwrap();
        v["colorset"] = "".into();
        assert_eq!(generate(a, &v.to_string()).to_json(), generate(a, &serde_json::to_string(&p).unwrap()).to_json());
    }
    // the plan does not depend on the theme: same sections, same lanes, same cue times
    let p = GenParams::preset("club");
    let high = generate_with(a, &p);
    let t = &colorsets::example().themes[0];
    let v = generate_with(a, &themed(&p, t, EnergyLevel::High));
    assert!(perform_lighting::energy::store::lines_up(&high, &v));
    assert_eq!(high.tracks.len(), v.tracks.len());
    for (x, y) in high.tracks.iter().zip(&v.tracks) {
        assert_eq!(x.cues.len(), y.cues.len());
        for (c, d) in x.cues.iter().zip(&y.cues) {
            assert_eq!((c.start, c.end, c.intensity, c.strobe), (d.start, d.end, d.intensity, d.strobe));
        }
    }
}

/// Light per theme colour (level × beats), by hue family of the colour.
fn lead_family(show: &Show) -> Option<u8> {
    let mut w = [0f64; 13];
    for tr in &show.tracks {
        for c in &tr.cues {
            if let Some(f) = perform_lighting::schemes::hue_family(&c.color.to_f()) {
                w[f as usize] += (c.end - c.start) * c.intensity as f64;
            }
        }
    }
    (0..12u8).max_by(|a, b| w[*a as usize].total_cmp(&w[*b as usize]))
}

#[test]
fn every_colour_of_a_generated_variant_is_the_themes() {
    let a = story();
    let set = colorsets::example();
    let mut extra = vec![];
    for scheme in ["auto", "off"] {
        for palette in ["auto", "rainbow"] {
            extra.push((scheme, palette));
        }
    }
    for style in STYLES {
        for seed in [1, 7] {
            for (scheme, palette) in &extra {
                let mut p = GenParams::preset(style);
                p.seed = seed;
                p.scheme = scheme.to_string();
                p.palette = palette.to_string();
                for t in &set.themes {
                    for level in [EnergyLevel::High, EnergyLevel::Low] {
                        let v = generate_with(a, &themed(&p, t, level));
                        let bad = colorsets::outside(&v, t);
                        assert!(bad.is_empty(), "{style}/{seed}/{scheme}/{palette} {} {level:?}: {:?}", t.name, &bad[..bad.len().min(5)]);
                    }
                    // the theme's first colour leads (the room colour)
                    let v = generate_with(a, &themed(&p, t, EnergyLevel::High));
                    let first = perform_lighting::schemes::hue_family(&Palette::of(t).chroma[0].wedge.to_f());
                    let lead = lead_family(&v);
                    let pal = Palette::of(t);
                    let lead_is_theme = pal.chroma.iter().any(|k| [k.wedge, k.bar].iter().any(|c| perform_lighting::schemes::hue_family(&c.to_f()) == lead));
                    assert!(lead_is_theme, "{style}/{seed}/{scheme}/{palette} {}: lead {lead:?}", t.name);
                    if *scheme == "auto" && *palette == "auto" {
                        assert_eq!(lead, first, "{style}/{seed} {}: the theme's first colour should lead", t.name);
                    }
                }
            }
        }
    }
}

#[test]
fn any_show_is_derived_into_the_theme() {
    let a = story();
    let set = colorsets::example();
    // a classic-palette show (rainbows and all), an imported-style show (per-fixture tracks)
    let mut p = GenParams::preset("club");
    p.scheme = "off".into();
    p.palette = "rainbow".into();
    let classic = generate_with(a, &p);
    let mut fixtures = generate_with(a, &GenParams::preset("club"));
    for (i, t) in fixtures.tracks.iter_mut().enumerate() {
        t.group = format!("fixture:{}", 1000 + i);
    }
    fixtures.params = None;
    fixtures.meta.generator = "soundswitch-import".into();
    for show in [&classic, &fixtures] {
        for t in &set.themes {
            let v = colorsets::derive(show, &set, t, None);
            let bad = colorsets::outside(&v, t);
            assert!(bad.is_empty(), "{}: {:?}", t.name, &bad[..bad.len().min(5)]);
            assert!(perform_lighting::energy::store::lines_up(show, &v));
            assert!(v.theme.as_ref().unwrap().derived);
            // derive twice = derive once
            let again = colorsets::derive(&v, &set, t, None);
            assert_eq!(again.tracks, v.tracks);
            // the show's most used colour became the theme's first
            // (cue by cue: a rainbow's eleven hues fold onto the theme's few, so another of them may add up to more)
            let fam = |c: &Color| perform_lighting::schemes::hue_family(&c.to_f());
            let (from, to) = (lead_family(show), fam(&Palette::of(t).chroma[0].wedge));
            let mut n = 0;
            for (x, y) in show.tracks.iter().zip(&v.tracks).flat_map(|(x, y)| x.cues.iter().zip(&y.cues)).filter(|(x, _)| fam(&x.color) == from) {
                // (a color that already is one of the theme's stays: `Mapping::map`)
                assert!(fam(&y.color) == to || y.color == x.color, "{}: {:?} became {:?}", t.name, x.color, y.color);
                n += 1;
            }
            assert!(n > 0);
            // and the Low of it is in the theme too
            let low = perform_lighting::energy::soften::derive(&v);
            assert!(colorsets::outside(&low, t).is_empty());
        }
    }
}

#[test]
fn variants_are_stored_found_and_remade_when_the_show_changes() {
    scratch();
    let pristine = with_id(story(), "colorsets-store");
    let mut a = pristine.clone();
    let sync = perform_lighting::dropsync::before_generate(&mut a);
    // the user's set (saved as the app does)
    let mut set = colorsets::example();
    set.id = String::new();
    set.name = "Saturday club".into();
    let saved = store::save_sets(&[set]).unwrap();
    let set = saved[0].clone();
    assert_eq!(set.id, "saturday_club");
    assert!(store::sets_path().starts_with(scratch()));
    let style = format!(r#"{{"style":"club","seed":5,"colorset":"{}"}}"#, set.id);
    // what the generation job does
    let mut high = generate(&a, &style);
    high.sync = Some(sync);
    high.meta.created = 1_800_000_000;
    perform_lighting::edit::save_generated(&high).unwrap();
    let (n, _ms) = store::generate_variants(&a, &style, &high);
    assert_eq!(n, set.themes.len());
    let loaded = Show::load("colorsets-store").unwrap();
    for t in &set.themes {
        let (hi, lo, src) = store::variants_for(&loaded, &set, t, None);
        assert_eq!(src, store::Source::Stored, "{}", t.name);
        assert!(!hi.theme.as_ref().unwrap().derived);
        assert_eq!(lo.energy.as_ref().unwrap().level, "low");
        assert!(colorsets::outside(&hi, t).is_empty() && colorsets::outside(&lo, t).is_empty());
        assert!(hi.theme.as_ref().unwrap().why().contains(&t.name));
        // a themed show's Low (the energy layer's fallback) is its stored Low, not the show's
        let (l2, _) = perform_lighting::energy::store::low_for(&hi);
        assert_eq!(l2.tracks, lo.tracks);
    }
    assert!(!perform_lighting::energy::store::low_path("colorsets-store").exists(), "themes never write the show's own Low");

    // an edit: the stored variants are not its variants; derived from the edit, stored, found again
    let mut edited = loaded.clone();
    edited.tracks[0].cues.truncate(3);
    perform_lighting::edit::save_user_edit(&mut edited, 1).unwrap();
    let t = &set.themes[1];
    let (v, _, src) = store::variants_for(&edited, &set, t, None);
    assert_eq!(src, store::Source::Derived);
    assert!(colorsets::outside(&v, t).is_empty());
    assert_eq!(v.tracks[0].cues.len(), 3);
    assert_eq!(store::variants_for(&edited, &set, t, None).2, store::Source::Stored);
    // … and undo (the generated show again): one variant is kept per track and theme, so the edit's
    // replaced it; with the analysis cached (as after any generation in the app) it is generated again
    perform_lighting::edit::save_analysis(&pristine).unwrap();
    assert_eq!(store::variants_for(&loaded, &set, t, None).2, store::Source::Generated);
    assert_eq!(store::variants_for(&loaded, &set, t, None).2, store::Source::Stored);

    // a machine show whose variants are missing, with its analysis cached: generated and stored
    store::remove_variants("colorsets-store");
    assert!(!store::variant_path(&t.key(), "colorsets-store", false).exists());
    assert_eq!(store::variants_for(&loaded, &set, t, None).2, store::Source::Generated);
    assert_eq!(store::variants_for(&loaded, &set, t, None).2, store::Source::Stored);

    // changing a theme's colours: new variants (renaming keeps them)
    let mut t2 = t.clone();
    t2.name = "Night blue".into();
    assert_eq!(store::variants_for(&loaded, &set, &t2, None).2, store::Source::Stored);
    t2.colors[0] = [20, 20, 255];
    assert_ne!(store::variants_for(&loaded, &set, &t2, None).2, store::Source::Stored);
}

fn rig() -> perform_lighting::Venue {
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/SoundSwitchVenues.bin")).unwrap();
    pixel_bars_venue(&venues::import(&b, "MAIN", "test").unwrap()).unwrap()
}

fn deck(pos: f64, bpm: f64) -> DeckInput {
    DeckInput { loaded: true, load_gen: 1, playing: true, position: pos, rate: 1.0, volume: 1.0, bpm, beat_offset: 0.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() }
}

fn frame(r: &mut Renderer, pos: f64, now: f64, bpm: f64, s: &Settings) -> Vec<Look> {
    let inp = MixInput { decks: pad2([deck(pos, bpm), DeckInput::default()]), crossfader: 0.5, published_at: 0.0 };
    r.render(&inp, now, s);
    r.looks.clone()
}

fn energy_of(l: &[Look]) -> f32 {
    l.iter().map(|x| x.intensity).sum()
}

#[test]
fn a_change_of_theme_crossfades_over_two_bars_and_never_goes_dark() {
    scratch();
    let a = with_id(story(), "colorsets-live");
    let high = generate_with(&a, &GenParams::preset("club"));
    let set = colorsets::example();
    let (green, red) = (&set.themes[0], &set.themes[2]);
    let bpm = high.meta.bpm;
    let drop = high.sections.iter().find(|s| s.kind == SectionKind::Drop).unwrap();
    let t0 = (high.meta.beat_offset_ms + (drop.start + 4.0) * 60000.0 / bpm) / 1000.0;
    let venue = rig();
    // (no flash limit: what it holds back depends on the frames before, and these renderers saw different ones)
    let s = Settings { autoloop: None, flash_limit: 0, ..Default::default() };
    let make = |show: &Show, theme: Option<&ColorTheme>| {
        let mut r = Renderer::new(venue.clone());
        r.energy.inline = true;
        r.theme.inline = true;
        r.theme.target = theme.map(|t| Arc::new(Active::new(set.clone(), t.clone())));
        r.decks[0] = Some(DeckShow { show: Arc::new(r.prepare(show.clone())), gen: Some(1) });
        r
    };
    let (gv, _, _) = store::variants_for(&high, &set, green, Some(&venue));
    let (rv, _, _) = store::variants_for(&high, &set, red, Some(&venue));
    let mut plain = make(&high, None);
    let mut rg = make(&gv, None);
    let mut rr = make(&rv, None);
    let mut r = make(&high, Some(green));
    let dt = 1.0 / 44.0;
    let at = |k: i32| (t0 + k as f64 * dt, 100.0 + k as f64 * dt);
    let mut k = 0;
    // a deck loaded in a theme plays its variant at once (nothing to fade from), at no extra cost
    for _ in 0..10 {
        let (pos, now) = at(k);
        assert_eq!(frame(&mut r, pos, now, bpm, &s), frame(&mut rg, pos, now, bpm, &s), "not the green variant");
        frame(&mut plain, pos, now, bpm, &s);
        k += 1;
    }
    // switch to red: two bars of crossfade, the light never drops below both variants
    r.theme.target = Some(Arc::new(Active::new(set.clone(), red.clone())));
    let frames = (8.0 * 60.0 / bpm / dt).ceil() as i32 + 4;
    let mut lit = 0;
    let mut mid_mixed = false;
    for f in 0..frames {
        let (pos, now) = at(k);
        let x = frame(&mut r, pos, now, bpm, &s);
        let g = frame(&mut rg, pos, now, bpm, &s);
        let rd = frame(&mut rr, pos, now, bpm, &s);
        for i in 0..x.len() {
            let (lo, hi) = (g[i].intensity.min(rd[i].intensity), g[i].intensity.max(rd[i].intensity));
            assert!(x[i].intensity >= lo - 0.02 && x[i].intensity <= hi + 0.02, "fixture {i} frame {f}: {} outside {lo}..{hi}", x[i].intensity);
        }
        if f == frames / 2 && x != g && x != rd {
            mid_mixed = true;
        }
        lit += (energy_of(&x) > 0.05) as i32;
        k += 1;
    }
    assert!(mid_mixed, "halfway through, the deck should be between green and red");
    assert!(lit > frames * 3 / 4, "the rig went dark during the change");
    for _ in 0..10 {
        let (pos, now) = at(k);
        assert_eq!(frame(&mut r, pos, now, bpm, &s), frame(&mut rr, pos, now, bpm, &s), "two bars later: the red variant");
        frame(&mut rg, pos, now, bpm, &s);
        k += 1;
    }
    // no colour set again: back to the show's own colours, then exactly the plain renderer
    r.theme.target = None;
    for _ in 0..frames {
        let (pos, now) = at(k);
        frame(&mut r, pos, now, bpm, &s);
        frame(&mut plain, pos, now, bpm, &s);
        k += 1;
    }
    for _ in 0..10 {
        let (pos, now) = at(k);
        assert_eq!(frame(&mut r, pos, now, bpm, &s), frame(&mut plain, pos, now, bpm, &s), "no set: the show's own colours");
        k += 1;
    }
}

#[test]
fn autoloops_play_in_the_theme() {
    let venue = rig();
    let set = colorsets::example();
    let t = &set.themes[0];
    let mut r = Renderer::new(venue.clone());
    r.theme.inline = true;
    r.theme.target = Some(Arc::new(Active::new(set.clone(), t.clone())));
    let s = Settings::default();
    let allowed = Palette::of(t).allowed();
    let (mut seen, mut ok) = (0, 0);
    for k in 0..200 {
        let tt = k as f64 / 44.0;
        let looks = frame(&mut r, tt, 50.0 + tt, 120.0, &s);
        for l in looks.iter().filter(|l| l.intensity > 0.05) {
            let c = Color { r: l.color[0].round() as u8, g: l.color[1].round() as u8, b: l.color[2].round() as u8, w: l.color[3].round() as u8, a: l.color[4].round() as u8, uv: l.color[5].round() as u8 };
            // (the renderer may cross-fade between two theme colours inside a chase: hue families must be the theme's)
            let fam = perform_lighting::schemes::hue_family(&c.to_f());
            // (a fade between two of its colours passes the hues between them: a neighbour family)
            let near = |f: u8| allowed.iter().filter_map(|a| perform_lighting::schemes::hue_family(&a.to_f())).any(|g| g == 12 || f == 12 || (g as i32 - f as i32).rem_euclid(12).min((f as i32 - g as i32).rem_euclid(12)) <= 1);
            if fam.is_none_or(near) {
                ok += 1;
            }
            seen += 1;
        }
    }
    assert!(seen > 0 && ok == seen, "autoloop: {ok} of {seen} lit fixtures in {}'s colours", t.name);
}

#[test]
fn show_palette_supports_eight_slots_and_live_ephemeral_pair() {
    scratch();
    // Default Club Palette ships 6 iconic 2-colour pairs
    let ex = colorsets::example();
    assert_eq!(ex.name, "Club Palette");
    assert_eq!(ex.themes.len(), 6);
    assert_eq!(colorsets::MAX_THEMES, 8);
    for t in &ex.themes {
        assert_eq!(t.colors.len(), 2, "{}: expected 2-colour pair", t.name);
    }

    // Saving up to 8 slots preserves all 8; > 8 truncates to 8.
    let mut ten = ex.clone();
    ten.id = "eight_slot_test".into();
    for i in 0..4u64 {
        let p = perform_lighting::schemes::pool::sample_pair(100 + i, None);
        ten.themes.push(perform_lighting::schemes::pool::pair_to_theme(&p, &format!("extra_{i}"), &p.display_name()));
    }
    assert_eq!(ten.themes.len(), 10);
    let saved = store::save_sets(&[ten]).unwrap();
    assert_eq!(saved[0].themes.len(), 8);

    // Ephemeral live pair renders strictly inside its 2 colours without writing cache files to disk.
    let a = with_id(story(), "colorsets-ephemeral-pair");
    let high = generate_with(&a, &GenParams::preset("club"));
    let pair = perform_lighting::schemes::pool::sample_pair(42, None);
    let theme = perform_lighting::schemes::pool::pair_to_theme(&pair, "live_pair", &pair.display_name());
    let live_set = colorsets::ColorSet { id: "live".into(), name: "Live".into(), themes: vec![theme.clone()] };
    let (hi, lo, _src) = store::variants_for(&high, &live_set, &theme, Some(&rig()));
    assert!(colorsets::outside(&hi, &theme).is_empty());
    assert!(colorsets::outside(&lo, &theme).is_empty());
    assert!(!store::variant_path(&theme.key(), "colorsets-ephemeral-pair", false).exists(), "ephemeral live pairs should not write variant files to disk");
}
