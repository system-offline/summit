//! The hub end to end against the pretend world: refresh, the download queue (idempotent, resumable), the inbox,
//! clean-up, and that nothing secret ever reaches disk or a reply. No network, no Keychain, temp folders only.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};
use summit_sources::api;
use summit_sources::http::{Canned, FixtureHttp};
use summit_sources::mock;
use summit_sources::secrets::MemoryStore;
use summit_sources::*;

struct World {
    dir: tempfile::TempDir,
    fx: Arc<FixtureHttp>,
    store: Arc<MemoryStore>,
    hub: Hub,
}

fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let (fx, store) = (mock::fixtures(), mock::signed_in());
    let hub = Hub::new(Config::in_dir(dir.path()), fx.clone(), store.clone());
    World { dir, fx, store, hub }
}

impl World {
    fn reopen(&self) -> Hub {
        Hub::new(Config::in_dir(self.dir.path()), self.fx.clone(), self.store.clone())
    }

    fn follow_all(&self) {
        let lists = self.hub.collections(None, true).unwrap();
        assert_eq!(lists.len(), 5);
        for id in ["soundcloud:likes", "soundcloud:playlist:9001", "bandcamp:purchases", "bandcamp:wishlist"] {
            self.hub.select(id, true).unwrap();
        }
        let r = self.hub.refresh(None);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!((r.done, r.total, r.running), (4, 4, false));
    }

    fn inbox(&self) -> PathBuf {
        PathBuf::from(self.hub.folders().inbox)
    }

    fn call(&self, method: &str, params: Value) -> Value {
        let v: Value = serde_json::from_str(&api::call_json(&self.hub, method, &params.to_string())).unwrap();
        assert!(v.get("error").is_none(), "{method}: {v}");
        v["ok"].clone()
    }
}

fn all_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

#[test]
fn refresh_builds_one_list_with_memberships() {
    let w = world();
    w.follow_all();
    let rows = w.hub.tracks(None, None, false);
    assert_eq!(rows.len(), 6 + 3 + 1, "6 SoundCloud tracks (one in both lists), 3 purchases, 1 wishlist");
    let both = rows.iter().find(|r| r.track.id == "soundcloud:track:1003").unwrap();
    assert_eq!(both.track.collections, ["soundcloud:likes", "soundcloud:playlist:9001"]);
    assert_eq!(both.match_key, "juno marsh|slow engine|");
    assert_eq!(w.hub.tracks(Some("soundcloud:playlist:9001"), None, false).len(), 2);
    assert_eq!(w.hub.tracks(None, Some(Service::Bandcamp), false).len(), 4);
    let lists = w.hub.collections(None, false).unwrap();
    assert!(lists.iter().filter(|c| c.selected).all(|c| c.refreshed_at_ms.is_some()));

    // Hide ("not for my library") and unfollow.
    w.hub.hide(&["soundcloud:track:1003".into()], true);
    assert_eq!(w.hub.tracks(None, None, false).len(), 9);
    assert_eq!(w.hub.tracks(None, None, true).len(), 10);
    w.hub.select("soundcloud:likes", false).unwrap();
    assert_eq!(w.hub.tracks(None, Some(Service::Soundcloud), true).len(), 2, "only the playlist's tracks remain");

    // One list failing does not spoil the others, and says why.
    w.fx.on_first("POST", "https://bandcamp.com/api/fancollection/1/wishlist_items", Canned::json(&json!({ "error": true })));
    let r = w.hub.refresh(None);
    assert_eq!(r.errors.len(), 1);
    assert_eq!((r.errors[0].collection.as_str(), r.errors[0].code.as_str()), ("bandcamp:wishlist", "auth_expired"));
    assert_eq!(w.hub.tracks(None, Some(Service::Bandcamp), false).len(), 4, "the cached wishlist is kept when a read fails");
}

