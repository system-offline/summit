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
