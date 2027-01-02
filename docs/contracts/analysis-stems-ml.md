# Analysis, Stems & ML

## Scope
- `perform/analysis/`
- `perform/stems/`
- `perform/ml/`
- `perform/core/src/jobs.rs`
- `mac/Sources/Summit/Perform/PerformBackgroundHold.swift`
- `mac/Sources/Summit/Perform/PerformStems.swift`
- `mac/Sources/Summit/Perform/StemsQueue.swift`

## Inputs
- Queued library analysis jobs (BPM, beatgrid, key, waveform, loudness, sections, vocals, accents, cues) and ML embedding / index tasks.
- Batch and on-demand deck stem-separation requests (`htdemucs.safetensors` via `perform_stems::native::Model`).
- `PerformBackgroundHold.playbackChanged(anyPlaying:)` transitions from `PerformModel`, Live-mode pause signals, and `NSApplication.willTerminateNotification`.

## Outputs
- Persisted analysis artifacts in Summit's database, separated stem caches, and ML vectors/indexes.
- `analysis.pause` RPCs (`{"on": true|false, "reason": "playing"|"quit"}`) to `core.analysis.set_paused`.
- `Stems.setHeld(Bool)` calls pausing background stem separation while allowing explicit deck Prepare-stems jobs to run.
- `ProcessInfo.beginActivity` display-sleep assertion (`[.userInitiated, .idleDisplaySleepDisabled]`) while a deck plays.

## Threading
- Audio threads remain real-time and never wait on analysis, ML, or stem workers.
- Because `pthread_create` on macOS defaults to `QOS_CLASS_DEFAULT` (`0x15`) rather than inheriting parent QoS, `perform/analysis/src/qos.rs`, `perform/ml/src/qos.rs`, and `perform/stems/src/qos.rs` explicitly set every worker/ONNX/MLX thread to `QOS_CLASS_UTILITY` (`0x11`) for background work or `QOS_CLASS_USER_INITIATED` (`0x19`) for deck-awaited / vibe-search text work.
- `PerformBackgroundHold` runs on `@MainActor` and dispatches `analysis.pause` via `Task.detached(priority: .userInitiated)`.

## Latency Class
- `background` (must yield to active playback and never starve the audio work-group or main UI thread).
- Pause-on-play hold, `20` s resume delay, quit guard, and RAM footprint bounds are documented in `ADR-0012`.

## Invariants
- Whenever any deck plays, `PerformBackgroundHold` immediately pauses background analysis (`analysis.pause` with `"reason": "playing"`) and background stems (`Stems.setHeld(true)`) (`ADR-0012`).
- When the hold clears after `resumeAfter` (`20` s) of silence and `LiveMode.shared.isOn` is `false`, `PerformBackgroundHold` updates `LiveActivityGate.shared.setPlaybackHeld(false)`, which triggers deferred SQLite backups and prewarm safely (`ADR-0013`).
- After the last deck stops, background work resumes only after `resumeAfter` (`20` s) of silence so cueing and track previews do not thrash workers (`ADR-0012`).
- Cancelled analysis jobs return cleanly to the queue rather than marking tracks failed (`perform/core/src/jobs.rs`).
- On macOS quit, `installQuitGuard()` registers `ProcessExit.wait = quitGuardWait` and `ProcessExit.leaveOnExit()` inside `willTerminateNotification` (after ONNX/MLX static destructors register) and waits at most `1.5` s before `_exit`, preventing `onnx::TypeProto` segfaults (`ADR-0012`).
- Working memory stays bounded for 24 GB Mac headroom: `perform/ml/tests/memory.rs` asserts `ri_phys_footprint` growth stays `< +120 MB` for `allin1` and `< +400 MB` for `htdemucs` across repeated runs (`ADR-0012`).
- Audio files in the user's library are opened strictly read-only.
- Analysis workers apply macOS `IOPOL_THROTTLE` disk I/O policy, `Queue::run_now` returns `Ok(false)` while paused and honors `cancel_current`, `stems::Service::set_paused(true)`/`set_held(true)` cancel active batch (non-on-demand) jobs immediately, `unload_model()` releases idle HTDemucs weights, and `allin1::parallel_for` caps concurrency at `2` folds within `min(ram / 10, 1 GiB)` (`ADR-0014`).
- `analysis.pause` uses owner-keyed refcounting (`"live"` vs `"playing"`), `longest_frames(ram)` caps stems at `<= 4 GB` peak (`ram.min(24 << 30) / 6 / 80`), `PerformStems` skips `autoPrepare` during Live Mode, `StemsQueue.loadMap()` runs off `@MainActor`, and `summit_ml::models::unload_all()` runs on `db.trim_memory` (`ADR-0015`).

## Fitness Test
- `cargo test --profile fasttest -p perform_stems --test background_cadence -- --nocapture`
- `cargo test --offline -p perform_ml --test memory`
- `footprint <pid>` live process check during sustained analysis + playback
- `scripts/contract-check.sh`
