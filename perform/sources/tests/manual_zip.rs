//! [downloads] "Manual zip" (the app's setting, `Config::bandcamp_automatic = false`): the queue never asks
//! Bandcamp for a file. A purchase becomes a "needs you" job pointing at the item's page, and the zip the user
//! saves into the inbox is unpacked and staged exactly like a download.

use std::fs;

use summit_sources::hub::Config;
use summit_sources::*;

#[test]
fn a_purchase_waits_for_the_users_zip_and_nothing_is_fetched() {
    let dir = tempfile::tempdir().unwrap();
    let fx = mock::fixtures();
    let hub = Hub::new(Config { bandcamp_automatic: false, ..Config::in_dir(dir.path()) }, fx.clone(), mock::signed_in());
    hub.collections(None, true).unwrap();
    hub.select("bandcamp:purchases", true).unwrap();
    hub.refresh(None);
    let id = "bandcamp:album:4100".to_string();
    let before = fx.requests().len();
    hub.enqueue(&[id.clone()], false).unwrap();
    hub.run_pending();
    let j = hub.job(&id).unwrap();
    assert_eq!(j.state, JobState::NeedsYou, "{:?}", j.log);
    let n = j.needs_you.clone().unwrap();
    assert_eq!(n.url, j.track.permalink_url, "the item's own page, not a signed link");
    assert!(!n.url.contains("sig="));
    assert_eq!(fx.requests().len(), before, "nothing was asked of Bandcamp");
    assert!(j.files.is_empty());

    // The user downloads in the browser and the zip lands in the inbox.
    let inbox = std::path::PathBuf::from(hub.folders().inbox);
    fs::create_dir_all(&inbox).unwrap();
    fs::write(inbox.join("Mira Halden - Night Works.zip"), mock::album_zip()).unwrap();
    assert_eq!(hub.scan_inbox(), 1);
    let j = hub.job(&id).unwrap();
    assert_eq!(j.state, JobState::Done, "{:?}", j.log);
    assert_eq!(j.files.iter().filter(|f| f.role == "audio").count(), 3);
    assert_eq!(fx.requests().len(), before, "still nothing fetched");
}
