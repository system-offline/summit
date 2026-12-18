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
