//! The director's contract: valid EDLs, deterministic, cuts on the grid, drops found and framed,
//! and the rules of DIRECTION.md (30°, 180°, speed limits, holds, never framing darkness).

use perform_lighting::analysis::{analyse_pcm, synth_track, Analysis, SectionKind};
use perform_lighting::{Show, Venue};
use summit_director::edl::{timing_u, TransitionKind};
use summit_director::engine::{line_side, thirty_ok};
use summit_director::highlight;
use summit_director::{direct_show, Cut, Edl, LightField, Options, Stage, Style, Timeline, STYLES};

/// The user's rig shape: 10 wedges across the front, 5 bars behind them.
fn venue() -> Venue {
    let mut fixtures = Vec::new();
    for i in 0..10 {
        fixtures.push(serde_json::json!({"id": 100 + i, "name": format!("Wedge {i}"), "kind": "wedge", "universe": 0, "address": 1 + i * 10,
            "channels": [{"offset":0,"kind":"intensity"},{"offset":1,"kind":"red"},{"offset":2,"kind":"green"},{"offset":3,"kind":"blue"}],
            "position": [-4.5 + i as f32, 0.0, 2.0], "beam_angle": 30.0}));
    }
    for i in 0..5 {
        fixtures.push(serde_json::json!({"id": 200 + i, "name": format!("Bar {i}"), "kind": "bar", "universe": 0, "address": 200 + i * 10,
            "channels": [{"offset":0,"kind":"intensity"},{"offset":1,"kind":"red"},{"offset":2,"kind":"green"},{"offset":3,"kind":"blue"}],
            "position": [-4.5 + 2.25 * i as f32, 0.0, 0.5]}));
    }
    let v = serde_json::json!({"version": 1, "name": "TEST", "fixtures": fixtures,
        "groups": [{"name": "wedges", "fixtures": (100..110).collect::<Vec<u32>>()}, {"name": "bars", "fixtures": (200..205).collect::<Vec<u32>>()}]});
    Venue::from_json(&v.to_string()).unwrap()
}

/// The shared synthetic track (a build from bar 32, the drop at bar 48), analysed and scripted by
/// the real pipeline.
fn fixture() -> (Analysis, Show, Venue) {
    use std::sync::OnceLock;
    static F: OnceLock<(Analysis, Show)> = OnceLock::new();
    let (a, s) = F.get_or_init(|| {
        let sr = 44100;
        let (pcm, bpm, offset) = synth_track(sr);
        let mut a = analyse_pcm(&pcm, sr, bpm, offset);
        a.track_id = "synth".into();
        let mut show = perform_lighting::generate::generate(&a, "club");
        show.meta.title = Some("Synthetic".into());
        (a, show)
    });
    (a.clone(), s.clone(), venue())
}

fn opts(style: &str, cut: Cut, seed: u64) -> Options {
    Options { style: style.into(), seed, cut, ..Options::default() }
}

fn cuts() -> [Cut; 3] {
    [Cut::Full, Cut::Highlight { seconds: 30.0 }, Cut::Highlight { seconds: 60.0 }]
}

