//! [rig] A show made for one rig plays on another: its groups are fitted instead of staying dark.
use perform_lighting::render::PreparedShow;
use perform_lighting::show::*;
use perform_lighting::venue::{Fixture, Group, Venue};

fn fx(id: u32, kind: &str, x: f32) -> Fixture {
    serde_json::from_value(serde_json::json!({
        "id": id, "name": format!("{kind} {id}"), "kind": kind, "universe": 0, "address": 1 + 3 * (id - 1),
        "channels": [{"offset": 0, "kind": "red"}, {"offset": 1, "kind": "green"}, {"offset": 2, "kind": "blue"}],
        "position": [x, 0.0, 1.0]
    }))
    .unwrap()
}

fn rig(fixtures: Vec<Fixture>, groups: Vec<Group>) -> Venue {
    Venue { version: 1, name: "Club".into(), source: String::new(), fixtures, groups, notes: vec![] }
}

fn show(groups: &[String]) -> Show {
    let mut s = Show::new(ShowMeta { track_id: "t".into(), bpm: 128.0, ..Default::default() });
    s.timebase = Timebase::Beats;
    s.tracks = groups
        .iter()
        .map(|g| GroupTrack {
            group: g.clone(),
            cues: vec![Cue { start: 0.0, end: 32.0, color: Color::rgb(255, 0, 0), color_to: None, intensity: 1.0, intensity_to: None, fade_in: 0.0, fade_out: 0.0, strobe: None, effect: None, layer: None }],
        })
        .collect();
    s
}

fn lit(s: Show, v: &Venue) -> usize {
    let mut out = vec![Look::DARK; v.fixtures.len()];
    PreparedShow::new(s, v).eval(1000.0, 2.0, &mut out);
    out.iter().filter(|l| l.intensity > 0.5).count()
}

#[test]
fn a_show_from_another_rig_lights_this_one() {
    let v = rig(vec![fx(1, "par", 2.0), fx(2, "par", -2.0), fx(3, "mover", 0.0), fx(4, "bar", 1.0)], vec![]);
    assert_eq!(v.resolve_show(&["wedges", "bars"]), vec![vec![1, 2, 0], vec![3]], "washes left to right, bars apart");
    assert_eq!(lit(show(&["wedges".into(), "bars".into()]), &v), 4);
    // an imported SoundSwitch script: 15 single-fixture tracks with the old rig's ids
    let singles: Vec<String> = (1246..1261).map(|i| format!("fixture:{i}")).collect();
    assert_eq!(lit(show(&singles), &v), 4, "every light gets a track");
}

#[test]
fn the_shows_own_rig_is_untouched() {
    let v = rig(vec![fx(1, "wedge", -1.0), fx(2, "wedge", 1.0), fx(3, "bar", 0.0)], vec![Group { name: "wedges".into(), fixtures: vec![2, 1] }, Group { name: "bars".into(), fixtures: vec![] }]);
    assert_eq!(v.resolve_show(&["wedges", "bars", "all"]), vec![vec![1, 0], vec![], vec![0, 1, 2]], "own groups win, an emptied group stays empty");
    assert_eq!(v.resolve_show(&["fixture:1", "fixture:99"]), vec![vec![0], vec![]], "a removed light is not replaced");
}
