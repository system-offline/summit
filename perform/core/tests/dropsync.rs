//! [dropsync] `lighting.sync_refs`: the active grid, stored drop sections and drop cues of a track
//! (the numbers of track 2035, Tunes Since '89).
use serde_json::json;
use summit_core::{api, Core};

#[test]
fn sync_refs_grid_drops_and_cues() {
    let dir = std::env::temp_dir().join(format!("summit-core-dropsync-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let core = Core::open(dir.join("core.db")).unwrap();
    core.db
        .write(|c| {
            c.execute_batch(
                "INSERT INTO tracks (id, uid, title, bpm, added_at, updated_at) VALUES (2035, '5753f02fe7cb4b52', 'Tunes Since ''89', 133.0, 0, 0);
                 INSERT INTO beatgrids (track_id, source, is_active, bpm, first_beat_ms, created_at, updated_at) VALUES (2035, 'analyzed', 0, 133.0, 17.014, 0, 0);
                 INSERT INTO beatgrids (track_id, source, imported_from, is_active, bpm, first_beat_ms, created_at, updated_at) VALUES (2035, 'imported', 'rekordbox', 1, 133.0, 0.0, 0, 0);
                 INSERT INTO segments (track_id, level, start_ms, end_ms, kind) VALUES
                   (2035, 'section', 0, 45125.8, 'intro'), (2035, 'section', 45125.8, 73998.0, 'drop'), (2035, 'section', 115501.7, 146178.4, 'drop'),
                   (2035, 'phrase', 43325.3, 57761.4, NULL);
                 INSERT INTO cues (track_id, kind, slot, start_ms, name, source, created_at, updated_at) VALUES
                   (2035, 'hot', 0, 17.0, 'Mix in', 'analyzed', 0, 0), (2035, 'hot', 3, 43325.3, 'Drop 1', 'analyzed', 0, 0),
                   (2035, 'memory', NULL, 115505.7, 'Drop', 'analyzed', 0, 0), (2035, 'hot', 5, 187686.2, 'Break', 'analyzed', 0, 0);",
            )?;
            Ok(())
        })
        .unwrap();
    let r = api::call(&core, "lighting.sync_refs", &json!({"uids": ["5753f02fe7cb4b52", "nope"]})).unwrap();
    assert!(r.get("nope").is_none());
    let t = &r["5753f02fe7cb4b52"];
    // [onebar] the import is a BPM without a beat 1: the deck plays, and the lighting compares with, the analysed grid
    assert_eq!(t["grid"]["source"], json!("analyzed"));
    assert_eq!(t["grid"]["first_beat_ms"], json!(17.014));
    assert_eq!(t["grid"]["dynamic"], json!(false));
    let hash = t["grid"]["hash"].as_str().unwrap().to_string();
    assert_eq!(hash.len(), 16);
    assert_eq!(t["analysis_drops"], json!([45125.8, 115501.7]));
    assert_eq!(t["cues"], json!([{"ms": 43325.3, "name": "Drop 1", "slot": 3, "source": "analyzed"}, {"ms": 115505.7, "name": "Drop", "slot": null, "source": "analyzed"}]));
    // another grid on the deck = another hash; the user's unnamed hot cue D counts as a drop cue
    core.db
        .write(|c| {
            c.execute_batch(
                "UPDATE beatgrids SET is_active = 0 WHERE track_id = 2035;
                 INSERT INTO beatgrids (track_id, source, is_active, bpm, first_beat_ms, created_at, updated_at) VALUES (2035, 'user', 1, 133.0, 468.1, 0, 0);
                 UPDATE cues SET name = NULL, source = 'user', start_ms = 43308.3 WHERE track_id = 2035 AND slot = 3;",
            )?;
            Ok(())
        })
        .unwrap();
    let r = api::call(&core, "lighting.sync_refs", &json!({"uids": ["5753f02fe7cb4b52"]})).unwrap();
    let t = &r["5753f02fe7cb4b52"];
    assert_ne!(t["grid"]["hash"].as_str().unwrap(), hash);
    assert_eq!(t["cues"][0], json!({"ms": 43308.3, "name": "", "slot": 3, "source": "user"}));
    let _ = std::fs::remove_dir_all(&dir);
}
