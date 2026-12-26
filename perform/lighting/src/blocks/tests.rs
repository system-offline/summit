//! Blocks 11–20: renderer tests per primitive on synthetic shows, generator tests on synthetic
//! tracks, and the parity test (shows without block features evaluate exactly as before).

use super::eval::eval_tracks;
use super::*;
use crate::analysis::analyse_pcm_v3 as analyse_pcm;
use crate::generate::{generate, generate_with, GenParams, STYLES};
use crate::show::*;

const N: usize = 10;

fn show_with(cues: Vec<(&str, Cue)>) -> CompiledShow {
    let mut s = Show::new(ShowMeta { track_id: "t".into(), bpm: 120.0, generator: "test".into(), ..Default::default() });
    s.timebase = Timebase::Beats;
    for (g, c) in cues {
        match s.tracks.iter_mut().find(|t| t.group == g && t.cues.last().is_none_or(|l| l.end <= c.start)) {
            Some(t) => t.cues.push(c),
            None => s.tracks.push(GroupTrack { group: g.into(), cues: vec![c] }),
        }
    }
    CompiledShow::new(s)
}

/// 10 RGBWA "wedges" (0..10) + 5 RGB "bars" (10..15); every track spans its group.
fn render(cs: &CompiledShow, beat: f64) -> Vec<Look> {
    render_masked(cs, beat, LayerMask::ALL)
}

fn render_masked(cs: &CompiledShow, beat: f64, mask: LayerMask) -> Vec<Look> {
    let groups: Vec<Vec<usize>> = cs
        .tracks
        .iter()
        .map(|(g, _)| match g.as_str() {
            "wedges" => (0..N).collect(),
            "bars" => (N..N + 5).collect(),
            _ => (0..N + 5).collect(),
        })
        .collect();
    let caps: Vec<Caps> = (0..N + 5).map(|i| if i < N { Caps::RGBWA } else { Caps::RGB }).collect();
    let mut out = vec![Look::DARK; N + 5];
    let t = cs.show.to_ms(beat);
    eval_tracks(cs, &groups, &caps, t, beat, &mut out, mask);
    out
}

fn c(start: f64, end: f64, color: Color, effect: Option<Effect>) -> Cue {
    Cue { start, end, color, effect, ..Default::default() }
}

fn lit(l: &[Look]) -> Vec<f32> {
    l.iter().map(|x| (x.intensity * 100.0).round() / 100.0).collect()
}

const RED: Color = Color::rgb(255, 0, 0);
const BLUE: Color = Color::rgb(0, 0, 255);

// ------------------------------------------------------------------ parity

/// The v1 evaluation loop (before blocks), kept as the reference.
fn old_eval(cs: &CompiledShow, groups: &[Vec<usize>], t_ms: f64, beat: f64, out: &mut [Look]) {
    out.fill(Look::DARK);
    let t = cs.local_ms(t_ms);
    for (ti, fixtures) in groups.iter().enumerate() {
        if let Some(c) = cs.active(ti, t) {
            let n = fixtures.len();
            for (j, &fi) in fixtures.iter().enumerate() {
                if fi < out.len() {
                    out[fi] = eval_cue(c, t, beat, j, n);
                }
            }
        }
    }
}

fn assert_parity(show: Show, groups: &[Vec<usize>], n_fix: usize, what: &str) {
    let cs = CompiledShow::new(show);
    let caps = vec![Caps::RGBWA; n_fix];
    let (mut a, mut b) = (vec![Look::DARK; n_fix], vec![Look::DARK; n_fix]);
    let end = cs.show.meta.duration_ms.max(cs.show.loop_beats.map(|l| l * cs.ms_per_beat).unwrap_or(0.0)).max(60_000.0);
    let mut t = -500.0;
    let mut n = 0;
    while t < end {
        let beat = cs.beat_at(t);
        old_eval(&cs, groups, t, beat, &mut a);
        eval_tracks(&cs, groups, &caps, t, beat, &mut b, LayerMask::ALL);
        assert_eq!(a, b, "{what}: differs at {t} ms");
        t += 37.0;
        n += 1;
    }
    assert!(n > 100);
}

