# EDL.md: the edit decision list (Director → renderer)

One JSON file per film. Written by `summit_director` (`perform/video/director/`, `Edl::to_json`), read by the renderer
and by the UI's inspect view. The Rust types in `director/src/edl.rs` are the executable definition; `Edl::validate()`
lists everything that must hold. Version: `edl_version = 1`. Fields are only ever added.

Samples: `director/samples/*.json` (three real tracks × four styles/cuts). Reference camera values for a port:
`director/testdata/vectors_edl.json` + `camera_vectors.json` (section 6).

## 1. Conventions

- **Space:** venue coordinates. Metres, x right (seen from the audience), y up, z towards the audience. Same as the
  venue file and RENDER.md.
- **Two clocks, both in milliseconds:**
  - **program time** (`out_*`, `t_ms`): position in the finished video, from 0;
  - **track time** (`src_*`, `show_ms`): position in the song.
  In a full cut they are equal. In a highlight the program is pieces of the track back to back (`program.audio`).
- **Beats:** beat `b` is at track time `track.beat_offset_ms + b × 60000 / track.bpm`. Beat 0 is a downbeat; bar lines are
  every `beats_per_bar` beats. Beats can be negative (before the first downbeat).
- **Lens:** `focal_mm` on a 36 mm wide sensor: `tan(hfov / 2) = 18 / focal_mm`. The vertical field follows from the output
  aspect (`program.aspect`): `tan(vfov / 2) = 18 / focal_mm / aspect`.
- Numbers are rounded to 0.001. Times compare equal within 0.011 ms.

## 2. The file

```jsonc
{
  "edl_version": 1,
  "generator": { "name": "summit-director", "version": "1.0", "style": "festival", "seed": 1, "cut": "full" },  // cut: "full" | "highlight"
  "track": { "track_id": "8b6ac8ed59da42b4", "title": "Fine Day Anthem", "duration_ms": 215652.177, "bpm": 138.0,
             "beat_offset_ms": 2.0, "beats_per_bar": 4, "structure_from": "analysis" },   // "analysis" | "show-sections" | "light"
  "venue": { "name": "MAIN", "fixtures": 15, "summary": "10 wedge uplighters · 5 LED bars",
             "subject": [0, 1.9, 1.25],            // the middle of the light: what cameras frame by default
             "line_z": 0.2,                        // the 180° line runs along x at this z
             "camera_bounds": [[-8.6, 0.15, -2.9], [8.6, 4.6, 15.6]] },   // every key's pos is inside this box
  "program": { "duration_ms": 215652.177, "aspect": 1.7777777777777777,
               "audio": [ { "out_start_ms": 0, "src_start_ms": 0, "src_end_ms": 215652.177,
                            "fade_in_ms": 0, "fade_out_ms": 0, "why": "the whole track" } ] },
  "look": { "haze": 1.0, "exposure": 0.0, "crowd": 1.0, "wet_floor": 0.6 },
  "shots": [ /* section 3 */ ],
  "overlays": [ /* section 5 */ ],
  "notes": [ "structure from analysis" ]
}
```

`program.audio`: segments are back to back in program time and always play at speed 1. `fade_in_ms` / `fade_out_ms` are
gain ramps inside the segment (20 ms at a splice: click-free, still a hard cut on the bar).

`look`: renderer dials, 1 = the renderer's default amount (`exposure` is in stops, 0 = none). A shot may carry its own
`look`, which replaces the film's for that shot and blends across a dissolve.

## 3. A shot

