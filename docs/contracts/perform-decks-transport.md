# Perform Decks & Transport

## Scope
- `mac/Sources/Summit/Perform/AppKit/PKControls.swift`
- `mac/Sources/Summit/Perform/AppKit/PKDeckView.swift`
- `mac/Sources/Summit/Perform/AppKit/PKDeckParts.swift`
- `mac/Sources/Summit/Perform/PerformModel.swift`

## Inputs
- Mouse/keyboard `NSEvent`s on deck transport keys (`CUE`, `PLAY`, `SYNC`, `SLIP`, `Q`, `MASTER`, `PFL`, `KEY LOCK`, loops, beat jumps, memory cues, hot cue pads, stem pads).
- Lock-free `EngineFrame` snapshots from `FrameDriver` (8 Hz idle, 60 to 120 Hz while moving).
- Discrete deck metadata (`Track`, `TagStore`, `LightModel`).

## Outputs
- `EngineCommand` messages pushed via `Engine.trySend` into `rtrb`.
- AppKit / `CALayer` deck visuals (`PKDeckView`, `PKDeckStatusTag`, `onAirBar`, `PKKey`, `PKPad`).

## Threading
- Main thread only (`@MainActor`).
- No blocking FFI calls, no synchronous GPU waits, no `UserDefaults.standard` writes on the frame path.

## Latency Class
- `musical (<10 ms)` for all transport, cue, loop, beat-jump, hot-cue, and stem-pad interactions.

## Invariants
- `PKKey.onPress` defaults to `true` (`mouseDown` firing, ADR-0002). Any `mouseUp` opt-out requires an explicit reason.
- Unmodified `PKPad` presses trigger existing Hot Cues and create empty Hot Cues on `mouseDown` (undoable via `⌘Z`, ADR-0006); modifier-clear (`⇧`/`⌥`) stays on `mouseUp`.
- Stale queued `mouseDown` events older than `0.15` s are dropped at `PKKey` and `PKPad` so clicks never accumulate and replay; `mouseUp` always releases held controls (ADR-0003).
- `PKDeckStatusTag` width and `onAirBar` height (`3` pt) remain constant across `CUED` / `ON AIR` / `PLAYING` transitions.
- `PKDeckView.refresh()` gates `needsLayout = true` behind `LayoutKey` so visual-only state flips (`playing`, `onAir`, `atCue`, `pfl`, `synced`, `slip`, `quantize`, `keylock`) trigger `0` whole-deck relayouts.
- Deck lighting badge tooltips (`PKDeckParts.swift`) use `LightNames.state(_:)` without SoundSwitch script-import states (see `lighting-dmx.md`).
- `PerformModel.load` passes `ready.loadGen` to `sendTrackInfo` so track metadata and incremental artwork updates match the newly loaded deck generation (see `hardware-controllers.md`), and `PerformModel.isDrivingVisibly` lets detached Lighting share the frame driver when Perform's window is occluded (see `lighting-dmx.md`). `PerformModel.browserHooks` keeps browser panes registered in MRU order for controller `LOAD` (see `perform-browser.md`). `PerformModel.renderAll()` wraps all sink renders in a single outer `CATransaction`, reports frame heartbeats to `RuntimeWatchdog`, and `PerformModel.recordFrameTiming(...)` resets its interval window across occlusion, sleep gaps (`> 5.0 s`), and `FrameDriver.Rate` transitions (see `compositor-and-live-stability.md`, ADR-0013).
- `PKControls` and `PKDeckParts` guard `viewDidChangeBackingProperties()` on unchanged `(backingScaleFactor, colorSpace)` to avoid redundant scale/text redraws (`ADR-0014`).
- `PerformModel.startAudio()` bounds waiting for a background `Engine` init to `500 ms` so a stalled audio driver never wedges `@MainActor` (`ADR-0015`).
- `PerformModel.load` calls `startLoad(..., hasGrid:)` (via `pe_load_levelled_v2`, skipping `estimate_beat_offset_cancel` when a library grid exists), immediately sends `sendGrids` and `sendTrackInfo` before `waitForLoad` (1 ms poll), reads `ready.damagedSeconds` from `PEDeckFrame.damaged_s` (replacing padding with zero ABI size change: 304 B / 2528 B), guards `poorStaticFit`/`gridCheck` behind `loadTokens[d] == token`, and ejects on pre-`startLoad` error when `!decks[d].playing`.
- `PerformModel` passes `includeTelemetry: recent` to `engine.xdjAzState(includeTelemetry:)` (`pe_xdjaz_state_json_v2`) so closed telemetry panels keep `JSONGate` quiet.
- Small static-drawn deck controls (`PKKey`, `PKIconButton`, `PKRangeButton`, `PKSymbolView`, `PKPadModeKey`, `PKModePad`, `PKArtView`, `PKFidelityDot`, `PKPairBadge`, `PKSamplerPad`, `PKRangePicker.Opts`) set `keepsContents = true` (`PKKeptDraw`) so veiled/occluded decks keep durable pixels. `PKArtView.set(id:)` retries when `cache` attaches after an earlier call with `id == self.id`.

## Fitness Test
- `mac/scripts/uiqa.sh --optimized --filter ContractLatencyTests`
- `scripts/contract-check.sh`
