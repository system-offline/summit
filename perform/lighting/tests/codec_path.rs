//! This crate decodes through summit_codec, so its beats sit on the same samples as playback:
//! AAC priming (2112) and MP3 decoder delay (529) are trimmed exactly like Apple's decoder.

use std::path::Path;

fn frames(name: &str) -> (usize, u32) {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../codec/tests/fixtures").join(name);
    let cancel = std::sync::atomic::AtomicBool::new(false); let (s, r) = perform_lighting::analysis::decode_file(&p, &|_| {}, &cancel).unwrap(); (s.len() / 2, r)
}

#[test]
fn same_samples_as_playback() {
    assert_eq!(frames("aac_44k.m4a"), (88200, 44100));
    assert_eq!(frames("alac24_44k.m4a"), (88200, 44100));
    assert_eq!(frames("lame.mp3"), (88200, 44100));
}
