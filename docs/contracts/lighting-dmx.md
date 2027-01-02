# Lighting & DMX

## Scope
- `mac/Sources/Summit/Lighting/LightControlBarView.swift`
- `mac/Sources/Summit/Lighting/LightShowStripView.swift`
- `mac/Sources/Summit/Lighting/LightEditWorkspace.swift`
- `mac/Sources/Summit/Lighting/LightingShowStore.swift`
- `mac/Sources/Summit/Lighting/LightStageView.swift`
- `mac/Sources/Summit/Lighting/LightScreenView.swift`
- `mac/Sources/Summit/Lighting/LightPanelView.swift`
- `mac/Sources/Summit/Lighting/LightTimelineLanes.swift`
- `mac/Sources/Summit/Lighting/LightDeckRowView.swift`
- `perform/lighting/src/live.rs`
- `perform/lighting/src/pixels/render.rs`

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
- Lighting separates domain data into three orthogonal layers: color-agnostic rig-independent Track Patterns (`shows/<trackId>.json`), curated Shows (`LightingShowStore`, `show-palettes.json` holding subsets of `LSchemeCatalog` color scheme IDs with an optional Auto-Cycle toggle defaulting to `false`), and multi-Rig venues (`venues/*.json`, switched live with zero DMX frame drop via `venue.use`).
- Live color always flows from the active Show + selected Color Scheme via `OverrideKind::Scheme`. `RenderPx::finish` remaps multi-cell pixel bars per cell when `Scheme` is the active color override so distinct multi-hue chases stay multi-hue, while higher-priority overrides (`Color`, `House`, `Flash`, colored `Strobe`) still override every cell.
- `LightScreenView` and `LightScreen` split into `LightingMode.perform` (full-width stage with pop-out Metal visualizer, live Show/Scheme/Rig strip, mini-decks, zero authoring sidebar) and `LightingMode.edit` (`Track Patterns | Shows | Rigs | Videos`).
- `LightModel.generate` forces fast beat-grid/energy generation (`bulk: true` / `Stems::Cached`) whenever `todoCount > sectionsSeparateMax || LiveActivityGate.shared.isActive`, and `listenPass` defers heavy stem/ML refinement until `!LiveActivityGate.shared.isActive`.
- SoundSwitch script imports (`.ssproj` / `LightSoundSwitch.swift`) are removed; legacy `generator: "soundswitch*"` files on disk are ignored in memory by `LightModel.readState` without deleting user files. SoundSwitch Control One USB DMX hardware output remains intact.
- `LightShowsTableView` accepts first mouse (`acceptsFirstMouse(for:) == true`), focuses on `mouseDown`, supports multi-selection (`allowsMultipleSelection == true`, `Cmd+A` / `Shift+click` / `Cmd+click` / `Esc` synced through `LightModel.setSelection` with `selectedIDs` as the single source of truth; external writes to `LightModel.selectedID` reset `selectedIDs`), and selects plain unmodified clicks on unselected rows immediately via `onSelectRow` (`selectClickedRow`) so slight pointer movement during a click cannot be swallowed by drag initiation. There is no trailing single-click `action` (so `Shift`/`Cmd` multi-selection is never collapsed on `mouseUp`), `didSelectOnMouseDown` suppresses the redundant `tableViewSelectionDidChange` callback on plain clicks, and right-clicking inside a multi-selection preserves it so `menuItems()` passes all selected track IDs to `trackMenu`.
- `ControlOne::send` and `ControlOne::blackout` use `try_lock()` so the `44 Hz` Mach RT lighting thread never blocks on USB mutex contention. `LightModel.firstLitCache` clears whenever `showsRevision` increments. `SVPQueue` observes `LiveActivityGate` directly instead of polling on a `1 s` timer. `LightTimelineLanes` and `VizStageView` guard `viewDidChangeBackingProperties()` on unchanged `(backingScaleFactor, colorSpace)` (`ADR-0014`).
- `summit-dmx-reaper` handles DMX output blackout/drop and retired `PreparedShow` drops off RT; `ControlOne` and `Enttec` use wait-free `blackout_pending`; `Enttec` enforces `O_NONBLOCK` + `poll(POLLOUT, 50 ms)`; `LightingShowStore.save()` and `LightModel.applyOutput()` run off `@MainActor` (`ADR-0015`).
- Small static-drawn Lighting AppKit controls (`LSegmented`, `LFlatButton`, `LPadButton`, `LMenuLabel`, `LSwatchStrip`, `LPaletteBarButton`, `LNewPairBarButton`, `LMoreButton`, `LHazeMenuButton`, `LSchemeChipButton`, `LightStripButton`, `LightRoleTagView`) set `keepsContents = true` (`PKKeptDraw`) so veiled or backgrounded screens keep durable layer pixels instead of relying on purgeable `NSViewBackingLayer` backing stores.

## Fitness Test
- `mac/Tests/PerformTests/LightingFixTests.swift`
- `mac/Tests/PerformTests/LightBatchMenuTests.swift`
- `mac/Tests/PerformTests/LightingShowStoreTests.swift`
- `scripts/contract-check.sh`