#[test]
fn bandcamp_album_downloads_unzips_and_is_idempotent() {
    let w = world();
    w.follow_all();
    let id = "bandcamp:album:4100".to_string();
    let jobs = w.hub.enqueue(&[id.clone(), id.clone()], false).unwrap();
    assert_eq!((jobs.len(), jobs[0].format.as_str(), jobs[0].state), (2, "alac", JobState::Queued));
    assert_eq!(w.hub.jobs().len(), 1, "asking twice is one job");
    w.hub.run_pending();
    let j = w.hub.job(&id).unwrap();
    assert_eq!(j.state, JobState::Done, "{:?}", j.log);
    let audio: Vec<&StagedFile> = j.files.iter().filter(|f| f.role == "audio").collect();
    assert_eq!(audio.len(), 3);
    assert_eq!(j.files.iter().filter(|f| f.role == "artwork").count(), 1);
    assert!(audio[1].path.ends_with("staging/bandcamp/Mira Halden - Night Works/Mira Halden - Night Works - 02 Copper (Extended Mix).m4a"), "{}", audio[1].path);
    assert_eq!((audio[1].track_number, audio[1].title.as_deref()), (Some(2), Some("Copper (Extended Mix)")));
    for f in &j.files {
        assert_eq!(fs::metadata(&f.path).unwrap().len(), f.bytes);
        assert_eq!(f.sha256.len(), 64);
    }
    assert_eq!(j.bytes_total, Some(j.bytes_done));
    assert!(all_files(&w.dir.path().join("partial")).is_empty(), "no leftovers");

    // Again: nothing is fetched, nothing changes.
    let before = (w.fx.requests().len(), all_files(w.dir.path()).len());
    w.hub.enqueue(&[id.clone()], false).unwrap();
    w.hub.run_pending();
    assert_eq!((w.fx.requests().len(), all_files(w.dir.path()).len()), before);

    // Forced: fetched again, lands on the same files (same content), no "(2)" copies.
    w.hub.enqueue(&[id.clone()], true).unwrap();
    w.hub.run_pending();
    assert_eq!(w.hub.job(&id).unwrap().state, JobState::Done);
    assert_eq!(all_files(w.dir.path()).len(), before.1);

    // Handed on to the library: the ledger entry stops any later download, even after a restart.
    let files = w.hub.job(&id).unwrap().files;
    w.hub.mark_imported(&[id.clone()]);
    for f in &files {
        fs::remove_file(&f.path).unwrap(); // the app moved them away
    }
    let hub2 = w.reopen();
    let n = w.fx.requests().len();
    hub2.enqueue(&[id.clone()], false).unwrap();
    hub2.run_pending();
    assert_eq!(hub2.job(&id).unwrap().state, JobState::Imported);
    assert_eq!(w.fx.requests().len(), n);
}

#[test]
fn a_single_track_keeps_the_name_bandcamp_gives_it() {
    let w = world();
    w.follow_all();
    w.hub.set_bandcamp_format("flac").unwrap();
    w.hub.set_bandcamp_format("alac").unwrap();
    assert!(w.hub.set_bandcamp_format("midi").is_err());
    let id = "bandcamp:track:4200".to_string();
    w.hub.enqueue(&[id.clone()], false).unwrap();
    w.hub.run_pending();
    let j = w.hub.job(&id).unwrap();
    assert_eq!(j.state, JobState::Done, "{:?}", j.log);
    assert_eq!(j.files.len(), 1);
    assert!(j.files[0].path.ends_with("staging/bandcamp/Orrin Vale - Low Tide (Dub).m4a"));
    assert_eq!(fs::read(&j.files[0].path).unwrap(), mock::fake_audio(7, 90_000));

    // Pre-orders and wishlist items are not downloads.
    w.hub.enqueue(&["bandcamp:album:4300".into(), "bandcamp:track:4500".into()], false).unwrap();
    w.hub.run_pending();
    for id in ["bandcamp:album:4300", "bandcamp:track:4500"] {
        let j = w.hub.job(id).unwrap();
        assert_eq!((j.state, j.error_code.as_deref()), (JobState::Failed, Some("not_available")), "{id}");
    }
}

