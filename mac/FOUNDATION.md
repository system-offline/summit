# Summit for Mac — Foundation guide

How to build a screen on top of the shared code. Read `ARCHITECTURE.md` (rules) first. Shared code
(`SummitKit`, `SummitUI`, `Sources/Summit/App`, `Sources/Summit/Shell`, `Package.swift`) belongs to the Foundation
agent: add to it only with small additive edits (list them in your report); never rename or restyle what others use.

## Build, run, snapshot

```sh
cd ~/summit/mac
scripts/build-engine.sh && swift build            # debug build (engine lib first; ~no-op when unchanged)
swift test                                         # SummitKit tests (+ PerformEngine tests)
scripts/bundle.sh                                  # release → mac/build/Summit.app (never /Applications)
SUMMIT_SERVER=http://127.0.0.1:88xx/ .build/debug/Summit          # run against your test server
SUMMIT_TIMING=1 …                                                   # prints launch→library-loaded time

# Headless screenshot of one screen (no screen-recording permission; the window is invisible):
SUMMIT_SERVER=http://127.0.0.1:88xx/ scripts/snap.sh <screen> /abs/out.png [--size 1440x900] [--wait 0.8] [--param x] [--scale 2]
#   screens: map tagging tree search discover library playlists liked perform sync settings
#   --param sets Route.param (e.g. a playlist id); --wait = extra seconds after the library loaded (art, your own fetches)
#   SUMMIT_BUILD_DIR=.build-<you> builds in your own scratch dir so agents don't wait on each other's SwiftPM lock
#   SNAP_NOBUILD=1 skips the build
```

Look at the PNG yourself (Read tool). Check 1440×900 and a small window (e.g. 900×600; min window is 760×480).

## Test server recipe (copy of the DB, your own port)

Never use the live service (8766) for writes, never restart it. Per agent: Foundation 8820, Map 8821, Library 8822,
Playlists 8823, Tagging 8824, Sync 8825, Perform 8826, QA 8827.

```sh
D=/private/tmp/claude-501/s/597899920548/scratchpad/<you>; mkdir -p $D
sqlite3 ~/summit/data/summit.db ".backup '$D/summit.db'"          # consistent copy even with WAL
cp /private/tmp/claude-501/s/597899920548/scratchpad/foundation/serve.py $D/serve.py   # uses $D/summit.db (next to it)
cd ~/summit && (nohup uv run python $D/serve.py 88xx > $D/server.log 2>&1 &)
curl -s http://127.0.0.1:88xx/api/version
```

serve.py points `db.DB_PATH` at the copy and disables the LAN listener, transcodes and the CLAP warm-up
(so vibe search may answer name-matches only until CLAP loads). Add `SUMMIT_PERFORM_FAKE=1` for the stand-in engine.

## Adding a screen

Each screen is one folder under `Sources/Summit/<Folder>/`, owned by one agent. The placeholders already exist and the
shell already routes to them — replace the body of your file, add more files in your folder as you like:

| Screen enum | Struct | File |
|---|---|---|
| `.map` | `MapScreen` | `Map/MapScreen.swift` |
| `.tagging` | `TaggingScreen` | `Tagging/TaggingScreen.swift` |
| `.tree` | `TreeScreen` | `Tree/TreeScreen.swift` |
| `.search` | `SearchScreen` | `Search/SearchScreen.swift` |
| `.discover` | `DiscoverScreen` | `Discover/DiscoverScreen.swift` |
| `.library` | `LibraryScreen` | `Library/LibraryScreen.swift` (currently a working all-tracks demo) |
| `.liked` | `LikedScreen` | `Library/LikedScreen.swift` |
| `.playlists` | `PlaylistsScreen` | `Playlists/PlaylistsScreen.swift` |
| `.perform` | `PerformScreen` | `Perform/PerformScreen.swift` |
| `.sync` | `SyncScreen` | `Sync/SyncScreen.swift` |
| `.settings` | `SettingsScreen` | `Settings/SettingsScreen.swift` |

