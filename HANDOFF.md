# Summit handoff: open work and onboarding

Written 2026-12-25 by the coordinating session, for whoever coordinates next (a new set of agents, possibly a
different harness). Part 1 is the placeholder for work in flight. Part 2 is everything a newcomer needs that is not
already in the repo. Update Part 1 whenever its state changes; delete an item when it ships.

Read in this order: this file, `CLAUDE.md` (hard data rules), `VISION.md`, `mac/ARCHITECTURE.md`, `mac/TESTING.md`,
`~/summit-wt/PERF-BRIEF.md`. `AGENT_RULES.md` is partly out of date (see 2.9).

---

## Part 1. Open work (placeholder)

**All work was stopped on 2026-12-25 at the user's request** ("stop the work including the release work"): the user is
moving off the previous harness. Nothing is running: no agents, no builds, no release train. Nothing below may be
released, and no new work started, until the user asks. Every item is as its section says; nothing else is pending.

State of `main`: Release 40 shipped (`90ad0e78`), plus one test-only commit (`aed31066`,
`perform/engine/tests/sync_nudge.rs`) and this file. Only `ready/sync-tempo` exists as a release tag. Newest live build: 1446 (the sync branch below).

Untracked files in `~/summit` that predate this session and were left alone: `android/.../data/CardSync.kt`, `src/`,
`tests/`. Ask the user before committing or deleting them.

### 1.1 Tempo-only sync: built, waiting for the user's go to release
- Branch `agent/sync-tempo`, tag `ready/sync-tempo` (`9f4babc8`), worktree `~/summit-wt/sync-tempo`. In live build 1446.
- User's decision: SYNC matches tempo only and never moves the track (no phase/bar alignment, no jump on SYNC, start,
  cue, hot cue, seek, or after the jog; nudges with the jog's edge or top plate stay; nudging the master moves it
  against synced decks). Old behavior kept as an option: Settings › Perform screen › "Sync matches" (Tempo only is
  the default; Tempo and beat).
- Engine: global command `SyncPhase { on }` (`{"type":"sync_phase","on":bool}`); engine default stays tempo and beat
  so the old Rust sync tests are untouched; the app sends tempo-only. App pref key `syncBeat`.
- Verified: 32 targeted engine tests and 17 app tests. Not verified: on the real DDJ-FLX10 / XDJ-AZ; dynamic-grid
  tracks in tempo-only mode; SYNC tooltip refresh after changing the setting; the full release run.
- Leftovers: `SyncPhase` is not in the `live_set` fuzz rig; loops on a synced deck roll free (not in the changelog);
  on the XDJ-AZ moving the tempo fader on a synced deck still turns sync off; no quick toggle on Perform or controller.
- Next: the user tries build 1446 on the FLX10. Only when they say ship: train it as Release 41
  (`SUMMIT_TRAIN_TAGS=sync-tempo`). Its changelog heading reads `## Release 41 · 2026-12-25 · aed31066`.

### 1.2 True DJ EQ: STOPPED UNFINISHED (never built, never tested, never heard)
- Branch `agent/dj-eq` (pushed), head `aa247022`, one commit marked WIP on top of `aed31066`; worktree
  `~/summit-wt/dj-eq`. No `ready/dj-eq` tag, on purpose: it must not be picked up by a train.
- Why: the user found the EQ "very very responsive ... turning even a small amount basically drops the whole signal".
  Cause: EQ mode was an isolator with a −26 dB floor (three full bands, LR4 crossovers at 220 Hz and 2.8 kHz in
  `perform/engine/src/dsp.rs`), so a small turn of MID took that much off everything from 220 Hz to 2.8 kHz.
- User's decision: "make this a true DJ eq and have it be the default mode". Brief: low shelf / mid bell / high shelf
  in the style of Pioneer DJM mixers, −26 dB to +6 dB, EQ mode stays the app default; isolator mode keeps today's
  full-band split with full kill, untouched.
- What the WIP commit contains (the agent was stopped as it began "the Rust implementation", so treat every line as
  a draft): `dsp::DjEq` (three TPT state-variable filters: low shelf with its half-way point at 180 Hz, bell at 1 kHz
  with Q 0.7, high shelf at 5 kHz, 12 dB/oct shelves) and `dj_eq()` in `perform/engine/src/dsp.rs`; edits to
  `deck.rs`, `tests/mixer.rs`, `AudioOutputModel.swift`, `Strings+Perform.swift`, `perform/DESIGN.md`; a drafted test
  file `perform/engine/tests/dj_eq.rs` (291 lines); a changelog line under `## Release 41 · 2026-12-25 · SHA` (the
  `SHA` is a literal placeholder).
