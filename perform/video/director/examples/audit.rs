//! Framing audit: how much of each style's screen time is a front-on, well-framed view of the rig,
//! and how much is close-ups and odd angles (read-only on ~/summit/data/lighting).
//!
//!   cargo run --release -p summit_director --example audit [-- --tracks id,id,…] [--shots]
//!
//! Every stored show that has an analysis is directed in every style and cut; each shot is sampled
//! five times and each sample classified from the camera alone (so the numbers compare across
//! revisions of the vocabulary):
//!
//! - `front`    in front of the rig within 20° of the centre line, looking within 20° of straight
//!              upstage, level horizon, 0.15–3 m high, the whole rig's width inside the frame
//! - `part`     the same view with 60–95 % of the rig's width in frame (a clean part of it)
//! - `off-axis` 20–40° off the centre line
//! - `close`    50 mm and longer, or less than 60 % of the rig's width in frame
//! - `odd`      top-down, above 3 m, from the side or along a row (more than 40° off), or tilted

use perform_lighting::analysis::Analysis;
use perform_lighting::{Show, Venue};
use summit_director::{direct_show, Cut, Options, Stage, STYLES};

const CLASSES: [&str; 5] = ["front", "part", "off-axis", "close", "odd"];

fn classify(c: &summit_director::Camera, stage: &Stage) -> usize {
    let centre = stage.center;
    let d = [c.look_at[0] - c.pos[0], c.look_at[1] - c.pos[1], c.look_at[2] - c.pos[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-6);
    let pitch = (d[1] / len).asin().to_degrees();
    let yaw = d[0].abs().atan2(-d[2]).to_degrees();
    let az = (c.pos[0] - centre[0]).abs().atan2(c.pos[2] - centre[2]).to_degrees();
    // width of the frame where the rig stands, against the rig's own width
    let dist = (c.pos[2] - centre[2]).abs().max(0.1);
    let seen = 2.0 * dist * 18.0 / c.focal_mm / (2.0 * stage.half_width);
    if c.roll_deg.abs() > 0.5 || pitch < -35.0 || pitch > 50.0 || c.pos[1] > 3.0 || yaw > 40.0 || az > 40.0 {
        4
    } else if c.focal_mm >= 50.0 || seen < 0.6 {
        3
    } else if yaw > 20.0 || az > 20.0 {
        2
    } else if seen < 0.95 {
        1
    } else {
        0
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let get = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let dir = perform_lighting::data_dir();
    let venue = Venue::from_json(&std::fs::read_to_string(dir.join("venues/MAIN.json")).expect("venue")).expect("venue json");
    let stage = Stage::from_venue(&venue);
    let mut ids: Vec<String> = match get("--tracks") {
        Some(t) => t.split(',').map(|s| s.to_string()).collect(),
        None => std::fs::read_dir(dir.join("analysis")).expect("analysis dir").flatten().filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".json").map(|s| s.to_string())).collect(),
    };
    ids.sort();
    let per_shot = args.iter().any(|a| a == "--shots");
    println!("{:<9} {:<5} {:>6} {:>6} | screen time %: {:>6} {:>6} {:>8} {:>6} {:>6} | shots %: {:>6} {:>6} {:>8} {:>6} {:>6} | median s, moving %", "style", "cut", "films", "shots", "front", "part", "off-axis", "close", "odd", "front", "part", "off-axis", "close", "odd");
    for (style, _) in STYLES {
        for (cut_name, cut) in [("full", Cut::Full), ("60", Cut::Highlight { seconds: 60.0 }), ("30", Cut::Highlight { seconds: 30.0 })] {
            let (mut time, mut count) = ([0.0f64; 5], [0usize; 5]);
            let (mut films, mut shots, mut moving, mut flagged) = (0, 0, 0, 0);
            let mut lens: Vec<f64> = Vec::new();
            let mut names: std::collections::BTreeMap<String, (usize, f64)> = Default::default();
            for id in &ids {
                let (Ok(s), Ok(a)) = (std::fs::read_to_string(dir.join(format!("shows/{id}.json"))), std::fs::read_to_string(dir.join(format!("analysis/{id}.json")))) else { continue };
                let (Ok(show), Ok(a)) = (Show::from_json(&s), serde_json::from_str::<Analysis>(&a)) else { continue };
                let edl = direct_show(&show, &venue, Some(&a), &Options { style: style.to_string(), cut, ..Options::default() });
                films += 1;
                if !edl.validate().is_empty() || edl.notes.iter().any(|n| n.contains("relaxed")) {
                    flagged += 1;
                    eprintln!("{id} {style} {cut_name}: {:?} {:?}", edl.validate(), edl.notes);
                }
                for sh in &edl.shots {
                    let secs = sh.duration_ms() / 1000.0;
                    let mut mine = [0usize; 5];
                    for i in 0..5 {
                        let k = classify(&sh.camera_at(sh.out_start_ms + sh.duration_ms() * (i as f64 + 0.5) / 5.0), &stage);
                        time[k] += secs / 5.0;
                        mine[k] += 1;
                    }
                    let k = (0..5).max_by_key(|k| (mine[*k], *k)).unwrap();
                    count[k] += 1;
                    shots += 1;
                    lens.push(secs);
                    if sh.keys.len() > 1 {
                        moving += 1;
                    }
                    let e = names.entry(sh.name.clone()).or_default();
                    e.0 += 1;
                    e.1 += secs;
                    if per_shot && ids.len() <= 8 {
                        eprintln!("{id} {style} {cut_name} {:>3} {:>7.1}s {:>5.1}s {:<18} {:<8} {:<6} {}", sh.id, sh.out_start_ms / 1000.0, secs, sh.name, sh.section, CLASSES[k], sh.why);
                    }
                }
            }
            let (tt, tc) = (time.iter().sum::<f64>().max(1e-9), shots.max(1) as f64);
            lens.sort_by(|a, b| a.total_cmp(b));
            println!(
                "{:<9} {:<5} {:>6} {:>6} |                {:>6.1} {:>6.1} {:>8.1} {:>6.1} {:>6.1} |          {:>6.1} {:>6.1} {:>8.1} {:>6.1} {:>6.1} | {:.1} s, {:.0} %{}",
                style, cut_name, films, shots,
                100.0 * time[0] / tt, 100.0 * time[1] / tt, 100.0 * time[2] / tt, 100.0 * time[3] / tt, 100.0 * time[4] / tt,
                100.0 * count[0] as f64 / tc, 100.0 * count[1] as f64 / tc, 100.0 * count[2] as f64 / tc, 100.0 * count[3] as f64 / tc, 100.0 * count[4] as f64 / tc,
                lens.get(lens.len() / 2).copied().unwrap_or(0.0), 100.0 * moving as f64 / tc,
                if flagged > 0 { format!(" | {flagged} film(s) invalid or with a relaxed cut") } else { String::new() }
            );
            if per_shot {
                let mut v: Vec<_> = names.into_iter().collect();
                v.sort_by(|a, b| b.1 .1.total_cmp(&a.1 .1));
                println!("          {}", v.iter().map(|(n, (c, t))| format!("{n} {c} ({:.0}%)", 100.0 * t / tt)).collect::<Vec<_>>().join(", "));
            }
        }
    }
}
