//! The director's contract: valid EDLs, deterministic, real time (the show is never warped), no
//! people, long takes cut on bar lines, every frame from in front of the rig and level, the push-in
//! through each build and the hard cut back out, low and wide, on each drop, and the rules of
//! DIRECTION.md (no jump cuts, speed limits, holds, never framing darkness).

use perform_lighting::analysis::{analyse_pcm_v3 as analyse_pcm, synth_track, Analysis, SectionKind}; // pinned to v3 sections: these tests check the camera, not segmentation
use perform_lighting::{Show, Venue};
use summit_director::edl::{timing_u, TransitionKind};
use summit_director::engine::{cut_reads, image_size, in_front};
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
    for (i, s) in edl.shots.iter().enumerate() {
        let t = s.src_start_ms / 1000.0;
        // real time: the show is sampled at the audio's time, everywhere in the shot
        for k in 0..=4 {
            let t = s.out_start_ms + s.duration_ms() * k as f64 / 4.0;
            assert!((s.show_ms_at(t) - (s.src_start_ms + (t - s.out_start_ms))).abs() < 1e-9);
        }
        // every cut is on a bar line
        if i > 0 {
            assert!(tl.off_bar_beats(t) < 0.01, "{tag}: shot {} ({}) starts off the bar line", s.id, s.section);
        }
        // holds scale with energy; the push-in is one move as long as its build, up to the style's limit
        let hold = if s.name == "push_in" { style.push_max.max(style.max_hold(s.energy)) } else { style.max_hold(s.energy) };
        assert!(s.duration_ms() / 1000.0 <= hold * 1.05 + tl.bar_len(), "{tag}: shot {} holds {} s at energy {}", s.id, s.duration_ms() / 1000.0, s.energy);
        // the timing curve never runs backwards
        let mut last = -1.0;
        for k in 0..=50 {
            let u = timing_u(&s.timing, s.out_start_ms + s.duration_ms() * k as f64 / 50.0);
            assert!(u >= last - 1e-9 && (0.0..=1.0).contains(&u), "{tag}: shot {} timing", s.id);
            last = u;
        }
        // never pointing at nothing
        assert!(s.score.lit_seen >= 0.6, "{tag}: shot {} ({}) sees the light only {} of the time", s.id, s.name, s.score.lit_seen);
        // in front of the rig, level, on a sensible lens, the whole way through
        framed(s, stage, &tag);
        // no jump cuts: every cut changes the frame
        if i > 0 {
            let p = &edl.shots[i - 1];
            // (a dissolve between two like frames is soft, not a jump: the director only avoids it)
            assert!(s.transition_in.kind == TransitionKind::Dissolve || cut_reads(&p.camera_at(p.out_end_ms), &s.camera_at(s.out_start_ms)), "{tag}: jump cut {} ({}) → {} ({})", p.id, p.name, s.id, s.name);
            assert!(p.name != s.name, "{tag}: {} twice in a row at shot {}", s.name, s.id);
        }
    }
}