#[test]
fn an_interrupted_download_resumes_where_it_stopped() {
    let w = world();
    w.follow_all();
    let id = "bandcamp:track:4200".to_string();
    w.fx.cut_once(mock::TRACK_URL, 30_000);
    w.hub.enqueue(&[id.clone()], false).unwrap();
    w.hub.run_pending();
    let j = w.hub.job(&id).unwrap();
    assert_eq!(j.state, JobState::Queued, "a dropped connection is retried, not failed: {:?}", j.log);
    assert_eq!(j.error_code.as_deref(), Some("network"));
    assert!(j.not_before_ms.unwrap() > now_ms());
    let part = all_files(&w.dir.path().join("partial")).into_iter().find(|p| p.extension().unwrap() == "part").unwrap();
    assert_eq!(fs::metadata(&part).unwrap().len(), 30_000);

    // Later (here: after a restart, and the wait is over).
    let hub2 = w.reopen();
    let mut state: Value = serde_json::from_slice(&fs::read(w.dir.path().join("state.json")).unwrap()).unwrap();
    state["jobs"][&id]["not_before_ms"] = Value::Null;
    fs::write(w.dir.path().join("state.json"), state.to_string()).unwrap();
    let hub2 = { drop(hub2); w.reopen() };
    w.fx.clear_log();
    hub2.run_pending();
    let j = hub2.job(&id).unwrap();
    assert_eq!(j.state, JobState::Done, "{:?}", j.log);
    let ranged = w.fx.requests().into_iter().find(|r| r.url == mock::TRACK_URL).unwrap();
    assert_eq!(ranged.header_value("range"), Some("bytes=30000-"));
    assert_eq!(fs::read(&j.files[0].path).unwrap(), mock::fake_audio(7, 90_000), "the pieces make the whole file");
}

#[test]
fn a_page_instead_of_a_file_is_not_saved_as_music() {
    let w = world();
    w.follow_all();
    w.fx.on_first("GET", mock::TRACK_URL, Canned::new(200, "<html>Sign in</html>").header("Content-Type", "text/html; charset=utf-8"));
    w.fx.on_first("GET", "https://popplers5.bandcamp.com/statdownload/track", Canned::new(200, "var _statDL_result = { \"result\": \"err\" };"));
    let id = "bandcamp:track:4200".to_string();
    w.hub.enqueue(&[id.clone()], false).unwrap();
    w.hub.run_pending();
    let j = w.hub.job(&id).unwrap();
    assert_eq!((j.state, j.error_code.as_deref()), (JobState::Failed, Some("not_available")));
    assert!(all_files(&w.dir.path().join("staging")).is_empty());
    assert!(!j.error.unwrap().contains("MOCKSIG"));

    // When the stat endpoint says where the file went, that is fetched instead.
    w.fx.on_first("GET", "https://popplers5.bandcamp.com/statdownload/track", Canned::new(200, format!("if ( window.Downloads ) {{ Downloads.statResult ( {{\"result\":\"ok\",\"download_url\":\"{}&again=1\"}} ) }};", mock::TRACK_URL.replace("popplers5", "popplers7"))));
    w.fx.on("GET", "https://popplers7.bandcamp.com/download/track", Canned::new(200, mock::fake_audio(7, 90_000)).header("Content-Type", "audio/mp4"));
    w.hub.enqueue(&[id.clone()], false).unwrap();
    w.hub.run_pending();
    let j = w.hub.job(&id).unwrap();
    assert_eq!(j.state, JobState::Done, "{:?}", j.log);
    assert!(j.files[0].path.ends_with("Orrin Vale - Orrin Vale - Low Tide (Dub).m4a"), "no name from the server: artist + title, type from the bytes: {}", j.files[0].path);
}