/// Checks every EDL must pass, whatever the track.
fn check(edl: &Edl, tl: &Timeline, style: &Style, stage: &Stage) {
    let tag = format!("{} {} {}", edl.track.title, edl.generator.style, edl.generator.cut);
    let problems = edl.validate();
    assert!(problems.is_empty(), "{tag}: {problems:?}");
    assert!(edl.notes.iter().all(|n| !n.contains("relaxed") && !n.contains("crossed")), "{tag}: {:?}", edl.notes);
    let splices: Vec<f64> = edl.program.audio.iter().skip(1).map(|a| a.out_start_ms).collect();
    let mut side: Option<bool> = None;
    let mut prev_neutral = true;
    for (i, s) in edl.shots.iter().enumerate() {
        let t = s.src_start_ms / 1000.0;
        // cuts: on a beat always; on a bar line outside builds
        if i > 0 {
            let beat = tl.beat_at(t);
            assert!((beat - beat.round()).abs() < 0.01, "{tag}: shot {} starts off the beat ({beat})", s.id);
            if s.section != "build" {
                // bar lines; slow tracks (a half bar of a second or more) may also cut on the half bar
                let half = (tl.off_bar_beats(t) - tl.bpb as f64 / 2.0).abs() < 0.01 && tl.bar_len() / 2.0 >= 1.0;
                assert!(tl.off_bar_beats(t) < 0.01 || half, "{tag}: shot {} ({}) starts off the bar line", s.id, s.section);
            }
        }
        // holds scale with energy
        assert!(s.duration_ms() / 1000.0 <= style.max_hold(s.energy) * 1.05 + tl.bar_len(), "{tag}: shot {} holds {} s at energy {}", s.id, s.duration_ms() / 1000.0, s.energy);
        // the timing curve never runs backwards
        let mut last = -1.0;
        for k in 0..=50 {
            let u = timing_u(&s.timing, s.out_start_ms + s.duration_ms() * k as f64 / 50.0);
            assert!(u >= last - 1e-9 && (0.0..=1.0).contains(&u), "{tag}: shot {} timing", s.id);
            last = u;
        }
        // never pointing at nothing (forced shots are framed on the whole rig or on a chosen lens)
        let forced = matches!(s.name.as_str(), "hero_wide" | "pull_back" | "hyperlapse") || s.transition_in.kind == TransitionKind::MatchCut || s.transition_out.kind == TransitionKind::MatchCut;
        if !forced {
            assert!(s.score.lit_seen >= 0.6, "{tag}: shot {} ({}) sees the light only {} of the time", s.id, s.name, s.score.lit_seen);
        }
        // 30° and 180° rules
        if i > 0 {
            let p = &edl.shots[i - 1];
            let boundary = p.section != s.section || splices.iter().any(|x| (x - s.out_start_ms).abs() < 1.0);
            let designed = matches!(s.transition_in.kind, TransitionKind::MatchCut) || forced || matches!(p.name.as_str(), "hyperlapse");
            if !designed {
                assert!(thirty_ok(&p.camera_at(p.out_end_ms), &s.camera_at(s.out_start_ms)), "{tag}: jump cut {} ({}) → {} ({})", p.id, p.name, s.id, s.name);
            }
            if let (Some(a), Some(b)) = (side, line_side(s, stage.line_z)) {
                assert!(a == b || boundary || prev_neutral || forced, "{tag}: shot {} crosses the line", s.id);
            }
        }
        prev_neutral = line_side(s, stage.line_z).is_none();
        if let Some(x) = line_side(s, stage.line_z) {
            side = Some(x);
        }
    }
}

fn timeline(a: &Analysis, show: &Show) -> Timeline {
    Timeline::from_analysis(a, show.meta.title.as_deref().unwrap_or("t"))
}

#[test]
fn every_style_and_cut_is_valid() {
    let (a, show, venue) = fixture();
    let stage = Stage::from_venue(&venue);
    let tl = timeline(&a, &show);
    for (id, _) in STYLES {
        for cut in cuts() {
            let edl = direct_show(&show, &venue, Some(&a), &opts(id, cut, 3));
            check(&edl, &tl, &Style::preset(id), &stage);
            assert_eq!(edl.generator.style, *id);
            // round trip
            assert_eq!(Edl::from_json(&edl.to_json()).unwrap(), edl);
        }
    }
}

#[test]
fn deterministic_and_seeded() {
    let (a, show, venue) = fixture();
    let one = direct_show(&show, &venue, Some(&a), &opts("festival", Cut::Full, 7)).to_json();
    let two = direct_show(&show, &venue, Some(&a), &opts("festival", Cut::Full, 7)).to_json();
    assert_eq!(one, two, "same inputs, same bytes");
    let other = direct_show(&show, &venue, Some(&a), &opts("festival", Cut::Full, 8));
    let first = Edl::from_json(&one).unwrap();
    assert_ne!(first.shots.iter().map(|s| &s.name).collect::<Vec<_>>(), other.shots.iter().map(|s| &s.name).collect::<Vec<_>>(), "another seed, another edit");
    // the cut points are the music's, not the seed's
    assert_eq!(first.shots.iter().map(|s| s.out_start_ms).collect::<Vec<_>>(), other.shots.iter().map(|s| s.out_start_ms).collect::<Vec<_>>());
    let styles: Vec<usize> = STYLES.iter().map(|(id, _)| direct_show(&show, &venue, Some(&a), &opts(id, Cut::Full, 7)).shots.len()).collect();
    // festival, club, architectural, hype: hype cuts fastest, architectural slowest
    assert!(styles[3] > styles[0] && styles[0] > styles[2] && styles[1] > styles[2], "{styles:?}");
}

