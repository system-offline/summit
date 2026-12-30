# ADR-0011: UI list staging, debounces, and shared TrackFilter contract

## Status
Accepted (2026-12-29, Phase 2 contract audit)

## Context
Summit's `ui (<100 ms)` song-list surfaces (`PerformBrowser`, `Library`, `Playlists`, `Search`, `Map`, `Discover`, `Tree`) operate over libraries ranging from 4k to 100k tracks. Recomputing filters, redrawing 40 table rows, or rebuilding deck columns inside one frame exceeded the 8.3 ms (120 Hz) budget and caused visible typing or mode-switch hitches. Each list also risked diverging on tag/BPM filter behavior if filtering lived separately inside each view.

## Decision
1. **PerformBrowser search and Shift-Match debounces.** `PerformBrowserState.setQuery` debounces search by `120` ms on `RunLoop.main` in `.common` mode with a `250` ms maximum lag cap during continuous typing. Shift-match recomputation debounces by `60` ms (`Task.sleep`). Libraries at or above `backgroundRows` (`8_000`) run `PerformBrowserJob` off the main thread over value snapshots; `PerformHay` builds folded search text off the main thread and frees old haystacks after a `1` s utility delay. `searchToList` polls at `25` ms intervals (max `40` tries) until rows settle before selecting row 0.
2. **DecksFollow column staging.** `DecksFollow` updates the deck views immediately on deck-count switches and defers surrounding chrome: `0.05` s (`0.075` s for `>= 6` decks) in `PerformBrowserPaneView` and `0.03` s (`0.06` s for `>= 6` decks) in `PerformFXStripView`.
3. **RowStage.Turn and BrowseModel 9 ms pacing.** When `RowStage.live` is true, `RowStage.Turn.next` fires page-changing control work after `9` ms (`0.009` s) on `RunLoop.main` `.common` mode so the clicked control paints first and rapid picks coalesce. `BrowseModel.startJob` applies a `9` ms completion floor (`ShellRunLoop.after`) so fast lists (Liked) do not redraw during the keystroke echo frame. `LibSongsPane.swapRows` stages veiled spare-table row draws (`RowStage.drawVeiled`, `8` rows/step) every `9` ms before swapping.
4. **Playlists debounces.** `SmartEditor` debounces live smart-playlist counts by `140` ms. `PLBuildDrawerView` and `PlaylistDetail` debounce `/api/suggest` refreshes by `250` ms. `PlaylistsController` debounces tag-burst updates by `300` ms (`PlaylistsUI` waits `300` ms plus a `150` ms follow-up). `PlaylistDetail` and `PlaylistsController` debounce inline rename/save writes by `400` ms.
5. **Shared `TrackFilter` + `TagStore.filter` contract.** Every song list (`PerformBrowser`, `Library`, `Playlists`, `Search`, `MapPanel`, `DiscoverScreen`, `TreeScreen`, plus `LoudnessView` and `LightShowsPanel`) filters through `TrackFilter` and `TagStore.filter(_:_:)` (with per-distinct-tag-set memoization for `group` filters). Editable playlists (`PlaylistsController`, `MapPanel`) lock manual drag-reorder and drops while `tagFilter.isActive` is true so hidden tracks are never silently repositioned.

## Rejected Alternatives
- **Zero debounces (recompute synchronously on every keystroke or edit).** Rejected because at 50k to 100k tracks each keystroke triggers redundant scans, `/api/suggest` RPCs, and smart-rule evaluations that exceed 100 ms.
- **Keep deck, FX strip, and browser table layout in one synchronous frame.** Rejected because switching 2 ⇄ 4 / 6 decks simultaneously rebuilt decks, FX strip, and browser `LOAD` columns in one frame.
- **Per-screen ad-hoc tag filter implementations.** Rejected because diverging semantics across Library, Perform, Playlists, and Explore break DJ expectations and complicate `100k` performance optimizations.
- **Allow playlist drag-reorder while tag-filtered.** Rejected because reordering a subset creates ambiguous insertion positions for filtered-out tracks.

## Consequences
- **Pros.** Interactive typing, sort switches, and deck-count changes stay under the 100 ms `ui` budget and avoid multi-frame spikes on 120 Hz displays. Filtering behaves identically across every song list, and filtered playlists never corrupt track order.
- **Cons.** Search results trail keystrokes by `120` ms (up to `250` ms while typing continuously), Shift-Match trails by `60` ms, `DecksFollow` leaves browser/FX columns momentarily behind for `30` to `75` ms, and Playlists smart counts / suggestions / saves lag by `140` to `400` ms.
