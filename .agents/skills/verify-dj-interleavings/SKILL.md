---
name: verify-dj-interleavings
description: "Run bounded exhaustive interleaving checks against the real Summit Perform engine, XDJ-AZ mapper, and virtual HID transport to guard snapshot-lag paused stutter, residual cue/hot-cue-gate coast, and stale artwork or hot-cue display sync. Use when modifying perform/engine/src/deck.rs, perform/engine/src/xdjaz_map.rs, perform/engine/src/xdjaz.rs, or perform/xdjaz/src/lib.rs."
---

# Verify DJ Interleavings

This skill runs `perform/engine/tests/formal_interleavings.rs` directly against the real Rust implementations (`Core`, `Deck`, `AzMapper::feed_at`, `XdjAz`, and `perform_xdjaz::sim::SimHandle`) instead of a separate abstract model. Local checks showed `tlc`, `lean`, and `z3` are not installed on this machine, so bounded exhaustive execution over the real code gives zero model drift and a fast single-command rerun.

## One-Line Rerun Command

```sh
SUMMIT_PERFORM_OUTPUT=null SUMMIT_PERFORM_VOLUME=0 ~/summit-wt/.bin/heavy cargo test --offline --manifest-path perform/Cargo.toml -p perform_engine --test formal_interleavings
```

## Properties Verified

1. **`exhaustive_snapshot_lag_never_triggers_paused_stutter`**
   - **Property:** Trailing MIDI jog ticks (`0x21`, `0x22`) decoded by `AzMapper::feed_at` with a stale `playing = true` snapshot never trigger paused CDJ 75 Hz stutter or flip playback back on.
   - **Harm prevented:** Phantom buzzing/stuttering after pausing, releasing CUE, releasing a Hot Cue Gate pad, or releasing the jog platter.
   - **Bounds:** `vinyl` in `[false, true]` × 4 stop triggers (`Pause`, `CueRelease`, `HotcueGateRelease`, `JogTouchRelease`, feeding `Cue`, `Hotcue`, and `JogTouch` MIDI through `AzMapper::feed_at`) × `lag` in `[0, 1, 2]` extra 256-frame blocks after the drain block × CCs `[0x21, 0x22]` × both directions (`0x41`, `0x3F`) × tick bursts `[1, 5]` (96 cases).
   - **Not covered:** Physical USB-MIDI hardware jitter or non-XDJ-AZ controller mappers.

2. **`exhaustive_kinematic_transitions_leave_no_residual_cue_coast`**
   - **Property:** Stopping via `CUE`, releasing a Hot Cue Gate pad, or clearing a held Hot Cue Gate pad always leaves `playing == false`, `running == false`, `|speed| < 1e-6`, zero position drift, and silent audio.
   - **Harm prevented:** Deck coasting or buzzing after CUE stop or Hot Cue Gate release following vinyl ramps, scratches, or backspins.
   - **Bounds:** `vinyl` in `[INSTANT, TouchRelease(2.0)]` × 4 prior motions (`Backspin`, `PauseBrake`, `PlayStart`, `ScratchRelease`) × 3 stop ops (`CueStopAndCycle`, `HotcueGateRelease`, `HotcueGateClear`) (24 cases).
   - **Not covered:** Keylock stretcher tail transitions and multi-deck sync follower interactions.

3. **`exhaustive_loadgen_and_hid_sync_never_shows_stale_art_or_hotcues`**
   - **Property:** Loading Track B after Track A clears `0x33` artwork synchronously, gates `0x30` hot cues on matching `gen`, preserves existing artwork on transient HTTP errors when `clearArtworkFirst == false`, clears `0x33` on `404` or `unload`, and leaves `XdjAz::is_loaded(1) == true` if an `unload` HID write fails so retry converges.
   - **Harm prevented:** Stale Track A artwork or hot cues flashing on Track B on the XDJ-AZ jog screen or overview waveform.
   - **Bounds:** 2 tracks × snapshot lag `[0, 1]` × art outcomes `[Ok, Http404, TransientErr]` × `clearArtworkFirst` `[false, true]` × single transient HID write failure in `[None, Load, UpdateArt, UpdateHotCues, Unload]` (60 cases).
   - **Not covered:** Direct execution of `perform/engine/src/xdjaz.rs` (the test mirrors its `gen`-guard contract while exercising `XdjAz`, `protocol`, and `SimHandle` directly), Swift `PerformModel.sendTrackInfo` HTTP client timing, and physical XDJ-AZ firmware rendering of `0x30` / `0x33`.

## Covered Files and Functions

- `perform/engine/src/deck.rs` (`DeckMotor`, `PlatterMotion`, `jog`, `jog_touch`, `exit_backspin`, `cue`, `hotcue`, `update_speed`, `control`, `render`)
- `perform/engine/src/xdjaz_map.rs` (`AzMapper::feed_at`, jog mode selection)
- `perform/xdjaz/src/lib.rs` (`XdjAz::load`, `send_track`, `update_artwork`, `update_hot_cues`, `unload`, `is_loaded`)
- `perform/xdjaz/src/protocol.rs` (`large_art`, `hot_cues`)
- `perform/engine/tests/formal_interleavings.rs` (mirrored contract only for `perform/engine/src/xdjaz.rs` `gen` guard and `PerformModel.sendTrackInfo` `clearArtworkFirst` rules)

**Last confirmed sync commit:** `pending-commit`

## Triage and Maintenance

- **Real bug vs test error:** Every failure prints a `counterexample:` line naming the exact parameter tuple and observed invariant mismatch. Reproduce the single tuple in a debugger or inspect the referenced production function before editing the test. Never weaken an assertion to silence a failure.
- **Intended behavior change:** If an intentional product change alters one of the invariants above, update the corresponding test bound/assertion and `docs/contracts/hardware-controllers.md` in the same commit, rerun the command above, and confirm fail-closed behavior against a scratch break.
- **Fail-closed check (after major edits):** Temporarily remove a guard (for example, omit `self.motion = PlatterMotion::Motor;` in `Deck::hotcue` Release or omit `large_art(deck, &[])` in `XdjAz::unload`), confirm the test fails with a `counterexample:`, and revert the scratch break.
- **Moving the sync commit:** Only update `Last confirmed sync commit` after verifying the test covers the latest code on the covered files and passes via `~/summit-wt/.bin/heavy`. Use `/maintain-formal-verification-skill` to audit drift after commits that skipped this check.