#[test]
fn parity_old_shows_render_identically() {
    let sr = 22050;
    let (pcm, bpm, off) = summit_analysis::sections::synth_track(sr);
    let an = analyse_pcm(&pcm, sr, bpm, off);
    let rig: Vec<Vec<usize>> = vec![(0..10).collect(), (10..15).collect(), (0..15).collect()];
    for style in STYLES {
        let s = generate(&an, style);
        // [motion] the moves' lanes (`motion_*`) are not building blocks
        assert!(s.blocks.iter().all(|b| b.block.starts_with("motion_")) && !GenParams::preset(style).blocks.any(), "{style}: no blocks in the classic styles");
        assert!(!s.tracks.iter().flat_map(|t| &t.cues).any(|c| c.layer.is_some() || matches!(c.effect, Some(Effect::Wave(_) | Effect::Reveal(_) | Effect::Aperture(_) | Effect::Hits(_) | Effect::Notes(_) | Effect::Freeze(_) | Effect::Whites(_)))));
        let groups: Vec<Vec<usize>> = s.tracks.iter().map(|t| match t.group.as_str() { "wedges" => rig[0].clone(), "bars" => rig[1].clone(), _ => rig[2].clone() }).collect();
        assert_parity(s, &groups, 15, style);
    }
    for name in ["dynamic", "upbeat", "smooth", "random"] {
        let s = crate::autoloop::autoloop(name);
        let groups: Vec<Vec<usize>> = s.tracks.iter().map(|_| rig[2].clone()).collect();
        assert_parity(s, &groups, 15, name);
    }
    // a v1 JSON show (as saved before blocks) still loads and renders the same
    let v1 = r#"{"version":1,"meta":{"track_id":"x","bpm":128,"generator":"summit-autoscript"},"timebase":"beats",
        "tracks":[{"group":"wedges","cues":[{"start":0,"end":64,"color":{"r":255,"g":40,"b":0},"intensity":0.8,"strobe":{"every_beats":0.5,"duty":0.3},
        "effect":{"type":"chase","colors":[{"r":255,"g":0,"b":0},{"r":0,"g":0,"b":255}],"step_beats":1,"fade":0.2}}]}]}"#;
    let s = Show::from_json(v1).unwrap();
    assert_eq!(s.version, 1);
    assert!(s.blocks.is_empty() && s.tracks[0].cues[0].layer.is_none());
    assert!(!s.to_json().contains("layer") && !s.to_json().contains("blocks"), "v1 content re-serialises without the new fields");
    assert_parity(s, &[rig[0].clone()], 15, "v1 json");
}

/// SoundSwitch import of the user's "Good Time" (skipped when the project isn't on this machine).
#[test]
fn parity_soundswitch_import() {
    let Some(home) = std::env::var("HOME").ok() else { return };
    let proj = std::path::PathBuf::from(home).join("Music/SoundSwitch/grant-sarah-2027 export.ssproj");
    let file = proj.join("{DC471288-4CE4-49F9-8BB2-DA8092BCA68A}.ssfile");
    if !file.exists() {
        eprintln!("SoundSwitch project not found: skipped");
        return;
    }
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/SoundSwitchVenues.bin")).unwrap();
    let v = crate::soundswitch::venues::import(&b, "MAIN", "test").unwrap();
    let show = crate::soundswitch::ssfile::import_file(&file, &v, "0524ab2ce9404baa", 126.0).unwrap();
    let groups: Vec<Vec<usize>> = show.tracks.iter().map(|t| v.resolve_group(&t.group)).collect();
    assert_parity(show, &groups, v.fixtures.len(), "soundswitch import");
}

// ------------------------------------------------------------------ per primitive