```jsonc
{
  "id": 8,
  "name": "hero_wide",                 // shot vocabulary (DIRECTION.md section 3)
  "size": "wide",                      // wide | medium | close | macro
  "out_start_ms": 27828.087, "out_end_ms": 31306.348,     // program time; shots tile 0..program.duration_ms exactly
  "src_start_ms": 27828.087, "src_end_ms": 31306.348,     // track time heard under the shot (same length)
  "start_beat": 64.0, "end_beat": 72.0,
  "section": "drop", "energy": 0.962,
  "rig": { "kind": "dolly" },          // static | dolly | crane | orbit | handheld | drone | beam_follow
                                       // + "fixture": 1252        venue fixture id the shot is about (always set for beam_follow)
                                       // + "shake": { … }         section 4.3
                                       // + "foreground": "crowd"  optional dressing: out-of-focus heads and hands at the bottom of frame
  "path": "linear",                    // linear | spline
  "keys": [                            // the path in space, by progress u (first u = 0, last u = 1; one key = locked off)
    { "u": 0, "pos": [0, 2.6, 7.55],  "look_at": [0, 2.1, 1.25], "focal_mm": 18, "aperture": 4.0, "focus_m": 6.32,  "roll_deg": 0 },
    { "u": 1, "pos": [0, 2.6, 6.334], "look_at": [0, 2.1, 1.25], "focal_mm": 18, "aperture": 4.0, "focus_m": 5.109, "roll_deg": 0 }
  ],
  "ease": "out_expo",                  // the profile the timing was sampled from, for people; the renderer uses "timing"
  "timing": [                          // the path in time: at program time t_ms the move is at progress u
    { "t_ms": 27828.087, "u": 0,      "beat": 64.0 },
    { "t_ms": 28045.478, "u": 0.3203, "beat": 64.5 },
    …
    { "t_ms": 31306.348, "u": 1,      "beat": 72.0 }       // "rest": true where the move is at rest (zero velocity)
  ],
  "show_time": [ … ],                  // optional speed ramp, section 4.4
  "transition_in":  { "kind": "flash_white", "duration_ms": 400 },
  "transition_out": { "kind": "cut", "duration_ms": 0 },   // always equal to the next shot's transition_in
  "look": { … },                       // optional
  "why": "Drop on the downbeat of bar 17 (0:27.8): hard cut from the macro shot to the widest frame, dead centre, pushing in, with a white flash. 15 of 15 fixtures lit; 90% of the light in frame.",
  "score": { "interest": 0.59, "coverage": 0.904, "lit_seen": 1.0 }
}
```

Key fields: `aperture` is the f-number; `focus_m` the distance from the camera to the plane in focus (the Director
always writes it; it is the distance to `look_at` except in a rack focus); `roll_deg` positive turns the horizon
clockwise in the picture.

Rig limits (peak speed of the move, checked by `validate`): static 0.02 m/s, dolly 3, crane 2.5, orbit 3.5, handheld 2,
drone 6, beam_follow 2.5; the view direction turns at most 90°/s.

## 4. Evaluating a shot (exact)

Reference: `Shot::camera_at(t_ms)` and `Shot::show_ms_at(t_ms)` in `director/src/edl.rs`.

### 4.1 Timing: `t_ms → u`

Monotone cubic Hermite (Fritsch–Carlson) through the timing keys `(t_i, u_i)`, clamped to the first and last key outside
their range.

- Secants `d_i = (u_{i+1} − u_i) / (t_{i+1} − t_i)`, steps `h_i = t_{i+1} − t_i`.
- Tangent `m_i`: 0 if the key has `rest: true`; at the first key `d_0`, at the last `d_{n−2}`; inside, 0 if
  `d_{i−1} × d_i ≤ 0`, else the weighted harmonic mean `(w1 + w2) / (w1 / d_{i−1} + w2 / d_i)` with `w1 = 2h_i + h_{i−1}`,
  `w2 = h_i + 2h_{i−1}`.
- In segment i with `x = (t − t_i) / h_i`:
  `u = (2x³ − 3x² + 1)u_i + (x³ − 2x² + x)h_i m_i + (−2x³ + 3x²)u_{i+1} + (x³ − x²)h_i m_{i+1}`, clamped to
  `[u_i, u_{i+1}]`.

Timing keys sit on beats and half beats (`beat`), so the camera's surges land on the kick.

### 4.2 Path: `u → camera`

Find the keys `k`, `k+1` around `u`; `s = (u − u_k) / (u_{k+1} − u_k)`.

