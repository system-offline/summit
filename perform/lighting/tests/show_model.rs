use perform_lighting::render::PreparedShow;
use perform_lighting::show::*;
use perform_lighting::{Channel, ChannelKind, Fixture, Group, Venue};

pub fn cue(start: f64, end: f64, color: Color) -> Cue {
    Cue { start, end, color, color_to: None, intensity: 1.0, intensity_to: None, fade_in: 0.0, fade_out: 0.0, strobe: None, effect: None, layer: None }
}

fn sample_show() -> Show {
    let mut s = Show::new(ShowMeta { track_id: "abc123".into(), bpm: 120.0, beat_offset_ms: 100.0, generator: "test".into(), ..Default::default() });
    s.timebase = Timebase::Beats;
    s.sections.push(Section { start: 0.0, end: 16.0, kind: SectionKind::Intro, label: "Intro".into(), energy: 0.2, why: "quiet".into() });
    let mut c = cue(0.0, 8.0, Color::rgb(255, 0, 0));
    c.color_to = Some(Color { r: 0, g: 0, b: 255, w: 10, a: 20, uv: 30 });
    c.intensity_to = Some(0.5);
    c.fade_in = 1.0;
    c.strobe = Some(Strobe { hz: 0.0, every_beats: 0.5, duty: 0.25 });
    let mut c2 = cue(8.0, 16.0, Color::WHITE);
    c2.effect = Some(Effect::Chase { colors: vec![Color::rgb(1, 2, 3), Color::rgb(4, 5, 6)], step_beats: 1.0, spread: 1.0, direction: Direction::PingPong, fade: 0.5 });
    s.tracks.push(GroupTrack { group: "wedges".into(), cues: vec![c, c2] });
    s
}

#[test]
fn show_json_round_trip() {
    let s = sample_show();
    let j = s.to_json();
    let back = Show::from_json(&j).unwrap();
    assert_eq!(back, s);
    // minimal JSON with defaults
    let min = r#"{"version":1,"meta":{"track_id":"x","bpm":128,"generator":"g"},"tracks":[{"group":"all","cues":[{"start":0,"end":1000}]}]}"#;
    let m = Show::from_json(min).unwrap();
    assert_eq!(m.timebase, Timebase::Ms);
    assert_eq!(m.tracks[0].cues[0].intensity, 1.0);
    assert_eq!(m.meta.beats_per_bar, 4);
    // newer versions are refused
    assert!(Show::from_json(&min.replace("\"version\":1", "\"version\":99")).is_err());
}

#[test]
fn show_save_and_load() {
    let dir = std::env::temp_dir().join(format!("summit-lighting-test-{}", std::process::id()));
    std::env::set_var("SUMMIT_LIGHTING_DIR", &dir);
    let s = sample_show();
    let p = s.save().unwrap();
    assert!(p.ends_with("shows/abc123.json"));
    assert_eq!(Show::load("abc123").unwrap(), s);
    let _ = std::fs::remove_dir_all(dir);
}

pub fn test_venue(n: usize) -> Venue {
    let ch = |o: u16, k| Channel { offset: o, kind: k, name: String::new(), cell: 0, default: 0 };
    let fixtures: Vec<Fixture> = (0..n)
        .map(|i| Fixture {
            id: 10 + i as u32,
            name: format!("W{i}"),
            kind: "wedge".into(),
            profile: "p".into(),
            maker: String::new(),
            mode: String::new(),
            universe: 0,
            address: 1 + 10 * i as u16,
            channels: vec![ch(0, ChannelKind::Intensity), ch(1, ChannelKind::Red), ch(2, ChannelKind::Green), ch(3, ChannelKind::Blue)],
            cells: 1,
            position: None,
            beam_angle: None,
            aim: None,
            mount: None,
            profile_id: None,
            flip: false,
        })
        .collect();
    let ids = fixtures.iter().map(|f| f.id).collect();
    Venue { version: 1, name: "T".into(), source: String::new(), fixtures, groups: vec![Group { name: "wedges".into(), fixtures: ids }], notes: vec![] }
}

#[test]
fn evaluation_colour_intensity_fades_strobe_and_chase() {
    let v = test_venue(3);
    let p = PreparedShow::new(sample_show(), &v);
    let mut out = vec![Look::DARK; 3];
    let mpb = 500.0; // 120 BPM
    let ms = |beat: f64| 100.0 + beat * mpb;
    // beat 4.1: half way through cue 1 (colour 50 %, intensity 1 → 0.5 linear = 0.744), past fade-in,
    // strobe phase (4.1 / 0.5) % 1 = 0.2 < duty 0.25 → on
    p.eval(ms(4.1), 4.1, &mut out);
    let x = 4.1 / 8.0;
    assert!((out[0].color[0] - 255.0 * (1.0 - x as f32)).abs() < 0.01);
    assert!((out[0].color[2] - 255.0 * x as f32).abs() < 0.01);
    assert!((out[0].intensity - (1.0 - 0.5 * x as f32)).abs() < 1e-4);
    // strobe off phase: beat 4.2 → 0.4 ≥ 0.25
    p.eval(ms(4.2), 4.2, &mut out);
    assert_eq!(out[0].intensity, 0.0);
    // fade-in: beat 0.5 (half of a 1-beat fade), strobe phase 0 → on
    p.eval(ms(0.5), 0.5, &mut out);
    let lin = 1.0 - 0.5 * (0.5 / 8.0) as f32;
    assert!((out[0].intensity - lin * 0.5).abs() < 1e-4, "{}", out[0].intensity);
    // before the show / after: dark
    p.eval(ms(-1.0), -1.0, &mut out);
    assert_eq!(out[0], Look::DARK);
    p.eval(ms(16.5), 16.5, &mut out);
    assert_eq!(out[1], Look::DARK);
    // chase at beat 9.0 (step 9, ping-pong over 2 colours): fixture i at step 9 + i
    p.eval(ms(9.0), 9.0, &mut out);
    assert_eq!(out[0].color[0], 4.0); // step 9 → index 1
    assert_eq!(out[1].color[0], 1.0); // step 10 → index 0
    // crossfade in the last half of the step: beat 9.75 → 50 % towards the next colour
    p.eval(ms(9.75), 9.75, &mut out);
    assert!((out[0].color[0] - 2.5).abs() < 1e-3, "{}", out[0].color[0]);
}

#[test]
fn autoloop_wraps() {
    let v = test_venue(4);
    let al = PreparedShow::new(perform_lighting::autoloop::autoloop("dynamic"), &v);
    let len_ms = al.compiled.show.loop_beats.unwrap() * 500.0;
    let mut a = vec![Look::DARK; 4];
    let mut b = vec![Look::DARK; 4];
    al.eval(1234.0, 1234.0 / 500.0, &mut a);
    al.eval(1234.0 + 3.0 * len_ms, (1234.0 + 3.0 * len_ms) / 500.0, &mut b);
    for (x, y) in a.iter().zip(&b) {
        assert!((x.intensity - y.intensity).abs() < 1e-4 && x.color == y.color, "{x:?} {y:?}");
    }
    assert!(a.iter().any(|l| l.intensity > 0.0));
}
