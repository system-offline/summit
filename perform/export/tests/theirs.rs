//! Attacks on "an export never replaces or deletes a file Summit didn't write": sticks full of other people's files, on
//! the names Summit would use. Everything is in temp folders with generated audio.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use summit_core::library;
use summit_core::Core;
use summit_export::{api, flush, model, usb};

fn wav(secs: f64, freq: f64) -> Vec<u8> {
    let sr = 44100u32;
    let n = (secs * sr as f64) as u32;
    let mut b = b"RIFF".to_vec();
    b.extend((36 + n * 2).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend([1u16, 1].iter().flat_map(|v| v.to_le_bytes()));
    b.extend([sr, sr * 2].iter().flat_map(|v| v.to_le_bytes()));
    b.extend([2u16, 16].iter().flat_map(|v| v.to_le_bytes()));
    b.extend(b"data");
    b.extend((n * 2).to_le_bytes());
    for i in 0..n {
        b.extend((((i as f64 / sr as f64 * freq * std::f64::consts::TAU).sin() * 12000.0) as i16).to_le_bytes());
    }
    b
}

fn put(p: &Path, b: &[u8]) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, b).unwrap();
}

struct Fx {
    dir: tempfile::TempDir,
    _drive: Option<tempfile::TempDir>,
    core: Core,
    stick: PathBuf,
    a: i64,
    b: i64,
}

const ONE: &str = "Contents/Artist A/Album X/One.wav";
const TWO: &str = "Contents/Artist A/Album X/Two.wav";
const THREE: &str = "Contents/music/Artist B/Three.wav";

fn setup() -> Fx {
    let dir = tempfile::tempdir().unwrap();
    let music = dir.path().join("music");
    // SUMMIT_TEST_DRIVE: a scratch FAT32 / exFAT image that is mounted there (what sticks are).
    let drive = std::env::var_os("SUMMIT_TEST_DRIVE").map(|d| tempfile::tempdir_in(d).unwrap());
    let stick = drive.as_ref().map_or(dir.path(), |d| d.path()).join("STICK");
    std::fs::create_dir_all(&stick).unwrap();
    put(&music.join("Artist A/Album X/One.wav"), &wav(6.0, 440.0));
    put(&music.join("Artist A/Album X/Two.wav"), &wav(7.0, 550.0));
    put(&music.join("Artist B/Three.wav"), &wav(8.0, 660.0));
    let core = Core::open(dir.path().join("data/core.db")).unwrap();
    core.scanner.options.lock().unwrap().min_duration_ms = 2_000;
    let folder = core.db.write(|c| library::add_watch_folder(c, music.to_str().unwrap())).unwrap();
    core.scanner.scan_folder(folder).unwrap();
    let (a, b) = core
        .db
        .write(|c| {
            let ids: Vec<i64> = ["One", "Two", "Three"].iter().map(|t| c.query_row("SELECT t.id FROM tracks t JOIN files f ON f.id = t.file_id WHERE f.path LIKE '%/' || ? || '.wav'", [t], |r| r.get(0))).collect::<Result<_, _>>()?;
            let a = library::create_playlist(c, "Warmup", "playlist", None, None)?;
            library::set_playlist_tracks(c, a, &ids[0..2])?;
            let b = library::create_playlist(c, "Peak", "playlist", None, None)?;
            library::set_playlist_tracks(c, b, &[ids[2]])?;
            Ok((a, b))
        })
        .unwrap();
    Fx { dir, _drive: drive, core, stick, a, b }
}