- `path: "linear"`: `pos` and `look_at` interpolate linearly.
- `path: "spline"`: **uniform Catmull-Rom** per component through `P_{k−1}, P_k, P_{k+1}, P_{k+2}` (the first and last
  key are doubled at the ends):
  `0.5 × (2P_k + (−P_{k−1} + P_{k+1})s + (2P_{k−1} − 5P_k + 4P_{k+1} − P_{k+2})s² + (−P_{k−1} + 3P_k − 3P_{k+1} + P_{k+2})s³)`.
  Spline keys are written evenly spaced in `u`.
- `focal_mm`, `aperture`, `focus_m`, `roll_deg` always interpolate linearly in `s`.

### 4.3 Shake

`"shake": { "pos_amp_m": 0.05, "rot_amp_deg": 0.7, "freq_hz": 3.2, "phases": [φ0 … φ5] }`. With `τ = t_ms / 1000`
(program time) and `w(φ) = (sin(2π f τ + φ) + 0.5 sin(2π × 2.17 f τ + 1.3φ + 1)) / 1.5`:

- `pos[i] += pos_amp_m × w(φ_i)` for i = 0, 1, 2;
- `look_at[i] += |look_at − pos| × tan(rot_amp_deg) × w(φ_{i+3})`.

The lengths are taken before the shake is added.

### 4.4 Speed ramps: `show_time`

The light show is evaluated at **track time `show_ms`**, which is not always the time of the audio:

- no `show_time`: `show_ms = src_start_ms + (t_ms − out_start_ms)` (in sync);
- with `show_time`: keys `(t_ms, show_ms)`, piecewise linear, non-decreasing, first key at `out_start_ms`, last at
  `out_end_ms` with `show_ms = src_end_ms`, so **every ramp lands back in sync at the cut**.

Example, the hang before the drop at 27828 ms (138 BPM, one beat = 435 ms):
`[{26958.522 → 26958.522}, {27393.304 → 27393.304}, {27741.13 → 27515.044}, {27828.087 → 27828.087}]`.

Two uses today: the **hang** (the show slows to about a third through the last beat before a drop, then catches up on the
downbeat) and the **hyperlapse** (40 s of show in one shot). The audio is never warped. Motion blur should use the
warped time: a frame's shutter interval is `[show_ms(t), show_ms(t + shutter)]`. Because rendering is offline, slow
motion needs no higher capture rate; the renderer just samples the show more finely.

### 4.5 Camera basis

`f = normalize(look_at − pos)`. Up hint `(0, 1, 0)`, or `(0, 0, −1)` when `|f.y| > 0.999`. `r = normalize(f × hint)`,
`u = r × f`. With roll ρ: `r' = r cos ρ + u sin ρ`, `u' = −r sin ρ + u cos ρ`. A point `p` is at
`x = ((p − pos)·r') / z / (18 / focal_mm)`, `y = ((p − pos)·u') / z / (18 / focal_mm / aspect)`, `z = (p − pos)·f`; it is
in frame when `|x| < 1` and `|y| < 1`.

### 4.6 Transitions

A transition belongs to the cut between two shots; it is written on both (`transition_out` of one = `transition_in` of
the next).

| kind | at the cut time T (the incoming shot's `out_start_ms`) |
|---|---|
| `cut` | hard cut at T |
| `match_cut` | hard cut at T; same framing, different subject (the director exempts it from the 30° rule) |
| `dissolve` | cross-dissolve in linear light from `T − d/2` to `T + d/2`. Both shots are evaluated outside their range: the timing clamps (the camera has arrived or not yet left), shake and show time run on |
| `flash_white` | hard cut at T at the peak of a white-out: attack over the last `d/4` before T, decay over `3d/4` after |
| `dip_black` | fade to black over `d/2` before T, hard cut, fade up over `d/2` after |
| `whip` | motion-blurred swish centred on T, lasting `d`; the shot changes at the peak. Direction: the renderer's choice (suggested: towards the incoming camera's x) |
| `fade_in` | first shot only: from black over `d` from T |
| `fade_out` | last shot's `transition_out` only: to black over the last `d` |

