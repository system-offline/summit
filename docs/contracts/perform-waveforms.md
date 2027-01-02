# Perform Waveforms

## Scope
- `mac/Sources/Summit/Perform/WaveView.swift`
- `mac/Sources/Summit/Perform/WaveLanes.swift`
- `mac/Sources/Summit/Perform/WaveClock.swift`
- `mac/Sources/Summit/Perform/PerformWaveGrab.swift`

## Inputs
- Mouse clicks, drags, scroll/pinch zoom on `.zoom` and `.overview` waveform views.
- Lock-free `EngineFrame` playheads and zero-copy waveform mipmaps.

## Outputs
- 120 Hz Metal scrolling waveform lanes (`PerformWaveLanesView` + off-main-thread `PerformWaveClock`).
- Cached overview `CGImage` stills rendered off the main thread (`stillQueue`).
- `.jogTouch`, `.jog(mode: .scratch)`, and `.seek` engine commands.

## Threading
- Scrolling playhead frames render on `perform.waveclock` (`CADisplayLink` thread) while playing and not scratching.
- Overview stills render on `perform.overview` (`DispatchQueue`, `.userInitiated`); main thread only swaps `CGImage` layer contents.

## Latency Class
- `musical (<10 ms)` for waveform grab, scrub, and click-to-jump.

## Invariants
- Dragging a playing zoomed waveform grabs immediately past `1.5` pt of movement or after `0.06` s hold without moving (ADR-0003).
- `PerformWaveGrab` guarantees `.jogTouch(down: false)` on mouse-up, `Esc`, window resign, or button-release watchdog so a deck never stays held.
- No overview still renders occur during steady playback when cues, loops, and zoom do not change.
- Practice Mode (`PracticeMode.shared.enabled`) hides `.zoom` scrolling lanes (waveform columns, beat grid, bar numbers, vocal bands, accent ticks, loop regions, track edges, dim overlay, cues, hot cues, slip shadow, and playhead) while keeping cached GPU mipmaps intact and keeping `.overview` full-track waveforms visible and working normally; toggling posts `PracticeMode.changedNotification` to redraw zoomed lanes immediately even when paused.
- `PerformWaveLanesView.updateScale()` caps live Metal backing pixels via `MetalDrawableBudget.cappedSize`; `PerformWaveLanesView.submit` reports pending/stuck drawables, slow waits (`> 50 ms`), nil streaks (`>= 5`), and inflight skip streaks (`>= 10`) to `RuntimeWatchdog`; `PerformWaveClock` reports display-link lifecycle and frame probes (see `compositor-and-live-stability.md`, ADR-0013).
- `WaveView` and `WaveLanes` guard `viewDidChangeBackingProperties()` on unchanged `(backingScaleFactor, colorSpace)` to avoid redundant overview refreshes and redraws (`ADR-0014`).
- `PerformWaveClock.release()` pauses the display link immediately (`paused = true`, `l.isPaused = true` on the clock thread) and notifies `RuntimeWatchdog` inactive; `post()` detects `wasInactive` or screen changes (`lastScreen`) and re-registers active.
- `WaveRenderer` builds `maxTable` at `.userInitiated` priority, and `WaveView` skips `makeStills` while `binsBuffer` is nil to eliminate blank double-renders.

## Fitness Test
- `mac/scripts/uiqa.sh --optimized --filter ContractLatencyTests`
- `mac/scripts/uiqa.sh --optimized --filter PerformDragTests`
- `scripts/contract-check.sh`
