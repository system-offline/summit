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

## Lighting side (branch `agent/dropsync-light`)

### The timing chain for track 2035, with numbers (measured)

| Step | What | Number |
|---|---|---|
| Deck grid | active `imported` (rekordbox) grid: 133.0 BPM, first beat **0.0 ms**, confidence 0 (every imported grid in the DB has first beat 0.0: 3941 rekordbox, 93 legacy, 6 file tags) | 0.0 ms |
| Generation input | `generateAndWait(bpm: info.bpm, beatOffset: nil)` → `pe_light_generate(…, 133.0, 0.0, …)`: the BPM and phase 0 | — |
| Show grid | the job re-analyses the PCM (`sections::analyse_pcm`) and keeps *its own* grid: `meta.bpm` 133.0, `meta.beat_offset_ms` **14.0** | 14.0 ms |
| Section placement | beats from the show's beat 0: Drop 1 = beat **100**, Drop 2 = beat 256, Drop 3 = beat **516** | 45 126.8 / 115 502.7 / 232 796.0 ms |
| Live clock | deck position (latency-compensated, extrapolated from the engine snapshot) × 1000 → ms → cue lookup in the compiled show (`CompiledShow`: every cue converted once to ms with the show's own constant `bpm` / `beat_offset_ms`). The deck's grid never enters, except [cuesgrid]'s re-time for a *user* grid. No light-latency setting exists. | identity |
| Audio (per-beat RMS, decoded read-only) | bass returns at beats **96**, 256, **512** of the 17 ms grid | 43 325 / 115 506 / 230 994 ms |
| Error | Drop 1 **+1801 ms = +4.0 beats**, Drop 2 0, Drop 3 **+1801 ms = +4.0 beats** | not constant |

So: the three grids agree within 17 ms (0.04 beat); the show's beat 0 is the deck's beat 0; nothing drifts
(same 133.0 BPM, 0.00 beats over the track). The 4 beats come in at **section placement**: the section
list the generator got has Drop 1 and Drop 3 one bar late (the analysis side's finding above:
`phrase_phase` = 1). It is not constant across the track (Drop 2 is right), which rules out any offset
(grid, codec delay, latency).

### What was fragile in the link anyway (found while tracing)

1. **Nothing tied a show's drop to the analysis layer.** The generator runs a private re-analysis; the
   library's stored drop sections and drop cues (hot cue D = "Drop 1" at 43 325 ms, *right* here) were never
   consulted, and nothing compared them afterwards.
2. **The user-grid re-time could move a drop by whole beats.** `followDeckGrid` moved the show's beat 0 onto
   the grid's *nearest downbeat*: a user grid whose "1" is one or two beats from the show's shifted the
   entire show, drops included, by that much.
3. **A show on a constant grid played against a dynamic deck grid** drifts off the real beats on
   tempo-varying tracks (the show clock assumed constant BPM; the deck does not).
4. A show did not record what it was made against (grid, analyser version), so "the grid changed" could
   not be told from "the drop is wrong".

### The fix (`perform_lighting::dropsync`, `ffi/src/lighting_dropsync.rs`, `core/src/dropsync.rs`, `mac/…/LightSync.swift`)

- **Drop anchors at generation.** `sync/<track>.json` (`dropsync.put`, as the accents sidecar): drops in
  absolute audio ms. In the job, after the analysis and before the generator, `apply_anchors` moves the
  nearest drop section (≤ 2 bars away) onto the analysis beat nearest each anchor. A section list with a
  drop a bar late can no longer put the lights a bar late.
- **Provenance.** `Show.sync` = `{grid: {source, bpm, first_beat_ms, dynamic, hash}, analysis_version,
  anchors: [{ms, from, moved_beats, used}]}`.
- **Playback warp.** `pe_light_follow_grid(h, deck, on)`: the engine hands the deck's grid beats to the
  render thread; `build_warp` maps audio time → show time so that every section start keeps its audio time,
  pulled to the grid's nearest beat (≤ ½ beat), and the beats between two section starts ride the grid's
  beats (dynamic grids included). Which beat the grid calls "1" does not enter. The app turns it on for a
  user grid and whenever the deck plays its dynamic grid (re-applied on load, grid edit, Static/Dynamic).
  Not for the imported grids: their first beat is a 0.0 placeholder, worse than the show's own analysis.
- **Sync check.** core `lighting.sync_refs {uids}` → active grid, stored drop sections, drop cues (cues
  named "Drop…" + the user's hot cue D); engine `dropsync.check` / `check_many` → per show drop: offset in
  beats / ms against the analysis and the cue, grid phase / bar line / drift, status `ok | drop_off |
  cue_off | grid | none`. UI: a Drops lane on the show timeline (waveform, show drops, analysis drops, drop
  cues), a header badge with the offset and **Realign**, the why popover, and **Realign shows** in the
  shows panel. Realign = generate again with the show's own variation and settings and the anchors;
  Undo restores the replaced shows.

### For the analysis side

- The sync check reads `segments` (level `section`, kind `drop`) as "the analysis". Today those rows have
  the same late drops as the show (45 125.8), so track 2035 reports `cue_off` (+4.0 beats vs hot cue D).
  Once re-analysis rewrites them, it reports `drop_off` and Realign anchors on them. Nothing else needed.
- If `analyse_pcm` gains a "bar line from the deck" input, the app can pass it: `LightSyncBridge` already
  fetches the active grid before each generation.
- Imported grids all have `first_beat_ms = 0.0`, confidence 0. For 11 of 37 generated shows the show's
  beat 0 is 1–3 beats from that grid's bar line, and for 4 the beats themselves are > ¼ beat apart. If the
  deck is meant to play those grids, the phase is not coming from rekordbox.

## Builds: the build's lighting must end where the next section starts (branch `agent/buildfix`)

### Don't You Want Me (Purple Disco Machine Extended Mix), track 3219 — measured

- Audio (`analysis/examples/build_probe`, RMS per 16th, lows < 150 Hz): the last full kick + bass is at
  174.510 s; a 4-bar break follows (kick without bass, −15.6 dB lows against −7.3); the full kick + bass
  is back at **182.940 s** and on every beat after it.
- Saved show (analysis v2, generated 20:13): "Build 1" 174.509–186.410 s, "Drop 2" from **186.410 s**,
  Build effect cue 178.476–186.410 s. The build's lighting ran **3.47 s = 7 beats** into the chorus (and
  again at "Drop 4": 273.683 against 270.212). The stored `segments` and the auto "Drop 2" cue have the
  same 186.41.
- Cause: (a) the section start was late. The generator is not at fault: a build's cues end exactly at
  the next section's start, and are already cut to the build's length (no template padding).
- Analysis v3 puts that start at 182.444 s: one beat *early*. Every boundary of this track is one beat
  before the level step (10 of 10): the analysis' bar line is a beat early here (the analysed grid's too:
  first downbeat 1947.7 ms). The Edit (3220) has no saved show; its analysed grid is also a beat off the
  bar line the free analysis finds.

