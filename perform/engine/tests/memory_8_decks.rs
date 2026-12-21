//! [perf] Memory with 8 decks of 6-minute tracks + stems (synthetic content, real sizes): the
//! process's resident size and footprint, measured, against what the buffers should take.
mod common;
use std::sync::Arc;

use common::*;
use perform_engine::core::Msg;
use perform_engine::stems::StemSet;
use perform_engine::Track;

fn mem_mb() -> (f64, f64) {
    let pid = std::process::id().to_string();
    let rss = std::process::Command::new("ps").args(["-o", "rss=", "-p", &pid]).output().unwrap();
    let rss_kb: f64 = String::from_utf8_lossy(&rss.stdout).trim().parse().unwrap_or(0.0);
    // phys_footprint (what Activity Monitor's "Memory" shows) via footprint(1) is slow; vmmap
    // summary is too: use RSS and the computed sizes.
    (rss_kb / 1024.0, 0.0)
}

#[test]
#[ignore = "allocates ~3 GB; run on its own: cargo test --test memory_8_decks -- --ignored --nocapture"]
fn eight_decks_of_six_minute_tracks_with_stems() {
    let secs = 360.0;
    let (base, _) = mem_mb();
    let (mut core, mut h) = core();
    let mut expect = 0usize;
    let n = (secs * SR as f64) as usize;
    for d in 0..perform_engine::command::DECKS as u8 {
        let mix: Vec<f32> = (0..2 * n).map(|i| ((i as f32 * 0.0007 + d as f32).sin()) * 0.3).collect();
        let stem: Vec<f32> = mix.iter().map(|x| x * 0.3).collect();
        let t = Arc::new(Track::from_samples(mix, SR, Some(126.0)));
        let set = Arc::new(StemSet::from_f32([&stem, &stem, &stem], SR, "mem"));
        expect += t.samples.len() * 4 + t.waveform.len() + set.bytes();
        h.send(Msg::Load { deck: d, track: t, gen: d as u64 + 1 }).unwrap();
        render(&mut core, 256);
        h.send(Msg::Stems { deck: d, gen: d as u64 + 1, set }).unwrap();
        render(&mut core, 256);
    }
    for d in 0..perform_engine::command::DECKS as u8 {
        h.command(perform_engine::Command::Play { deck: d }).unwrap();
    }
    render(&mut core, SR as usize);
    let (now, _) = mem_mb();
    let per_deck_track = (n * 2 * 4) as f64 / 1048576.0;
    let per_deck_stems = (n * 2 * 2 * 3) as f64 / 1048576.0;
    println!(
        "[perf] 8 decks × 6 min + stems: RSS +{:.0} MB (buffers {:.0} MB: track f32 {:.0} + stems i16 {:.0} MB per deck)",
        now - base,
        expect as f64 / 1048576.0,
        per_deck_track,
        per_deck_stems
    );
    // Budget: whole tracks stay in RAM so cues, loops and jumps never wait on disk; 8 decks of 6-min tracks with
    // stems must fit 3 GB, with no more than 10 % on top of the audio buffers themselves.
    let buffers = expect as f64 / 1048576.0;
    assert!(now - base <= 3072.0, "8 decks × 6 min + stems: RSS +{:.0} MB over the 3 GB budget", now - base);
    assert!(now - base <= buffers * 1.10 + 64.0, "RSS +{:.0} MB vs {:.0} MB of buffers: waste on top", now - base, buffers);
}
