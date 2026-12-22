//! [onebar] How many saved shows the Lighting sync check warns about, with the active row as the grid ("before") and
//! with the grid the decks play ("after", `library::played_grid`). Reads a SCRATCH copy of the library and the shows
//! folder; changes neither.
//!
//!   cargo run --release -p perform_ffi --features core --example show_sync_count -- /scratch/core.db SHOWS_DIR [uid prefix]
use std::collections::BTreeMap;

use perform_lighting::dropsync::{check, GridRef, SyncRef, SyncReport};
use perform_lighting::show::Show;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    assert!(a.len() >= 2 && !a[0].contains("summit/data/"), "usage: show_sync_count <scratch core.db> <shows dir> [uid prefix]");
    let core = summit_core::Core::open(&a[0]).unwrap();
    let mut n = 0;
    let mut count: BTreeMap<(String, String), usize> = BTreeMap::new();
    for f in std::fs::read_dir(&a[1]).unwrap().flatten() {
        let p = f.path();
        if !p.is_file() || p.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let Some(show) = std::fs::read(&p).ok().and_then(|d| serde_json::from_slice::<Show>(&d).ok()) else { continue };
        let uid = show.meta.track_id.clone();
        let refs = core.db.read(|c| summit_core::dropsync::sync_refs(c, &[uid.clone()])).unwrap();
        let Some(r) = refs.get(&uid) else { continue };
        let after: SyncRef = serde_json::from_value(r.clone()).unwrap();
        let active = core.db.read(|c| Ok(summit_core::library::track_id_by_uid(c, &uid)?.map(|id| summit_core::library::active_grid(c, id)).transpose()?.flatten())).unwrap();
        // what the show recorded as its grid's hash is compared: an unchanged active row counts as unchanged
        let was = show.sync.as_ref().and_then(|s| s.grid.as_ref());
        let before = SyncRef {
            grid: active.map(|g| GridRef {
                hash: match was {
                    Some(w) if w.source == g.source && w.bpm == g.bpm && w.first_beat_ms == g.first_beat_ms => w.hash.clone(),
                    _ => "active".into(),
                },
                source: g.source,
                bpm: g.bpm,
                first_beat_ms: g.first_beat_ms,
                unsure: false,
                dynamic: g.markers.len() > 1,
            }),
            ..after.clone()
        };
        n += 1;
        let (b, c) = (check(&show, &before), check(&show, &after));
        *count.entry((b.status.clone(), c.status.clone())).or_default() += 1;
        if a.get(2).is_some_and(|u| uid.starts_with(u.as_str())) {
            let line = |r: &SyncReport| format!("{} {:+.2} beats, show {} {:.2} BPM, analysis version {:?}, old {}\n  drops {:?}\n  grid {:?}\n  anchors {:?}\n  settled {:?}", r.status, r.worst_beats, r.generator, show.meta.bpm, r.analysis_version, r.old_analysis, r.drops.iter().map(|d| (d.ms.round(), d.analysis_ms, d.analysis_off_beats, d.cue_ms)).collect::<Vec<_>>(), r.grid.as_ref().map(|g| (&g.grid.source, g.grid.first_beat_ms, g.phase_beats, g.changed)), r.anchors, r.settled);
            println!("{uid}\nbefore: {}\nafter: {}", line(&b), line(&c));
        }
    }
    println!("{n} shows. (before, after):");
    for (k, v) in count {
        println!("  {v:>4}  {} -> {}", k.0, k.1);
    }
}