#[test]
fn b12_wave_drifts_across_the_rig() {
    let w = WaveParams { period_beats: 64.0, width: 0.3, softness: 0.8, direction: WaveDirection::Forward, floor: 0.05, centre: 0.0 };
    let cs = show_with(vec![("wedges", c(0.0, 64.0, Color::kelvin(2700.0), Some(Effect::Wave(w))))]);
    let peak = |b: f64| {
        let l = render(&cs, b);
        (0..N).max_by(|&i, &j| l[i].intensity.total_cmp(&l[j].intensity)).unwrap()
    };
    let ps: Vec<usize> = [8.0, 20.0, 32.0, 44.0, 56.0].iter().map(|&b| peak(b)).collect();
    assert!(ps.windows(2).all(|w| w[1] >= w[0]) && ps[4] > ps[0] + 4, "the band moves left → right: {ps:?}");
    let l = render(&cs, 32.0);
    assert!(l.iter().take(N).filter(|x| x.intensity > 0.5).count() <= 4, "a band, not a wash: {:?}", lit(&l));
    assert!(l.iter().take(N).all(|x| x.intensity >= 0.05 - 1e-6), "floor");
    // smooth: adjacent beats change little (not stepped on the beat)
    let (a, b) = (render(&cs, 30.0), render(&cs, 30.25));
    assert!((0..N).all(|i| (a[i].intensity - b[i].intensity).abs() < 0.15));
    // static at centre
    let s = show_with(vec![("wedges", c(0.0, 8.0, RED, Some(Effect::Wave(WaveParams { period_beats: 0.0, centre: 0.5, width: 0.2, ..Default::default() }))))]);
    let l = render(&s, 3.0);
    assert!(l[4].intensity > 0.6 && l[5].intensity > 0.6 && l[0].intensity < 0.1 && l[9].intensity < 0.1, "{:?}", lit(&l));
}

#[test]
fn b13_reveal_ends_in_then_holds_and_masks_what_is_underneath() {
    let base = c(0.0, 64.0, BLUE, Some(Effect::Chase { colors: vec![BLUE, RED], step_beats: 1.0, spread: 1.0, direction: Direction::Forward, fade: 0.0 }));
    let mut rev = c(0.0, 32.0, Color::kelvin(3500.0), Some(Effect::Reveal(RevealParams::default())));
    rev.intensity = 0.6;
    let cs = show_with(vec![("wedges", base), ("wedges", rev)]);
    let early = render(&cs, 2.0);
    assert!(early[0].intensity > 0.5 && early[9].intensity > 0.5, "ends first: {:?}", lit(&early));
    assert!(early[4].intensity == 0.0 && early[5].intensity == 0.0, "centre last");
    assert!(early[0].color[2] > 200.0 || early[0].color[0] > 200.0, "the chase underneath shows through (mask, not replace)");
    let mid = render(&cs, 16.0);
    assert!(mid[2].intensity > 0.5 && mid[4].intensity < 0.1, "{:?}", lit(&mid));
    let end = render(&cs, 31.5);
    assert!(end.iter().take(N).all(|x| x.intensity > 0.9), "fully revealed: {:?}", lit(&end));
    assert!(render(&cs, 40.0).iter().take(N).all(|x| x.intensity > 0.9), "holds after");
    // nothing underneath → the cue's own colour; furl reverses
    let mut f = RevealParams::default();
    f.furl = true;
    let cs = show_with(vec![("wedges", c(0.0, 32.0, RED, Some(Effect::Reveal(f))))]);
    let l = render(&cs, 2.0);
    assert!(l[0].intensity < 0.5 && l[5].intensity > 0.9 && l[5].color[0] > 250.0, "furl: ends go first, centre stays: {:?}", lit(&l));
}

