//! [onebar] rekordbox's beat grids from a collection export: preview, apply, undo (temp library, generated WAVs).
use std::path::Path;

use summit_core::library::{self, Beatgrid, StaticGrid, TempoMarker};
use summit_core::{api, Core};
use summit_export::{rbgrid, xml};

fn write_wav(path: &Path, secs: u32) {
    let sr = 8000u32;
    let n = secs * sr;
    let mut b = b"RIFF".to_vec();
    b.extend((36 + n * 2).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend([1u16, 1].iter().flat_map(|v| v.to_le_bytes()));
    b.extend([sr, sr * 2].iter().flat_map(|v| v.to_le_bytes()));
    b.extend([2u16, 16].iter().flat_map(|v| v.to_le_bytes()));
    b.extend(b"data");
    b.extend((n * 2).to_le_bytes());
    b.resize(44 + n as usize * 2, 0);
    std::fs::write(path, b).unwrap();
}

fn grid(source: &str, bpm: f64, first: f64, conf: Option<f64>) -> Beatgrid {
    Beatgrid { id: 0, source: source.into(), imported_from: None, analyzer_version: None, is_active: false, bpm, first_beat_ms: first, beats_per_bar: 4, markers: vec![], confidence: conf, static_grid: None }
}

/// a: same beats, another beat 1 (sure analysis) · b: several tempos · c: the user's grid · d: locked ·
/// e: another version (length) · f: same grid as analysed · g: chosen analysed grid · h: not in the file ·
/// i: other beats than a sure analysis
const NAMES: [&str; 9] = ["a", "b", "c", "d", "e", "f", "g", "h", "i"];

struct Fx {
    dir: tempfile::TempDir,
    core: Core,
    ids: Vec<i64>,
    xml: std::path::PathBuf,
}

fn setup() -> Fx {
    let dir = tempfile::tempdir().unwrap();
    let music = dir.path().join("music");
    std::fs::create_dir_all(&music).unwrap();
    for n in NAMES {
        write_wav(&music.join(format!("{n} é.wav")), 60);
    }
    let core = Core::open(dir.path().join("data/core.db")).unwrap();
    let folder = core.db.write(|c| library::add_watch_folder(c, music.to_str().unwrap())).unwrap();
    core.scanner.scan_folder(folder).unwrap();
    let ids: Vec<i64> = core.db.read(|c| Ok(NAMES.iter().map(|n| c.query_row("SELECT t.id FROM tracks t JOIN files f ON f.id = t.file_id WHERE f.path LIKE ?", [format!("%/{n} %.wav")], |r| r.get(0)).unwrap()).collect())).unwrap();
    core.db
        .write(|c| {
            for &id in &ids {
                // a BPM from an old import (no beat 1), and the analysis next to it
                library::put_grid(c, id, "imported", &grid("imported", 120.0, 0.0, Some(0.0)))?;
                library::put_grid(c, id, "analyzed", &grid("analyzed", 120.0, 200.0, Some(0.9)))?;
            }
            // b: the analysis hears the tempo change too, so nobody disagrees
            let m = |t: f64, bpm: f32| TempoMarker { position_ms: t, bpm, beat_in_bar: 1, flags: 0 };
            library::put_grid(c, ids[1], "analyzed", &Beatgrid { markers: vec![m(200.0, 120.0), m(30_200.0, 124.0)], ..grid("analyzed", 120.0, 200.0, Some(0.9)) })?;
            library::put_grid(c, ids[2], "user", &grid("user", 121.0, 50.0, None))?;
            c.execute("UPDATE tracks SET grid_locked = 1 WHERE id = ?", [ids[3]])?;
            library::activate_grid(c, ids[6], "analyzed")
        })
        .unwrap();
    let one = |i: usize, total: u32, tempos: &str| {
        let loc = xml::location(&music.join(format!("{} é.wav", NAMES[i])));
        format!("<TRACK TrackID=\"{i}\" Name=\"{}\" TotalTime=\"{total}\" AverageBpm=\"120.00\" Location=\"{loc}\">{tempos}</TRACK>", NAMES[i])
    };
    let t = |at: &str, bpm: &str, beat: i64| format!("<TEMPO Inizio=\"{at}\" Bpm=\"{bpm}\" Metro=\"4/4\" Battito=\"{beat}\"/>");
    let body = [
        one(0, 60, &t("0.200", "120.00", 4)),
        one(1, 60, &(t("0.200", "120.00", 1) + &t("8.200", "120.00", 1) + &t("30.200", "124.00", 1))),
        one(2, 60, &t("0.200", "120.00", 1)),
        one(3, 60, &t("0.200", "120.00", 1)),
        one(4, 90, &t("0.200", "120.00", 1)),
        one(5, 60, &t("0.200", "120.00", 1)),
        one(6, 60, &t("0.200", "120.00", 1)),
        one(8, 60, &t("0.450", "120.00", 1)),
    ]
    .concat();
    let xml = dir.path().join("rekordbox.xml");
    std::fs::write(&xml, format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><DJ_PLAYLISTS Version=\"1.0.0\"><COLLECTION Entries=\"7\">{body}</COLLECTION></DJ_PLAYLISTS>")).unwrap();
    Fx { dir, core, ids, xml }
}

