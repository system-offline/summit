# Explore Views

## Scope
- `mac/Sources/Summit/Search/`
- `mac/Sources/Summit/Map/`
- `mac/Sources/Summit/Discover/`
- `mac/Sources/Summit/Tree/`

## Inputs
- Text and vibe-search queries (`similar:<i>` and free-form text), map pan/zoom/selection/2D-vs-3D morph gestures, discovery category selections, and tree node navigation.
- Shared `TrackFilter` edits via `TrackFilterButton`, `TrackFilterPopover`, and `TrackFilterChips`.
- `LibraryStore`, `TagStore`, `BrowseModel.regions(_:space:)`, and core embedding similarity / vector results.

## Outputs
- `SearchViewController` (AppKit default; `SearchScreen` legacy fallback via `AKSEARCH_LEGACY=1`), `MapCanvasView` / `MapEngine` Metal scene, `MapPanel`, `DiscoverScreen`, and `TreeStage` / `TreeScreen`.
- Filtered track result lists and region-colored similarity previews.

## Threading
- Main thread owns `SearchViewController`, `MapModel`, `MapCanvasView`, `MapPanel`, `DiscoverScreen`, `TreeModel`, and `TreeStage` (`@MainActor`).
- `MapEngine` renders on a dedicated `CAMetalDisplayLink` render thread (up to 120 Hz on ProMotion) sharing Metal buffers and morph state behind `NSLock`.
- Initial GPU pipeline compilation in `MapEngine` warms into an offscreen 64×64 texture with `wait: true` off the main thread so cold shader compile never blocks UI interaction.
- Search name matching runs off the main thread and drops stale replies before painting.

## Latency Class
- `ui (<100 ms)` end-to-end click-to-paint for filter changes, navigation, and result updates.
- Approved debounces and shared filtering rules are recorded in `ADR-0011`.

## Invariants
- All four surfaces filter track lists through the shared `TrackFilter` + `TagStore.filter(_:_:)` contract (`SearchViewController`, `MapPanel`, `DiscoverScreen`, `TreeScreen`), and `MapPanel` disables playlist `onReorder` whenever `tagFilter.isActive` is true (`ADR-0011`).
- `SearchViewController` sets `field.debounce = 0.15` s for name search, waits `350` ms before firing vibe search (immediate on Return), and polls embedding status every `5` s.
- `ResponsivenessTests.known` tracks the `"search query"` `106` ms `CGRegion`-union drawing stall as a known baseline offender until removed by an AppKit drawing fix; no new `> 50` ms stall may be added to `known`.
- `MapEngine` never performs synchronous `waitUntilCompleted` on the main thread during interactive panning or zooming.
- `MapCanvasView` uses `0.25` s snapshot refresh and `0.35` s hold timers; `MapModel` uses a `0.5` s perf timer, `200`/`300` ms debounces, and an `8` ms yield step.
- `TreeScreen` debounces search at `220` ms; `TreeModel` debounces at `400` ms; `TreeStage` uses `180`/`200`/`260` ms animation/settle delays.
- `SearchViewController` skips region-name resolution for empty result lists to avoid cold `4` ms stalls.
- `MapCanvasView.updateSize()` caps live Metal backing pixels via `MetalDrawableBudget.cappedSize` (updating `drawableSize` only when changed), and `MapEngine` reports display-link lifecycle and frame probes to `RuntimeWatchdog` (`ADR-0013`).
- `MapCanvasView` guards `viewDidChangeBackingProperties()` on unchanged `(backingScaleFactor, colorSpace)` (`ADR-0014`).
- `MapEngine` bounds GPU work via non-blocking `inflight` semaphore, invalidates `link` in `deinit`, pauses on window occlusion, and trims cached GPU buffers via `MemoryPressureController` (`ADR-0015`).

## Fitness Test
- `mac/scripts/uiqa.sh --optimized --filter ResponsivenessTests`
- `scripts/contract-check.sh`