#[test]
fn soundcloud_items_wait_for_the_user_and_the_inbox_finishes_them() {
    let w = world();
    w.follow_all();
    let (onsite, gated, stream_only) = ("soundcloud:track:1001".to_string(), "soundcloud:track:1002".to_string(), "soundcloud:track:1003".to_string());
    w.hub.enqueue(&[onsite.clone(), gated.clone(), stream_only.clone()], false).unwrap();
    w.hub.run_pending();
    let j = w.hub.job(&onsite).unwrap();
    assert_eq!(j.state, JobState::NeedsYou);
    let n = j.needs_you.unwrap();
    assert!(n.url.starts_with("https://soundcloud.com/night-signal/") && n.reason.contains("Download"));
    assert_eq!(PathBuf::from(&n.save_to), w.inbox());
    assert!(w.inbox().is_dir(), "the inbox exists as soon as something waits for it");
    let g = w.hub.job(&gated).unwrap().needs_you.unwrap();
    assert!(g.url.contains("hypeddit.com") && g.reason.contains("Hypeddit"));
    assert_eq!(w.hub.job(&stream_only).unwrap().error_code.as_deref(), Some("not_available"));
    assert!(!w.fx.requests().iter().any(|r| r.url.contains("hypeddit") || r.url.contains("/download") && r.url.contains("soundcloud")), "gates and SoundCloud files are never fetched by Summit");

    // The user saves files. A half-written browser download is left alone; a clear name match is claimed.
    fs::write(w.inbox().join("Kessler Roe - Ravine (Tam Vire Remix).wav.crdownload"), b"partial").unwrap();
    fs::write(w.inbox().join("holiday.jpg"), b"not audio").unwrap();
    assert_eq!(w.hub.scan_inbox(), 0);
    fs::write(w.inbox().join("Kessler Roe - Ravine (Tam Vire Remix).wav"), b"RIFFdata-one").unwrap();
    assert_eq!(w.hub.scan_inbox(), 1);
    let j = w.hub.job(&onsite).unwrap();
    assert_eq!(j.state, JobState::Done, "{:?}", j.log);
    assert!(j.files[0].path.ends_with("staging/soundcloud/Kessler Roe - Ravine (Tam Vire Remix).wav"));
    assert!(!w.inbox().join("Kessler Roe - Ravine (Tam Vire Remix).wav").exists(), "inbox files move into staging");
    assert!(j.log.last().unwrap().what.contains("Picked up"));

    // A name that fits nothing is listed with a guess, not claimed; the user assigns it.
    fs::write(w.inbox().join("final_master_v3.mp3"), b"ID3-two").unwrap();
    assert_eq!(w.hub.scan_inbox(), 0);
    let files = w.hub.inbox_files();
    assert_eq!(files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["final_master_v3.mp3"]);
    let done = w.hub.assign(&files[0].path, &gated).unwrap();
    assert_eq!(done.state, JobState::Done);
    assert!(done.log.last().unwrap().what.contains("you chose it"));
    assert!(w.hub.inbox_files().is_empty());
    // Only inbox files can be assigned.
    let outside = w.dir.path().join("elsewhere.mp3");
    fs::write(&outside, b"x").unwrap();
    assert!(w.hub.assign(outside.to_str().unwrap(), &stream_only).is_err());
    assert!(w.hub.assign(&format!("{}/../elsewhere.mp3", w.inbox().display()), &stream_only).is_err());
}

#[test]
fn opening_a_link_ties_the_next_download_to_it_and_other_folders_are_only_copied_from() {
    let w = world();
    w.follow_all();
    let downloads = w.dir.path().join("Downloads");
    fs::create_dir_all(&downloads).unwrap();
    w.hub.set_folders(None, None, Some(vec![downloads.to_string_lossy().into_owned()])).unwrap();
    let (a, b) = ("soundcloud:track:1001".to_string(), "soundcloud:track:1002".to_string());
    w.hub.enqueue(&[a.clone(), b.clone()], false).unwrap();
    w.hub.run_pending();

    // An old file in Downloads with a perfect name is not ours to take: nothing was opened yet.
    fs::write(downloads.join("Mira Halden - Copper.mp3"), b"ID3-old").unwrap();
    assert_eq!(w.hub.scan_inbox(), 0);

    std::thread::sleep(std::time::Duration::from_millis(1100)); // file times have 1 s grain on some volumes
    w.hub.opened(&a);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    // Two files arrive after the click: one named for the track, one with a useless name.
    fs::write(downloads.join("Kessler Roe - Ravine (Tam Vire Remix).aiff"), b"FORM-new").unwrap();
    assert_eq!(w.hub.scan_inbox(), 1);
    let j = w.hub.job(&a).unwrap();
    assert_eq!(j.state, JobState::Done);
    assert!(downloads.join("Kessler Roe - Ravine (Tam Vire Remix).aiff").exists(), "files outside the inbox are copied, never moved");
    assert!(j.log.last().unwrap().what.contains("copied"));
    assert_eq!(w.hub.job(&b).unwrap().state, JobState::NeedsYou, "the old file is still not taken");
    assert!(downloads.join("Mira Halden - Copper.mp3").exists());
}