type State = Vec<(Vec<Beatgrid>, Option<f64>, Option<String>, bool)>;
fn state(f: &Fx) -> State {
    f.core.db.read(|c| f.ids.iter().map(|&id| {
        let t = library::track(c, id)?.unwrap();
        Ok((library::grids(c, id)?, t.row.bpm, t.bpm_source, t.grid_locked))
    }).collect()).unwrap()
}

#[test]
fn preview_apply_and_an_exact_undo() {
    let f = setup();
    let before = state(&f);
    let file = std::fs::read(&f.xml).unwrap();
    let (p, items) = rbgrid::plan(&f.core.db, &f.xml).unwrap();
    assert_eq!((p.in_file, p.matched, p.change, p.bar, p.held), (8, 4, 1, 1, 1), "a changes, b and f are the same already, i is asked first: {p:?}");
    assert_eq!((p.yours, p.other_version, p.not_in_file, p.no_grid, p.file_gone), (3, 1, 1, 0, 0));
    assert_eq!(state(&f), before, "a preview writes nothing");
    // beat 4 at 200 ms: beat 1 half a second later
    assert_eq!((items[0].grid.bpm, items[0].grid.first_beat_ms, items[0].disagree), (120.0, 700.0, Some("bar")));
    // the entry that only carries on is dropped, the tempo change stays, the known BPM stays
    let b = &items[1].grid;
    assert_eq!((b.bpm, b.markers.len()), (120.0, 2));
    assert_eq!((b.markers[1].position_ms, b.markers[1].bpm, b.markers[1].beat_in_bar), (30200.0, 124.0, 1));
    assert!(b.static_grid.unwrap().confidence.unwrap() < 0.6, "one tempo does not fit it: {:?}", b.static_grid);

    let r = rbgrid::apply(&f.core.db, &f.xml, |_, _, _| {}).unwrap();
    assert_eq!((r["tracks"].as_i64(), r["ask"].as_i64()), (Some(3), Some(2)));
    let after = state(&f);
    for i in [2, 3, 4, 6, 7, 8] {
        assert_eq!(after[i], before[i], "{} is left alone", NAMES[i]);
    }
    let deck = |i: usize| {
        let uid: String = f.core.db.read(|c| Ok(c.query_row("SELECT uid FROM tracks WHERE id = ?", [f.ids[i]], |r| r.get(0))?)).unwrap();
        (uid.clone(), api::call(&f.core, "app.perform_track", &serde_json::json!({"id": uid})).unwrap()["grids"].clone())
    };
    let (uid, g) = deck(0);
    assert_eq!((g["static"]["first_beat"].as_f64(), g["why"].as_str(), g["check"].as_bool()), (Some(0.7), Some("active"), Some(false)), "a real grid: no STATIC?");
    assert_eq!(deck(1).1["dynamic"]["markers"].as_array().unwrap().len(), 2);

    // where a sure analysis says something else, the user is asked, with both
    let q = api::call(&f.core, "grid.checks", &serde_json::json!({})).unwrap();
    let it = q["items"].as_array().unwrap().iter().find(|x| x["uid"] == uid.as_str()).unwrap();
    assert_eq!((it["reason"].as_str(), it["this"]["first_beat_ms"].as_f64(), it["that"]["first_beat_ms"].as_f64()), (Some("rekordbox"), Some(700.0), Some(200.0)));
    assert!(!q["items"].as_array().unwrap().iter().any(|x| x["uid"] == deck(5).0.as_str()), "no question where they agree");

    // other beats: the deck keeps its own, rekordbox's is the second answer, from where they differ
    let it = q["items"].as_array().unwrap().iter().find(|x| x["uid"] == deck(8).0.as_str()).unwrap();
    assert_eq!((it["reason"].as_str(), it["this"]["first_beat_ms"].as_f64(), it["that"]["first_beat_ms"].as_f64(), it["that"]["source"].as_str()), (Some("rekordbox"), Some(200.0), Some(450.0), Some("imported")));

    // imported twice, undone once: as before the first
    rbgrid::apply(&f.core.db, &f.xml, |_, _, _| {}).unwrap();
    rbgrid::undo(&f.core.db, |_, _, _| {}).unwrap();
    assert_eq!(state(&f), before);
    assert_eq!(std::fs::read(&f.xml).unwrap(), file, "the export is only read");
}

