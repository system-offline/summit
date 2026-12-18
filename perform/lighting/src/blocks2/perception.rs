//! "Perception test" (B2-19 Simultaneous Contrast, B2-20 Afterimage, B2-18 white match): a timed cue
//! stack the Lighting screen runs on the rig so the user can judge in the room, in a few minutes,
//! whether these eye-made effects are strong enough at club scale. It is built here (not stored in
//! the user's scene list) and sent straight to the live engine (`LiveCmd::StackLoad`).

use crate::scene::{CueStack, Follow, Scene, SceneLayer, StackStep};
use crate::show::Color;

pub const STACK_ID: &str = "perception-test";

/// What the test covers.
pub const TESTS: &[&str] = &["afterimage", "contrast", "white", "all"];

struct Step {
    name: &'static str,
    layers: Vec<SceneLayer>,
    fade_ms: f32,
    hold_ms: f32,
}

fn layer(group: &str, color: Color, intensity: f32) -> SceneLayer {
    SceneLayer { group: group.into(), color, intensity, strobe: None, effect: None }
}

fn afterimage() -> Vec<Step> {
    vec![
        Step { name: "Afterimage 1 · stare at the red room (30 s)", layers: vec![layer("all", Color::rgb(255, 0, 0), 0.9)], fade_ms: 2000.0, hold_ms: 30_000.0 },
        Step {
            name: "Afterimage 1 · white now: do the walls look cyan?",
            layers: vec![layer("all", Color::rgb(210, 210, 210), 0.55)],
            fade_ms: 0.0,
            hold_ms: 10_000.0,
        },
        Step { name: "Afterimage 2 · stare at the blue room (30 s)", layers: vec![layer("all", Color::rgb(0, 30, 255), 0.9)], fade_ms: 2000.0, hold_ms: 30_000.0 },
        Step {
            name: "Afterimage 2 · dark grey now: does it look yellow?",
            layers: vec![layer("all", Color::rgb(210, 210, 210), 0.25)],
            fade_ms: 0.0,
            hold_ms: 10_000.0,
        },
    ]
}

fn contrast() -> Vec<Step> {
    let grey = Color::rgb(200, 200, 200);
    let s = |name, walls: Color| Step { name, layers: vec![layer("wedges", walls, 0.9), layer("bars", grey, 0.4)], fade_ms: 3000.0, hold_ms: 12_000.0 };
    vec![
        Step { name: "Contrast · the bars alone: their real colour (grey)", layers: vec![layer("bars", grey, 0.4)], fade_ms: 2000.0, hold_ms: 8000.0 },
        s("Contrast · orange walls: do the bars look blue?", Color::rgb(255, 90, 0)),
        s("Contrast · teal walls: do the bars look pink?", Color::rgb(0, 220, 170)),
        s("Contrast · magenta walls: do the bars look green?", Color::rgb(255, 0, 180)),
        s("Contrast · blue walls: do the bars look amber?", Color::rgb(0, 40, 255)),
    ]
}

fn white() -> Vec<Step> {
    let w = Color { r: 0, g: 0, b: 0, w: 255, a: 0, uv: 0 };
    vec![
        Step {
            name: "White match · wedges (white LED) vs bars (RGB): same white?",
            layers: vec![layer("wedges", w, 0.6), layer("bars", w, 0.6)],
            fade_ms: 1500.0,
            hold_ms: 12_000.0,
        },
        Step {
            name: "Low level · 5 % on everything: smooth or stepping?",
            layers: vec![layer("wedges", Color::rgb(255, 140, 60), 0.05), layer("bars", Color::rgb(255, 140, 60), 0.05)],
            fade_ms: 8000.0,
            hold_ms: 12_000.0,
        },
    ]
}

/// The stack and its scenes (step order) for `test` ("afterimage", "contrast", "white", "all").
pub fn stack(test: &str) -> (CueStack, Vec<Option<Scene>>) {
    let steps: Vec<Step> = match test {
        "afterimage" => afterimage(),
        "contrast" => contrast(),
        "white" => white(),
        _ => afterimage().into_iter().chain(contrast()).chain(white()).collect(),
    };
    let n = steps.len();
    let mut scenes = vec![];
    let mut out = vec![];
    for (i, s) in steps.into_iter().enumerate() {
        let id = format!("{STACK_ID}-{i}");
        scenes.push(Some(Scene::new(&id, s.name, s.layers)));
        out.push(StackStep {
            scene: id,
            fade_ms: s.fade_ms,
            fade_beats: 0.0,
            // the last step holds until the user stops the test
            follow: if i + 1 < n { Follow::AfterMs { ms: s.hold_ms } } else { Follow::Manual },
            label: s.name.into(),
        });
    }
    (CueStack { id: STACK_ID.into(), name: "Perception test".into(), steps: out, looped: false, created: 0, modified: 0 }, scenes)
}

/// Total running time (ms) of a test, for the UI's progress.
pub fn duration_ms(test: &str) -> f32 {
    let (st, _) = stack(test);
    st.steps.iter().map(|s| s.fade_ms + if let Follow::AfterMs { ms } = s.follow { ms } else { 12_000.0 }).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stacks_are_timed_and_complete() {
        for t in TESTS {
            let (st, scenes) = stack(t);
            assert_eq!(st.steps.len(), scenes.len());
            assert!(scenes.iter().all(|s| s.is_some()));
            assert!(matches!(st.steps.last().unwrap().follow, Follow::Manual));
            assert!(st.steps[..st.steps.len() - 1].iter().all(|s| matches!(s.follow, Follow::AfterMs { .. })));
        }
        // afterimage adaptation ≥ 20 s of unchanging colour, release ≥ 4 s
        let (st, _) = stack("afterimage");
        assert!(matches!(st.steps[0].follow, Follow::AfterMs { ms } if ms >= 20_000.0));
        assert!(matches!(st.steps[1].follow, Follow::AfterMs { ms } if ms >= 4_000.0));
        assert!(duration_ms("all") > 150_000.0);
    }
}