The screen fills the area right of the sidebar, under the top bar (which already shows back/forward, the screen title
and the global search) and above the player bar. Don't draw your own title bar. The shell only shows your screen once
the library has loaded (it shows connecting / loading / "service offline" states itself).

New API wrappers / models: a new file `Sources/SummitKit/API+<Screen>.swift` with `public extension APIClient { … }`.
Screen-only view models live in your folder.

```swift
import SummitKit
import SummitUI
import SwiftUI

struct PlaylistsScreen: View {
    @Environment(LibraryStore.self) private var library
    @Environment(PlaylistStore.self) private var playlists
    @Environment(PlayerStore.self) private var player
    @Environment(ToastCenter.self) private var toasts
    @Environment(Router.self) private var router          // router.route.param = e.g. playlist id
    @Environment(AppModel.self) private var model          // model.api, model.art, model.undoManager, model.reload()
    var body: some View { … }
}
```

Environment values available: `AppModel`, `LibraryStore`, `PlaylistStore`, `PlayerStore`, `ToastCenter`, `Router`,
`ServerMonitor`, and `\.artCache` (`ArtCache?`). Use `Art(id: track.id, size: 40)` for cover art.

## Stores (SummitKit, all `@MainActor @Observable`)

### LibraryStore
- `state: LoadState` (`.idle/.loading/.loaded/.failed(msg)`), `revision` (bumps per reload), `lastLoadSeconds`
- `tracks: [Track]` — `Track.index` == position == the `i` used by `/api/search`, `/api/neighbors`, discover, spaces
- `spaces: [String: Space]` (x/y/c/f arrays indexed like tracks, optional xyz), `clusters`, `families`, `spaceList`,
  `defaultSpace`, `rekordbox: RekordboxStatus?`, `liked: [String]` (newest first), `artists: [Artist]`, `albums: [Album]`
- `index(of id) -> Int?`, `track(id:)`, `track(at:)`, `tracks(ids:)`, `tracks(indices:)`, `likedTracks`, `isLiked(id)`
- `filter(_ query, in scope: [Int]? = nil) -> [Int]` — instant local search (all words, accent/case-insensitive,
  artist/title/album/key/bpm). ~1 ms for 4,000 tracks.
- `search(_ q, mode: .both/.vibe/.name, limit:) async throws -> [SearchHit]` — server (CLAP vibe) search
- `setLiked(id, Bool)`, `toggleLike(id)` — optimistic, undoable, reverts with a toast on failure
- `load() async` (the shell does it), `apply(LibraryPayload)` (tests / fixtures)