/// The framing every shot must keep (DIRECTION.md section 3): audience side, within 20° of the
/// centre line, looking within 12° of straight upstage, horizon level, between the floor and 3 m,
/// 18–35 mm, never a close-up; a wide shot holds every fixture, a medium one the middle of the rig
/// with the camera on the centre line.
fn framed(s: &summit_director::Shot, stage: &Stage, tag: &str) {
    let c = stage.center;
    assert!(in_front(s, stage.line_z), "{tag}: shot {} ({}) is behind the rig", s.id, s.name);
    for k in 0..=8 {
        let cam = s.camera_at(s.out_start_ms + s.duration_ms() * k as f64 / 8.0);
        let at = format!("{tag}: shot {} ({}) at {k}/8", s.id, s.name);
        let d = [cam.look_at[0] - cam.pos[0], cam.look_at[1] - cam.pos[1], cam.look_at[2] - cam.pos[2]];
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let (yaw, pitch) = (d[0].abs().atan2(-d[2]).to_degrees(), (d[1] / len).asin().to_degrees());
        let az = (cam.pos[0] - c[0]).abs().atan2(cam.pos[2] - c[2]).to_degrees();
        assert_eq!(cam.roll_deg, 0.0, "{at}: tilted horizon");
        assert!(yaw <= 12.0 && az <= 20.0, "{at}: off axis (yaw {yaw:.1}°, {az:.1}° off the centre line)");
        assert!((-12.0..=25.0).contains(&pitch), "{at}: pitch {pitch:.1}°");
        assert!((0.15..=3.0).contains(&cam.pos[1]), "{at}: height {}", cam.pos[1]);
        assert!((18.0..=35.0).contains(&cam.focal_mm), "{at}: {} mm", cam.focal_mm);
        // how much of the rig's width the frame holds where the rig stands
        let seen = 2.0 * (cam.pos[2] - c[2]) * 18.0 / cam.focal_mm / (2.0 * stage.half_width);
        assert!(seen >= 0.6, "{at}: a close-up ({:.0} % of the rig)", seen * 100.0);
        let inside = |f: &summit_director::stage::Fx| cam.project([f.pos[0], f.pos[1] + 0.2, f.pos[2]], 16.0 / 9.0).is_some_and(|(x, y, _)| x.abs() < 1.0 && y.abs() < 1.0);
        let whole = s.size == "wide" && !(s.name == "push_in" && k > 0) && s.name != "pull_back";
        if whole {
            assert!(stage.fixtures.iter().all(inside), "{at}: a wide shot with part of the rig out of frame");
        } else {
            assert!((cam.pos[0] - c[0]).abs() < 1e-6, "{at}: a part of the rig, not on the centre line");
            assert!(stage.fixtures.iter().filter(|f| (f.pos[0] - c[0]).abs() < 0.3 * stage.half_width * 2.0).all(inside), "{at}: the middle of the rig is not in frame");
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
    let one = direct_show(&show, &venue, Some(&a), &opts("showcase", Cut::Full, 7)).to_json();
    let two = direct_show(&show, &venue, Some(&a), &opts("showcase", Cut::Full, 7)).to_json();
    assert_eq!(one, two, "same inputs, same bytes");
    let first = Edl::from_json(&one).unwrap();
    let names = |e: &Edl| e.shots.iter().map(|s| format!("{} {:?}", s.name, s.keys[0].pos)).collect::<Vec<_>>();
    let other = (8..12).map(|seed| direct_show(&show, &venue, Some(&a), &opts("showcase", Cut::Full, seed))).find(|e| names(e) != names(&first)).expect("another seed, another edit");
    // the cut points are the music's, not the seed's
    assert_eq!(first.shots.iter().map(|s| s.out_start_ms).collect::<Vec<_>>(), other.shots.iter().map(|s| s.out_start_ms).collect::<Vec<_>>());
    let minimal = direct_show(&show, &venue, Some(&a), &opts("minimal", Cut::Full, 7));
    assert!(minimal.shots.len() < first.shots.len(), "minimal: fewer, longer shots ({} vs {})", minimal.shots.len(), first.shots.len());
}

#[test]
fn the_film_is_the_show_in_real_time_with_nobody_in_it() {
    let (a, show, venue) = fixture();
    let tl = timeline(&a, &show);
    assert_eq!(STYLES.iter().map(|s| s.0).collect::<Vec<_>>(), ["showcase", "minimal"]);
    assert_eq!(Options::default().style, "showcase");
    assert!(!Options::default().overlays && Options::default().cut == Cut::Full, "full track, no titles, unless asked");
    for (id, _) in STYLES {
        let edl = direct_show(&show, &venue, Some(&a), &Options { style: id.to_string(), ..Options::default() });
        assert!(edl.overlays.is_empty());
        let json = edl.to_json();
        for gone in ["crowd", "foreground", "shake", "handheld", "show_time", "whip", "flash", "silhouette", "hyperlapse", "dutch", "macro", "top_down", "rack_focus", "side_profile", "orbit", "beam_follow", "drone"] {
            assert!(!json.contains(gone), "{id}: {gone:?} is still in the EDL");
        }
        // program time is track time
        assert!(edl.shots.iter().all(|s| s.out_start_ms == s.src_start_ms && s.out_end_ms == s.src_end_ms));
        // long takes: the typical shot is four bars or more, and none is shorter than two
        let mut bars: Vec<f64> = edl.shots.iter().map(|s| s.duration_ms() / 1000.0 / tl.bar_len()).collect();
        bars.sort_by(|a, b| a.total_cmp(b));
        assert!(bars[bars.len() / 2] >= 3.99 && bars[0] >= 1.99 && *bars.last().unwrap() <= 32.01, "{id}: {bars:?}");
        // varied frames: no shot type takes more than about a third of the film
        for s in &edl.shots {
            let n = edl.shots.iter().filter(|x| x.name == s.name).count();
            assert!(n as f64 <= (edl.shots.len() as f64 / 3.0).max(2.0) + 1.0, "{id}: {} is {n} of {} shots", s.name, edl.shots.len());
        }
        // the horizon is level in every frame, and nothing is a close-up
        assert!(edl.shots.iter().all(|s| s.keys.iter().all(|k| k.roll_deg == 0.0) && matches!(s.size.as_str(), "wide" | "medium")));
    }
}

/// The move the films are built around: a slow push-in down the centre line through the build,
/// released on the drop's downbeat by a hard cut back out to a wider frame near the floor, looking
/// up into the whole rig, locked off and then drifting. The biggest drop gets the lowest, widest
/// frame of the film.
#[test]
fn the_build_pushes_in_and_the_drop_cuts_back_out_low_and_wide() {
    let (a, show, venue) = fixture();
    let tl = timeline(&a, &show);
    let stage = Stage::from_venue(&venue);
    let drops: Vec<f64> = tl.sections.iter().filter(|s| s.kind == SectionKind::Drop).map(|s| s.start).collect();
    assert!(!drops.is_empty(), "{:?}", tl.sections);
    let dist = |c: &summit_director::Camera| c.pos[2] - stage.center[2];
    for (id, _) in STYLES {
        let edl = direct_show(&show, &venue, Some(&a), &opts(id, Cut::Full, 1));
        let mut floor = 0;
        for d in &drops {
            let i = edl.shots.iter().position(|s| (s.src_start_ms / 1000.0 - d).abs() < 0.001).unwrap_or_else(|| panic!("no cut on the drop at {d}"));
            let (hit, push) = (&edl.shots[i], &edl.shots[i - 1]);
            assert!(tl.off_bar_beats(*d) < 0.01);
            // the build: one push, dead centre, closing in and tightening all the way, never fast
            assert_eq!((push.name.as_str(), push.section.as_str()), ("push_in", "build"));
            assert!(push.duration_ms() >= 6000.0, "a push long enough to read: {} ms", push.duration_ms());
            let (p0, p1) = (push.camera_at(push.out_start_ms), push.camera_at(push.out_end_ms));
            assert!(image_size(&p1) >= 1.35 * image_size(&p0), "the push tightens: {} → {}", image_size(&p0), image_size(&p1));
            let mut last = image_size(&p0);
            for k in 1..=20 {
                let c = push.camera_at(push.out_start_ms + push.duration_ms() * k as f64 / 20.0);
                assert!(image_size(&c) > last && (c.pos[0] - stage.center[0]).abs() < 1e-6, "the push never stops or strays");
                last = image_size(&c);
            }
            assert!(push.peak_speed().0 <= 0.75, "a slow push: {} m/s", push.peak_speed().0);
            assert!(push.timing.last().is_some_and(|k| !k.rest), "still moving when the drop lands");
            // the drop: a hard cut, wider than where the push ended and from further back, near the floor, looking up
            assert!(matches!(hit.name.as_str(), "low_wide" | "floor_wide"), "{}", hit.name);
            assert_eq!(hit.transition_in.kind, TransitionKind::Cut, "drops are hard cuts");
            let h0 = hit.camera_at(hit.out_start_ms);
            assert!(image_size(&p1) >= 1.5 * image_size(&h0) && dist(&h0) > dist(&p1) && h0.focal_mm < p1.focal_mm, "back out: wider and further than the push ended");
            assert!(h0.pos[1] <= 0.5 && h0.pos[1] < p1.pos[1] - 0.5 && h0.look_at[1] > h0.pos[1] + 1.5, "near the floor, looking up: {:?}", h0);
            assert!(hit.score.coverage >= 0.8, "the whole rig is in the drop's frame: {}", hit.score.coverage);
            // locked off for the first half of the shot, then it drifts in
            let half = hit.camera_at(hit.out_start_ms + hit.duration_ms() * 0.45);
            assert_eq!(half.pos, h0.pos, "held on the drop");
            assert!(dist(&hit.camera_at(hit.out_end_ms)) < dist(&h0) - 0.1, "then a drift in");
            if hit.name == "floor_wide" {
                floor += 1;
                let lowest = edl.shots.iter().flat_map(|s| s.keys.iter()).map(|k| k.pos[1]).fold(f64::INFINITY, f64::min);
                let widest = edl.shots.iter().flat_map(|s| s.keys.iter()).map(|k| k.focal_mm).fold(f64::INFINITY, f64::min);
                assert!(h0.pos[1] <= lowest + 1e-9 && h0.focal_mm <= widest + 1e-9, "the biggest drop: the lowest, widest frame of the film");
            }
        }
        assert_eq!(floor, 1, "{id}: exactly one drop is the biggest");
        // quiet parts dissolve
        assert!(edl.shots.iter().any(|s| s.transition_in.kind == TransitionKind::Dissolve), "{id}");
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
        let edl = direct_show(&show, &venue, Some(&a), &Options { overlays: true, ..opts("showcase", Cut::Highlight { seconds }, 1) });
        assert!((edl.program.duration_ms / 1000.0 - total).abs() < 0.01);
        let i = edl.shots.iter().position(|s| (s.src_start_ms / 1000.0 - best).abs() < 0.001).expect("a cut lands on the drop");
        assert_eq!((edl.shots[i - 1].name.as_str(), edl.shots[i].name.as_str()), ("push_in", "floor_wide"), "the push-in and the cut back out are in the highlight");
        assert!(edl.overlays.iter().any(|o| o.kind == "title") && edl.overlays.iter().any(|o| o.kind == "end_card"));
    }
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
        let edl = direct_show(&show, &venue, None, &opts("showcase", cut, 1));
        check(&edl, &tl, &Style::preset("showcase"), &stage);
        assert_eq!(edl.track.structure_from, "light");
    }
}

#[test]
fn overlays_name_the_rig() {
    let (a, show, venue) = fixture();
    let edl = direct_show(&show, &venue, Some(&a), &Options { overlays: true, ..opts("showcase", Cut::Full, 1) });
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
                    for s in edl.shots.iter().filter(|s| !matches!(s.name.as_str(), "push_in" | "low_wide")) {
                        let n = edl.shots.iter().filter(|x| x.name == s.name).count();
                        assert!(n as f64 <= (edl.shots.len() as f64 / 3.0).max(2.0) + 1.0, "{id} {style}: {} is {n} of {} shots", s.name, edl.shots.len());
                    }
                    for d in tl.sections.iter().filter(|s| s.kind == SectionKind::Drop && s.start > 0.0) {
                        let i = edl.shots.iter().position(|s| (s.src_start_ms / 1000.0 - d.start).abs() < 0.001).unwrap_or_else(|| panic!("{id}: drop at {} not cut on", d.start));
                        assert!(matches!(edl.shots[i].name.as_str(), "low_wide" | "floor_wide") && edl.shots[i].transition_in.kind == TransitionKind::Cut, "{id}: drop at {}", d.start);
                        assert_eq!(edl.shots[i - 1].name, "push_in", "{id}: no push-in into the drop at {}", d.start);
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
                let edl = direct_show(&show, &venue, None, &opts("showcase", cut, 1));
                check(&edl, &tl, &Style::preset("showcase"), &stage);
            }
            imports += 1;
            if imports >= 3 {
                break;
            }
        }
    }
    eprintln!("real tracks: {done} generated shows, {imports} SoundSwitch imports");
}

