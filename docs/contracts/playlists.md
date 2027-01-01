# Playlists & Smart Playlists

## Scope
- `mac/Sources/Summit/Playlists/`

## Inputs
- Playlist tree navigation, inline title edits, drag-reorder and drag-in track drops, deletions, and smart-rule draft edits.
- Shared `TrackFilter` edits via `TrackFilterPopover` and `TrackFilterChips`, plus `TagStore` mutation events.
- `PlaylistStore`, `LibraryStore`, `SmartRules` evaluations, and `/api/suggest` responses from core.

## Outputs
- `PlaylistsController` / `PlaylistDetail` track tables, `PLSmartEditorView` rule editor with live track count, `PLBuildDrawerView` suggestions drawer, `PLSetCheckView`, and `PlaylistTreeList`.
- Undoable `PlaylistStore.setTracks` / add / remove / rename operations via `SummitUndoManager`.
- Anchored `FramedPopover` tag filter UI and dynamic chip bar layout above the track table.

## Threading
- Main thread owns `PlaylistsController`, `PlaylistDetail`, `SmartEditor`, and `PLBuildDrawerView` (`@MainActor`).
- Suggestion fetches (`/api/suggest`), smart-rule counts, and persistence writes execute asynchronously outside frame drawing and apply results back on the main actor after checking cancellation.

## Latency Class
- `ui (<100 ms)` end-to-end click-to-paint for selection, filter toggling, reorder gating, and drawer toggles.
- Debounce windows for background counts, suggestions, and saves are recorded in `ADR-0011`.

## Invariants
- `SmartEditor` debounces live smart-playlist rule counts by `140` ms (`Task.sleep(for: .milliseconds(140))`) while editing rules (`ADR-0011`).
- `PLBuildDrawerView` and `PlaylistDetail` debounce `/api/suggest` refreshes by `250` ms (`Task.sleep(for: .milliseconds(250))`) across bursts of adds or drag-reorders (`ADR-0011`).
- `PlaylistsController` debounces tag-burst filter updates by `300` ms; `PlaylistsUI` waits `300` ms (with a `150` ms follow-up step) (`ADR-0011`).
- Inline save/rename debounces in `PlaylistDetail` and `PlaylistsController` wait `400` ms (`Task.sleep(for: .milliseconds(400))`) (`ADR-0011`).
- Manual drag-reordering and drag-in drops are strictly disabled whenever a playlist is smart or `tagFilter.isActive` is true (`let canReorder = editable && !tagFilter.isActive`).
- When `tagFilter.isActive` is true, `PlaylistsController` filters `rawTracks` through the shared `app.tags.filter(rawTracks, tagFilter)` contract, shows `TrackFilterChips`, plays only the filtered slice, and formats the footer count as `filtered / raw` (`ADR-0011`).
- `PlaylistsController` limits its `1/120` s drag-scroll fallback `Timer` to active pointer drags, and `PLGrower` reports display-link lifecycle and frame probes to `RuntimeWatchdog` (`ADR-0013`).
- `IceTableView` (`TrackTable`) and `PLTreeTable` (`PlaylistTreeList`) accept first mouse (`acceptsFirstMouse(for:) == true`). Plain unmodified `mouseDown` on an unselected row in `IceTableView` selects immediately before drag tracking can swallow the click, and `syncSelectionAndReveal` skips programmatic re-selection while `isTrackingMouse` is true or when `!rowsChanged` and the selected row ID set already matches `selection` (preserving clicked duplicate rows until the row array changes). Plain unmodified double-click (`clickCount == 2`) selects the clicked row and invokes `activateRow(_:)` directly without drag-source `super.mouseDown` swallowing Click 2.
- `IceTableView` handles Liked column clicks across the full cell rect (`IceRowView.heartHitRect`) immediately without a blocking modal `nextEvent` loop, flipping `v.heart` optimistically on the same frame when `onToggleLike` is wired, and flushes `RowStage` before incremental row reloads and `mouseDown`.
- `TrackTableController.update(_ change:)` seeds `selection` and `sort` from the live `box` state before applying `change`, and binding setters mirror user changes back into `spec.selection` / `spec.sort`, so partial updates (such as `playingID` or `tracks`) never clear selection or sort.
- `IceTableView` sets `menu.autoenablesItems = false` so disabled single-track actions stay disabled on multi-select. `IceTableView.menu(for:)` and `PLTreeTable.menu(for:)` return `nil`, reset `menuRow = -1`, and call `TableMenuRing.hide()` when no menu items can be shown, and `menuNeedsUpdate` hides the ring if the built menu is empty.
- `PLDetailView` displays `PLSelectionBar` only for multi-selection (`selection.count > 1`), matching `LibSongsPane`, so single-row clicks do not shift the table height between Click 1 and Click 2.
- `SummitVeilWalkSet(view, NO)` flushes skipped `_recursiveTickleNeedsDisplay` walks before `drawShown()`, clears `shownLast` on the next main run-loop turn so `NS_viewVisibleRectDidChange` is never suppressed permanently on the active screen, and `RowStage.begin()` skips veiled tables via `SummitVeilIsVeiled(table)`.
- `PlaylistTreeList` context menus offer one-click `Auto-Generate Lighting` on playlists and recursively aggregated folders (`PLTreeCoordinator.collectTrackIDs`), plus `Open in Lighting Edit` on playlists.

## Fitness Test
- `mac/scripts/uiqa.sh --optimized --filter PlaylistRowsDrawnTests`
- `mac/scripts/uiqa.sh --optimized --filter PlaylistRenameTests`
- `mac/scripts/uiqa.sh --optimized --filter ResponsivenessTests`
- `scripts/contract-check.sh`
