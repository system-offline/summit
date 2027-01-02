# Compositor & Live Stability

## Scope
- `mac/Sources/Summit/App/AppDelegate.swift`
- `mac/Sources/Summit/App/AppModel.swift`
- `mac/Sources/Summit/App/MainMenu.swift`
- `mac/Sources/Summit/App/MetalDrawableBudget.swift`
- `mac/Sources/Summit/App/RuntimeWatchdog.swift`
- `mac/Sources/Summit/Controllers/AppKit/CKViewController.swift`
- `mac/Sources/Summit/Lighting/LightDeckStrip.swift`
- `mac/Sources/Summit/Lighting/Video/SVPQueue.swift`
- `mac/Sources/Summit/Lighting/Visualizer/VizRenderer.swift`
- `mac/Sources/Summit/Lighting/Visualizer/VizStageScreen.swift`
- `mac/Sources/Summit/Lighting/Visualizer/VizStageView.swift`
- `mac/Sources/Summit/Perform/PerformBackgroundHold.swift`
- `mac/Sources/Summit/Perform/PerformModel.swift`
- `mac/Sources/Summit/Perform/AppKit/PKScreenView.swift`
- `mac/Sources/Summit/Perform/WaveClock.swift`
- `mac/Sources/Summit/Perform/WaveLanes.swift`
- `mac/Sources/Summit/Recording/LiveMode.swift`
- `mac/Sources/Summit/Shell/Prewarm.swift`
- `mac/Sources/Summit/Shell/ShellDetached.swift`
- `mac/Sources/Summit/Shell/ShellWindows.swift`
- `mac/Sources/Summit/Shell/VeiledDrops.swift`
- `mac/Sources/SummitCoreKit/CoreModel.swift`
- `mac/Sources/SummitCoreKit/LiveActivityGate.swift`
- `mac/Sources/SummitObjC/SummitObjC.m`
- `mac/Sources/SummitUI/FlatSearchBox.swift`
- `mac/Sources/SummitUI/RowStage.swift`
- `mac/Sources/PerformEngine/FrameDriver.swift`
- `perform/core/src/api.rs`
- `perform/core/src/db.rs`

## Inputs
- `PerformModel.renderAll()` frame-loop ticks calling `PerformFrameSink`s and `FrameDriver` interval/rate transitions.
- Live Metal drawable bounds and backing scale factors across `VizStageView`, `MapCanvasView`, and `PerformWaveLanesView`.
- `VizRenderer` CPU encode and GPU `addCompletedHandler` durations; `PerformWaveLanesView` drawable pending/wait/nil/inflight-skip events.
- Window launch, detached `.visualizer` restore, `Esc` / `⌃⌘F` / `View › Enter Full Screen`, and `NSApplication.didChangeScreenParametersNotification`.
- `LiveActivityGate` transitions from `LiveMode` and `PerformBackgroundHold` gating `CoreModel.backupIfDue(force:)`, `SVPQueue`, and `Prewarm`.

## Outputs
- One coalesced CoreAnimation commit per `PerformModel.renderAll()` frame tick and zero production `CATransaction.flush()` calls.
- Per-cell diffed `LightRigStripView` layer updates with `layerMutations` counter.
- Aspect-preserving capped live Metal drawable size (`<= 2,073,600` px) via `MetalDrawableBudget.cappedSize` across `VizStageView`, `MapCanvasView`, and `PerformWaveLanesView`.
- Normal-Space maximized launch window, borderless normal-Space detached `.visualizer` full screen (with no `.fullScreenPrimary` and no dual native Full Screen Spaces), and unplug reconciliation.
- Deferred and interruptible automatic SQLite backups (macOS APFS `clonefile(2)` fast path with incremental `rusqlite::backup::Backup` fallback, `InterruptHandle`, and `"db.backup.cancel"`) while `LiveActivityGate.shared.isActive`.
- Accurate `PerformModel.recordFrameTiming(...)` FPS and dropped-frame counters unaffected by occlusion pauses, sleep discontinuities, or `FrameDriver.Rate` transitions.
- Dedicated rotating `diag: watchdog ...` lines in `~/Library/Logs/Summit-watchdog.log` (4 MiB cap).

