# Perform Browser

## Scope
- `mac/Sources/Summit/Perform/PerformBrowserPaneView.swift`
- `mac/Sources/Summit/Perform/PerformBrowser.swift`
- `mac/Sources/Summit/Perform/BrowserTable.swift`
- `mac/Sources/Summit/Perform/DecksFollow.swift`
- `mac/Sources/Summit/Perform/PerformShiftMatch.swift`

## Inputs
- Search query keystrokes, source picks (`PerformBrowserSource`), sort changes, and `Matches` / `Shift match` / `Next` / `Pairs` toggles.
- Shared `TrackFilter` edits from `TrackFilterPopover` and `TrackFilterChips` (persisted under `perform.tagFilter`).
- `LibraryStore`, `PlaylistStore`, `TagStore`, `PairsUI`, and deck reference state (`model.matchReference`, `model.deckCount`).
- Shift-match recompute requests triggered when the reference deck, options, or `library.revision` change.

## Outputs
- Filtered, sorted track rows rendered in `PerformBrowserTable` / `FastRowView` with legibility tuning via `BrowserRowLegibilityDelegate.enhanceVisibleRows(in:)`.
- Drag-to-deck loads, double-click / Return loads (`model.loadToFreeDeck`), playlist reorder / drop / delete mutations via `PlaylistStore`.
- Anchored `FramedPopover` instances for tag/BPM filtering and row actions.
- XDJ-AZ 10.1" Software Control browser updates (`PerformBrowserPaneView.pushXdjAzBrowser`), sending a centered 11-row window, selected-track metadata (`0x3a`), and asynchronously fetched 160 px thumbnail JPEG (`0x2b`) whenever `model.az?.live == true`.

## Threading
- Main thread owns `PerformBrowserState`, `PerformBrowserPaneView`, `DecksFollow`, and AppKit table updates (`@MainActor`).
- For libraries with at least `PerformBrowserState.backgroundRows` (`8_000`) tracks, `PerformBrowserJob` computes rows off the main thread over value snapshots (`LibraryStore.Snapshot`, `TagSnapshot`) and drops stale results when inputs change.
- `PerformHay.text(_:_:)` builds folded search haystacks off the main thread (`Task.detached(priority: .userInitiated)`) per `(library, revision, genres.count)` and defers dropping the prior array off the main thread (`1` s utility task) so freeing 100k strings never stalls typing.

## Latency Class
- `ui (<100 ms)` end-to-end click-to-paint and typing-to-rows responsiveness.
- Approved staging timers and debounces are recorded in `ADR-0011` and `ADR-0005`.

## Invariants
- Search typing debounces for `120` ms (`0.12` s) on `RunLoop.main` in `.common` mode, capped so `appliedQuery` never lags more than `0.25` s behind continuous typing (`ADR-0011`).
- Shift-match recomputation debounces for `60` ms (`Task.sleep(for: .milliseconds(60))`) in both `PerformBrowser.swift` and `PerformBrowserPaneView.swift` (`ADR-0011`).
- `DecksFollow` lets the decks switch count immediately while deferring browser `LOAD` column updates by `0.05` s (`0.075` s for `>= 6` decks) so a 2 ⇄ 4 / 6 deck flip does not spike one frame (`ADR-0011`).
- `searchToList(_:)` polls at `25` ms intervals (up to `40` tries) via `DispatchQueue.main.asyncAfter` while waiting for `appliedQuery == query` and `!state.isComputing` before focusing row 0.
- `BrowserRowLegibilityDelegate.enhanceVisibleRows(in:)` runs only when `sameRows(rows, rowsShown)` is false, plus per-row inside `rowViewForRow`, avoiding full-table rescans on unrelated deck refreshes. `BrowserTable` checks buffer pointer equality (`samePtr`) in O(1) before comparing `np.rows != rows`.
- `PerformBrowserPaneView` uses cached-only `cueNoteSummaryCached` on `@MainActor` and fetches cue notes and `Engine.jogArtwork` off the main thread inside the debounced `60` ms `Task.detached(priority: .userInitiated)` task (`ADR-0011`).
- `canReorder` is disabled while computing, sorted, filtered by query, or narrowed by `onlyMatches`, `onlyShift`, or `onlyNext`.
- Filtering uses the shared `TrackFilter` + `TagStore.filter` contract (`ADR-0011`), and popovers obey `FramedPopover` latency rules (`ADR-0005`).
- `BrowserTable` auto-scroll runs at `1/120` s only during active drag operations.
- `pushXdjAzBrowser` deduplicates by window/selection key (`azBrowserKey`), cancels in-flight artwork fetches when selection changes, and pushes only from the active controller browser (`model.isControllerBrowser(ObjectIdentifier(self))`). Each `PerformBrowserHook` carries its own `onAzLive` callback so secondary panes registering with `claim: false` never clobber the active pane's reconnect push.
- `PerformModel` keeps registered `PerformBrowserHook` entries in MRU order (`browserHooks`) with visibility checks (`isVisible`). Controller `LOAD` prefers the most recently active visible browser whose selection appears in its visible `rows()` (so an empty or filtered-out pane never blocks a valid selection elsewhere). `BROWSE` operates strictly on the active hook's own rows/selection, `hook.row`/`selectRow` index their own pane's rows, `LightShowsTableController` guards `scroll.window != nil && !scroll.isHiddenOrVeiled`, and `PerformBrowserPaneView` only writes `PerformBrowserState.current` when `recordsLaunch || current == nil` so `registerAsCurrent: false` preserves Perform's state for `mixInPerform`.
- `PerformBrowserNSTable` and `SidebarTable` accept first mouse (`acceptsFirstMouse(for:) == true`). Plain unmodified `mouseDown` on an unselected row selects immediately (before `super.mouseDown` drag tracking can swallow the click), while `isTrackingMouse` and ID-set equality guard `Coordinator.update` against snapping selection back to the prior song mid-click or jumping across duplicate playlist rows. Plain unmodified double-click (`clickCount == 2`) selects the clicked row and invokes `activateRow(_:)` directly without drag-source `super.mouseDown` swallowing Click 2. Mouse selection in `PerformBrowserPaneView` clears stale `controllerRow`.
- `PerformBrowserNSTable.menu(for:)` and `SidebarTable.menu(for:)` gate `ContextRing.show` behind `canShowMenu(forRow:)`, return `nil` and clear `menuRow = -1` / `ContextRing.hide()` when no items can be shown, and reset `menuRow = -1` via `ContextRing.show`'s `ended` callback when tracking finishes.

## Fitness Test
- `mac/scripts/uiqa.sh --optimized --filter ResponsivenessTests`
- `scripts/contract-check.sh`