`d = duration_ms`. A transition is never longer than its incoming shot.

## 5. Overlays

```jsonc
{ "kind": "lower_third", "start_ms": 13913.043, "end_ms": 17913.043, "text": "10 wedge uplighters · 5 LED bars",
  "subtext": "MAIN rig", "position": "lower_left", "fade_ms": 300 }
```

`kind`: `title` | `lower_third` | `end_card`. `position`: `center` | `lower_left`. Program time. They never overlap.
Empty when the film is made without overlays. Typography is the Producer's (Summit's type, no boxes, a hairline at
most); the text may be replaced (artist and title from the library, EN/JA).

## 6. Checking a port

`director/testdata/vectors_edl.json` is a real 30 s Hype highlight (19 shots, with spline paths, four shaken shots, a match-cut run, a hang and a drop). `camera_vectors.json` has, for every shot, nine rows at `t = out_start + i/8 × duration`:
`{ shot, t_ms, pos, look_at, focal_mm, aperture, focus_m, roll_deg, show_ms }` from the reference evaluator, shake
included. A port should match to 1e-6. Regenerate with:

```
heavy cargo run -p summit_director --example direct -- --track 8b6ac8ed59da42b4 --style hype --cut 30 \
    --out video/director/testdata/vectors_edl.json --vectors video/director/testdata/camera_vectors.json
```

## 7. For the renderer: differences from RENDER.md draft 1

The draft decoder in RENDER.md section 4 and this format differ. The Director's requests, most important first:

1. **Show time ≠ frame time.** RENDER.md says the lights are always sampled at the frame's track time. Please sample
   them at `shot.show_ms_at(t)` (section 4.4). Without it the hang and the hyperlapse do nothing; everything else still
   works, so this can come second.
2. **Program time and `program.audio`.** A highlight's shots carry both program and track ranges. The frame index maps to
   program time; the show is sampled at track time.
3. **Timing and path** as in 4.1–4.2: per-shot timing keys on a monotone cubic instead of one `ease` + `speed`; `u` on
   keys; uniform (not centripetal) Catmull-Rom. If centripetal is much easier, say so and I will switch the reference;
   with evenly spaced keys the two differ by millimetres.
4. **Names:** `look_at` (not `target`), `focal_mm`, `aperture`, `focus_m`, `roll_deg`, milliseconds, `transition_in`
   with `kind` and `duration_ms`. Roll sign and the flash's ¼ attack follow RENDER.md.
5. **Shake** as in 4.3 (explicit phases instead of a seed), so the Director's framing check and the film agree.
6. **Crowd vs camera.** Riser, crane, drone and dolly cameras are at 2.6 m or higher over the crowd area, so heads never
   block them. Cameras at crowd height on purpose: `crowd_pov` (1.6 m, wants `foreground: "crowd"`), `dutch_drop`
   (2.15 m, held overhead), and the first second of `crane_rise` (1.7 m, rising out of the crowd). Please keep crowd
   members out of a 0.6 m radius around any camera. `low_beam`, `rack_focus`, `macro_lens`, `beam_ride` live in the pit
   (z < 3.6) and `silhouette` behind the booth.
7. **What makes these shots work:** haze dense enough that beams read from 22 cm off the floor (`low_beam`) and from
   inside a beam (`beam_ride`); depth of field that honours `aperture` and `focus_m` (the rack focus is nothing
   without it: 85 mm f/1.8, focus pulled from 1.4 m to 10 m); lens glow on the macro; `top_down` sits at y = 4.55, under
   the ceiling and above the truss (y = 4.0, z = 0.9), which will cross the frame: if that looks bad, tell me and I
   will move the camera to z > 1.5.
8. `look` (film and per shot) uses your four dials unchanged.

`Summit --video-info` is welcome; the Director currently takes the room from `VizScene`'s constants
(`director/src/stage.rs`, `Room::default`) and the fixtures from the venue file with `VizScene.defaultAim`.
