# ADR-0002: Separate musical (<10 ms) and UI (<100 ms) latency classes

## Status
Accepted (2026-12-29)

## Context
Earlier sessions treated live DJ controls and general UI chrome under one single-frame budget (`8.3` ms at 120 Hz). That led to two failures: performance keys inherited AppKit's `mouseUp`-on-release default (~80 ms click-to-audio latency), and slow UI operations were sliced across `9` ms timers (`FramedPopover.stage`, `RowStage.Turn`, `DecksFollow`) to pass single-frame tests while increasing real click-to-result latency.

## Decision
Classify every module contract as `musical (<10 ms)`, `ui (<100 ms)`, or `background`:
- `PKKey.onPress` defaults to `true` (`mouseDown` firing). Non-musical `PKKey` buttons must explicitly opt out with `onPress = false` and a reason.
- Live `RailKey` controls in Perform FX (`ON`, `TAP`, `DROP`, beat step, band kill) set `onPress = true`.
- `musical` files cannot add `Timer`, `Task.sleep`, `asyncAfter`, or `ShellRunLoop.after` without an `// ADR-NNNN` citation verified by `scripts/contract-check.sh`.

## Rejected Alternatives
- **Leave `onPress = false` as default and opt in per button.** Rejected because prior agents forgot to opt in loops, beat jumps, sync, slip, quantize, stem pads, FX `ON`, `TAP`, and `DROP`.
- **Keep multi-step `9` ms staging timers to satisfy 120 Hz frame tests.** Rejected because it games single-frame duration (Goodhart's Law) at the expense of real wall-clock latency.

## Consequences
- **Pros.** Live DJ timing feels immediate on press, and new `PKKey` controls inherit safe musical behavior automatically.
- **Cons.** Live controls cannot be canceled by dragging off the button after `mouseDown`. Non-musical `PKKey` instances (like background job triggers) must remember to set `onPress = false`.
