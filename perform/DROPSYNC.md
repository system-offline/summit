# Drop sync: lighting drop vs music drop (shared notes)

Two agents: **analysis** (branch `agent/dropsync`, this file's "Analysis side") and **lighting**
(branch `agent/dropsync-light`, "Lighting side"). Each writes only its own part.

## Analysis side

### Tunes Since '89 (Extended mix), track 2035 — diagnosis (measured)

- File is ALAC in .m4a (ffprobe: `alac`, start_time 0): no encoder delay, so not a codec offset.
- Grids: `imported` (rekordbox, **active**) 133.0 BPM first_beat 0.0 ms; `analyzed` 133.0 BPM first_beat
  17.0 ms. Same bar lines within 17 ms: not a downbeat / grid mismatch.
- Audio (per-beat RMS full / <120 Hz, decoded read-only): bars 20–22 kick + bass on beats 1 and 3,
  bar 23 (41.50–43.31 s) is a full stop (−18 dB, bass −48 dB), **bar 24 at 43.31 s is the drop**
  (−4.4 dB, bass −6.1 dB on every beat from beat 1). True drop = 43 308 ms (rekordbox grid) /
  43 325 ms (analysed grid) = bar 25 counted from 1 = 3 × 8 bars after the first downbeat.
- Stored: hot cue D "Drop 1" = 43 325.3 ms (**right**). Section `drop` starts 45 125.8 ms
  (**one bar = 4 beats late**); the stored 8-bar phrase row starts 43 325.3.
- The section list is late by exactly one bar at most boundaries of this track (starts ≡ 1 mod 8 bars:
  45 126, 73 998, 88 434, 146 178, 175 051, 189 487, 203 923, 232 795), i.e. `sections.rs` chose its
  own 8-bar phrase phase one bar late and then weights boundary candidates 1.0 on that grid vs 0.1 one
  bar off. The cue planner hides it (`Bars::snap_bar` pulls a section start within one bar onto the
  phrase grid counted from Mix in), the `segments` rows and the lighting don't.
- Lighting gets its sections from `sections::analyse_pcm(pcm, sr, bpm, beat_offset)` directly
  (`perform_lighting::analysis::analyze`), where `beat_offset` is "any beat": `sections.rs` picks the
  downbeat (`downbeat_phase`) and phrase phase (`phrase_phase`) itself and never sees the deck's bar
  line. So a show's bars can also differ from the deck's by 1–3 beats when that guess is wrong.

(more below as the work proceeds)

### Root cause (measured, `drop_probe` example)

- The stored show (`data/lighting/shows/5753f02fe7cb4b52.json`, generated 18:54) has section 1 "intro"
  = beats 0–100 and the drop section from beat 100 (bpm 133, beat_offset 14 ms): 25 bars. The true
  drop is beat 96. `data/lighting/analysis/…json` says `downbeat_phase 0, phrase_phase 1`.
- `sections::phrase_phase` adds `PHRASE_PRIOR = 0.1` to the phrase phase of the bar where the
  loudness first comes within 15 dB of the track's median (`music_start`). The eight phase scores
  sum to 1 (≈ 0.125 each), so that prior always wins. This intro fades in (hat on beat 2 of bar 0 at
  0.32, bar 1 at 0.37): the threshold is crossed in **bar 1**, so the phrase grid starts one bar
  late, and `pick_boundaries` weights a boundary on that grid ×1.0 and one bar off ×0.1 — the smoothed
  novelty (16/32-beat kernels) is still 60 % of its peak one bar after the real change, so the late
  bar wins nearly everywhere (9 of the 10 boundaries are ≡ 1 mod 8 bars).
- Not the cause here: codec delay (ALAC), downbeat (analysis and grid agree), tempo.

### The deck's grid has no phase on 4 037 tracks (for the lighting side / coordinator)

`beatgrids`: 4 040 tracks have `is_active = imported` (rekordbox 3 942, legacy 93, file tags 6) and
every imported row has `first_beat_ms = 0`, no markers (a BPM, no phase). `compat::perform_grids`
sends the active grid as the deck's *static* grid. Against the analysed grid of the same track
(4 037 tracks): beat phase differs by > 50 ms on 48 %, by > 10 ms on 68 %; the BPM differs by
> 0.05 on 20 %. So anything driven by the deck's *beat position* (not track time) is off by a
fraction of a beat on about half the library, and the deck's bar line is arbitrary. If show
playback follows the deck's beat phase rather than track time, that is a second, independent error.
Track 2035: imported 0.0 ms vs analysed 17.0 ms — small, not the cause of the 4 beats.

### Is the placeholder phase of imported grids behind the late drops? No (checked)

- Nothing that counts bars or phrases reads an imported grid. The "structure" analyzer takes the user's
  grid when it is active, else the *analysed* grid (`StructureAnalyzer::run`), never an imported one.
  Show generation passes the BPM and phase 0.0; `sections.rs` then refines the beat phase from the audio
  (±40 ms around the hint, else the best phase of the whole track) and guesses the bar line and the
  phrase phase from the audio alone.
- Track 2035 gives `phrase_phase 1` and the drop at 45.126 s with the hint 0.0 *and* with 17.0 ms.
- The library eval runs on rekordbox's real grids (real phases, from the rekordbox.xml export), and the
  one-bar class is there all the same: section start exactly one bar from the user's D on 7.8 %.
- What the placeholder does break is the deck: see "The deck's grid has no phase" above. Not changed here.

### Library-wide (600 tracks, 2 548 of the user's rekordbox hot cues; `examples/drop_eval.rs`)

Nearest section start − the user's hot cue D (450 tracks), in beats of the rekordbox grid:

| | before | after, on the grid | after, no grid (bar line guessed) |
|---|---|---|---|
| exact | 59.1 % | **76.7 %** | 67.1 % |
| ±1 beat | 8.4 % | 4.2 % | 9.6 % |
| ±2–3 beats | 8.0 % | 4.0 % | 6.7 % |
| +4 (one bar late) | 4.7 % | 0.4 % | 0.4 % |
| −4 (one bar early) | 3.1 % | 0.7 % | 1.1 % |
| ±8 (two bars) | 2.7 % | 2.2 % | 1.8 % |
| within 2 bars | 87.1 % | 88.4 % | 87.3 % |

- "Tunes Since '89" was a pattern: 35 of 450 tracks (7.8 %) had the section start exactly one bar from
  the user's drop, 21 of them late. Now 5 (1.1 %).
- The 1–3 beat class (16.4 %) is the section analysis guessing the bar line: it differs from rekordbox's
  on 61 of 391 tracks. On the grid it is gone by construction; without a grid it is unchanged.
- `drop`-labelled section start vs D exact: 49.1 → 62.9 %. Auto Drop 1 cue vs D exact: 54.7 → 57.1 %.
- Section start = auto Drop 1 cue: 64.4 → 100 %.
- User's D on an 8-bar phrase start of the analysis: 230 / 330 (70 %) → 324 / 391 (83 %).
- All slots, nearest section start exact: 49.0 → 58.0 %; exactly one bar off 5.5 → 3.0 %.
- Drop 1 opens a section labelled `drop` on 82 % of tracks, `verse` on 16 % (there the cue matches the
  user's D 42 % of the time, vs 60 % on a drop): the label was left alone.

### What changed (analysis side)

- `sections.rs` (v3): the edge / phrase-grid / refinement described in DESIGN.md › Track analysis ›
  "Where a section starts"; `analyse_on_grid`, `analyse_for_grid`, `grid_is_constant`;
  `Analysis.boundaries` (`Boundary`: time, beat, bar, confidence, moved_bars, on_phrase, drop1, why) and
  `Analysis.drop1` (`Drop1`). `sections::ANALYSIS_VERSION` 3 (the lighting's cached analyses are stale).
- `drops.rs`: `candidates_from`; weights refitted on the new sections, + "a section starts here".
- `cues.rs` (v4, re-queues "structure" for every track): Drop 1 = `Analysis.drop1`; section cues on the
  section's own bar (no pull onto the phrase grid).
- `core_adapter.rs`: the structure analyzer runs the sections on the grid; `segments.confidence` and the
  why at the end of `label`.
- Tools: `examples/drop_eval.rs` (the numbers above), `examples/drop_probe.rs` (one file: sections,
  boundaries, Drop 1, per-bar curves). Tests: `analysis/tests/dropsync.rs`.

### For the lighting side

- `perform_lighting::analysis::analyze` still calls `analyse_pcm(bpm, offset)`: it now gets the right
  phrase grid and bar-accurate boundaries (track 2035: drops at beats 96, 256, 512), but still guesses the
  bar line. Passing the *analysed* (or user) grid's first downbeat to `sections::analyse_on_grid` removes
  that guess (only for a constant 4/4 grid with a real phase: never an imported one).
- `Analysis.drop1.time` is the anchor the stored Drop 1 cue will also have once "structure" re-runs.
- Existing shows keep their old sections until they are generated again.
