# EDL.md: the edit decision list (Director → renderer)

One JSON file per film. Written by `summit_director` (`perform/video/director/`, `Edl::to_json`, or `pe_video_direct`
over the FFI), read by the renderer and by the UI's inspect view. The Rust types in `director/src/edl.rs` are the
executable definition; `Edl::validate()` lists everything that must hold. `edl_version = 1`.

**Revision 3 of the Director (2026-12-19) changed no field of the format**: only the shot vocabulary (`name`) and the
`ease` labels (`ramp`, `hold_drift` are new; the renderer reads `timing`, not `ease`). Every camera is now in front of
the rig, level, 18–35 mm, f/4; `rig.kind` is `static`, `dolly` or `crane`; `path` is always `linear`; `rig.fixture` is
never set (the other values stay legal in the format).

**Revision 2 (2026-12-18, the user's redirect): the film is the show in real time, in an empty room.** Removed from the
format: `show_time` (speed ramps), `rig.shake`, `rig.foreground`, `look.crowd`, the `handheld` rig, and the transitions
`flash_white`, `whip` and `match_cut`. A reader that treats them as optional needs no change.

Samples: `director/samples/*.json` (three real tracks: Showcase full, Minimal full, Showcase 30 s highlight). Reference
camera values for a port: `director/testdata/vectors_edl.json` + `camera_vectors.json` (section 5).

## 1. Conventions

- **Space:** venue coordinates. Metres, x right (seen from the audience), y up, z towards the audience.
- **Real time:** the light show is always evaluated at the audio's time. For a frame at program time `t` inside a shot,
  `show_ms = src_start_ms + (t − out_start_ms)`. There is no other mapping.
- **Two clocks, both in milliseconds:** program time (`out_*`, `t_ms`: position in the video) and track time (`src_*`:
  position in the song). In a full cut they are equal. In a highlight the program is one or two pieces of the track back
  to back (`program.audio`).
- **Beats:** beat `b` is at track time `track.beat_offset_ms + b × 60000 / track.bpm`. Beat 0 is a downbeat; bar lines are
  every `beats_per_bar` beats. Every cut is on a bar line.
- **Lens:** `focal_mm` on a 36 mm wide sensor: `tan(hfov / 2) = 18 / focal_mm`, `tan(vfov / 2) = 18 / focal_mm / aspect`.
- Numbers are rounded to 0.001. Times compare equal within 0.011 ms.

## 2. The file

```jsonc
{
  "edl_version": 1,
  "generator": { "name": "summit-director", "version": "2.0", "style": "showcase", "seed": 1, "cut": "full" },  // style: showcase | minimal; cut: full | highlight
  "track": { "track_id": "8b6ac8ed59da42b4", "title": "Fine Day Anthem", "duration_ms": 215652.177, "bpm": 138.0,
             "beat_offset_ms": 2.0, "beats_per_bar": 4, "structure_from": "analysis" },   // analysis | show-sections | light
  "venue": { "name": "MAIN", "fixtures": 15, "summary": "10 wedge uplighters · 5 LED bars",
             "subject": [0, 1.9, 1.25],            // the middle of the light
             "line_z": 0.2,                        // the 180° line runs along x at this z
             "camera_bounds": [[-8.6, 0.15, -2.9], [8.6, 4.6, 15.6]] },   // every key's pos is inside this box
  "program": { "duration_ms": 215652.177, "aspect": 1.7777777777777777,
               "audio": [ { "out_start_ms": 0, "src_start_ms": 0, "src_end_ms": 215652.177,
                            "fade_in_ms": 0, "fade_out_ms": 0, "why": "the whole track" } ] },
  "look": { "haze": 1.0, "exposure": 0.0, "wet_floor": 0.6 },
  "shots": [ /* section 3 */ ],
  "overlays": [],                                  // empty unless titles were asked for (section 4.4)
  "notes": [ "structure from analysis" ]
}
```

`program.audio`: segments are back to back in program time and always play at speed 1. `fade_in_ms` / `fade_out_ms` are
gain ramps inside the segment (20 ms at a splice).

`look`: renderer dials, 1 = the renderer's default amount (`exposure` in stops). A shot may carry its own `look`, which
replaces the film's for that shot and blends across a dissolve. Today: a shot over a dim passage of the show asks for an exposure lift of up to +1.2 stops (DIRECTION.md section 4.4; never
on a blackout).

## 3. A shot

