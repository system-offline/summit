//! [motion] The motion measure over a folder of analyses (`*.json` as the app caches them, or
//! `*.analysis.json`): what the wedges and the bars do bar by bar in the generated shows.
//!
//! `motion_audit <analysis dir> [--params '<GenParams JSON or style>'] [--genres map.tsv] [--csv out.csv] [--fx] [--shows outdir] [--motion-off]`
//!
//! `map.tsv`: `track_id<TAB>group<TAB>title` (the group column makes the per-genre table).
//! Nothing is written except `--csv` / `--shows`; the venue is the test rig (10 wedges, 5 pixel bars).
use std::collections::BTreeMap;

use perform_lighting::analysis::Analysis;
use perform_lighting::generate::{generate_with, GenParams};
use perform_lighting::motion::audit::{audit, shares, Class, Window};
use perform_lighting::pixels::venue::pixel_bars_venue;
use perform_lighting::soundswitch::venues;

fn row(name: &str, ws: &[&Window]) -> String {
    let (w, nw) = shares(ws.iter().copied(), |x| x.wedges);
    let (b, nb) = shares(ws.iter().copied(), |x| x.bars);
    let both = ws.iter().filter(|x| x.wedges != Class::Dark && x.bars != Class::Dark).count();
    let locked = ws.iter().filter(|x| x.wedges != Class::Dark && x.bars != Class::Dark && x.locked).count();
    let pc = |x: f32| format!("{:>3.0}", x * 100.0);
    format!(
        "| {name:<28} | {nw:>5} | {} | {} | {} | {} | {nb:>5} | {} | {} | {} | {} | {} |",
        pc(w[1]), pc(w[2]), pc(w[3]), pc(w[4]), pc(b[1]), pc(b[2]), pc(b[3]), pc(b[4]),
        pc(if both > 0 { locked as f32 / both as f32 } else { 0.0 })
    )
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = args.first().expect("usage: motion_audit <analysis dir> [--params p] [--genres map.tsv] [--csv out] [--fx] [--shows dir]");
    let opt = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let (mut params, err) = GenParams::parse(&opt("--params").unwrap_or_else(|| "club".into()));
    if let Some(e) = err {
        eprintln!("{e}");
    }
    if opt("--params").is_none() {
        params.ideas = perform_lighting::ideas::IdeaParams::auto(); // the app's default
    }
    if args.iter().any(|a| a == "--motion-off") {
        params.motion = perform_lighting::motion::gen::MotionParams::off(); // the shows before the motion vocabulary
    }
    let genres: BTreeMap<String, (String, String)> = opt("--genres")
        .and_then(|f| std::fs::read_to_string(f).ok())
        .map(|s| s.lines().filter_map(|l| { let mut c = l.split('\t'); Some((c.next()?.to_string(), (c.next()?.to_string(), c.next().unwrap_or("").to_string()))) }).collect())
        .unwrap_or_default();
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/SoundSwitchVenues.bin")).unwrap();
    let venue = pixel_bars_venue(&venues::import(&b, "MAIN", "audit").unwrap()).unwrap();
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
    files.sort();
    let mut all: Vec<(String, Window)> = vec![];
    let head = "| what                         | w bars | sta | uni | ALT | mot | b bars | sta | uni | ALT | mot | lock |\n|---|---|---|---|---|---|---|---|---|---|---|---|";
    println!("per track (shares of lit bars, %; wedges then bars; lock = both lit and moving together)\n{head}");
    let mut csv = String::from("track,group,beat,section,kind,wedges,bars,score,wedge_fx,bar_fx\n");
    let t0 = std::time::Instant::now();
    for f in &files {
        let Ok(an) = serde_json::from_str::<Analysis>(&std::fs::read_to_string(f).unwrap()) else { continue };
        let show = generate_with(&an, &params);
        if let Some(d) = opt("--shows") {
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(std::path::Path::new(&d).join(format!("{}.json", an.track_id)), show.to_json()).unwrap();
        }
        let rep = audit(&show, &venue);
        let (g, title) = genres.get(&an.track_id).cloned().unwrap_or(("-".into(), an.track_id.clone()));
        let ws: Vec<&Window> = rep.windows.iter().collect();
        let mut t: String = title.chars().take(28).collect();
        if t.is_empty() {
            t = an.track_id.clone();
        }
        println!("{}", row(&t, &ws));
        for w in rep.windows {
            csv.push_str(&format!("{},{},{},{},{:?},{},{},{:.2},{},{}\n", an.track_id, g, w.beat, w.section, w.kind, w.wedges.name(), w.bars.name(), w.score, w.wedge_fx, w.bar_fx));
            all.push((g.clone(), w));
        }
    }
    eprintln!("{} tracks in {:.1} s", files.len(), t0.elapsed().as_secs_f64());
    println!("\nby section kind\n{head}");
    let mut kinds: BTreeMap<String, Vec<&Window>> = BTreeMap::new();
    for (_, w) in &all {
        kinds.entry(format!("{:?}", w.kind)).or_default().push(w);
    }
    for (k, ws) in &kinds {
        println!("{}", row(k, ws));
    }
    if !genres.is_empty() {
        println!("\nby genre group\n{head}");
        let mut gs: BTreeMap<String, Vec<&Window>> = BTreeMap::new();
        for (g, w) in &all {
            gs.entry(g.clone()).or_default().push(w);
        }
        for (k, ws) in &gs {
            println!("{}", row(k, ws));
        }
    }
    let ws: Vec<&Window> = all.iter().map(|x| &x.1).collect();
    println!("\nall\n{head}\n{}", row("ALL", &ws));
    if args.iter().any(|a| a == "--fx") {
        for (name, pick) in [("wedges", 0), ("bars", 1)] {
            let mut m: BTreeMap<(String, &'static str), usize> = BTreeMap::new();
            for (_, w) in &all {
                let (fx, c) = if pick == 0 { (&w.wedge_fx, w.wedges) } else { (&w.bar_fx, w.bars) };
                if c != Class::Dark {
                    *m.entry((fx.clone(), c.name())).or_default() += 1;
                }
            }
            let mut v: Vec<_> = m.into_iter().collect();
            v.sort_by(|a, b| b.1.cmp(&a.1));
            println!("\n{name}: effect on top × class (bars)");
            for ((fx, c), n) in v.iter().take(40) {
                println!("  {n:>5}  {c:<11} {fx}");
            }
        }
    }
    if let Some(o) = opt("--csv") {
        std::fs::write(o, csv).unwrap();
    }
}
