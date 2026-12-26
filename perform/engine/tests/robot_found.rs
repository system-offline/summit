//! Bugs the robots found that their own rules can't show in a few presses (2026-12-26), each checked directly.
mod common;
use common::*;
use perform_engine::core::Msg;
use perform_engine::stems::StemSet;
use perform_engine::{Command, Track};
use std::sync::Arc;

fn track(secs_: f64) -> Arc<Track> {
    let n = (48_000.0 * secs_) as usize;
    Arc::new(Track::from_samples(vec![0.01; 2 * n], 48_000, Some(120.0)))
}

/// Paused while SLIP REVERSE is held: SLIP (never pressed) stayed lit, and PLAY went on from somewhere else.
#[test]
fn a_pause_during_slip_reverse_stays_where_it_is() {
    let (mut c, mut h) = core();
    h.send(Msg::Load { deck: 0, track: track(30.0), gen: 1 }).unwrap();
    for x in [Command::Seek { deck: 0, seconds: 10.0 }, Command::Play { deck: 0 }] {
        h.command(x).unwrap();
    }
    render(&mut c, secs(1.0));
    h.command(Command::SlipReverse { deck: 0, on: true }).unwrap();
    render(&mut c, secs(0.6));
    h.command(Command::Pause { deck: 0 }).unwrap();
    render(&mut c, secs(0.6));
    let there = h.snapshot().decks[0].position;
    h.command(Command::SlipReverse { deck: 0, on: false }).unwrap();
    render(&mut c, secs(0.5));
    let k = h.snapshot().decks[0];
    assert!(!k.slip, "SLIP stays lit");
    assert!((k.position - there).abs() < 0.02, "{there} went to {}", k.position);
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut c, secs(0.1));
    let now = h.snapshot().decks[0].position;
    assert!((now - there - 0.1).abs() < 0.05, "PLAY at {there} is at {now}");
}

/// CUE held in a loop, the loop moved away, CUE let go: the deck stood outside a loop that was still lit.
#[test]
fn cue_let_go_outside_a_loop_ends_it() {
    let (mut c, mut h) = core();
    h.send(Msg::Load { deck: 0, track: track(30.0), gen: 1 }).unwrap();
    h.command(Command::SetCue { deck: 0, seconds: 20.0 }).unwrap();
    render(&mut c, secs(0.1));
    for x in [Command::Loop { deck: 0, beats: 1.0 }, Command::Cue { deck: 0, down: true }] {
        h.command(x).unwrap();
        render(&mut c, secs(0.1));
    }
    h.command(Command::BeatJump { deck: 0, beats: -16.0 }).unwrap();
    render(&mut c, secs(0.1));
    assert!(h.snapshot().decks[0].loop_end < 19.0, "the loop moved");
    h.command(Command::Cue { deck: 0, down: false }).unwrap();
    render(&mut c, secs(0.2));
    let k = h.snapshot().decks[0];
    assert!((k.position - 20.0).abs() < 0.01 && k.loop_start.is_nan(), "at {}, loop {}..{}", k.position, k.loop_start, k.loop_end);
}

/// Stems sent right behind a track that waits for the playing one to fade: they were dropped.
#[test]
fn stems_that_come_early_are_kept() {
    let (mut c, mut h) = core();
    h.send(Msg::Load { deck: 0, track: track(30.0), gen: 1 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut c, secs(0.5));
    let part = vec![0.0f32; 2 * 48_000 * 20];
    h.send(Msg::Load { deck: 0, track: track(20.0), gen: 2 }).unwrap();
    h.send(Msg::Stems { deck: 0, gen: 2, set: Arc::new(StemSet::from_f32([&part, &part, &part], 48_000, "t")) }).unwrap();
    render(&mut c, secs(0.5));
    let k = h.snapshot().decks[0];
    assert!(k.gen == 2 && k.stems.ready, "gen {}, stems {}", k.gen, k.stems.ready);
}
