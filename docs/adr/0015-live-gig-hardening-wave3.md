# ADR-0015: Live-Gig Hardening Wave 3

## Context
Two independent adversarial audits of `06448e37` found remaining P0/P1 live-gig software defects, including four holes inside `748a3163`:
1. Unbounded pre-allocation and `gap()` resizing in `perform/codec/src/sym.rs` and `at.rs` allowed corrupt audio headers to OOM/abort the whole app.
2. Unbounded `inflight.wait()` in `VizRenderer.swift` and `MapEngine.swift` could wedge the render thread behind a hung GPU.
3. `perform/xdjaz/src/hid_macos.rs` freed `_ctx`/`_inbuf` without unregistering the IOHID input callback or unscheduling from `CFRunLoop`, and picked an arbitrary HID interface.
4. `perform/engine/src/output_coreaudio.rs::output_buffer_channels()` read `m_buffers` without bounds-checking `m_number_buffers` against buffer `size`.
5. `perform/lighting/src/system.rs` dropped and blacked out replaced DMX outputs directly on the `44 Hz` Mach RT thread, while `ControlOne::blackout` silently dropped blackouts under `try_lock` contention and `Enttec::blackout` blocked on `Mutex::lock` with unbounded serial writes.
6. `perform/engine/src/output.rs` spawned detached `perform-output-ask` threads without an in-flight guard or backoff, and `repick` tore down live healthy streams on HAL timeout.
7. `CoreLiveGate` (`"live"`) and `PerformBackgroundHold` (`"playing"`) clobbered a single boolean `analysis.pause`.
8. `RuntimeWatchdog` ran CoreGraphics display queries on `ioQueue` (risking WindowServer deadlock of disk logging) and missed Swift Testing (`swiftpm-testing-helper`) in `runningInTests`.
9. `perform/stems` allowed up to half of RAM (`12 GB` on `24 GB` Macs) and `perform/ml` pinned ONNX sessions permanently via `OnceLock<Model>`.
10. Main-thread file/FFI I/O persisted in `LightingShowStore`, `LightModel.applyOutput`, and `StemsQueue.loadMap`; `SummitUndoManager` was unbounded; `SVPQueue` could race pending crash-recovery Live Mode restores; `SummitObjC.m` ignored `SummitVeilDrainPaused` in `drainAfter` and cast private `_NSTrackingAreaAKViewHelper._view` directly as `__weak`.

## Decision
Enforce explicit hard bounds, wait-free off-RT teardown, multi-owner pause refcounting, single-flight HAL queries, bounded GPU waits, unloadable ONNX caches, and automated integration drills (including corrupt/huge-header deck-3 loads while decks 1 and 2 play continuously).
- Codec: cap initial pre-alloc at `15 min @ 48 kHz`, hard decoded buffer ceiling at `512M samples` (`2 GiB` of `f32`, `~93 min @ 48 kHz stereo` / `~46 min @ 96 kHz stereo`), use `checked_mul` + `try_reserve` (including packet `buf` and `push_frames`), validate sample rate in `8_000..=384_000`, and guard MP4 box offsets/durations with `checked_add`/`saturating_add`.
- HAL: `hal_query_inflight` `AtomicBool` + `InflightGuard` allows at most one `perform-output-ask` thread in flight; exponential backoff `500 ms -> 1 s -> 2 s -> 5 s`; `repick` timeout preserves the live healthy stream.
- DMX: dedicated `summit-dmx-reaper` thread (`sync_channel(64)`) performs `old.blackout()` and `drop(old)` plus retired `PreparedShow` drops off the `44 Hz` Mach RT thread. `ControlOne` and `Enttec` use wait-free `blackout_pending: AtomicBool`; `Enttec` keeps `O_NONBLOCK` + `poll(POLLOUT, 50 ms)`.
- Memory: `longest_frames(ram)` capped at `ram.min(24 << 30) / 6 / 80` (`<= 4 GB` peak); `summit_ml::models::unload_all()` runs inside `db.trim_memory`; `SummitUndoManager` defaults to `levelsOfUndo = 30` (`lightUndo = 15`); `BrowseModel`, `MapModel`/`MapEngine`, and undo stacks register with `MemoryPressureController`.
- Pause owners: `analysis.pause` tracks `pause_owners: Mutex<HashSet<String>>` so `"live"` and `"playing"` never clear each other.
- Watchdog: separate `cgQueue` from `ioQueue`; `runningInTests` detects Swift Testing.
- ObjC veil: `drainAfter` honors `SummitVeilDrainPaused`; `veilAreas` checks `@selector(view)` or `class_getWeakIvarLayout` before reading `_view`.
- Structural checks in `scripts/contract-check.sh` enforce bounded `inflight.wait`, off-RT `old.blackout()`, and capped codec pre-allocations.

## Consequences
- Slightly more conservative stems duration cap (`6 / 13 / 20` min on `8 / 16 / 24+ GB` Macs).
- Pro DJ Link `FollowSource::take_show()` still builds `PreparedShow` on rare track-change frames because `FollowSource` does not hold `Venue`; tracked separately if needed.
- Physical cable pulls, USB brownouts, and multi-hour hardware soaks remain operator-verified pre-gig drills.
