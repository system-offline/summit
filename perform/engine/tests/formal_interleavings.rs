//! Bounded exhaustive interleaving checks directly against real `Core`, `Deck`, `AzMapper`,
//! `XdjAz`, and `perform_xdjaz::sim::SimHandle` (no hand-modeled transition tables).
//!
//! Run with:
//! `SUMMIT_PERFORM_OUTPUT=null SUMMIT_PERFORM_VOLUME=0 ~/summit-wt/.bin/heavy cargo test --offline --manifest-path perform/Cargo.toml -p perform_engine --test formal_interleavings`
#![cfg(all(feature = "xdjaz", not(target_os = "android")))]

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use common::*;
use perform_engine::perform_xdjaz::protocol::{self, DataId, HotCue, REPORT_LEN};
use perform_engine::perform_xdjaz::sim::{SimHandle, VirtualAz};
use perform_engine::perform_xdjaz::{Error as AzError, Track as AzTrack, Transport, XdjAz};
use perform_engine::xdjaz_map::AzMapper;
use perform_engine::xdjaz_spec::HOT_CUE_COLORS;
use perform_engine::{Command, HotcueAction, VinylMethod};

fn run_cmds(h: &mut perform_engine::core::CoreHandle, cmds: Vec<Command>) {
    for c in cmds {
        h.command(c).unwrap();
    }
}

fn hot_cues_from_secs(secs: &[f64], total_ms: u32) -> [HotCue; 8] {
    std::array::from_fn(|i| match secs.get(i).copied() {
        Some(s) if s.is_finite() && s >= 0.0 => {
            let ms = ((s * 1000.0).round() as u32).min(total_ms);
            HotCue::point(ms, HOT_CUE_COLORS[i])
        }
        _ => HotCue::empty(),
    })
}

fn decode_large_art(sim: &SimHandle, deck: u8) -> Option<Vec<u8>> {
    let l = sim.lock();
    let items = l.items().ok()?;
    let item = items.get(&(deck, DataId::LargeArt as u8))?;
    if item.payload.len() < 3 {
        return None;
    }
    let len = (item.payload[0] as usize)
        | ((item.payload[1] as usize) << 8)
        | (((item.payload[2] & 0x3f) as usize) << 16);
    if item.payload.len() < 3 + len {
        return None;
    }
    Some(item.payload[3..3 + len].to_vec())
}

fn decode_hot_cues(sim: &SimHandle, deck: u8) -> Option<[HotCue; 8]> {
    let l = sim.lock();
    let items = l.items().ok()?;
    let item = items.get(&(deck, DataId::HotCues as u8))?;
    if item.payload.len() < 4 + 8 * 6 {
        return None;
    }
    let mut out = [HotCue::empty(); 8];
    for (i, slot) in out.iter_mut().enumerate() {
        let o = 4 + i * 6;
        let kind = item.payload[o];
        if kind == 0 {
            continue;
        }
        let color = item.payload[o + 1];
        let min = (item.payload[o + 2] & 0x7f) as u32;
        let sec = item.payload[o + 3] as u32;
        let ms = u16::from_le_bytes([item.payload[o + 4], item.payload[o + 5]]) as u32;
        *slot = HotCue { kind, color, pos_ms: min * 60_000 + sec * 1_000 + ms };
    }
    Some(out)
}

// ---------------------------------------------------------------------------
// Property 1: snapshot-lagged MIDI jog ticks never trigger paused stutter
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
enum StopTrigger {
    Pause,
    CueRelease,
    HotcueGateRelease,
    JogTouchRelease,
}

