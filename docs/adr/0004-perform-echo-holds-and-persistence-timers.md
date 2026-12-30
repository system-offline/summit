# ADR-0004: Existing Perform echo holds, polls, and persistence timers

## Status
Accepted (2026-12-29, baseline inventory)

## Context
Phase 1 `musical` files contain several non-input timers added organically before the contract system existed. Rather than churning unrelated background timers in Phase 1, this ADR inventories each one with its rationale and tradeoff so `scripts/contract-check.sh` guards against new unannotated timers.

## Decision
Keep the following timers temporarily under `ADR-0004`:
- `PerformModel.swift` (`startSlowTimer`, `0.25` s repeating): polls slow 4 Hz deck metadata (memory cues, status) off the 120 Hz frame path.
- `PerformModel.swift` (`scheduleCueSave`, `400` ms `Task.sleep`): coalesces disk/API hot cue writes after rapid edits.
- `PerformModel.swift` (`holds`, `0.45` s local echo lock): suppresses engine snapshot echo on UI-dragged knobs/faders so controls do not twitch back before the next audio callback.
- `WaveView.swift` (`PerformWaveZoom.seconds`, `0.4` s `Timer`): coalesces `FastPrefs` zoom persistence after pinch/scroll stops.
- `PerformFX.swift` (`0.1` s repeating poll + `0.06` s `settle()` one-shot `Timer`): reads FX engine state at 10 Hz and pauses polling briefly after a UI FX send so controls do not flicker back before the 128-frame audio block applies it.

## Rejected Alternatives
- **Delete all persistence/polling timers immediately.** Rejected because writing `FastPrefs` or calling the core API on every scroll/pad edit adds real main-thread I/O stalls.

## Consequences
- **Pros.** Baseline Phase 1 contracts pass static verification cleanly while locking down the exact set of allowed timers.
- **Cons.** `PerformModel.holds` (`0.45` s) can temporarily hide simultaneous hardware controller moves on the UI; Phase 2 should narrow echo holds to round-trip sequence numbers where possible.