#[test]
fn b14_aperture_closes_brightens_and_snaps_open() {
    let mut base = c(0.0, 64.0, RED, None);
    base.intensity = 0.5;
    let ap = c(0.0, 32.0, Color::WHITE, Some(Effect::Aperture(ApertureParams::default())));
    let cs = show_with(vec![("wedges", base), ("wedges", ap)]);
    let start = render(&cs, 0.5);
    assert!(start.iter().take(N).all(|x| x.intensity > 0.45), "full width at the start: {:?}", lit(&start));
    let late = render(&cs, 31.0);
    let on = late.iter().take(N).filter(|x| x.intensity > 0.1).count();
    assert!(on <= 4, "closed to the centre: {:?}", lit(&late));
    assert!(late[4].intensity > 0.7, "brighter as it narrows (0.5 × gain): {:?}", lit(&late));
    assert!(late[0].intensity == 0.0 && late[9].intensity == 0.0);
    let drop = render(&cs, 32.0);
    assert!(drop.iter().take(N).all(|x| x.intensity == 0.5), "snap open at the release");
}

#[test]
fn b15_hits_flash_on_listed_beats_black_between() {
    let h = HitsParams { times: vec![1.0, 3.0, 3.5, 5.75], decay_beats: 0.2, floor: 0.0 };
    let cs = show_with(vec![("bars", c(0.0, 4.0, BLUE, None)), ("all", c(0.0, 8.0, Color::WHITE, Some(Effect::Hits(h))))]);
    assert_eq!(render(&cs, 0.5)[0].intensity, 0.0, "black before the first hit");
    let l = render(&cs, 1.0);
    assert!(l.iter().all(|x| x.intensity > 0.99 && x.color[2] > 250.0 && x.color[0] > 250.0), "white flash on every fixture");
    assert!(render(&cs, 1.1)[0].intensity < 0.5, "decays");
    assert_eq!(render(&cs, 1.5)[3].intensity, 0.0, "black between hits, even over a lit look underneath");
    assert!(render(&cs, 5.76)[0].intensity > 0.8, "off-grid hits fire");
}

#[test]
fn b18_notes_light_the_fixture_their_pitch_maps_to() {
    let ev = vec![NoteEvent { t: 1.0, pc: 0, s: 1.0 }, NoteEvent { t: 2.0, pc: 7, s: 1.0 }, NoteEvent { t: 3.0, pc: 11, s: 0.5 }];
    let nt = NotesParams { events: ev, ..Default::default() };
    let cs = show_with(vec![("wedges", c(0.0, 8.0, Color::WHITE, Some(Effect::Notes(nt))))]);
    let l = render(&cs, 1.05);
    assert!(l[0].intensity > 0.8 && l.iter().skip(1).take(N - 1).all(|x| x.intensity == 0.0), "C → leftmost: {:?}", lit(&l));
    let l = render(&cs, 2.05);
    let g = (7 * N) / 12;
    assert!(l[g].intensity > 0.8 && l[0].intensity < 0.5, "G → fixture {g}: {:?}", lit(&l));
    let l = render(&cs, 3.05);
    assert!(l[9].intensity > 0.3 && l[9].intensity < 0.6, "B → rightmost, at its strength");
    assert!(render(&cs, 5.0).iter().all(|x| x.intensity == 0.0), "dark after the notes decay");
}

#[test]
fn b20_freeze_holds_the_look_cut_and_single() {
    let chase = c(0.0, 64.0, RED, Some(Effect::Run { step_beats: 0.25, direction: Direction::Forward, tail: 0.0, floor: 0.0 }));
    for mode in [FreezeMode::Freeze, FreezeMode::Cut, FreezeMode::Single] {
        let fz = c(10.0, 12.0, Color::BLACK, Some(Effect::Freeze(FreezeParams { at: 10.0, mode })));
        let cs = show_with(vec![("wedges", chase.clone()), ("all", fz)]);
        let at = render(&cs, 10.0);
        let held = render(&cs, 11.3);
        match mode {
            FreezeMode::Freeze => {
                assert_eq!(lit(&at), lit(&held), "the run stops mid-step");
                assert_ne!(lit(&render(&cs, 12.3)), lit(&held), "and runs again after");
            }
            FreezeMode::Cut => assert!(held.iter().all(|x| x.intensity == 0.0)),
            FreezeMode::Single => {
                let on: Vec<usize> = (0..N + 5).filter(|&i| held[i].intensity > 0.0).collect();
                assert_eq!(on.len(), 1, "one light: {:?}", lit(&held));
            }
        }
    }
}

