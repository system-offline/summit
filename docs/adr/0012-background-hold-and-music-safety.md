# ADR-0012: Background playback hold, 24 GB RAM awareness, and read-only music safety

## Status
Accepted (2026-12-29, Phase 2 contract audit)

## Context
Background workloads (analysis, ML embeddings, GPU/CPU stem separation, USB export, device sync) share CPU cores, unified RAM, and disk I/O with live DJ playback. Three failure modes drove explicit structural rules:
1. Unheld analysis and stem separation competed with real-time audio callbacks and main-thread UI; quitting mid-ONNX-init crashed in static destructors (`Summit-2026-12-18-025845`).
2. ML/stem runtimes retained working buffers across songs, growing process footprint to 12 GB in 90 minutes and 24 GB overnight.
3. Export, sync, and wipe flows operate near user music collections (`~/Music`, watched folders, rekordbox sticks) where any accidental write or delete is unrecoverable.

## Decision
1. **PerformBackgroundHold pause-on-play with 20 s resume delay.** When any deck plays, `PerformBackgroundHold` immediately sends `analysis.pause` (`{"on": true, "reason": "playing"}`), sets `Stems.setHeld(true)` (leaving explicit deck Prepare-stems enabled), and takes a `ProcessInfo` `.idleDisplaySleepDisabled` assertion. After the last deck stops, resumption waits `resumeAfter = 20` s so cueing and track previews do not thrash workers. On quit, `installQuitGuard()` registers `ProcessExit.wait = quitGuardWait` (`1.5` s cap) and `ProcessExit.leaveOnExit()` (`_exit`) inside `willTerminateNotification` so static destructors never run under active ONNX/MLX threads.
2. **Explicit QoS and 24 GB Mac RAM bounds.** Worker threads across `perform/analysis/src/qos.rs`, `perform/ml/src/qos.rs`, and `perform/stems/src/qos.rs` explicitly set `QOS_CLASS_UTILITY` (`0x11`) for batch work or `QOS_CLASS_USER_INITIATED` (`0x19`) for deck-awaited / vibe-search text queries. `perform/ml/tests/memory.rs` gates model retention via `proc_pid_rusage` (`ri_phys_footprint`): `< +120 MB` retained for `allin1` and `< +400 MB` retained for `htdemucs`.
3. **Read-only music-file invariants (`keepout.rs` / `own.rs`).** Every export, sync, and wipe opens its destination through `keepout::Target::open` and computes write/delete paths through `Target::path`. `keepout::Protected` blocks watched folders (including switched-off ones), `~/Music`, caller-supplied library folders, and historically remembered library drives/folders (`library_folders_seen`), matched by symlink-resolved folded path, `(dev, ino)`, and macOS `getattrlist` `volume_id`. Unreadable `library_folders_seen` fails closed. `perform/export/src/own.rs` (`Own`) writes drafts to `PIONEER/SUMMIT/tmp`, journals marks (`size:sha1`, full up to 8 MB or 16×32 KB pieces) in `PIONEER/SUMMIT/journal.txt`, moves into empty slots with `renamex_np(..., RENAME_EXCL)` (plus `over_a_placeholder` fallback for FAT/exFAT), and refuses to overwrite or delete `Disk::Foreign` files.

## Rejected Alternatives
- **Resume background analysis immediately when playback pauses.** Rejected because cueing, nudging, and previewing stop and restart decks constantly, thrashing ONNX/MLX workers and starving the next beat drop.
- **Rely on `pthread_create` inheriting QoS on macOS.** Rejected because macOS starts new pthreads at `QOS_CLASS_DEFAULT` (`0x15`), directly competing with UI work.
- **Path-string prefix checks or trusting manifest filenames without content hashes.** Rejected because symlinks, case/accent differences, remounted drives, and user/rekordbox edits defeat naive path checks.
- **Let `exit()` run C++ static destructors after `analysis.pause`.** Rejected because non-queue model threads (`ml.warm`, vibe search, sections) can still be building ONNX sessions after the 1.5 s wait.

## Consequences
- **Pros.** Live sets get uninterrupted CPU, GPU, and display wakefulness; sustained sessions stay well inside a 24 GB Mac RAM envelope; quit no longer crashes inside `onnx::TypeProto` destructors; user music libraries and non-Summit USB files remain structurally untouchable.
- **Cons.** Background analysis waits `20` s after playback stops before resuming. `footprint` verification adds an explicit memory regression check, and `own.rs` requires extra hashing and journal I/O on USB exports.
