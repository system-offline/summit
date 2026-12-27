//! Analysis queue + manual grid/key overrides (user values are never replaced by re-analysis).
mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use summit_core::jobs::{Analyzer, Context, Input, Output, WaveformOut};
use summit_core::library::{self, Beatgrid, KeyResult, TempoMarker};
use summit_core::Core;

struct FakeGrid {
    version: u32,
    bpm: f64,
    runs: Arc<AtomicUsize>,
}
impl Analyzer for FakeGrid {
    fn kind(&self) -> &str {
        "beatgrid"
    }
    fn version(&self) -> u32 {
        self.version
    }
    fn run(&self, input: Input<'_>, _cx: &Context<'_>) -> Result<Output, String> {
        let Input::Pcm(p) = input else {
            return Err("wanted pcm".into());
        };
        assert!(
            p.duration_s() > 2.9 && p.duration_s() < 3.1,
            "decoded {}",
            p.duration_s()
        );
        self.runs.fetch_add(1, Ordering::Relaxed);
        Ok(Output::Many(vec![
            Output::Beatgrid(Beatgrid {
                id: 0,
                source: String::new(),
                imported_from: None,
                analyzer_version: None,
                is_active: false,
                bpm: self.bpm,
                first_beat_ms: 12.5,
                beats_per_bar: 4,
                markers: vec![],
                confidence: Some(0.9),
                static_grid: None,
            }),
            Output::Key(KeyResult {
                source: String::new(),
                key: "5A".into(),
                confidence: Some(0.8),
                alternatives: None,
                analyzer_version: None,
                is_active: false,
            }),
            Output::Loudness {
                integrated_lufs: -8.0,
                true_peak_db: Some(-0.1),
                lra: None,
            },
            Output::Waveforms(vec![WaveformOut {
                resolution: "overview".into(),
                format: "rgb3band_u8".into(),
                bins_per_second: 10.0,
                data: vec![1, 2, 3],
            }]),
        ]))
    }
}

struct Broken;
impl Analyzer for Broken {
    fn kind(&self) -> &str {
        "structure"
    }
    fn version(&self) -> u32 {
        1
    }
    fn wants_pcm(&self) -> bool {
        false
    }
    fn run(&self, input: Input<'_>, _cx: &Context<'_>) -> Result<Output, String> {
        assert!(matches!(input, Input::Path(_)));
        Err("no structure today".into())
    }
}

fn setup() -> (tempfile::TempDir, Core, i64) {
    let dir = tempfile::tempdir().unwrap();
    let music = dir.path().join("m");
    common::write_wav(&music.join("A/B/Track.wav"), 3.0, 440.0);
    let core = Core::open(dir.path().join("core.db")).unwrap();
    core.scanner.options.lock().unwrap().min_duration_ms = 1000;
    let f = core
        .db
        .write(|c| library::add_watch_folder(c, music.to_str().unwrap()))
        .unwrap();
    core.scanner.scan_folder(f).unwrap();
    (dir, core, 1)
}

