---
name: summit-worktree-agent
description: >-
  Use this skill when delegating a multi-file Summit feature, fix, or audit to a
  subagent in an isolated git worktree under ~/summit-wt/<name>, or when setting
  up a worktree with cloned build caches and reviewing a worker's diff and
  screenshots before tagging ready/<name>.
---

# Summit Worktree & Subagent Delegation

Agents never edit `~/summit` (`main`) directly. Bigger work (more than 1–2 files) runs in a dedicated worktree under `~/summit-wt/<name>` on branch `agent/<name>`, time-boxed to **30–45 minutes** ("ship the core, list leftovers").

## 1. Create a Worktree (from `origin/main`)

Before creating a worktree, check for uncommitted skill or rule edits in `~/summit` so branching from `origin/main` does not silently drop verification gates (`~/summit-wt/.bin/new-wt` enforces this check automatically):

```sh
git -C "$HOME/summit" status --short .agents/ AGENTS.md
```

Before spawning a write subagent, prepare its worktree and clone-copy the build caches (fast APFS CoW clones from `~/summit`):

```sh
NAME="<short-kebab-name>"
WT="$HOME/summit-wt/$NAME"
git -C "$HOME/summit" fetch origin main
git -C "$HOME/summit" worktree add -b "agent/$NAME" "$WT" origin/main
cp -cR "$HOME/summit/mac/Engine/lib" "$WT/mac/Engine/" 2>/dev/null || true
cp -cR "$HOME/summit/perform/target" "$WT/perform/target" 2>/dev/null || true
ln -sfn "$HOME/summit/perform/target-mlx" "$WT/perform/target-mlx"
```

Keep concurrency low (few agents at once on this 24 GB Mac). Check `uptime` and memory pressure before launching multiple workers.

## 2. Briefing a Subagent

Use `invoke_subagent` with `TypeName: "self"` for implementation work (or `TypeName: "research"` for read-only audits — no worktree needed for read-only audits).

A subagent knows **only** what its prompt/brief says (plus `AGENTS.md`). Every brief MUST include:

1. **User's exact request** (quote their own words where relevant).
2. **Already-established facts** (exact file paths, functions, measured numbers, prior decisions) so the agent does not redo discovery.
3. **Exact scope & deliverables** (narrow scope; what is in scope vs out of scope).
4. **Applicable rules** from `AGENTS.md` (UI-first, no cards, English-only, 1512×982 then 1512×945, AppKit+Metal hot UI, hard data/audio safety rules: `SUMMIT_PERFORM_OUTPUT=null SUMMIT_PERFORM_VOLUME=0`, Music read-only, rekordbox export-only, scratch DB via `SUMMIT_CORE_DB`).
5. **Build & test constraints:**
   - Work ONLY inside `~/summit-wt/<name>`.
   - Wrap EVERY `cargo`, `swift`, `build-engine.sh`, and `uiqa.sh` command in `~/summit-wt/.bin/heavy <command>`.
   - Use `--scratch-path .build-<name>` for Swift builds/tests.
   - Run **targeted tests only** from `<worktree>/perform` or with `--manifest-path <worktree>/perform/Cargo.toml` (`cargo test --manifest-path <worktree>/perform/Cargo.toml --profile fasttest -p <crate>`, `swift test --filter ...`, `scripts/uiqa.sh --filter ...`). Pass `--optimized` (`SUMMIT_UIQA_OPT=1`) for latency-sensitive UIQA gates, and ensure AppKit targets expose `.uiAnchor(...)` identifiers. Never run the full workspace or full UIQA suite.
   - **Do NOT run `.bin/live` or `.bin/train`** (coordinator only).
6. **Visual verification (for any UI change):**
   - Capture screenshots with `mac/scripts/snap.sh` (or test env shot vars) at 1512×982 and 1512×945, **inspect them with `read_file`**, and copy any user-facing screenshots to `~/Documents/Summit <Topic>/` (note: writing to `~/Documents/` or `git push` may require `BypassSandbox: true`).
7. **Hard time box:** 30–45 minutes. Ship the core cleanly and list leftovers.
8. **Finish steps:**
   - Merge `origin/main` into `agent/<name>` and resolve any conflicts.
   - Commit with a descriptive message ending `Co-Authored-By: Antigravity <noreply@google.com>`.
   - Push `agent/<name>` to `origin`.
   - Tag ready only if built and targeted tests passed: `ready/<name>` is strictly a tag (never create a `ready/<name>` branch). Run `git tag -f ready/<name>` and push explicitly with `git push --force origin refs/tags/ready/<name>` (do **not** tag unfinished WIP branches).
9. **Required report format:**
   - What shipped (files & commit SHA)
   - Measured numbers (before/after, CPU/memory/latency if applicable)
   - Each test command run + exact pass/fail result
   - What was **not** verified
   - Leftovers & decisions for the user

## 3. Coordinator Verification Before Reporting

Never relay subagent claims unchecked:

1. Inspect the diff shape: `git -C "$WT" log -n 3 --stat` and `git -C "$WT" show --stat HEAD`.
2. Verify any UI change by reading at least one screenshot yourself with `read_file`.
3. Check for `CHANGELOG.md` heading collisions if multiple branches are targeting the same release number.
4. Confirm `git tag -l 'ready/*'` matches only branches ready for the train and that no local `refs/heads/ready/*` branch collides with a tag (`git show-ref ready/<name>`).
5. Update `HANDOFF.md` Part 1 if the item stays in flight; summarize outcome-first to the user (what changed, what was verified & how, what was not verified).