### PlaylistStore
- `playlists: [Playlist]`, `folders: [Folder]`, `rbPlaylists: [RBPlaylist]` (rekordbox's own, read only), `state`
- `playlist(id)`, `folder(id)`, `playlists(in: folderID?)`, `folders(in: parentID?)`, `path(of: folderID?) -> [String]`
- `create(name:ids:folder:data:) async -> Int?` (opens nothing; `model.newPlaylist(ids:)` creates and navigates)
- `rename(id, to:)`, `delete(id)`, `setTracks(id, ids)`, `add(ids, to:, at:)`, `remove(at: IndexSet, from:)`,
  `remove(trackIDs:from:)`, `move(IndexSet, to: Int, in:)` (onMove semantics), `move(playlist:toFolder:)`
- `createFolder(name:parent:) async -> Int?`, `renameFolder`, `moveFolder(id, to:)`, `deleteFolder(id) async`
- All edits: local first (instant), registered with the window's UndoManager (⌘Z works, Edit menu shows the name),
  a toast with Undo, then sent in order per playlist with `base` = version; a 409 reloads and says so.
- `reload() async`, `settle() async` (wait for pending writes; tests)

### PlayerStore (normal listening, not Perform)
- `queue: [String]`, `position: Int?`, `currentID`, `current: Track?`, `isPlaying`, `isLoading`, `source` (file path or URL),
  `volume` (0…1, persisted), `hasNext/hasPrevious`, `upNext`
- `clock: PlayerClock` — `time`, `duration`, `progress`; read it only in small views (it ticks 10×/s)
- `play(ids:startAt:)`, `play(id:)`, `playNext(ids)`, `addToQueue(ids)`, `removeFromQueue(at:)`, `toggle()`, `pause()`,
  `resume()`, `stop()`, `next()`, `previous()` (restarts if >3 s in), `seek(to:)`, `seek(fraction:)`, `skip(±s)`
- Plays the local file (path from `/api/track/info`, read only) or falls back to `/audio/{id}`. Reports `/api/plays`
  after 30 s heard (half a short track). Media keys / Now Playing via MPRemoteCommandCenter.

### Others
- `ToastCenter`: `show(msg, undo: {…})`, `show(msg, action: "Open") {…}`, `error(error, prefix:)`, `error(msg)`
- `ArtCache` (`model.art`): `image(id, pixels:) async -> CGImage?`, `cached(id, pixels:)`; disk under
  `~/summit/data/cache/mac-art`, decoded off main.
- `ServerMonitor` (`model.server`): `status`, `isOnline`, `check()`, `startService()`.
- `Router`: `route` (`screen`, `param`), `go(.playlists, "12")`, `replaceParam(_:)`, `back()`, `forward()`,
  `search("dark techno")` (opens Search with the query), `searchQuery`, `searchSubmitToken` (bumps on each submit).
- `APIClient` (`model.api`): `get/post/put/delete<T>(path, JSONValue body)`, `data(path)`, `url(path, query:)`,
  `audioURL/streamURL/artURL`. Bodies are `JSONValue` literals: `["id": .string(id), "liked": true]`.
  All errors are `SummitError` with a plain-language `.message` (`error.summitMessage`). Decoding happens off main.

## Components (SummitUI)

Tokens: `Tokens.bg/panel/raised/raised2/surface/menuBg/mapBg/text/muted/faint/hi/line/lineSoft/tube/sign/accent/cyan/
green/violet/danger/ink/like/selection`, `Tokens.tint(opacity)`, `Tokens.palette`, `Tokens.paletteColor(i)`,
spacing `s1 4 · s2 8 · s3 12 · s4 16 · s6 24 · s8 32`, `radius 3`, `rowHeight 26`, `quick`/`smooth` animations.
AppKit colours: `NSTokens.*`. Fonts: `Typo.body(size, weight)`, `Typo.small`, `Typo.mono(size)`, `Typo.label(size)`,
`Typo.display(size)`, `Typo.nsBody/nsMono/nsLabel`; modifiers `.labelStyle(size, color:, tracking:)` (Exo 2 uppercase)
and `.titleStyle(size)` (Michroma with glow).

**No cards**: never put a rounded/bordered/filled box around an area. Use `Hairline()` and whitespace.

```swift
Hairline(_ axis: .horizontal/.vertical = .horizontal, color: Color = Tokens.line)
FlatButton(_ title, icon: String? = nil, kind: .outline/.primary/.ghost/.danger = .outline, active: Bool = false,
           compact: Bool = false, action: () -> Void)
Button { } label: { … }.buttonStyle(FlatButtonStyle(.outline, active:, compact:))
IconButton(_ sfSymbol, size: 13, active: false, help: String? = nil, action:)
Segmented(selection: Binding<T>, options: [(T, String)], compact: false)
Chip(_ text, color: Tokens.cyan, dashed: false, onRemove: (() -> Void)? = nil)
Knob(_ label, value: Binding<Double>, range: 0...1, defaultValue: nil /*=mid*/, size: 40, color:, help:, format:)
     // vertical drag (Shift = fine), scroll, double-click resets, value readout
Fader(_ label = "", value:, range: 0...1, defaultValue: nil /*=max*/, vertical: true, length: 120, color:, help:)
Meter(level: Double, peak: Double? = nil, vertical: true, segments: 16)
Scrubber(progress: Double, onSeek: (Double) -> Void)          // click/drag to seek
EmptyState(_ title, symbol:, message:, actionTitle:, action:)  // say what to do next
SectionHeader(_ title) { trailing }
FlatSearchField(_ prompt, text: Binding<String>, focus: FocusState<Bool>.Binding? = nil, onSubmit:)
ArtView(id:size:cache:)   /  Art(id:size:) in the app target (uses the environment cache)
ToastOverlay(center:)     // already in the shell
.tip("Play / pause", key: "Space")                             // tooltip naming the action + shortcut
TrackTable(tracks: [Track], columns: [.liked, .title, .artist, .album, .bpm, .key, .time] /* also .index .added .format */,
           selection: Binding<Set<String>>, sort: Binding<TrackSort?> = .constant(nil), playingID: String?,
           revealID: String? = nil, autosaveName: String? = nil,
           onActivate: ((Track, [Track]) -> Void)?,    // double-click / Return; [Track] = displayed order
           onToggleLike: ((Track) -> Void)?, onDelete: ((Set<String>) -> Void)?,
           menu: (([String]) -> [TrackMenuItem])?,     // .action(title, symbol:, key:, enabled:, run) / .submenu / .divider
           onReorder: ((IndexSet, Int) -> Void)?,      // drag-reorder inside (only when sort == nil)
           onDropIDs: (([String], Int) -> Void)?)      // tracks dropped from another table
```

TrackTable is an NSTableView (view-based, fixed rows, cell reuse) — smooth with 4,000+ rows. Drag & drop of tracks
anywhere: `TrackDrag.pasteboardType` / `TrackDrag.utType` / `TrackDrag.ids(from: providers) { ids in … }` /
`TrackDrag.provider(ids:)` (for SwiftUI `.onDrag`). `ClosureMenuItem(title:key:action:)` for AppKit menus.

## Shell behaviour you get for free

Sidebar (Explore / Library / Devices / Settings, counts, resizable, ⌃⌘S hides), top bar (back/forward ⌘[ ⌘],
title, global search ⌘F → Search screen), player bar, toasts with Undo, menus (File: New Playlist ⌘N, New Folder ⌥⌘N,
Reload ⌘R; Edit: Undo/Redo; View: screens ⌘1…⌘9; Controls: Next ⌘→, Previous ⌘←, Volume ⌘↑/⌘↓, Like ⌘L),
Space = play/pause unless a text field has focus, window frame / sidebar / last screen restored, "service offline"
state with **Start Summit service**.

## Localization (English / Japanese)

- `L("key", ["n": 3])` → string from the web's i18n table (`Strings.web`, generated from `src/summit/web/i18n.js` by
  `node mac/scripts/gen-strings.mjs` into `SummitUI/Strings/Strings+Web.swift`; 621 live keys, same names as the web).
  `{name}` placeholders are filled from the dictionary. Unknown keys show the key itself.
