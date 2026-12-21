# Testing the Mac app

```sh
swift test --scratch-path .build-<you>                 # unit + integration suites (needs Engine/lib: scripts/build-engine.sh)
scripts/uiqa.sh --scratch-path .build-<you>            # the UI QA suites, sharded over test processes of their own
mac/UITests/run.sh                                      # scripted-input flows in the real app (scratch DB copy)
```

## UI QA harness (`Tests/UIQATests`)

Real screens, hosted in `swift test`: no app launch, no database, no audio device, no network. The suites only run
with `SUMMIT_UIQA=1` (`scripts/uiqa.sh` sets it): they hold the main thread for seconds, set process-wide test env and
measure main-thread CPU, so they must not share a `swift test` process with the other suites. Run them as their own
gate after `swift test`.

- **`UIHost(size:) { view }`** (`UIHarness.swift`) hosts any SwiftUI view in a borderless, invisible window at an
  **exact** size. Borderless windows are never clamped to a display, so 2560×1440 really is 2560×1440 on a laptop
  (`--snapshot` windows are clamped to the screen's visible frame: don't use them for big sizes). Assert
  `h.actualSize == size`.
- **`h.pump(seconds)`** runs the main run loop (SwiftUI updates, timers, the frame driver), then lays out and displays.
- **`h.frame("id")`** reads the window-coordinate frame (top-left origin) of any element tagged
  `.uiAnchor("id")` in the app's code (`Sources/Summit/UITest/UIAnchor.swift`; free when tests aren't running).
  Tag what a test needs to find: deck headers, panels, splitters, columns.
