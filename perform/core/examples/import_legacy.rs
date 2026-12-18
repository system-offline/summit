//! Import a COPY of the legacy summit.db into a new core database, then time the common queries.
//! cargo run --release -p summit_core --example import_legacy -- <copy of summit.db> <new db> [library root]
use std::time::Instant;

use summit_core::library::{self, ListQuery};
use summit_core::{legacy, Core};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (src, dst) = (&a[1], &a[2]);
    let root = a.get(3).cloned();
    let _ = std::fs::remove_file(dst);
    let core = Core::open(dst).expect("open");
    let rep = legacy::import(
        &core.db,
        src.as_ref(),
        &legacy::ImportOptions {
            library_root: root,
            shows_dir: None,
        },
    )
    .expect("import");
    println!("import took {} ms", rep.ms);
    println!("{:<36} {:>8} {:>8}", "what", "source", "core");
    for (w, s, n) in &rep.counts {
        println!("{w:<36} {s:>8} {n:>8}{}", if s != n { "  *" } else { "" });
    }
    for n in &rep.notes {
        println!("note: {n}");
    }
    let time = |label: &str, q: ListQuery| {
        let mut best = f64::MAX;
        let mut n = 0;
        for _ in 0..20 {
            let t = Instant::now();
            n = core.db.read(|c| library::list_tracks(c, &q)).unwrap().len();
            best = best.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        let t = Instant::now();
        let rows = core.db.read(|c| library::list_tracks(c, &q)).unwrap();
        let js = serde_json::to_string(&rows).unwrap();
        let tj = t.elapsed().as_secs_f64() * 1000.0;
        println!(
            "{label:<40} {n:>6} rows  query {best:>6.2} ms   query+json {tj:>6.2} ms ({} KB)",
            js.len() / 1024
        );
    };
    time("all tracks (added_at)", ListQuery::default());
    time(
        "all tracks sorted by artist",
        ListQuery {
            sort: Some("artist".into()),
            ..Default::default()
        },
    );
    time(
        "search 'house'",
        ListQuery {
            search: Some("house".into()),
            ..Default::default()
        },
    );
    time(
        "search 'dua lip'",
        ListQuery {
            search: Some("dua lip".into()),
            ..Default::default()
        },
    );
    let pl = core
        .db
        .read(library::playlists)
        .unwrap()
        .into_iter()
        .filter(|p| p.kind == "playlist")
        .max_by_key(|p| p.count)
        .unwrap();
    time(
        &format!("playlist '{}'", pl.name),
        ListQuery {
            playlist_id: Some(pl.id),
            ..Default::default()
        },
    );
    let t = Instant::now();
    let tree = core.db.read(library::playlists).unwrap();
    println!(
        "playlist tree: {} nodes in {:.2} ms",
        tree.len(),
        t.elapsed().as_secs_f64() * 1000.0
    );
    let t = Instant::now();
    let tr = core.db.read(|c| library::track(c, 1)).unwrap();
    println!(
        "track detail in {:.2} ms: {:?}",
        t.elapsed().as_secs_f64() * 1000.0,
        tr.map(|t| t.row.title)
    );
    let st = summit_core::api::call_json(&core, "status", "{}");
    println!("status: {st}");
}