### The fix: `perform_lighting::buildsync`

- `settle(analysis, keep_ms)` runs in the generation job after the anchors (`dropsync::before_generate`):
  for every section start, the per-beat level (`low + loudness`) of the section before and after gives
  the old and the new level; when they differ by ≥ 0.25 and exactly one beat within 8 beats before / 3
  after the start is the first of 4 beats on the new level (within 0.15 of it) after 2 on the old one,
  the start moves to that beat. A pickup or a few lighter kicks before a drop stay under the new level
  and do not pull it early. No clear step, or two candidates = left alone. A start the user's own cue
  anchored stays.
- The show records it: `Show.sync.settled` (`{ms, from_ms, moved_beats, kind, before}`) and
  `settle_version`.
- Sync check: a settled start is not reported off a stored section start or an auto cue that still has
  the old place (the user's own cue still counts), so Realign cannot drag it back; even when anchors do
  move a start, the settle runs after them. A generated show without `settle_version` reports `old`
  (when nothing else is off): the badge says "Build timing not checked against the audio" and Realign
  generates it again (no anchors needed); "Realign shows" includes them.
- `apply_anchors` also moves a section start that follows a build (not only drops).

### Left for the analysis side

- The bar line of 3219 / 3220 (and the stored section starts and cues, which are a beat early on 3219).
  The lighting no longer depends on it for section starts; bars inside a section count from its start.
- Tools: `analysis/examples/build_probe.rs`, `lighting/examples/buildsync_scan.rs` (library scan),
  `lighting/examples/buildsync_figure.rs` (before / after picture).
