//! [spatial] Frames of every wedge sweep family on a venue, for the 3D stage's offline snapshots
//! (`Summit --viz-show <frames.json> <outdir>`) and for clips (one frame every `step` beats).
//! Also prints an ASCII strip of each family (10 wedges, one row per step) and the generation
//! time of the spatial ideas on a set of analyses. Nothing is sent anywhere.
//!
//! `spatial_frames <venue> <out.json> [family|all] [beats] [step] [analysis dir]`
use perform_lighting::render::PreparedShow;
use perform_lighting::show::{Color, Cue, Effect, GroupTrack, Look, Show, ShowMeta, Timebase};
use perform_lighting::spatial::{Family, SweepFx};
use perform_lighting::venue::Venue;
use serde_json::json;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 3 {
        eprintln!("spatial_frames <venue> <out.json> [family|all] [beats] [step] [analysis dir]");
        std::process::exit(2);
    }
    // `spatial_frames <venue> <out show.json> gen <analysis.json> <idea,idea…> [style]`: a generated show with the
    // spatial ideas asked for (then `show_frames` / `--viz-show` it)
    if a.get(3).map(|s| s.as_str()) == Some("gen") {
        let an: perform_lighting::analysis::Analysis = serde_json::from_str(&std::fs::read_to_string(&a[4]).expect("analysis")).expect("analysis json");
        let mut p = perform_lighting::generate::GenParams::preset(a.get(6).map(|s| s.as_str()).unwrap_or("club"));
        p.ideas = perform_lighting::ideas::IdeaParams::auto();
        p.ideas.with = a[5].split(',').map(String::from).collect();
        let show = perform_lighting::generate::generate_with(&an, &p);
        for s in &show.sections {
            println!("{:>6.1}–{:<6.1} {:<8} {}", s.start, s.end, s.label, s.why);
        }
        std::fs::write(&a[2], serde_json::to_string(&show).unwrap()).unwrap();
        return;
    }
    let venue = Venue::load(&a[1]).expect("venue");
    let only = a.get(3).cloned().unwrap_or("all".into());
    let beats: f64 = a.get(4).and_then(|s| s.parse().ok()).unwrap_or(8.0);
    let step: f64 = a.get(5).and_then(|s| s.parse().ok()).unwrap_or(0.125);
    let bpm = 126.0;
    let mut frames = vec![];
    for fam in Family::ALL {
        if only != "all" && only != fam.id() {
            continue;
        }
        let mut fx = SweepFx::preset(fam);
        // two scheme colours (Blood red focus / Deep congo: head + the answer on alternate sweeps)
        fx.colors = vec![Color::rgb(255, 0, 0), Color::rgb(40, 0, 255)];
        if matches!(fam, Family::PairsIn | Family::PairsOut) {
            fx.tail = 1.5;
        }
        let len = beats.max(16.0);
        let cue = Cue { start: 0.0, end: len, color: Color::rgb(255, 0, 0), intensity: 1.0, effect: Some(Effect::Sweep(fx.clone())), ..Default::default() };
        let mut show = Show::new(ShowMeta { bpm, beats_per_bar: 4, title: Some(format!("sweep {}", fam.id())), ..Default::default() });
        show.timebase = Timebase::Beats;
        show.tracks.push(GroupTrack { group: "wedges".into(), cues: vec![cue] });
        let ps = PreparedShow::new(show.clone(), &venue);
        let mut out = vec![Look::DARK; venue.fixtures.len()];
        let wedges: Vec<usize> = venue.fixtures.iter().enumerate().filter(|(_, f)| f.kind == "wedge").map(|(i, _)| i).collect();
        println!("\n{} ({}): {}", fam.id(), fam.name().0, serde_json::to_string(&fx).unwrap());
        let n = (beats / step).round() as usize;
        for k in 0..n {
            let b = k as f64 * step;
            let t = show.to_ms(b);
            ps.eval(t, ps.compiled.beat_at(t), &mut out);
            if (b * 8.0).fract().abs() < 1e-6 && k % ((0.25 / step).round().max(1.0) as usize) == 0 {
                let row: String = wedges.iter().map(|&i| {
                    let l = out[i].intensity;
                    let blue = out[i].color[2] > out[i].color[0];
                    match (l, blue) {
                        (l, _) if l < 0.05 => '.',
                        (l, false) if l > 0.9 => 'R',
                        (_, false) => 'r',
                        (l, true) if l > 0.9 => 'B',
                        _ => 'b',
                    }
                }).collect();
                println!("  {b:5.2}  {row}");
            }
            let looks: Vec<_> = out.iter().map(|l| json!([l.color[0], l.color[1], l.color[2], l.color[3], l.color[4], l.color[5], l.intensity])).collect();
            frames.push(json!({"name": format!("{}-{:03}", fam.id(), k), "beat": b, "t_ms": t, "why": format!("{} · beat {:.3}", fam.name().0, b), "looks": looks}));
        }
    }
    let doc = json!({"track": "spatial", "title": "spatial families", "bpm": bpm, "venue": venue.name, "fixtures": venue.fixtures.iter().map(|f| f.id).collect::<Vec<_>>(), "frames": frames});
    std::fs::write(&a[2], serde_json::to_string(&doc).unwrap()).unwrap();
    eprintln!("{} frames → {}", frames.len(), a[2]);
    // generation time with the spatial ideas asked for, over a directory of analyses
    if let Some(dir) = a.get(6) {
        let mut ts = vec![];
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let Ok(s) = std::fs::read_to_string(e.path()) else { continue };
            let Ok(an) = serde_json::from_str::<perform_lighting::analysis::Analysis>(&s) else { continue };
            for with in [vec!["pair_sweeps", "pixel_sweeps"], vec!["pair_sweeps", "pixel_waterfall"], vec!["pixel_glitter"]] {
                let mut p = perform_lighting::generate::GenParams::preset("club");
                p.ideas = perform_lighting::ideas::IdeaParams::auto();
                p.ideas.with = with.iter().map(|s| s.to_string()).collect();
                let t = std::time::Instant::now();
                let _ = perform_lighting::generate::generate_with(&an, &p);
                ts.push(t.elapsed().as_secs_f64() * 1000.0);
            }
        }
        ts.sort_by(|x, y| x.total_cmp(y));
        if !ts.is_empty() {
            eprintln!("generation with spatial ideas: {} runs, median {:.2} ms, p95 {:.2} ms, max {:.2} ms", ts.len(), ts[ts.len() / 2], ts[ts.len() * 95 / 100], ts[ts.len() - 1]);
        }
    }
}
