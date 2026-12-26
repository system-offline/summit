//! This crate decodes through summit_codec, so its beats sit on the same samples as playback:
//! AAC priming (2112) and MP3 decoder delay (529) are trimmed exactly like Apple's decoder.

use std::path::Path;

fn frames(name: &str) -> (usize, u32) {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../codec/tests/fixtures").join(name);
    let d = perform_engine::track::decode_file(&p).unwrap(); (d.samples.len() / 2, d.sample_rate)
}

#[test]
fn same_samples_as_playback() {
    assert_eq!(frames("aac_44k.m4a"), (88200, 44100));
    assert_eq!(frames("alac24_44k.m4a"), (88200, 44100));
    assert_eq!(frames("lame.mp3"), (88200, 44100));
}

/// A file with a damaged spot plays with a hole in it, and the deck says how much is missing.
#[test]
fn a_deck_says_what_is_damaged() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../codec/tests/fixtures/alac16_44k.m4a");
    let mut b = std::fs::read(src).unwrap();
    let mdat = b.windows(4).position(|w| w == b"mdat").unwrap();
    let len = u32::from_be_bytes(b[mdat - 4..mdat].try_into().unwrap()) as usize;
    b[mdat + len / 2..mdat + len / 2 + 6000].fill(0xFF);
    let dir = std::env::temp_dir().join(format!("summit-damaged-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let bad = dir.join("damaged.m4a");
    std::fs::write(&bad, b).unwrap();

    let e = perform_engine::Engine::new(perform_engine::OutputConfig::null(44100)).unwrap();
    let load = |p: &Path| {
        e.load(0, p.to_str().unwrap(), None).unwrap();
        let t0 = std::time::Instant::now();
        while e.deck_load_info(0).1 != "ready" {
            assert!(t0.elapsed().as_secs() < 20, "{:?}", e.deck_load_info(0));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        e.state().decks[0].damaged
    };
    assert!(load(&bad).is_some_and(|s| s > 0.0 && s < 1.0));
    assert_eq!(load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../codec/tests/fixtures/alac16_44k.m4a")), None);
    let _ = std::fs::remove_dir_all(&dir);
}
