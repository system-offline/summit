//! Generate an EDL for a stored show (read-only on ~/summit/data/lighting).
//!
//!   cargo run -p summit_director --example direct -- --track <id> [--style festival|club|architectural|hype]
//!       [--seed N] [--cut full|30|60] [--no-overlays] [--out file.json] [--vectors file.json] [--list]
//!
//! `--show`, `--analysis`, `--venue` take explicit JSON paths instead of the track id.

use perform_lighting::analysis::Analysis;
use perform_lighting::{Show, Venue};
use summit_director::{direct_show, Cut, Options};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let get = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let dir = perform_lighting::data_dir();
    let track = get("--track");
    let show_path = get("--show").or_else(|| track.as_ref().map(|t| dir.join("shows").join(format!("{t}.json")).to_string_lossy().to_string())).expect("--track or --show");
    let analysis_path = get("--analysis").or_else(|| track.as_ref().map(|t| dir.join("analysis").join(format!("{t}.json")).to_string_lossy().to_string()));
    let venue_path = get("--venue").unwrap_or_else(|| dir.join("venues").join("MAIN.json").to_string_lossy().to_string());
    let show = Show::from_json(&std::fs::read_to_string(&show_path).expect("show file")).expect("show json");
    let venue = Venue::from_json(&std::fs::read_to_string(&venue_path).expect("venue file")).expect("venue json");
    let analysis: Option<Analysis> = analysis_path.and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| serde_json::from_str(&s).ok());
    let cut = match get("--cut").as_deref() {
        None | Some("full") => Cut::Full,
        Some(s) => Cut::Highlight { seconds: s.parse().expect("--cut full|<seconds>") },
    };
    let opts = Options { style: get("--style").unwrap_or_else(|| "festival".into()), seed: get("--seed").and_then(|s| s.parse().ok()).unwrap_or(1), cut, overlays: !args.iter().any(|a| a == "--no-overlays"), aspect: 16.0 / 9.0 };
    let t0 = std::time::Instant::now();
    let edl = direct_show(&show, &venue, analysis.as_ref(), &opts);
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    let problems = edl.validate();
    eprintln!(
        "{} · {} · {} · {:.1} s · {} shots · {} overlays · directed in {ms:.0} ms · {}",
        edl.track.title,
        edl.generator.style,
        edl.generator.cut,
        edl.program.duration_ms / 1000.0,
        edl.shots.len(),
        edl.overlays.len(),
        if problems.is_empty() { "valid".to_string() } else { format!("INVALID: {problems:?}") }
    );
    for n in &edl.notes {
        eprintln!("  note: {n}");
    }
    if args.iter().any(|a| a == "--list") {
        for s in &edl.shots {
            eprintln!("{:>4} {:>8.2}s {:>6.2}s  {:<17} {:<10} {:?}  {}", s.id, s.out_start_ms / 1000.0, s.duration_ms() / 1000.0, s.name, s.section, s.transition_in.kind, s.why);
        }
    }
    if let Some(p) = get("--vectors") {
        // reference camera samples for the renderer's port of the evaluator
        let mut rows = Vec::new();
        for s in &edl.shots {
            for i in 0..=8 {
                let t = s.out_start_ms + s.duration_ms() * i as f64 / 8.0;
                let c = s.camera_at(t);
                rows.push(serde_json::json!({"shot": s.id, "t_ms": t, "pos": c.pos, "look_at": c.look_at, "focal_mm": c.focal_mm, "aperture": c.aperture, "focus_m": c.focus_m, "roll_deg": c.roll_deg, "show_ms": s.show_ms_at(t)}));
            }
        }
        std::fs::write(&p, serde_json::to_string(&rows).unwrap()).expect("write vectors");
    }
    let json = edl.to_json();
    match get("--out") {
        Some(p) => std::fs::write(&p, json).expect("write edl"),
        None => println!("{json}"),
    }
}