#[test]
fn b11_whites_render_per_fixture_and_keep_temperature_contrast() {
    let base = c(0.0, 16.0, RED, Some(Effect::Alternate { colors: vec![Color::rgb(255, 80, 0), Color::rgb(0, 80, 255)], every_beats: 1.0 }));
    let bars = c(0.0, 16.0, Color::rgb(255, 0, 200), None);
    let w = c(0.0, 16.0, Color::WHITE, Some(Effect::Whites(WhitesParams { kelvin: 4000.0, spread: 1300.0, steps: vec![2700.0, 4000.0, 6500.0] })));
    let cs = show_with(vec![("wedges", base), ("bars", bars), ("all", w)]);
    let l = render(&cs, 0.5);
    // wedges: real white + amber for the warm one, white + blue for the cool one
    let (warm, cool) = if l[0].color[4] > l[1].color[4] { (l[0], l[1]) } else { (l[1], l[0]) };
    assert!(warm.color[3] > 100.0 && warm.color[4] > 100.0, "warm white uses W + A: {:?}", warm.color);
    assert!(cool.color[3] > 200.0 && cool.color[4] < 10.0, "cool white: {:?}", cool.color);
    // bars (RGB only): a black-body approximation, no W/A
    assert!(l[N].color[3] == 0.0 && l[N].color[0] > 200.0 && l[N].color[1] > 150.0, "{:?}", l[N].color);
    // intensities untouched
    assert!(l.iter().take(N).all(|x| x.intensity == 1.0));
    let k = Color::kelvin(2700.0);
    assert!(k.r == 255 && (150..185).contains(&k.g) && k.b < 110, "{k:?}");
}

#[test]
fn b19_layer_mask_gates_pulse_movement_strobe_colour() {
    let pulse = c(0.0, 16.0, BLUE, Some(Effect::Pulse { every_beats: 1.0, decay: 0.5, min: 0.0, spread: 0.0 }));
    let mut strobe = c(4.0, 6.0, Color::WHITE, None);
    strobe.strobe = Some(Strobe { hz: 0.0, every_beats: 0.5, duty: 0.3 });
    let cs = show_with(vec![("wedges", pulse), ("all", strobe)]);
    let wash_only = LayerMask::from_layers(&[]);
    let a = render_masked(&cs, 0.1, wash_only);
    let b = render_masked(&cs, 0.9, wash_only);
    assert!((a[0].intensity - b[0].intensity).abs() < 1e-6 && a[0].intensity > 0.1, "pulse held steady: {} {}", a[0].intensity, b[0].intensity);
    let s = render_masked(&cs, 4.4, wash_only);
    assert!(s[0].intensity > 0.1 && s[0].color[3] > 0.0, "strobe accent skipped; colour → white (wedge W): {:?}", s[0]);
    let all = render_masked(&cs, 4.4, LayerMask::ALL);
    assert_eq!(all[0].intensity, 0.0, "ungated strobe is off at this phase");
    let pulses = LayerMask::from_layers(&[Layer::Pulse, Layer::Colour]);
    let b = render_masked(&cs, 0.9, pulses);
    assert_eq!(b[0].intensity, 0.0, "pulse allowed again");
    assert_eq!(b[0].color, BLUE.to_f());
}

// ------------------------------------------------------------------ generator

fn synth() -> crate::analysis::Analysis {
    let sr = 22050;
    let (pcm, bpm, off) = summit_analysis::sections::synth_track(sr);
    analyse_pcm(&pcm, sr, bpm, off)
}