#[test]
fn exhaustive_snapshot_lag_never_triggers_paused_stutter() {
    let vinyl_modes = [false, true];
    let triggers = [
        StopTrigger::Pause,
        StopTrigger::CueRelease,
        StopTrigger::HotcueGateRelease,
        StopTrigger::JogTouchRelease,
    ];
    let lag_blocks = [0usize, 1, 2];
    let jog_ccs = [0x21u8, 0x22u8];
    let tick_counts = [1usize, 5];

    let mut checked = 0usize;
    for &vinyl_on in &vinyl_modes {
        for &trigger in &triggers {
            for &lag in &lag_blocks {
                for &cc in &jog_ccs {
                    for &ticks in &tick_counts {
                        let (mut core, mut h) = core();
                        unity_mixer(&mut h);
                        load(&mut h, 0, sine(440.0, 20.0, 0.5), Some(120.0));
                        h.command(Command::SetCue { deck: 0, seconds: 2.0 }).unwrap();
                        h.command(Command::Hotcue {
                            deck: 0,
                            index: 0,
                            action: HotcueAction::Set,
                            seconds: Some(4.0),
                        })
                        .unwrap();
                        h.command(Command::HotcueGate { on: true }).unwrap();
                        h.command(Command::Seek { deck: 0, seconds: 6.0 }).unwrap();
                        render(&mut core, 256);

                        let mut mapper = AzMapper::new();
                        mapper.vinyl[0] = vinyl_on;

                        // Enter active motion so `stale_snap` reflects playing=true or running=true.
                        let stale_snap = match trigger {
                            StopTrigger::Pause => {
                                h.command(Command::Play { deck: 0 }).unwrap();
                                render(&mut core, 512);
                                let st = snap(&mut h);
                                assert!(st.decks[0].playing);
                                h.command(Command::Pause { deck: 0 }).unwrap();
                                st
                            }
                            StopTrigger::CueRelease => {
                                h.command(Command::Seek { deck: 0, seconds: 2.0 }).unwrap();
                                render(&mut core, 256);
                                let sc = snap(&mut h);
                                run_cmds(&mut h, mapper.feed_at(&[0x90, 0x01, 0x7F], &sc, 0.0));
                                render(&mut core, 512);
                                let st = snap(&mut h);
                                assert!(st.decks[0].playing);
                                run_cmds(&mut h, mapper.feed_at(&[0x90, 0x01, 0x00], &st, 0.02));
                                st
                            }
                            StopTrigger::HotcueGateRelease => {
                                let sc = snap(&mut h);
                                run_cmds(&mut h, mapper.feed_at(&[0x95, 0x00, 0x7F], &sc, 0.0));
                                render(&mut core, 512);
                                let st = snap(&mut h);
                                assert!(st.decks[0].playing);
                                run_cmds(&mut h, mapper.feed_at(&[0x95, 0x00, 0x00], &st, 0.02));
                                st
                            }
                            StopTrigger::JogTouchRelease => {
                                h.command(Command::Play { deck: 0 }).unwrap();
                                let sc = snap(&mut h);
                                run_cmds(&mut h, mapper.feed_at(&[0x90, 0x20, 0x7F], &sc, 0.0));
                                render(&mut core, 256);
                                let st = snap(&mut h);
                                assert!(st.decks[0].playing);
                                h.command(Command::Pause { deck: 0 }).unwrap();
                                run_cmds(&mut h, mapper.feed_at(&[0x90, 0x20, 0x00], &st, 0.02));
                                st
                            }
                        };

                        // Advance (lag + 1) audio blocks (1 drain block plus 0, 1, or 2 extra lag blocks)
                        // so the engine is paused while the mapper still holds `stale_snap`.
                        render(&mut core, (lag + 1) * 256);
                        let before = snap(&mut h).decks[0];
                        assert!(!before.playing, "case vinyl={vinyl_on} trigger={trigger:?} lag={lag} should be paused");

                        // Feed trailing MIDI jog ticks (both +1 = 0x41 and -1 = 0x3F) against the stale playing snapshot.
                        for &val in &[0x41u8, 0x3Fu8] {
                            for k in 0..ticks {
                                let cmds = mapper.feed_at(&[0xB0, cc, val], &stale_snap, 1.0 + k as f64 * 0.004);
                                run_cmds(&mut h, cmds);
                            }
                        }
                        let after_out = left(&render(&mut core, secs(0.05)));
                        let after = snap(&mut h).decks[0];
                        assert_eq!(
                            after.stutter_count, before.stutter_count,
                            "counterexample: vinyl={vinyl_on} trigger={trigger:?} lag={lag} cc=0x{cc:02x} ticks={ticks} triggered paused stutter ({} -> {})",
                            before.stutter_count, after.stutter_count
                        );
                        assert!(
                            !after.playing,
                            "counterexample: vinyl={vinyl_on} trigger={trigger:?} lag={lag} cc=0x{cc:02x} ticks={ticks} flipped playing=true"
                        );
                        let tail_out = left(&render(&mut core, secs(0.03)));
                        assert!(
                            rms(&tail_out) < 1e-4,
                            "counterexample: vinyl={vinyl_on} trigger={trigger:?} lag={lag} cc=0x{cc:02x} ticks={ticks} left audible output rms={} (head rms={})",
                            rms(&tail_out),
                            rms(&after_out)
                        );
                        checked += 1;
                    }
                }
            }
        }
    }
    assert_eq!(checked, 96);
}

