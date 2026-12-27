//! [energy] Energy levels (perform/LIGHTING_ENERGY.md):
//! - High is the show as it was generated before levels existed (pinned fingerprints);
//! - Low keeps the theming (scheme, motif, sections, colours) and is lower on level, peaks,
//!   flashes, strobe time and motion, generated or softened from a High show;
//! - the Low is stored beside the High and found again; a stale / missing one is remade;
//! - the renderer crossfades a deck between its variants when the level changes.
use std::sync::{Arc, OnceLock};

use perform_lighting::analysis::{analyse_pcm_v3 as analyse_pcm, Analysis};
use perform_lighting::energy::measure::{colour_match, measure};
use perform_lighting::energy::store::{self, LowSource};
use perform_lighting::energy::{soften, Energy, EnergyLevel};
use perform_lighting::generate::{generate, generate_with, GenParams, STYLES};
use perform_lighting::pixels::venue::pixel_bars_venue;
use perform_lighting::render::{pad2, DeckShow};
use perform_lighting::show::{Effect, SectionKind};
use perform_lighting::soundswitch::venues;
use perform_lighting::{DeckInput, MixInput, Renderer, Settings, Show};

/// One scratch lighting folder for the whole test process (never the user's).
fn scratch() -> &'static std::path::PathBuf {
    static D: OnceLock<std::path::PathBuf> = OnceLock::new();
    D.get_or_init(|| {
        let d = std::env::temp_dir().join(format!("summit-energy-test-{}", std::process::id()));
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

fn params(style: &str, seed: u64, auto: bool) -> GenParams {
    let mut p = GenParams::preset(style);
    p.seed = seed;
    if auto {
        p.ideas = perform_lighting::ideas::IdeaParams::auto();
    }
    p
}

fn low_of(p: &GenParams) -> GenParams {
    let mut q = p.clone();
    q.energy = EnergyLevel::Low;
    q
}

fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// (Re-pinned by redfix: scheme builds no longer wash to white. Re-pinned by [looks]: groove lock, the
/// drop hit, the breath, strobe / chase caps, clean reds, per-track scheme lean. Re-pinned after
/// Phase 2 club colour pool + Phase 4 Dog Blood 39-move pool + Phase 5 Peak/Lounge dual generation +
/// smooth 44 Hz Peak chases without forced walk quantization. Re-pinned for restraint: mirrored drops, held pictures,
/// builds that keep white and the full rig for the drop. Re-pinned for gliding moves. Re-pinned: pulses,
/// fills and pixel patterns within the flash limit at every tempo and Chase speed. Re-pinned: builds that speed up within it.)
/// Fingerprints of the High (Peak) show on the synthetic story track, taken with
/// `cargo run -p perform_lighting --example energy_golden`:
/// style, seed, Ideas manual, Ideas auto. If the generator is changed on purpose, re-pin them
/// with that example; if this fails after touching `energy/`, the High show is no longer the
/// show as it was.
const GOLDEN: &[(&str, u64, u64, u64)] = &[
    ("club", 1, 0x2d2004865c2c26eb, 0x2905a7db44ad375a),
    ("club", 7, 0x1aa065ef3b66e87b, 0x49b494646e37e68e),
    ("club", 48213, 0x9c2d1f0dbe3d0751, 0x5d7697c09d005d34),
];

#[test]
fn high_is_the_show_as_it_was() {
    let a = story();
    for &(style, seed, manual, auto) in GOLDEN {
        for (is_auto, want) in [(false, manual), (true, auto)] {
            let show = generate_with(a, &params(style, seed, is_auto));
            assert!(show.energy.is_none());
            assert_eq!(fnv(&show.to_json()), want, "{style} seed {seed} auto {is_auto}: the High show changed");
        }
    }
    // the entry point the jobs use always makes the High, whatever the parameters say
    assert_eq!(generate(a, r#"{"style":"club","energy":"low"}"#), generate(a, "club"));
}

fn theme(s: &Show) -> (Vec<(f64, String)>, Option<String>, Vec<(SectionKind, f64, f64)>) {
    (s.schemes.iter().map(|x| (x.start, x.scheme.clone())).collect(), s.motif.as_ref().map(|m| m.id.clone()), s.sections.iter().map(|x| (x.kind, x.start, x.end)).collect())
}

fn assert_lower(what: &str, high: &Show, low: &Show) {
    let (h, l) = (measure(high), measure(low));
    let en = Energy::LOW;
    // the theming: same scheme per section, same motif, same sections, the same colours on stage
    assert_eq!(theme(high), theme(low), "{what}: theming changed");
    assert_eq!(high.motif.as_ref().map(|m| (m.family, m.shape)), low.motif.as_ref().map(|m| (m.family, m.shape)), "{what}");
    for (i, (x, y)) in h.section_colour.iter().zip(&l.section_colour).enumerate() {
        if let Some(c) = colour_match(x, y) {
            assert!(c > 0.7, "{what}: section {i} ({:?}) changed colour: {x:?} vs {y:?} ({c:.2})", h.section_kinds[i]);
        }
    }
    // lower: level, ceiling, flashes, strobe, movement
    assert!(l.mean < 0.85 * h.mean && l.mean > 0.25 * h.mean, "{what}: mean {} vs {}", l.mean, h.mean);
    assert!(l.peak <= en.ceiling + 0.01, "{what}: peak {} above the ceiling", l.peak);
    assert!(l.peak < h.peak, "{what}: peak {} vs {}", l.peak, h.peak);
    assert!(l.flashes_per_min <= 0.5 * h.flashes_per_min + 0.5, "{what}: flashes {} vs {}", l.flashes_per_min, h.flashes_per_min);
    assert!(l.strobe_s <= 0.01, "{what}: {} s of strobe", l.strobe_s);
    assert!(l.strobe_s <= h.strobe_s);
    assert!(l.travel <= h.travel + 1e-3, "{what}: travel {} vs {}", l.travel, h.travel);
    assert!(l.activity < 0.7 * h.activity, "{what}: activity {} vs {}", l.activity, h.activity);
    // a drop still reads as a drop
    if h.drop_mean > 1.2 * h.rest_mean {
        assert!(l.drop_mean > 1.15 * l.rest_mean, "{what}: drops {} vs the rest {}", l.drop_mean, l.rest_mean);
    }
    // structurally: no strobe, no hits, no Build effect, no white flash cues
    for c in low.tracks.iter().flat_map(|t| &t.cues) {
        assert!(c.strobe.is_none(), "{what}: a strobe cue at {}", c.start);
        assert!(!matches!(c.effect, Some(Effect::Hits(_)) | Some(Effect::Build(_))), "{what}: a hit / Build cue at {}", c.start);
        if !c.effect.as_ref().is_some_and(|e| e.is_mask()) {
            assert!(c.intensity <= en.ceiling + 1e-6 && c.intensity_to.unwrap_or(0.0) <= en.ceiling + 1e-6, "{what}: cue at {} above the ceiling", c.start);
        }
    }
}

#[test]
fn low_keeps_the_theme_and_is_lower() {
    let a = story();
    for style in STYLES {
        for seed in [1u64, 7, 48213] {
            let p = params(style, seed, true);
            let (high, low) = (generate_with(a, &p), generate_with(a, &low_of(&p)));
            assert_eq!(low.energy.as_ref().map(|e| e.level.as_str()), Some("low"));
            assert!(low.meta.notes.iter().any(|n| n.starts_with("low energy")));
            assert_lower(&format!("{style} {seed} generated"), &high, &low);
            // same input, same Low
            assert_eq!(low, generate_with(a, &low_of(&p)));
        }
    }
}

#[test]
fn a_low_softened_from_a_high_show_holds_the_same() {
    let a = story();
    for style in STYLES {
        for seed in [1u64, 7] {
            let high = generate_with(a, &params(style, seed, true));
            let low = soften::derive(&high);
            assert!(low.energy.as_ref().is_some_and(|e| e.derived));
            assert_lower(&format!("{style} {seed} derived"), &high, &low);
            assert_eq!(soften::derive(&low), low, "softening a Low again changes nothing");
        }
    }
    // the classic generator (no motif), every style
    for style in STYLES {
        let mut p = params(style, 3, false);
        p.cohesion = 0.0;
        let high = generate_with(a, &p);
        let (h, l) = (measure(&high), measure(&soften::derive(&high)));
        assert!(l.mean < h.mean && l.strobe_s <= 0.01 && l.peak <= Energy::LOW.ceiling + 0.01, "{style}: {l:?}");
        let (h, l) = (h, measure(&generate_with(a, &low_of(&p))));
        assert!(l.mean < h.mean && l.strobe_s <= 0.01 && l.peak <= Energy::LOW.ceiling + 0.01, "{style} generated: {l:?}");
    }
}

fn with_id(a: &Analysis, id: &str) -> Analysis {
    let mut a = a.clone();
    a.track_id = id.into();
    a
}

#[test]
fn the_low_is_stored_with_its_high_and_remade_when_it_is_not_its_low() {
    scratch();
    let pristine = with_id(story(), "energy-store");
    let mut a = pristine.clone();
    let sync = perform_lighting::dropsync::before_generate(&mut a); // as the job: sections settled first
    let style = r#"{"style":"club","seed":5,"ideas":{"mode":"auto"}}"#;
    // what the generation job does
    let mut high = generate(&a, style);
    high.sync = Some(sync.clone());
    high.meta.created = 1_800_000_000;
    let mut low = store::generate_low(&a, style);
    perform_lighting::edit::save_generated(&high).unwrap();
    store::save_low(&high, &mut low).unwrap();
    assert!(store::low_path("energy-store").starts_with(scratch()));
    // the show file is the High alone, as always
    let loaded = Show::load("energy-store").unwrap();
    assert_eq!(store::fingerprint(&loaded), store::fingerprint(&high));
    let (got, src) = store::low_for(&loaded);
    assert_eq!(src, LowSource::Stored);
    assert!(!got.energy.as_ref().unwrap().derived);
    assert_lounge_design("stored lounge", &got);
    assert_eq!(store::fingerprint(&got), store::fingerprint(&low));
    assert_eq!(got.meta.created, high.meta.created);
    assert!(store::lines_up(&high, &got));

    // a new variation replaces the High: the stored Low is not its Low. Without the analysis: softened …
    let mut v2 = generate(&a, r#"{"style":"club","seed":6,"ideas":{"mode":"auto"}}"#);
    v2.sync = Some(sync);
    v2.meta.created = 1_800_000_100;
    perform_lighting::edit::save_generated(&v2).unwrap();
    let (got, src) = store::low_for(&v2);
    assert_eq!(src, LowSource::Derived);
    assert_eq!(theme(&got), theme(&v2));
    // … with the cached analysis (as after any generation in the app): generated from the High's own
    // parameters, and stored
    perform_lighting::edit::save_analysis(&pristine).unwrap();
    let (got, src) = store::low_for(&v2);
    assert_eq!(src, LowSource::Generated);
    assert!(!got.energy.as_ref().unwrap().derived);
    assert_lounge_design("generated lounge", &got);
    assert_eq!(theme(&got), theme(&v2));
    assert_eq!(store::low_for(&v2).1, LowSource::Stored);
    // undo (the first variation is the High again): its Low comes back the same
    let (again, src) = store::low_for(&high);
    assert_eq!(src, LowSource::Generated);
    assert_eq!(again.tracks, low.tracks);

    // a user-edited show: softened from the edit itself (the edit is the user's High)
    let mut edited = high.clone();
    edited.tracks[0].cues.truncate(3);
    perform_lighting::edit::save_user_edit(&mut edited, 1).unwrap();
    let (got, src) = store::low_for(&edited);
    assert_eq!(src, LowSource::Derived);
    assert!(got.edit.is_some());

    // removing the show removes its Low
    store::remove_low("energy-store");
    assert!(!store::low_path("energy-store").exists());
}

fn rig() -> perform_lighting::Venue {
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/SoundSwitchVenues.bin")).unwrap();
    pixel_bars_venue(&venues::import(&b, "MAIN", "test").unwrap()).unwrap()
}

fn deck(pos: f64, bpm: f64) -> DeckInput {
    DeckInput { loaded: true, load_gen: 1, playing: true, position: pos, rate: 1.0, volume: 1.0, bpm, beat_offset: 0.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() }
}

/// (fixture levels, cell levels) of one rendered frame.
fn frame(r: &mut Renderer, pos: f64, now: f64, bpm: f64, s: &Settings) -> (Vec<f32>, Vec<f32>) {
    let inp = MixInput { decks: pad2([deck(pos, bpm), DeckInput::default()]), crossfader: 0.5, published_at: 0.0 };
    r.render(&inp, now, s);
    let mut cells = vec![];
    r.px.cells_into(&r.venue, &r.looks, &mut cells);
    (r.looks.iter().map(|l| l.intensity).collect(), cells.iter().map(|l| l.intensity).collect())
}

#[test]
fn a_change_of_level_crossfades_and_never_jumps_or_goes_dark() {
    scratch();
    let a = with_id(story(), "energy-live");
    let high = generate_with(&a, &params("club", 7, true));
    let low = soften::derive(&high); // what the renderer finds for a show without files
    let bpm = high.meta.bpm;
    let drop = high.sections.iter().find(|s| s.kind == SectionKind::Drop).unwrap();
    let t0 = (high.meta.beat_offset_ms + (drop.start + 8.0) * 60000.0 / bpm) / 1000.0;
    let venue = rig();
    let s = Settings { autoloop: None, ..Default::default() };
    let make = |show: &Show, level: EnergyLevel| {
        let mut r = Renderer::new(venue.clone());
        r.energy.inline = true;
        r.energy.target = level;
        r.decks[0] = Some(DeckShow { show: Arc::new(r.prepare(show.clone())), gen: Some(1) });
        r
    };
    // references: the High alone, the Low show alone
    let mut rh = make(&high, EnergyLevel::High);
    let mut rl = make(&low, EnergyLevel::High);
    let mut r = make(&high, EnergyLevel::High);
    let dt = 1.0 / 44.0;
    let beat_s = 60.0 / bpm;
    let mut prev_mix = 0.0;
    let mut k = 0;
    let at = |k: i32| (t0 + k as f64 * dt, 100.0 + k as f64 * dt);
    // at High: exactly the High
    for _ in 0..10 {
        let (pos, now) = at(k);
        assert_eq!(frame(&mut r, pos, now, bpm, &s), frame(&mut rh, pos, now, bpm, &s), "High is not the High");
        k += 1;
    }
    assert_eq!(r.energy.mix(0), 0.0);
    // switch to Low mid-drop
    r.energy.target = EnergyLevel::Low;
    let frames = (2.0 * beat_s / dt).ceil() as i32 + 4;
    let mut lit = 0;
    for _ in 0..frames {
        let (pos, now) = at(k);
        let (f, c) = frame(&mut r, pos, now, bpm, &s);
        let (fh, ch) = frame(&mut rh, pos, now, bpm, &s);
        let (fl, cl) = frame(&mut rl, pos, now, bpm, &s);
        let mix = r.energy.mix(0);
        assert!(mix >= prev_mix && mix - prev_mix <= 0.05, "mix jumped {prev_mix} → {mix}");
        prev_mix = mix;
        // every fixture and every cell lies between its High and its Low: a crossfade, no jump, no black
        for (what, x, h, l) in [("fixture", &f, &fh, &fl), ("cell", &c, &ch, &cl)] {
            for i in 0..x.len() {
                // (a pixel bar's fixture level is the summary of its cells: the cells are what is held)
                if what == "fixture" && r.px.map.range(i).len() > 1 {
                    continue;
                }
                let (lo, hi) = (h[i].min(l[i]), h[i].max(l[i]));
                assert!(x[i] >= lo - 0.02 && x[i] <= hi + 0.02, "{what} {i} at mix {mix}: {} outside {lo}..{hi}", x[i]);
            }
        }
        lit += (f.iter().sum::<f32>() > 0.05) as i32;
        k += 1;
    }
    assert!(lit > frames * 3 / 4, "the rig went dark during the change ({lit} of {frames} frames lit)");
    assert_eq!(r.energy.mix(0), 1.0, "two beats later the deck plays its Low");
    // at Low: the Low show
    for _ in 0..10 {
        let (pos, now) = at(k);
        let ((f, c), (fl, cl)) = (frame(&mut r, pos, now, bpm, &s), frame(&mut rl, pos, now, bpm, &s));
        for (x, l) in f.iter().zip(&fl).chain(c.iter().zip(&cl)) {
            assert!((x - l).abs() < 1e-3, "Low is not the Low show: {x} vs {l}");
        }
        k += 1;
    }
    // and back up
    r.energy.target = EnergyLevel::High;
    for _ in 0..frames {
        let (pos, now) = at(k);
        frame(&mut r, pos, now, bpm, &s);
        k += 1;
    }
    let (pos, now) = at(k);
    assert_eq!(frame(&mut r, pos, now, bpm, &s), frame(&mut rh, pos, now, bpm, &s));
}

#[test]
fn autoloops_follow_the_level_too() {
    let venue = rig();
    let s = Settings::default(); // the "dynamic" autoloop for decks without a show
    let mean = |level: EnergyLevel| {
        let mut r = Renderer::new(venue.clone());
        r.energy.target = level;
        let mut sum = 0.0;
        for k in 0..352 {
            let t = k as f64 / 44.0;
            sum += frame(&mut r, t, 50.0 + t, 120.0, &s).0.iter().sum::<f32>();
        }
        sum
    };
    let (h, l) = (mean(EnergyLevel::High), mean(EnergyLevel::Low));
    assert!(h > 0.0 && l > 0.1 * h && l < 0.8 * h, "autoloop High {h} Low {l}");
}

fn assert_lounge_design(what: &str, show: &Show) {
    use perform_lighting::motion::Shape;
    for c in show.tracks.iter().flat_map(|t| &t.cues) {
        assert!(c.strobe.is_none(), "{what}: strobe cue at {}", c.start);
        match &c.effect {
            Some(Effect::Motion(fx)) => {
                assert!(!fx.snap, "{what}: snap=true in Lounge at {} ({:?})", c.start, fx.shape);
                assert_eq!(fx.pump, 0.0, "{what}: pump={} in Lounge at {}", fx.pump, c.start);
                assert!(!fx.walk, "{what}: walk=true in Lounge at {}", c.start);
                assert_eq!(fx.accel, 0, "{what}: accel={} in Lounge at {}", fx.accel, c.start);
                assert!(fx.period >= 8.0, "{what}: period={} < 8 beats in Lounge at {} ({:?})", fx.period, c.start, fx.shape);
                assert!(
                    matches!(
                        fx.shape,
                        Shape::BoothCore
                            | Shape::LowFloor
                            | Shape::Wave
                            | Shape::Fill
                            | Shape::PingPong
                            | Shape::CentreOut
                            | Shape::OutsideIn
                            | Shape::Comet
                            | Shape::ColourSweep
                    ),
                    "{what}: Peak-only harsh shape {:?} survived in Lounge at {}",
                    fx.shape,
                    c.start
                );
            }
            Some(Effect::Motif(fx)) => {
                assert!(fx.step_beats >= 2.0, "{what}: motif step_beats={} < 2.0 in Lounge at {}", fx.step_beats, c.start);
            }
            _ => {}
        }
    }
}

#[test]
fn lounge_is_designed_cocktail_hour_not_dimmed_peak() {
    let a = story();
    let mut structural_diffs = 0usize;
    for seed in [1u64, 7, 48213] {
        let p = params("club", seed, true);
        let peak = generate_with(a, &p);
        let lounge = generate_with(a, &low_of(&p));
        let derived = soften::derive(&peak);

        assert_lounge_design(&format!("club {seed} lounge"), &lounge);
        assert_lounge_design(&format!("club {seed} derived"), &derived);

        let (mp, ml, md) = (measure(&peak), measure(&lounge), measure(&derived));

        // Zero strobe, near-zero flashes, cocktail-hour ceiling (~0.55)
        assert_eq!(ml.strobe_s, 0.0, "seed {seed}: Lounge had strobe");
        assert_eq!(md.strobe_s, 0.0, "seed {seed}: Derived Lounge had strobe");
        assert!(ml.flashes_per_min <= 1.0, "seed {seed}: Lounge flashes_per_min={}", ml.flashes_per_min);
        assert!(ml.peak <= Energy::LOW.ceiling + 0.01, "seed {seed}: Lounge peak={}", ml.peak);
        assert!(ml.peak >= 0.12, "seed {seed}: Lounge too dark (peak={})", ml.peak);
        assert!(ml.mean > 0.25 * mp.mean && ml.mean < 0.85 * mp.mean, "seed {seed}: Lounge mean={} vs Peak {}", ml.mean, mp.mean);
        assert!(ml.activity < 0.6 * mp.activity, "seed {seed}: Lounge activity {} not much calmer than Peak {}", ml.activity, mp.activity);

        // Designed Lounge differs structurally in motion shapes/lanes from Peak (not just scaled intensity)
        let peak_shapes: Vec<_> = peak.tracks.iter().flat_map(|t| &t.cues).filter_map(|c| match &c.effect { Some(Effect::Motion(fx)) => Some(fx.shape), _ => None }).collect();
        let lounge_shapes: Vec<_> = lounge.tracks.iter().flat_map(|t| &t.cues).filter_map(|c| match &c.effect { Some(Effect::Motion(fx)) => Some(fx.shape), _ => None }).collect();
        if peak_shapes != lounge_shapes {
            structural_diffs += 1;
        }
    }
    assert_eq!(structural_diffs, 3, "Lounge must use designed calm motion shapes, not just Peak shapes dimmed");
}
