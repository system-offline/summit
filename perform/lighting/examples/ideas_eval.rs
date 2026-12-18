//! [ideas] Which ideas Auto picks per track, and the variety across a set:
//! `ideas_eval <dir with *.analysis.json> [style] [boldness] [max tracks]`. The tracks play as one
//! set in file order (each generation gets the previous three tracks' signatures as `recent`).
//! Prints a row per track, then how often each idea was used and how many distinct signature
//! sets the set had, plus the generation time.

use perform_lighting::analysis::Analysis;
use perform_lighting::generate::{generate_with, GenParams};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let dir = a.first().expect("usage: ideas_eval <dir> [style] [boldness] [max]");
    let style = a.get(1).map(|s| s.as_str()).unwrap_or("club");
    let bold: f32 = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(0.5);
    let max: usize = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(30);
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.to_string_lossy().ends_with(".analysis.json")).collect();
    files.sort();
    files.truncate(max);
    let mut recent: Vec<Vec<String>> = vec![];
    let mut used: std::collections::BTreeMap<String, usize> = Default::default();
    let mut sets: std::collections::BTreeSet<Vec<String>> = Default::default();
    let mut times = vec![];
    let mut repeats_next = 0;
    let mut prev: Vec<String> = vec![];
    println!("| # | bpm | sections | picked (signatures **bold**) |");
    println!("|---|---|---|---|");
    for (k, f) in files.iter().enumerate() {
        let an: Analysis = serde_json::from_str(&std::fs::read_to_string(f).unwrap()).unwrap();
        let mut p = GenParams::preset(style);
        p.ideas = perform_lighting::ideas::IdeaParams::auto();
        p.ideas.boldness = bold;
        p.ideas.recent = recent.iter().rev().take(3).flatten().cloned().collect();
        let t0 = std::time::Instant::now();
        let show = generate_with(&an, &p);
        times.push(t0.elapsed().as_secs_f64() * 1000.0);
        let rep = show.ideas.clone().unwrap_or_default();
        let sig: Vec<String> = rep.picked.iter().filter(|x| x.signature).map(|x| x.id.clone()).collect();
        for x in &rep.picked {
            *used.entry(x.id.clone()).or_insert(0) += 1;
        }
        let mut key = sig.clone();
        key.sort();
        if key == prev && !key.is_empty() {
            repeats_next += 1;
        }
        prev = key.clone();
        sets.insert(key);
        let cells: Vec<String> = rep.picked.iter().map(|x| if x.signature { format!("**{}**", x.name) } else { x.name.clone() }).collect();
        println!("| {} | {:.0} | {} | {} |", k + 1, an.bpm, an.sections.len(), cells.join(" · "));
        if std::env::var("WHY").is_ok() {
            for x in &rep.picked {
                println!("|   |   |   | {} |", x.why);
            }
            for n in &rep.notes {
                println!("|   |   |   | _{}_ |", n);
            }
        }
        recent.push(sig);
    }
    println!("\nideas used (of {} tracks):", files.len());
    let mut u: Vec<_> = used.into_iter().collect();
    u.sort_by(|x, y| y.1.cmp(&x.1));
    for (id, n) in u {
        println!("  {id:<22} {n}");
    }
    times.sort_by(|x, y| x.total_cmp(y));
    let sigs: Vec<usize> = recent.iter().map(|v| v.len()).collect();
    println!(
        "distinct signature sets: {} of {} tracks · same set as the previous track: {} · signatures per track: median {} · generation: median {:.2} ms, max {:.2} ms",
        sets.len(),
        files.len(),
        repeats_next,
        { let mut s = sigs.clone(); s.sort(); s.get(s.len() / 2).copied().unwrap_or(0) },
        times.get(times.len() / 2).copied().unwrap_or(0.0),
        times.last().copied().unwrap_or(0.0)
    );
}