// ---------------------------------------------------------------------------
// Property 2: kinematic transitions leave no residual cue/hot-cue-gate coast
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
enum PriorMotion {
    Backspin,
    PauseBrake,
    PlayStart,
    ScratchRelease,
}

#[derive(Clone, Copy, Debug)]
enum StopOp {
    CueStopAndCycle,
    HotcueGateRelease,
    HotcueGateClear,
}

fn induce_prior_motion(
    core: &mut perform_engine::core::Core,
    h: &mut perform_engine::core::CoreHandle,
    prior: PriorMotion,
    vinyl_on: bool,
) {
    match prior {
        PriorMotion::Backspin => {
            h.command(Command::Play { deck: 0 }).unwrap();
            render(core, secs(0.15));
            h.command(Command::JogTouch { deck: 0, down: true }).unwrap();
            for _ in 0..8 {
                h.command(Command::Jog {
                    deck: 0,
                    delta: -25.0,
                    mode: perform_engine::JogMode::Scratch,
                })
                .unwrap();
                render(core, 256);
            }
            h.command(Command::JogTouch { deck: 0, down: false }).unwrap();
            render(core, 256);
            assert!(snap(h).decks[0].speed < -0.5, "backspin prior must be spinning backward");
        }
        PriorMotion::PauseBrake => {
            h.command(Command::Play { deck: 0 }).unwrap();
            render(core, secs(0.25));
            h.command(Command::Pause { deck: 0 }).unwrap();
            render(core, 256);
            if vinyl_on {
                assert!(snap(h).decks[0].speed > 0.2, "pause brake under vinyl must still be coasting");
            }
        }
        PriorMotion::PlayStart => {
            h.command(Command::Play { deck: 0 }).unwrap();
            render(core, 256);
            assert!(snap(h).decks[0].playing, "play start prior must be playing");
        }
        PriorMotion::ScratchRelease => {
            h.command(Command::Play { deck: 0 }).unwrap();
            render(core, secs(0.15));
            h.command(Command::JogTouch { deck: 0, down: true }).unwrap();
            render(core, 256);
            h.command(Command::Jog {
                deck: 0,
                delta: 1.0,
                mode: perform_engine::JogMode::Scratch,
            })
            .unwrap();
            render(core, 256);
            h.command(Command::JogTouch { deck: 0, down: false }).unwrap();
            render(core, 256);
            assert!(snap(h).decks[0].running, "scratch release prior must be running");
        }
    }
}

