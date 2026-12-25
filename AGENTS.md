# Summit — Agent Rules & Operating Guide

Summit is a personal, all-in-one DJ application for one user: library, analysis, performance (decks, mixer, FX, stems, sampler), hardware controllers, and lighting.

- **Clients:** Native Mac app (`mac/`, Swift 6 + AppKit + Metal for hot UI, SwiftUI for low-frequency screens) and Android app (`android/`, playback only).
- **Core & Engine:** Rust crates in `perform/` (`summit_core`, `perform_engine`, `perform_lighting`, `perform_ffi`, `perform_export`, `perform_ml`, `perform_server`) linked into `Summit.app` via `perform/ffi`.
- **Toolchain:** No Xcode. SwiftPM + macOS Command Line Tools (`swift build`), Rust (`~/.cargo/bin`), Metal shaders compiled at runtime from source strings.
- **No Python at runtime:** The Python helper, web UI, and Windows client were retired on 2026-12-18. Nothing at runtime may start Python (standalone build-time tools in `perform/ml/tools` and research venvs in `perform/beatlab` are fine).

Read order for deeper context: `HANDOFF.md` (Part 1 = active open work), `CLAUDE.md` (hard data rules), `VISION.md`, `mac/ARCHITECTURE.md`, `mac/TESTING.md`, `~/summit-wt/PERF-BRIEF.md`. Treat `AGENT_RULES.md`, `PLAN.md`, and `mac/PARITY.md` as partially stale — verify against code and this file.

---

## 1. Non-Negotiable Safety Rules

These are hard constraints enforced by `.agents/hooks.json` and policy:

1. **Music / iTunes files are READ-ONLY.** Never write, move, rename, delete, re-tag, `chmod`, or transcode in place anything under `~/Music/Music/Media.localized`, `~/Music/Music/Music Library.musiclibrary`, `~/Music/iTunes`, or `iTunes Library.xml`. Derived data goes under `data/`.
   - *Narrow exception (shipped app only):* Summit's Downloads screen may hand **new** downloaded files to Apple Music via its "Automatically Add to Music" folder and add those new tracks to playlists on the user's click. During development/testing, use scratch folders only — never touch the real Auto-Add folder.
2. **rekordbox is export-only (`perform/export`).** Never read or write rekordbox's database (`master.db`) or anything under `~/Library/Pioneer` or `~/Library/Application Support/Pioneer`. Never write rekordbox's star rating or color. Test exports against scratch folders/USB images only.
   - *Allowed exception:* Reading bundled MIDI mapping files inside `/Applications/rekordbox*/rekordbox.app/.../MidiMappings` (read-only).
3. **Never write live app data or overwrite installed builds.** Never point tests at the real `~/summit/data/summit-core.db` for writing (use `SUMMIT_CORE_DB` with a scratch copy). Never install over `/Applications/Summit.app`. Never touch the user's running Summit instance or preferences.
4. **Tests never make sound or use audio hardware.** Always run tests with `SUMMIT_PERFORM_OUTPUT=null SUMMIT_PERFORM_VOLUME=0`. Every `mac/scripts/uiqa.sh` run must report `audio hardware used: no`.
5. **Hardware & DMX safety.** Never send DMX to real fixtures or the Control One, and never send firmware/DFU/flash commands without explicit user OK. Lighting tests output Art-Net to localhost only.
6. **Processes & privacy.** Never stop a process you did not start. Never send user/project data to external services, and never print secrets.
7. **Pre-existing untracked files:** Ask before committing or deleting `android/.../data/CardSync.kt`, `src/`, or `tests/`, and do not delete old worktrees in `~/summit-wt/` without asking.

---

## 2. User Setup & Hardware Context