- **`UIGeometry.overlaps(frames)` / `.outside(frames, bounds:)`**: the "nothing overlaps, nothing off screen" checks.
- **`h.layoutRate(over:)`** = whole-window SwiftUI layout passes per second (`UICountingHost` counts
  `NSHostingView.layout`; each is a full layout + render of the window). `h.layoutReport()` lists which AppKit views
  asked for layout (SummitObjC's tracer), for failure messages.
- **`UIHost.fullScreenSizes`**: the sizes Summit runs at in full screen (14" MacBook Pro below the notch at its three
  scalings, 1080p, 1440p). Layout tests loop over them.
- **`UIQAEnv.setUp()`**: null audio output, volume 0, scratch lighting / controllers / session folders, timer-driven
  frame driver (a hidden window gets no display link). **`UIQALibrary.payload()`**: a small fake library.
  **`TestAudio.wav()`**: a synthetic 120 BPM track (never the user's music). `PerformModel.loadFileForTesting` puts it
  on a deck.
- Close each host with `h.close()` (tears the graph down so old windows stop reporting anchors).

### Recipe: a splitter / resizable panel

```swift
let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
let before = h.frame("thing.that.must.not.move")
for w in stride(from: minW - 100, through: maxW + 100, by: 40) {
    UserDefaults.standard.set(w, forKey: "panel.width")   // the splitter's @AppStorage
    h.pump(0.12)
    #expect(h.frame("thing.that.must.not.move") == before)
    #expect(UIGeometry.outside(frames, bounds: CGRect(origin: .zero, size: h.size)).isEmpty)
}
```
`LightingLayoutTests` is the worked example (the Lighting panel divider used to shift the deck strip).

### Every UI QA test must…

The suites share one process per shard and the app's singletons, and several runs (agents, the release train) go at
once. Tests that ignored this failed only in full runs (sidebar collapsed to 0 mid-test, deck strip "off screen" at
1352 wide: anchors written by a window another test left open, at its own size).

1. **Run its whole body inside `SharedStateGate.run { … }`.** The gate runs one test at a time and starts each from
   `UIQAState.reset()` (`Tests/UIQATests/UIQAState.swift`): every `UIHost` still open closed, every remembered
   preference cleared ("never touched"), PerformModel (2 decks, empty, stopped), LightEnergy (off), LightModel's
   snapshot side, BrowseModel's tabs / filters / sort, the tag palette and Map's live layer back to defaults.
   Don't rely on anything an earlier test did, and don't call `UIQAEnv.setUp()`-style setup outside the gate.
2. **Set the state it needs after that, inside the gate** (`UserDefaults.standard.set(…)`, `deckCount`, loading a
   track…). No need to restore it: the next test's reset does. If the test changes a process-wide model or static
   that `reset()` doesn't know yet, **add it to `UIQAState.reset()`** in the same commit.
3. **Close its hosts** (`defer { h.close() }`); never keep a window across tests (a fixture `static var` window is
   closed by the reset anyway, and must be rebuilt per test).
4. **Live in a `@Suite(.serialized)` inside `extension UIQA { … }`** (the `UIQA` suite gates the run on `SUMMIT_UIQA=1`).
5. **Never read the user's real data through the home folder**: the prefs domain is per process; for read-only
   inputs from `~/summit` use `SUMMIT_REAL_HOME` (as `UIQAEnv` does for the venues), never write there.
6. **Pass alone and in the full run**: `scripts/uiqa.sh --filter YourSuite`, then the plain `scripts/uiqa.sh`.

**Timing gates run on the optimized build**: `scripts/uiqa.sh --optimized` (or `SUMMIT_UIQA_OPT=1`) builds app and
tests with `-c release -Xswiftc -enable-testing` (SwiftPM's release config keeps `@testable` with that flag) and runs the
same suites from `.build-x/…/release`. Budgets that only hold optimized read `#if DEBUG` (see `ScreenRevisitTests.optimized`).

`scripts/uiqa.sh` builds once, then runs the suites in shards (test processes at once) and `IdleBudgetTests` alone at
the end (it measures main-thread CPU). Each process gets a preferences domain of its own: UserDefaults ignore
`CFFIXED_USER_HOME`, and every `swift test` on the machine otherwise shares the `swiftpm-testing-helper` domain. A new
suite runs in the "rest" shard automatically; if it takes over a minute, give it a place in a balanced shard
(`shardA/B/C` in the script). `--filter` / `--skip` run one process; `SUMMIT_UIQA_SHARDS=1` runs everything in one.

### Suites

| Suite | Guards |
|---|---|
| `IdleBudgetTests` | Idle ≤ 0.5 whole-window layouts/s on Perform (empty, 2 and 4 decks paused), Lighting, Library, Downloads, Settings; playing 2 decks ≤ 1.5 layouts/s (the Controller panel's 1 Hz stats) with frame sinks fed ≥ 55 Hz; frame driver at its idle rate when nothing moves; no blinkers while every deck plays. |
| `LightingZeroLagTests` | [aklight] Lighting in a 1512×982 window (visible only with `SUMMIT_VISIBLE_UIQA=1`, else hidden with the fallback frame timer) (real display link), lighting High, 4 decks + 3 Beat FX + colour FX, 100,000 tracks: per display-link tick (late = > 1.5 periods) and per main run-loop pass: playing; Light shows list scrolled at 4,800 pt/s; pointing across the timeline (the lane image is never redrawn: `LightLanesView.renders`); dragging a build draft; the panel divider; first visit and revisits. Gated on the optimized build (≤ 2 late frames, ≤ 8 ms per pass); `known` = printed, not failed. `LIGHT_DIAG=1` prints who asked for layout + SwiftUI bodies per phase; `LIGHT_ZL_SHOTS=<dir>` saves PNGs. |
| `LightingAppKitRegionsTests` | [aklight2] The AppKit control bar and deck row: build + layout + draw ≤ 10 ms each (optimized), no NSHostingView inside, 0 refreshes and 0 SwiftUI bodies of theirs during 2 s of 30 Hz crossfader / volume / tempo / master sweeps with 4 decks playing, pop-up menus built ≤ 12 ms; `prewarmPassesAreShort`: the hidden prewarm builds them in passes ≤ 4 ms (known issue: cold first instances of the groups). `LIGHT_COLD=1` `coldBuildProfile` prints first-touch costs per piece. |
| `LightingLayoutTests` | Dragging the Lighting panel divider min → max never moves the deck strip; no overlap; nothing off screen; stage ≥ 300 pt. All full-screen sizes, 2 and 4 decks. |
| `PerformLayoutTests` | Perform at every full-screen size, 2 and 4 decks, default state: browser header never truncates (`uiFitAnchor` ideal vs actual width; search field ≥ its placeholder), Matches / Shift match / Pairs / Pair keep labels, ≥ 6 browser rows, BPM / KEY / GENRE / TIME fully visible, KEY LOCK / RANGE / pads / loops / stems present inside each deck, decks and mixer inside their rows. The Lighting browser at panel 280 / 420 / 60 %. `FIXPERF_SHOTS=<dir>` saves a PNG per layout (`h.savePNG`). |
| `LibraryShellLayoutTests` | Every track table (Library, Liked, Playlists, Search) at every full-screen size: the last column (TIME) inside its table, ≥ 12 pt from its right edge, header and values untruncated. Collapsed sidebar: an on-screen toggle (`sidebar.toggle`), no traffic-light gap without traffic lights. Sidebar width monotonic in the dragged width, ≤ 360 pt and ≤ 35 % of the window, divider kept. Tree fits on open and after a resize (camera vs canvas). Settings column centred and ≥ 880 pt wide. |
| `ShellSwitchProofTests` | [akshell] The AppKit shell (`Shell/ShellView.swift`, no SwiftUI root): every kept-screen switch at 1512×982 / 945 with 2 decks playing causes 0 whole-window SwiftUI layouts, per-screen switch time guarded (one-frame target known until the screens are AppKit), live sidebar drag guarded, idle 0 layouts/s with every screen alive. `UIHost { RootView() }` makes the shell the window's content, as in the app (`h.host` is the `ShellView`; `h.swiftHost` the SwiftUI host). |
| `FullScreenLayoutTests` | Perform, Lighting, Library, Downloads, Settings at every full-screen size: window exactly that size, every anchor inside it, Perform deck controls don't overlap. |
| `ScreenStressTests` | Monkey test (~45 s): every sidebar screen in order and seeded random order (Map <-> the others), resizes between the full-screen sizes, the hosting view taken out of its window and put back and moved to a second window, 2 <-> 4 decks, lighting Off / Low / High, the track-info sheet. Map uses its live CAMetalLayer + display link (`MapCanvasView.liveLayerInSnapshot`). A crash kills the run (release 20's Map crash did). |
| `UILintSelfTests`, `UILintMatrixTests` | Generic invariants on every screen × state × size (see "UILint" below). Own process (`SUMMIT_UILINT=1`). |
| `ResponsivenessTests` | Main-thread hang watchdog over every screen and the Library / Liked / Search interactions at 4,050 and 50,000 tracks (no stall > 50 ms at 4k); `libraryWorkDoesNotScaleWith100kTracks`: the same walk at 4,050 vs 100,000 tracks, per step ≤ +50 ms main-thread CPU at 100k, filter typing ≤ 50 ms per keystroke, no stall inside library list / search / sort / tag code, index install ≤ 50 ms on main (lists, search, artist lists and A–Z strips of big libraries are computed off the main thread: `BrowseModel.backgroundRows`); Perform's browser (header sorts, filter keystrokes, crate switches, selection) and the Perform / Lighting screens are in the same 4k-vs-100k gate (browser rows off main: `PerformBrowserState.backgroundRows`); `performBrowserSortSameOrderAndFast`: precomputed-key browser sort = the original comparator. |
| `DeckSwitchTests` | Perform 2 ⇄ 4 decks at 1512×982 with decks loaded: every switch after the first (model change → laid out and drawn) < 50 ms in the optimized build (`uiqa.sh --optimized`), the first < 150 ms; debug 150 / 300 ms. Deck panels, lanes and mixers are AppKit views built once (`Perform/AppKit`). |
| `LiveLayerGateTests` | 4 decks playing, Lighting at High, FX on: Perform and Lighting idle 0 SwiftUI bodies / 0 layouts; with knob, fader and tempo sweeps 0 SwiftUI bodies in Perform's deck panels and mixer (`deckMixerBodies`). |
| `PerformAppKitTests` | `observationRefreshes`: AppKit views' `PKObservation` re-runs on a change, also inside nested run loops (test pumps, menus). `PERFORM_AK_SHOTS=<dir>` saves Perform at 1512×982 / 1512×945, 2 and 4 decks. |
| `ListsZeroLagTests` | [aklists] Zero-lag proof for the track lists and the Playlists screen: a VISIBLE 1512×982 window, 2 decks playing, 100,000 tracks, 300 tags, 300 playlists (one of 5,000). Display-link driven scrolls at speed (240 pt/frame; Playlists list 120): Library 100k, the 5k playlist, the Playlists list — ≤ 1 dropped frame and p99 main-thread work per frame < 8.3 ms. Track menu / submenus / playlist row menu open < 50 ms, filter keystroke → next frame ≤ 16.7 ms, screen revisits (target 30 ms, guard 100). `SUMMIT_ZEROLAG_SHOTS=<dir>` saves PNGs, `SUMMIT_ZEROLAG_SECONDS` lengthens the scrolls (for `sample`). Budgets ×4 in debug. |
| `WaveSmoothTests` | [wavesmooth] Perform in a VISIBLE window on the built-in ProMotion display (real display link, real audio output, master 0), 2 and 4 decks playing 10 s with a 25 ms main-thread stall every second: per zoomed lane, `MTLDrawable.presentedTime` vs the scroll offset drawn. px/refresh CV < 2 %, 0 frames held 2+ refreshes / never shown. Skips without a ≥ 100 Hz built-in display. The window shows on screen for ~30 s (click-through). `SUMMIT_WAVECLOCK=0` measures the old main-thread path; `WAVESMOOTH_DUMP=<prefix>` writes every frame. |
| `SearchFieldTests` | [aksearch] The shared AppKit search field (`FlatSearchBox` / `NativeSearchField`, SummitUI/FlatSearchBox.swift): typing evaluates 0 SwiftUI bodies (the binding is written once typing pauses), a keystroke < 16 ms in a bare window; the top-bar field on Map, Discover, Tree, Settings, Downloads, Controllers, Sync, Tagging with 2 decks playing: focus < 10 ms, keystroke < 12 ms (measured 2–3 / 2–3), 0 bodies; Esc clears and leaves. `SUMMIT_SEARCHFIELD_SHOTS=<dir>`: old vs new field PNG; `SUMMIT_SEARCH_SHOTS=<dir>`: Search screen before (SwiftUI, `SearchViewController.legacy`) / after (AppKit) at 1512×982 + 945. |
| `ScreenShowProbeTests` | [aksearch] Show cost per screen (100k tracks, 300 tags, 2 decks): first visit < 100 ms and revisit ≤ 16.7 ms for Settings, Controllers, Map, Tree, Discover, Sync, Search, Tagging (optimized, test anchors off as in the app; `knownRevisit` lists the ones still over, printed not failed), with the top SwiftUI bodies of each first visit. `SUMMIT_SHOWPROBE_SCREENS=settings,map` limits it; `SUMMIT_SHOWPROBE_LOOP=<screen>` first-visits it 20× in fresh windows (add `SUMMIT_SHOWPROBE_REVISIT=1` for 80 revisits), `SUMMIT_SHOWPROBE_UNHIDE=1`: the bare unhide of its hosting view, no route change so `sample` can profile it. |
| `DownloadsLayoutTests` | Downloads in every mock state (`DLShots.script` on a temp core, mock services, stand-in Music) at all full-screen sizes: page parts don't overlap, list stays above the key hints, row buttons inside the list, opening Ignored brings its rows + Restore into view, Find sits under its row and is only as tall as its matches, rekordbox help is one line. `SUMMIT_FIXDL_SHOTS=<dir>` saves a PNG per state and size. |

## Zero-lag proof (`ZeroLagProofTests`, `ZeroLagProbe.swift`)

The user's bar: "ZERO lag in ANY part of the UI. Prove it." One test, every release, independent of how a screen is
built. Two modes:

```sh
cd mac && scripts/uiqa.sh --optimized --scratch-path .build-<you> --filter ZeroLagProofTests                          # invisible (train)
cd mac && SUMMIT_VISIBLE_UIQA=1 scripts/uiqa.sh --optimized --scratch-path .build-<you> --filter ZeroLagProofTests    # the proof, on the glass
```

Scenario: 4 decks playing, key lock + sync, Beat FX + colour FX, FX panel open, lighting High, 100,000 tracks, 200
playlists, 300 tags, stem-separation stand-in load. Driven by synthetic NSEvents posted through `NSApp.postEvent` and
the app's own `nextEvent → sendEvent` loop (and every tracking loop's): sidebar clicks to every screen; a trackpad flick
with momentum down and back up on every scrollable surface on screen; the context menu of every list and every pop-up
menu; typing + deleting in every search / filter field; knob and fader drags; 2 ↔ 4 decks; segmented tab switches.

- **Visible** (`SUMMIT_VISIBLE_UIQA=1`; it puts a window over the user's screen for ~10 min): the built-in 120 Hz
  display, 1512×982 and 1512×945. A 4×4 pt CAMetalLayer presents on every display-link tick (main run loop, common
  modes: it also ticks inside menu / slider tracking); intervals between `presentedTime`s = what reached the glass.
  Input → frame = post → the vsync (`targetTimestamp`) of the first frame after the run loop handled the event; "→ glass"
  adds the compositor's pipeline (informational). Menus really open, are walked with the arrow keys into every submenu
  (≤ 70 items deep: the 200-playlist and 250-tag submenus scroll) and closed with Esc (never Return). Menu open = click
  → tracking began → first presented frame; menu key = arrow → `highlightedItem` changed. Hard gates, no exceptions.
  Without the built-in 120 Hz display (headless, lid closed, asleep) it says so and runs the invisible mode.
- **Invisible** (default, the release train; runs alone after the shards): the hidden harness window, 1512×982
  (`SUMMIT_ZEROLAG_SIZES=982,945` for both). A 120 Hz timer plays the display cycle (`displayIfNeeded` +
  `CATransaction.flush`); a frame interval is the main thread serving it, latency is input → that frame's commit. Menus
  are built the way AppKit builds them at open (`menu(for:)`, `menuNeedsUpdate`, `update`, every submenu), timed, not
  tracked (they would show on the user's screen). Scenarios that lag today are listed in `ZLRun.known` (printed, not
  failed); anything else that lags fails. Remove an entry when its screen × interaction passes.

**Gates**: every frame interval ≤ 8.3 + 2 ms (invisible: + 4 ms, its timer frame clock jitters), 0 dropped; input → frame p99 ≤ 16.7 ms; menu open < 50 ms; menu key /
submenu p99 ≤ 16.7 ms; 0 main-thread hangs > 16 ms (`MainHangWatchdog`, 2 ms heartbeat, stack mid-hang). Report
(markdown + HTML with a frame-interval graph per worst scenario + JSON, worst first, hang stacks) in
`~/Documents/Summit Performance/<date>/`. Knobs: `SUMMIT_ZEROLAG_REPORT_ONLY=1`, `SUMMIT_ZEROLAG_SCREENS=library,perform`,
`SUMMIT_ZEROLAG_NOLOAD=1` (no background load), `SUMMIT_ZEROLAG_OUT=<dir>`, `SUMMIT_ZEROLAG_LABEL=<branch>`,
`SUMMIT_ZEROLAG_DEBUG=1` (menu walk). Baselines: `mac/perf/zerolag/`.

## Ahead-of-time work (`Shell/Prewarm.swift`) and the launch gate

One scheduler for everything built before it is needed: `Prewarm.atLaunch(name) { }` runs before the first window
(250 ms total, the rest at idle); `Prewarm.idle(name) { …; return more }` runs one step per run-loop turn, only when the
next frame is > 4 ms away, never during menu / slider tracking; `Prewarm.next { }` continues a build under way. Screens
built hidden ahead of their first visit: `ShellScreens.ahead` (AppKit) then the KeepAlive SwiftUI screens. Off with
`SUMMIT_NO_PREWARM=1`; off in UI QA unless a test sets `Prewarm.enabled` (`UIQAState.reset()` resets it).

**Gate on the release app** (first-use costs differ in the test process): `scripts/launch-gate.sh --scratch-path
.build-x` runs the optimized binary in snapshot mode (invisible) on a scratch database copy with `SUMMIT_LAUNCH_LOG=1`:
launch warm-ups ≤ 250 ms, every Prewarm step ≤ 4 ms; prints launch → first window / first frame.
`SUMMIT_TIMING=1` prints launch → first window from process start.

UI QA never hangs in a menu: `UIQAMenuWatchdog` (installed by `UIQAEnv.setUp()`) cancels a menu that tracks 2 s with
no change.

## UILint: generic UI invariants (`UILint.swift`, `UILintMatrixTests`)

Layout tests above check named anchors in chosen states; **UILint** checks rules that hold for every screen in every
state, over whatever is on screen, so conflicts between components are found without a test per bug.

```swift
let v = UILint.check(host: h, screen: "Library", state: "help on")   // after h.pump(…)
#expect(v.isEmpty, "\(v.map(\.description).joined(separator: "\n"))")
```

What it reads: the hosting view's **CALayer tree** (every SwiftUI text, shape, image and colour is its own layer, AppKit
views draw into theirs; frames after the `masksToBounds` clips above them), the **accessibility tree** (controls and the
strings of texts; turned on in-process with `AXEnhancedUserInterface`, no permission needed) and each SwiftUI **text
layer rendered alone** (2×) to count its lines and spot a trailing "…" in the glyphs.

| Violation | Rule |
|---|---|
| `off-window` | Nothing drawn crosses the window's edge. |
| `crosses-region` | Nothing drawn spans two shell regions (`sidebar`, `sidebar.divider`, `shell.topbar`, `shell.main`, `shell.player`) without covering both whole: e.g. the main column drawing over the sidebar. |
| `controls-overlap` | Buttons, menus, sliders, fields, table headers… that aren't nested don't overlap. |
| `text-overlap` | The glyphs of two texts don't overlap. |
| `wrapped` | A short label (≤ 3 words / ≤ 24 characters, or a number like "44 fps") stays on one line. |
| `truncated` | No text ends in a "…" it doesn't have, and no AppKit label is narrower than its string, except data whose truncation is designed (`Options.dataStrings`: titles, artists, albums, playlist names). Numbers, times, BPM, keys and counts never. |
| `clipped` | No clip other than a scroll view's edge cuts through a text. |
| `window-outside` | Popovers, sheets and child windows lie inside the window (and are linted too). |

Each message names the screen, state, size, both components and their frames (window points, top-left origin), e.g.
`[wrapped] Lighting · 4 decks · 1512×982: text "Not running" (671.5,918.5 37×24) — 2 lines`.

**The matrix** (`UILintMatrixTests`, ≤ 3 min in the train): every sidebar screen, each Settings section and a long
search query × the states that change layout (default, sidebar collapsed / at its widest, help layer, toast, Library
"updated: reload" badge, 2 / 4 decks loaded and playing with a long title and a light show, 4 decks, Perform side panel
/ FX / compact decks, Lighting side tabs, videos, wide panel) at 1512×982 (the user's full screen, menu bar hidden); the
states that change what fits vertically at 1512×945; every screen's default state at the smallest and largest
full-screen sizes (1352×841, 2560×1440); an empty library. One host per size, each state applied once (state-major),
screens switched in it like the app, and before each check it waits until everything big that is drawn stops moving (no
half-way animations: deterministic). `UILintSelfTests` proves every rule fires on a faulty view and stays quiet on its
clean twin (if a macOS change blinds the lint, that fails). `UILintAllow.known` lists violations found here that another
branch is fixing: printed, not failed; remove an entry when its fix lands.

- **Add a state**: append a `LintState` to `UILintMatrixTests.states` (`apply` / `undo`, `applies:` for the screens
  it concerns); remembered settings: `defaultsState("name", ["key": value], only: [.screen])`.
- **Add a screen / route**: append a `Page` to `pages`.
- **A designed exception**: `UILintAllow.ignore`, with the reason in a comment. Fix the layout instead when you can.
- **New region** (e.g. a side panel that must contain its children): anchor it with `.uiAnchor("id")` and pass
  `Options.regionIDs` / `extraRegions`.
- `SUMMIT_UILINT_REPORT=<file>` writes every violation to a file; `SUMMIT_UILINT_SHOTS=<dir>` saves a PNG of each
  state that has one. `SUMMIT_UILINT_PAGES=Perform,Lighting` lints only those pages (targeted runs).
- It turns accessibility on for the whole test process, so it runs in a process of its own (`SUMMIT_UILINT=1`;
  `scripts/uiqa.sh` runs it in a shard of its own). Call it from interaction tests in that process.

## UI fuzzer (`UIFuzz.swift`, `UIFuzzTests`, `UIFuzzGuards.swift`)

Interaction tests that touch everything, for bugs that only appear after a click (a sheet that resizes while a slider
moves, a menu pushed off the side, a panel drawn over the sidebar). The fuzzer turns SwiftUI's accessibility tree on
(`AX.enable`) and collects every actionable element of the hosted `RootView`: buttons, menus / pickers (their items
are walked without opening the menu), toggles, sliders, steppers, text fields, and the context menu of the first rows
of every table. Then, per screen, it works each one: press; menu items one by one (pickers restored); toggles on and
back; sliders min → mid → max → back; steppers up and down; a long string typed into fields and cleared.

After every step:

- **Popovers and sheets** open inside the window, their controls inside them, their **size steady** while their
  sliders / steppers / toggles / fields change, **close on Esc** and (popovers) **on a click outside**, and focus is
  back in the window. A control that opens a separate window is reported.
- **Layout stability**: the shell's regions (`sidebar`, `shell.topbar`, `shell.main`, `shell.player`) don't move;
  controls on the same row as a moving slider / stepper / toggle / field don't jump (fixed-width value labels).
- **Generic invariants**: the regions tile the window; no visible control (or scroll area) is outside the window, or
  straddles the sidebar edge, the top bar's bottom or the player bar's top; no two unrelated controls overlap.
- No exception (AppKit's `reportException:` is recorded), and the main thread isn't left running hot (≤ 35 % of a core
  after a screen's sweep).

`seededRandomWalks` mixes screen switches, interactions, resizes between the full-screen sizes, the help layer, the
sidebar, 2 / 4 decks, lighting Off / Low / High, the test track loaded on decks and the track-info sheet, with fixed
seeds, and checks the invariants after every step. An issue prints the seed and every step since the start of that walk;
`UIFUZZ_SEEDS=<hex>,… scripts/uifuzz.sh --filter seededRandomWalks` replays it.

Safety: `UIFuzzDeny.words` (the denylist, in the file and in the suite's doc comment) keeps destructive and external
actions untouched; `UIFuzzGuards` stops them anyway at run time: every window the process shows is invisible and
click-through, no URL / file / app opens, no process, no AppleScript (Music.app), open / save panels and alerts answer
Cancel, no app-modal sessions, no network (URLProtocol), lighting output locked to None (no DMX / Art-Net / Control One),
menus never track. The library is the fake `UIQALibrary` on a snapshot copy of the database.

| Run | What | Time |
|---|---|---|
| `scripts/uiqa.sh` (train) | 9 controls per screen (value controls and menus first, then an even spread of buttons), 2 items per menu, at 1512×982; the Generate sheet; 2 walks × 40 steps | ~2.5 min |
| `scripts/uifuzz.sh` | every control and menu item on every screen at 1512×982 and 1512×945; 8 walks × 120 steps | ~20 min |

`UIFUZZ_SCREENS=lighting,perform` limits the screens, `UIFUZZ_VERBOSE=1` prints every step. Issues not fixed yet are
listed with their reason in `UIFuzzTests.known` (printed, not failed); anything else fails the suite.

## Performance rules these tests enforce

- Per-frame values (playheads, times, levels, light colours) never go through SwiftUI. They are drawn by
  `PerformFrameSink`s (AppKit / CALayer / Metal views fed by the display link): `PerformWaveView`, `PerformLiveLabel`,
  `PerformLevelMeterView`, `PerformPlayheadView`, `LightRigStripView`.
- A sink must not change its intrinsic size per frame (`PerformLiveLabel` has none): an intrinsic-size change makes
  SwiftUI re-lay out the whole window.
- No `TimelineView(.animation)`, `TimelineView(.periodic(from: .now, …))` or `repeatForever` on screens that stay open.
  Blinks use `PerformBlink` (the lit half is a layer that Core Animation switches on and off: no SwiftUI update per
  blink); indeterminate progress uses Core Animation (`SyncSweep`).
- Polls publish to observed state only when the value changed. Diagnostic readouts (the Controller panel's frame
  stats) update at most once a second, and not at all while idle.
- The frame driver drops to `FrameDriver.idleHz` when nothing moves and returns to the display rate on the next
  frame something does (`PerformModel.wake()` on deck commands and waveform input).

Diagnosis in the real app: `SUMMIT_LAYOUT_TRACE=1` (or `=stacks`) prints who asks for layout every 2 s;
`SUMMIT_PERF=1` prints the frame loop's fps / hitches every second; `SUMMIT_FRAME_TIMER=1` drives frames from a timer
(measurements when the window can't get a display link); `SUMMIT_WINDOWED=1` skips the full-screen launch.
