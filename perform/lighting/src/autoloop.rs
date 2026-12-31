//! Summit's own autoloops: short beat-relative shows (`loop_beats` set) played on decks without a
//! scripted show, locked to the deck's beat grid. Written against the generic groups "wedges",
//! "bars" and "all", so they work on any venue that has those groups (others fall back to "all").

use crate::show::*;

pub const NAMES: &[&str] = &["dynamic", "upbeat", "smooth", "random"];

fn cue(start: f64, end: f64, color: Color, effect: Option<Effect>) -> Cue {
    Cue { start, end, color, color_to: None, intensity: 1.0, intensity_to: None, fade_in: 0.0, fade_out: 0.0, strobe: None, effect, layer: None }
}

fn base(name: &str, loop_beats: f64) -> Show {
    let mut s = Show::new(ShowMeta {
        track_id: format!("autoloop:{name}"),
        bpm: 120.0,
        style: name.into(),
        generator: "autoloop".into(),
        generator_version: "1".into(),
        ..Default::default()
    });
    s.timebase = Timebase::Beats;
    s.loop_beats = Some(loop_beats);
    s
}

const RED: Color = Color::rgb(255, 0, 0);
const ORANGE: Color = Color::rgb(255, 60, 0);
const MAGENTA: Color = Color::rgb(255, 0, 180);
const BLUE: Color = Color::rgb(0, 40, 255);
const CYAN: Color = Color::rgb(0, 220, 255);
const GREEN: Color = Color::rgb(0, 255, 60);
const PURPLE: Color = Color::rgb(140, 0, 255);

/// Build an autoloop by name (unknown names → "dynamic").
pub fn autoloop(name: &str) -> Show {
    match name {
        "upbeat" => {
            // 8 bars: alternating colour chase on wedges, beat pulse on bars, colours change each 2 bars
            let mut s = base("upbeat", 32.0);
            let pal = [[MAGENTA, CYAN], [ORANGE, BLUE], [GREEN, PURPLE], [RED, CYAN]];
            let mut w = vec![];
            let mut b = vec![];
            for (i, p) in pal.iter().enumerate() {
                let t = i as f64 * 8.0;
                w.push(cue(t, t + 8.0, p[0], Some(Effect::Alternate { colors: p.to_vec(), every_beats: 1.0 })));
                b.push(cue(t, t + 8.0, p[1], Some(Effect::Pulse { every_beats: 1.0, decay: 0.7, min: 0.35, spread: 0.0 })));
            }
            s.tracks.push(GroupTrack { group: "wedges".into(), cues: w });
            s.tracks.push(GroupTrack { group: "bars".into(), cues: b });
            s
        }
        "smooth" => {
            // slow rainbow wash, 16 bars per cycle, gentle breathing on bars
            let mut s = base("smooth", 64.0);
            let mut c = cue(0.0, 64.0, BLUE, Some(Effect::Rainbow { cycle_beats: 64.0, spread: 0.05 }));
            c.intensity = 0.95;
            s.tracks.push(GroupTrack { group: "all".into(), cues: vec![c] });
            s.tracks.push(GroupTrack {
                group: "bars".into(),
                cues: vec![cue(0.0, 64.0, PURPLE, Some(Effect::Pulse { every_beats: 4.0, decay: 1.0, min: 0.45, spread: 0.1 }))],
            });
            s
        }
        "random" => {
            let mut s = base("random", 16.0);
            let pal = [RED, BLUE, MAGENTA, GREEN];
            let mut w = vec![];
            for (i, c) in pal.iter().enumerate() {
                let t = i as f64 * 4.0;
                w.push(cue(t, t + 4.0, *c, Some(Effect::Sparkle { every_beats: 0.5, density: 0.65 })));
            }
            s.tracks.push(GroupTrack { group: "all".into(), cues: w });
            s
        }
        _ => {
            // "dynamic": running chase on wedges (one step per beat), bar chase opposite colour
            let mut s = base("dynamic", 16.0);
            let pal = [[ORANGE, BLUE], [MAGENTA, GREEN]];
            let mut w = vec![];
            let mut b = vec![];
            for (i, p) in pal.iter().enumerate() {
                let t = i as f64 * 8.0;
                w.push(cue(t, t + 8.0, p[0], Some(Effect::Chase { colors: p.to_vec(), step_beats: 1.0, spread: 1.0, direction: Direction::Forward, fade: 0.3 })));
                b.push(cue(t, t + 8.0, p[1], Some(Effect::Run { step_beats: 0.5, direction: Direction::PingPong, tail: 1.5, floor: 0.28 })));
            }
            s.tracks.push(GroupTrack { group: "wedges".into(), cues: w });
            s.tracks.push(GroupTrack { group: "bars".into(), cues: b });
            s
        }
    }
}
