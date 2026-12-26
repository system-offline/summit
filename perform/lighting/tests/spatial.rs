//! [spatial] Spatial families (`src/spatial/`): mirror symmetry and beat-locking of the wedge
//! sweeps and the pixel families, the generator pass, the Pixel effects toggle, generation time.
use std::sync::OnceLock;

use perform_lighting::analysis::{analyse_pcm_v3 as analyse_pcm, Analysis}; // [fuse] generator fixtures: v3 sections
use perform_lighting::generate::{generate_with, GenParams, STYLES};
use perform_lighting::ideas::IdeaParams;
use perform_lighting::pixels::effects::{prepare, sample, Ctx, Px};
use perform_lighting::pixels::{Pattern, PixelFx, PxDir};
use perform_lighting::show::{Color, Effect, Look, Show};
use perform_lighting::spatial::{self, sweep_look, Family, SweepFx, Variation};

fn story() -> &'static Analysis {
    static A: OnceLock<Analysis> = OnceLock::new();
    A.get_or_init(|| {
        let sr = 22050;
        let (pcm, bpm, off, _) = summit_analysis::dramaturgy::synth_story_track(sr);
        analyse_pcm(&pcm, sr, bpm, off)
    })
}

const BASE: [f32; 6] = [255.0, 0.0, 0.0, 0.0, 0.0, 0.0];

fn row(fx: &SweepFx, b: f64, len: f64, n: usize) -> Vec<([f32; 6], f32)> {
    (0..n).map(|i| sweep_look(fx, b, len, i, n, BASE)).collect()
}

fn variants(f: Family) -> Vec<SweepFx> {
    let mut v = vec![SweepFx::preset(f), SweepFx::new(f)];
    let mut a = SweepFx::preset(f);
    a.reverse = true;
    a.density = 1.0;
    a.colors = vec![Color::rgb(255, 0, 0), Color::rgb(0, 0, 255)];
    v.push(a);
    let mut b = SweepFx::preset(f);
    b.span = 0.6;
    b.accel = 2;
    b.floor = 0.1;
    v.push(b);
    let mut c = SweepFx::preset(f);
    c.every_beats = 4.0;
    c.sweep_beats = 2.0;
    v.push(c);
    v
}

#[test]
fn symmetric_families_are_exact_mirrors() {
    for f in Family::ALL.iter().copied().filter(|f| f.symmetric()) {
        for fx in variants(f) {
            for n in [10usize, 9, 5, 4] {
                for k in 0..400 {
                    let b = k as f64 * 0.0731;
                    let r = row(&fx, b, 32.0, n);
                    for i in 0..n {
                        let (a, z) = (r[i], r[n - 1 - i]);
                        assert!((a.1 - z.1).abs() < 1e-6 && a.0 == z.0, "{} n={n} b={b:.3} fixture {i}: {:?} vs {:?}", f.id(), a, z);
                    }
                }
            }
        }
    }
}

#[test]
fn left_right_and_odd_even_mirror_the_other_way() {
    // Sides: the right half's light is the left half's, half a cycle later (left ↔ right)
    let mut fx = SweepFx::preset(Family::Sides);
    fx.tail = 0.0;
    for k in 0..16 {
        let r = row(&fx, k as f64 + 0.5, 32.0, 10);
        let left_on = r[..5].iter().all(|x| x.1 > 0.99);
        let right_on = r[5..].iter().all(|x| x.1 > 0.99);
        assert!(left_on != right_on, "beat {k}: {r:?}");
        assert_eq!(left_on, k % 2 == 0);
    }
    let mut oe = SweepFx::preset(Family::OddEven);
    oe.tail = 0.0;
    for k in 0..8 {
        let r = row(&oe, k as f64 + 0.25, 32.0, 10);
        for (i, x) in r.iter().enumerate() {
            assert_eq!(x.1 > 0.99, i % 2 == k % 2, "beat {k} fixture {i}");
        }
    }
}