#[test]
fn dim_passages_are_lifted_and_black_stays_black() {
    use summit_director::engine::{exposure_lift, MAX_EXPOSURE_LIFT};
    assert_eq!(exposure_lift(0.0), 0.0, "a blackout is not lifted");
    assert_eq!(exposure_lift(0.3), 0.0);
    assert_eq!(exposure_lift(0.9), 0.0);
    assert!(exposure_lift(0.15) > 0.3 && exposure_lift(0.02) > exposure_lift(0.15) && exposure_lift(0.02) <= MAX_EXPOSURE_LIFT);
    let (a, show, venue) = fixture();
    let field = LightField::new(&show, &venue, a.duration);
    let edl = direct_show(&show, &venue, Some(&a), &opts("showcase", Cut::Full, 1));
    for s in &edl.shots {
        let level = field.total_window(s.src_start_ms / 1000.0, s.src_end_ms / 1000.0) as f64;
        let lift = s.look.as_ref().map(|l| l.exposure - edl.look.exposure).unwrap_or(0.0);
        assert!((lift - exposure_lift(level)).abs() < 1e-9 && (0.0..=MAX_EXPOSURE_LIFT).contains(&lift), "shot {}: level {level}, lift {lift}", s.id);
    }
}

/// Without drops the choruses are where the film hits: the same push-in and cut back out.
#[test]
fn a_track_without_drops_hits_on_its_choruses() {
    let (mut a, show, venue) = fixture();
    for s in a.sections.iter_mut() {
        s.kind = match s.kind {
            SectionKind::Drop => SectionKind::Chorus,
            SectionKind::Build => SectionKind::Verse,
            k => k,
        };
    }
    let tl = timeline(&a, &show);
    let hits = tl.peaks();
    assert!(!hits.is_empty() && tl.sections.iter().all(|s| s.kind != SectionKind::Drop));
    let edl = direct_show(&show, &venue, Some(&a), &opts("showcase", Cut::Full, 1));
    check(&edl, &tl, &Style::preset("showcase"), &Stage::from_venue(&venue));
    for h in hits {
        let i = edl.shots.iter().position(|s| (s.src_start_ms / 1000.0 - h).abs() < 0.001).expect("a cut on the chorus");
        assert!(matches!(edl.shots[i].name.as_str(), "low_wide" | "floor_wide") && edl.shots[i].transition_in.kind == TransitionKind::Cut);
        assert!(edl.shots[i - 1].name == "push_in" && edl.shots[i - 1].duration_ms() >= 6000.0, "the last phrase before it is the push");
    }
}