- `Text(L: "key")` for SwiftUI text.
- New strings the web never had: **don't edit a shared table.** Put them in your own file
  `Sources/Summit/<Screen>/Strings+<Screen>.swift` (or inline) with both languages:
  ```swift
  extension Strings {
      @MainActor static var perfSync: String { L("perform.sync", en: "Sync", ja: "同期") }
  }
  ```
  `L(key, en:, ja:, vars)` uses English if `ja` is nil. Prefix your keys with the screen name.
- Language: `Localizer.shared.lang` (`.en` / `.ja`, UserDefaults `summit.lang`, default English). Settings sets it;
  everything that calls `L` in a view body re-renders live (Observation). `L` is `@MainActor`.
- Library data (titles, artists, playlist names) is never translated. Japanese falls back to the system font
  (Michroma / Exo 2 have no kana), which is expected.
- Snapshot in Japanese: `scripts/snap.sh <screen> out.png --lang ja` (doesn't change the saved setting).


## Keep the shared build green (everyone)

All screens compile into one module: one half-written file blocks every agent's build and snapshots. **Before every
snapshot, and whenever you stop, your folder must compile.** Stub unfinished pieces (`EmptyState("Coming next")`,
`fatalError` never), keep experiments out of `Sources/` (scratchpad), and don't leave references to types you haven't
written yet. Check with `swift build 2>&1 | grep "error:" | grep "Sources/Summit/<YourFolder>"`.

## Shell services for screens (milestone 2)

- **Right-click track menu** (same everywhere; `Shell/TrackMenu.swift`): `TrackTable(…, menu: { model.trackMenu($0) })`
  (ids), `model.trackMenu(indices: [Int])`, or in SwiftUI `.trackContextMenu([track.id])` / `.trackContextMenu(indices: [i])`.
  Items: Play / Play Next / Add to Queue / Audition · Add to playlist ▸ (folder paths, ✓ when already in it,
  New playlist…) · Like · Track Info / Show in Finder / Copy / Similar Songs / Show on Map / Explore in Tree.
  Also usable alone: `model.revealInFinder(ids)`, `model.copyTracks(ids)`.
  Extra screen items: `model.trackMenu(ids, extra: [.action("Remove from Playlist") { … }])`.
  `model.addToPlaylistSubmenu(ids)` alone; `MenuItemsView(items:)` renders `[TrackMenuItem]` in SwiftUI menus.
- **Router parameters** (what menu items navigate to; screens read `router.route.param`):
  `.search "similar:<index>"`, `.map "track:<index>" | "search:<q>" | "playlist:<id>"`, `.tree "track:<index>"`, `.playlists "<id>" | "folder:<id>"`,
  `.library "artist:<name>" | "album:<artist>\u{1}<album>"`, `.sync "device:<id>" | "playlist:<id>"`,
  `.settings "section:<name>"`.
- **Track info sheet**: `model.showTrackInfo(index)` (shell presents it; data from `/api/track/info`).
- **Search options**: `model.searchCount` (1–2000, default 60) and `model.searchMode` (`.both/.vibe/.name`), set from
  the ⚙ next to the search box, persisted. Search screen: run `router.searchQuery` with these whenever
  `router.searchSubmitToken` changes.
- **Player**: `player.play(ids:startAt:label:shuffle:)` (label shows in the player bar: "Liked", playlist name…),
  `player.audition(id)` (plays from the track's audition point), `player.queueLabel`.
- **LibraryStore browse helpers** (same rules as the web/phone): `artists` (credits split into people, A–Z with "#"
  last, `.letter`), `artist(named:)`, `songs(q, limit:)` (ranked), `searchArtists(q)`, `byTitle`, `byAdded`, `byBPM`,
  `LibraryStore.splitArtists(_:)`, `LibraryStore.letter(of:)`. (The Library agent's `BrowseIndex` in Browse.swift
  does the same; either is fine.)
- **Polling the shell already does** (don't duplicate): `/api/sync/devices` every 8 s → `model.syncDevices`,
  `model.syncAvailable` (false after a 403: the Devices section hides); `/api/pending` → `model.pending`
  (new-files indicator + Tools popover with Library update, Phone streaming, Loudness); playlists from the phone every
  20 s and on window focus (`playlists.refreshIfChanged()`).
- **Local-only features**: `model.isLocalServer`; show `LocalOnlyState(feature: "Device sync")` when false.
- **Help layer**: `HelpHint("…")` renders a hint only while `HelpLayer.shared.isOn` (Settings toggle; ⌃⌥⇧D anywhere).
- **Keys handled by the shell**: Space play/pause, ⌥←/⌥→ back/forward, ⇧←/⇧→ previous/next track (all not while
  typing), mouse side buttons back/forward, ⌘[ ⌘] ⌘F ⌘N ⌥⌘N ⇧⌘N ⌘R ⌘L ⌘←/→ ⌘↑/↓ ⌘1…⌘9 ⌃⌘S from the menus.
- **Name clashes**: all screens share one Swift module. Mark helper views `private`/`fileprivate` or prefix them with
  your screen name (`PerformKnobRow`, not `KnobRow`). Shell helpers are prefixed `Tools…`, `Shell…`, `MenuItemsView`.

## Measuring

- `.build/release/Summit --snapshot library --bench scroll` scrolls the first NSTableView on the screen top to bottom
  (3 rows per frame), forcing layout + draw of the whole window each step, and prints median / p95 / p99 / max frame
  cost and the frames over 8.3 ms (120 Hz) and 16.7 ms (60 Hz). Use a release build.
- `SUMMIT_TIMING=1` on a normal launch prints launch → library-loaded time; snapshots print load and total times.
- Shared tree doesn't build because another agent's file is mid-edit? The Foundation agent verifies its own work in an
  isolated copy with placeholder screens (`scratchpad/foundation/iso.sh`); you can do the same with your folder.

## Interaction tests (scripted input, in process)

`mac/UITests/run.sh [flows] [--release] [--keep]` runs the app against a fresh copy of the DB on a private port (8829,
never 8766) with `SUMMIT_UITEST=<flows>` (`all` or a comma list: `library,playlists,perform,map,tree,tabs`), null
Perform output and an invisible, click-through window. It prints one line per check, writes `report.json` and a
screenshot per flow to `$SUMMIT_UITEST_DIR` and exits non-zero on a failure. Env: `SUMMIT_BUILD_DIR`,
`SUMMIT_UITEST_NOBUILD=1` (use an existing binary), `SUMMIT_UITEST_VERBOSE=1` (driver trace),
`SUMMIT_UITEST_TIMEOUT` (watchdog, s). No Accessibility or screen-recording permission; the user's mouse and keyboard
never reach the test window.

- Code: `Sources/Summit/UITest/`: `UIDriver` (clicks, drags, scroll, pinch, keys, drag-and-drop capture/delivery),
  `UITest` (runner, checks), `UITestFlows` (the flows). Add a flow there and list it in `UITestFlows.all`.
- Finding things: tables are found as NSTableViews (`mainTable`); SwiftUI views get `.uiAnchor("id")` (a frame
  registry, a no-op unless `SUMMIT_UITEST` is set). In-process accessibility is empty, so don't rely on it.
- Drags: `NSView.beginDraggingSession` is swapped for a recorder during tests; the driver puts the captured items on a
  private pasteboard and calls the drop target's NSDraggingDestination methods (SwiftUI `.onDrop` areas included).
- Perform frames come from a 60 Hz timer in tests (a hidden window's display link doesn't fire).

## Detached windows (Shell/ShellWindows.swift)

Any sidebar screen can live in its own window (drag the sidebar item out of the window, right-click › Open in New
Window, ⇧⌘N / Window › Open … in New Window), and the Lighting visualizer alone (`ShellPopOutButton(kind: .visualizer)`,
Window › Pop Out Visualizer). All windows share the one AppModel, stores, engine and Perform state; a detached window
has only its own `Router` (in the environment, pinned to its screen), a slim bar (title, full screen, Back to main
window) and no sidebar or player bar. A screen is in one window at a time: `router.go(.x)` to a screen that has its
own window brings that window forward (the route goes there). So screens should read `@Environment(Router.self)` (the
window's router); `model.router` is the main window's. Library and Liked share a window. Open windows, routes, frames,
displays and full screen are restored at launch. Hidden content is free: closing a window drops its content;
miniaturising or fully hiding one takes its content out of the window (NSViews get `viewDidMoveToWindow` with nil:
stop display links there). Toasts and the track-info sheet show in the window in use. Tests: `run.sh windows`, then
`run.sh windowsRelaunch` (a real relaunch).
