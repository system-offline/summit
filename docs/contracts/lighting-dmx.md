# Lighting & DMX

## Scope
- `mac/Sources/Summit/Lighting/LightControlBarView.swift`
- `mac/Sources/Summit/Lighting/LightStageView.swift`
- `mac/Sources/Summit/Lighting/LightScreenView.swift`
- `mac/Sources/Summit/Lighting/LightPanelView.swift`
- `mac/Sources/Summit/Lighting/LightTimelineLanes.swift`
- `mac/Sources/Summit/Lighting/LightDeckRowView.swift`

## Inputs
- Mouse/accessibility events on live pads (`LPadButton`: House, Freeze), `LBuildButton`, `LFlatButton` (Blackout), `LEnergyBox`, and Lighting mini-deck `PKKey` transport controls.
- `LightModel` discrete state observed via `PKObservation` scopes (blackout, build, energy level, active panel tab, error state, deck count).
- Live lighting snapshots from `LightModel.shared.liveLighting?.liveStatus()` (polled at 2 Hz by `LPadsBox` while active) and `LColorSets.shared.refreshStatus()` (polled every `0.9` s while active).
- Perform `FrameDriver` ticks driving `LightDeckRowView` meters/strips, `LMixBox` master percentage, and `LBuildButton` countdown while building.

## Outputs
- Lighting override commands (`pressHouse`, `pressFreezeFrame`, `release`, `setBlackout`, `tapBuild`, `holdBuild`, `dropBuild`, `LightEnergy.shared.set`).
- AppKit control bar, mini-deck row, stage container (`VizStageView` / `offCard` / `Videos`), side panel (`Tracks`, `Shows`, `Pixels`, `Rig`), and cached `ImageRenderer` timeline lane bitmaps.
- Live status polls suspended immediately when lighting turns off or `setScreenActive(false)` runs.

## Threading
- Main thread only (`@MainActor`).
- Font glyph rasterization (`atLaunch()`) runs off the main thread on `.utility` QoS before first draw.
- No blocking DMX I/O on the main thread; live frame and status reads pull precomputed snapshots.

## Latency Class
- `musical (<10 ms)` for live pads (`LPadButton` House / Freeze) and mini-deck `PKKey` transport controls.
- `ui (<100 ms)` for lighting editor, control-bar toggles, stage swaps, side panel tabs, and timeline lane resizing.

## Invariants
- `LPadButton` fires `action()` on `mouseDown` with the `0.15` s stale-click guard (`ADR-0003`, `ADR-0010`); `wasPressed` prevents double-firing on `mouseUp`, while `acceptsFirstMouse(for:)` and `accessibilityPerformPress()` remain enabled.
- `LBuildButton` stays one overloaded button with its `0.35` s tap-vs-hold `Timer.scheduledTimer` threshold (`ADR-0006`).
- Every timer and deferral in scope carries an inline `// ADR-0006` or `// ADR-0010` citation: `0.9` s color-set poll, `0.5` s pad status poll, `0.012` to `0.057` s transition/prebuild deferrals, and `0.12` s resize settle debounces.
- `LPadsBox` and `LColourSetBox` invalidate their repeating timers whenever lighting is off or the screen is inactive.
- `ShellWindows` never parks a window's `contentView` to a blank placeholder on `NSWindow.didChangeOcclusionStateNotification` (parking happens only on miniaturize or main-window close; `didDeminiaturize`, `didBecomeMain`, `didExpose`, `didBecomeKey`, and visible occlusion notifications outside `testMode` always unpark). `VizStageView` updates running state whenever width or height crosses `1` pt and debounces GPU `releaseTargets()` by `1.5` s on pause so transient occlusion flips never flash black.
- `LightDisplayLinkHost` gates on `PerformModel.isDrivingVisibly` (not just `isDriving`) and `window?.occlusionState.contains(.visible) == true || FrameDriver.useTimer` so a separated Lighting window keeps driving deck updates when the main Perform window is occluded, and `PerformDisplayLinkHost` re-claims on visible occlusion changes.
- Note: `LFlatButton` (used by Blackout in `LPadsBox`) currently fires on `mouseUp` and is tracked separately from `LPadButton`.
- `LightShowsTableView` accepts first mouse (`acceptsFirstMouse(for:) == true`), focuses on `mouseDown`, supports multi-selection (`allowsMultipleSelection == true`, `Cmd+A` / `Shift+click` / `Cmd+click` / `Esc` synced through `LightModel.setSelection` with `selectedIDs` as the single source of truth; external writes to `LightModel.selectedID` reset `selectedIDs`), and selects plain unmodified clicks on unselected rows immediately via `onSelectRow` (`selectClickedRow`) so slight pointer movement during a click cannot be swallowed by drag initiation. There is no trailing single-click `action` (so `Shift`/`Cmd` multi-selection is never collapsed on `mouseUp`), `didSelectOnMouseDown` suppresses the redundant `tableViewSelectionDidChange` callback on plain clicks, and right-clicking inside a multi-selection preserves it so `menuItems()` passes all selected track IDs to `trackMenu`.

## Fitness Test
- `mac/Tests/PerformTests/LightingFixTests.swift`
- `scripts/contract-check.sh`
