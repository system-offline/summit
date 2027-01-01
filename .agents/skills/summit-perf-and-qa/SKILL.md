---
name: summit-perf-and-qa
description: >-
  Run cargo test, swift build, swift test, heavy queue serialization, SwiftPM
  BypassSandbox, snap.sh screenshots, UIQA / UILint / UIFuzz / ZeroLagProofTests
  / launch-gate.sh, or audio/UI/memory budget measurements on Summit. Use before
  invoking any Rust or Swift build or test command.
---

# Summit Testing, Visual QA & Performance Verification

Every build and test command MUST go through `~/summit-wt/.bin/heavy <command>`, and every test MUST keep audio silent:

```sh
export SUMMIT_PERFORM_OUTPUT=null SUMMIT_PERFORM_VOLUME=0
```

Every `mac/scripts/uiqa.sh` run must print `audio hardware used: no`.

## 1. Targeted Rust Tests & Audio Benchmarks

Run from `<worktree>/perform` (never `--workspace` inside a feature agent):

```sh
~/summit-wt/.bin/heavy cargo test --profile fasttest -p <crate> --test <test_file>
```

- Use `--profile fasttest` (release optimization level) for any timing or audio-budget measurement.
- Real-time audio bar (`~/summit-wt/PERF-BRIEF.md`):
  - Worst case default: 6+ / 8 simulated decks, stems playing, all FX active (beat FX incl. long echo/reverb tails, color FX, stem FX, EQ + filter), key lock + sync, background analysis/stems.
  - Zero heap alloc/free, zero shared locks, zero syscalls/logging/exceptions on the audio thread; FTZ denormals; vectorization verified; matrix across 32/64/256/512 frames × 44.1/48/96 kHz.
  - Every perf fix gets a budget test (`#[test]`, 3–5× measured margin) and a before/after table.

## 2. Targeted Swift Build & Unit Tests

Run from `<worktree>/mac` (always use your own scratch path):

```sh
# Rebuild Rust FFI staticlib whenever perform/ changed:
~/summit-wt/.bin/heavy scripts/build-engine.sh
~/summit-wt/.bin/heavy swift build --scratch-path .build-<name>
~/summit-wt/.bin/heavy swift test --scratch-path .build-<name> --filter <SuiteOrTest>
```

Note: SwiftPM does not always relink when only the engine staticlib changed. If FFI symbols look stale, remove `.build-<name>/*/debug/Summit` and `.build-<name>/*/debug/SummitPackageTests.xctest/Contents/MacOS/SummitPackageTests`.

## 3. UI QA, UILint, UIFuzz & Zero-Lag Proof

Run from `<worktree>/mac` (always targeted via `--filter` during dev; full suite belongs to the release train):

```sh
# Targeted UI QA suite (debug):
~/summit-wt/.bin/heavy scripts/uiqa.sh --scratch-path .build-<name> --filter <SuiteName>

# Targeted timing/performance suite (optimized build — required for timing gates):
~/summit-wt/.bin/heavy scripts/uiqa.sh --optimized --scratch-path .build-<name> --filter <SuiteName>

# Targeted UILint on specific pages:
SUMMIT_UILINT_PAGES=Perform,Lighting ~/summit-wt/.bin/heavy scripts/uiqa.sh --scratch-path .build-<name> --filter UILintMatrixTests

# Targeted UIFuzz on specific screens:
UIFUZZ_SCREENS=perform,lighting ~/summit-wt/.bin/heavy scripts/uifuzz.sh --filter UIFuzzTests

# Launch + Prewarm gate on real release binary (scratch DB, invisible):
~/summit-wt/.bin/heavy scripts/launch-gate.sh --scratch-path .build-<name>
```

- **Headless single-display QA is not compositor proof:** Passing headless runs (`SUMMIT_WINDOWED=1`, `FrameDriver.useTimer = true`) never exercise multi-display `WindowServer` commit load, 4K Metal drawable bandwidth, or dual-Space transitions. Never cite headless QA passes as proof of multi-display compositor stability. Require live multi-window `WindowServer`/drawable/memory measurements (or the opt-in compositor soak harness with `SUMMIT_COMPOSITOR_SOAK=1`) or explicitly disclose that compositor soak is unverified.
- **Visible-window proofs** (`SUMMIT_VISIBLE_UIQA=1` for `ZeroLagProofTests` or `WaveSmoothTests`, `SUMMIT_COMPOSITOR_SOAK=1` for `CompositorSoakTests`) display a window over the user's screen — run deliberately and warn the user first, never silently inside a background worker.
- Check `uptime` (load < 8) before running any timing gate.
- Every new UI QA test must wrap its body in `SharedStateGate.run { ... }`, close hosts (`defer { h.close() }`), live in `@Suite(.serialized)` under `extension UIQA`, and never touch real user data (see `mac/TESTING.md`).

## 4. Visual Verification (Screenshots & Videos)

Test at full-screen sizes: **1512×982 first**, then **1512×945** (plus help layer off and on when relevant).

```sh
# Headless offscreen screenshot (uses a temp copy of the DB automatically):
<worktree>/mac/scripts/snap.sh <screen> /tmp/summit-<screen>-982.png --size 1512x982
```

- **Important:** `snap.sh` and tests run as a bare process where some app-bundle defaults differ (e.g., scrolling waveforms show in tests but are hidden in the bundled app). Verify bundle-keyed defaults in a live build.
- **Inspect every screenshot yourself** using `read_file` before declaring a UI change done: verify nothing overlaps, nothing is clipped/truncated, nothing is pushed off screen, and no card-like panels crept in.
- **User-facing screenshots/videos:** Copy any artifact meant for the user into `~/Documents/Summit <Topic>/` (never give the user a `/tmp` or scratch path).

## 5. Memory Footprint Check

> **Safety rule:** Never run `sample`, `footprint`, or `vmmap` against any Summit PID while audio is playing or a gig set may be active. Those tools suspend the Mach task, stalling the real-time CoreAudio callback and causing audible dropouts. Run them only when audio is confirmed idle or against an isolated silent scratch process.

On this 24 GB Mac, treat Summit's current and peak memory footprint after analysis/stems as a first-class metric:

```sh
footprint <idle-pid>
```

Inspect **peak vs current `phys_footprint`** and the top dirty categories (`IOAccelerator`, `MALLOC_LARGE`, `IOSurface`). Whenever current or peak footprint exceeds budget (or `IOAccelerator` / `MALLOC_LARGE` spikes unexpectedly), run follow-up attribution while audio is idle (`vmmap --summary <idle-pid>` or Instruments Allocations / Metal System Trace) rather than recording an unattributed number.

Also inspect local telemetry in `~/Library/Application Support/Summit/telemetry/` before performance rounds (read-only, never uploaded).