#[test]
fn stepped_sweeps_are_locked_to_the_beat() {
    for f in [Family::PairsIn, Family::PairsOut, Family::PingPong, Family::Chase, Family::Bounce, Family::Twin, Family::Sides, Family::OddEven] {
        for step in [0.5f32, 1.0, 0.25] {
            let mut fx = SweepFx::new(f);
            fx.step_beats = step;
            fx.tail = 0.0;
            for k in 0..24 {
                let t0 = k as f64 * step as f64;
                let a = row(&fx, t0 + 0.001, 64.0, 10);
                let z = row(&fx, t0 + step as f64 - 0.001, 64.0, 10);
                assert_eq!(a, z, "{} step {step}: the look changed inside step {k}", f.id());
                assert!(a.iter().any(|x| x.1 > 0.99), "{} step {k}: nothing lit", f.id());
            }
        }
    }
    // the first step of an outside → in sweep is the outer pair, from the cue's first beat
    let mut fx = SweepFx::new(Family::PairsIn);
    fx.tail = 0.0;
    let r = row(&fx, 0.01, 16.0, 10);
    assert!(r[0].1 > 0.99 && r[9].1 > 0.99 && r[1..9].iter().all(|x| x.1 < 0.01), "{r:?}");
    // inside → out starts with the centre pair
    fx.family = Family::PairsOut;
    let r = row(&fx, 0.01, 16.0, 10);
    assert!(r[4].1 > 0.99 && r[5].1 > 0.99 && r[0].1 < 0.01);
}

#[test]
fn one_shots_restart_on_every_period_and_sweeps_fit_their_bars() {
    // a burst every bar: the centre pair flashes on each downbeat, the edges a beat later, dark after
    let mut fx = SweepFx::preset(Family::Burst);
    fx.tail = 0.5;
    for bar in 0..8 {
        let b0 = bar as f64 * 4.0;
        let r = row(&fx, b0 + 0.05, 32.0, 10);
        assert!(r[4].1 > 0.9 && r[0].1 < 0.05, "bar {bar}: {r:?}");
        let r = row(&fx, b0 + 0.9, 32.0, 10);
        assert!(r[0].1 > 0.5, "bar {bar}: ring reached the edge {r:?}");
        let r = row(&fx, b0 + 3.0, 32.0, 10);
        assert!(r.iter().all(|x| x.1 < 0.01), "bar {bar}: dark after the ring {r:?}");
    }
    // a stepped sweep over exactly one bar (sweep_beats 4, 5 pairs): last pair on the 4th beat's end
    let mut s = SweepFx::new(Family::PairsIn);
    s.sweep_beats = 4.0;
    s.tail = 0.0;
    s.every_beats = 4.0;
    for bar in 0..4 {
        let b0 = bar as f64 * 4.0;
        assert!(row(&s, b0 + 0.01, 32.0, 10)[0].1 > 0.99);
        assert!(row(&s, b0 + 3.99, 32.0, 10)[4].1 > 0.99);
    }
}

#[test]
fn builds_accelerate_on_whole_steps() {
    let mut fx = SweepFx::new(Family::PairsIn);
    fx.accel = 2;
    fx.tail = 0.0;
    // 32-beat build: steps of 1 beat to beat 16, ½ to 24, ¼ to the end; every boundary on the grid
    assert_eq!(spatial::steps_at(16.0, 32.0, 1.0, 2), 16.0);
    assert_eq!(spatial::steps_at(24.0, 32.0, 1.0, 2), 32.0);
    let changes = |a: f64, b: f64| {
        let mut n = 0;
        let mut prev = row(&fx, a, 32.0, 10);
        let mut t = a;
        while t < b {
            t += 1.0 / 64.0;
            let r = row(&fx, t, 32.0, 10);
            if r != prev {
                n += 1;
            }
            prev = r;
        }
        n
    };
    let (slow, fast) = (changes(0.0, 8.0), changes(24.0, 32.0));
    assert!(fast >= 3 * slow, "steps in the first 8 beats {slow}, in the last 8 {fast}");
}

fn frame_of(fx: &PixelFx, b: f32, len: f32, ncol: usize, nrow: usize) -> Vec<Vec<[f32; 3]>> {
    let base = Look { color: [255.0, 40.0, 0.0, 0.0, 0.0, 0.0], intensity: 1.0 };
    let f = prepare(fx, &Ctx { b, len, beat: b as f64 }, &base, ncol, nrow);
    (0..ncol)
        .map(|c| {
            (0..nrow)
                .map(|r| {
                    let px = Px { x: c as f32 / (ncol - 1).max(1) as f32, y: (r as f32 + 0.5) / nrow as f32, col: c as u16, ncol: ncol as u16, row: r as u16, nrow: nrow as u16 };
                    sample(fx, &f, &px)
                })
                .collect()
        })
        .collect()
}

