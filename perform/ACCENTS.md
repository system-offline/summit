# Summit: accent markers

Song-specific moments worth a light cue that are **not** the beat: off-beat synth stabs, impacts, dead stops,
the last hit of a snare roll, sub drops, stutters, a recurring signature sound. Found from the audio by
`summit_analysis::accents` (Rust, no ML, no Python), stored per track, shown in the Grid & Cue editor.

Status: see "Status" at the end. The **Data** section is the interface other code (lighting) builds against.

## Data

### Where it lives

- Core DB: `analysis_blobs`, `kind = 'accents'`, `format = 'json'`, `analyzer_version` = `ACCENTS_VERSION`
  (`summit_analysis::accents::ACCENTS_VERSION`, currently **1**). One row per track. `analysis_state` has the usual
  row for kind `accents` (queued / running / done / failed).
- Rust: `summit_analysis::accents::{Accents, Accent, Summary, SignatureGroup, analyse}`. The JSON below is
  `serde_json::to_vec(&Accents)`.
- FFI (through `sc_call`, like every library method):

  | Method | Params | Result |
  |---|---|---|
  | `accents.get` | `{id \| uid, compute?: bool = true}` | `{"accents": Accents \| null, "status": "done" \| "computed" \| "missing" \| "failed", "analyzer_version", "updated_at", "error"?}` |
  | `accents.kinds` | `{}` | `[{"kind", "label", "label_ja", "color", "implemented": bool, "use"}]`: the taxonomy (legend) |

  `accents.get` is lazy: when the track has no accents yet (or they are from an older analyzer version) and `compute`
  is true (the default), it analyses the track on the calling thread (decode + ~0.2 s) and stores the result, so call
  it off the main thread. `compute: false` only reads. Nothing analyses the whole library: the job exists per track
  (`analysis.run_now {id, kinds: ["accents"]}` forces a re-run; `analysis.queue_missing` does not include `accents`
  unless asked for by name).
- `beat_phase`, `offbeat`, `beat` and `section_idx` are **re-derived on every `accents.get`** against the track's
  active beat grid and stored sections, so a grid edit never leaves them stale (`t_ms` is grid-independent).

### `Accents` (the blob)

```jsonc
{
  "version": 1,                 // ACCENTS_VERSION
  "duration_ms": 213450.0,
  "grid": {                     // the grid beat_phase/offbeat refer to
    "bpm": 127.0,
    "first_beat_ms": 118.4,     // a downbeat
    "beats_per_bar": 4,
    "source": "active"          // "active" (the track's active grid) | "estimated" (the analysed grid, when the active one has no beats) | "none" (no grid: phases are 0, offbeat false)
  },
  "stems_used": false,          // true when prepared stems (vocals/drums/bass) sharpened the classification
  "elapsed_ms": 180.0,          // analysis time, excluding decode
  "accents": [ Accent, ... ],   // sorted by t_ms
  "summary": Summary
}
```

### `Accent`