```jsonc
{
  "id": 3,
  "name": "low_wide",                  // shot vocabulary (DIRECTION.md section 3)
  "size": "wide",                      // wide | medium
  "out_start_ms": 27828.087, "out_end_ms": 34784.609,     // program time; shots tile 0..program.duration_ms exactly
  "src_start_ms": 27828.087, "src_end_ms": 34784.609,     // track time (same length, always)
  "start_beat": 64.0, "end_beat": 80.0,
  "section": "drop", "energy": 0.962,
  "rig": { "kind": "dolly" },          // static | dolly | crane | orbit | drone | beam_follow
                                       // + "fixture": 1252   venue fixture id the shot is about (always set for beam_follow)
  "path": "linear",                    // linear | spline
  "keys": [                            // the path in space, by progress u (first u = 0, last u = 1; one key = locked off)
    { "u": 0, "pos": [0, 0.45, 8.983], "look_at": [0, 2.3, 1.25], "focal_mm": 20, "aperture": 4.0, "focus_m": 7.952, "roll_deg": 0 },
    { "u": 1, "pos": [0, 0.5, 8.183],  "look_at": [0, 2.3, 1.25], "focal_mm": 20, "aperture": 4.0, "focus_m": 7.163, "roll_deg": 0 }
  ],
  "ease": "hold_drift",                // the profile the timing was sampled from, for people: in_out_sine | out_quad | linear | ramp | hold_drift | hold
  "timing": [                          // the path in time: at program time t_ms the move is at progress u
    { "t_ms": 27828.087, "u": 0,      "beat": 64.0, "rest": true },     // rest: the move is at rest here (zero velocity)
    { "t_ms": 28262.87,  "u": 0,      "beat": 65.0 },                   // … a key per beat, u = 0 until beat 72: the drop is held
    { "t_ms": 31306.348, "u": 0,      "beat": 72.0 },
    { "t_ms": 32175.913, "u": 0.1464, "beat": 74.0 },                   // then the drift
    { "t_ms": 33045.478, "u": 0.5,    "beat": 76.0 },
    { "t_ms": 34784.609, "u": 1,      "beat": 80.0, "rest": true }
  ],
  "transition_in":  { "kind": "cut", "duration_ms": 0 },
  "transition_out": { "kind": "cut", "duration_ms": 0 },   // always equal to the next shot's transition_in
  "look": { … },                       // optional
  "why": "Drop on the downbeat of bar 17 (0:27.8), 4 bars: hard cut from the push-in back out and down to a wide frame near the floor, looking up into the rig; held, then a slow drift in. 15 of 15 fixtures lit, moving; 100% of the light in frame.",
  "score": { "interest": 0.583, "coverage": 0.916, "lit_seen": 1.0 }
}
```

`aperture` is the f-number; `focus_m` the distance from the camera to the plane in focus (always written; the distance to
`look_at` except in a rack focus); `roll_deg` positive turns the horizon clockwise in the picture (almost always 0).

Rig limits (peak speed of the move, checked by `validate`): static 0.02 m/s, dolly 3, crane 2.5, orbit 3.5, drone 6,
beam_follow 2.5; the view direction turns at most 90°/s.

## 4. Evaluating a shot (exact)

Reference: `Shot::camera_at(t_ms)` in `director/src/edl.rs`.

### 4.1 Timing: `t_ms → u`

Monotone cubic Hermite (Fritsch–Carlson) through the timing keys `(t_i, u_i)`, clamped to the first and last key outside
their range.

- Secants `d_i = (u_{i+1} − u_i) / (t_{i+1} − t_i)`, steps `h_i = t_{i+1} − t_i`.
- Tangent `m_i`: 0 if the key has `rest: true`; at the first key `d_0`, at the last `d_{n−2}`; inside, 0 if
  `d_{i−1} × d_i ≤ 0`, else `(w1 + w2) / (w1 / d_{i−1} + w2 / d_i)` with `w1 = 2h_i + h_{i−1}`, `w2 = h_i + 2h_{i−1}`.
- In segment i with `x = (t − t_i) / h_i`:
  `u = (2x³ − 3x² + 1)u_i + (x³ − 2x² + x)h_i m_i + (−2x³ + 3x²)u_{i+1} + (x³ − x²)h_i m_{i+1}`, clamped to
  `[u_i, u_{i+1}]`.

Timing keys sit on beats (short moves) or bar lines (long ones).

### 4.2 Path: `u → camera`

Find the keys `k`, `k+1` around `u`; `s = (u − u_k) / (u_{k+1} − u_k)`.