#[test]
fn mirrored_pixel_families_are_symmetric_across_the_bars() {
    let cases: Vec<PixelFx> = vec![
        PixelFx::preset(Pattern::BarPairs),
        {
            let mut f = PixelFx::preset(Pattern::BarPairs);
            f.direction = PxDir::Out;
            f
        },
        {
            let mut f = PixelFx::preset(Pattern::CentreOut);
            f.mirror = true;
            f
        },
        {
            let mut f = PixelFx::preset(Pattern::Cascade);
            f.mirror = true;
            f
        },
        {
            let mut f = PixelFx::preset(Pattern::Rise);
            f.mirror = true;
            f
        },
        PixelFx::preset(Pattern::Vu),
    ];
    for fx in &cases {
        for k in 0..64 {
            let b = k as f32 * 0.23;
            let fr = frame_of(fx, b, 32.0, 5, 16);
            for c in 0..5 {
                assert_eq!(fr[c], fr[4 - c], "{:?} b={b}: bar {c}", fx.pattern);
            }
        }
    }
}

#[test]
fn cascade_falls_one_segment_at_a_time_on_the_beat_and_waves_across() {
    let mut fx = PixelFx::preset(Pattern::Cascade);
    fx.speed_beats = 1.0;
    fx.decay = 0.0;
    fx.colors = vec![Color::rgb(255, 0, 0)];
    let head = |fr: &Vec<Vec<[f32; 3]>>, c: usize| fr[c].iter().rposition(|x| x[0] > 0.99);
    // bar 0: the head starts in the top segment on the beat and reaches the bottom by its end
    for beat in 0..4 {
        let fr = frame_of(&fx, beat as f32 + 0.01, 16.0, 5, 16);
        assert_eq!(head(&fr, 0), Some(15), "beat {beat}");
        let fr = frame_of(&fx, beat as f32 + 0.99, 16.0, 5, 16);
        assert_eq!(head(&fr, 0), Some(0), "beat {beat}");
    }
    // the wave: bar 2 is behind bar 0 by 2/5 of a fall
    let fr = frame_of(&fx, 0.5, 16.0, 5, 16);
    let (h0, h2) = (head(&fr, 0).unwrap(), head(&fr, 2).unwrap());
    assert!(h2 > h0, "bar 2 ({h2}) should be higher than bar 0 ({h0})");
    // keep blacks black: everything that isn't head or tail is exactly dark
    let dark = fr.iter().flatten().filter(|x| x[0] == 0.0 && x[1] == 0.0 && x[2] == 0.0).count();
    assert!(dark >= 5 * 16 - 5 * 2, "{dark} dark cells");
}

#[test]
fn glitter_follows_the_hats() {
    let mut fx = PixelFx::preset(Pattern::Glitter);
    fx.events = Some(perform_lighting::pixels::PxEvents { hats: vec![1.0, 3.0], ..Default::default() });
    let lit = |b: f32| frame_of(&fx, b, 8.0, 5, 16).iter().flatten().filter(|x| x[0] > 0.05).count();
    assert_eq!(lit(0.9), 0);
    assert!(lit(1.02) > 0);
    assert_eq!(lit(2.5), 0);
    assert!(lit(3.02) > 0);
}

fn ideas_with(st: &str, with: &[&str], pixel_fx: &str) -> Show {
    let mut p = GenParams::preset(st);
    p.ideas = IdeaParams::auto();
    p.ideas.with = with.iter().map(|s| s.to_string()).collect();
    p.spatial.pixel_fx = pixel_fx.into();
    generate_with(story(), &p)
}

fn sweeps(s: &Show) -> usize {
    s.tracks.iter().flat_map(|t| &t.cues).filter(|c| matches!(c.effect, Some(Effect::Sweep(_)))).count()
}

fn pixel_cues(s: &Show) -> Vec<Pattern> {
    s.tracks.iter().flat_map(|t| &t.cues).filter_map(|c| if let Some(Effect::Pixel(p)) = &c.effect { Some(p.pattern) } else { None }).collect()
}

