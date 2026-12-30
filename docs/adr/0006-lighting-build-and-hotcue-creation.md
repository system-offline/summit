# ADR-0006: Keep single Lighting Build button; create empty Hot Cues on mouseDown

## Status
Accepted (2026-12-29, user product decision)

## Context
Two interaction choices in the contract audit could not be settled by benchmarks alone:
1. Lighting's `LBuildButton` (`mac/Sources/Summit/Lighting/LightControlBarView.swift`) overloads tap (8-bar auto build) and hold (manual build after a `350` ms timer) onto one button.
2. Empty Hot Cue pads (`PKPad` in `PKControls.swift` and legacy SwiftUI `HotCuePad` in `DeckCueAndPads.swift`) created new cues on `mouseUp` so users could drag off to cancel, landing ~80 ms late when marking a playing beat.

## Decision
1. **Lighting `LBuildButton`:** Keep one overloaded button with its `350` ms tap-vs-hold threshold.
2. **Empty Hot Cue pads:** Create empty Hot Cue pads on `mouseDown` so cues land on the beat immediately. Users rely on `⌘Z` undo for accidental presses (`PerformModel.hotcue` already registers undo). Modifier-clear (`⇧`/`⌥`-click) remains on `mouseUp` so destructive clears stay drag-off cancelable.

## Rejected Alternatives
- **Split `LBuildButton` into separate `BUILD` and `HOLD` buttons.** Rejected by the user to preserve lighting bar space.
- **Keep empty Hot Cue creation on `mouseUp`.** Rejected by the user in favor of immediate on-beat marking with `⌘Z` undo.

## Consequences
- **Pros.** Lighting bar stays compact. Marking a Hot Cue live lands on `mouseDown` with zero release latency.
- **Cons.** Holding `LBuildButton` still waits `350` ms before manual build begins. An accidental unmodified tap on an empty Hot Cue pad sets the cue immediately and must be reverted with `⌘Z` (or `⇧`/`⌥`-click / right-click Clear).
