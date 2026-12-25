---
name: summit-release-train
description: >-
  Use this skill when the user explicitly says to ship a numbered Summit release
  via ~/summit-wt/.bin/train --ship, including pre-flight checks, holding agents
  with .release-hold, diagnosing red trains, updating CHANGELOG.md, cleaning up
  remote ready/* tags, and posting the required ASCII-art release banner.
---

# Summit Release Train

Only run the release train when the user asks to ship. The train integrates chosen `ready/<name>` tags into `~/summit-wt/_train`, runs the full Rust + Swift + UIQA + timing verification once (~45 minutes), and on green fast-forwards `main`, pushes to `origin/main`, removes local tags, and bundles `~/summit/mac/build/Summit.app`.

## 1. Pre-Flight Checklist

1. **Confirm chosen tags:** Check `git -C ~/summit tag -l 'ready/*'` and verify which tags belong in `SUMMIT_TRAIN_TAGS` (space-separated names without `ready/`, e.g. `SUMMIT_TRAIN_TAGS="sync-tempo"`).
2. **Check `CHANGELOG.md` conflicts:** If two or more branches add the same `## Release N · YYYY-MM-DD · ...` heading, resolve the conflict by hand before starting the train (otherwise the train skips the second branch). Ensure no placeholder SHAs remain.
3. **Check machine load & display state:**
   - Run `uptime` — load average above ~8 causes timing suites (`ZeroLagProofTests`, audio budgets) to fail spuriously. Stop or pause other heavy work first.
   - The Mac must be **awake and unlocked** for the UI and timing suites.
   - Remember: macOS may prompt once for Media & Apple Music access the first time a new host app runs `.bin/train`; watch for `WAITING: click Allow...` in the output.
4. **Do not make doc commits to `main` while the train is running**, or the final merge step may conflict.

## 2. Launch the Train with `.release-hold`

`heavy` only holds other agents back when `~/summit-wt/.release-hold` contains a **live PID** (an empty file does nothing). Always launch the train with:

```sh
sh -c 'echo $$ > "$HOME/summit-wt/.release-hold"; SUMMIT_TRAIN_TAGS="<tag1 tag2>" exec "$HOME/summit-wt/.bin/train" --ship'
```

- Because `.bin/train` reads `~/Music/Music/Media.localized`, pushes to `origin/main`, and runs UI/timing suites, run it with `BypassSandbox: true` if sandboxed execution blocks those operations.
- Run it in the background (`WaitMsBeforeAsync: 5000`, `NotificationTimeoutSeconds: 3600`) and wait for notification — do not poll in a loop.
- Note: Background jobs die if the session ends. After any restart, check `~/summit-wt/_train.log`, `git -C ~/summit status`, and `git -C ~/summit tag -l 'ready/*'` before assuming anything finished.

## 3. Diagnosing a Red Train

1. Inspect failures first — a red train is often a real bug:
   ```sh
   grep -a '✘ Test' ~/summit-wt/_train.log
   tail -n 80 ~/summit-wt/_train.log
   ```
   *(Tests marked `recorded a known issue` do not fail the run even though they contain `✘`.)*
2. Check `uptime` before blaming code for timing suite failures.
3. For pixel-sampling test failures after UI drawing changes, save the test screenshot and measure before deciding whether the test or code is wrong.
4. **Timing-only re-run fast path (test-file-only fixes):** If a full run passed app tests + UI batch and only a timing test failed, and the fix touched **only that test file** (never after a source change), you may write the new tree hash into `~/summit-wt/.train-ui-green` (`git -C ~/summit-wt/_train rev-parse 'HEAD^{tree}' > ~/summit-wt/.train-ui-green`) to re-run just the timing suites (~12 min). Tell the user whenever you do this.
5. Known-flaky bypasses (only when justified and reported to the user): `SUMMIT_UIQA_SKIP` / `SUMMIT_TRAIN_SKIP`.

## 4. Post-Ship Steps (On GREEN)

1. **Clean up `.release-hold`** if still present: `rm -f ~/summit-wt/.release-hold`.
2. **Delete shipped `ready/*` tags on `origin`** too (otherwise future `git fetch` restores them locally):
   ```sh
   git -C ~/summit push origin :refs/tags/ready/<name>
   ```
3. **Verify `CHANGELOG.md`** on `main` has the `## Release N · YYYY-MM-DD · <sha>` section with top-level bullets (newest first; shown in Help › What's New). Update & push if needed.
4. **Update `HANDOFF.md` Part 1:** Delete shipped items and update the `main` release state.
5. **Post the mandatory big ASCII-art release banner** at the very top of your chat reply!
   - Include: big ASCII-art `"NEW BUILD"` / `"RELEASE N"` banner, release number & commit SHA, app path (`~/summit/mac/build/Summit.app`), and a concise **"What to try"** list (plus anything unverified).
   - Only post this banner for an actual shipped release bundle the user can open, never for red trains or merges without a bundle.
