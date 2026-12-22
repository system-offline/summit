//! [onebar] rekordbox's beat grids (export/src/rbgrid.rs) on a SCRATCH copy: what an import would do, how well the
//! time offset holds per file type (median distance to our own confident beats), how many decks count rekordbox's
//! beats before and after, and which tracks a BPM from 0:00 had right that the analysis has wrong.
//!
//!   cargo run --release -p perform_ffi --features core --example rb_grids -- /scratch/core.db rekordbox.xml [--apply] [--undo] [--lost]
use perform_engine::grid::{GridMode, GridSet};
use std::collections::BTreeMap;
use summit_core::library;
use summit_export::rbgrid::{self, Item};

type B = Vec<(f64, u8)>;

/// (share of `a`'s beats that `b` has, share with the same number, median signed ms b − a)
fn cmp(a: &B, b: &B) -> (f64, f64, f64) {
    let (mut j, mut same, mut num, mut e) = (0, 0, 0, vec![]);
    if a.len() < 2 || b.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    for (i, x) in a.iter().enumerate() {
        while j + 1 < b.len() && (b[j + 1].0 - x.0).abs() <= (b[j].0 - x.0).abs() {
            j += 1;
        }
        let p = if i + 1 < a.len() { a[i + 1].0 - x.0 } else { x.0 - a[i - 1].0 };
        let d = b[j].0 - x.0;
        e.push(d);
        same += (d.abs() <= 0.15 * p) as usize;
        num += (d.abs() <= 0.15 * p && b[j].1 == x.1) as usize;
    }
    e.sort_by(f64::total_cmp);
    (same as f64 / a.len() as f64, num as f64 / a.len() as f64, e[e.len() / 2] * 1000.0)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |k: &str| args.iter().any(|a| a == k);
    assert!(!args[0].contains("summit/data/"), "a scratch copy, not the real database");
    let core = summit_core::Core::open(&args[0]).unwrap();
    let xml = std::path::Path::new(&args[1]);
    let t = std::time::Instant::now();
    if has("--undo") {
        println!("{} in {:.1} s", rbgrid::undo(&core.db, |_, _, _| {}).unwrap(), t.elapsed().as_secs_f64());
        return;
    }
    let (p, items) = rbgrid::plan(&core.db, xml).unwrap();
    println!("{}\nread in {:.2} s", serde_json::to_string_pretty(&p).unwrap(), t.elapsed().as_secs_f64());
    let info = |x: &Item| core.db.read(|c| Ok((c.query_row("SELECT COALESCE(title, ''), duration_ms FROM tracks WHERE id = ?", [x.id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?)))?, library::grids(c, x.id)?))).unwrap();

    let mut by: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let (mut dis, mut poor, mut multi) = (BTreeMap::<String, usize>::new(), 0, 0);
    for x in &items {
        let ((_, dur), gs) = info(x);
        *dis.entry(format!("{:?}", x.disagree)).or_default() += 1;
        multi += (x.grid.markers.len() > 1) as usize;
        poor += x.grid.static_grid.is_some_and(|s| s.confidence < Some(0.5)) as usize;
        let Some(a) = rbgrid::ours(&gs, x.grid.bpm).filter(|a| a.confidence > Some(0.6)) else { continue };
        let ext = x.path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let kind = if ext == "mp3" {
            let i = summit_export::mp3::probe(&x.path).ok().flatten().unwrap_or_default();
            format!("mp3, {}, {}", if i.enc_delay.is_some() { "LAME header" } else if i.tag.is_some() { "Xing/Info only" } else { "no header" }, x.basis)
        } else {
            format!("{ext}, {}", summit_codec::timeline(&x.path).map(|t| t.codec).unwrap_or_default())
        };
        let c = rbgrid::compare(&x.grid, &a, dur);
        if c.same >= 0.8 {
            if has("--alac") && kind.contains("alac") {
                println!("ALAC\t{:.1}\t{}", c.median_ms, x.path.display());
            }
            by.entry(kind).or_default().push(c.median_ms);
        }
    }
    println!("\nour confident beats minus the converted ones, ms (10th / 50th / 90th percentile):");
    for (k, v) in &mut by {
        v.sort_by(f64::total_cmp);
        let q = |f: f64| v[((v.len() - 1) as f64 * f).round() as usize];
        println!("  {k:<44} {:>5} tracks  {:>6.1} {:>6.1} {:>6.1}", v.len(), q(0.1), q(0.5), q(0.9));
    }
    println!("disagreements {dis:?}; {multi} with several tempo entries, {poor} of them fit one tempo poorly");

    let secs = |g: &GridSet, m: GridMode, dur: f64| -> B { g.get(m).map(|g| g.beats_between(0.0, dur / 1000.0).iter().map(|b| (b.0, b.1)).collect()).unwrap_or_default() };
    let deck = |label: &str| {
        let (mut n, mut of) = ([0usize; 4], 0);
        let mut lost = vec![];
        for x in &items {
            let ((title, dur), gs) = info(x);
            if x.held() && !has("--held") {
                continue; // beats we don't take rekordbox's word on
            }
            of += 1;
            let truth: B = summit_export::grid::beats(&x.grid, 0.0, dur).iter().map(|b| (b.ms / 1000.0, b.beat_in_bar)).collect();
            let j = summit_core::api::call(&core, "app.perform_track", &serde_json::json!({"id": x.uid})).unwrap();
            let set = GridSet::from_json(&j["grids"].to_string(), 48000).unwrap();
            let (s, d) = (cmp(&truth, &secs(&set, GridMode::Static, dur)), cmp(&truth, &secs(&set, GridMode::Dynamic, dur)));
            n[0] += (s.0 >= 0.8) as usize;
            n[1] += (s.1 >= 0.8) as usize;
            n[2] += (d.0 >= 0.8) as usize;
            n[3] += (d.1 >= 0.8) as usize;
            if s.0 >= 0.8 && has("--list") {
                println!("OK\t{label}\t{}", x.uid);
            }
            let zero = serde_json::json!({"static": {"bpm": x.grid.bpm, "first_beat": 0.0, "beats_per_bar": 4, "markers": []}, "mode": "static"}).to_string();
            let z = cmp(&truth, &secs(&GridSet::from_json(&zero, 48000).unwrap(), GridMode::Static, dur));
            if z.0 >= 0.8 && s.0 < 0.8 {
                let a = gs.iter().find(|g| g.source == "analyzed");
                lost.push((s.0, d.0, s.2, x.grid.bpm, a.and_then(|a| a.confidence).unwrap_or(-1.0), a.and_then(|a| a.static_grid).and_then(|s| s.confidence).unwrap_or(-1.0), a.map_or(0, |a| a.markers.len()), a.map_or(0.0, |a| a.bpm), z.2, title));
            }
        }
        println!("{label}: of {} tracks, STATIC counts rekordbox's beats on {} (and its beat 1 on {}), DYNAMIC on {} ({}); right from 0:00 but not now: {}", of, n[0], n[1], n[2], n[3], lost.len());
        lost
    };
    let lost = deck("before");
    if has("--steady") {
        // the analysed grids alone: their stored static grid against `steady_grid`, judged by rekordbox's beats
        let mut n = BTreeMap::<String, [usize; 4]>::new();
        let mut took = 0.0;
        for x in &items {
            let ((_, dur), gs) = info(x);
            let Some((a, old)) = gs.iter().find(|g| g.source == "analyzed").and_then(|a| Some((a, a.static_grid?))) else { continue };
            let t = std::time::Instant::now();
            let Some(new) = library::steady_grid(a, dur) else { continue };
            took += t.elapsed().as_secs_f64();
            let truth: B = summit_export::grid::beats(&x.grid, 0.0, dur).iter().map(|b| (b.ms / 1000.0, b.beat_in_bar)).collect();
            let r = [old, new].map(|s| {
                let g = library::Beatgrid { bpm: s.bpm, first_beat_ms: s.first_beat_ms, markers: vec![], static_grid: None, ..a.clone() };
                let b: B = summit_export::grid::beats(&g, 0.0, dur).iter().map(|b| (b.ms / 1000.0, b.beat_in_bar)).collect();
                cmp(&truth, &b)
            });
            let c = old.confidence.unwrap_or(0.0);
            let d = new.confidence.unwrap_or(0.0) - c;
            let k = format!("stored fit {} · steady better by {}", if c < 0.25 { "<.25" } else if c < 0.5 { "<.5 " } else if c < 0.75 { "<.75" } else { "ok  " }, if d < 0.05 { "<.05" } else if d < 0.2 { "<.2" } else { ">=.2" });
            let e = n.entry(k).or_default();
            e[0] += 1;
            e[1] += (r[1].0 > r[0].0 + 0.1) as usize;
            e[2] += (r[1].0 < r[0].0 - 0.1) as usize;
            e[3] += (r[1].1 >= 0.8) as usize;
        }
        println!("steady grid, {took:.2} s in all [tracks, more of rekordbox's beats, fewer, its beat 1 right]:");
        for (k, v) in n {
            println!("  {k}: {v:?}");
        }
    }
    if has("--lost") {
        println!("static-share dyn-share median-ms bpm conf static-conf markers analysed-bpm zero-ms title");
        for l in &lost {
            println!("LOST\t{:.2}\t{:.2}\t{:.0}\t{:.2}\t{:.2}\t{:.2}\t{}\t{:.3}\t{:.0}\t{}", l.0, l.1, l.2, l.3, l.4, l.5, l.6, l.7, l.8, l.9);
        }
    }
    if has("--apply") {
        let t = std::time::Instant::now();
        println!("{} in {:.1} s", rbgrid::apply(&core.db, xml, |_, _, _| {}).unwrap(), t.elapsed().as_secs_f64());
        deck("after");
    }
}