- Open design point: the brief said 70 Hz / 1 kHz / 13 kHz (the DJM spec-sheet frequencies). The agent chose 180 Hz
  and 5 kHz as the shelves' half-way points, and its code comment claims that this measures −24 dB at 70 Hz and at
  13 kHz with everything fully cut. Those "measured" figures in the comments and in `DESIGN.md` were written before
  any test ran: verify them, do not quote them.
- To resume: read the diff (`git show aa247022`), build it (`cargo test -p perform_engine --test dj_eq`, through
  `heavy`), finish what the original brief asked for (response table old vs new, the "small turn" comparison, click
  and mode-switch tests, CPU before/after, isolator unchanged), then a live build for the user to listen to. The
  full original brief is in the previous session's record; its requirements are the bullet list above plus 2.7.

### 1.3 Audit of audio vs DJ standards: STOPPED, NO RESULTS
- User's request: "check for other cases where our audio processing differs from 'dj standards'" (reference: Pioneer
  DJM mixers and rekordbox Performance mode, since the user's hands know the DDJ-FLX10).
- The read-only agent was stopped about 20 minutes in, before it wrote any findings. Nothing was saved and
  `perform/DJ_STANDARDS_AUDIT.md` does not exist. The audit has to be run again from the start.
- Scope to give it: fader and crossfader curves; trim, headroom, limiter, auto-gain; filter and color FX (center
  dead zone, sweep ranges, resonance); beat FX (divisions, level/depth law, tails, channel select, pre/post fader);
  tempo ranges, key lock, pitch bend amounts, vinyl/jog behavior; cue, hot cue, loop and beat-jump semantics;
  headphone cue (mix law, split, tap point); metering; signal chain order; resampling and dither. Report the APP's
  defaults (they can differ from the engine's). Do not re-audit the EQ band shapes (1.2). List as deliberate, not as
  faults: tempo-only sync (1.1) and the user's sound taste (2.3). Each finding: what Summit does with file and line,
  what the standard does with a source or "not verified", severity, recommended change. No code changes.
- Known from this session, to seed it: channel fader gain is `v²` (`dsp::fader_gain`); the crossfader is dipless
  with a cosine fade over the far half (`dsp::crossfader_gains`); EQ boost is +6 dB; the engine's own default is
  isolator mode while the app's default is EQ mode.
- After it runs: show the user the ranked findings; they choose what to change.

### 1.4 Six-deck controller (research done, no decision)
- Asked: best MIDI-style (non-Pioneer) controller for the six-deck Full view, high build quality, full usability.
- Recommendation given: two Allen & Heath Xone:K3 side by side (about $249 each; 8 columns = six channel strips plus
  two utility columns; metal chassis; class-compliant MIDI with LED feedback). No jog wheels; early firmware had LED
  feedback bugs; each unit needs its own USB port. Alternatives named: Yaeltex custom, Intech Grid, Faderfox MX12,
  MIDI Fighter Twister as an add-on.
- Next, only if the user picks one: write a built-in controller map and the Full view's hardware spec (2.3 "two views").

### 1.5 Scrolling waveforms hidden (shipped in Release 40): open questions for the user
- Not yet confirmed in a real app bundle that the lanes are hidden on first launch (the default keys off the bundle;
  only tests covered it). Drag-scrub on the taller overview is untested (click-to-seek is tested).
- User said the layout was "Good to me". Unanswered small questions: trim the spare space in 2-deck rows for more list
  rows? `warmOtherLayout` still pre-warms the old row heights. The new test is not listed in `mac/TESTING.md`.
- Known issue, non-blocking: `WaveSmoothTests.playingWaveformsScrollEvenlyOnTheGlass(decks: 4)` is marked known-issue
  (2.9 % unevenness vs 2 % limit, one dropped frame). Only matters with the scrolling lanes switched on.

---

## Part 2. Onboarding

### 2.1 What Summit is
A personal, all-in-one DJ application for one user: library, analysis, performance (decks, mixer, FX, stems,
sampler), controllers, and lighting. Clients: a native Mac app (`mac/`, Swift: AppKit + Metal for everything used
during a set, SwiftUI for low-frequency screens) and an Android app (`android/`, playback only). The audio engine and
most logic are Rust crates in `perform/`, linked into the Mac app through `perform/ffi`. No Python at run time. No
Xcode: SwiftPM and Command Line Tools.

### 2.2 The user and their setup
- Plays open-format sets, mainly on a Pioneer/AlphaTheta **DDJ-FLX10**; **XDJ-AZ** must be supported equally;
  **DDJ-FLX4** is supported too. Muscle memory is rekordbox and DJM-style mixers.
- Mac: 14" MacBook Pro, 24 GB RAM, 120 Hz. Summit runs **full screen only**: test layouts at 1512×982 pt first, then
  1512×945 pt.
- Uses the app live, so performance is a requirement: design for 6+ decks; measure and budget-test latency and CPU
  before the user finds a problem. Method: `~/summit-wt/PERF-BRIEF.md`.
- Wants speed: small scoped changes, shipped often. Frustrated by agents that run for hours.
- Reads results, not process. Tell them what changed, what was verified and how, and what was not verified.

### 2.3 Standing product decisions (from the user; these override older docs)
- **UI first:** a feature without app UI (trigger, progress, a way to see why) does not exist.
- **No card-like panels:** hairline separators, flat controls, space to content.
- **Usable without a manual:** drag and drop, click-to-seek, teaching empty states, undo over confirm dialogs.
- **English only**, US spelling. Japanese was removed; ignore any "EN/JA" instruction.
- **Two views of Perform:** the controller view shows only what the connected controller can reach by hand; the Full
  view has everything (6 decks, extra FX) and each extra needs a hardware proposal with real, inexpensive parts.
- **Beat FX and stem FX on the FLX10 are must-haves.**
- **Tagging is personal:** manual tools only, never auto-tag or auto-color. Never write rekordbox's star rating or
  color. Color tags have no rule; do not model them.
- **How the user thinks about music:** feeling and groove first. Their words (Pressing, Driving, Clockwork, Tight,
  Bouncing, Flowing, Loose) have specific meanings; ask before building on them.
- **Sound taste (blind test, 2026-12-24):** character in the filter (singing high resonance; steep slope, dirty
  drive and a loud sweep were single answers); echoes clean and bright; reverb long and bright. Wants both an EQ blend
  and a full cut available. Now also: a true DJ EQ by default (1.2).
- **Sync is tempo only** (1.1).
- **Scrolling waveforms off by default**, the track list gets the room (Release 40).
- **Lighting:** Mac only, zero cost when off, replaces SoundSwitch; never send DMX to real fixtures without the
  user's OK. Show videos: rig only, real time, no people, framed from the front.
- **Downloads:** new files go to Apple Music's Auto-Add folder (new files only), Bandcamp as ALAC. Never during
  development: scratch folders only.

### 2.4 Hard safety rules (see `CLAUDE.md`; these are not negotiable)
- The music library and every Music/iTunes file are **read-only**. Never write, move, rename, re-tag or delete them.
- rekordbox is export-only. Never open its database or anything under `~/Library/Pioneer`. Allowed exception:
  reading the MIDI mappings shipped inside `rekordbox.app` (read-only).
- Never point a test at the real `~/summit/data/summit-core.db` for writing (use `SUMMIT_CORE_DB` with a copy). Never
  install over `/Applications/Summit.app`. Never touch the user's running Summit or its preferences.
- Tests never make sound or use audio hardware: `SUMMIT_PERFORM_OUTPUT=null SUMMIT_PERFORM_VOLUME=0`; every `uiqa.sh`
  run must print "audio hardware used: no".
- Never stop a process you did not start.
- Nothing about the user or the project goes to outside services. Never print secrets.

### 2.5 Layout on disk
- `~/summit`: the repo, on `main`. The coordinator works here; agents never edit here.
- `~/summit-wt/<name>`: one git worktree per agent, branch `agent/<name>`. About 115 old ones exist; most are
  finished and merged. Do not delete them without asking the user.
- `~/summit-wt/_train` and `_train.log`: the release train's integration tree and its log.
- `~/summit-wt/.bin/heavy | live | train`: the three scripts everything goes through (2.6).
- `~/Documents/Summit Live/`: live builds; `Summit.app` there points to the newest; `What's new.txt` lists them.
- `~/summit/mac/build/Summit.app`: the latest numbered release.
- `~/Documents/Summit <Topic>/`: every screenshot or video meant for the user. Never give them a temp path.

### 2.6 Workflow
1. **Small fix (one or two files):** the coordinator does it directly in a worktree or on main, with a targeted test.
2. **Anything bigger:** one agent, one worktree, narrow scope, time box of 30–45 minutes, "ship the core, list
   leftovers". Create the worktree from `origin/main` and clone-copy the build caches (see the top of
   `~/summit-wt/.bin/train` for the three copy lines). The agent runs **targeted tests only**, merges `origin/main`,
   pushes its branch and tags `ready/<name>`.
