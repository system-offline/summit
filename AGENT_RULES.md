# Rules for agents working on Summit (binding)

Read with `CLAUDE.md` (iTunes/music files read-only; rekordbox only via `summit.rbguard`; never write rekordbox stars/colour) and
`VISION.md`.

- **Data:**
  - The music library is read-only.
  - Never write `~/summit/data/summit.db`.
  - Never test against the live service on port 8766, and never restart or reload it.
  - Test with copies in the scratchpad (`/private/tmp/claude-501/s/597899920548/scratchpad/<you>/`) and your own test-server port.
- **Hardware:**
  - Never send DMX to real fixtures or the Control One, and never send firmware/DFU/settings/flash commands to any device.
  - Lighting tests output Art-Net to localhost only. Hardware tests happen only when the coordinator relays the user's OK.
- **Shared build:**
  - Keep `cargo test --workspace` (in `perform/`) and `swift build` (in `mac/`) green at every step. Create a file before declaring a module or hooking a view.
  - Use your own build dir (`mac/.build-<you>`).
  - Prefix new Swift types to avoid clashes.
- **Ownership:**
  - Stay in your own folders. For shared files (Shell, Router, Sidebar, AppModel, engine `lib.rs`/`state.rs`, ffi header), make small, delimited edits and list them in your report.
  - Don't touch files in the pre-existing-WIP list (`scratchpad/preexisting-changes.txt`).
- **Product rules:**
  - UI first: every feature has an app trigger, progress, and a "why"/inspect view.
  - No card-like panels: use hairlines, flat controls and EN/JA strings via `L()`.
  - Intuitive, no manual: drag & drop, click-to-seek, teaching empty states, undo.
  - Lighting is Mac-only and zero-cost when off.
  - The phone is playback only.
- **Process:**
  - Don't commit; the coordinator commits.
  - Stop any process you start.
  - Report what's verified vs. assumed, with evidence (tests, measurements, screenshots you looked at).

## Worktrees (from 2026-12-18 03:00, user's decision)
- Each agent works ONLY in its own worktree, `~/summit-wt/<name>`, on branch `agent/<name>`. Don't edit files in `~/summit` (main) any more.
- Commit to your own branch often, in small green commits: Rust builds and Swift builds pass in your worktree. This replaces "agents don't commit". Never commit to main, never push, never merge, never rebase other branches; the coordinator merges `agent/*` into main and pushes.
- To pick up others' work, the coordinator tells you when main has moved. Then run `git merge main` in your worktree and resolve any conflicts in your own files.
- Build in your worktree: `mac/scripts/build-engine.sh`, then `swift build` in `mac/`, and cargo in `perform/` (its `target/` is a clone-copied cache).
- Absolute data paths are unchanged (`~/summit/data`, `~/summit/models`, scratch dirs). Every data safety rule still applies.

## Resources (user request, 2026-12-18: be resource conscious; the Mac has 24 GB RAM)
- Run EVERY cargo build/test, swift build/test, bundle.sh and build-engine.sh through `~/summit-wt/.bin/heavy <command>`. It allows 3 heavy jobs machine-wide and sets CARGO_BUILD_JOBS=4.
- Build only the crates you need: `cargo test -p <crate>`, not `--workspace`, except a final check before you report.
- Python and numeric work: at most 4 worker processes; no background jobs left running; kill what you start.
- Don't create new big target or cache directories inside ~/summit. Use your worktree's `perform/target`. Delete scratch audio and renders you no longer need.

## Release train (from 2026-12-18 03:50, user request: share builds, stop starving teams)
- **You test only your own piece:** `heavy cargo test -p <your crates>` (debug, incremental) and, if you touched Swift, `heavy swift build` in your worktree. Do NOT run `--workspace` tests, `swift test` for everything, the UI tests or `bundle.sh` yourself. The train does those once for everyone.
- **When a commit is ready to ship,** tag it in your worktree: `git tag -f ready/<name>` (name = your worktree name). Then keep working; later commits are picked up when you re-tag.
- **The coordinator runs the train** (`~/summit-wt/.bin/train --ship`) roughly every 45 min, or when several teams are ready. It merges all `ready/*` tags into a fresh integration tree, runs the full Rust tests, Swift build and tests, and the UI tests once, then on green updates main, pushes, and builds one app bundle for the user.
- **If the train goes red because of your branch,** you'll be told the failing test. Fix it, then re-tag. If your merge conflicts, you're skipped: run `git merge main`, resolve, and re-tag.
- **After a train ships,** run `git merge main` at your next convenient point, so everyone stays close to main and merges stay small.
- `heavy` is now a fair first-come-first-served queue (3 slots); the train gets priority.