impl Fx {
    fn run_until(&self, pls: &[i64], opts: usb::UsbOptions, stop: Arc<AtomicBool>) -> Result<usb::Report, String> {
        let sel = model::Selection { playlists: pls.to_vec(), tracks: vec![] };
        usb::export(&self.core.db, &sel, &self.stick, &usb::UsbOptions { verify: true, ..opts }, Arc::new(Mutex::new(Default::default())), stop)
    }
    fn run(&self, pls: &[i64]) -> usb::Report {
        self.run_opts(pls, usb::UsbOptions::default())
    }
    fn run_opts(&self, pls: &[i64], opts: usb::UsbOptions) -> usb::Report {
        let r = self.run_until(pls, opts, Default::default()).unwrap();
        let v = r.verify.as_ref().unwrap();
        assert!(v.ok, "{}", serde_json::to_string_pretty(v).unwrap());
        r
    }
    fn at(&self, p: &str) -> PathBuf {
        self.stick.join(p.trim_start_matches('/'))
    }
    fn anlz(&self, song: &str) -> PathBuf {
        self.at(&rbox_core::share::anlz_dir_usb(&format!("/{song}")))
    }
    /// Change a song in the library: its analysis is written again.
    fn new_cue(&self, name: &str) {
        self.core
            .db
            .write(|c| {
                let id: i64 = c.query_row("SELECT t.id FROM tracks t JOIN files f ON f.id = t.file_id WHERE f.path LIKE '%/' || ? || '.wav'", [name], |r| r.get(0))?;
                let n = library::cues(c, id)?.len() as f64;
                library::set_cues(c, id, &[library::Cue { id: 0, kind: "hot".into(), slot: Some(0), start_ms: 250.0 + n * 100.0, end_ms: None, name: None, color: None, source: "user".into() }])
            })
            .unwrap();
    }
}

/// Files that aren't Summit's, with what is in them (a link: where it leads).
#[derive(Default)]
struct Theirs(BTreeMap<PathBuf, Vec<u8>>);

impl Theirs {
    fn add(&mut self, p: PathBuf, b: &[u8]) {
        put(&p, b);
        self.0.insert(p, b.to_vec());
    }
    fn link(&mut self, p: PathBuf, to: &Path) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        if std::os::unix::fs::symlink(to, &p).is_err() {
            return self.add(p, b"no links on this drive"); // FAT
        }
        self.0.insert(p, to.as_os_str().as_encoded_bytes().to_vec());
    }
    #[track_caller]
    fn check(&self, when: &str) {
        for (p, b) in &self.0 {
            let now = match std::fs::symlink_metadata(p) {
                Ok(m) if m.is_symlink() => std::fs::read_link(p).unwrap().as_os_str().as_encoded_bytes().to_vec(),
                Ok(_) => std::fs::read(p).unwrap(),
                Err(_) => panic!("{when}: {} is GONE", p.display()),
            };
            assert!(now == *b, "{when}: {} was CHANGED", p.display());
        }
    }
}

/// A stick with music, analysis, covers and half-written names of someone else on every path Summit would use.
fn full_of_theirs(fx: &Fx) -> Theirs {
    let mut t = Theirs::default();
    let source = std::fs::read(fx.dir.path().join("music/Artist A/Album X/One.wav")).unwrap();
    let mut same_size = source.clone();
    same_size.iter_mut().skip(44).for_each(|x| *x ^= 0x55);
    t.add(fx.at(ONE), &same_size);
    t.add(fx.at("Contents/ARTIST A/ALBUM X/TWO.WAV"), b"their two, in other capitals");
    let elsewhere = fx.at("My Music/three.wav");
    t.add(elsewhere.clone(), b"their three");
    t.link(fx.at(THREE), &elsewhere);
    for s in [ONE, TWO, THREE] {
        for f in ["ANLZ0000.DAT", "ANLZ0000.EXT", "ANLZ0000.2EX"] {
            t.add(fx.anlz(s).join(f), format!("their analysis of {s}").as_bytes());
        }
        t.add(fx.at(s).with_extension("summit-part"), b"not a part of Summit's");
    }
    t.add(fx.at("PIONEER/rekordbox/export.pdb.summit-part"), b"theirs");
    t.add(fx.at("PIONEER/Artwork/00001/a1.jpg"), b"their cover");
    t.add(fx.at("PIONEER/MYSETTING.DAT"), b"their settings");
    t.add(fx.at("Contents/Artist A/Album X/notes.txt"), b"notes");
    t.link(fx.at("Contents/Artist A/Album X/nowhere.wav"), Path::new("/nonexistent-summit"));
    t
}