#[test]
fn clean_up_deletes_only_what_summit_staged() {
    let w = world();
    w.follow_all();
    let (album, track) = ("bandcamp:album:4100".to_string(), "bandcamp:track:4200".to_string());
    w.hub.enqueue(&[album.clone(), track.clone()], false).unwrap();
    w.hub.run_pending();
    let staged = all_files(&w.dir.path().join("staging"));
    assert_eq!(staged.len(), 5);
    // A job whose recorded path points outside staging (tampered state) must not delete that file.
    let precious = w.dir.path().join("precious.m4a");
    fs::write(&precious, b"keep me").unwrap();
    let mut state: Value = serde_json::from_slice(&fs::read(w.dir.path().join("state.json")).unwrap()).unwrap();
    state["jobs"][&track]["files"][0]["path"] = json!(precious.to_string_lossy());
    fs::write(w.dir.path().join("state.json"), state.to_string()).unwrap();
    let hub = w.reopen();
    assert_eq!(hub.remove_jobs(&[album.clone(), track.clone()], true).unwrap(), 2);
    assert!(precious.exists());
    let left = all_files(&w.dir.path().join("staging"));
    assert_eq!(left.len(), 1, "the album's files are gone, the track file (whose record was tampered with) stays: {left:?}");
    assert!(!w.dir.path().join("staging/bandcamp/Mira Halden - Night Works").exists(), "the emptied album folder is removed");
    assert!(w.dir.path().join("staging/bandcamp").is_dir());
    assert!(hub.jobs().is_empty());

    // Folders in the music library are refused.
    let home = std::env::var("HOME").unwrap_or_else(|_| "/Users/x".into());
    assert!(hub.set_folders(Some(format!("{home}/Music/Music/Media.localized/Automatically Add to Music.localized")), None, None).is_err());
    assert!(hub.set_folders(None, Some(format!("{home}/Music/iTunes/inbox")), None).is_err());
}

#[test]
fn cancel_and_retry() {
    let w = world();
    w.follow_all();
    let id = "soundcloud:track:1002".to_string();
    w.hub.enqueue(&[id.clone()], false).unwrap();
    w.hub.cancel(&[id.clone()]);
    w.hub.run_pending();
    assert_eq!(w.hub.job(&id).unwrap().state, JobState::Cancelled);
    w.hub.enqueue(&[id.clone()], false).unwrap();
    w.hub.run_pending();
    assert_eq!(w.hub.job(&id).unwrap().state, JobState::NeedsYou);
    w.hub.cancel(&[id.clone()]);
    assert_eq!(w.hub.job(&id).unwrap().state, JobState::Cancelled);

    // Rate limited: waits as long as the service asked, then goes again.
    let t = "bandcamp:track:4200".to_string();
    w.fx.on_first("GET", "https://bandcamp.com/download?from=collection&payment_id=2", Canned::new(429, "").header("Retry-After", "120"));
    w.hub.enqueue(&[t.clone()], false).unwrap();
    w.hub.run_pending();
    let j = w.hub.job(&t).unwrap();
    assert_eq!((j.state, j.error_code.as_deref()), (JobState::Queued, Some("rate_limited")));
    let wait = j.not_before_ms.unwrap() - now_ms();
    assert!((55_000..=121_000).contains(&wait), "{wait}");
}

