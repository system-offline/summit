//! Developer harness on a SCRATCH database copy (never the live one):
//! `cargo run --release -p summit_export --example export_cli -- --db COPY.db [--analyze] [--demo-cues]
//!     [--playlists 47,81] [--xml OUT.xml] [--usb /Volumes/SCRATCH] [--reference rekordbox.xml] [--dry-run]`
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use summit_core::library::{self, Cue};
use summit_export::{model, usb, verify, xml};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let get = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned();
    let has = |k: &str| a.iter().any(|x| x == k);
    let db_path = get("--db").expect("--db");
    assert!(!db_path.contains("/summit/data/"), "use a scratch copy");
    let core = summit_core::Core::open(&db_path).unwrap();
    let pls: Vec<i64> = get("--playlists").map(|s| s.split(',').map(|x| x.parse().unwrap()).collect()).unwrap_or_default();
    let sel = model::Selection { playlists: pls, tracks: vec![] };
    let lib = core.db.read(|c| model::load(c, &sel)).unwrap();
    let ids: Vec<i64> = lib.tracks.iter().map(|t| t.id).collect();
    eprintln!("{} tracks, {} nodes", ids.len(), lib.nodes.len());
    if has("--analyze") {
        summit_analysis::core_adapter::register_all(&core.analysis, Default::default());
        let n = core.analysis.enqueue(&ids, &[], 10, false).unwrap();
        eprintln!("analysing {n} jobs…");
        core.analysis.run_until_empty().unwrap();
    }
    if has("--demo-cues") {
        // Scratch only: a load cue on the first downbeat, hot cue A at bar 9 (red), a 4-beat memory loop at bar 17.
        core.db
            .write(|c| {
                for &id in &ids {
                    let Some(g) = model::export_grid(library::grids(c, id)?) else { continue };
                    let beat = 60_000.0 / g.bpm;
                    let f = g.first_beat_ms;
                    library::set_cues(c, id, &[
                        Cue { id: 0, kind: "load".into(), slot: None, start_ms: f, end_ms: None, name: None, color: None, source: "user".into() },
                        Cue { id: 0, kind: "hot".into(), slot: Some(0), start_ms: f + 32.0 * beat, end_ms: None, name: Some("Drop".into()), color: Some("#e62828".into()), source: "user".into() },
                        Cue { id: 0, kind: "memory".into(), slot: None, start_ms: f + 64.0 * beat, end_ms: Some(f + 68.0 * beat), name: Some("loop".into()), color: None, source: "user".into() },
                    ])?;
                }
                Ok(())
            })
            .unwrap();
    }
    if let Some(out) = get("--xml") {
        let mut lib = core.db.read(|c| model::load(c, &sel)).unwrap();
        let refs = match get("--reference") {
            Some(p) => xml::reference_grids(&xml::read(&std::fs::read_to_string(p).unwrap()).unwrap()),
            None => Default::default(),
        };
        model::prepare(&mut lib, &refs, 0.0);
        let text = xml::write(&lib);
        std::fs::write(&out, &text).unwrap();
        let v = verify::verify_xml(&text, &lib);
        println!("{}", serde_json::to_string_pretty(&v).unwrap());
    }
    if let Some(root) = get("--usb") {
        let opts = usb::UsbOptions { reference_xml: get("--reference"), dry_run: has("--dry-run"), verify: true, ..Default::default() };
        let prog = Arc::new(Mutex::new(usb::Progress::default()));
        let r = usb::export(&core.db, &sel, std::path::Path::new(&root), &opts, prog, Arc::new(AtomicBool::new(false)));
        match r {
            Ok(mut r) => {
                let changes = std::mem::take(&mut r.changes);
                println!("{}", serde_json::to_string_pretty(&r).unwrap());
                for c in changes {
                    println!("{:9} {} {:?}", c.what, c.title, c.reasons);
                }
            }
            Err(e) => println!("error: {e}"),
        }
    }
}