#[test]
fn exhaustive_kinematic_transitions_leave_no_residual_cue_coast() {
    let vinyls = [
        ("instant", false),
        ("touch_release_2", true),
    ];
    let priors = [
        PriorMotion::Backspin,
        PriorMotion::PauseBrake,
        PriorMotion::PlayStart,
        PriorMotion::ScratchRelease,
    ];
    let ops = [
        StopOp::CueStopAndCycle,
        StopOp::HotcueGateRelease,
        StopOp::HotcueGateClear,
    ];

    let mut checked = 0usize;
    for &(vname, vinyl_on) in &vinyls {
        for &prior in &priors {
            for &op in &ops {
                let (mut core, mut h) = core();
                unity_mixer(&mut h);
                load(&mut h, 0, sine(440.0, 20.0, 0.5), Some(120.0));
                h.command(Command::VinylSpeed {
                    deck: 0,
                    on: vinyl_on,
                    method: VinylMethod::TouchRelease,
                    time: 2.0,
                })
                .unwrap();
                h.command(Command::HotcueGate { on: true }).unwrap();
                h.command(Command::SetCue { deck: 0, seconds: 5.0 }).unwrap();
                h.command(Command::Hotcue {
                    deck: 0,
                    index: 0,
                    action: HotcueAction::Set,
                    seconds: Some(8.0),
                })
                .unwrap();
                h.command(Command::Seek { deck: 0, seconds: 6.0 }).unwrap();
                render(&mut core, 256);

                induce_prior_motion(&mut core, &mut h, prior, vinyl_on);

                match op {
                    StopOp::CueStopAndCycle => {
                        // Press CUE to stop and jump to cue point (or preview if already stopped at cue), then release.
                        h.command(Command::Cue { deck: 0, down: true }).unwrap();
                        render(&mut core, 256);
                        h.command(Command::Cue { deck: 0, down: false }).unwrap();
                        render(&mut core, secs(0.03));
                        let stopped = snap(&mut h).decks[0];
                        assert!(
                            !stopped.playing && !stopped.running && stopped.speed.abs() < 1e-6,
                            "counterexample: vinyl={vname} prior={prior:?} op={op:?} first CUE stop left motion (playing={}, running={}, speed={})",
                            stopped.playing, stopped.running, stopped.speed
                        );
                        // Cycle CUE once more from cue standby (CuePreview -> release).
                        h.command(Command::Cue { deck: 0, down: true }).unwrap();
                        render(&mut core, 256);
                        assert!(
                            snap(&mut h).decks[0].playing,
                            "counterexample: vinyl={vname} prior={prior:?} op={op:?} second CUE press failed to enter CuePreview"
                        );
                        h.command(Command::Cue { deck: 0, down: false }).unwrap();
                        render(&mut core, secs(0.03));
                    }
                    StopOp::HotcueGateRelease | StopOp::HotcueGateClear => {
                        // Gate only activates when paused; stop via pause first if playing.
                        if snap(&mut h).decks[0].playing {
                            h.command(Command::Pause { deck: 0 }).unwrap();
                            render(&mut core, 256);
                        }
                        h.command(Command::Hotcue {
                            deck: 0,
                            index: 0,
                            action: HotcueAction::Trigger,
                            seconds: None,
                        })
                        .unwrap();
                        render(&mut core, 512);
                        let mid = snap(&mut h).decks[0];
                        assert!(
                            mid.playing,
                            "counterexample: vinyl={vname} prior={prior:?} op={op:?} hotcue gate failed to start"
                        );
                        let end_action = if matches!(op, StopOp::HotcueGateRelease) {
                            HotcueAction::Release
                        } else {
                            HotcueAction::Clear
                        };
                        h.command(Command::Hotcue {
                            deck: 0,
                            index: 0,
                            action: end_action,
                            seconds: None,
                        })
                        .unwrap();
                        render(&mut core, secs(0.03));
                    }
                }

                let settled = snap(&mut h).decks[0];
                let later_out = left(&render(&mut core, secs(0.2)));
                let later = snap(&mut h).decks[0];

                assert!(
                    !settled.playing && !later.playing,
                    "counterexample: vinyl={vname} prior={prior:?} op={op:?} stayed playing (settled={}, later={})",
                    settled.playing, later.playing
                );
                assert!(
                    !settled.running && !later.running,
                    "counterexample: vinyl={vname} prior={prior:?} op={op:?} kept coasting (settled.running={}, later.running={}, speed={})",
                    settled.running, later.running, settled.speed
                );
                assert!(
                    later.speed.abs() < 1e-6,
                    "counterexample: vinyl={vname} prior={prior:?} op={op:?} residual speed={}",
                    later.speed
                );
                assert!(
                    (later.position - settled.position).abs() < 1e-4,
                    "counterexample: vinyl={vname} prior={prior:?} op={op:?} position drifted {} -> {}",
                    settled.position, later.position
                );
                assert!(
                    rms(&later_out) < 1e-4,
                    "counterexample: vinyl={vname} prior={prior:?} op={op:?} residual audio rms={}",
                    rms(&later_out)
                );
                if matches!(op, StopOp::HotcueGateRelease) {
                    assert!(
                        (later.position - 8.0).abs() < 0.005,
                        "counterexample: vinyl={vname} prior={prior:?} op={op:?} did not return to hotcue 8.0 (got {})",
                        later.position
                    );
                }
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 24);
}

// ---------------------------------------------------------------------------
// Property 3: loadGen & HID sync never show stale artwork or hot cues
// ---------------------------------------------------------------------------

struct FailOnceTransport {
    inner: VirtualAz,
    fail_once: Arc<AtomicBool>,
}

impl Transport for FailOnceTransport {
    fn send_hid(&mut self, report: &[u8; REPORT_LEN]) -> Result<(), AzError> {
        if self.fail_once.swap(false, Ordering::SeqCst) {
            return Err(AzError::Io(-1));
        }
        self.inner.send_hid(report)
    }

    fn poll_hid(&mut self, wait: Duration) -> Vec<Vec<u8>> {
        self.inner.poll_hid(wait)
    }

    fn send_midi(&mut self, bytes: &[u8]) -> Result<(), AzError> {
        self.inner.send_midi(bytes)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArtOutcome {
    Ok,
    Http404,
    TransientErr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FailPhase {
    None,
    Load,
    UpdateArt,
    UpdateHotCues,
    Unload,
}

#[test]
fn exhaustive_loadgen_and_hid_sync_never_shows_stale_art_or_hotcues() {
    let art_a = vec![0xFF, 0xD8, 0xAA, 0x01];
    let art_b = vec![0xFF, 0xD8, 0xBB, 0x02];
    let hc_a = hot_cues_from_secs(&[1.0, 2.0], 60_000);
    let hc_b = hot_cues_from_secs(&[5.0, 6.0], 90_000);
    let empty_hc = [HotCue::empty(); 8];

    let lag_options = [0u8, 1u8];
    let art_outcomes = [ArtOutcome::Ok, ArtOutcome::Http404, ArtOutcome::TransientErr];
    let clear_first_opts = [false, true];
    let fail_phases = [
        FailPhase::None,
        FailPhase::Load,
        FailPhase::UpdateArt,
        FailPhase::UpdateHotCues,
        FailPhase::Unload,
    ];

    let mut checked = 0usize;
    for &snap_lag in &lag_options {
        for &art_outcome in &art_outcomes {
            for &clear_first in &clear_first_opts {
                for &fail_phase in &fail_phases {
                    let sim = SimHandle::default();
                    let opener_sim = sim.clone();
                    let fail_once = Arc::new(AtomicBool::new(false));
                    let fail_flag = fail_once.clone();

                    let mut az = XdjAz::with_opener(Box::new(move || {
                        opener_sim.open().map(|inner| {
                            Box::new(FailOnceTransport { inner, fail_once: fail_flag.clone() })
                                as Box<dyn Transport>
                        })
                    }))
                    .unwrap();

                    // Load Track A (gen = 1) with art_a and hc_a.
                    let track_a = AzTrack {
                        title: "Track A".into(),
                        total_ms: 60_000,
                        art_jpeg: art_a.clone(),
                        hot_cues: hc_a,
                        ..Default::default()
                    };
                    az.load(1, &track_a).unwrap();
                    assert_eq!(decode_large_art(&sim, 1).as_deref(), Some(art_a.as_slice()));
                    assert_eq!(decode_hot_cues(&sim, 1), Some(hc_a));

                    // Same-track refresh path (mirrors PerformModel.sendTrackInfo(clearArtworkFirst: ...)).
                    if !clear_first {
                        match art_outcome {
                            ArtOutcome::Ok => {
                                if fail_phase == FailPhase::UpdateArt {
                                    fail_once.store(true, Ordering::SeqCst);
                                    assert!(az.update_artwork(1, &art_a).is_err());
                                }
                                az.update_artwork(1, &art_a).unwrap();
                                assert_eq!(decode_large_art(&sim, 1).as_deref(), Some(art_a.as_slice()));
                            }
                            ArtOutcome::Http404 => {
                                az.update_artwork(1, &[]).unwrap();
                                assert_eq!(decode_large_art(&sim, 1).as_deref(), Some(&[][..]));
                            }
                            ArtOutcome::TransientErr => {
                                // On transient HTTP failure with clearArtworkFirst=false, caller skips update_artwork.
                                assert_eq!(
                                    decode_large_art(&sim, 1).as_deref(),
                                    Some(art_a.as_slice()),
                                    "transient error must not wipe existing art when clearArtworkFirst=false"
                                );
                            }
                        }
                    }

                    // Switch to Track B (gen = 2): synchronous empty art; hotcues gated by gen match.
                    let display_gen = 2u64;
                    let grid_snap_gen = if snap_lag == 0 { 2u64 } else { 1u64 };
                    let initial_hc = if grid_snap_gen == display_gen { hc_b } else { empty_hc };
                    let track_b_initial = AzTrack {
                        title: "Track B".into(),
                        total_ms: 90_000,
                        art_jpeg: Vec::new(),
                        hot_cues: initial_hc,
                        ..Default::default()
                    };

                    if fail_phase == FailPhase::Load {
                        fail_once.store(true, Ordering::SeqCst);
                        assert!(az.load(1, &track_b_initial).is_err());
                    }
                    az.load(1, &track_b_initial).unwrap();

                    // Immediately after load, Track A's art and hot cues must NEVER leak onto Track B.
                    assert_eq!(
                        decode_large_art(&sim, 1).as_deref(),
                        Some(&[][..]),
                        "counterexample: lag={snap_lag} outcome={art_outcome:?} clear={clear_first} fail={fail_phase:?} leaked stale Track A art on Track B load"
                    );
                    assert_eq!(
                        decode_hot_cues(&sim, 1),
                        Some(initial_hc),
                        "counterexample: lag={snap_lag} outcome={art_outcome:?} clear={clear_first} fail={fail_phase:?} leaked wrong hotcues on Track B load"
                    );

                    // Snapshot catches up for hot cues (also exercise transient write fault on snap_lag == 0 refresh).
                    if fail_phase == FailPhase::UpdateHotCues {
                        fail_once.store(true, Ordering::SeqCst);
                        assert!(az.update_hot_cues(1, &hc_b).is_err());
                    }
                    az.update_hot_cues(1, &hc_b).unwrap();
                    assert_eq!(decode_hot_cues(&sim, 1), Some(hc_b));

                    // Async /art/{id} delivery for Track B.
                    if art_outcome == ArtOutcome::Ok {
                        if fail_phase == FailPhase::UpdateArt {
                            fail_once.store(true, Ordering::SeqCst);
                            assert!(az.update_artwork(1, &art_b).is_err());
                        }
                        az.update_artwork(1, &art_b).unwrap();
                        assert_eq!(decode_large_art(&sim, 1).as_deref(), Some(art_b.as_slice()));
                    } else if art_outcome == ArtOutcome::Http404 {
                        if fail_phase == FailPhase::UpdateArt {
                            fail_once.store(true, Ordering::SeqCst);
                            assert!(az.update_artwork(1, &[]).is_err());
                        }
                        az.update_artwork(1, &[]).unwrap();
                        assert_eq!(decode_large_art(&sim, 1).as_deref(), Some(&[][..]));
                    } else {
                        // Transient HTTP error on Track B leaves the synchronously cleared 0x33 empty.
                        assert_eq!(decode_large_art(&sim, 1).as_deref(), Some(&[][..]));
                    }

                    // Unload must clear 0x33 and keep internal state loaded if HID write fails once.
                    if fail_phase == FailPhase::Unload {
                        fail_once.store(true, Ordering::SeqCst);
                        assert!(az.unload(1).is_err());
                        assert!(
                            az.is_loaded(1),
                            "counterexample: unload mutated internal state despite HID failure"
                        );
                    }
                    az.unload(1).unwrap();
                    assert!(!az.is_loaded(1));
                    assert_eq!(decode_large_art(&sim, 1).as_deref(), Some(&[][..]));
                    assert_eq!(sim.lock().deck_flags(1).map(|f| f.0), Some(false));
                    checked += 1;
                }
            }
        }
    }
    assert_eq!(checked, 60);
    // Sanity check packet builder invariant directly.
    let zero_art = protocol::large_art(1, &[]);
    assert_eq!(zero_art.len(), 1);
}
