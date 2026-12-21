# Summit for Mac — native app

> **UI architecture update (2026-12-20, user decision):** hybrid. Everything used during a set — Perform, Lighting,
> all track lists, all menus, sidebar/top bar/deck strip — is AppKit + Metal/CALayer (native NSMenu, NSTableView,
> NSTextField, full accessibility). SwiftUI remains for low-frequency screens (Settings, Downloads, sheets, Map, Tree,
> Discover, Loudness). Reason: predictable frame time; SwiftUI's whole-window layout/diffing caused every lag found.
> Bar: zero lag, proven by ZeroLagProofTests (see ~/summit-wt/PERF-BRIEF.md).

Decided 2026-12-17: Summit becomes a **native Mac app** (SwiftUI + AppKit + Metal) and the **Android app**
(Kotlin/Compose, unchanged stack). The Python helper, its web UI and the Windows thin client were retired and deleted on
2026-12-18 (git history keeps them). Goal: peak smoothness — 120 Hz where the display allows it, no hitches,
instant response.

## Shape

Since 2026-12-18 the app is the whole of Summit on the Mac: no helper process, no Python, no HTTP to itself. Its data
is Summit's own database (`perform/core`, `~/summit/data/summit-core.db`; see perform/core/SCHEMA.md "The app on the
core").

```
 Summit.app (one process)
 ├─ SummitKit       models + observable stores; APIClient routes API *paths* in-process (no network)
 ├─ SummitCoreKit   the data source behind those paths:
 │    NSRoutes      phone sync, device sync, phone copies (perform/server)          ─┐
 │    CoreBackend   library, playlists, likes, cues, art, search, tools             ─┤ sc_call ─► perform_ffi (Rust)
 │    NativeSound…  vibe search, similar, Discover, map placement (perform/ml)      ─┘   core · analysis · ml · server
 ├─ SummitUI        design system (Ice Wire, no cards)
 ├─ Summit          screens: Map, Library, Playlists, Perform, Lighting, Sync, Settings …
 └─ PerformEngine   decks, mixer, stems, lighting ── C ABI ──► perform_ffi (own audio / DMX threads)
```

- The stores still speak the API paths the phone uses (`/api/library`, `/art/{id}` …) so models are shared with
  Android, but `APIClient` never opens a socket in the app: the installed `LocalRoutes` (NSRoutes → CoreBackend) answers
  every path, and anything else is `SummitError.notAvailable`. Only tests that pass a mock `URLSessionConfiguration`
  reach the network layer.
- The phone talks to `perform/server` inside the app: Wi-Fi on :8767 (Bonjour, paired tokens in `data/lan.json`), and
  optionally 127.0.0.1:8766 for `tailscale serve`. Settings › Phone sync turns it on; users of the old helper's phone
  sync get it on automatically (perform/NATIVE.md).
- The Perform engine runs **inside the app process** through `perform/ffi`. The UI reads the engine's lock-free state
  snapshot every display frame.

## Toolchain (no Xcode on this Mac)

- Command Line Tools only: Swift 6.1.2, macOS 15.7 SDK. Build with **SwiftPM** (`swift build -c release`) and wrap the
  binary into `Summit.app` with `mac/scripts/bundle.sh` (Info.plist, icon from `mac/Resources/icon.png`, ad-hoc
  `codesign -s -`). No `.xcodeproj`, no Interface Builder, no asset catalogs that need actool.
- **Metal**: no offline `metal` compiler without Xcode. Compile shaders at runtime from source strings
  (`device.makeLibrary(source:options:)`), cached per launch.
- Deployment target macOS 14. Swift 6 language mode where practical; strict concurrency warnings are fine, crashes are not.
- Rust: `~/.cargo/bin`, the FFI crate builds as a universal-or-arm64 staticlib linked by SwiftPM via a system-library
  / binary target with a module map (`mac/Engine/`).

## Package layout (`mac/`)