#[test]
fn asked_for_sweeps_and_pixel_languages_fire_and_explain() {
    for st in STYLES {
        let s = ideas_with(st, &["pair_sweeps", "pixel_sweeps"], "auto");
        assert!(sweeps(&s) > 0, "{st}: no wedge sweeps");
        let px = pixel_cues(&s);
        assert!(px.iter().any(|p| matches!(p, Pattern::BarPairs | Pattern::CentreOut | Pattern::Scan)), "{st}: {px:?}");
        // one pixel language: the generic patterns stay out (redundant)
        let r = s.ideas.clone().unwrap();
        assert!(!r.picked.iter().any(|x| x.id == "pixel_patterns"), "{st}");
        for id in ["pair_sweeps", "pixel_sweeps"] {
            let x = r.picked.iter().find(|x| x.id == id).unwrap_or_else(|| panic!("{st}: {id} not picked"));
            assert!(s.blocks.iter().any(|b| b.block == id), "{st}: {id} has no lane");
            assert!(!x.why.contains("{at}") && !x.why_ja.is_empty());
        }
        assert!(s.sections.iter().any(|x| x.why.contains("mirror sweeps")), "{st}");
    }
    for (lang, pats) in [("pixel_waterfall", vec![Pattern::Cascade, Pattern::Rise]), ("pixel_glitter", vec![Pattern::Scan, Pattern::BarPairs, Pattern::Vu, Pattern::Rise])] {
        let s = ideas_with("club", &[lang], "auto");
        let px = pixel_cues(&s);
        assert!(px.iter().any(|p| pats.contains(p)), "{lang}: {px:?}");
        assert!(px.iter().all(|p| pats.contains(p)), "{lang}: one language per track, got {px:?}");
    }
}

#[test]
fn pixel_effects_off_keeps_the_bars_whole() {
    for st in STYLES {
        let s = ideas_with(st, &["pixel_waterfall", "pixel_patterns"], "off");
        assert!(pixel_cues(&s).is_empty(), "{st}: pixel cues with Pixel effects off");
    }
    // on: a pixel language is used even when Auto wouldn't pick one
    let s = ideas_with("restraint", &[], "on");
    let px = pixel_cues(&s);
    assert!(px.iter().any(|p| spatial::pixel::is_spatial(*p)), "{px:?}");
}

#[test]
fn not_every_track_gets_them() {
    // over seeds and styles, Auto picks the spatial ideas sometimes, not always
    let (mut with, mut total) = (0, 0);
    for st in STYLES {
        for seed in 1..6 {
            let mut p = GenParams::preset(st);
            p.seed = seed;
            p.ideas = IdeaParams::auto();
            let s = generate_with(story(), &p);
            let r = s.ideas.unwrap();
            total += 1;
            if r.picked.iter().any(|x| x.id == "pair_sweeps" || x.id.starts_with("pixel_") && x.id != "pixel_patterns") {
                with += 1;
            }
        }
    }
    assert!(with < total, "spatial ideas on every one of {total} generations");
}

#[test]
fn motif_api_builds_varied_families() {
    let v = Variation { speed: 2.0, spread: 0.6, invert: true, accel: 1, ..Default::default() };
    let f = spatial::sweep(Family::PairsIn, 1.0, &v, vec![]);
    assert_eq!(f.step_beats, 0.5);
    assert!(f.reverse && f.span == 0.6 && f.accel == 1);
    let px = spatial::pixel_fx(Pattern::Cascade, &v, vec![Color::rgb(255, 0, 0)]);
    assert_eq!(px.direction, PxDir::Up);
    assert!(px.speed_beats < PixelFx::preset(Pattern::Cascade).speed_beats);
    let fam = spatial::families();
    assert_eq!(fam.iter().filter(|x| x.kind == "wedges").count(), 10);
    assert_eq!(fam.iter().filter(|x| x.kind == "pixels").count(), 8);
    assert!(fam.iter().all(|x| !x.name_ja.is_empty() && !x.about_ja.is_empty()));
    let cue = spatial::sweep_cue(0.0, 16.0, Color::rgb(255, 0, 0), 0.9, f);
    let j = serde_json::to_string(&cue).unwrap();
    assert!(j.contains("\"type\":\"sweep\"") && j.contains("\"family\":\"pairs_in\""), "{j}");
}

