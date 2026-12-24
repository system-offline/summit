//! [memory] The AI models give their working memory back when a song is done. (They kept it: 12 GB after 90 minutes of
//! the app, 24 GB overnight.) Skipped where the model files are not installed.
#![cfg(target_os = "macos")]

use std::sync::atomic::AtomicI32;

use summit_ml::{allin1, models};

/// What the system charges this process with, in MB (Activity Monitor's "Memory").
fn footprint_mb() -> u64 {
    extern "C" {
        fn proc_pid_rusage(pid: i32, flavor: i32, buf: *mut u64) -> i32;
    }
    let mut r = [0u64; 64];
    // SAFETY: RUSAGE_INFO_V0 (12 words) fits the buffer; word 9 is ri_phys_footprint (after a 16-byte uuid).
    assert_eq!(unsafe { proc_pid_rusage(std::process::id() as i32, 0, r.as_mut_ptr()) }, 0);
    r[9] >> 20
}

#[test]
fn nothing_stays_after_a_song() {
    if allin1::available() {
        let run = |frames: usize| allin1::run_spec_with(&vec![0.5; 4 * frames * 81], frames, &[0], 1).expect("model");
        run(500);
        let before = footprint_mb();
        run(12_000);
        let after = footprint_mb();
        println!("section model: {before} MB before, {after} MB after");
        assert!(after < before + 120, "section model kept {} MB", after - before);
    }
    let weights = models::models_dir().join("stems").join("htdemucs.safetensors");
    if weights.is_file() && perform_stems::native::runtime_info().is_ok() {
        let mut m = perform_stems::native::Model::load(&weights).expect("load");
        let before = footprint_mb();
        for secs in [10, 25] {
            m.separate(&vec![0.1; 2 * 44_100 * secs], |_| {}, &AtomicI32::new(0)).expect("separate");
        }
        let after = footprint_mb();
        println!("separation: {before} MB before, {after} MB after");
        assert!(after < before + 400, "separation kept {} MB", after - before);
    }
}
