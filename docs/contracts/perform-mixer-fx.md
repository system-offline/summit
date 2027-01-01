# Perform Mixer & FX Strip

## Scope
- `mac/Sources/Summit/Perform/AppKit/PKMixerView.swift`
- `mac/Sources/Summit/Perform/PerformFXStripView.swift`
- `mac/Sources/Summit/Perform/PerformFX.swift`
- `mac/Sources/Summit/Perform/RailKit.swift`

## Inputs
- Mouse drags on mixer faders/knobs and clicks on Beat FX `ON`, `TAP`, `DROP`, beat step, band kill, and colour FX controls.
- `EngineFrame` meter levels and 10 Hz `PerformFXModel` engine state polls.

## Outputs
- Mixer and FX `EngineCommand`s and JSON FX commands to `perform_engine`.
- AppKit / `CALayer` mixer meters and FX strip views.

## Threading
- Main thread only (`@MainActor`).
- Meter updates write directly to `CALayer`s without triggering SwiftUI or whole-window layout.

## Latency Class
- `musical (<10 ms)` for Beat FX `ON`, `TAP`, `DROP`, beat step, band kill, and fader/knob gestures.

## Invariants
- Live FX `RailKey` controls (`ON`, `TAP`, `DROP`, beat step, band kill) fire on `mouseDown` (`onPress = true`, ADR-0002) with the `0.15` s stale-click guard (ADR-0003).
- Perform preserves `-6.0` dB default master bus headroom and `0.8` master/headphone defaults; Library `PlayerStore` matches Perform's gain staging (ADR-0001).
- `ContextRing.show(_:row:menu:ended:)` in `RailKit.swift` accepts an optional `ended` callback invoked by `ContextRing.hide()` (and clears `shown = nil`) so table callers never leave stale `menuRow` indices or context rings behind.

## Fitness Test
- `mac/scripts/uiqa.sh --optimized --filter ContractLatencyTests`
- `perform/engine/tests/audit_mixer.rs`
- `scripts/contract-check.sh`
