# Summit for Mac — native app

Decided 2026-12-17: Summit becomes a **native Mac app** (SwiftUI + AppKit + Metal) and the **Android app**
(Kotlin/Compose, unchanged stack). The web UI (`src/summit/web/`, pywebview window, Windows thin client) is retired once
the Mac app reaches parity (see PARITY.md). Goal: peak smoothness — 120 Hz where the display allows it, no hitches,
instant response.

## Shape

**Update 2026-12-18:** the app runs on Summit's own database (`perform/core`, `~/summit/data/summit-core.db`)
through `Sources/SummitCoreKit` (see perform/core/SCHEMA.md "The app on the core"). The Python service below is now
the optional **Summit helper**: vibe (CLAP) search, Discover / similar, the map layout of new tracks, phone and
device sync, rekordbox via rbguard. The stores still speak the service's API paths; `CoreBackend` answers the ones
the core owns in-process.

```
 Summit.app (Swift, this folder)                         Python service (unchanged role, 127.0.0.1:8766)
 ├─ SummitKit    API client + models + stores  ── HTTP ──► library, map/embeddings, search, tags, playlists,
 ├─ SummitUI     design system (Ice Wire, no cards)        rekordbox (rbguard), device sync, LAN for the phone,
 ├─ Screens      Map, Library, Search, Playlists, …        analysis pipeline, streaming, cues storage
 └─ Perform      decks, mixer, browser ── C ABI ──► perform_ffi (Rust engine, in-process, its own audio thread)
```

- The Python service stays the backend: the ML pipeline, sync and the phone's API live there. The Mac app is a client
  of its HTTP API (the same one Android uses). It does not render any HTML.
- The Perform engine runs **inside the Mac app process** through `perform/ffi` (C ABI, static library). The UI reads the
  engine's lock-free state snapshot every display frame — no HTTP, no polling latency. The Python `summit_perform`
  module becomes unused by the app (kept only if tests need it).
- Hot cues / cue points stay in Summit's database through the service (`/api/perform/cues/{track_id}`); a PUT endpoint
  is added there if missing.

## Toolchain (no Xcode on this Mac)

- Command Line Tools only: Swift 6.1.2, macOS 15.7 SDK. Build with **SwiftPM** (`swift build -c release`) and wrap the
  binary into `Summit.app` with `mac/scripts/bundle.sh` (Info.plist, icon from `src/summit/assets/icon.png`, ad-hoc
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
- Ice Wire palette and typography (see `src/summit/web/shared.css` `:root` tokens and `android/.../ui/Theme.kt`):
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

- The music library and iTunes files are READ ONLY. rekordbox only through `summit.rbguard`; never unlock the lock;
  never write star ratings or colours.
- The repo has someone else's **uncommitted work** (list: `/private/tmp/claude-501/s/597899920548/scratchpad/preexisting-changes.txt`).
  Don't modify, revert, stash or stage it. Python server changes go in new files or small listed hooks.
- **Never restart or reload the live Summit service or app** (the working tree would drop tagging tables and the live
  app would break). Test against a **test server on a copy of the database**: see
  `/private/tmp/claude-501/s/597899920548/scratchpad/pf/serve.py` and `setup.sh`. Use a port other than 8766 per agent
  (Foundation 8820, Map 8821, Library 8822, Playlists 8823, Tagging 8824, Sync 8825, Perform 8826, QA 8827); the app
  takes the server URL from `SUMMIT_SERVER` (default `http://127.0.0.1:8766/`).
- **Never point a test app (Mac or Android emulator, incl. `adb reverse`) at the live server on port 8766.** It writes
  the user's real playlists and data. Always use your own test server on a copy of the database. (An emulator test
  once added a track to a real playlist through 8766.)
- Don't install over `/Applications/Summit.app`. The new app builds to `mac/build/Summit.app` and runs from there.
- Don't commit; the coordinator commits.

## Verification

- `swift build` clean, tests pass.
- Screenshots: `mac/scripts/snap.sh <screen> <out.png> [--size 1440x900]` launches the app in a snapshot mode
  (`--snapshot <screen>` renders the window offscreen via `NSView.cacheDisplay`/`bitmapImageRepForCachingDisplay` and
  exits), so no screen-recording permission is needed. Look at the images yourself.
- Perform audio: play only at very low volume (master/headphone ≤ 0.05) or with the null output.