fn events_track() -> crate::analysis::Analysis {
    let (pcm, bpm, off, _, _) = summit_analysis::events::events_test_track();
    analyse_pcm(&pcm, 22050, bpm, off)
}

fn restraint_only() -> GenParams {
    // the retired Restraint style's values, blocks 11–20 only (batch 2's blocks off), so these tests see this batch
    let mut p = GenParams::preset("club");
    p.intensity = 0.8;
    p.colour_variety = 0.1;
    p.strobe = 0.6;
    p.movement = 0.25;
    p.chase_speed = 0.5;
    p.build_drama = 0.5;
    p.restraint = 0.7;
    p.blocks = crate::blocks::compose::BlockSet::restraint();
    p
}

#[test]
fn restraint_style_composes_its_blocks_with_reasons() {
    let a = synth();
    let p = restraint_only();
    let s = generate_with(&a, &p);
    let used: Vec<&str> = s.blocks.iter().map(|b| b.block.as_str()).collect();
    for b in ["earned_colour", "unfurl", "compression"] {
        assert!(used.contains(&b), "{b} missing: {used:?}");
    }
    assert!(used.contains(&"single_source") || used.contains(&"slow_sheet"), "a quiet-part block in the hats-only intro: {used:?}");
    assert!(s.blocks.iter().all(|b| !b.why.is_empty()));
    assert!(s.sections.iter().any(|x| x.why.contains("blocks: ")), "reasons in the sections' why");
    assert!(s.meta.notes.iter().any(|n| n.contains("House Lights")), "16 suggested: {:?}", s.meta.notes);
    // whites until the drop, colour in it (rendered on the 10 + 5 rig)
    let cs = CompiledShow::new(s.clone());
    let drop = s.sections.iter().find(|x| x.kind == SectionKind::Drop).unwrap();
    let verse = s.sections.iter().find(|x| x.kind == SectionKind::Verse).unwrap();
    let sat = |l: &Look| {
        let [r, g, b, ..] = l.color;
        let mx = r.max(g).max(b);
        if mx < 1.0 {
            0.0
        } else {
            (mx - r.min(g).min(b)) / mx
        }
    };
    let rig = |b: f64| crate::generate::sample_rig(&cs, &p, 10, 5, s.to_ms(b));
    let v = rig(verse.start + 40.0);
    assert!(v.iter().take(10).filter(|l| l.intensity > 0.05).all(|l| l.color[3] > 0.0), "verse wedges are whites (W lit): {v:?}");
    let d = rig(drop.start + 12.0);
    assert!(d.iter().filter(|l| l.intensity > 0.05).any(|l| sat(l) > 0.6 && l.color[3] == 0.0), "colour arrives in the drop: {d:?}");
    // compression: the build closes in
    let build = s.sections.iter().find(|x| x.kind == SectionKind::Build).unwrap();
    let late = rig(build.end - 3.0);
    let lit_w = late.iter().take(10).filter(|l| l.intensity > 0.2).count();
    assert!(lit_w <= 5, "compressed: {:?}", lit(&late));
    // deterministic
    assert_eq!(s, generate_with(&a, &p));
}