3. **Every build and test goes through `~/summit-wt/.bin/heavy <command>`** (a machine-wide queue). One build at a
   time per agent, few agents at once: the Mac ran out of memory on 2026-12-24.
4. **Live build as soon as it builds:** `~/summit-wt/.bin/live <worktree> "what's new"`. No tests for live builds
   (the user's rule), and say in chat that it is untested. Tell the user what to try.
5. **Release when the user says ship:** `SUMMIT_TRAIN_TAGS="<names>" ~/summit-wt/.bin/train --ship` from `~/summit`.
   It merges the tags into `_train`, runs everything once (about 45 minutes: app tests, the UI batch, then timing
   suites one by one with up to three tries), and on green fast-forwards `main`, pushes, deletes the tags and bundles
   the release. The Mac must be awake and unlocked for the UI and timing suites.
6. **On a shipped release:** a big ASCII-art banner at the top of the chat message with the release number, the app
   path and what to try; and a `## Release N · date · sha` section in `CHANGELOG.md` (the app shows it under Help ›
   What's New). Committing and pushing to `main` needs no permission from the user.
7. **Reports to the user:** lead with the outcome; say plainly what failed, what was skipped and what is unverified.

### 2.7 Briefing an agent (it knows only what the brief says)
Include: the user's own words for the request; what is already established (files, numbers) so it is not redone;
the exact build list; the tests wanted and where screenshots go; the rules in 2.3 and 2.4 that apply; the `heavy`
rule and "do not run `.bin/live` or `.bin/train`"; the time box; the finish steps (merge main, push, tag); and the
report format (what shipped, measured numbers, each test command with its result, unverified items, decisions for the
user). Ask for screenshots the agent has actually looked at. Check its claims before passing them on: read one
screenshot, read the diff's shape, and let the train be the full test.

### 2.8 Things learned the hard way
- **Background jobs die with the session that started them.** A train or agent started from a session that ends is
  killed part-way (this happened to Release 39). After any restart, check `_train.log`, `git status` in the active
  worktrees and `git tag -l 'ready/*'` before assuming anything finished.
- **Start the train so agents wait for it:** `heavy` only holds agents back when `~/summit-wt/.release-hold` contains
  a live process id. Start it as
  `sh -c 'echo $$ > "$HOME/summit-wt/.release-hold"; SUMMIT_TRAIN_TAGS=... exec "$HOME/summit-wt/.bin/train" --ship'`.
  An empty hold file does nothing.
- **Timing suites fail under load.** Load average above about 8 (another agent building, the Backblaze backup) made
  `ZeroLagProofTests` fail three times; it passed on a quiet machine. Check `uptime` before blaming the code.
- **Re-running only the timing suites:** the train skips the app tests and UI batch when
  `~/summit-wt/.train-ui-green` holds the tree hash being tested. After a full run passed everything but one test and
  the fix touched only that test file, writing the new tree hash there (`git rev-parse 'HEAD^{tree}'`) re-runs just
  the timing suites (about 12 minutes). Tell the user when you do this. Never use it after a source change.
- **A red train is often a real bug.** Release 40's first run failed because a new top-bar key pushed "Stop sampler"
  off screen. Read the failure text (`grep -a '✘ Test' ~/summit-wt/_train.log`) before retrying.
- **Tests that sample fixed pixels break when the drawing changes** (the hot cue flag covered a test's background
  sample in Release 39). Save the test's picture and measure it before deciding which side is wrong.
- **`git fetch` brings back `ready/*` tags that the train deleted locally** if an agent pushed them. They are
  harmless once merged, but delete them on the remote too after a release.
- **Tests marked "known issue" do not fail a run.** They still print `✘ ... recorded a known issue` in the log.
- **`snap.sh` and tests run as a bare process**, where some app defaults differ from the bundled app (for example
  scrolling waveforms show in tests but are hidden in the app). Check app-only defaults in a live build.
- Two changelog writers (two branches adding the same `## Release N` heading) conflict: resolve by hand before the
  train, or the train skips the second branch.

### 2.9 Stale documents
- `AGENT_RULES.md`: the worktree, resources and release-train sections still apply (with "targeted tests only" and
  the current `heavy` limits). Ignore: the Python service and port 8766, `summit.db`, "EN/JA strings", "agents don't
  commit / never push" (agents now push their own branch and tag), and the old scratchpad paths.
- `~/summit-wt/SWARM-BRIEF.md` is the brief of a past swarm (2026-12-22). Its rules section is a good model for a
  brief; its task is finished.
- `PLAN.md` and `mac/PARITY.md` describe earlier phases; check against the code before relying on them.

### 2.10 Harness notes
- The previous harness kept the user's standing preferences in a private memory folder outside the repo
  (`~/.claude/projects/-Users-wlauer/memory/`). Sections 2.2 and 2.3 are the summary of it, so a different harness
  does not need that folder. If you can read it, it has dates and the user's exact words.
- Commit messages in this repo end with a `Co-Authored-By:` line naming the model that wrote the change.
- Nothing in the workflow depends on a particular harness: it needs a shell, git, the three scripts in
  `~/summit-wt/.bin`, a way to run long jobs in the background that survives as long as the coordinator does, and a
  way to look at PNG screenshots.
