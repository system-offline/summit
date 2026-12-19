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