#[test]
fn generation_stays_fast() {
    let mut ts = vec![];
    for st in STYLES {
        for _ in 0..3 {
            let t = std::time::Instant::now();
            let _ = ideas_with(st, &["pair_sweeps", "pixel_waterfall"], "auto");
            ts.push(t.elapsed().as_secs_f64() * 1000.0);
        }
    }
    ts.sort_by(|a, b| a.total_cmp(b));
    let med = ts[ts.len() / 2];
    eprintln!("generation with spatial ideas: median {med:.2} ms, max {:.2} ms", ts[ts.len() - 1]);
    // debug builds are slower; the release bound (5 ms) is checked by `spatial_eval`
    assert!(med < 50.0, "median {med:.1} ms");
}

/// [spatial] DMX direction: the cascade's head starts on segment 16 (top of a bar with segment 1 at
/// the bottom) and falls; rise fills from segment 1; a bar with `flip` writes the same picture reversed.
#[test]
fn cascade_falls_on_dmx_and_flip_reverses_the_bar() {
    use std::sync::Arc;
    use perform_lighting::pixels::venue::pixel_bars_venue;
    use perform_lighting::pixels::{Pattern, PixelFx};
    use perform_lighting::render::DeckShow;
    use perform_lighting::show::*;
    use perform_lighting::{DeckInput, MixInput, Renderer, Settings};
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/SoundSwitchVenues.bin")).unwrap();
    let main = perform_lighting::soundswitch::venues::import(&b, "MAIN", "test").unwrap();
    let v = pixel_bars_venue(&main).unwrap();
    let bar = v.resolve_group("bars")[0];
    let render = |v: &perform_lighting::Venue, p: Pattern, beat: f64| -> Vec<u32> {
        let mut s = Show::new(ShowMeta { track_id: "dir".into(), bpm: 120.0, generator: "t".into(), ..Default::default() });
        s.timebase = Timebase::Beats;
        let cue = Cue { start: 0.0, end: 32.0, color: Color::rgb(255, 0, 80), intensity: 1.0, effect: Some(Effect::Pixel(Box::new(PixelFx::preset(p)))), ..Default::default() };
        s.tracks = vec![GroupTrack { group: "bars".into(), cues: vec![cue] }];
        let mut r = Renderer::new(v.clone());
        let ps = Arc::new(r.prepare(s));
        r.decks[0] = Some(DeckShow { show: ps, gen: Some(1) });
        let t = beat * 0.5; // seconds at 120 BPM
        let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: t, rate: 1.0, volume: 1.0, bpm: 120.0, beat_offset: 0.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
        r.render(&MixInput { decks: perform_lighting::render::pad2([d, DeckInput::default()]), crossfader: 0.5, published_at: 0.0 }, t, &Settings { autoloop: None, ..Default::default() });
        let f = &r.venue.fixtures[bar];
        let u = &r.universes.iter().find(|(n, _)| *n == f.universe).unwrap().1;
        let a = f.address as usize - 1;
        (0..16).map(|c| u[a + 1 + 3 * c] as u32 + u[a + 2 + 3 * c] as u32 + u[a + 3 + 3 * c] as u32).collect()
    };
    let brightest = |c: &[u32]| (0..16).max_by_key(|&i| c[i]).unwrap();
    // cascade: the head walks from segment 16 (index 15) down within the fall
    let early = render(&v, Pattern::Cascade, 0.1);
    let late = render(&v, Pattern::Cascade, 1.5);
    assert!(brightest(&early) > brightest(&late), "cascade must fall: {early:?} → {late:?}");
    assert!(brightest(&early) >= 13, "cascade starts at the top: {early:?}");
    // rise: lit from segment 1 upwards
    let r = render(&v, Pattern::Rise, 4.5);
    assert!(r[0] > 0 && r[15] <= r[0], "rise fills from the bottom: {r:?}");
    // flip: the same picture, segment order reversed
    let mut vf = v.clone();
    vf.fixtures[bar].flip = true;
    for (p, beat) in [(Pattern::Cascade, 0.1), (Pattern::Cascade, 1.5), (Pattern::Rise, 4.5)] {
        let n = render(&v, p, beat);
        let mut f = render(&vf, p, beat);
        f.reverse();
        assert_eq!(n, f, "{p:?} at beat {beat}: flipped bar must be the reverse");
    }
}

