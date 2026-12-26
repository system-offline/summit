//! Lab: how smoothly a show moves, as the lighting thread sends it (44 frames a second, flash limit included).
//! Per section: hard jumps (a wedge changing by over a third of its range in one frame, per wedge and second), and the
//! share of the time the flash limit was holding the rig back. Nothing is written or sent.
//!
//! `smoothness <show.json> <venue.json> [flash limit] [--trace from:to seconds] [--remake analysis.json]`
//! (`--remake`: the show is generated again in memory, from its own parameters and that analysis)
use std::sync::Arc;

use perform_lighting::render::{pad2, DeckShow};
use perform_lighting::show::Show;
use perform_lighting::venue::Venue;
use perform_lighting::{DeckInput, MixInput, Renderer, Settings};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut show = Show::from_json(&std::fs::read_to_string(&a[0]).expect("show")).expect("show json");
    if let Some(f) = a.iter().position(|x| x == "--remake").and_then(|i| a.get(i + 1)) {
        let an: perform_lighting::analysis::Analysis = serde_json::from_str(&std::fs::read_to_string(f).expect("analysis")).expect("analysis json");
        let params = serde_json::to_value(&show).unwrap()["params"].to_string();
        show = perform_lighting::generate::generate(&an, &params);
    }
    let venue = Venue::from_json(&std::fs::read_to_string(&a[1]).expect("venue")).expect("venue json");
    let limit: u8 = a.get(2).and_then(|x| x.parse().ok()).unwrap_or(3);
    let trace: Option<(f64, f64)> = a.iter().position(|x| x == "--trace").and_then(|i| a.get(i + 1)).and_then(|s| s.split_once(':')).map(|(x, y)| (x.parse().unwrap(), y.parse().unwrap()));
    let mut r = Renderer::new(venue.clone());
    let s = Settings { autoloop: None, flash_limit: limit, ..Default::default() };
    r.decks[0] = Some(DeckShow { show: Arc::new(r.prepare(show.clone())), gen: Some(1) });
    let wedges: Vec<usize> = (0..venue.fixtures.len()).filter(|i| venue.fixtures[*i].kind == "wedge").collect();
    let n = (show.meta.duration_ms * 0.044) as usize;
    let mut last = vec![0.0f32; wedges.len()];
    let secs: Vec<(f64, f64)> = show.sections.iter().map(|x| (show.to_ms(x.start) / 1000.0, show.to_ms(x.end) / 1000.0)).collect();
    let mut sum = vec![(0usize, 0usize, 0usize); secs.len()];
    for k in 0..n {
        let t = k as f64 / 44.0;
        let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: t, rate: 1.0, volume: 1.0, bpm: show.meta.bpm, beat_offset: show.meta.beat_offset_ms / 1000.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
        r.render(&MixInput { decks: pad2([d, DeckInput::default()]), crossfader: 0.5, published_at: t }, t, &s);
        let lv: Vec<f32> = wedges.iter().map(|&f| { let l = &r.looks[f]; l.color.iter().copied().fold(0.0, f32::max) / 255.0 * l.intensity }).collect();
        let limiting = r.flash.status().limiting;
        if let Some(i) = secs.iter().position(|(x, y)| *x <= t && t < *y) {
            sum[i].0 += 1;
            sum[i].1 += lv.iter().zip(&last).filter(|(a, b)| (*a - *b).abs() > 0.33).count();
            sum[i].2 += limiting as usize;
        }
        if trace.is_some_and(|(x, y)| x <= t && t < y) {
            println!("{t:7.2} {} {}", lv.iter().map(|x| format!("{:3}", (x * 100.0) as i32)).collect::<Vec<_>>().join(" "), if limiting { "LIMIT" } else { "" });
        }
        last = lv;
    }
    for (x, (f, j, l)) in show.sections.iter().zip(&sum) {
        let f = (*f).max(1) as f64;
        println!("{:10} jumps {:5.2}/wedge/s  limiter {:3.0} %", x.label, *j as f64 / (wedges.len() as f64 * f / 44.0), 100.0 * *l as f64 / f);
    }
}