```
mac/Package.swift
mac/Sources/SummitKit/        API client (async/await URLSession), Codable models, observable stores (library, playlists, player state)
mac/Sources/SummitUI/         tokens (colours, type, spacing 4/8/12/16), Hairline, FlatButton, Segmented, Knob, Fader, TrackTable, Toast/Undo, Tooltip helpers
mac/Sources/PerformEngine/    Swift wrapper over the C API (+ CPerformEngine module map)
mac/Sources/Summit/           the app: App, shell (sidebar, toolbar search, player bar), one folder per screen:
                              Map/, Library/, Search/, Playlists/, Tree/, Discover/, Tagging/, Sync/, Settings/, Perform/
mac/Tests/…                   XCTest-free tests are fine (swift-testing ships with CLT 6.x); keep tests fast
mac/scripts/bundle.sh         build + bundle + sign → mac/build/Summit.app
mac/scripts/snap.sh           headless screenshots of any screen (see Verification)
```

**Ownership (to avoid collisions between agents):** each screen agent owns only its folder under `Sources/Summit/<Screen>/`.
Shared code (`SummitKit`, `SummitUI`, the shell, `Package.swift`) belongs to the Foundation agent; other agents add to
shared code only by small additive edits, listed in their reports, and never rename or restyle what others use. If a
screen needs a new API model or endpoint wrapper, add it in a new file `SummitKit/API+<Screen>.swift`.

## Design rules (from the user)

- **No cards.** No rounded, bordered, filled or glowing boxes around areas or controls. Areas divided by 1 px hairlines
  (`Tokens.line`) or whitespace. Flat controls: thin outline, tinted fill only when active. Popovers/menus/sheets may
  have a solid surface + hairline edge. The map's stars and glows are content, not cards.
- Ice Wire palette and typography (`Sources/SummitUI/Tokens.swift`, `android/.../ui/Theme.kt`):
  dark navy background, ice blue accent, Michroma/Exo-style display face for titles (bundled fonts in
  `android/app/src/main/res/font/` may be reused), Inter for text.
- **Usable without a manual.** Drag and drop wherever natural (tracks → decks, playlists, new playlist; reorder by drag;
  files from Finder where it makes sense), click a waveform to jump, tooltips that name the action (and the controller
  button that does the same), empty states that say what to do, undo instead of confirm, plain-language errors with the
  next step. Standard Mac behaviour: menus, ⌘F search, ⌘Z undo, Space play/pause (not while typing), right-click menus,
  window state restored.
- **UI first:** every feature reachable, visible and debuggable in the app (trigger, progress, a "why" view).
- **Smoothness:** 60–120 fps scrolling with 4,000+ rows (use `Table`/`List` or AppKit `NSTableView` if SwiftUI stutters),
  Metal for the map and waveforms, no main-thread blocking (network/decoding off the main actor), images decoded off
  main and cached. Measure: report frame times or hitch counts for heavy screens.

## Repo rules (from CLAUDE.md, still binding)

- The music library and iTunes files are READ ONLY. Summit never reads or writes rekordbox's database; rekordbox is
  export-only via `perform/export`. Never write star ratings or colours.
- Never point a test app (Mac or Android emulator) at the real `~/summit/data/summit-core.db`: snapshots run on a temp
  copy automatically, UI tests on a scratch copy (`SUMMIT_CORE_DB`), and the app refuses UI-test mode without one.
- Don't install over `/Applications/Summit.app`. The app builds to `mac/build/Summit.app` and runs from there.

## Verification

- `swift build` clean, tests pass.
- Screenshots: `mac/scripts/snap.sh <screen> <out.png> [--size 1440x900]` launches the app (on a temp copy of the
  library database) in a snapshot mode
  (`--snapshot <screen>` renders the window offscreen via `NSView.cacheDisplay`/`bitmapImageRepForCachingDisplay` and
  exits), so no screen-recording permission is needed. Look at the images yourself.
- Perform audio: play only at very low volume (master/headphone ≤ 0.05) or with the null output.
