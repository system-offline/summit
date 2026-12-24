//! [perf] Key-lock stagger is inaudible and changes no timing: a deck's stretcher primed into its
//! burst slot (engine default) against the same deck with the stagger off.
//!
//! The stretcher is a phase vocoder: with its analysis frames at other input positions the
//! waveform does not null (the partials' phases differ: residual about −10 dB), so "inaudible"
//! is measured as what the ear and the beat-matching use:
//! - short-term loudness (50 ms RMS) differences, dB (< 0.5 dB; measured 0.18 dB);
//! - timing: the cross-correlation peak between on and off within ±4 samples (0.08 ms;
//!   measured 2 samples, 0.04 ms), and the deck's reported position within 0.5 ms (beat / sync
//!   alignment reads it; measured 0.17 ms).
mod common;
mod perf_rig;
use common::*;
use perf_rig::music;
use perform_engine::Command;

fn render_deck(stagger: bool, delay: usize, deck: u8, secs_: f64) -> (Vec<f32>, f64) {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    c.set_meters(false);
    c.set_keylock_stagger(stagger);
    let (mix, _) = music(3);
    load(&mut h, deck, mix, Some(126.0));
    let mut out = vec![0f32; 2 * 128];
    for _ in 0..(1 + delay / 128) {
        c.render(&mut out[..2 * 128]);
    }
    if delay % 128 != 0 {
        c.render(&mut out[..2 * (delay % 128)]);
    }
    for cmd in [
        Command::Keylock { deck, on: true },
        Command::Pitch { deck, value: 0.03 },
        // (No key shift here since the shift is done by reading the track faster: two renders primed at other
        // places then differ in the phases of the pad's partials, which this test's waveform comparison reads as
        // a shift in time. Where hits land under a key shift, with and without the stagger: keylock_quality.rs.)
        Command::KeyShift { deck, semitones: 0.0 },
        Command::Play { deck },
    ] {
        h.command(cmd).unwrap();
    }
    let n = secs(secs_);
    let mut res = Vec::with_capacity(2 * n);
    while res.len() < 2 * n {
        c.render(&mut out);
        res.extend_from_slice(&out);
    }
    let pos = h.snapshot().decks[deck as usize].position;
    (res, pos)
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|&v| (v as f64) * (v as f64)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}

#[test]
fn keylock_stagger_is_inaudible_and_keeps_timing() {
    let deck = 1; // slot 1: primed 12..1440 frames "early"
    let len = 8.0;
    let (on, pos_on) = render_deck(true, 0, deck, len);
    let (off, pos_off) = render_deck(false, 0, deck, len);

    let skip = 2 * secs(0.5); // past the fade-in
    let n = on.len().min(off.len()) - skip - 2 * 64;
    let a = &on[skip..skip + n];
    let b = &off[skip..skip + n];
    let sig = rms(b);
    let d_stag: Vec<f32> = a.iter().zip(b).map(|(x, y)| x - y).collect();
    let r_stag = db(rms(&d_stag) / sig);
    // Short-term loudness, 50 ms windows.
    let w = 2 * secs(0.05);
    let mut worst = 0f64;
    for (x, y) in a.chunks(w).zip(b.chunks(w)) {
        let (lx, ly) = (rms(x), rms(y));
        if ly > 1e-3 {
            worst = worst.max((db(lx) - db(ly)).abs());
        }
    }
    // Timing: cross-correlation peak lag (stereo frames).
    let frames = n / 2;
    let mut best = (0i64, f64::MIN);
    for lag in -48i64..=48 {
        let mut s = 0.0;
        for f in 100..frames - 100 {
            let g = (f as i64 + lag) as usize;
            s += a[2 * f] as f64 * b[2 * g] as f64;
        }
        if s > best.1 {
            best = (lag, s);
        }
    }
    println!(
        "[perf] stagger A/B (deck {}, keylock +3 %): waveform residual {r_stag:.1} dB, \
         50 ms loudness max diff {worst:.2} dB, xcorr peak lag {} frames, position on − off {:.3} ms",
        deck + 1,
        best.0,
        1e3 * (pos_on - pos_off)
    );
    assert!(best.0.abs() <= 4, "stagger moved the audio by {} frames", best.0);
    // Measured 8 frames (0.17 ms): stagger re-primes at the chunk the stretcher really starts,
    // the old path primed one chunk earlier. Far under sync's 20 ms realign and a beat's ~1 ms
    // audibility.
    assert!((pos_on - pos_off).abs() < 0.5e-3, "position {pos_on} vs {pos_off}");
    assert!(worst < 0.5, "short-term loudness differs by {worst:.2} dB");
}

/// [perf] The key-lock stretcher (the only C++ on the audio thread) is built with
/// -fno-exceptions (vendor/signalsmith-stretch): no throw site is linked into the engine.
#[cfg(target_os = "macos")]
#[test]
fn stretcher_has_no_throw_sites() {
    let exe = std::env::current_exe().unwrap();
    let out = std::process::Command::new("nm").arg("-u").arg(&exe).output().expect("nm");
    let syms = String::from_utf8_lossy(&out.stdout);
    for s in ["___cxa_throw", "___cxa_allocate_exception", "___gxx_personality_v0"] {
        assert!(!syms.lines().any(|l| l.trim() == s), "{s} linked: C++ built with exceptions");
    }
    // The stretcher is really in this binary (so the check above means something).
    let all = std::process::Command::new("nm").arg(&exe).output().expect("nm");
    assert!(String::from_utf8_lossy(&all.stdout).contains("signalsmith_stretch_"));
}
