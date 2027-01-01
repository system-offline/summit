# Compositor & Live Stability

## Scope
- `mac/Sources/Summit/App/AppDelegate.swift`
- `mac/Sources/Summit/App/AppModel.swift`
- `mac/Sources/Summit/App/RuntimeWatchdog.swift`
- `mac/Sources/Summit/Lighting/LightDeckStrip.swift`
- `mac/Sources/Summit/Lighting/Visualizer/VizStageView.swift`
- `mac/Sources/Summit/Recording/LiveMode.swift`
- `mac/Sources/Summit/Shell/ShellDetached.swift`
- `mac/Sources/Summit/Shell/ShellWindows.swift`
- `mac/Sources/SummitCoreKit/CoreModel.swift`
- `mac/Sources/PerformEngine/FrameDriver.swift`

## Inputs
- `PerformModel.renderAll()` frame-loop ticks calling `PerformFrameSink`s.
- `VizStageView` bounds, backing scale factor, and `CAMetalDisplayLink` encode durations.
- `PerformWaveLanesView` drawable wait times and nil-drawable outcomes.
- Window launch, detached `.visualizer` restore, `Esc` / `⌃⌘F` shortcuts, and `NSApplication.didChangeScreenParametersNotification`.
- `CoreModel.backupIfDue(force:)` schedule checks gated by `PerformBackgroundHold` and `LiveMode`.

## Outputs
- One coalesced CoreAnimation commit per `PerformModel.renderAll()` frame tick.
- Per-cell diffed `LightRigStripView` layer updates with `layerMutations` counter.
- Aspect-preserving capped `VizStageView` live Metal drawable size (`<= 2,073,600` px).
- Maximized-on-desktop main launch window and borderless normal-Space full screen for detached `.visualizer` windows.
- Deferred automatic SQLite backups while decks play or Live Mode is active.
- Rotating `diag: watchdog ...` lines in `~/Library/Logs/Summit-diag.log` (4 MiB cap).

## Threading
- AppKit window, `CALayer`, and `CoreModel` orchestration run on `@MainActor`.
- `RuntimeWatchdog` runs its poll loop on a dedicated `.utility`-QoS thread (`summit.watchdog`) using constant-time `NSLock` state updates and dispatches all file I/O and 4 MiB rotation asynchronously onto a serial `.utility`-QoS queue (`summit.watchdog.io`) so render and main threads never block on disk.
- Automatic backups run on `Task.detached(priority: .background)` only when not deferred (or when `force == true`).

## Latency Class
- `ui (<100 ms)` for window sizing, borderless full-screen toggles, and `LightRigStripView` updates.
- `background` for `RuntimeWatchdog` polling and deferred database backups.

## Invariants
- `PerformModel.renderAll()` wraps all sink renders in a single outer `CATransaction.begin()` / `CATransaction.commit()` with `CATransaction.setDisableActions(true)` (ADR-0013).
- `LightRigStripView.draw(force:)` on non-forced render ticks (and `layout()`) skips `CGColor` allocation and `backgroundColor` assignment for unchanged cells and skips `frame` / `isHidden` writes when bounds and cell count are unchanged (ADR-0013).
- `VizStageView.updateSize()` routes live drawable and renderer sizing through `VizStageView.cappedDrawableSize`, capping pixels at `2,073,600` (`1920x1080`) while preserving aspect ratio; offscreen snapshots remain uncapped (ADR-0013).
- `AppDelegate.enterFullScreenAtLaunch` maximizes to `screen.visibleFrame` by default and only calls `toggleFullScreen(nil)` when `window.launchNativeFullScreen` is `true` (ADR-0013).
- `ShellWindows.open` restores detached `.visualizer` full screen using `enterBorderlessFullScreen` on the normal desktop Space (never `toggleFullScreen(nil)`), with `Esc`, `⌃⌘F`, and `View › Enter Full Screen` routed through `SummitWindow.toggleFullScreen(_:)` and guarded against native `.fullScreen`. Non-visualizer detached screens restoring `fullScreen: true` maximize to `targetScreen.visibleFrame` on the normal Space (ADR-0013).
- `CoreModel.backupIfDue(force:)` checks `shouldDeferBackup` when `force == false`, marks `backupDeferredPending = true`, and retries after `backupDeferInterval` or immediately via `runDeferredBackupIfNeeded()` once hold/live mode clears (`LiveMode.isOn` flips to `false` before calling `runDeferredBackupIfNeeded()`) (ADR-0013).
- `RuntimeWatchdog` uses injectable `logURL` in tests (never writing to `~/Library/Logs/Summit-diag.log`), clears active display-link state on `detachDisplay()`, `FrameDriver.onHidden`, `VizStageView` pause/teardown/deinit, tracks multiple `VizStageView` instances by view ID, and reports main-thread stalls (`>= 500 ms`), visible+playing Perform and active Viz display-link stalls (`> 2.0 s`), wave drawable waits (`> 50 ms`) and nil streaks (`>= 5`), slow Viz encodes (`> 50 ms`), `phys_footprint` watermarks (`512 MB` buckets above `1536 MB`), and display/window events (ADR-0013).

## Fitness Test
- `swift test --package-path mac --filter CompositorStabilityTests`
- `scripts/contract-check.sh`
- `scripts/contract-check-test.sh`