#[test]
fn a_stick_full_of_other_files_keeps_every_one() {
    let fx = setup();
    let t = full_of_theirs(&fx);
    let r = fx.run(&[fx.a, fx.b]);
    t.check("export");
    assert_eq!(r.added, 3);
    assert!(fx.at("Contents/Artist A/Album X/One (2).wav").is_file(), "the song goes beside theirs");
    fx.run(&[fx.b]);
    t.check("another selection");
    assert!(!fx.at("Contents/Artist A/Album X/One (2).wav").exists(), "Summit's own copy goes");
    fx.run(&[fx.a]);
    t.check("and back");
    fx.new_cue("One");
    fx.run(&[fx.a]);
    t.check("new analysis");
    // The song itself changes.
    put(&fx.dir.path().join("music/Artist A/Album X/One.wav"), &wav(6.5, 300.0));
    fx.core.scanner.scan_all_with(false).unwrap();
    fx.run(&[fx.a, fx.b]);
    t.check("a changed song");
    let empty = fx.core.db.write(|c| library::create_playlist(c, "Empty", "playlist", None, None)).unwrap();
    fx.run(&[empty]);
    t.check("everything taken off");
}

/// Stopped at every place it can be (each flush fails once, as when the stick is pulled out), then another selection.
#[test]
fn a_stop_anywhere_keeps_every_one() {
    let mut stops = 0;
    for nth in (1..200).step_by(3) {
        let fx = setup();
        let t = full_of_theirs(&fx);
        let mut n = 0;
        flush::watch(Some(Box::new(move |_| {
            n += 1;
            if n >= nth { Err(std::io::Error::from_raw_os_error(5)) } else { Ok(()) }
        })));
        let r = fx.run_until(&[fx.a, fx.b], Default::default(), Default::default());
        flush::watch(None);
        t.check("stopped");
        let done = r.is_ok();
        stops += usize::from(!done);
        // The library Summit was changing over isn't rekordbox's.
        assert!(!usb::foreign_export(&fx.stick), "stop {nth}: Summit doesn't know its own databases");
        fx.run(&[fx.b]);
        t.check("another selection after the stop");
        let mut left = vec![];
        let mut dirs = vec![fx.at("Contents"), fx.at("PIONEER/SUMMIT"), fx.at("PIONEER/USBANLZ")];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                if e.file_type().unwrap().is_dir() { dirs.push(e.path()) } else if !t.0.contains_key(&e.path()) { left.push(e.path().strip_prefix(&fx.stick).unwrap().display().to_string()) }
            }
        }
        left.sort();
        // (Their Two is under other capitals: the same file here)
        left.retain(|f| !f.ends_with("TWO.WAV") && !f.contains("/._")); // (`._x`: macOS keeps attributes there on FAT)
        let (anlz, left): (Vec<_>, Vec<_>) = left.into_iter().partition(|f| f.contains("USBANLZ"));
        assert_eq!(anlz.len(), 3, "stop {nth}: {anlz:?}");
        assert_eq!(left, ["Contents/music/Artist B/Three (2).wav", "PIONEER/SUMMIT/manifest.json"], "stop {nth}: Summit's own files are cleaned up");
        if done { break }
    }
    assert!(stops > 8, "{stops}");
}

/// Someone else's file appears on the name while the export runs.
#[test]
fn a_file_that_appears_meanwhile_stays() {
    let fx = setup();
    let (one, mut there) = (fx.at(ONE), false);
    let p = one.clone();
    flush::watch(Some(Box::new(move |f| {
        if !there && f.ends_with("One.wav") { there = true; put(&p, b"theirs, just now") }
        Ok(())
    })));
    let r = fx.run_until(&[fx.a], Default::default(), Default::default());
    flush::watch(None);
    assert!(there_is(&r), "{r:?}");
    assert_eq!(std::fs::read(&one).unwrap(), b"theirs, just now");
    fx.run(&[fx.a]);
    fx.run(&[fx.b]);
    assert_eq!(std::fs::read(&one).unwrap(), b"theirs, just now");
}
fn there_is(r: &Result<usb::Report, String>) -> bool {
    r.as_ref().is_err_and(|e| e.contains("isn't Summit's") || e.contains("exists"))
}

