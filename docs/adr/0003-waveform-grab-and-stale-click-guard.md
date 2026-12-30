# ADR-0003: Waveform grab disambiguation and stale-click guard

## Status
Accepted (2026-12-29)

## Context
Two timing hazards existed in live Perform input:
1. A zoomed playing waveform supports both click-to-jump and press-and-hold platter grab. The original `0.15` s hold timer and `4` pt movement threshold felt visibly delayed when dragging a playing waveform.
2. When the main thread hitched while a track played, AppKit queued `.leftMouseDown` events. Because `CoreHandle::command_now` stamped events with delivery time rather than `NSEvent.timestamp`, the engine's `STALE_AFTER` guard could not discard them, causing rapid Cue clicks to replay after clicking stopped.

## Decision
- Lower `PerformWaveView.holdDelay` to `0.06` s and drag movement threshold to `1.5` pt.
- Keep `PerformWaveGrab`'s `0.1` s button-release watchdog and `0.025` s queue-full release retry so a grabbed deck can never stick.
- Drop `mouseDown` events in `PKKey`, `PKPad`, and `onPress` `RailKey` controls when `systemUptime - e.timestamp > 0.15` s, while always allowing `mouseUp` to release any held control.

## Rejected Alternatives
- **Remove `holdDelay` entirely and grab immediately on `mouseDown`.** Rejected because click-to-jump on a playing zoomed waveform would momentarily stop playback on every click.
- **Drop stale `mouseUp` events as well.** Rejected because dropping a release would leave `CUE` or a Hot Cue stuck down.

## Consequences
- **Pros.** Waveform dragging feels immediate, queued hitch backlogs never replay after the user stops tapping, and held buttons always release cleanly.
- **Cons.** A very slow click held longer than `60` ms on a playing zoomed waveform triggers a brief platter touch before releasing. Under extreme >150 ms main-thread stalls, momentary button presses are intentionally dropped rather than firing late.
