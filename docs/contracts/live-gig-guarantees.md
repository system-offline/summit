# Live Gig Guarantees

Codifies the eight runtime guarantees (`G1`-`G8`) required to run a live 4-deck DJ and DMX lighting set without audio dropouts, lighting stalls, disk storms, memory exhaustion, or compositor freezes. See `docs/adr/0014-live-gig-guarantees.md` for timer, throttle, cache, and deadline rationales.

## Scope
- `perform/codec/src/sym.rs`
- `perform/codec/src/at.rs`
- `perform/engine/src/output.rs`
- `perform/engine/src/output_coreaudio.rs`
- `perform/engine/src/midi_io.rs`
- `perform/engine/src/engine.rs`
- `perform/engine/src/resident.rs`
- `perform/lighting/src/output/control_one.rs`
- `perform/lighting/src/output/enttec.rs`
- `perform/lighting/src/output/artnet.rs`
- `perform/lighting/src/system.rs`
- `perform/xdjaz/src/hid_macos.rs`
- `perform/ml/src/models.rs`
- `perform/core/src/db.rs`
- `perform/core/src/jobs.rs`
- `perform/core/src/api.rs`
- `perform/ffi/src/core_db.rs`
- `perform/ffi/src/sections_model.rs`
- `perform/stems/src/lib.rs`
- `perform/ml/src/allin1.rs`
- `mac/Sources/SummitObjC/include/SummitObjC.h`
- `mac/Sources/SummitObjC/SummitObjC.m`
- `mac/Sources/SummitUI/RowStage.swift`
- `mac/Sources/SummitUI/TrackTable.swift`
- `mac/Sources/SummitUI/FastRow.swift`
- `mac/Sources/SummitCoreKit/CoreModel.swift`
- `mac/Sources/SummitCoreKit/CoreLiveGate.swift`
- `mac/Sources/Summit/Recording/LiveMode.swift`
- `mac/Sources/Summit/App/MemoryPressureController.swift`
- `mac/Sources/Summit/App/AppModel.swift`
- `mac/Sources/Summit/App/RuntimeWatchdog.swift`
- `mac/Sources/Summit/Recording/SessionGuard.swift`
- `mac/Sources/Summit/Shell/KeptScreensHost.swift`
- `mac/Sources/Summit/Shell/ShellView.swift`
- `mac/Sources/Summit/Perform/AudioOutputModel.swift`
- `mac/Sources/Summit/Settings/SecfuseSectionsRow.swift`
- `mac/Sources/Summit/Lighting/Video/SVPQueue.swift`
- `mac/Sources/Summit/Lighting/LightModel.swift`
- `mac/Sources/Summit/Playlists/PlaylistTreeList.swift`
- `mac/Sources/SummitUI/TrackTableController.swift`
- `mac/Sources/SummitKit/ArtCache.swift`
- `mac/Sources/SummitKit/LibraryStore.swift`

## Inputs
- CoreAudio system property notifications (`kAudioHardwarePropertyDevices`, `kAudioHardwarePropertyDefaultOutputDevice`).
- CoreMIDI setup notifications via `midi_io::setup_gen()`.
- Unified `LiveActivityGate` transitions (`LiveMode.isOn || PerformBackgroundHold.held`).
- macOS memory pressure events (`DispatchSource.makeMemoryPressureSource` `.warning` and `.critical`).
- Display link callbacks, window occlusion notifications, and backing property changes.

## Outputs
- Uninterrupted lock-free audio output and non-blocking `44 Hz` DMX frames.
- Incremental, throttled, cancellable daily SQLite backups (`1.0x` write amplification).
- Bounded RAM footprint and released idle ML models/caches under pressure or Live Mode.
- Hard-bounded `RowStage` display-link lifetimes (`<= 250 ms`) and deduplicated watchdog diagnostics.

## Threading
- Audio IOProc callback remains strictly lock-free and allocation-free.
- `summit-lighting` `44 Hz` Mach real-time thread reads `SeqLock` and uses `try_lock()` in output senders.
- `perform-output` wakes on HAL topology changes instead of steady-state polling; fallback HAL queries run inside `within(...)`.
- SQLite backup, analysis workers, and stems runner run at `IOPOL_THROTTLE` off `@MainActor`.
- `SessionGuard.write(_:)` executes on a serial `.utility` queue off `@MainActor`.
- `RuntimeWatchdog` runs CoreGraphics topology queries off `@MainActor`.

## Latency Class
ui (<100 ms) and background isolation protecting real-time audio (<10 ms) and 44 Hz DMX threads — per-file timer enforcement for real-time modules remains in their dedicated contracts.