- `path: "linear"`: `pos` and `look_at` interpolate linearly.
- `path: "spline"`: uniform Catmull-Rom per component through `P_{k−1}, P_k, P_{k+1}, P_{k+2}` (the first and last key
  doubled at the ends):
  `0.5 × (2P_k + (−P_{k−1} + P_{k+1})s + (2P_{k−1} − 5P_k + 4P_{k+1} − P_{k+2})s² + (−P_{k−1} + 3P_k − 3P_{k+1} + P_{k+2})s³)`.
  Spline keys are written evenly spaced in `u`.
- `focal_mm`, `aperture`, `focus_m`, `roll_deg` interpolate linearly in `s`.

There is nothing added on top of the path: no shake.

### 4.3 Camera basis

`f = normalize(look_at − pos)`. Up hint `(0, 1, 0)`, or `(0, 0, −1)` when `|f.y| > 0.999`. `r = normalize(f × hint)`,
`u = r × f`. With roll ρ: `r' = r cos ρ + u sin ρ`, `u' = −r sin ρ + u cos ρ`. A point `p` is at
`x = ((p − pos)·r') / z / (18 / focal_mm)`, `y = ((p − pos)·u') / z / (18 / focal_mm / aspect)`, `z = (p − pos)·f`; it is
in frame when `|x| < 1` and `|y| < 1`.

### 4.4 Transitions and overlays

A transition belongs to the cut between two shots; it is written on both.

| kind | at the cut time T (the incoming shot's `out_start_ms`), `d = duration_ms` |
|---|---|
| `cut` | hard cut at T. Every drop is one |
| `dissolve` | cross-dissolve in linear light from `T − d/2` to `T + d/2`. Both shots are evaluated outside their range: the timing clamps (the camera has arrived, or has not left yet) and the show runs on in real time |
| `dip_black` | fade to black over `d/2` before T, hard cut, fade up over `d/2` after. Only at a highlight's splice |
| `fade_in` | first shot only: from black over `d` from T |
| `fade_out` | last shot's `transition_out` only: to black over the last `d` |

Overlays (only when asked for; off by default):

```jsonc
{ "kind": "lower_third", "start_ms": 14213.043, "end_ms": 18213.043, "text": "10 wedge uplighters · 5 LED bars",
  "subtext": "MAIN rig", "position": "lower_left", "fade_ms": 300 }
```

`kind`: `title` | `lower_third` | `end_card`. `position`: `center` | `lower_left`. Program time; they never overlap.

## 5. Checking a port

`director/testdata/vectors_edl.json` is a Showcase full cut of a real track from Director revision 2 (22 shots, linear
and spline paths, rack focus, roll). It is kept as it is: the evaluator has not changed, and revision 3's films use
only linear paths, so the older file exercises more of it.
`camera_vectors.json` has, for every shot, nine rows at `t = out_start + i/8 × duration`:
`{ shot, t_ms, pos, look_at, focal_mm, aperture, focus_m, roll_deg, show_ms }` from the reference evaluator. A port
should match to 1e-6. Regenerate with:

```
heavy cargo run -p summit_director --example direct -- --track 8b6ac8ed59da42b4 \
    --out /tmp/vectors_edl.json --vectors /tmp/camera_vectors.json      # today's vocabulary; do not overwrite the testdata
```

## 6. For the renderer and the Producer

1. **Empty room.** No crowd, no DJ, no people anywhere. `look.crowd` and `rig.foreground` no longer exist.
2. **Cameras stay in front of the rig**, between 5 and 9.5 m from its middle, 0.2 to 3 m off the floor (`floor_wide`
   at 22 cm, `low_wide` at 45 cm). Nothing may stand in the way between the front row and the back of the room.
3. **The floor is in every frame.** Wet-floor reflections and the pools of light under the beams fill the lower part
   of the low wides.
4. **Haze** dense enough that the beams read whole from 22 cm off the floor at 18 mm. Depth of field no longer matters
   to the Director: every shot is f/4 focused on the rig.
5. The truss (y = 4.0, z = 0.9) is in the top of every wide frame.
6. **Options** (`summit_director::Options`, and `pe_video_direct`'s JSON): `style` is now `"showcase"` (default) or
   `"minimal"`; `cut` is `"full"` (default) or seconds; `overlays` defaults to **false**. `summit_director::STYLES` lists
   the two ids with display names. The FFI rejects ids not in `STYLES`, so callers still sending `"festival"`, `"club"`,
   `"architectural"` or `"hype"` must change.
