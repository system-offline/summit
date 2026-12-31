---
name: summit-live-build
description: >-
  Use this skill whenever shipping an untested live build of Summit to
  ~/Documents/Summit Live via ~/summit-wt/.bin/live so the user can immediately
  try the latest changes before a full release train.
---

# Summit Always-Live Build

The user wants an always-current live build in `~/Documents/Summit Live/` as soon as a change builds, so fixes never wait behind a full release train.

## Rules

1. **No tests for live builds.** The user's explicit rule: *"don't test the live versions, only test releases."* Do not run test suites before invoking `.bin/live`.
2. **Always state plainly in chat that the live build is untested.**
3. **Never hold back an urgent fix** for unfinished work beside it.
4. **Never overwrite `/Applications/Summit.app`** or a running copy. `.bin/live` puts each build in its own timestamped folder under `~/Documents/Summit Live/Builds/`, verifies code signing, updates the `~/Documents/Summit Live/Summit.app` symlink, prepends to `What's new.txt`, and prunes older builds (keeping the 3 newest plus any currently running).
5. **Memory reminder:** Old live builds left running accumulate memory on this 24 GB Mac — remind the user to quit older copies if they have several open.
6. **Live-audio exception:** When live audio or a connected DJ deck is active, skip `pkill` auto-relaunch and remind the user to quit older copies manually. Before investigating any subsequent live bug report, run `pgrep -fl "Summit.app/Contents/MacOS/Summit"` (with `BypassSandbox: true`) to confirm which build version is actually running. Whenever auto-relaunch is skipped, explicitly report the running PID and build number alongside the newly built version (`.bin/live` prints stale running instances automatically).

## Steps

Run `.bin/live`, `~/Documents/Summit Live/` reads, and `pgrep`/`pkill`/`open`/`osascript` with `BypassSandbox: true` (sandboxed `pgrep` fails with `sysmond service not found` and sandboxed reads of `~/Documents/Summit Live/` fail with `Operation not permitted`).

1. Confirm the target worktree has **no uncommitted tracked changes** (`.bin/live` aborts if dirty):
   ```sh
   git -C "<worktree>" status --porcelain --untracked-files=no
   ```
2. Run `.bin/live` (note: writing into `~/Documents/Summit Live` requires access outside the default workspace sandbox, so run with `BypassSandbox: true` if sandboxed execution reports `Operation not permitted`):
   ```sh
   ~/summit-wt/.bin/live "<worktree>" "<short one-line summary of what's new>"
   ```
   Wait for completion; `.bin/live` prints:
   `live: 0.2.<N> (<sha>) in ~/Documents/Summit Live/Builds/...`
3. Report concisely to the user:
   - Build number (`0.2.<N>`) and short commit SHA
   - Path: `~/Documents/Summit Live/Summit.app`
   - Currently running Summit PID and build number if auto-relaunch was skipped (to prevent silent version skew)
   - Explicit note: **Untested live build**
   - Bullet list of **what to try**
   - Update `HANDOFF.md` Part 1 with the newest live build number if relevant.