/// Every shot in the vocabulary, at every energy: built whole, from the front (the same checks as
/// on a film), and slow.
#[test]
fn the_vocabulary_is_all_front_of_rig() {
    use summit_director::shots::{build, ShotCtx, ShotKind};
    let stage = Stage::from_venue(&venue());
    assert_eq!(ShotKind::ALL.map(|k| k.name()), ["wide_hold", "push_in", "low_wide", "floor_wide", "truck", "pull_back", "crane_down", "crane_up", "centre", "low_centre"]);
    for kind in ShotKind::ALL {
        for (side, energy, dur, motion) in [(1.0, 0.1, 30.0, 1.0), (-1.0, 0.5, 7.5, 1.0), (1.0, 1.0, 3.5, 1.0), (-1.0, 1.0, 15.0, 0.45)] {
            let p = build(kind, &ShotCtx { stage: &stage, dur, energy, motion, side });
            let (t0, t1) = (1000.0, 1000.0 + dur * 1000.0);
            let s = summit_director::Shot {
                id: 1,
                name: kind.name().into(),
                size: kind.size().into(),
                out_start_ms: t0,
                out_end_ms: t1,
                src_start_ms: t0,
                src_end_ms: t1,
                start_beat: 0.0,
                end_beat: 1.0,
                section: "drop".into(),
                energy,
                rig: p.rig,
                path: p.path,
                keys: p.keys,
                ease: p.ease.name().into(),
                timing: vec![summit_director::edl::TimingKey { t_ms: t0, u: 0.0, beat: 0.0, rest: false }, summit_director::edl::TimingKey { t_ms: t1, u: 1.0, beat: 1.0, rest: false }],
                transition_in: summit_director::edl::Transition::cut(),
                transition_out: summit_director::edl::Transition::cut(),
                look: None,
                why: "test".into(),
                score: Default::default(),
            };
            framed(&s, &stage, &format!("{} energy {energy} {dur} s", kind.name()));
            assert!(s.peak_speed().0 <= 1.0, "{}: {} m/s", kind.name(), s.peak_speed().0);
        }
    }
}
