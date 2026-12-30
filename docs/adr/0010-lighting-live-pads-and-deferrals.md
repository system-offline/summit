# ADR-0010: Lighting live pads, status polls, and editor deferrals

## Status
Accepted (2026-12-29, Phase 2 contract audit)

## Context
Lighting combines `musical (<10 ms)` live performance controls (`LPadButton` for House and Freeze) with `ui (<100 ms)` editor, stage, and panel surfaces (`LightControlBarView`, `LightStageView`, `LightScreenView`, `LightPanelView`, `LightTimelineLanes`, `LightDeckRowView`). Two timing issues needed resolution and explicit documentation:
1. `LPadButton` fired `action()` on `mouseUp` with no stale-click guard, adding release latency to live House and Freeze triggers and risking late replay after a main-thread stall.
2. AppKit and SwiftUI lighting editor surfaces use short run-loop deferrals, resize settle debounces, and low-rate status polls so first-time tab creation, window-layer rebuilds, and divider drags do not block playback or frame pacing.

## Decision
1. **Fire `LPadButton` on `mouseDown` with the `0.15` s stale-click guard.** Drop queued `mouseDown` events where `e.timestamp > 0 && ProcessInfo.processInfo.systemUptime - e.timestamp > 0.15` (ADR-0003). Immediately record `pressed = true` and `wasPressed = true` and invoke `action()` on `mouseDown`. Reset `wasPressed` and `pressed` on `mouseUp` without double-firing. Keep `acceptsFirstMouse(for:)` and `accessibilityPerformPress()` intact.
2. **Keep `LBuildButton`'s `0.35` s tap-vs-hold timer.** Covered by ADR-0006 as a single overloaded button.
3. **Keep bounded status polling while Lighting is active and visible:**
   - `LColourSetBox` (`LightControlBarView.swift`): `0.9` s repeating `Timer` on `RunLoop.main` (`.common` mode) calling `LColorSets.shared.refreshStatus()`. Stopped when lighting turns off or the screen hides.
   - `LPadsBox` (`LightControlBarView.swift`): `0.5` s (2 Hz) repeating `Timer` on `RunLoop.main` (`.common` mode) calling `tick()` for live House countdown and Freeze state. Live pad clicks also call `tick()` synchronously after issuing the override command.
4. **Keep one-frame (`0.012` s) and short (`0.03` to `0.057` s) UI transition deferrals** so controls paint in the click frame before AppKit layer-tree rebuilds or SwiftUI hosting mounts run:
   - `LEnergyBox` (`LightControlBarView.swift`): `0.012` s `ShellRunLoop.after` when switching Lighting from off to Lounge/Peak so the segmented button paints before engine startup.
   - `LightStageView.swift`: two `0.012` s `ShellRunLoop.after` calls deferring stage source swap (`update()`) and `dim`/`offCard` visibility flip on lighting on/off toggle.
   - `LightScreenView.swift`: `0.03` s `ShellRunLoop.after` letting SwiftUI timeline regions catch up after switching onto Lighting; `0.012` s `ShellRunLoop.after` mounting the `Videos` host on the frame after hiding the stage.
   - `LightPanelView.swift`: `0.012` s `ShellRunLoop.after` in `hostSoon` (mounting `KeptHostingView` before setting `rootView`) and in `sideChanged()` (first-visit tab switch); `0.057` s and `0.012` s `ShellRunLoop.after` staging Shows list and footer insertion; twelve `0.014` s stepped `ShellRunLoop.after` calls laying out veiled prebuilt Rig/Pixels hosting views at idle so first click avoids a `35` ms stall.
5. **Keep `0.12` s resize settle debounces** during divider or window drags so SwiftUI hosting views and `ImageRenderer` lane bitmaps stretch cleanly during motion instead of re-rendering on every drag event:
   - `LightScreenView.swift`: `0.12` s `ShellRunLoop.after` before applying a new timeline/status width.
   - `LightPanelView.swift`: `0.12` s `ShellRunLoop.after` before applying a new panel width.
   - `LightTimelineLanes.swift`: `0.12` s `DispatchQueue.main.asyncAfter` before regenerating lane snapshots.

## Rejected Alternatives
- **Keep `LPadButton` firing on `mouseUp` for drag-off cancellation.** Rejected because House and Freeze are reversible live toggles; release latency makes beat-timed hits land late.
- **Drop stale `mouseUp` events or fire without `wasPressed` tracking.** Rejected because stale-dropped presses must never trigger on release, and normal presses must not double-fire.
- **Replace the `0.9` s and `0.5` s status polls with per-frame polling.** Rejected because color-set status and beat-countdown text do not need 60 to 120 Hz FFI reads.
- **Remove the `0.012` s staging deferrals and `0.12` s resize debounces.** Rejected because AppKit layer-tree rebuilds, SwiftUI first-mount construction, and per-pixel `ImageRenderer` lane redraws would spike past the 8.3 ms frame budget and hitch active playback.

## Consequences
- **Pros.** House and Freeze pads trigger immediately on `mouseDown`, drop stale hitch backlogs, and release cleanly. First-time tab switches, Videos mount, and divider drags stay responsive without stalling live decks. Status polling stops completely when lighting is off or hidden.
- **Cons.** Accidental unmodified clicks on House or Freeze fire immediately (toggle again to revert). The `House · drop in N` beat countdown can lag engine changes by up to `0.5` s between clicks, though the clicked pad updates synchronously via `tick()`. Divider drags briefly stretch lane images for up to `120` ms before snapping sharp.
