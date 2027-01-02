# Sync, Export & Recording

## Scope
- `perform/export/`
- `perform/server/`
- `perform/core/src/keepout.rs`
- `mac/Sources/Summit/Sync/`
- `mac/Sources/Summit/Export/`
- `mac/Sources/Summit/Recording/`

## Inputs
- USB / OneLibrary / rekordbox XML export plans and targets (`ExpModel`), LAN / mobile / Garmin / MTP device sync requests (`SyncModel`, `devsync.rs`), and live set recording / crash-recovery state (`RecModel`, `LiveSafety`, `SessionGuard`, `SummitSetStore`).
- Read-only source audio paths and database records for watched library folders, tracks, grids, cues, and playlists.

## Outputs
- Exported USB layouts (`PIONEER/SUMMIT/journal.txt`, `PIONEER/SUMMIT/tmp`, `ANLZ0000.{DAT,EXT,2EX}`, `export.pdb`, `exportExt.pdb`, `exportLibrary.db`), XML exports, and device-synced copies written solely through `keepout::Target`.
- Recorded set files and session recovery snapshots stored under Summit-owned app data directories.

## Threading
- File export, hashing, transcoding, HTTP/LAN sync, and recording I/O run off the main thread (`Task.detached` / worker threads / `perform/server`).
- `SyncModel`, `ExpModel`, `RecModel`, `LiveSafety`, and `SessionGuard` coordinate UI state on `@MainActor`.
- `RecModel` uses a periodic UI meter/status `Timer` plus a `3` s record-arm disarm `Timer`; `SummitSetStore.save` uses `.utility` async writes (or bounded synchronous wait during quit).

## Latency Class
- `background` (must yield to live performance and enforce strict read-only music-library isolation).
- Safety invariants and ownership proofs are documented in `ADR-0012`.

## Invariants
- Music library folders are strictly read-only: every export, device sync, and wipe opens its destination via `keepout::Target::open(root, protected)` and derives every created, replaced, or deleted path via `Target::path` (`ADR-0012`).
- `keepout::Protected` refuses watched music folders (including disabled ones), `~/Music`, caller-supplied library roots, and historically remembered library folders/drives persisted in `library_folders_seen` via `keepout::remember` (`ADR-0012`).
- Protected-path checks compare both normalized symlink-resolved paths (case/accent folded) and file identity `(dev, ino)` plus macOS `getattrlist` `volume_id`, so alternate spellings, symlinks, or remounted drives cannot bypass the block.
- Unreadable `library_folders_seen` settings fail closed and refuse all writes until readable.
- On USB sticks, `perform/export/src/own.rs` (`Own`) replaces or deletes only files whose `mark` (size + SHA-1, full file up to 8 MB or 16×32 KB pieces above) matches the journal (`PIONEER/SUMMIT/journal.txt`) or manifest (`Disk::Mine`), or legacy v1 entries (`Disk::Likely`, replace-only, never delete). Any `Disk::Foreign` file (user music, rekordbox/player writes, symlinks) is left untouched (`ADR-0012`).
- New files stage under `PIONEER/SUMMIT/tmp` and move into empty targets via `renamex_np(..., RENAME_EXCL)` with an `O_CREAT|O_EXCL` placeholder fallback (`over_a_placeholder`) for FAT/exFAT (`ADR-0012`).
- `LiveMode.set(_:)` publishes transitions to `LiveActivityGate.shared` so deferred backups, video renders, and idle prewarm share one live-set gate (`ADR-0013`).
- Entering Live Mode triggers `MemoryPressureController.shared.trim(reason: "live-mode-enter")`, pauses `SummitVeilDrainPaused`, and does not restart deferred backups on short `20 s` deck pauses. `SessionGuard.write(_:)` executes atomic session writes on a serial `.utility` queue off `@MainActor` (`ADR-0014`).
- `SessionGuard.hasPendingLiveModeRestore` prevents `SVPQueue` from starting video renders during crash-recovery Live Mode restoration (`ADR-0015`).

## Fitness Test
- `cargo test --offline -p summit_core -p summit_server -p perform_export`
- `scripts/contract-check.sh`