## Threading
- AppKit window, `CALayer`, `LiveActivityGate`, and `CoreModel` orchestration run on `@MainActor`.
- `RuntimeWatchdog` runs its generation-guarded poll loop on a `.utility`-QoS thread (`summit.watchdog`) using constant-time `NSLock` state updates, queries CoreGraphics display topology off-main, and dispatches all file I/O and 4 MiB rotation asynchronously onto a serial `.utility`-QoS queue (`summit.watchdog.io`).
- Automatic backups run on `Task.detached(priority: .background)` when `LiveActivityGate` is idle; `"db.backup.cancel"` interrupts an active reader handle lock-safely via `rusqlite::InterruptHandle`.

## Latency Class
- `ui (<100 ms)` for window sizing, borderless full-screen toggles, monitor-unplug reconciliation, and `LightRigStripView` updates.
- `background` for `RuntimeWatchdog` polling, `Prewarm`, `SVPQueue`, and deferred/interruptible database backups.

## Invariants
- `PerformModel.renderAll()` wraps all sink renders in a single outer `CATransaction.begin()` / `CATransaction.commit()` with `CATransaction.setDisableActions(true)` (ADR-0013).
- Production UI files never call `CATransaction.flush()` (ADR-0013).
- Every live Metal view assigning `.drawableSize` routes through `MetalDrawableBudget.cappedSize` / `cappedDrawableSize` (`<= 2,073,600` px, aspect-preserving); offscreen snapshots remain uncapped (ADR-0013).
- `ShellVisualizer` omits `.id(m.isOn)` so Lighting toggles update `VizStageView.source` in place without destroying GPU targets (ADR-0013).
- Detached `.visualizer` windows omit `.fullScreenPrimary` and restore full screen via `enterBorderlessFullScreen` on the normal Space. `SummitWindow.toggleFullScreen(_:)` and `ShellWindows.toggleFullScreen(_:)` preserve exiting native `.fullScreen` if entered externally and block entering a second native Full Screen Space. `ShellWindows.reconcileScreens(_:)` exits and clamps borderless full-screen windows safely when their display vanishes (ADR-0013).
- `LiveActivityGate` is the single source of truth for live-set background gating across `CoreModel` (deferral + `db.backup.cancel` interruption + `.part` cleanup), `SVPQueue` (inheriting the 20 s hold cooldown), `Prewarm` (`isLiveHeld`), and `LightModel.generate` / `listenPass` (fast-only `bulk: true` pattern generation mid-set, deferred stem/ML refinement) (ADR-0013).
- `AppModel.init(snapshot: false)` attaches `LightModel.shared` and refreshes the pattern index on library load so right-click lighting actions work before visiting Lighting. `LightDeckStrip` drops SoundSwitch script-import states alongside the rest of the Lighting UI (Control One USB DMX hardware output remains intact).
- `perform/core/src/db.rs` runs an APFS `clonefile(2)` fast path after `PRAGMA wal_checkpoint(TRUNCATE)` on macOS when no reader blocks truncation (`0.39 ms`, `0 B` written on `258 MB` WAL DB), falling back to incremental `rusqlite::backup::Backup::step(256)` with `InterruptHandle` and deleting partial destination files on error (ADR-0013, ADR-0014).
- `SummitObjC.m` guards `drawingVeiled` with `@try/@finally` in `drain()` and `SummitVeilDraw()` (ADR-0013). `SummitVeilWalkSet(view, NO)` flushes skipped `_recursiveTickleNeedsDisplay` walks before `drawShown()`. `drawShown()` keeps hidden descendants dirty via `nv.needsDisplay = YES` and marks visible layers plus views dirty immediately. `veilVisibleRect` never suppresses `NS_viewVisibleRectDidChange` on active/unveiled screens or on layers that are pending in `later` or missing from `drawnClean`; `shownLast` is removed. `SummitVeilIsVeiled(_:)` exposes veil membership to `RowStage`.
- `KeptScreensHost.swift::NSView.veiled(_:false)` unhides `v.layer?.isHidden = false` (or `alphaValue = 1`) before calling `SummitVeilWalkSet(v, false)` and calls `PKView.flushDirtyKept(in: v)` so deferred/dirty controls render on reveal even while `SummitVeilDrainPaused == YES`.
- `PKView` and `LKView` (plus `TagsSettingsSection`'s custom-drawn view) automatically invalidate display on resize, unhide, window attach, and backing-property change for custom-drawn `.onSetNeedsDisplay` views; `PKView` tracks `backingScaleFactor` in `keptKey` and never bumps `keptVersion` during unhide/window-attach checks when `!keptDirty`. Small static-drawn Perform/Lighting/Controller controls (`PKKey`, `PKIconButton`, `PKRangeButton`, `PKSymbolView`, `PKPadModeKey`, `PKModePad`, `PKArtView`, `PKFidelityDot`, `PKPairBadge`, `PKSamplerPad`, `PKRangePicker.Opts`, `LSegmented`, `LFlatButton`, `LPadButton`, `LMenuLabel`, `LSwatchStrip`, `LPaletteBarButton`, `LNewPairBarButton`, `LMoreButton`, `LHazeMenuButton`, `LSchemeChipButton`, `LightStripButton`, `LightRoleTagView`, `CKBeatDots`) set `keepsContents = true` (`PKKeptDraw`). `PKScreenView.UnseenDrawing` renders dirty `keepsContents` views via `updateLayer()` directly and restores `needsDisplay = true` on hidden non-kept views after `cacheDisplay`. `PKArtView.set(id:)` retries when `cache` attaches after an earlier call with `id == self.id`.
- `PerformModel.recordFrameTiming(...)` resets its interval window across occlusion hide/show, gaps `> 5.0 s`, and `FrameDriver.Rate` transitions (ADR-0013).
- Every production file creating `CAMetalDisplayLink` or `CADisplayLink` reports lifecycle/frame probes to `RuntimeWatchdog` (directly or via `onLinkState` / `onHidden`). `RuntimeWatchdog` writes to its dedicated `~/Library/Logs/Summit-watchdog.log`, uses injectable `logURL` in tests, keeps `noteVizActive` / `noteDisplayLinkActive` idempotent, guards thread lifecycle by generation, polls memory immediately at startup with `internal_mb` / `compressed_mb`, and reports main-thread, display-link, GPU, wave drawable, and topology events (ADR-0013).
- Headless single-display QA is never proof of multi-display compositor stability; use the opt-in `SUMMIT_COMPOSITOR_SOAK=1` harness (`CompositorSoakTests`) or live multi-window measurements.
- `VizRenderer` uses non-blocking `inflight.wait(timeout: .now())` and bounded `releaseTargets()` permit tracking; `RuntimeWatchdog` isolates `cgQueue` from `ioQueue` and suppresses default log writes under Swift Testing; `SummitObjC` skips `drainAfter` while `SummitVeilDrainPaused == YES` and validates `_NSTrackingAreaAKViewHelper._view` access; `SVPQueue` honors pending crash-recovery Live Mode restores; `AppModel` caps undo stacks and wires `MemoryPressureController` trim handlers (`ADR-0015`).
- `PKScreenView` calls `PerformWaveClock.shared.release()` in `setActive(false)`, `suspendLanes()`, and Browse Expand layout branches, and `FrameDriver.onHidden` calls `PerformWaveClock.shared.release()`, so hidden or occluded display links pause immediately.
- `perform/core/src/compat.rs::perform_track_db_only` and `api.rs` drop the SQLite reader connection before calling `std::fs::metadata`, preventing filesystem stalls from blocking database readers.

## Fitness Test
- `swift test --package-path mac --filter CompositorStabilityTests`
- `SUMMIT_COMPOSITOR_SOAK=1 swift test --package-path mac --filter CompositorSoakTests` (opt-in visible-window soak)
- `cargo test --manifest-path perform/Cargo.toml -p summit_core`
- `scripts/contract-check.sh`
- `scripts/contract-check-test.sh`
