# Summit — all-in-one vision (decided 2026-12-17)

Summit becomes the user's single tool to **organise music, analyse it, mix it, program light shows, run lights live,
and connect every controller** — on the Mac. The phone/JM21 is a player.

## Decisions (from the user)

| Topic | Decision |
|---|---|
| Brain | **Rust core inside Summit.app** with a new SQLite database it owns. Python shrinks to an optional ML worker (CLAP/EffNet sound map); the phone's API moves to the Rust core over time. |
| Library source | **Watch folders** chosen by the user (incl. the Music app's media folder, read-only). Summit owns all metadata. Music/iTunes is no longer the source of truth. |
| Analysis | Summit's own **BPM, beatgrid (incl. dynamic), key, downbeats/phrases, waveforms, loudness**, cues, loops — in Rust. **Manual override always available:** set/tap BPM, halve/double, move downbeat, nudge grid, edit tempo markers, lock grid (rekordbox grid-edit style); re-analysis never overwrites user edits. |
| rekordbox | **Export target only** (playlists, cues, grids → rekordbox / CDJ USB). No more reading rekordbox analysis or My Tags. (A one-time import of existing hot cues/grids is offered, opt-in.) |
| Lighting | **Mac only**, zero cost when off. Own DMX output: **SoundSwitch Control One** (direct USB, see perform/CONTROL_ONE.md), Enttec, Art-Net. Venue MAIN (10 wedges + 5 bars). |
| Show generation | Right-click any track → generate a **high-quality scripted show in seconds**, with configurable parameters (style, energy, palette, strobe, movement, chase speed…). Tuned against the user's 525 SoundSwitch auto-scripts. |
| Live lighting | **Performance overrides** (strobe, blackout, colour, fog, hits, master dimmer), **scenes & cue stacks** fired manually, and **fully automatic** following the music. A **show timeline editor** for tweaks. |
| Visualizer | **Native 3D stage** (Metal): fixtures in space, beams, haze, moving heads, orbit camera, plus a 2D plan view. Replaces LightViz. |
| Controllers | Hercules **DJControl MIX**; **SoundSwitch Control One** (lighting control surface + DMX); **Pioneer/AlphaTheta** gear incl. **XDJ-AZ software control (must-have), including its jog-wheel screens and 10.1" display (absolute requirement)** and Pro DJ Link; plus generic **MIDI learn**. |
| Windows | Every tab can **detach into its own window**. Priorities: Lighting visualizer, Show editor/timeline, Library/Map. |
| Phone/JM21 | **Playback only**: library, playlists, map. (Perform on Android is parked; code kept, entry hidden.) |
| Web UI | Retired once the Mac app reaches parity. |
| Use | Personal use only. SoundSwitch format pinned at 2.10.3 for imports. |

## Architecture

```
Summit.app (Swift UI)
 ├─ summit_core (Rust, perform/core)   DB (SQLite, migrations), watch-folder scanner (read-only), file identity,
 │                                     analysis jobs, playlists, cues, export (rekordbox XML / device USB), sync API
 ├─ perform_engine (Rust)              decks, mixer, MIDI controllers (DJControl MIX, XDJ-AZ, MIDI learn)
 ├─ perform_lighting (Rust)            venue, shows, auto-scripter, scenes/cue stacks/overrides, renderer, DMX out
 └─ Python worker (optional)           CLAP/EffNet embeddings + map layout, writes into summit_core's DB
```

Docs: `mac/ARCHITECTURE.md` (app), `perform/DESIGN.md` (engine), `perform/LIGHTING.md`, `perform/SOUNDSWITCH.md`,
`perform/CONTROL_ONE.md`, `perform/core/SCHEMA.md` (database).

## Decisions log
- 2026-12-18: switch the Mac app to `summit_core`, with the DB at `~/summit/data/summit-core.db` (first run imports a copy of `summit.db`; the old DB stays as a fallback). Tagging stays.
- 2026-12-18: the XDJ-AZ jog screens and 10.1" display are confirmed working from Summit (session keep-alive SysEx; see perform/XDJAZ_DISPLAY.md).
- 2026-12-18: no Python at run time; everything runs inside Summit.app (perform/NATIVE.md). Dropped: rekordbox reading/writing (lock, health, My Tags, XML import, mirror), the web UI and pywebview, the Windows client, Python Perform, the service installer and the ffmpeg loudness job. The FiiO card gets Summit's library plus Music app playlists. Garmin sync is ported natively.
- 2026-12-18: each track gets two grids, a static one (a single BPM plus anchor) and a dynamic one (per-beat, confidence-marked, bridged through ambient and drumless sections). Sync has a per-deck switch "Static / Dynamic" (optionally Auto), remembered per track. Grids the user has edited or locked always win.
- 2026-12-18 goals added:
  - **Auto cues: better drop detection** (hot cue D matched the user's choice only 43 %).
  - **Grid edits refresh everywhere at once** (loaded decks, library BPM column, waveforms, lighting).
  - **Stems stay lazy, with multi-select right-click "Prepare Stems for N Tracks"**.
  - **Pixel bars: 53-ch, 16 segments, simulator first** (spec: ~/Documents/lightviz/oppskbar.pdf).

## 2026-12-18: picked from the feature brainstorm (~/Documents/Summit Feature Ideas/TOP10-UNCONVENTIONAL.md)

Conventional, chosen to build (design reviewed with the user first):
1. "Mixes well with" track pairs. 4. Played-tonight markers + exportable set history. 6. Beat FX and stem FX
(a requirement for the DDJ-FLX10). 8. Request / must-play / do-not-play lists. 9. Vocal regions on the waveform.
10. Synced tempo ramp over N bars.
Unconventional ideas 11–20 are under discussion with the user before anything is built.
Final pick for the next version (2026-12-18): mixes-well-with pairs, smart playlists (multi-tag AND/OR/NOT), beat FX +
stem FX (DDJ-FLX10), vocal regions on the waveform (toggle), fidelity ledger (#17, real dBTP/LUFS/Hz/% numbers).
Parked: played-tonight history, gig lists, tempo ramps, and ideas 11–16, 18–20.