## Invariants
- **G1 Zero Audio Dropouts & Zero-Poll CoreAudio HAL:** `perform-output` performs `0` steady-state `hal_queries` while `hal_topology_gen()` is unchanged, CoreAudio system listeners registered cleanly (`hal_listeners_ok()`), and the stream is healthy. All HAL calls on `perform-output` are bounded by `within(500 ms, ...)`, and `last_hal_gen` advances only after a query succeeds. `perform-ports` skips client recreation when `midi_io::setup_gen()` is unchanged and checks in-memory `is_dead()` every `2 s`. Automatic output switching in `AudioOutputModel.devicesChanged(_:initial:)` is suppressed while `LiveActivityGate.shared.isActive` (the user preference toggle stays editable for the next set).
- **G2 Uninterrupted DMX Lighting Under UI Stalls:** `ControlOne::send` and `ControlOne::blackout` never block on `Mutex::lock()`; contended frames drop cleanly via `try_lock()`.
- **G3 Zero Disk-Write Storms & Throttled Background I/O:** Automatic SQLite backups use macOS APFS `clonefile(2)` after `PRAGMA wal_checkpoint(TRUNCATE)` when `busy == 0 && log == 0 && checkpointed == 0` and the `-wal` file is empty (switching the cloned copy's header to `PRAGMA journal_mode = DELETE;`), falling back to incremental `rusqlite::backup::Backup::step(256)` with `15 ms` yields and per-step cancel checks (no `VACUUM INTO`). Backup, analysis, and stems threads set `IOPOL_THROTTLE`. Launch backup waits `120 s` (ADR-0014). `backupInFlight` blocks re-entry. Cancelled backups require at least `300 s` idle and at most `1` retry per hour (never triggered by a `20 s` deck pause).
- **G4 Complete Live-Mode & Playback Isolation:** While `LiveActivityGate.shared.isActive`, `CoreLiveGate.hold()` sends `analysis.pause`, `SecfuseDeckLoad` skips `sections.ensure`, `sections_model.rs` honours real cancellation, `Stems.set_paused(true)`/`set_held(true)` cancel active batch stem jobs, `AppModel` and `CoreModel` suspend periodic polling, `SessionGuard.write` runs off-main, and `SVPQueue` observes `LiveActivityGate` directly.
- **G5 Bounded Memory & Pressure Survival:** `MemoryPressureController` observes `.warning`/`.critical` and Live Mode entry to purge `ArtCache` (`64 MB`), `RowTextCache` (`2,000/800`), `TrackCellPool`/`PLTreeCellPool` (`40/24`), registered trim handlers, SQLite `PRAGMA shrink_memory` (`db.trim_memory`), and idle HTDemucs models (`unload_if_idle`, never cancelling active separations). `LightModel.firstLitCache` clears on both `updateShow` and `refreshShows`. `LibraryStore.likeRequests` and `likeRequestSeq` remove completed entries. SQLite uses `cache_size = -8000`. `Keeper` caps `mlock` at `min(ram / 8, 1 GiB)` and `60 s` paused residency. `allin1` caps parallel folds at `2` and budget at `min(ram / 10, 1 GiB)`.
- **G6 Bounded Main-Thread Compositor & DisplayLink Lifetime:** `RowStage` enforces a `250 ms` hard wall-clock deadline (ADR-0014), checks `isLiveHeld()`, occlusion, visibility, and veil in `begin()` and `tick()`, observes occlusion/close notifications, and stops on `viewWillMove(toWindow:)` / `viewDidHide()`. `SummitVeilSetDrainPaused` pauses veiled redraws in Live Mode and restarts draining pending layers/tickles on exit. `NSView.veiled(_:false)` unhides `v.layer?.isHidden = false` before calling `SummitVeilWalkSet(v, false)` and flushes dirty `keepsContents` views; `SummitObjC.m::veilVisibleRect` never suppresses `NS_viewVisibleRectDidChange` on unveiled screens or on undrawn/deferred layers. `KeptScreensHost.away(_:)` checks `softHide`. `ShellView.queueAhead()` defers prebuilding while `LiveActivityGate.shared.isActive` without marking screens prebuilt.
- **G7 Deterministic Input, Selection, Focus & Watchdog Hygiene:** `RuntimeWatchdog` deduplicates identical display topologies off-main, applies `±128 MB` memory hysteresis, and suppresses real log-file writes under XCTest. Custom views return early from `viewDidChangeBackingProperties()` when `(backingScaleFactor, colorSpace)` is unchanged.
- **G8 Verifiable Contract & Green Baseline Suite:** `cargo test`, `swift test --skip UIQA`, targeted UIQA tests, `scripts/contract-check-test.sh`, and `scripts/contract-check.sh --diff 5e3f36ad` all pass with zero failures.

- **G9 Wave 3 Hardening (ADR-0015):** Codec headers and gaps are capped (`15 min @ 48 kHz` pre-alloc, `768M` sample / `3 GiB` ceiling, `try_reserve`), `MAX_CONCURRENT_DECODES = 4` (with `resample_stereo_parallel_cancel` and `waveform_cancel` capped at 2 workers each, max 4 total), `output_buffer_channels()` bounds-checks `m_number_buffers`, `within_guarded` limits `perform-output-ask` to 1 in-flight thread with `500 ms -> 5 s` backoff and preserves live streams on `repick` timeout, `IOHIDDevice::drop` unregisters and unschedules before freeing `_ctx`, `analysis.pause` is owner-refcounted (`"live"` vs `"playing"`), `perform_track_db_only` drops the SQLite reader lock before `std::fs::metadata`, `slim_status_json` and `xdjaz_state_filtered` (`pe_xdjaz_state_json_v2`) cut steady-state JSON churn when telemetry is closed, `summit-dmx-reaper` performs DMX teardown/blackout and retired `PreparedShow` drops off RT with wait-free `blackout_pending` flags and `poll(POLLOUT, 50 ms)` serial writes, `VizRenderer` and `MapEngine` use bounded non-blocking `inflight` waits, `summit_ml::models::unload_all()` runs on `db.trim_memory`, stems cap at `<= 4 GB` peak, `RuntimeWatchdog` isolates `cgQueue` from `ioQueue` and suppresses default log writes under Swift Testing, `SummitUndoManager` caps undo depth (`30`/`15`), `SVPQueue` honors pending crash-recovery Live Mode, and `SummitObjC` pauses `drainAfter` and safely reads `_view`.

## Fitness Test
- `cargo test --manifest-path perform/Cargo.toml -p perform_engine -p summit_core -p perform_lighting -p perform_stems -p perform_ml`
- `SUMMIT_PERFORM_OUTPUT=null SUMMIT_PERFORM_VOLUME=0 swift test --package-path mac --scratch-path mac/.build-bugfix --skip UIQA`
- `scripts/contract-check-test.sh && scripts/contract-check.sh --diff 5e3f36ad`