#[test]
fn the_drop_is_a_hard_cut_to_the_widest_shot() {
    let (a, show, venue) = fixture();
    let tl = timeline(&a, &show);
    let drops: Vec<f64> = tl.sections.iter().filter(|s| s.kind == SectionKind::Drop).map(|s| s.start).collect();
    assert!(!drops.is_empty(), "{:?}", tl.sections);
    let edl = direct_show(&show, &venue, Some(&a), &opts("festival", Cut::Full, 1));
    for d in &drops {
        let i = edl.shots.iter().position(|s| (s.src_start_ms / 1000.0 - d).abs() < 0.001).unwrap_or_else(|| panic!("no cut on the drop at {d}"));
        let (hero, before) = (&edl.shots[i], &edl.shots[i - 1]);
        assert_eq!(hero.name, "hero_wide");
        assert_eq!(hero.transition_in.kind, TransitionKind::FlashWhite);
        assert!(tl.off_bar_beats(*d) < 0.01);
        let widest = edl.shots.iter().map(|s| s.keys[0].focal_mm).fold(f64::INFINITY, f64::min);
        assert!(hero.keys[0].focal_mm <= widest + 4.0 + 1e-9, "the drop opens on (nearly) the widest lens of the film");
        assert!(before.keys[0].focal_mm >= 2.0 * hero.keys[0].focal_mm, "tight before the drop: {} mm → {} mm", before.keys[0].focal_mm, hero.keys[0].focal_mm);
        // the cutting accelerates into it
        let build: Vec<f64> = edl.shots[..i].iter().rev().take_while(|s| s.section == "build").map(|s| s.duration_ms()).collect();
        assert!(build.len() >= 3, "{build:?}");
        assert!(build.windows(2).all(|w| w[0] <= w[1] + 1.0), "shots get shorter towards the drop: {build:?}");
        assert!(build[0] < *build.last().unwrap());
        // the hang ends in sync
        assert_eq!(before.show_time.last().map(|k| k.show_ms), Some(before.src_end_ms));
    }
}

#[test]
fn the_highlight_is_built_on_the_drop() {
    let (a, show, venue) = fixture();
    let tl = timeline(&a, &show);
    let field = LightField::new(&show, &venue, tl.duration);
    let best = highlight::rank_peaks(&tl, &field)[0].0;
    assert_eq!(tl.section_at(best + 0.01).unwrap().kind, SectionKind::Drop);
    for seconds in [30.0, 60.0] {
        let segs = highlight::pick(&tl, &field, seconds);
        let total: f64 = segs.iter().map(|s| s.src1 - s.src0).sum();
        assert!((total - seconds).abs() <= tl.bar_len() + 1e-6, "{seconds} s highlight is {total} s");
        let seg = segs.iter().find(|s| s.src0 < best && best < s.src1).expect("the best drop is in the highlight");
        assert!(best - seg.src0 >= tl.bar_len() - 1e-6, "with its build-up before it");
        assert!(seg.src1 - best >= 2.0 * tl.bar_len(), "and the drop itself after");
        for s in &segs {
            assert!(tl.off_bar_beats(s.src0) < 0.01 && tl.off_bar_beats(s.src1) < 0.01, "splices on bar lines");
        }
        let edl = direct_show(&show, &venue, Some(&a), &opts("hype", Cut::Highlight { seconds }, 1));
        assert!((edl.program.duration_ms / 1000.0 - total).abs() < 0.01);
        assert!(edl.shots.iter().any(|s| (s.src_start_ms / 1000.0 - best).abs() < 0.001 && matches!(s.name.as_str(), "hero_wide" | "dutch_drop")), "a cut lands on the drop");
        assert!(edl.overlays.iter().any(|o| o.kind == "title") && edl.overlays.iter().any(|o| o.kind == "end_card"));
    }
    let bare = direct_show(&show, &venue, Some(&a), &Options { overlays: false, ..opts("festival", Cut::Full, 1) });
    assert!(bare.overlays.is_empty());
}