#[test]
fn find_ranks_bandcamp_and_links_beatport() {
    let w = world();
    w.follow_all();
    let r = w.call("sources.find", json!({ "track_id": "soundcloud:track:1003" }));
    assert_eq!(r["query"]["artist"], "Juno Marsh");
    assert_eq!(r["matches"][0]["remote_id"], "5001");
    assert!(r["matches"][0]["score"].as_f64().unwrap() > 0.9);
    assert_eq!(r["matches"][0]["reasons"], json!(["same title", "same artist", "same length"]));
    let links = r["links"].as_array().unwrap();
    assert_eq!(links[0]["service"], "bandcamp");
    assert_eq!(links[1], json!({ "service": "beatport", "url": "https://www.beatport.com/search/tracks?q=Juno%20Marsh%20Slow%20Engine" }));
    assert!(r["errors"].as_array().unwrap().is_empty());
    assert!(!w.fx.requests().iter().any(|q| q.url.contains("beatport.com")), "Beatport is never contacted");

    let saved = w.call("sources.save_for_purchase", json!({ "match": r["matches"][0] }));
    assert_eq!(saved["result"], "wishlisted");
    // Free-form query, one store.
    let r = w.call("sources.find", json!({ "query": { "artist": "Nobody", "title": "Nothing Here" }, "stores": ["beatport"] }));
    assert!(r["matches"].as_array().unwrap().is_empty());
    assert_eq!(r["links"].as_array().unwrap().len(), 1);
}

#[test]
fn the_json_api_covers_the_flow_and_names_its_errors() {
    let w = world();
    let methods = w.call("sources.methods", json!({}));
    assert_eq!(methods.as_array().unwrap().len(), api::METHODS.len());
    let st = w.call("sources.status", json!({}));
    assert_eq!(st["accounts"][0]["state"], "connected");
    assert_eq!(st["accounts"][1]["username"], "summitdemo");
    assert_eq!(st["accounts"][2]["sign_in"], "none");
    assert_eq!((st["secrets"].as_str(), st["transport"].as_str()), (Some("memory"), Some("fixtures")));

    let lists = w.call("sources.collections", json!({ "fetch": true }));
    assert_eq!(lists.as_array().unwrap().len(), 5);
    w.call("sources.collections.select", json!({ "id": "bandcamp:purchases" }));
    let r = w.call("sources.refresh", json!({ "wait": true }));
    assert_eq!(r["done"], 1);
    let rows = w.call("sources.tracks", json!({ "collection": "bandcamp:purchases" }));
    assert_eq!(rows[0]["availability"]["how"], "direct");
    assert_eq!(rows[0]["job_state"], Value::Null);
    let jobs = w.call("sources.download", json!({ "ids": ["bandcamp:track:4200"] }));
    assert_eq!(jobs[0]["state"], "queued");
    w.hub.run_pending();
    assert_eq!(w.call("sources.jobs", json!({ "states": ["done"] })).as_array().unwrap().len(), 1);
    assert_eq!(w.call("sources.jobs", json!({ "states": ["failed"] })).as_array().unwrap().len(), 0);
    assert_eq!(w.call("sources.tracks", json!({ "collection": "bandcamp:purchases" })).as_array().unwrap().iter().filter(|r| r["job_state"] == "done").count(), 1);
    assert_eq!(w.call("sources.jobs.remove", json!({ "ids": ["bandcamp:track:4200"], "delete_files": true }))["removed"], 1);
    assert_eq!(w.call("sources.match_key", json!({ "artist": "Mira Halden", "title": "Copper (Original Mix)" }))["key"], "mira halden|copper|");
    assert_eq!(w.call("sources.settings", json!({}))["bandcamp_format"], "alac");
    assert_eq!(w.call("sources.auth.begin", json!({ "service": "bandcamp" }))["login_url"], "https://bandcamp.com/login");

    let err = |method: &str, p: Value| serde_json::from_str::<Value>(&api::call_json(&w.hub, method, &p.to_string())).unwrap()["error"].as_str().unwrap().to_string();
    assert!(err("sources.nope", json!({})).starts_with("error: unknown method"));
    assert!(err("sources.download", json!({ "ids": ["bandcamp:track:1"] })).contains("unknown item"));
    assert!(err("sources.auth.begin", json!({ "service": "beatport" })).starts_with("unsupported: "));
    w.call("sources.auth.sign_out", json!({ "service": "bandcamp" }));
    assert!(err("sources.collections", json!({ "service": "bandcamp", "fetch": true })).starts_with("not_connected: "));
    assert!(w.call("sources.tracks", json!({ "service": "bandcamp" })).as_array().unwrap().is_empty(), "signing out forgets what was read");
    w.call("sources.auth.sign_out", json!({ "service": "soundcloud", "forget_app": true }));
    assert!(err("sources.auth.begin", json!({ "service": "soundcloud" })).starts_with("needs_setup: "));
}