#[test]
fn queue_runs_stores_and_respects_versions() {
    let (_d, core, t) = setup();
    let runs = Arc::new(AtomicUsize::new(0));
    core.analysis.register(Arc::new(FakeGrid {
        version: 1,
        bpm: 128.0,
        runs: runs.clone(),
    }));
    core.analysis.register(Arc::new(Broken));
    assert_eq!(core.analysis.enqueue(&[], &[], 0, false).unwrap(), 2);
    assert_eq!(
        core.analysis.run_until_empty().unwrap(),
        1,
        "one track claimed once for both kinds"
    );
    let tr = core.db.read(|c| library::track(c, t)).unwrap().unwrap();
    assert_eq!(
        (tr.row.bpm, tr.bpm_source.as_deref()),
        (Some(128.0), Some("analyzed"))
    );
    assert_eq!(tr.row.key.as_deref(), Some("5A"));
    assert_eq!(tr.row.lufs, Some(-8.0));
    assert!(core
        .db
        .read(|c| library::waveform(c, t, "overview"))
        .unwrap()
        .is_some());
    let st = core.analysis.status().unwrap();
    assert_eq!(st.counts["beatgrid"]["done"], 1);
    assert_eq!(st.counts["structure"]["failed"], 1);
    let err = tr
        .analysis
        .iter()
        .find(|a| a["kind"] == "structure")
        .unwrap()["error"]
        .clone();
    assert_eq!(err, "no structure today");

    // Same version: nothing to do (except the failed one, which is retried).
    assert_eq!(
        core.analysis
            .enqueue(&[], &["beatgrid".into()], 0, false)
            .unwrap(),
        0
    );
    // New analyzer version: re-queued.
    core.analysis.register(Arc::new(FakeGrid {
        version: 2,
        bpm: 127.0,
        runs: runs.clone(),
    }));
    assert_eq!(
        core.analysis
            .enqueue(&[], &["beatgrid".into()], 0, false)
            .unwrap(),
        1
    );
    core.analysis.run_until_empty().unwrap();
    assert_eq!(runs.load(Ordering::Relaxed), 2);
    assert_eq!(
        core.db
            .read(|c| library::track(c, t))
            .unwrap()
            .unwrap()
            .row
            .bpm,
        Some(127.0)
    );

    // Background workers.
    core.analysis
        .enqueue(&[], &["beatgrid".into()], 5, true)
        .unwrap();
    core.analysis.start(2);
    let t0 = std::time::Instant::now();
    while runs.load(Ordering::Relaxed) < 3 && t0.elapsed().as_secs() < 10 {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    core.analysis.stop();
    assert_eq!(runs.load(Ordering::Relaxed), 3);
}

#[test]
fn user_grid_and_key_survive_reanalysis_and_reset_works() {
    let (_d, core, t) = setup();
    let runs = Arc::new(AtomicUsize::new(0));
    core.analysis.register(Arc::new(FakeGrid {
        version: 1,
        bpm: 128.0,
        runs: runs.clone(),
    }));
    core.analysis.enqueue(&[], &[], 0, false).unwrap();
    core.analysis.run_until_empty().unwrap();

    // The user fixes the grid (a dynamic one with a user-placed marker) and the key.
    let user = Beatgrid {
        id: 0,
        source: "user".into(),
        imported_from: None,
        analyzer_version: None,
        is_active: false,
        bpm: 126.0,
        first_beat_ms: 40.0,
        beats_per_bar: 4,
        markers: vec![
            TempoMarker {
                position_ms: 40.0,
                bpm: 126.0,
                beat_in_bar: 1,
                flags: library::MARKER_USER,
            },
            TempoMarker {
                position_ms: 60000.0,
                bpm: 125.5,
                beat_in_bar: 1,
                flags: 0,
            },
        ],
        confidence: None,
        static_grid: None,
    };
    let (_, active) = core
        .db
        .write(|c| library::put_grid(c, t, "user", &user))
        .unwrap();
    assert!(active);
    core.db
        .write(|c| {
            library::put_key(
                c,
                t,
                "user",
                &KeyResult {
                    source: "user".into(),
                    key: "6A".into(),
                    confidence: None,
                    alternatives: None,
                    analyzer_version: None,
                    is_active: false,
                },
            )
        })
        .unwrap();
    let tr = core.db.read(|c| library::track(c, t)).unwrap().unwrap();
    assert_eq!(
        (tr.row.bpm, tr.bpm_source.as_deref(), tr.grid_locked),
        (Some(126.0), Some("user"), true)
    );
    assert_eq!((tr.row.key.as_deref(), tr.key_locked), (Some("6A"), true));

    // Re-analysis stores a new analyzed grid but doesn't activate it.
    core.analysis.register(Arc::new(FakeGrid {
        version: 2,
        bpm: 129.0,
        runs: runs.clone(),
    }));
    core.analysis.enqueue(&[], &[], 0, true).unwrap();
    core.analysis.run_until_empty().unwrap();
    let grids = core.db.read(|c| library::grids(c, t)).unwrap();
    assert_eq!(grids.len(), 2);
    let active = grids.iter().find(|g| g.is_active).unwrap();
    assert_eq!(active.source, "user");
    assert_eq!(
        active.markers, user.markers,
        "markers round-trip, flags included"
    );
    assert_eq!(
        grids.iter().find(|g| g.source == "analyzed").unwrap().bpm,
        129.0
    );
    let tr = core.db.read(|c| library::track(c, t)).unwrap().unwrap();
    assert_eq!(
        (tr.row.bpm, tr.row.key.as_deref()),
        (Some(126.0), Some("6A"))
    );

    // Reset to analyzed: the analyzed values come back; the user's grid is kept unless discarded.
    core.db
        .write(|c| {
            library::reset_grid(c, t, false)?;
            library::reset_key(c, t, false)
        })
        .unwrap();
    let tr = core.db.read(|c| library::track(c, t)).unwrap().unwrap();
    assert_eq!(
        (tr.row.bpm, tr.bpm_source.as_deref(), tr.grid_locked),
        (Some(129.0), Some("analyzed"), false)
    );
    assert_eq!(
        (
            tr.row.key.as_deref(),
            tr.key_source.as_deref(),
            tr.key_locked
        ),
        (Some("5A"), Some("analyzed"), false)
    );
    assert_eq!(core.db.read(|c| library::grids(c, t)).unwrap().len(), 2);
    // ... and back to the user's.
    core.db
        .write(|c| library::activate_grid(c, t, "user"))
        .unwrap();
    assert_eq!(
        core.db
            .read(|c| library::track(c, t))
            .unwrap()
            .unwrap()
            .row
            .bpm,
        Some(126.0)
    );

    // Lock without editing: the analyzed grid stays put on re-analysis.
    core.db
        .write(|c| {
            library::reset_grid(c, t, true)?;
            library::set_grid_locked(c, t, true)
        })
        .unwrap();
    core.analysis.register(Arc::new(FakeGrid {
        version: 3,
        bpm: 130.0,
        runs,
    }));
    core.analysis.enqueue(&[], &[], 0, false).unwrap();
    core.analysis.run_until_empty().unwrap();
    let tr = core.db.read(|c| library::track(c, t)).unwrap().unwrap();
    assert_eq!(
        (tr.row.bpm, tr.bpm_source.as_deref()),
        (Some(129.0), Some("user")),
        "locking adopted the analyzed grid; re-analysis can't move it"
    );
    let analyzed = core
        .db
        .read(|c| library::grids(c, t))
        .unwrap()
        .into_iter()
        .find(|g| g.source == "analyzed")
        .unwrap();
    assert_eq!(
        (analyzed.bpm, analyzed.is_active),
        (130.0, false),
        "the new analysis is kept alongside"
    );
}

#[test]
fn api_round_trip() {
    let (_d, core, _t) = setup();
    let call = |m: &str, p: &str| -> serde_json::Value {
        let v: serde_json::Value =
            serde_json::from_str(&summit_core::api::call_json(&core, m, p)).unwrap();
        assert!(v.get("error").is_none(), "{m}: {v}");
        v["ok"].clone()
    };
    let list = call("tracks.list", "{}");
    let uid = list[0]["uid"].as_str().unwrap().to_string();
    call(
        "grid.set",
        &format!(r#"{{"uid": "{uid}", "grid": {{"bpm": 125, "first_beat_ms": 10}}}}"#),
    );
    call("key.set", &format!(r#"{{"uid": "{uid}", "key": "F#m"}}"#));
    call(
        "tracks.update",
        &format!(r#"{{"uid": "{uid}", "fields": {{"label": "Toolroom"}}}}"#),
    );
    call("tracks.like", &format!(r#"{{"uid": "{uid}"}}"#));
    let pl = call("playlists.create", r#"{"name": "Peak"}"#)["id"]
        .as_i64()
        .unwrap();
    call(
        "playlists.add",
        &format!(r#"{{"id": {pl}, "tracks": [1]}}"#),
    );
    call(
        "cues.set",
        &format!(
            r#"{{"uid": "{uid}", "cues": [{{"kind": "hot", "slot": 0, "start_ms": 500}}, {{"kind": "memory", "start_ms": 900, "end_ms": 1900}}]}}"#
        ),
    );
    call(
        "shows.put",
        &format!(
            r#"{{"uid": "{uid}", "show": {{"style": "club", "data": {{"version": 1, "tracks": []}}}}}}"#
        ),
    );
    call(
        "shows.put",
        &format!(
            r#"{{"uid": "{uid}", "show": {{"source": "edited", "data": {{"version": 1, "tracks": [1]}}}}}}"#
        ),
    );
    let t = call("tracks.get", &format!(r#"{{"uid": "{uid}"}}"#));
    assert_eq!(t["bpm"], 125.0);
    assert_eq!(t["key"], "11A");
    assert_eq!(t["label"], "Toolroom");
    assert_eq!(t["liked"], true);
    assert_eq!(t["has_show"], true);
    assert_eq!(t["cues"].as_array().unwrap().len(), 2);
    assert_eq!(t["shows"].as_array().unwrap().len(), 2);
    assert_eq!(
        call("shows.get", &format!(r#"{{"uid": "{uid}"}}"#))["tracks"][0],
        1
    );
    assert_eq!(
        call("playlists.tracks", &format!(r#"{{"id": {pl}}}"#))
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let venue = r#"{"venue": {"name": "MAIN", "is_default": true, "fixtures": [
        {"name": "Wedge 1", "manufacturer": "Chauvet", "model": "Rockwedge", "mode": "7ch", "kind": "par", "channels": [], "universe": 0, "address": 1},
        {"name": "Bar 1", "manufacturer": "Chauvet", "model": "Bar", "mode": "", "kind": "bar", "channels": [], "universe": 0, "address": 20, "position": [0.0, 2.0, 1.0]}],
        "groups": [{"name": "wedges", "fixtures": ["Wedge 1"]}, {"name": "all", "fixtures": ["Wedge 1", "Bar 1"]}]}}"#;
    call("venues.put", venue);
    let v = call("venues.get", "{}");
    assert_eq!(v["name"], "MAIN");
    assert_eq!(v["groups"][1]["fixtures"][1], "Bar 1");
    assert_eq!(v["fixtures"][1]["position"][1], 2.0);
    let err: serde_json::Value =
        serde_json::from_str(&summit_core::api::call_json(&core, "nope", "{}")).unwrap();
    assert!(err["error"].as_str().unwrap().contains("unknown method"));
    let status = call("status", "{}");
    assert_eq!(status["counts"]["tracks"], 1);
}

/// [crashproof] A slow analyzer that honours cancel (like the neural beat tracker between windows).
struct Slow {
    runs: Arc<AtomicUsize>,
    started: Arc<AtomicUsize>,
}
impl Analyzer for Slow {
    fn kind(&self) -> &str {
        "beatgrid"
    }
    fn version(&self) -> u32 {
        9
    }
    fn wants_pcm(&self) -> bool {
        false
    }
    fn run(&self, _input: Input<'_>, cx: &Context<'_>) -> Result<Output, String> {
        self.started.fetch_add(1, Ordering::SeqCst);
        for _ in 0..20 {
            if cx.cancelled() {
                return Err("cancelled".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        self.runs.fetch_add(1, Ordering::SeqCst);
        Ok(Output::Nothing)
    }
}

/// [crashproof] While a deck plays the app pauses the queue: the running track is cancelled and put back (not
/// failed), nothing starts while paused, and it finishes once resumed. Stop while paused leaves it paused.
#[test]
fn pause_holds_workers_and_requeues_the_running_track() {
    let (_d, core, _t) = setup();
    let runs = Arc::new(AtomicUsize::new(0));
    let started = Arc::new(AtomicUsize::new(0));
    core.analysis.register(Arc::new(Slow { runs: runs.clone(), started: started.clone() }));
    assert_eq!(core.analysis.enqueue(&[], &[], 0, false).unwrap(), 1);
    core.analysis.start(1);
    let wait = |f: &dyn Fn() -> bool| {
        let t0 = std::time::Instant::now();
        while !f() && t0.elapsed().as_secs() < 30 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        f()
    };
    assert!(wait(&|| started.load(Ordering::SeqCst) == 1), "worker picked the track up");
    core.analysis.set_paused(true, Some("playing".into()));
    assert!(wait(&|| core.analysis.status().unwrap().current.is_empty()), "running track cancelled");
    let st = core.analysis.status().unwrap();
    assert!(st.paused);
    assert_eq!(st.paused_reason.as_deref(), Some("playing"));
    assert_eq!(st.counts["beatgrid"].get("queued"), Some(&1), "put back, not failed: {:?}", st.counts);
    assert_eq!(st.counts["beatgrid"].get("failed"), None);
    // held: nothing restarts
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(started.load(Ordering::SeqCst), 1);
    assert_eq!(runs.load(Ordering::SeqCst), 0);
    // stop + start while paused stays paused
    core.analysis.stop();
    core.analysis.start(1);
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(started.load(Ordering::SeqCst), 1);
    // resume: it runs to the end
    core.analysis.set_paused(false, None);
    assert!(wait(&|| runs.load(Ordering::SeqCst) == 1), "finished after resume: {:?} started {}", core.analysis.status().unwrap(), started.load(Ordering::SeqCst));
    core.analysis.stop();
    let st = core.analysis.status().unwrap();
    assert!(!st.paused);
    assert_eq!(st.counts["beatgrid"].get("failed"), Some(&1), "it ran to the end (and found no beat)");
}

/// [crashproof] The app's API: analysis.pause {on, reason} shows in analysis.status.
#[test]
fn pause_api_round_trip() {
    let (_d, core, _t) = setup();
    let call = |m: &str, p: serde_json::Value| summit_core::api::call(&core, m, &p).unwrap();
    call("analysis.pause", serde_json::json!({"on": true, "reason": "playing"}));
    let st = call("analysis.status", serde_json::json!({}));
    assert_eq!(st["paused"], true);
    assert_eq!(st["paused_reason"], "playing");
    call("analysis.pause", serde_json::json!({"on": false}));
    assert_eq!(call("analysis.status", serde_json::json!({}))["paused"], false);
}

/// [perfwave] Records the worker's QoS class and how many tracks run at once.
struct Probe {
    qos: Arc<std::sync::Mutex<Vec<u32>>>,
    live: Arc<AtomicUsize>,
    peak: Arc<AtomicUsize>,
    runs: Arc<AtomicUsize>,
}
impl Analyzer for Probe {
    fn kind(&self) -> &str {
        "beatgrid"
    }
    fn version(&self) -> u32 {
        3
    }
    fn wants_pcm(&self) -> bool {
        false
    }
    fn run(&self, _input: Input<'_>, _cx: &Context<'_>) -> Result<Output, String> {
        #[cfg(target_os = "macos")]
        {
            extern "C" {
                fn qos_class_self() -> u32;
            }
            // SAFETY: reads the calling thread's QoS class.
            self.qos.lock().unwrap().push(unsafe { qos_class_self() });
        }
        let n = self.live.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(n, Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(150));
        self.live.fetch_sub(1, Ordering::SeqCst);
        self.runs.fetch_add(1, Ordering::SeqCst);
        Ok(Output::Nothing)
    }
}

/// [perfwave] Analysis is offline, low priority, parallel across tracks and cached once: the workers run at
/// QOS_CLASS_BACKGROUND (below the UI and the audio thread), 2 workers analyse 2 tracks at the same time, and a
/// track done at the analyzer's version is not queued again.
#[test]
fn workers_are_background_parallel_and_cache_once() {
    let dir = tempfile::tempdir().unwrap();
    let music = dir.path().join("m");
    common::write_wav(&music.join("A/One.wav"), 3.0, 440.0);
    common::write_wav(&music.join("A/Two.wav"), 3.0, 550.0);
    let core = Core::open(dir.path().join("core.db")).unwrap();
    core.scanner.options.lock().unwrap().min_duration_ms = 1000;
    let f = core.db.write(|c| library::add_watch_folder(c, music.to_str().unwrap())).unwrap();
    core.scanner.scan_folder(f).unwrap();
    let p = Probe {
        qos: Arc::new(std::sync::Mutex::new(Vec::new())),
        live: Arc::new(AtomicUsize::new(0)),
        peak: Arc::new(AtomicUsize::new(0)),
        runs: Arc::new(AtomicUsize::new(0)),
    };
    let (qos, peak, runs) = (p.qos.clone(), p.peak.clone(), p.runs.clone());
    core.analysis.register(Arc::new(p));
    assert_eq!(core.analysis.enqueue(&[], &[], 0, false).unwrap(), 2);
    core.analysis.start(2);
    let t0 = std::time::Instant::now();
    while runs.load(Ordering::SeqCst) < 2 && t0.elapsed().as_secs() < 20 {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    core.analysis.stop();
    assert_eq!(runs.load(Ordering::SeqCst), 2);
    assert_eq!(peak.load(Ordering::SeqCst), 2, "two tracks analysed in parallel");
    #[cfg(target_os = "macos")]
    assert!(qos.lock().unwrap().iter().all(|&q| q == 0x09), "QOS_CLASS_BACKGROUND, got {:?}", qos.lock().unwrap());
    let _ = &qos;
    // cached once: nothing to queue at the same version
    assert_eq!(core.analysis.enqueue(&[], &[], 0, false).unwrap(), 0, "done tracks are not queued again");
}

/// An idle worker looks for work every few seconds. Looking must not need the write lock: with another connection
/// in the middle of a write (an import, a tag edit), it returned only after waiting for that write.
#[test]
fn looking_for_work_does_not_take_the_write_lock() {
    let (_d, core, _t) = setup();
    core.analysis.register(Arc::new(Slow { runs: Default::default(), started: Default::default() }));
    let other = rusqlite::Connection::open(core.db.path()).unwrap();
    other.execute_batch("BEGIN IMMEDIATE; UPDATE tracks SET hidden = hidden;").unwrap();
    let t0 = std::time::Instant::now();
    assert_eq!(core.analysis.run_until_empty().unwrap(), 0);
    assert!(t0.elapsed().as_millis() < 500, "waited {:?} for someone else's write", t0.elapsed());
    other.execute_batch("COMMIT").unwrap();
}

struct FixedGrid(Arc<std::sync::Mutex<f64>>);
impl Analyzer for FixedGrid {
    fn kind(&self) -> &str {
        "beatgrid"
    }
    fn version(&self) -> u32 {
        1
    }
    fn run(&self, _: Input<'_>, _: &Context<'_>) -> Result<Output, String> {
        let first = *self.0.lock().unwrap();
        Ok(Output::Beatgrid(serde_json::from_value(serde_json::json!({"bpm": 120.0, "first_beat_ms": first})).unwrap()))
    }
}

/// Sections and cues sit on the grid's bar lines. A new analysis that moved the bar line left them on the old one
/// for good; now they are queued again. The same grid again (or the same bar line named a bar later) is not a move.
#[test]
fn sections_are_made_again_when_the_analysed_bar_line_moves() {
    let (_d, core, t) = setup();
    let first = Arc::new(std::sync::Mutex::new(100.0));
    core.analysis.register(Arc::new(FixedGrid(first.clone())));
    let kinds = vec!["beatgrid".to_string()];
    let structure = |set: Option<&str>| -> String {
        core.db
            .write(|c| {
                if let Some(s) = set {
                    c.execute("INSERT OR REPLACE INTO analysis_state (track_id, kind, version, status, priority, queued_at) VALUES (?1, 'structure', 1, ?2, 0, 0)", rusqlite::params![t, s])?;
                }
                Ok(c.query_row("SELECT status FROM analysis_state WHERE track_id = ?1 AND kind = 'structure'", [t], |r| r.get(0))?)
            })
            .unwrap()
    };
    core.analysis.run_now(t, &kinds).unwrap();
    structure(Some("done"));
    for same in [100.0, 104.0, 2100.0] {
        *first.lock().unwrap() = same;
        core.analysis.run_now(t, &kinds).unwrap();
        assert_eq!(structure(None), "done", "first beat {same} ms");
    }
    *first.lock().unwrap() = 1100.0; // half a bar
    core.analysis.run_now(t, &kinds).unwrap();
    assert_eq!(structure(None), "queued");
}

/// L58: a crash outside an analyzer's own run (the decoder, bookkeeping) fails that song; the worker lives on.
struct Boom;
impl Analyzer for Boom {
    fn kind(&self) -> &str {
        "boom"
    }
    fn version(&self) -> u32 {
        if std::thread::current().name().is_some_and(|n| n.starts_with("summit-analysis")) {
            panic!("test: crash in the worker");
        }
        1
    }
    fn wants_pcm(&self) -> bool {
        false
    }
    fn run(&self, _: Input<'_>, _: &Context<'_>) -> Result<Output, String> {
        Ok(Output::Nothing)
    }
}

#[test]
fn a_crash_does_not_kill_the_worker() {
    let dir = tempfile::tempdir().unwrap();
    let music = dir.path().join("music");
    for i in 0..3 {
        common::write_wav(&music.join(format!("A/B/{i}.wav")), 3.0, 440.0 + i as f64);
    }
    let core = Core::open(dir.path().join("data/core.db")).unwrap();
    core.scanner.options.lock().unwrap().min_duration_ms = 2_000;
    let folder = core.db.write(|c| library::add_watch_folder(c, music.to_str().unwrap())).unwrap();
    core.scanner.scan_folder(folder).unwrap();
    core.analysis.register(Arc::new(Boom));
    core.analysis.enqueue(&[], &["boom".into()], 0, false).unwrap();
    core.analysis.start(1);
    let failed = || -> i64 { core.db.read(|c| Ok(c.query_row("SELECT COUNT(*) FROM analysis_state WHERE kind = 'boom' AND status = 'failed'", [], |r| r.get(0))?)).unwrap() };
    let t0 = std::time::Instant::now();
    while failed() < 3 && t0.elapsed().as_secs() < 20 {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(failed(), 3);
    assert!(core.analysis.running());
    core.analysis.stop();
}

fn states(core: &Core) -> Vec<(String, String, Option<String>)> {
    core.db
        .read(|c| {
            let mut st = c.prepare("SELECT kind, status, error FROM analysis_state ORDER BY kind")?;
            let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
            Ok(v)
        })
        .unwrap()
}

/// P90: a result the database doesn't take has failed and says so; it isn't "running" until the next launch.
#[test]
fn a_result_that_cant_be_saved_has_failed() {
    let (_d, core, _) = setup();
    core.analysis.register(Arc::new(FakeGrid { version: 1, bpm: 128.0, runs: Default::default() }));
    core.analysis.register(Arc::new(Silent("structure")));
    core.db.write(|c| Ok(c.execute_batch("CREATE TRIGGER full BEFORE INSERT ON beatgrids BEGIN SELECT RAISE(ABORT, 'no room'); END")?)).unwrap();
    core.analysis.enqueue(&[], &["beatgrid".into(), "structure".into()], 0, false).unwrap();
    core.analysis.start(1);
    let t0 = std::time::Instant::now();
    while states(&core).iter().any(|s| s.1 == "queued" || s.1 == "running") && t0.elapsed().as_secs() < 5 {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    core.analysis.stop();
    let s = states(&core);
    assert_eq!(s[0].1, "failed", "{s:?}");
    assert!(s[0].2.as_ref().unwrap().contains("couldn't be saved"), "{s:?}");
    assert_eq!(s[1].1, "done", "the other kind is still saved: {s:?}");
}

/// Runs well and finds nothing.
struct Silent(&'static str);
impl Analyzer for Silent {
    fn kind(&self) -> &str {
        self.0
    }
    fn version(&self) -> u32 {
        1
    }
    fn wants_pcm(&self) -> bool {
        false
    }
    fn run(&self, _: Input<'_>, _: &Context<'_>) -> Result<Output, String> {
        Ok(Output::Nothing)
    }
}

/// P95: no beat and no key found is a failure to show, until the song has one from elsewhere.
#[test]
fn a_song_without_a_beat_or_key_says_so() {
    let (_d, core, t) = setup();
    core.analysis.register(Arc::new(Silent("beatgrid")));
    core.analysis.register(Arc::new(Silent("key")));
    core.analysis.enqueue(&[], &["beatgrid".into(), "key".into()], 0, false).unwrap();
    core.analysis.run_until_empty().unwrap();
    let s = states(&core);
    assert!(s.iter().all(|s| s.1 == "failed"), "{s:?}");
    assert!(s[0].2.as_ref().unwrap().contains("beat") && s[1].2.as_ref().unwrap().contains("key"), "{s:?}");
    assert_eq!(core.analysis.enqueue_outdated().unwrap(), 0, "the same analysis isn't run on it again and again");
    assert_eq!(core.analysis.enqueue(&[t], &["key".into()], 0, true).unwrap(), 1, "unless it is asked for");
    core.analysis.run_until_empty().unwrap();
    let g = Beatgrid { id: 0, source: String::new(), imported_from: None, analyzer_version: None, is_active: false, bpm: 128.0, first_beat_ms: 0.0, beats_per_bar: 4, markers: vec![], confidence: None, static_grid: None };
    core.db.write(|c| library::put_grid(c, t, "user", &g)).unwrap();
    let k = KeyResult { source: String::new(), key: "5A".into(), confidence: None, alternatives: None, analyzer_version: None, is_active: false };
    core.db.write(|c| library::put_key(c, t, "user", &k)).unwrap();
    let s = states(&core);
    assert!(s.iter().all(|s| s.1 == "done" && s.2.is_none()), "{s:?}");
}
