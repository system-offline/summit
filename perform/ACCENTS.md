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
    "source": "active"          // "active" (the track's active grid) | "estimated" (no grid: found here)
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
| `group` | string? | Recurring-motif id: `"A"`, `"B"`, … (`"A"` = the most frequent). Every repeat of one sound has the same id; absent for one-offs. Ids are per track. |
| `section_idx` | i32 | Index into the track's stored sections (`segments.list` with `level = "section"`, by start time); -1 when the track has none. |
| `lead_ms` | f64? | For landing kinds: how long the lead-in (riser, swell, roll) ran before `t_ms`. Absent otherwise. |

### `Summary`

```jsonc
{
  "signature": [                // recurring groups, most frequent first (at most 8)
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