#[test]
fn nothing_secret_reaches_disk_or_a_reply() {
    let w = world();
    w.follow_all();
    w.hub.enqueue(&["bandcamp:album:4100".into(), "bandcamp:track:4200".into(), "soundcloud:track:1001".into()], false).unwrap();
    w.hub.run_pending();
    let secrets = [mock::SC_TOKEN, mock::BC_IDENTITY, "mock-secret", "mock-refresh", "MOCKSIG"];
    // Every file under the data folder.
    for p in all_files(w.dir.path()) {
        let bytes = fs::read(&p).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        for s in secrets {
            assert!(!text.contains(s), "{s} found in {}", p.display());
        }
    }
    // Every read-only method's reply.
    for m in ["sources.status", "sources.accounts", "sources.collections", "sources.tracks", "sources.jobs", "sources.inbox", "sources.folders", "sources.settings"] {
        let reply = api::call_json(&w.hub, m, "{}");
        for s in secrets {
            assert!(!reply.contains(s), "{s} found in {m}");
        }
    }
    let begin = api::call_json(&w.hub, "sources.auth.begin", "{\"service\":\"soundcloud\"}");
    assert!(!begin.contains("mock-secret") && begin.contains("mock-client"), "the client id is public, the secret is not");
    // The secrets are where they belong.
    use summit_sources::secrets::SecretStore;
    assert!(w.store.get("soundcloud").unwrap().unwrap().contains(mock::SC_TOKEN));
}

#[test]
fn a_broken_state_file_is_set_aside_not_trusted() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("state.json"), b"{ not json").unwrap();
    let hub = Hub::new(Config::in_dir(dir.path()), mock::fixtures(), mock::signed_in());
    assert!(hub.jobs().is_empty());
    assert!(fs::read_dir(dir.path()).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("state.broken-")));
}

#[test]
fn resume_works_when_the_first_attempt_never_learned_the_length() {
    // The app's transport reports headers only at the end, so an interrupted first attempt leaves no length.
    let w = world();
    w.follow_all();
    let id = "bandcamp:track:4200".to_string();
    w.fx.cut_once(mock::TRACK_URL, 50_000);
    w.hub.enqueue(&[id.clone()], false).unwrap();
    w.hub.run_pending();
    for p in all_files(&w.dir.path().join("partial")) {
        if p.extension().unwrap() == "total" {
            fs::remove_file(p).unwrap();
        }
    }
    let part = all_files(&w.dir.path().join("partial")).pop().unwrap();
    assert!(part.to_string_lossy().ends_with(".alac.part"), "the format is part of the partial's name: {}", part.display());
    w.hub.enqueue(&[id.clone()], true).unwrap();
    w.fx.clear_log();
    w.hub.run_pending();
    let j = w.hub.job(&id).unwrap();
    assert_eq!(j.state, JobState::Done, "{:?}", j.log);
    assert_eq!(w.fx.requests().into_iter().find(|r| r.url == mock::TRACK_URL).unwrap().header_value("range"), Some("bytes=50000-"));
    assert_eq!(fs::read(&j.files[0].path).unwrap(), mock::fake_audio(7, 90_000));
    assert!(all_files(&w.dir.path().join("partial")).is_empty());
}