| Field | Type | Meaning |
|---|---|---|
| `t_ms` | f64 | Attack time, ms of track time (same clock as cues and the beat grid). For kinds that *end* on a moment (`riser_peak`, `reverse_swell`, `snare_roll_end`) this is the **landing** moment; the lead-in is `lead_ms`. |
| `dur_ms` | f64 | How long the sound lasts after `t_ms` (stab length, gap length, decay of an impact). 0 = instant. |
| `kind` | string | Taxonomy id, below. |
| `strength` | f32 0–1 | How big the moment is within this track (use for intensity). |
| `confidence` | f32 0–1 | How sure the detector is of the *kind*. Lighting should ignore < 0.4 by default. |
| `beat_phase` | f32 0–1 | Position within the beat on the active grid: 0 = on the beat, 0.5 = the "and", 0.25/0.75 = 16ths. |
| `offbeat` | bool | `beat_phase` is not within ±0.12 of a beat (so 8th and 16th off-beats, triplets, free timing). |
| `beat` | f64 | Fractional beat index from the grid's first downbeat (`floor` = beat number, bar = `floor(beat / beats_per_bar)`). |
| `band` | string | Where the energy is: `sub` (< 60 Hz), `low` (60–250), `mid` (250–2000), `high` (2–6 kHz), `air` (> 6 kHz). |
| `pitch_class` | u8? | 0 = C … 11 = B, when the sound has a clear pitch; absent otherwise. |
| `group` | string? | Recurring-motif id: `"A"`, `"B"`, … (`"A"` = the track's clearest recurring sound: groups are ranked by summed confidence). Every repeat of one sound has the same id; absent for one-offs. Ids are per track. |
| `section_idx` | i32 | Index into the track's stored sections (`segments.list` with `level = "section"`, by start time); -1 when the track has none. |
| `lead_ms` | f64? | For landing kinds: how long the lead-in (riser, swell, roll) ran before `t_ms`. Absent otherwise. |

### `Summary`

```jsonc
{
  "signature": [                // recurring groups, clearest first (ranked by summed confidence; at most 8)
    {
      "group": "A",
      "kind": "synth_stab",
      "count": 48,
      "label": "off-beat synth stab",       // human label (English); the app localises by kind
      "offbeat_share": 0.92,                // share of the group's accents with offbeat = true
      "band": "mid",
      "pitch_class": 9,                     // optional: the group's most common pitch class
      "phases": [0.5, 0.75],                // the beat phases the group mostly lands on (16th resolution)
      "bar_pattern": "..x...x...x...x.",    // 16 steps of a bar: x = the group usually plays there
      "first_ms": 15234.0,
      "confidence": 0.8
    }
  ],
  "counts": { "synth_stab": 61, "impact": 4, "silence_gap": 2 },   // per kind
  "line": "Signature: off-beat synth stab ×48 (group A) · impact ×4 · gap ×2"
}
```

### Kinds

`accents.kinds` returns the full taxonomy with `implemented` flags; the ids emitted by version 1 are listed in
"Implemented kinds" below. Unknown ids must be ignored by readers (new kinds are added without a schema change;
`version` bumps when existing results change).

## Taxonomy (40 kinds)

What a light designer does with each one. "v1" = emitted by analyzer version 1.

| id | name | v1 | lights |
|---|---|---|---|
| `synth_stab` | synth stab | yes | flash or colour pop on the hit; one fixture per repeat; the pixel bar blinks the group's bar pattern |
| `chord_hit` | chord hit | yes | colour change that holds for the chord's length, fading with it |
| `vocal_chop` | vocal chop | yes | single-fixture ping in the vocal colour; chase one step per chop |
| `silence_gap` | dead stop | yes | blackout for exactly the gap, then everything back on the return |
| `bass_dropout` | bass drop-out | yes | kill the low-end wash / floor pars for the cut, keep the tops moving |
| `impact` | impact | yes | full-rig white hit with a fast decay over the accent's length; strobe burst when strength is high |
| `riser_peak` | riser peak | yes | ramp dimmer / tilt / strobe rate over the lead-in and release on the peak |
| `reverse_swell` | reverse swell | yes | fast fade-up into the landing, snap off on it (a reversed flash) |
| `crash` | crash | yes | white bloom on the bar that decays with the cymbal; pixel bar sparkle fading out |
| `snare_roll_end` | snare roll end | yes | strobe accelerating through the roll (lead-in), hard cut or blinder on the last hit |
| `sub_drop` | sub drop | yes | tilt or pixel sweep downward for the glide; deep colour fading to black |
| `stutter` | stutter | yes | freeze the look and strobe it at the slice rate for the stuttered stretch |
| `piano_stab` | piano stab | - | warm-white pops on alternating fixtures, house style |
| `guitar_stab` | guitar chord stab | - | amber hit on the front truss |
| `brass_stab` | brass stab | - | gold flash from the sides, quick decay |
| `orch_hit` | orchestral hit | - | full-rig colour slam, slower decay than an impact |
| `bass_stab` | bass stab / 808 hit | - | floor fixtures thump in a deep colour |
| `bass_slide` | 808 slide | - | colour glide or pan sweep following the pitch |
| `vocal_shout` | vocal shout / ad-lib | - | audience blinder or a centre-fixture pop |
| `vocal_entry` | vocal entry | - | key light / front wash comes up for the phrase |
| `call_response` | call and response | - | left rig answers right rig, phrase by phrase |
| `drum_fill` | drum fill hit | - | chase one step per fill hit across the rig |
| `perc_motif` | percussion motif (cowbell, clap, pew) | - | one dedicated fixture pings on every repeat of the motif |
| `downlifter` | downlifter | - | dim and tilt down through the fall |
| `laser_zap` | laser / zap FX | - | single moving-head flick or a one-shot pixel streak |
| `tape_stop` | tape stop / pitch-down | - | slow every movement and fade to black with the pitch |
| `scratch` | scratch | - | quick left-right wipe following the scratch |
| `filter_open` | filter sweep opening | - | saturation and brightness follow the cutoff as it opens |
| `noise_burst` | white-noise burst | - | short white strobe burst |
| `drop_hit` | drop downbeat | - | the whole show changes look on this beat |
| `key_change` | key change | - | shift the whole palette by the interval |
| `lead_peak` | lead melody's highest note | - | beam fan opens to its widest / brightest at the top note |
| `hook_sample` | recurring hook sample | - | give the hook its own look and recall it on every return |
| `sidechain_pump` | sidechain pump | - | dimmer ducks on every beat with the pump's depth and release |
| `kick_dropout` | kick drop-out | - | hold the beat chase still while the kick is away |
| `triplet_figure` | triplet figure | - | switch the chase to triplet steps for the figure |
| `delay_throw` | delay throw / echo tail | - | echo the last flash at falling brightness on each repeat |
| `bell_ping` | bell / glass ping | - | one narrow beam ping, pixel twinkle |
| `pitch_riser` | pitch-bend riser | - | hue rotates upward with the pitch |
| `tutti_hit` | tutti hit (everyone on one off-grid hit) | - | full-rig bump exactly on the unison hit |

## Implemented kinds (version 1)

One STFT pass over a 22.05 kHz mono mix (FFT 1024, hop 256 = 11.6 ms) feeds every detector; a second, decimated pass
tracks the strongest partial under 200 Hz. Code: `perform/analysis/src/accents/` (`feat.rs` features, `stab.rs` tonal
onsets, `detect.rs` the energy detectors, `group.rs` motif clustering, `mod.rs` types, classification, grouping,
summary, taxonomy, `synth.rs` the synthetic test track).

| kind | how it is found | `t_ms` is | quality (see Eval) |
|---|---|---|---|
| `synth_stab` | New partials appear together on spectral-peak bins (150 Hz – 5 kHz): level after (min over 23–70 ms) minus level before (max over 23–70 ms). Kept when the new partials stand ≥ 14 dB over their spectral neighbourhood (true stabs 28–36 dB, drum noise 8–12 dB), attack ≤ ~40 ms, shorter than ~0.9 beat. Melodic runs are thinned (density over ±2 beats). | the onset | good on synth / keys; without stems a sung syllable can pass as a stab |
| `chord_hit` | Same detector, the sound holds longer than max(0.9 beat, 0.45 s). | the onset | fair: many could not be judged by eye |
| `vocal_chop` | Same detector, only with stems: ≥ 50 % of the hit's energy (250 Hz – 6 kHz) is in the vocal stem and it is shorter than 1.5 beats. | the onset | not evaluated (see Stems) |
| `silence_gap` (dead stop) | Total level ≥ 20 dB under the 75th percentile of the previous 8 beats for 0.4–8.5 beats, the music returns, and the same stretch one or two bars earlier was ≥ 15 dB louder (so the rests of a sparse beat do not count). | start of the silence, `dur_ms` its length | good |
| `bass_dropout` | The same on the band under 250 Hz while the rest keeps playing. | start, `dur_ms` its length | good |
| `impact` | A low-heavy level jump against the previous beats (or the first hit after a dead stop). In practice: the low end (re)entering: drop hits, 808 booms after a rest. | the hit, `dur_ms` its tail | good |
| `riser_peak` | Level / brightness climbs steadily over 4–32 beats (≥ 12 dB, r ≥ 0.88) and ends. | the peak, `lead_ms` the climb | weak: misses most risers (they do not always get louder) |
| `reverse_swell` | A smooth 0.5–4 beat climb of ≥ 12 dB that is cut ≥ 9 dB within 35 ms. | the cut (landing), `lead_ms` the climb | weak: experimental |
| `crash` | A burst of air-band (> 8 kHz) energy on a beat that still rings half a beat and a beat later and has died after two. | the hit, `dur_ms` the ring | uncertain: most could not be judged by eye |
| `snare_roll_end` | A run of ≥ 8 evenly spaced hits, 16ths or faster, over 1.5–17 beats that lands on a beat, with the kick out under its last two beats or the music stopping dead after it. | the last hit, `lead_ms` the roll | fair |
| `sub_drop` | The strongest partial under 200 Hz glides down by ≥ a fifth over 0.5–4 s. | start of the glide, `dur_ms` its length | good (few examples) |
| `stutter` | The same ½, ⅓, ¼ or ⅛-beat slice of spectrum repeats ≥ 4 times where it did not before. | first repeat, `dur_ms` the stutter | only verified on the synthetic track |

Rules that apply to all of them:

- **Groove is not an accent.** An impact, drop-out, dead stop, crash, swell, sub drop or roll end that comes round at
  the same place in the bar in ≥ 4 of the 8 bars around it is dropped (and a rest that comes round every beat). Stabs
  are exempt: their pattern is the point, and the groups describe it.
- **Recurring stab patterns (`group`).** Every tonal hit carries a 61-semitone spectral template; hits with cosine
  ≥ 0.82 form a group (≥ 4 members). A hit on a group's usual 16th step of the bar joins at ≥ 0.6, and at ≥ 0.35 when
  ≥ 70 % of the group sits on that step (the stab under a louder lead). `summary.signature[].bar_pattern` is the
  group's rhythm as a 16-step string (`.......x........` = the "a" of beat 2).
- **Grid.** Detection needs only a tempo; `beat_phase`, `offbeat` (phase 0.12–0.88), `beat` and `section_idx` are
  derived from the grid and derived again on every `accents.get`, so a grid edit moves them without a re-run.
- **Stems.** When the track's stems are in the stems cache (`perform_stems`, read only, never separated for this), the
  vocal stem decides `vocal_chop` versus `synth_stab` and the drums stem drives the roll detector; otherwise both come
  from the mix and `stems_used` is false. `SUMMIT_ACCENTS_STEMS=0` turns the stems off.

## Integration

- Analyzer `accents` on the core job queue (`AccentsAnalyzer` in `perform/analysis/src/core_adapter.rs`). It is **lazy**:
  not in `analysis.queue_missing`'s default kinds, so the library is never re-run in bulk. The first
  `accents.get {id}` for a track runs it and stores the blob; later reads return the stored one. The Grid & Cue editor
  asks when it opens a track, Perform only when its accent toggle is on.
- Cost: 134–482 ms a track (median 239 ms, 54 library tracks of 2–7.5 min, release build, M-series), about 1.1 ms per
  second of audio, excluding the decode. End to end in the app (decode + analysis + store) the Nimino track took 0.47 s.
- UI: `mac/Sources/Summit/GridEditor/AccentMarkers.swift`. Editor: a lane of ticks under the waveform (colour = kind,
  height = strength, opacity = confidence, cap = off-beat, bar = length, ramp = lead-in, letter = group), faint lines
  into the waveform, hover read-out, click to jump, a legend that hides kinds, the "Signature: …" line (tooltip: bar
  patterns, analysis time, stems or not), a run-again button, and an eye to hide the lane. Perform: the burst button
  next to the zoom buttons puts ticks on the zoomed waveforms; off by default, remembered.

## Eval

`perform/accentlab/` (research scripts, Python in a scratch venv, never at run time): `run.py` analyses library tracks
through `examples/accents_lab.rs`, `evalset.py` renders numbered spectrogram crops of every detection, records the
verdicts (`truth/verdicts.json`) and scores them, `gapscan.py` is an independent scan for dead stops.

**Everything below was judged by eye on spectrograms. Nothing was listened to.** "unsure" = could not be decided
from the picture and is left out of the precision. 12 library tracks (house, tech house, big room, hip-hop, pop,
a drumless vocal track), 40 kinds in the taxonomy, 10 kinds with detections.

| kind | true | false | unsure | precision (judged) | recall |
|---|---|---|---|---|---|
| `synth_stab` (group A only, 90 judged) | 58 | 7 | 25 | 0.89 | Nimino signature stab: 16 of 16 visible repeats (below) |
| `chord_hit` (48 of 83 judged) | 16 | 3 | 29 | 0.84 | not measured |
| `silence_gap` | 40 | 7 | 9 | 0.85 | 36 of 40 against the independent scan (0.90) |
| `bass_dropout` | 45 | 1 | 17 | 0.98 | not measured |
| `impact` | 90 | 4 | 18 | 0.96 | not measured |
| `sub_drop` | 4 | 0 | 0 | 1.00 (glides confirmed with a separate FFT) | not measured |
| `snare_roll_end` | 4 | 3 | 1 | 0.57 | 4 of 5 known |
| `crash` | 5 | 0 | 17 | not meaningful (17 of 22 undecided) | not measured |
| `riser_peak` | 1 | 2 | 2 | 0.33 | low (8 of 54 tracks had any) |
| `reverse_swell` | 3 | 6 | 9 | 0.33 | not measured |
| `stutter`, `vocal_chop` | - | - | - | no library examples judged | synthetic track only / untested |

The 7 false stabs are sung syllables in two vocal-led tracks (no stems). Recall is only real where there was an
independent reference: the dead-stop scan, the Nimino stab slots, and the synthetic track
(`synth_accent_track()`, where a stab pattern, a dead stop, an impact, a riser, a snare roll, a sub drop, a stutter and a crash are
planted and must be found: `perform/analysis/tests/accents.rs`).

### Nimino, "I Only Smoke When I Drink (Club Edit)" (127 BPM)

Group A = "off-beat synth stab ×17": the stab on the last 16th before beat 3 (beat phase 0.81, bar pattern
`.......x........`), once every 4 bars, ~100 ms long, centred near 580 Hz. It is found at 2.74, 10.30, 17.86, 25.42,
32.98, 40.54 s (intro), 93.45, 101.01, 108.57, 116.13 s (drop 1), 184.16, 191.72, 206.83, 221.96 s (drop 2) and
229.52, 237.08 s (outro): 16 hits that are all visible as the same harmonic stack, plus 201.18 s, one bar off the
4-bar slot, which may be a lead note (unsure). In the other 4-bar slots no stab is visible (breakdowns; under the
lead in 123–147 s and 169–177 s there is at most a trace 25 dB quieter). The track also gets 10 dead stops
(14.1, 63.3, 67.0, 70.9, 78.1, 82.2, 153.6, 157.4, 161.1, 210.8 s), 13 impacts and 9 bass drop-outs.

## Status and known limits

- Not verified by ear. Stems path (vocal chops, drum-stem rolls) compiles and is wired, but was not run on real stems.
- Stab density: a busy lead melody yields several hundred stabs in a track (median 170 accents a track, max 768).
  Consumers should key on `group`, `confidence` and `offbeat`, not on every tick.
- Voices pass as stabs without stems. `riser_peak`, `reverse_swell` and `crash` are weak or unproven: treat as hints.
- The drop itself is not an accent kind yet (`drop_hit`): take it from the structure sections.
