//! [r31] Lighting handed from one engine to another (`pe_light_move`, used when the audio stops and starts) onto an
//! engine that already runs lighting: the show carries on there and stops here. This does NOT prove that the receiver's
//! old system stops first (it passes without that too: the overlap is too short to catch); `pe_light_move` says why it does.
#![cfg(feature = "lighting")]
use std::ffi::CString;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use perform_ffi::lighting::*;
use perform_ffi::*;

fn frames(h: usize) -> (bool, u64) {
    // the region itself: pe_light_frame takes the lock the hand-over holds
    let f = unsafe { (*pe_light_shared(h as *const PEEngine)).read() }.frame;
    (f.enabled, f.frames as u64)
}

fn wait(h: usize, n: u64) {
    let t = Instant::now();
    while frames(h).1 < n {
        assert!(t.elapsed() < Duration::from_secs(5), "the lighting thread stopped publishing");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn moving_onto_a_running_system_hands_over_once() {
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../lighting/tests/data/SoundSwitchVenues.bin")).unwrap();
    let v = perform_lighting::soundswitch::venues::import(&b, "MAIN", "test").unwrap();
    let vj = CString::new(serde_json::to_string(&v).unwrap()).unwrap();
    let cfg = PEConfig { output: 1, sample_rate: 48000, buffer_frames: 256, midi_autoconnect: false }; // null output
    let new = || {
        let h = unsafe { pe_create(&cfg) };
        assert!(!h.is_null());
        h as usize
    };
    let to = new();
    let engine = |h: usize| h as *mut PEEngine;
    assert_eq!(unsafe { pe_light_enable(engine(to), vj.as_ptr()) }, PE_OK);
    for _ in 0..5 {
        wait(to, 20); // the receiver is ahead, so the hand-over shows as one step back
        let from = new();
        assert_eq!(unsafe { pe_light_enable(engine(from), vj.as_ptr()) }, PE_OK);
        wait(from, 3);
        let done = AtomicBool::new(false);
        let steps_back = std::thread::scope(|s| {
            let w = s.spawn(|| {
                let (mut last, mut back) = (0, 0);
                while !done.load(Ordering::SeqCst) {
                    let (_, n) = frames(to);
                    back += (n < last) as u32;
                    last = n;
                }
                back
            });
            assert_eq!(unsafe { pe_light_move(engine(from), engine(to)) }, PE_OK);
            let n = frames(to).1;
            wait(to, n + 5);
            done.store(true, Ordering::SeqCst);
            w.join().unwrap()
        });
        assert!(steps_back <= 1, "two systems published at once ({steps_back} steps back)");
        assert!(frames(to).0 && !frames(from).0);
        unsafe { pe_destroy(engine(from)) };
    }
    unsafe { pe_destroy(engine(to)) };
}
