# Summit: rules for agents

## iTunes / Music files: NOT PERMITTED TO TOUCH. READ ONLY.

- Agents are NOT PERMITTED TO TOUCH THE ITUNES FILES. They are READ ONLY: the music library
  (`~/Music/Music/Media.localized`, `config.LIBRARY`, Settings › Devices "Music library folder"), the Music / iTunes
  library databases and exports (`~/Music/Music/Music Library.musiclibrary`, anything under `~/Music/iTunes`,
  `iTunes Library.xml`), and every audio file in them.
- Never write, move, rename, delete, re-tag (no mutagen `.save()`), touch, chmod, or transcode in place any of them,
  and never run a command that could (`rm`, `mv`, `sed -i`, `ffmpeg -y` with an output there, scripts with write
  access). Reading them (scan, analyze, art, streaming, device sync) is fine. Anything derived goes under `data/`
  (e.g. `data/cache/stream`, `data/cache/art`).
- If a task seems to need changing a library file, stop and ask the user instead.

## rekordbox: export only

- Summit never reads or writes rekordbox's database; rekordbox is export-only via `perform/export` (USB stick for
  CDJ/XDJ players, or a rekordbox XML). No code may open rekordbox's own files (its library `master.db`, anything
  under `~/Library/Pioneer` or `~/Library/Application Support/Pioneer`).
- Test exports against scratch folders and scratch USB images, never a real stick a player uses, unless the user
  says so.
- Never write rekordbox's Rating (stars) or Colour.

## UI first

Every feature must be usable, visible and debuggable from the app (trigger, progress, and a "why" view). A CLI-only
feature counts as missing.

## Don't break usability (Mac and phone)

A UI change must not cover, push off screen or squash anything else, at desktop width (~1440 px) on the Mac or on the
phone (~390 px). Before calling a UI change done, screenshot the affected screens (`mac/scripts/snap.sh`, Android
emulator for the phone) with the help layer off and on, and look at them: nothing overlapping controls, nothing off
screen.

- Anything that floats over other UI (hints, help boxes, side lists, panels) must be hideable: a × or a toggle,
  remembered across launches. Only things the user must act on (a confirm dialog) may stay put.
- Popups close on Esc and on a click outside.
- Don't reuse an existing name for something new: `grep` for it first.

## No Python in the app

Summit is the native Mac app (Swift + the Rust crates in `perform/`) and the Android app. The Python helper, the web
UI and the Windows client were retired on 2026-12-18 (they are in git history). Nothing at run time may start Python.
Build-time tools with their own tiny project are fine (`perform/ml/tools`), as are research venvs (`perform/beatlab`).

## Running the app after a change

Build in your worktree (`mac/scripts/build-engine.sh`, `swift build`) and check the change in the app
(`mac/scripts/snap.sh <screen>` renders a screen on a temp copy of the library database). Never install over
`/Applications/Summit.app`; never point a test app at the real `~/summit/data/summit-core.db` (use `SUMMIT_CORE_DB`
with a scratch copy for anything that writes).