#[test]
fn without_an_analysis_the_light_gives_the_structure() {
    let (a, mut show, venue) = fixture();
    let with = Timeline::from_show(&show, &LightField::new(&show, &venue, a.duration));
    assert_eq!(with.source, "show-sections");
    // like a SoundSwitch import: cues only
    show.sections.clear();
    let field = LightField::new(&show, &venue, a.duration);
    let tl = Timeline::from_show(&show, &field);
    assert_eq!(tl.source, "light");
    assert!(tl.sections.len() >= 3, "{:?}", tl.sections);
    assert!((tl.sections[0].start, tl.sections.last().unwrap().end) == (0.0, tl.duration));
    let stage = Stage::from_venue(&venue);
    for cut in cuts() {
        let edl = direct_show(&show, &venue, None, &opts("festival", cut, 1));
        check(&edl, &tl, &Style::preset("festival"), &stage);
        assert_eq!(edl.track.structure_from, "light");
    }
}

#[test]
fn overlays_name_the_rig() {
    let (a, show, venue) = fixture();
    let edl = direct_show(&show, &venue, Some(&a), &opts("festival", Cut::Full, 1));
    assert_eq!(edl.venue.summary, "10 wedge uplighters · 5 LED bars");
    assert_eq!(edl.overlays[0].text, "Synthetic");
    assert!(edl.overlays.iter().any(|o| o.kind == "lower_third" && o.text == "10 wedge uplighters · 5 LED bars"));
    assert!(edl.overlays.iter().any(|o| o.text == "Auto-generated by Summit"));
    for w in edl.overlays.windows(2) {
        assert!(w[1].start_ms >= w[0].end_ms, "overlays never overlap");
    }
}

/// The user's real shows (read-only), when this machine has them: generated shows with their
/// analysis, and SoundSwitch imports without one.
#[test]
fn real_tracks() {
    let dir = perform_lighting::data_dir();
    let Ok(venue) = std::fs::read_to_string(dir.join("venues/MAIN.json")).map_err(|e| e.to_string()).and_then(|s| Venue::from_json(&s)) else {
        eprintln!("no ~/summit/data/lighting here: skipped");
        return;
    };
    let stage = Stage::from_venue(&venue);
    let mut done = 0;
    for id in ["8b6ac8ed59da42b4", "430f573fe04444b5", "fe4cfd7f7ea04120"] {
        let (Ok(s), Ok(a)) = (std::fs::read_to_string(dir.join(format!("shows/{id}.json"))), std::fs::read_to_string(dir.join(format!("analysis/{id}.json")))) else { continue };
        let (show, a): (Show, Analysis) = (Show::from_json(&s).unwrap(), serde_json::from_str(&a).unwrap());
        let tl = Timeline::from_analysis(&a, "t");
        for (style, _) in STYLES {
            for cut in cuts() {
                let edl = direct_show(&show, &venue, Some(&a), &opts(style, cut, 1));
                check(&edl, &tl, &Style::preset(style), &stage);
                if cut == Cut::Full {
                    for d in tl.sections.iter().filter(|s| s.kind == SectionKind::Drop && s.start > 0.0) {
                        assert!(edl.shots.iter().any(|s| (s.src_start_ms / 1000.0 - d.start).abs() < 0.001 && (s.name == "hero_wide" || s.name == "dutch_drop")), "{id}: drop at {} not cut on", d.start);
                    }
                }
            }
        }
        done += 1;
    }
    // SoundSwitch imports: no sections, no analysis
    let mut imports = 0;
    if let Ok(rd) = std::fs::read_dir(dir.join("shows")) {
        let mut paths: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        paths.sort();
        for p in paths {
            let Ok(show) = std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|s| Show::from_json(&s)) else { continue };
            if show.meta.generator != "soundswitch-import" || show.meta.duration_ms < 60_000.0 {
                continue;
            }
            let field = LightField::new(&show, &venue, show.meta.duration_ms / 1000.0);
            let tl = Timeline::from_show(&show, &field);
            for cut in cuts() {
                let edl = direct_show(&show, &venue, None, &opts("festival", cut, 1));
                check(&edl, &tl, &Style::preset("festival"), &stage);
            }
            imports += 1;
            if imports >= 3 {
                break;
            }
        }
    }
    eprintln!("real tracks: {done} generated shows, {imports} SoundSwitch imports");
}
