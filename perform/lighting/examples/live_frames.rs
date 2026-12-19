//! [spatial] A show through the live renderer, sampled for the 3D stage (`Summit --viz-show`): the same
//! `Renderer::render` + `RenderPx::cells_into` the lighting thread publishes to `pe_light_cells`, so the
//! frames include per-cell (pixel bar) colours. Nothing is sent anywhere: rendered in memory.
//!
//! `live_frames <show.json> <venue name> <out.json> <from:to:step beats>`
use std::sync::Arc;

use perform_lighting::render::DeckShow;
use perform_lighting::show::{Look, Show};
use perform_lighting::venue::Venue;
use perform_lighting::{DeckInput, MixInput, Renderer, Settings};
use serde_json::json;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 5 {
        eprintln!("live_frames <show.json> <venue> <out.json> <from:to:step>");
        std::process::exit(2);
    }
    let show = Show::from_json(&std::fs::read_to_string(&a[1]).expect("show")).expect("show json");
    // "MAIN (pixel bars)" is derived from MAIN on first use (in SUMMIT_LIGHTING_DIR), as the app does
    let venue = Venue::load(&a[2]).or_else(|e| if a[2] == perform_lighting::pixels::venue::PIXEL_VENUE { perform_lighting::pixels::venue::ensure_pixel_venue() } else { Err(e) }).expect("venue");
    let r: Vec<f64> = a[4].split(':').map(|x| x.parse().expect("beats")).collect();
    let (b0, b1, step) = (r[0], r[1], r[2]);
    let mut rd = Renderer::new(venue.clone());
    let ps = Arc::new(rd.prepare(show.clone()));
    rd.decks[0] = Some(DeckShow { show: ps, gen: Some(1) });
    let set = Settings { autoloop: None, ..Default::default() };
    let bpm = show.meta.bpm;
    let mut frames = vec![];
    let mut cells: Vec<Look> = vec![];
    let mut k = 0;
    let mut b = b0;
    while b <= b1 + 1e-9 {
        let t = show.to_ms(b) / 1000.0;
        let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: t, rate: 1.0, volume: 1.0, bpm, beat_offset: 0.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
        rd.render(&MixInput { decks: perform_lighting::render::pad2([d, DeckInput::default()]), crossfader: 0.5, published_at: t }, t, &set);
        rd.px.cells_into(&rd.venue, &rd.looks, &mut cells);
        let has_px = venue.fixtures.iter().any(|f| f.cells > 1);
        let looks: Vec<_> = rd.looks.iter().map(|l| json!([l.color[0], l.color[1], l.color[2], l.color[3], l.color[4], l.color[5], l.intensity])).collect();
        let cl: Vec<_> = if has_px { cells.iter().map(|l| json!([l.color[0], l.color[1], l.color[2], l.intensity])).collect() } else { vec![] };
        frames.push(json!({"name": format!("f{k:03}"), "beat": b, "t_ms": t * 1000.0, "why": format!("beat {b:.3}"), "looks": looks, "cells": cl}));
        k += 1;
        b += step;
    }
    let doc = json!({"track": show.meta.track_id, "title": show.meta.title, "bpm": bpm, "venue": venue.name,
        "fixtures": venue.fixtures.iter().map(|f| f.id).collect::<Vec<_>>(),
        "cells": venue.fixtures.iter().map(|f| f.cells.max(1)).collect::<Vec<_>>(), "frames": frames});
    std::fs::write(&a[3], serde_json::to_string(&doc).unwrap()).unwrap();
    eprintln!("{} frames on {} → {}", k, venue.name, a[3]);
}
