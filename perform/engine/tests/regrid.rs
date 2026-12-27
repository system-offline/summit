//! [cuesgrid] A grid edit reaches a deck that already has the track: new grids for the same load
//! (`Msg::Grids` / `Engine::set_grids` with the current gen) replace the beat grid in place — no
//! reload, the playhead keeps going, play state, cues and loops stay; quantize, beat jumps and loops
//! use the new grid from the next command. A stale gen (another track by now) is ignored.

mod common;
use std::sync::Arc;

use common::*;
use perform_engine::core::Msg;
use perform_engine::grid::{GridSet, GridSpec, GridsSpec};
use perform_engine::Command;

fn grid(bpm: f64, first_beat: f64) -> Arc<GridSet> {
    let s = GridSpec { bpm, first_beat, beats_per_bar: 4, markers: vec![], confidence: Some(1.0), source: Some("user".into()) };
    Arc::new(GridSet::from_spec(&GridsSpec { static_: Some(s), dynamic: None, mode: None }, SR))
}

/// Phase of `t` on a grid (bpm, first beat) in [0, 1).
fn phase(t: f64, bpm: f64, first: f64) -> f64 {
    ((t - first) * bpm / 60.0).rem_euclid(1.0)
}

#[test]
fn a_grid_edit_replaces_the_loaded_decks_grid_without_a_reload() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, clicks(128.0, 0.25, 40.0), Some(128.0));
    h.send(Msg::Grids { deck: 0, gen: 1, grids: grid(128.0, 0.25) }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut core, secs(3.0));
    let a = snap(&mut h).decks[0];
    assert!(a.running && a.loaded);
    assert!((a.bpm - 128.0).abs() < 1e-9 && (a.beat_offset - 0.25).abs() < 1e-6, "{} {}", a.bpm, a.beat_offset);
    let beat_a = a.beat;

    // the user nudges the grid 20 ms later: same load, new grid
    h.send(Msg::Grids { deck: 0, gen: 1, grids: grid(128.0, 0.27) }).unwrap();
    render(&mut core, secs(0.5));
    let b = snap(&mut h).decks[0];
    assert!(b.running, "still playing");
    assert_eq!(b.gen, a.gen, "no reload");
    // the playhead just kept going (0.5 s later), no jump
    assert!((b.position - a.position - 0.5).abs() < 0.02, "position {} → {}", a.position, b.position);
    assert!((b.beat_offset - 0.27).abs() < 1e-6, "beat offset {}", b.beat_offset);
    // the beat number at the playhead follows the new grid: 20 ms = 0.043 beat behind where the old one would be
    let expect = (b.position - 0.27) * 128.0 / 60.0;
    assert!((b.beat - expect).abs() < 0.02, "beat {} vs {expect} (before {beat_a})", b.beat);
    assert!((phase(b.position, 128.0, 0.27) - (b.beat.rem_euclid(1.0))).abs() < 0.02);

    // a BPM edit: tempo and phase from the new grid, still the same load and playing
    h.send(Msg::Grids { deck: 0, gen: 1, grids: grid(127.5, 0.27) }).unwrap();
    render(&mut core, secs(0.2));
    let c = snap(&mut h).decks[0];
    assert!(c.running && c.gen == a.gen);
    assert!((c.bpm - 127.5).abs() < 1e-9, "bpm {}", c.bpm);

    // a beat loop now starts on the edited grid's beats (with Quantize on; without, where it is pressed)
    h.command(Command::Quantize { deck: 0, on: true }).unwrap();
    h.command(Command::Loop { deck: 0, beats: 4.0 }).unwrap();
    render(&mut core, secs(0.05));
    let d = snap(&mut h).decks[0];
    assert!(d.loop_end > d.loop_start, "loop set");
    assert!(phase(d.loop_start, 127.5, 0.27).min(1.0 - phase(d.loop_start, 127.5, 0.27)) < 0.01, "loop in on a beat of the new grid: {}", d.loop_start);
    assert!(((d.loop_end - d.loop_start) - 4.0 * 60.0 / 127.5).abs() < 0.002, "4 beats of the new tempo");

    // grids for an older load (another track by now) don't touch this one
    h.send(Msg::Grids { deck: 0, gen: 99, grids: grid(100.0, 0.0) }).unwrap();
    render(&mut core, secs(0.1));
    let e = snap(&mut h).decks[0];
    assert!((e.bpm - 127.5).abs() < 1e-9 && (e.beat_offset - 0.27).abs() < 1e-6);
}