- **DJ gear:** Open-format sets, primarily on Pioneer/AlphaTheta **DDJ-FLX10**; **XDJ-AZ** must have **equal** support (including jog-wheel screens and 10.1" display); **DDJ-FLX4** is supported too. Muscle memory is rekordbox Performance mode and Pioneer DJM mixers.
- **Mac:** 14" MacBook Pro, **24 GB RAM**, 120 Hz ProMotion display.
- **Full-screen only:** Summit runs in macOS full screen. Test and screenshot layouts at **1512×982 pt first**, then **1512×945 pt** (plus 1352×841 and 2560×1440 in layout suites).
- **24 GB RAM awareness:** The Mac ran out of memory on 2026-12-24 (AI model working memory left behind across running copies). Check memory/swap before large runs, keep parallel builds/agents small, and measure Summit's memory footprint (`footprint <pid>`) after analysis/stems.

---

## 3. Standing Product & Design Decisions

These user decisions override older documentation:

- **UI first:** Every feature needs app UI (trigger, progress, and an inspect/"why" view). A CLI-only feature counts as missing.
- **No card-like panels:** No rounded, bordered, filled, or glowing boxes around sections or controls. Separate areas with 1 px hairlines (`Tokens.line`) and whitespace; flat controls; Ice Wire palette. Popovers/menus/sheets may use a solid surface with a hairline edge.
- **Usable without a manual:** Drag and drop everywhere natural, click-to-seek waveforms, tooltips naming the action and matching controller button, teaching empty states, undo over confirm dialogs, plain-language errors with next steps. Floating overlays must be hideable (state remembered); popups close on `Esc` and outside click.
- **English only (US spelling):** Japanese was removed completely. Ignore any legacy "EN/JA" or `L()` localization rules.
- **Two views of Perform:**
  1. *Controller view:* Shows **only** controls reachable by hand on the connected controller (FLX10 / XDJ-AZ / FLX4).
  2. *Full view:* Everything unlocked (6 decks, extra FX); every extra feature needs a hardware-control proposal using real, inexpensive parts.
- **Beat FX and stem FX** on FLX10 and XDJ-AZ are hard requirements.
- **Tagging is personal:** Fluid manual tools only (multi-select right-click Add/Remove Tag with instant undo). Never auto-tag, auto-color, or model color tags. Never write rekordbox star rating or color.
- **How the user thinks about music (2026-12-20):** Feeling/color and groove come first (feeling slightly ahead of groove), before intensity/BPM/key. Color tags have no rule. Groove terms have specific meanings — ask before building on them:
  - *Pressing* = almost jumping the beat (ahead of grid, more intense than Driving); *Driving* = on the beat, feels fast.
  - *Density* and *Space* are independent axes.
  - *Clockwork* = mechanical/locked/repetitive; *Even* = steady/comfortable; *Tight* = short punchy decays, dry controlled kick/bass; *Bouncing* = springy up-and-down off-beat pulse; *Flowing* = glides forward smoothly; *Loose* = swung/human/sloppy.
- **Sound taste (blind test, 2026-12-24):** Character in the filter (singing high resonance ~0.9, steep 24 dB/oct, dirty drive, loud sweep); echoes clean and bright; reverb long (~4.7 s / 8 beats) and bright; both a true DJ EQ blend (default) and full-kill Isolator available.
- **Sync:** Tempo-only by default (never moves/jumps a track; tempo+beat remains an opt-in setting).
- **Scrolling waveforms:** Off by default (the track list gets the room; whole-track overview is taller; zero drawing cost when hidden).
- **Lighting:** Mac-only, zero cost when off, replaces SoundSwitch (Venue MAIN: 10 wedges + 5 bars; Control One USB DMX + Enttec + Art-Net; SoundSwitch format pinned at 2.10.3 for imports). Show videos: rig only, real time, no people, no speed tricks, framed mostly from the front (slow zoom-in on build → cut to slightly wider, lower shot on the drop).
- **Downloads:** Shipped app hands new files to Apple Music Auto-Add; Bandcamp purchases arrive via manual zip as ALAC; Beatport is search link only.

---

## 4. Performance & Architecture Rules

Live/festival performance is non-negotiable — design for **6+ decks** (benchmark up to **8 simulated decks** under worst-case load: stems + all FX + key lock + sync + background analysis/stems). See `~/summit-wt/PERF-BRIEF.md` and `mac/TESTING.md`.

- **Hybrid UI (AppKit + Metal for hot paths):** Perform, Lighting, all track lists (`NSTableView`/`NSOutlineView`), all menus (`NSMenu`), sidebar, top bar, and deck strip are AppKit + Metal/CALayer. SwiftUI is only for low-frequency screens (Settings, Downloads, sheets, Map, Tree, Discover, Loudness).
- **Zero SwiftUI on the frame path:** With decks playing and no input, 0 SwiftUI body evaluations/s and 0 whole-window layouts/s. Never host an `NSTableView`/`NSScrollView` inside a SwiftUI hierarchy. Never override `NSTableView.drawBackground(inClipRect:)` (set `backgroundColor`).
- **Preferences:** Never add `@AppStorage` on `UserDefaults.standard` for hot UI state (any write re-evaluates all `@AppStorage` views); use `FastPrefs` and read directly from AppKit.
- **Real-time audio/DMX threads:** No heap allocations, no shared locks/mutexes, no blocking syscalls, no file/network I/O, no logging, no exceptions; flush-to-zero denormals; bounded worst-case block time; zero-copy shared memory (`seqlock`) between engine and UI.
- **Measure first & lock in budgets:** Release/optimized builds (`cargo test --profile fasttest`, `scripts/uiqa.sh --optimized`), before/after numbers, and a budget test for every performance fix.

---

## 5. Coordination Workflow & Conventions

- **Small fixes (1–2 files):** Make directly in a worktree or on `main` with a targeted test.
- **Bigger work:** Delegate to a subagent in its own git worktree (`~/summit-wt/<name>`, branch `agent/<name>`), time-boxed to **30–45 minutes**, narrow scope ("ship the core, list leftovers"). Use the **`summit-worktree-agent`** skill.
- **Queue all heavy builds/tests:** Run EVERY `cargo`, `swift build`, `swift test`, `build-engine.sh`, `bundle.sh`, and `uiqa.sh` command through `~/summit-wt/.bin/heavy <command>`. Keep concurrency low on this 24 GB Mac.
- **Targeted tests in dev, full batch on the train:** Agents run targeted tests only (`cargo test --profile fasttest -p <crate>`, `swift test --scratch-path .build-<name> --filter ...`, `scripts/uiqa.sh --filter ...`). Never run the full workspace/UI suite per agent — the release train runs it once. Use the **`summit-perf-and-qa`** skill.
- **Always-live builds (untested):** As soon as a change builds, ship a live build via `~/summit-wt/.bin/live <worktree> "<what's new>"` — NO tests for live builds, and explicitly state in chat that it is untested. Use the **`summit-live-build`** skill.
- **Release train:** Only run when the user asks to ship. Use the **`summit-release-train`** skill (includes `.release-hold`, `SUMMIT_TRAIN_TAGS`, `CHANGELOG.md`, remote tag cleanup, and the mandatory big ASCII-art release banner).
- **Git & commits:** Standing approval to commit verified work and push to `main` without asking (except items explicitly paused in `HANDOFF.md` Part 1). End commit messages with `Co-Authored-By: Antigravity <noreply@google.com>`.
- **User-facing files:** Put every screenshot or video meant for the user in `~/Documents/Summit <Topic>/`, never in temp/scratch directories. Always inspect screenshots yourself before reporting.
- **Communication style:** Lead with the outcome, not the process. State plainly what changed, what was verified (with exact commands/numbers), and what was **not** verified.
- **Handoff state:** Check `HANDOFF.md` Part 1 for active open work before starting anything. Update Part 1 whenever state changes and delete items once shipped.
