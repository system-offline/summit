//! [mixlight] A whole transition through the real renderer, for looking at: A in its drop, a
//! 4-beat drum loop on deck 3, B blended in without lows, the bass swap on B's drop, A faded out,
//! the loop cut. Two saved shows + the autoloop on the loop deck. Nothing is sent anywhere.
//!
//! `mix_demo <showA.json> <showB.json> <venue> <outdir> [fps=24]`
//! writes `<outdir>/frames.json` (for `Summit --viz-show`) and `<outdir>/mix.csv` (per frame:
//! lead, roles, weights, share, the controls).
use std::io::Write;
use std::sync::Arc;

use perform_lighting::render::DeckShow;
use perform_lighting::show::{Look, SectionKind, Show};
use perform_lighting::venue::Venue;
use perform_lighting::{DeckInput, MixInput, Renderer, Settings};
use serde_json::json;

fn drop_ms(s: &Show, nth: usize) -> f64 {
    let drops: Vec<_> = s.sections.iter().filter(|x| x.kind == SectionKind::Drop).collect();
    s.to_ms(drops.get(nth).or(drops.last()).expect("a drop section").start)
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 5 {
        eprintln!("mix_demo <showA.json> <showB.json> <venue> <outdir> [fps]");
        std::process::exit(2);
    }
    let load = |p: &str| Show::from_json(&std::fs::read_to_string(p).expect("show")).expect("show json");
    let (sa, sb) = (load(&a[1]), load(&a[2]));
    let venue = Venue::load(&a[3]).expect("venue");
    let fps: f64 = a.get(5).and_then(|x| x.parse().ok()).unwrap_or(24.0);
    let bpm = sa.meta.bpm;
    let beat_s = 60.0 / bpm;
    let rate_b = bpm / sb.meta.bpm;
    let mut r = Renderer::new(venue.clone());
    r.decks[0] = Some(DeckShow { show: Arc::new(r.prepare(sa.clone())), gen: Some(1) });
    r.decks[1] = Some(DeckShow { show: Arc::new(r.prepare(sb.clone())), gen: Some(1) });
    let set = Settings::default();
    // mix beats: A plays from its (last) drop; B's first drop lands on beat 48
    let a0 = drop_ms(&sa, 1) / 1000.0;
    let b_drop = drop_ms(&sb, 0) / 1000.0;
    let total = 72.0;
    let ramp = |b: f64, from: f64, to: f64| ((b - from) / (to - from)).clamp(0.0, 1.0);
    std::fs::create_dir_all(&a[4]).expect("outdir");
    let mut csv = std::fs::File::create(format!("{}/mix.csv", a[4])).unwrap();
    writeln!(csv, "beat,lead,second,pending,share,w1,w2,w3,role1,role2,role3,fader1,fader2,fader3,low1,low2,light").unwrap();
    let mut frames = vec![];
    let mut cells: Vec<Look> = vec![];
    let has_px = venue.fixtures.iter().any(|f| f.cells > 1);
    let n = (total * beat_s * fps) as usize;
    for k in 0..n {
        let t = k as f64 / fps;
        let b = t / beat_s;
        let deck = |pos: f64, rate: f64, bpm: f64, playing: bool| DeckInput { loaded: true, load_gen: 1, playing, position: pos, rate, volume: 1.0, bpm, beat_offset: 0.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
        let mut da = deck(a0 + t, 1.0, bpm, true);
        let mut db = deck(b_drop + (b - 48.0) * beat_s * rate_b, rate_b, sb.meta.bpm, b >= 16.0);
        // deck 3: a drum loop file in a 4-beat loop (no show: the autoloop)
        let mut dc = deck((b % 4.0) * beat_s, 1.0, bpm, b >= 8.0 && b < 64.0);
        dc.loop_start = 0.0;
        dc.loop_end = 4.0 * beat_s;
        dc.volume = 0.85 * ramp(b, 8.0, 12.0);
        db.volume = ramp(b, 16.0, 24.0);
        let swapped = b >= 48.0;
        da.mix.eq[0] = if swapped { 0.0 } else { 1.0 };
        db.mix.eq[0] = if swapped { 1.0 } else { 0.0 };
        da.volume = 1.0 - ramp(b, 52.0, 60.0);
        let inp = MixInput { decks: std::array::from_fn(|i| [da, db, dc].get(i).copied().unwrap_or_default()), crossfader: 0.5, published_at: 0.0 };
        r.render(&inp, t, &set);
        let m = r.mix;
        let light: f32 = r.looks.iter().map(|l| l.intensity).sum::<f32>() / r.looks.len().max(1) as f32;
        writeln!(
            csv,
            "{b:.3},{},{},{},{:.3},{:.3},{:.3},{:.3},{},{},{},{:.3},{:.3},{:.3},{},{},{light:.3}",
            m.lead + 1,
            m.second + 1,
            m.pending + 1,
            m.share,
            m.w[0],
            m.w[1],
            m.w[2],
            m.roles[0] as u8,
            m.roles[1] as u8,
            m.roles[2] as u8,
            da.volume,
            db.volume,
            dc.volume,
            da.mix.eq[0],
            db.mix.eq[0]
        )
        .unwrap();
        r.px.cells_into(&r.venue, &r.looks, &mut cells);
        let looks: Vec<_> = r.looks.iter().map(|l| json!([l.color[0], l.color[1], l.color[2], l.color[3], l.color[4], l.color[5], l.intensity])).collect();
        let cl: Vec<_> = if has_px { cells.iter().map(|l| json!([l.color[0], l.color[1], l.color[2], l.intensity])).collect() } else { vec![] };
        let who = |d: i8| if d < 0 { "-".to_string() } else { ["A", "B", "C", "D"][d as usize].to_string() };
        frames.push(json!({"name": format!("f{k:04}"), "beat": b, "t_ms": t * 1000.0, "why": format!("beat {b:.1}: lead {} · blend {} {:.0}%", who(m.lead), who(m.second), m.share * 200.0), "looks": looks, "cells": cl}));
    }
    let doc = json!({"track": sa.meta.track_id, "title": "mix demo", "bpm": bpm, "venue": venue.name,
        "fixtures": venue.fixtures.iter().map(|f| f.id).collect::<Vec<_>>(),
        "cells": venue.fixtures.iter().map(|f| f.cells.max(1)).collect::<Vec<_>>(), "frames": frames});
    std::fs::write(format!("{}/frames.json", a[4]), serde_json::to_string(&doc).unwrap()).unwrap();
    eprintln!("{n} frames ({total} beats at {bpm} BPM, {fps} fps) on {} → {}", venue.name, a[4]);
}
