# One bar line, and Beat 1 Checks

## The rule

`summit_core::library::played_grid` decides which beats and bars a track has. Everything that counts uses it:

1. the user's own grid, if it is the active one;
2. else the active grid, if it has a real first beat;
3. else the analyzed grid.

A row with source `imported`, first beat 0 and no markers is a BPM without a beat 1 (`phaseless`): its beats would
start at 0:00 whatever the audio does. On 2026-12-22 every imported row in the library was one.

It is decided when read. No row changes, the library keeps showing the known BPM, and tempo and beats always come from
the same grid. Positions stored in ms (cues, loops, sections, shows) are not touched.

| `why` | grid | `check` |
|---|---|---|
| `user` | the user's | no |
| `active` | the active row | if its confidence is 0.3 or lower |
| `analyzed` | analyzed; its BPM is within 1 % of the known one | if its confidence is 0.3 or lower |
| `octave` | analyzed at double or half the known BPM: its beats, counted at the known speed | yes |
| `tempo` | analyzed; the known BPM is another one | yes |
| `no_beat1` | only the BPM is known | yes |

Users of the rule: decks (`compat::perform_grids`, so `app.perform_track`), export (`export_grid`), the lighting sync
check (`dropsync::sync_refs`), sections, auto cues, accents and the breakdown (`core_adapter::accents_grid`), "Lock"
(`set_grid_locked` adopts what is shown), and the editor (`tracks.get` → `played`). A deck whose grid has `check` shows
"STATIC?" / "DYNAMIC?".

## Beat 1 Checks

File › Beat 1 Checks…, or the button in the Grid & Cues editor. It lists tracks with another tempo first, then low
confidence and close calls on the bar line (`beatgrid_why.bar.doubtful`), most played first. Each loops four bars from
the first drop (or the strongest section) with two answers marked:

- another tempo: the measured BPM, or the known one;
- the bar line: as analyzed, or half a bar away.

Keys: 1 / 2 answer, T tap the 1, S skip, Tab hear the other click, Space pause, Cmd-Z undo.

API: `grid.checks {limit}`, `grid.answer {uid, grid, how, reason, this, that}`, `grid.unanswer {uid}`, `grid.truth`.
An answer is a `user` grid (locked) plus the blob `beat1_truth`, which holds what undo puts back. Nothing is written to
music files or rekordbox.

After an import (below) the list also has tracks where rekordbox's grid and a sure analysis disagree: 1 is what the
deck plays now, 2 the other one, and the loop starts where they differ.

## rekordbox's beat grids

"rekordbox beat grids" in the playlists' footer and in the Beat 1 Checks reads the collection export the user made
(`rekordbox.xml`; the newest on the Desktop or in Documents, or a chosen file). Only the user starts it. It shows the
counts first, applies in the background on one click, and one Undo puts every earlier grid back, also after a
relaunch. The file is only read. `perform/export/src/rbgrid.rs`; calls `export.grids.preview / start / undo / state`.

- The grid replaces the track's `imported` row: beat 1 from `Battito`, one marker per `TEMPO` entry that says something
  new, confidence NULL, so `played_grid` answers `active` without `check`.
- Another beat 1 on the same beats: rekordbox's is used, and both are in the Beat 1 Checks. Other beats altogether
  (more than a fifth of them): the grid is only offered there, and the deck keeps its own until the user picks. Against
  the kicks of 119 such tracks, rekordbox's constant grid was better on 39 and worse on 57 (median 104 ms off, 58 for
  STATIC and 24 for DYNAMIC of the analysis).
- Left alone: the user's own and locked grids, and an analyzed grid the user chose over an import. Skipped: a length
  more than 2.5 s off (or 1.5 s with another tempo), no usable grid, mixed time signatures, a missing file.
- Time: the export's Pioneer offsets, taken off (`mp3.rs`). A tagged MP3's class (one more MPEG frame or not) is
  measured against the analyzed beats, within half a beat, so an off-beat analysis still tells it; when they can't
  tell, the majority class is used.
- What each track had is in its `grid_import` blob. A grid the user makes after the import survives the undo.

## The steady static grid

A plain constant fit through an analyzed grid is wrong for the whole song when the tracker skips one beat. When the
stored fit carries less than half the beats (within 25 ms), `played_grid` uses `steady_grid` instead, if that carries at
least half of them and 0.2 more. Decided when read, nothing stored.

`perform/ffi/examples/rb_grids.rs` prints the import's counts, the time offset per file type and the decks' match with
rekordbox before and after, on a scratch copy.

## Scoring

"Export answers…" writes `grid.truth`. Score with
`cargo run -p summit_analysis --features core --example beat1_score -- answers.json --show`.

The answers are made by ear, so they are independent of the tracker. The section sets' bar lines come from Summit's own
grids and can't judge beat 1. Never tune on the answers.

`perform/ffi/examples/grid_align.rs` measures grid beats against the low-end hits of real tracks, and two synced decks
against each other, for the active row and for the played grid.
