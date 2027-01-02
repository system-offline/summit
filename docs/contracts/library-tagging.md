# Library & Tagging

## Scope
- `mac/Sources/Summit/Library/`
- `mac/Sources/Summit/Tags/`
- `mac/Sources/Summit/Tagging/`
- `mac/Sources/SummitKit/PlayerStore.swift`
- `mac/Sources/SummitKit/TagStore.swift`
- `mac/Sources/SummitUI/RowStage.swift`

## Inputs
- Search text (`filter`, `likedFilter`), `SongSort` picks, `TrackFilter` changes (persisted under `library.trackFilter`), `groupCategory` selections, and `TagStore` mutations (`revision`).
- Track playback commands in Library (`LibraryActions.play`) and tag-panel bulk edits across 1 to 500+ selected tracks.
- Library snapshots from `LibraryStore` and tag catalogue / assignment state from `TagStore`.

## Outputs
- Sorted and filtered `Songs`, `Liked`, `Artists`, `Pairs`, and `Loudness` tables plus `LibGroupStripView`, `TrackFilterChips`, `TagPanel`, and `LibSelectionBar`.
- Shared `TrackFilter` and `TagStore.filter(_:_:)` filtering semantics reused across all Summit song lists.
- Non-Perform listening audio via `PlayerStore` matched to Perform's loudness target.

## Threading
- Main thread owns `BrowseModel`, `LibSongsPane`, `TagStore`, `TagPanelModel`, `TaggingModel`, `PlayerStore`, and `RowStage` (`@MainActor`).
- `BrowseModel.ListJob` runs over immutable value snapshots (`LibraryStore.Snapshot`, `TagSnapshot`) on `DispatchQueue.global(qos: .userInitiated)` once libraries reach `backgroundRows` / `listBackgroundRows`, returning to `RunLoop.main` in `.common` mode.
- `BrowseModel.prewarm(_:)` and `prepare(_:_:then:)` warm Songs / Liked lists off the main thread before first visit.

## Latency Class
- `ui (<100 ms)` end-to-end click-to-paint for tabs, sorts, tag edits, and filter updates.
- Approved pacing timers are documented in `ADR-0011` and popover behavior in `ADR-0005`.

## Invariants
- `RowStage.Turn.next` paces page-changing control actions by `9` ms (`0.009` s) on `RunLoop.main` `.common` mode when `RowStage.live` is true, coalescing rapid picks so only the latest executes (`ADR-0011`).
- `BrowseModel.startJob` enforces a `9` ms floor (`0.009 - elapsed`) via `ShellRunLoop.after` when `RowStage.live` is true so fast results (Liked) do not land in the same frame that echoes a typed keystroke (`ADR-0011`).
- `LibSongsPane.swapRows` stages veiled spare-table row draws via `RowStage.drawVeiled` (`count = 8` rows per step) at `0.009` s intervals before swapping tables so Added-column transitions never stall one frame (`ADR-0011`).
- `RowStage` holds at most `perFrame = 8` row redraws per display-link tick when `>= minRows` (`16`) visible rows change at once, skips veiled tables via `SummitVeilIsVeiled(table)`, flushes immediately on scroll or `IceTableView` `mouseDown` / incremental row reloads, and exposes `onLinkState` / `onLinkTick` hooks wired to `RuntimeWatchdog` by `AppModel` (`ADR-0013`).
- `LibArtistsPane` passes `s.selection = selection` explicitly in `table.update`, and `TrackTableController.update(_ change:)` seeds `selection` and `sort` from live `box` state so partial updates never clear selection or sort.
- `RowTips` defers tracking-area updates until `0.3` s of quiet in `.default` run-loop mode.
- `TagStore.filter(_:_:)` memoizes `TagGroup` evaluation per distinct tag `Set<Int>` when `group` is active and short-circuits immediately when `!f.isActive` (`ADR-0011`).
- `PlayerStore.headroomDb` defaults to `-6.0` dB with `-11 LUFS` auto-gain, matching Perform output loudness (`ADR-0001`), and `heldBack` keeps Library silent whenever Perform decks own the speakers.
- `BrowseModel.trimMemory()` releases derived browse caches under memory pressure (`ADR-0015`).
- `LKView` and `TagsSettingsSection`'s custom-drawn `.onSetNeedsDisplay` view invalidate display automatically on size change, unhide, window attach, and backing-property change so zero-initialized or hidden controls never remain blank.

## Fitness Test
- `mac/scripts/uiqa.sh --optimized --filter ResponsivenessTests`
- `scripts/contract-check.sh`