/// Files Summit wrote and someone changed since are theirs now: a song replaced on the stick, cues a player saved.
#[test]
fn what_changed_since_is_theirs() {
    let fx = setup();
    fx.run(&[fx.a]);
    let mut t = Theirs::default();
    let mut same_size = std::fs::read(fx.at(ONE)).unwrap();
    same_size[5000] ^= 1;
    t.add(fx.at(ONE), &same_size);
    t.add(fx.anlz(TWO).join("ANLZ0000.EXT"), b"with the cues a player saved");
    // (The read-back says that their analysis isn't what Summit meant: nothing to do about it.)
    let r = fx.run_until(&[fx.a], Default::default(), Default::default()).unwrap();
    assert_eq!(r.unchanged, 2);
    t.check("nothing to do");
    fx.new_cue("Two");
    fx.run(&[fx.a]);
    t.check("a new analysis of the song a player changed");
    assert!(fx.at("Contents/Artist A/Album X/Two (2).wav").is_file());
    let r = fx.run(&[fx.b]);
    t.check("taken off");
    assert!(r.left_alone.contains(&format!("/{ONE}")), "it is said: {:?}", r.left_alone);
}

/// B: rekordbox rewrote the stick after Summit. It asks again, touches nothing of it, and keeps its databases.
#[test]
fn a_library_rekordbox_took_over_is_foreign() {
    let fx = setup();
    fx.run(&[fx.a]);
    assert!(!usb::foreign_export(&fx.stick));
    let mut t = Theirs::default();
    let db = fx.at("PIONEER/rekordbox/export.pdb");
    let old = std::fs::read(&db).unwrap();
    let mut theirs = old.clone();
    let end = theirs.len() - 1;
    theirs[end] ^= 1;
    std::fs::write(&db, &theirs).unwrap();
    assert!(usb::foreign_export(&fx.stick), "same size, other content");
    for s in [ONE, TWO] {
        t.add(fx.at(s), &std::fs::read(fx.at(s)).unwrap());
        for f in ["ANLZ0000.DAT", "ANLZ0000.EXT", "ANLZ0000.2EX"] {
            t.add(fx.anlz(s).join(f), &std::fs::read(fx.anlz(s).join(f)).unwrap());
        }
    }
    t.add(fx.at("Contents/Other/Song.mp3"), b"rekordbox put it here");
    let e = fx.run_until(&[fx.b], Default::default(), Default::default()).unwrap_err();
    assert!(e.starts_with("foreign_export"), "{e}");
    assert_eq!(std::fs::read(&db).unwrap(), theirs);
    fx.new_cue("One");
    let r = fx.run_opts(&[fx.b], usb::UsbOptions { replace_foreign: true, ..Default::default() });
    t.check("replaced");
    let kept = fx.at(r.replaced_kept.as_deref().expect("a copy of their library"));
    assert_eq!(std::fs::read(kept.join("export.pdb")).unwrap(), theirs);
    assert!(!usb::foreign_export(&fx.stick), "it is Summit's again");
    // rekordbox's write-ahead file: changes that aren't in the database yet.
    put(&fx.at("PIONEER/rekordbox/exportLibrary.db-wal"), b"changes");
    assert!(usb::foreign_export(&fx.stick));
}

