//! File-backed parts (one process, serialised: `SUMMIT_LIGHTING_DIR` is per test):
//! scene / stack store, the show editor (ops, undo / redo, copy / regenerate section, versions,
//! the user-source rule against re-generation), the venue editor and profile library.
use std::sync::Mutex;

use perform_lighting::edit::*;
use perform_lighting::live::*;
use perform_lighting::profiles::*;
use perform_lighting::scene::*;
use perform_lighting::show::*;
use perform_lighting::venue::{ChannelKind, Venue};
use serde_json::json;

static LOCK: Mutex<()> = Mutex::new(());

fn with_dir<T>(name: &str, f: impl FnOnce() -> T) -> T {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("summit-light-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::env::set_var("SUMMIT_LIGHTING_DIR", &dir);
    let r = f();
    let _ = std::fs::remove_dir_all(&dir);
    r
}

fn c(start: f64, end: f64, col: Color) -> Cue {
    Cue { start, end, color: col, color_to: None, intensity: 1.0, intensity_to: None, fade_in: 0.0, fade_out: 0.0, strobe: None, effect: None, layer: None }
}

const RED: Color = Color::rgb(255, 0, 0);
const BLUE: Color = Color::rgb(0, 0, 255);
const GREEN: Color = Color::rgb(0, 255, 0);

/// Beats show: sections intro 0–32, drop 32–64, drop 64–96; wedges red 0–32, blue 32–48, green 48–64.
fn show(id: &str) -> Show {
    let mut s = Show::new(ShowMeta { track_id: id.into(), bpm: 128.0, generator: "summit-autoscript".into(), style: "club".into(), seed: 1, ..Default::default() });
    s.timebase = Timebase::Beats;
    let sec = |a: f64, b: f64, k| Section { start: a, end: b, kind: k, label: format!("{k:?}"), energy: 0.5, why: "gen".into() };
    s.sections = vec![sec(0.0, 32.0, SectionKind::Intro), sec(32.0, 64.0, SectionKind::Drop), sec(64.0, 96.0, SectionKind::Drop)];
    s.tracks = vec![GroupTrack { group: "wedges".into(), cues: vec![c(0.0, 32.0, RED), c(32.0, 48.0, BLUE), c(48.0, 64.0, GREEN)] }];
    s
}

#[test]
fn scene_record_and_store_roundtrip() {
    with_dir("scenes", || {
        let v = perform_lighting::venue::Venue { version: 1, name: "T".into(), source: String::new(), fixtures: vec![], groups: vec![], notes: vec![] };
        let sc = Scene::record("", "Now", &v, &[]);
        assert!(sc.layers.is_empty());
        let saved = put_scene(Scene::solid("", "Red", "all", RED, 1.0)).unwrap();
        assert!(saved.id.starts_with("sc-") && saved.created > 0);
        assert!(put_scene(Scene::solid("", "", "all", RED, 1.0)).is_err(), "needs a name");
        let st = put_stack(CueStack {
            id: String::new(),
            name: "S".into(),
            steps: vec![StackStep { scene: saved.id.clone(), fade_ms: 0.0, fade_beats: 2.0, follow: Follow::Manual, label: String::new() }],
            looped: false,
            created: 0,
            modified: 0,
        })
        .unwrap();
        assert_eq!(resolve_stack(&st).unwrap()[0].as_ref().unwrap().name, "Red");
        assert_eq!(st.steps[0].fade_ms_at(120.0), 1000.0);
        assert!(delete_scene(&saved.id).unwrap());
        assert!(resolve_stack(&get_stack(&st.id).unwrap()).unwrap()[0].is_none());
        // JSON shape the UI sends
        let j = json!({"id":"x","name":"Chase","layers":[{"group":"wedges","color":{"r":255,"g":0,"b":0},
            "effect":{"type":"chase","colors":[{"r":255,"g":0,"b":0},{"r":0,"g":0,"b":255}],"step_beats":1}}]});
        let sc: Scene = serde_json::from_value(j).unwrap();
        assert!(sc.exclusive);
        assert_eq!(sc.swatch(), RED);
        let ov: Override = serde_json::from_value(json!({"id":"s","kind":{"type":"strobe","every_beats":0.25}})).unwrap();
        assert_eq!(ov.priority(), 50);
    });
}

#[test]
fn editor_ops_sort_undo_redo() {
    let mut e = ShowEditor::new(show("t1"));
    // move cue 0 to 40 (overlaps), it re-sorts to index 1
    let r = e.apply(&EditOp::MoveCue { track: 0, index: 0, start: 40.0 }).unwrap();
    assert_eq!(r.index, Some(1));
    assert_eq!(e.show.tracks[0].cues[1].start, 40.0);
    assert_eq!(e.show.tracks[0].cues[1].end, 72.0, "length kept");
    // resize, recolour via patch (null clears), set intensity
    e.apply(&EditOp::ResizeCue { track: 0, index: 1, start: None, end: Some(44.0) }).unwrap();
    e.apply(&EditOp::SetCue { track: 0, index: 1, patch: json!({"color": {"r":1,"g":2,"b":3}, "intensity": 0.5,
        "effect": {"type":"pulse","every_beats":1}}) })
    .unwrap();
    let cue = &e.show.tracks[0].cues[1];
    assert_eq!((cue.color, cue.intensity, cue.end), (Color::rgb(1, 2, 3), 0.5, 44.0));
    assert!(cue.effect.is_some());
    e.apply(&EditOp::SetCue { track: 0, index: 1, patch: json!({"effect": null}) }).unwrap();
    assert!(e.show.tracks[0].cues[1].effect.is_none());
    // invalid edits are rejected without changing anything
    let before = e.show.clone();
    assert!(e.apply(&EditOp::ResizeCue { track: 0, index: 1, start: Some(50.0), end: None }).is_err());
    assert!(e.apply(&EditOp::SetCue { track: 0, index: 1, patch: json!({"intensity": 3}) }).is_err());
    assert!(e.apply(&EditOp::DeleteCue { track: 0, index: 9 }).is_err());
    assert_eq!(e.show, before);
    // add on a new group track, delete, multi-move
    let r = e.apply(&EditOp::AddCue { track: None, group: Some("bars".into()), cue: c(8.0, 16.0, BLUE) }).unwrap();
    assert_eq!((e.show.tracks.len(), r.index), (2, Some(0)));
    e.apply(&EditOp::MoveCues { items: vec![CueRef { track: 1, index: 0 }, CueRef { track: 0, index: 0 }], delta: 4.0 }).unwrap();
    assert_eq!(e.show.tracks[1].cues[0].start, 12.0);
    let ops = e.ops;
    assert_eq!(ops, 6);
    // undo all the way, redo once
    while e.undo() {}
    assert_eq!(e.show, show("t1"));
    assert!(e.redo());
    assert_eq!(e.show.tracks[0].cues[1].start, 40.0);
    assert!(e.apply(&EditOp::DeleteCue { track: 0, index: 0 }).is_ok());
    assert!(!e.redo(), "a new edit clears redo");
}

#[test]
fn copy_section_clear_and_trim_ramps() {
    let mut e = ShowEditor::new(show("t2"));
    // section 1 (drop 32–64: blue, green) → section 2 (64–96)
    e.apply(&EditOp::CopySection { from: 1, to: 2, tracks: None }).unwrap();
    let cues = &e.show.tracks[0].cues;
    assert_eq!(cues.len(), 5);
    assert_eq!((cues[3].start, cues[3].end, cues[3].color), (64.0, 80.0, BLUE));
    assert_eq!((cues[4].start, cues[4].end, cues[4].color), (80.0, 96.0, GREEN));
    assert!(e.show.sections[2].why.contains("copied from section 2"));
    // copying a short section into a longer one repeats it
    let mut s = show("t3");
    s.sections[2].end = 128.0;
    let mut e = ShowEditor::new(s);
    e.apply(&EditOp::CopySection { from: 1, to: 2, tracks: None }).unwrap();
    assert_eq!(e.show.tracks[0].cues.iter().filter(|c| c.start >= 64.0).count(), 4);
    // clear a range inside a ramped cue: both halves keep the right ramp values
    let mut s = show("t4");
    s.tracks[0].cues = vec![Cue { intensity: 0.0, intensity_to: Some(1.0), fade_in: 2.0, fade_out: 2.0, ..c(0.0, 100.0, RED) }];
    let mut e = ShowEditor::new(s);
    e.apply(&EditOp::ClearRange { start: 25.0, end: 50.0, tracks: None }).unwrap();
    let cs = &e.show.tracks[0].cues;
    assert_eq!(cs.len(), 2);
    assert_eq!((cs[0].start, cs[0].end, cs[0].intensity, cs[0].intensity_to), (0.0, 25.0, 0.0, Some(0.25)));
    assert_eq!((cs[0].fade_in, cs[0].fade_out), (2.0, 0.0));
    assert_eq!((cs[1].start, cs[1].intensity, cs[1].intensity_to, cs[1].fade_in, cs[1].fade_out), (50.0, 0.5, Some(1.0), 0.0, 2.0));
}

#[test]
fn regenerate_section_only_touches_that_section() {
    let mut s = show("t5");
    let mut g = show("t5");
    g.meta.seed = 9;
    g.tracks[0].cues = vec![c(0.0, 96.0, Color::rgb(9, 9, 9))];
    g.tracks.push(GroupTrack { group: "bars".into(), cues: vec![c(30.0, 70.0, BLUE)] });
    g.sections[1].why = "new look".into();
    regenerate_section(&mut s, 1, &g).unwrap();
    let w = &s.tracks[0].cues;
    assert_eq!(w.len(), 2);
    assert_eq!((w[0].start, w[0].end, w[0].color), (0.0, 32.0, RED));
    assert_eq!((w[1].start, w[1].end, w[1].color), (32.0, 64.0, Color::rgb(9, 9, 9)));
    let bars = s.tracks.iter().find(|t| t.group == "bars").unwrap();
    assert_eq!((bars.cues[0].start, bars.cues[0].end), (32.0, 64.0), "clipped to the section");
    assert!(s.sections[1].why.contains("seed 9") && s.sections[1].why.contains("new look"));
    // a generated show on a different grid is converted through track time
    let mut s = show("t6");
    let mut g = show("t6");
    g.timebase = Timebase::Ms;
    let mpb = 60000.0 / 128.0;
    g.tracks[0].cues = vec![c(32.0 * mpb, 64.0 * mpb, GREEN)];
    regenerate_section(&mut s, 1, &g).unwrap();
    let w = &s.tracks[0].cues[1];
    assert!((w.start - 32.0).abs() < 1e-9 && (w.end - 64.0).abs() < 1e-9 && w.color == GREEN);
}

#[test]
fn user_edits_survive_regeneration_and_versions_restore() {
    with_dir("versions", || {
        // first generation: active
        let g1 = show("trk");
        let r = save_generated(&g1).unwrap();
        assert!(!r.kept_user_edit);
        // user edits and saves → active is edited (v1), the generated one archived
        let mut e = ShowEditor::open("trk").unwrap();
        e.apply(&EditOp::SetCue { track: 0, index: 0, patch: json!({"color": {"r":0,"g":0,"b":0}}) }).unwrap();
        let info = e.save().unwrap();
        assert_eq!((info.version, info.parent, info.ops, info.base_seed), (1, 0, 1, 1));
        assert!(!e.dirty);
        let active = Show::load("trk").unwrap();
        assert!(active.is_user_edited());
        // re-generation must not overwrite it
        let mut g2 = show("trk");
        g2.meta.seed = 2;
        let r = save_generated(&g2).unwrap();
        assert!(r.kept_user_edit && r.path.ends_with("trk.generated.json"));
        assert_eq!(Show::load("trk").unwrap(), active, "edit still active");
        // second save: v2 with parent 1
        e.apply(&EditOp::DeleteCue { track: 0, index: 2 }).unwrap();
        let info = e.save().unwrap();
        assert_eq!((info.version, info.parent), (2, 1));
        let vs = versions("trk");
        let ids: Vec<&str> = vs.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(&ids[..2], &["active", "generated"]);
        assert_eq!(vs.iter().filter(|v| v.source == "edited").count(), 2, "active v2 + archived v1");
        assert_eq!(vs.iter().filter(|v| v.source == "generated").count(), 2, "kept-aside + archived first generation");
        // restore the archived v1, then adopt the generated one explicitly
        let v1 = vs.iter().find(|v| v.edit_version == Some(1)).unwrap().id.clone();
        let s = restore_version("trk", &v1).unwrap();
        assert_eq!(s.edit.as_ref().unwrap().version, 1);
        let s = adopt_generated("trk").unwrap();
        assert_eq!(s.meta.seed, 2);
        assert!(!Show::load("trk").unwrap().is_user_edited());
        assert!(!generated_path("trk").exists());
        assert!(restore_version("trk", "../x").is_err());
    });
}

#[test]
fn venue_editor_patch_place_groups_undo() {
    with_dir("venue", || {
        let v = create_venue("Club", None).unwrap();
        assert!(v.fixtures.is_empty());
        assert!(create_venue("Club", None).is_err());
        assert!(create_venue("bad name", None).is_err());
        let mut e = VenueEditor::open("Club").unwrap();
        // 4 RGB pars in 7ch mode on universe 0, spaced 1 m, into group "pars"
        let r = e
            .apply(&VenueOp::AddFixture {
                profile: "generic-rgb-par".into(),
                mode: Some("7ch".into()),
                name: Some("Par".into()),
                universe: Some(0),
                address: None,
                position: Some([-1.5, 3.0, 0.0]),
                spacing: Some([1.0, 0.0, 0.0]),
                aim: Some([0.0, -2.0, 0.0]),
                mount: Some("truss".into()),
                count: Some(4),
                group: Some("pars".into()),
            })
            .unwrap();
        assert_eq!(r.ids, vec![1, 2, 3, 4]);
        assert!(r.problems.is_empty());
        let f = &e.venue.fixtures;
        assert_eq!(f.iter().map(|x| x.address).collect::<Vec<_>>(), vec![1, 8, 15, 22]);
        assert_eq!(f[3].position, Some([1.5, 3.0, 0.0]));
        assert_eq!(f[0].aim, Some([0.0, -1.0, 0.0]), "aim normalised");
        assert_eq!(f[0].name, "Par 1");
        assert_eq!(e.venue.resolve_group("pars").len(), 4);
        // fog machine + moving head + a bar with 8 cells
        let fog = e.apply(&VenueOp::AddFixture { profile: "generic-fog".into(), mode: None, name: None, universe: None, address: None, position: None, spacing: None, aim: None, mount: Some("floor".into()), count: None, group: None }).unwrap().ids[0];
        let fx = e.venue.fixtures.iter().find(|x| x.id == fog).unwrap();
        assert_eq!((fx.kind.as_str(), fx.address), ("fog", 29));
        assert!(fx.has(ChannelKind::Fog) && fx.has(ChannelKind::FogFan));
        let mh = e.apply(&VenueOp::AddFixture { profile: "generic-moving-head-spot".into(), mode: Some("11ch".into()), name: None, universe: Some(1), address: Some(100), position: None, spacing: None, aim: None, mount: None, count: None, group: None }).unwrap().ids[0];
        let bar = e.apply(&VenueOp::AddFixture { profile: "generic-led-bar".into(), mode: Some("24ch 8 cells".into()), name: None, universe: Some(1), address: None, position: None, spacing: None, aim: None, mount: None, count: None, group: None }).unwrap().ids[0];
        let b = e.venue.fixtures.iter().find(|x| x.id == bar).unwrap();
        assert_eq!((b.cells, b.footprint(), b.address), (8, 24, 1));
        // overlapping patch is reported, not refused
        let r = e.apply(&VenueOp::Patch { id: bar, universe: 1, address: 95 }).unwrap();
        assert_eq!(r.problems.len(), 1, "{:?}", r.problems);
        let r = e.apply(&VenueOp::AutoPatch { ids: Some(vec![bar]), universe: None }).unwrap();
        assert!(r.problems.is_empty());
        // placement and mode change
        e.apply(&VenueOp::Place { id: mh, position: Some([0.0, 4.0, 1.0]), aim: Some([0.0, -1.0, 1.0]), clear_aim: false, mount: Some("truss".into()), beam_angle: Some(12.0) }).unwrap();
        assert!(e.apply(&VenueOp::Place { id: mh, position: None, aim: Some([0.0, 0.0, 0.0]), clear_aim: false, mount: None, beam_angle: None }).is_err());
        assert!(e.apply(&VenueOp::Place { id: mh, position: None, aim: None, clear_aim: false, mount: Some("ceiling".into()), beam_angle: None }).is_err());
        e.apply(&VenueOp::SetMode { id: mh, mode: "9ch".into() }).unwrap();
        assert_eq!(e.venue.fixtures.iter().find(|x| x.id == mh).unwrap().footprint(), 9);
        // groups
        e.apply(&VenueOp::SetGroup { name: "front".into(), fixtures: vec![1, 2] }).unwrap();
        e.apply(&VenueOp::RenameGroup { from: "front".into(), to: "downstage".into() }).unwrap();
        assert!(e.apply(&VenueOp::SetGroup { name: "all".into(), fixtures: vec![] }).is_err());
        e.apply(&VenueOp::RemoveFixture { id: 2 }).unwrap();
        assert_eq!(e.venue.groups.iter().find(|g| g.name == "downstage").unwrap().fixtures, vec![1]);
        // undo the removal, save, reload
        assert!(e.undo());
        assert_eq!(e.venue.groups.iter().find(|g| g.name == "downstage").unwrap().fixtures, vec![1, 2]);
        e.save().unwrap();
        let back = Venue::load("Club").unwrap();
        assert_eq!(back, e.venue);
        let j = serde_json::to_value(&back).unwrap();
        assert_eq!(j["fixtures"][0]["mount"], "truss");
        assert_eq!(j["fixtures"][0]["profile_id"], "generic-rgb-par");
        // venue-derived profile appears in the library; copy / rename / delete venues
        let lib = library();
        assert!(lib.iter().any(|p| p.id == "generic-derby") && lib.iter().any(|p| p.kind == "fog"));
        create_venue("Club2", Some("Club")).unwrap();
        rename_venue("Club2", "Club3").unwrap();
        assert_eq!(venue_names(), vec!["Club".to_string(), "Club3".to_string()]);
        delete_venue("Club3").unwrap();
        // user profile
        let mut p = find("generic-rgb-par").unwrap();
        p.id = String::new();
        p.name = "My Par".into();
        let p = put_profile(p).unwrap();
        assert!(p.id.starts_with("user-") && find(&p.id).is_ok());
        delete_profile(&p.id).unwrap();
        assert!(delete_profile("generic-rgb-par").is_err());
    });
}

#[test]
fn fog_settings_are_clamped_to_safe_ranges() {
    let f = FogSettings { level: 3.0, max_burst_ms: 999_999, burst_ms: 999_999, min_gap_ms: 0, max_duty: 1.0, auto_every_s: 1.0, ..Default::default() }.sanitized();
    assert_eq!((f.level, f.max_burst_ms, f.burst_ms, f.min_gap_ms, f.max_duty, f.auto_every_s), (1.0, 30_000, 30_000, 1000, 0.5, 10.0));
    assert!(!FogSettings::default().armed, "fog starts unarmed");
}
