//! Scanner on temp folders with generated WAVs (never the real library).
mod common;

use std::time::{Duration, Instant};

use common::write_wav;
use summit_core::library::{self, ListQuery};
use summit_core::Core;

fn setup() -> (tempfile::TempDir, Core, std::path::PathBuf, i64) {
    let dir = tempfile::tempdir().unwrap();
    let music = dir.path().join("music");
    std::fs::create_dir_all(&music).unwrap();
    let core = Core::open(dir.path().join("data/core.db")).unwrap();
    core.scanner.options.lock().unwrap().min_duration_ms = 2_000;
    core.scanner.options.lock().unwrap().max_duration_ms = 20_000;
    let id = core
        .db
        .write(|c| library::add_watch_folder(c, music.to_str().unwrap()))
        .unwrap();
    (dir, core, music, id)
}

fn all(core: &Core) -> Vec<library::TrackRow> {
    core.db
        .read(|c| {
            library::list_tracks(
                c,
                &ListQuery {
                    include_missing: true,
                    ..Default::default()
                },
            )
        })
        .unwrap()
}

#[test]
fn new_unchanged_moved_missing_returned_skipped() {
    let (_d, core, music, folder) = setup();
    write_wav(&music.join("Artist A/Album X/One.wav"), 3.0, 440.0);
    write_wav(&music.join("Artist A/Album X/Two.wav"), 3.5, 550.0);
    write_wav(&music.join("Artist B/Stinger.wav"), 0.5, 660.0); // too short: a skipped file, not a track
    std::fs::write(music.join("notes.txt"), "not audio").unwrap();
    std::fs::write(music.join(".hidden.wav"), "x").unwrap();

    let s = core.scanner.scan_folder(folder).unwrap();
    assert_eq!((s.new, s.skipped, s.seen), (2, 1, 3), "{s:?}");
    let tracks = all(&core);
    assert_eq!(tracks.len(), 2);
    let one = tracks
        .iter()
        .find(|t| t.title.as_deref() == Some("One"))
        .unwrap()
        .clone();
    // Fallback tags from the folder layout.
    assert_eq!(one.artist.as_deref(), Some("Artist A"));
    assert_eq!(one.album.as_deref(), Some("Album X"));
    assert_eq!(one.duration_ms, Some(3000));

    // Unchanged: nothing re-read.
    let s = core.scanner.scan_folder(folder).unwrap();
    assert_eq!((s.unchanged, s.new, s.updated), (3, 0, 0), "{s:?}");

    // User data attached to the track, then the file is renamed + moved: same track, same data.
    core.db
        .write(|c| {
            library::set_like(c, one.id, true)?;
            let p = library::create_playlist(c, "P", "playlist", None, None)?;
            library::set_playlist_tracks(c, p, &[one.id])?;
            library::update_track(
                c,
                one.id,
                &serde_json::from_str(r#"{"title": "One (edited)"}"#).unwrap(),
            )
        })
        .unwrap();
    std::fs::create_dir_all(music.join("Moved")).unwrap();
    std::fs::rename(
        music.join("Artist A/Album X/One.wav"),
        music.join("Moved/Renamed.wav"),
    )
    .unwrap();
    let s = core.scanner.scan_folder(folder).unwrap();
    assert_eq!((s.moved, s.new, s.missing), (1, 0, 0), "{s:?}");
    let t = core
        .db
        .read(|c| library::track(c, one.id))
        .unwrap()
        .unwrap();
    assert_eq!(t.row.uid, one.uid);
    assert!(t.row.path.unwrap().ends_with("Moved/Renamed.wav"));
    assert!(t.row.liked);
    assert_eq!(
        t.row.title.as_deref(),
        Some("One (edited)"),
        "user edit survives the move"
    );
    assert_eq!(all(&core).len(), 2);

    // Deleted: missing (kept, with its data).
    let two = all(&core)
        .into_iter()
        .find(|t| t.title.as_deref() == Some("Two"))
        .unwrap();
    let two_path = two.path.clone().unwrap();
    let bytes = std::fs::read(&two_path).unwrap();
    std::fs::remove_file(&two_path).unwrap();
    let s = core.scanner.scan_folder(folder).unwrap();
    assert_eq!(s.missing, 1, "{s:?}");
    let listed = core
        .db
        .read(|c| library::list_tracks(c, &ListQuery::default()))
        .unwrap();
    assert_eq!(
        listed.len(),
        1,
        "missing tracks are hidden from the default list"
    );
    assert!(all(&core).iter().any(|t| t.id == two.id && t.missing));

    // Back again: same track.
    std::fs::write(&two_path, bytes).unwrap();
    let s = core.scanner.scan_folder(folder).unwrap();
    assert_eq!((s.returned, s.new), (1, 0), "{s:?}");
    assert!(all(&core).iter().all(|t| !t.missing));
}

#[test]
fn changed_audio_requeues_analysis_and_forced_rescan_keeps_edits() {
    let (_d, core, music, folder) = setup();
    let p = music.join("A/B/Song.wav");
    write_wav(&p, 3.0, 440.0);
    core.scanner.scan_folder(folder).unwrap();
    let t = all(&core)[0].clone();
    core.db.write(|c| {
        c.execute("INSERT INTO analysis_state (track_id, kind, version, status) VALUES (?, 'beatgrid', 1, 'done')", [t.id])?;
        library::update_track(c, t.id, &serde_json::from_str(r#"{"genre": "House", "artist": "Me"}"#).unwrap())
    })
    .unwrap();
    std::thread::sleep(Duration::from_millis(20));
    write_wav(&p, 4.0, 440.0); // new audio, same path
    let s = core.scanner.scan_folder(folder).unwrap();
    assert_eq!(s.updated, 1, "{s:?}");
    let tr = core.db.read(|c| library::track(c, t.id)).unwrap().unwrap();
    assert_eq!(tr.row.duration_ms, Some(4000));
    assert_eq!(tr.row.genre.as_deref(), Some("House"));
    assert_eq!(tr.row.artist.as_deref(), Some("Me"));
    let st: String = core
        .db
        .read(|c| {
            Ok(c.query_row(
                "SELECT status FROM analysis_state WHERE track_id = ?",
                [t.id],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(st, "queued");

    let s = core.scanner.scan_folder_with(folder, true).unwrap();
    assert_eq!(s.updated, 1);
    let tr = core.db.read(|c| library::track(c, t.id)).unwrap().unwrap();
    assert_eq!(tr.row.artist.as_deref(), Some("Me"));
    assert_eq!(tr.row.title.as_deref(), Some("Song"));
}

#[test]
fn music_files_are_never_written() {
    let (_d, core, music, folder) = setup();
    let p = music.join("X/Y/Z.wav");
    write_wav(&p, 3.0, 300.0);
    let before = std::fs::read(&p).unwrap();
    let mt = std::fs::metadata(&p).unwrap().modified().unwrap();
    core.scanner.scan_folder_with(folder, true).unwrap();
    core.db
        .write(|c| {
            library::update_track(c, 1, &serde_json::from_str(r#"{"title": "New"}"#).unwrap())
        })
        .unwrap();
    core.scanner.scan_folder_with(folder, true).unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), before);
    assert_eq!(std::fs::metadata(&p).unwrap().modified().unwrap(), mt);
    let names: Vec<_> = walk(&music);
    assert_eq!(
        names.len(),
        1,
        "nothing created inside the watch folder: {names:?}"
    );
}

fn walk(p: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(p).unwrap().flatten() {
        if e.path().is_dir() {
            out.extend(walk(&e.path()));
        } else {
            out.push(e.path());
        }
    }
    out
}

#[test]
fn watcher_picks_up_new_files() {
    let (_d, core, music, folder) = setup();
    core.scanner.scan_folder(folder).unwrap();
    core.start_watching().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    write_wav(&music.join("New/Arrival/Fresh.wav"), 3.0, 500.0);
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(15) {
        if all(&core)
            .iter()
            .any(|t| t.title.as_deref() == Some("Fresh"))
        {
            core.stop_watching();
            return;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    panic!("watcher didn't add the new file within 15 s");
}
