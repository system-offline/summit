//! Lab: where the flash limit holds a show back, and what the show asks for there. Per section over the given share:
//! the cues that play (effect, group, seconds) and how often each fixture's level rises in a second.
//! `limited <venue.json> <share> <show.json>… [--remake <analysis folder>]`. Nothing is written or sent.
use std::collections::BTreeMap;
use std::sync::Arc;

use perform_lighting::render::{pad2, DeckShow};
use perform_lighting::show::Show;
use perform_lighting::venue::Venue;
use perform_lighting::{DeckInput, MixInput, Renderer, Settings};

fn main() {
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    let remake = a.iter().position(|x| x == "--remake").map(|i| a.drain(i..).nth(1).expect("folder"));
    let venue = Venue::from_json(&std::fs::read_to_string(&a[0]).expect("venue")).expect("venue json");
    let share: f64 = a[1].parse().expect("share");
    for path in &a[2..] {
        let name = std::path::Path::new(path).file_stem().unwrap().to_string_lossy().to_string();
        let mut show = Show::from_json(&std::fs::read_to_string(path).expect("show")).expect("show json");
        if let Some(dir) = &remake {
            let an = serde_json::from_str(&std::fs::read_to_string(format!("{dir}/{name}.json")).expect("analysis")).expect("analysis json");
            show = perform_lighting::generate::generate(&an, &serde_json::to_value(&show).unwrap()["params"].to_string());
        }
        let mut r = Renderer::new(venue.clone());
        r.decks[0] = Some(DeckShow { show: Arc::new(r.prepare(show.clone())), gen: Some(1) });
        let s = Settings { autoloop: None, ..Default::default() };
        let mut held = vec![(0usize, 0usize); show.sections.len()];
        let mut at: Vec<Vec<f64>> = vec![vec![]; show.sections.len()];
        for k in 0..(show.meta.duration_ms * 0.044) as usize {
            let t = k as f64 / 44.0;
            let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: t, rate: 1.0, volume: 1.0, bpm: show.meta.bpm, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
            r.render(&MixInput { decks: pad2([d, DeckInput::default()]), crossfader: 0.5, published_at: 0.0 }, t, &s);
            let Some(i) = show.sections.iter().position(|x| (show.to_ms(x.start)..show.to_ms(x.end)).contains(&(t * 1000.0))) else { continue };
            held[i].0 += 1;
            if r.flash.status().limiting {
                held[i].1 += 1;
                at[i].push(t * 1000.0);
            }
        }
        for (i, sec) in show.sections.iter().enumerate() {
            if (held[i].1 as f64) < share * held[i].0 as f64 || held[i].0 == 0 || format!("{:?}", sec.kind) == "Build" {
                continue;
            }
            let mut by: BTreeMap<String, usize> = BTreeMap::new();
            for &t in &at[i] {
                for g in &show.tracks {
                    for c in g.cues.iter().filter(|c| (show.to_ms(c.start)..show.to_ms(c.end)).contains(&t)) {
                        let mut e = c.effect.as_ref().map(|e| serde_json::to_value(e).unwrap()).unwrap_or_default();
                        if let Some(o) = e.as_object_mut() {
                            o.retain(|k, v| !matches!(k.as_str(), "colors" | "events" | "steps" | "origin" | "span_beats") || (k == "steps" && !v.as_array().unwrap().is_empty()));
                            if let Some(s) = o.get_mut("steps") {
                                *s = serde_json::json!("…");
                            }
                        }
                        let e = e.to_string();
                        *by.entry(format!("{}{} {}", g.group, if c.strobe.is_some() { " STROBE" } else { "" }, &e[..e.len().min(230)])).or_default() += 1;
                    }
                }
            }
            println!("{name} {} {:.0} % of {:.0} s, {:.0} BPM", sec.label, 100.0 * held[i].1 as f64 / held[i].0 as f64, held[i].0 as f64 / 44.0, show.meta.bpm);
            let mut v: Vec<_> = by.into_iter().collect();
            v.sort_by_key(|x| std::cmp::Reverse(x.1));
            for (e, n) in v.iter().take(7) {
                println!("    {:5.1} s  {e}", *n as f64 / 44.0);
            }
        }
    }
}