/// A stick an older Summit wrote (no marks): it doesn't ask, and tells by size and age.
#[test]
fn an_old_summit_stick_goes_on_without_a_question() {
    let fx = setup();
    let age = |p: &Path, secs: i64| {
        let t = std::time::SystemTime::now() - std::time::Duration::from_secs((100_000 - secs) as u64);
        std::fs::File::options().write(true).open(p).unwrap().set_modified(t).unwrap();
    };
    let make_old = || {
        fx.run(&[fx.a]);
        let p = fx.at(usb::MANIFEST);
        let mut v: serde_json::Value = serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap();
        for k in ["files", "databases", "unmarked_before", "run"] { v.as_object_mut().unwrap().remove(k); }
        v["version"] = 1.into();
        std::fs::write(&p, v.to_string()).unwrap();
        for s in [ONE, TWO] {
            age(&fx.at(s), 0);
            for f in ["ANLZ0000.DAT", "ANLZ0000.EXT", "ANLZ0000.2EX"] { age(&fx.anlz(s).join(f), 10); }
        }
        for f in ["export.pdb", "exportExt.pdb", "exportLibrary.db"] { age(&fx.at("PIONEER/rekordbox").join(f), 20); }
        age(&p, 30);
    };
    make_old();
    assert!(!usb::foreign_export(&fx.stick), "an ordinary old stick asks nothing");
    fx.new_cue("One");
    let r = fx.run(&[fx.a]);
    assert_eq!((r.updated, r.copied_bytes), (1, 0), "its analysis is replaced in place");
    let r = fx.run(&[fx.b]);
    assert!(!fx.at(ONE).exists() && !fx.at(TWO).exists(), "its songs can go");
    assert!(fx.anlz(TWO).join("ANLZ0000.DAT").exists() && !r.left_alone.is_empty(), "an analysis without a noted size stays, and it is said");

    // Another song of the same size put there later, and a database rekordbox wrote later.
    std::fs::remove_dir_all(&fx.stick).unwrap();
    std::fs::create_dir_all(&fx.stick).unwrap();
    make_old();
    let mut t = Theirs::default();
    let mut other = std::fs::read(fx.at(ONE)).unwrap();
    other[3000] ^= 9;
    t.add(fx.at(ONE), &other);
    fx.run(&[fx.b]);
    t.check("a newer song of the same size");
    std::fs::remove_dir_all(&fx.stick).unwrap();
    std::fs::create_dir_all(&fx.stick).unwrap();
    make_old();
    age(&fx.at("PIONEER/rekordbox/export.pdb"), 5000);
    assert!(usb::foreign_export(&fx.stick), "rekordbox wrote after Summit");
}

/// G: an XML file is replaced only when the user said so, and a Music / iTunes library never.
#[test]
fn an_xml_is_never_replaced_unasked() {
    use serde_json::json;
    let fx = setup();
    let xml = fx.dir.path().join("mine.xml");
    let start = |replace: bool| -> Result<(), String> {
        api::call(&fx.core.db, "export.start", &json!({"target": {"kind": "rekordbox_xml", "location": xml}, "playlists": [fx.a], "options": {"replace_xml": replace}}))?;
        loop {
            let p = api::call(&fx.core.db, "export.progress", &json!({})).unwrap();
            if p["running"] == false {
                return p["progress"]["error"].as_str().map_or(Ok(()), |e| Err(e.to_string()));
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    std::fs::write(&xml, b"<DJ_PLAYLISTS>theirs</DJ_PLAYLISTS>").unwrap();
    assert!(start(false).unwrap_err().starts_with("xml_exists"));
    assert_eq!(std::fs::read(&xml).unwrap(), b"<DJ_PLAYLISTS>theirs</DJ_PLAYLISTS>");
    start(true).unwrap();
    assert!(std::fs::read_to_string(&xml).unwrap().contains("Summit"));
    let itunes = "<?xml version=\"1.0\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple Computer//DTD PLIST 1.0//EN\">\n<plist version=\"1.0\"><dict><key>Library Persistent ID</key></dict></plist>";
    let utf16: Vec<u8> = itunes.encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
    for b in [itunes.as_bytes(), &utf16, b"bplist00\x01"] {
        std::fs::write(&xml, b).unwrap();
        assert!(start(true).unwrap_err().contains("iTunes"));
        assert_eq!(std::fs::read(&xml).unwrap(), b);
    }
    std::fs::remove_file(&xml).unwrap();
    start(false).unwrap();
    assert_eq!(std::fs::read_dir(fx.dir.path()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains(".part")).count(), 0);
}