#[test]
fn an_answer_after_the_import_survives_the_undo() {
    let f = setup();
    let before = state(&f);
    rbgrid::apply(&f.core.db, &f.xml, |_, _, _| {}).unwrap();
    let uid: String = f.core.db.read(|c| Ok(c.query_row("SELECT uid FROM tracks WHERE id = ?", [f.ids[0]], |r| r.get(0))?)).unwrap();
    let it = api::call(&f.core, "grid.checks", &serde_json::json!({})).unwrap()["items"].as_array().unwrap().iter().find(|x| x["uid"] == uid.as_str()).unwrap().clone();
    api::call(&f.core, "grid.answer", &serde_json::json!({"uid": uid, "grid": it["that"], "how": "that", "reason": it["reason"], "this": it["this"], "that": it["that"]})).unwrap();
    rbgrid::undo(&f.core.db, |_, _, _| {}).unwrap();
    let g = api::call(&f.core, "app.perform_track", &serde_json::json!({"id": uid})).unwrap()["grids"].clone();
    assert_eq!((g["why"].as_str(), g["static"]["first_beat"].as_f64()), (Some("user"), Some(0.2)));
    api::call(&f.core, "grid.unanswer", &serde_json::json!({"uid": uid})).unwrap();
    assert_eq!(state(&f), before);
}

#[test]
fn refuses_rekordboxs_own_folders_and_other_files() {
    let f = setup();
    for p in ["/Users/x/Library/Pioneer/rekordbox/a.xml", "/Users/x/Library/Application Support/Pioneer/a.xml", "/Users/x/master.db"] {
        assert!(rbgrid::plan(&f.core.db, Path::new(p)).is_err());
    }
    let _ = f.dir.path();
}

#[test]
fn bar_shifts_and_other_meters() {
    let t = |meter: Option<i64>, tempos: Vec<(f64, f64, i64)>| xml::XTrack { bpm: 120.0, meter, tempos, ..Default::default() };
    // the same tempo, the bar line moved by one beat: two markers
    let g = rbgrid::grid_of(&t(Some(4), vec![(0.1, 120.0, 1), (10.1, 120.0, 2)]), 0.0).unwrap();
    assert_eq!(g.markers, vec![TempoMarker { position_ms: 100.0, bpm: 120.0, beat_in_bar: 1, flags: 0 }, TempoMarker { position_ms: 10_100.0, bpm: 120.0, beat_in_bar: 2, flags: 0 }]);
    assert_eq!(g.static_grid, None::<StaticGrid>);
    // Pioneer's time minus the offset; beat 1 at exactly 0:00 stays a known beat 1
    let g = rbgrid::grid_of(&t(Some(4), vec![(0.05, 120.0, 1)]), 50.0).unwrap();
    assert_eq!(g.first_beat_ms, 2000.0);
    assert!(rbgrid::grid_of(&t(None, vec![(0.1, 120.0, 1)]), 0.0).is_none(), "mixed time signatures");
}
