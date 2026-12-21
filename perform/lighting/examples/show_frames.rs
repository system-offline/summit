//! Sample a show on a venue at telling moments (inside each block span, mid-section), for the
//! visualizer's offline snapshots (`Summit --viz-show <frames.json> <outdir>`, VizShowSource).
//! Nothing is sent anywhere: the show is evaluated in memory.
//!
//! `show_frames <show.json> <venue name> <out.json> [max frames] [block,block… only]`
use perform_lighting::render::PreparedShow;
use perform_lighting::show::{Look, Show};
use perform_lighting::venue::Venue;
use serde_json::json;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 4 {
        eprintln!("show_frames <show.json> <venue> <out.json> [max]");
        std::process::exit(2);
    }
    let show = Show::from_json(&std::fs::read_to_string(&a[1]).expect("show")).expect("show json");
    let venue = Venue::load(&a[2]).expect("venue");
    let max: usize = a.get(4).and_then(|s| s.parse().ok()).unwrap_or(24);
    let ps = PreparedShow::new(show.clone(), &venue);
    let mut moments: Vec<(String, f64, String)> = vec![];
    let only: Option<Vec<String>> = a.get(5).map(|s| s.split(',').map(String::from).collect());
    for (i, b) in show.blocks.iter().enumerate() {
        if only.as_ref().is_some_and(|o| !o.contains(&b.block)) {
            continue;
        }
        for (tag, f) in [("a", 0.3), ("b", 0.8)] {
            let beat = b.start + f * (b.end - b.start);
            moments.push((format!("{:02}-{}-{tag}", i, b.block), beat, b.why.clone()));
        }
    }
    for (i, s) in show.sections.iter().enumerate() {
        moments.push((format!("s{:02}-{}", i, s.label.replace(' ', "_").to_lowercase()), s.start + 0.5 * (s.end - s.start) + 0.1, s.why.clone()));
    }
    // SECTION_STRIP="2,1,7,3": only those sections, 4 frames half a beat apart from mid-section
    // (the motion of each look, for side-by-side comparisons)
    if let Ok(list) = std::env::var("SECTION_STRIP") {
        moments.clear();
        for (k, si) in list.split(',').filter_map(|x| x.trim().parse::<usize>().ok()).enumerate() {
            let Some(s) = show.sections.get(si) else { continue };
            let mid = (s.start + 0.5 * (s.end - s.start)).floor();
            for f in 0..4 {
                moments.push((format!("{k}-s{si:02}-{}-{f}", s.label.replace(' ', "_").to_lowercase()), mid + 0.5 * f as f64 + 0.1, s.why.clone()));
            }
        }
    }
    // AT_SECONDS="75.5,76.2": only those track times (e.g. the end of a build), for before / after comparisons
    if let Ok(list) = std::env::var("AT_SECONDS") {
        moments.clear();
        for (k, sec) in list.split(',').filter_map(|x| x.trim().parse::<f64>().ok()).enumerate() {
            moments.push((format!("t{k:02}-{sec:.1}s"), ps.compiled.beat_at(sec * 1000.0), String::new()));
        }
    }
    moments.sort_by(|x, y| x.0.cmp(&y.0).then(x.1.total_cmp(&y.1)));
    if moments.len() > max {
        let step = moments.len() as f64 / max as f64;
        moments = (0..max).map(|k| moments[(k as f64 * step) as usize].clone()).collect();
    }
    let mut out = vec![Look::DARK; venue.fixtures.len()];
    let frames: Vec<_> = moments
        .iter()
        .map(|(name, beat, why)| {
            let t = show.to_ms(*beat);
            ps.eval(t, ps.compiled.beat_at(t), &mut out);
            let looks: Vec<_> = out.iter().map(|l| json!([l.color[0], l.color[1], l.color[2], l.color[3], l.color[4], l.color[5], l.intensity])).collect();
            json!({"name": name, "beat": beat, "t_ms": t, "why": why, "looks": looks})
        })
        .collect();
    let doc = json!({"track": show.meta.track_id, "title": show.meta.title, "bpm": show.meta.bpm, "venue": venue.name,
        "fixtures": venue.fixtures.iter().map(|f| f.id).collect::<Vec<_>>(), "frames": frames});
    std::fs::write(&a[3], serde_json::to_string(&doc).unwrap()).unwrap();
    eprintln!("{} frames → {}", frames.len(), a[3]);
}