/// [spatial] The frame source the 3D stage consumes (`LightingSystem::cells` = `pe_light_cells`): on
/// "MAIN (pixel bars)" a playing pixel cue gives each bar 16 distinct, moving cell colours; on the
/// 8-ch MAIN there are no cells (the stage shows one colour per bar, and the UI says why).
#[test]
fn live_frame_source_carries_pixel_cells_to_the_stage() {
    use perform_lighting::pixels::venue::pixel_bars_venue;
    use perform_lighting::pixels::{Pattern, PixelFx};
    use perform_lighting::show::*;
    use perform_lighting::{DeckInput, DeckSource, LightingSystem, MixInput, Settings};
    use std::time::{Duration, Instant};
    struct Playing(Instant);
    impl DeckSource for Playing {
        fn read(&mut self) -> MixInput {
            let pos = 4.0 + self.0.elapsed().as_secs_f64();
            let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: pos, rate: 1.0, volume: 1.0, bpm: 120.0, beat_offset: 0.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
            MixInput { decks: perform_lighting::render::pad2([d, DeckInput::default()]), crossfader: 0.5, published_at: 0.0 }
        }
        fn now(&mut self) -> f64 {
            self.0.elapsed().as_secs_f64()
        }
    }
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/SoundSwitchVenues.bin")).unwrap();
    let main = perform_lighting::soundswitch::venues::import(&b, "MAIN", "test").unwrap();
    let show = || {
        let mut s = Show::new(ShowMeta { track_id: "live".into(), bpm: 120.0, generator: "t".into(), ..Default::default() });
        s.timebase = Timebase::Beats;
        let cue = Cue { start: 0.0, end: 64.0, color: Color::rgb(255, 0, 80), intensity: 1.0, effect: Some(Effect::Pixel(Box::new(PixelFx::preset(Pattern::Cascade)))), ..Default::default() };
        s.tracks = vec![GroupTrack { group: "bars".into(), cues: vec![cue] }];
        s
    };
    let run = |v: perform_lighting::Venue| -> Vec<Vec<perform_lighting::Look>> {
        let sys = LightingSystem::start(v, Box::new(Playing(Instant::now())), Settings { autoloop: None, ..Default::default() }).unwrap();
        sys.load_show(0, Some(show()), Some(1));
        sys.wait_frames(3, Duration::from_secs(2));
        let mut frames = vec![];
        for _ in 0..4 {
            let mut buf = vec![perform_lighting::Look::DARK; 512];
            let n = sys.cells(&mut buf);
            buf.truncate(n);
            frames.push(buf);
            std::thread::sleep(Duration::from_millis(120));
        }
        frames
    };
    // (a) 8-ch bars: no per-cell output (whole-bar colour on the stage)
    assert!(run(main.clone()).iter().all(|f| f.is_empty()), "8-ch MAIN has no pixel cells");
    // (b) pixel bars: 16 cells per bar, distinct colours, moving between frames
    let v = pixel_bars_venue(&main).unwrap();
    let bars = v.resolve_group("bars");
    let starts: Vec<usize> = v.fixtures.iter().scan(0, |s, f| { let a = *s; *s += f.cells.max(1) as usize; Some(a) }).collect();
    let total: usize = v.fixtures.iter().map(|f| f.cells.max(1) as usize).sum();
    let frames = run(v.clone());
    for f in &frames {
        assert_eq!(f.len(), total, "one entry per cell, venue order");
    }
    let key = |l: &perform_lighting::Look| ((l.intensity * 50.0) as i32, (l.color[0] / 8.0) as i32, (l.color[2] / 8.0) as i32);
    for &fi in &bars {
        for f in &frames {
            let cells = &f[starts[fi]..starts[fi] + 16];
            let mut ks: Vec<_> = cells.iter().map(key).collect();
            ks.sort();
            ks.dedup();
            assert!(ks.len() >= 2, "bar {fi}: per-cell colours, not one colour per bar: {:?}", cells.iter().map(key).collect::<Vec<_>>());
        }
    }
    let b0 = starts[bars[0]];
    assert!(frames.windows(2).any(|w| w[0][b0..b0 + 16].iter().map(key).ne(w[1][b0..b0 + 16].iter().map(key))), "cells move over time");
}
