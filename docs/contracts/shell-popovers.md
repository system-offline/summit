# Shell Popovers

## Scope
- `mac/Sources/Summit/Shell/FramedPopover.swift`
- `mac/Sources/Summit/Perform/AppKit/PKit.swift`

## Inputs
- Toggle button clicks requesting transient SwiftUI or AppKit popovers (tag filter, BPM, grid check, controller menus).
- Outside clicks and `Esc` closing transient popovers.

## Outputs
- Anchored `NSPopover` window containing live interactive content.

## Threading
- Main thread only (`@MainActor`).

## Latency Class
- `ui (<100 ms)` end-to-end click-to-visible latency.

## Invariants
- Popovers must not hide main-thread layout work behind multi-step artificial timer chains that push open latency toward 50 ms (ADR-0002, ADR-0005).
- `justClosed` lockout window must stay tight enough (`<= 0.12` s) to prevent click-through double-open without swallowing deliberate quick re-clicks.
- `PKView` invalidates custom-drawn `.onSetNeedsDisplay` views on size change, unhide, window attach, and backing-property change, tracks `backingScaleFactor` in `keptKey`, and flushes dirty `keepsContents` views via `PKView.flushDirtyKept(in:)` on screen reveal without bumping `keptVersion` when `!keptDirty`.

## Fitness Test
- `mac/scripts/uiqa.sh --optimized --filter ContractLatencyTests`
- `scripts/contract-check.sh`