#[test]
fn zoetrope_freeze_and_note_lights_on_the_events_track() {
    let a = events_track();
    assert!(!a.hits.is_empty() && !a.gaps.is_empty() && !a.notes.is_empty());
    let mut p = restraint_only();
    p.blocks.note_lights.on = true;
    let s = generate_with(&a, &p);
    let used: Vec<&str> = s.blocks.iter().map(|b| b.block.as_str()).collect();
    assert!(used.contains(&"zoetrope"), "{used:?}");
    assert!(used.contains(&"freeze"), "{used:?}");
    let all: Vec<&Cue> = s.tracks.iter().filter(|t| t.group == "all").flat_map(|t| &t.cues).collect();
    let hits = all.iter().find_map(|c| if let Some(Effect::Hits(h)) = &c.effect { Some(h) } else { None }).unwrap();
    let mpb = 60.0 / a.bpm;
    assert!(hits.times.windows(2).all(|w| (w[1] - w[0]) * mpb >= 0.125 - 1e-9), "≤ 8 Hz");
    let fz = all.iter().find(|c| matches!(c.effect, Some(Effect::Freeze(_)))).unwrap();
    let g = &a.gaps[0];
    assert!((fz.start - (a.beat_at(g.start) - a.downbeat_phase as f64)).abs() < 0.01);
    // the classic styles don't use any of it
    let club = generate(&a, "club");
    assert!(club.blocks.iter().all(|b| b.block.starts_with("motion_"))); // [motion] lanes of moves aside
    // note lights fire when there's a notes section the analysis sees as kick-free
    if used.contains(&"note_lights") {
        let nl = s.tracks.iter().flat_map(|t| &t.cues).find_map(|c| if let Some(Effect::Notes(n)) = &c.effect { Some(n) } else { None }).unwrap();
        assert!(nl.events.len() >= 8);
    }
}

#[test]
fn blocks_are_selectable_per_style_through_params_json() {
    let a = synth();
    // one block on top of club, through the same JSON the Generate sheet sends
    let (p, e) = GenParams::parse(r#"{"style":"club","blocks":{"slow_sheet":{"on":true,"min_bars":8},"unfurl":{"on":true}}}"#);
    assert!(e.is_none());
    assert!(p.blocks.slow_sheet.on && p.blocks.unfurl.on && !p.blocks.earned_colour.on);
    assert_eq!(p.blocks.slow_sheet.width, SlowSheetDefaults::width(), "nested params keep their defaults");
    let s = generate_with(&a, &p);
    let used: Vec<&str> = s.blocks.iter().map(|b| b.block.as_str()).collect();
    assert!(used.contains(&"unfurl"), "{used:?}");
    // nested JSON merges block by block (deep merge); an old style name maps to club
    let (p, _) = GenParams::parse(r#"{"style":"restraint","blocks":{"earned_colour":{"on":true},"compression":{"on":false}}}"#);
    assert!(!p.blocks.compression.on && p.blocks.earned_colour.on && p.style == "club");
    // house on: flat warm light until the first drop, one black beat, then the show
    let mut p = restraint_only();
    p.blocks.house.mode = "on".into();
    let s = generate_with(&a, &p);
    let drop = s.sections.iter().find(|x| x.kind == SectionKind::Drop).unwrap().start;
    let cs = CompiledShow::new(s.clone());
    let l = crate::generate::sample_rig(&cs, &p, 10, 5, s.to_ms(20.0));
    assert!(l.iter().all(|x| (x.intensity - l[0].intensity).abs() < 1e-6 && x.intensity > 0.3), "flat room light: {:?}", lit(&l));
    assert!(l[0].color[4] > 100.0, "warm (amber) on the wedges");
    let l = crate::generate::sample_rig(&cs, &p, 10, 5, s.to_ms(drop - 0.5));
    assert!(l.iter().all(|x| x.intensity == 0.0), "black beat before the drop");
    assert!(s.blocks.iter().any(|b| b.block == "house"));
}

struct SlowSheetDefaults;
impl SlowSheetDefaults {
    fn width() -> f32 {
        compose::SlowSheet::default().width
    }
}

#[test]
fn catalog_covers_blocks_11_to_20_with_params_that_exist() {
    let cat = catalog();
    assert_eq!(cat.iter().map(|b| b.number).collect::<Vec<_>>(), (11..=20).collect::<Vec<_>>());
    let set = serde_json::to_value(compose::BlockSet::default()).unwrap();
    for b in &cat {
        let obj = set.get(b.id).unwrap_or_else(|| panic!("{} not in BlockSet", b.id));
        for p in &b.params {
            assert!(obj.get(p.key).is_some() || p.kind == "color", "{}.{} not a parameter", b.id, p.key);
        }
    }
}
