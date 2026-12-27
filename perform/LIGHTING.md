# Summit Lighting — design

Decided 2026-12-17 with the user. Lighting is a **subsystem of Summit's Mac app** (not Android/JM21): music and lights
in one app, SoundSwitch no longer needed. Background research: `SOUNDSWITCH.md`.

## What the user wants

- Click (or right-click) **any** track → "Generate light show" → a scripted show is generated **in seconds** and can
  play immediately. Everything the user had in SoundSwitch was auto-scripted, so Summit's own auto-scripter replaces it.
- Tracks without a generated show still get lights: Summit's own **autoloops** that follow the beat.
- **Zero cost when off:** with Lighting disabled, no thread, no timer, no analysis, no device I/O, no memory beyond
  the code. Turning it on starts it; turning it off tears it all down.
- Venue: the user's SoundSwitch **MAIN** venue (10 wedges + 5 bars). Hardware: **SoundSwitch Control One** (USB).
  Personal use only; SoundSwitch format stays at 2.10.3.
- **Mac only.** Nothing lighting-related builds into Android (`perform_jni` must not link it).

## Shape

```
perform/lighting  (Rust crate `perform_lighting`, macOS only; linked into perform/ffi behind a cargo feature)
 ├─ venue      Venue / Fixture / Channel model; import of SoundSwitch venues (SoundSwitchVenues.bin → MAIN)
 ├─ analysis   per-track lighting analysis from decoded PCM: beats/downbeats (uses the engine's grid), phrases
 │             and sections (intro/build/drop/break/outro), energy per band, onsets; target < 2 s per 6-min track
 ├─ show       Show = timeline of cues per fixture group (time-based, ms) + metadata; generator from analysis
 │             (deterministic, seeded; style presets); autoloop generator (beat-relative, endless)
 ├─ import     optional: SoundSwitch .ssfile → Show (decoder from SOUNDSWITCH.md research)
 ├─ render     44 Hz render thread: both decks' shows at their deck positions/rates, mixed by deck volume ×
 │             crossfader (or "follow master deck"), blackout/master dimmer, → DMX universes (512 ch each)
 └─ output     Art-Net (UDP, LightViz for testing), Enttec DMX USB Pro (serial), SoundSwitch Control One (if usable)
```

- The engine already decodes each loaded track to PCM and knows BPM/beat offset → analysis runs on that buffer
  on a worker thread when the user asks (or automatically on load when "auto-generate" is on).
- Shows are stored per track under `~/summit/data/lighting/shows/<track_id>.json` (small, versioned schema), so a
  show generated once loads instantly next time; regenerate with a different style any time.
- The render thread never touches the audio thread: it reads the engine's lock-free deck frame (position, rate,
  playing, loop, volume, crossfader) like the UI does.

## C ABI (in perform/ffi, feature `lighting`)

`pe_light_enable(h, venue_json|path)` / `pe_light_disable(h)` (frees everything), `pe_light_generate(h, track_path,
bpm, beat_offset, style, &job)` + `pe_light_job_progress`, `pe_light_load_show(h, deck, show_json)`,
`pe_light_set_output(h, kind, target)`, `pe_light_frame(h, *LightFrame)` (status, fps, per-fixture current colour
and intensity for the UI preview), `pe_light_command(h, json)` (blackout, master dimmer, style, follow mode).
Exact signatures: see "Lighting engine (as built)" below.

## Mac UI (Sources/Summit/Lighting/ + small hooks)

- Sidebar entry **Lighting** (only shown on Mac — it's the only build): on/off switch (off = zero cost), venue view
  with a live 2D preview of the fixtures, output picker (Control One / Enttec / Art-Net / none) with status,
  blackout + master dimmer, style presets, the generated show's timeline with detected sections (the "why" view).
- Track context menu: **Generate light show** / **Regenerate…** (style) / **Remove light show**; progress inline;
  a small lights badge on tracks that have a show (Library, Perform browser).
- Perform: deck headers show the show state (generated / autoloop / none); a compact live preview strip.

## Safety

- Never send DMX to real fixtures in automated tests; Art-Net to localhost/LightViz only. Real output only when
  the user turns Lighting on and picks a real output in the UI.
- SoundSwitch files are read-only. The music library is read-only.

### Flash limit (`perform/lighting/src/flash.rs`)

The last step before DMX, whatever the decks, pads, Control One or pixel patterns ask for. Default 3 a second; 3 / 5 /
no limit beside Master on the Lighting screen (`{"type":"flash_limit","per_s":3}`, 0 = off).

- A flash = a light rising by a tenth of its range out of a dip as deep (brightness = the strongest emitter). It counts
  when a quarter of the rig does it together (within 80 ms), or when the rig's mean level does. Saturated red counts by
  itself at half the rise and half the area. Window 1.025 s.
- Over the limit, the lights that are too fast become a pulse on the beat (or the slowest musical step that fits),
  holding the brightest look asked for and falling to 30 %. The others play on, unless the whole rig is over.
- Shows are written to stay inside it (`GenParams.flash_limit`): when two hits a beat would be over the limit, moves walk
  with the kick (`MotionFx.walk`), Groove's notes between beats go to one light at a time, bar patterns light a segment
  once a beat. `GenParams::hit_beats(bpm)` is the shortest time between two hits of the same lights (half a beat on
  slow tracks, a beat, two on the fastest); pulses, drum fills and bar patterns keep to it after Chase speed. In a
  build (`BuildParams.pace`) the runs across the stage get quicker and sharper, each light hit once a run. Made while the limit is 5 or off, they may hit faster. Tests: `looks.rs`, `robot_found.rs`.
  `cargo run -p perform_lighting --example limited` lists the sections of saved shows that the limit holds back.
- The lighting robot (`perform/ffi/tests/robot_lights.rs`) plays decks and pads at random against the real engine and
  renderer and shrinks what breaks a rule to the fewest presses; `a_long_night` (ignored) is the long hunt.
- It lowers the risk for photosensitive people; it cannot rule it out, and it has not been measured on the real rig.

### Breakdown moments (`perform/lighting/src/moments.rs`)

`summit_analysis::breakdown` (BREAKDOWN.md) is computed from the analysis while generating (no job). Builds climb half
with the clock, half with the riser. Bass out narrows the lit width by the size of the change and hits when it returns;
low-end moments under 0.45 are ignored. Stops go black, fills run along the bars, second hits land in drops and
choruses. No breakdown = the show as before. Big moments off = none of it, Blackout off = no black stops.

## Show schema v1 (as built, `perform/lighting/src/show.rs`)

Stored as `~/summit/data/lighting/shows/<track_id>.json` (`Show::save` / `Show::load`, atomic write).
Generators produce it; the renderer plays it. Fields are only ever added (with serde defaults); `version` ≤
`SHOW_VERSION` (1) is accepted.

```jsonc
{
  "version": 1,
  "meta": {
    "track_id": "0524ab2ce9404baa", "track_path": "/…/Good Time.mp3", "title": "Good Time",
    "duration_ms": 207000, "bpm": 126.0,          // track's native BPM (rate 1.0); 0 = unknown → 120 assumed
    "beat_offset_ms": 312.0,                      // track time of beat 0 (a downbeat)
    "beats_per_bar": 4, "style": "club",
    "generator": "summit-autoscript", "generator_version": "1.0", "seed": 7, "created": 1797500000,
    "venue": "MAIN", "notes": ["…"]
  },
  "timebase": "beats",            // "ms" | "beats": unit of every cue/section time and fade in this show
  "loop_beats": 16,               // optional: endless pattern (autoloop), time wraps modulo this
  "sections": [ { "start": 0, "end": 64, "kind": "intro", "label": "Intro", "energy": 0.3,
                  "why": "kick absent, pads only → slow blue wash" } ],
  "tracks": [                      // one per fixture group, layered in order (later wins, LTP)
    { "group": "wedges",          // venue group name | "all" | "fixture:<id>"
      "cues": [ {
        "start": 64, "end": 96,
        "color": {"r":255,"g":40,"b":0, "w":0,"a":0,"uv":0},   // w/a/uv optional
        "color_to": {"r":0,"g":0,"b":255},                    // optional: linear fade across the cue
        "intensity": 1.0, "intensity_to": 0.2,                // optional ramp
        "fade_in": 0.5, "fade_out": 1,                         // intensity envelope, timebase units
        "strobe": {"every_beats": 0.25, "duty": 0.5},         // or {"hz": 10}
        "effect": {"type": "chase", "colors": [{…},{…}], "step_beats": 1, "spread": 1,
                   "direction": "forward|backward|ping_pong|random", "fade": 0.2}
      } ] } ]
}
```

- Effects (`effect.type`), periods always in beats of the track grid, fixture order = group order:
  `chase` (colours step per `step_beats`, fixture i offset `spread·i` steps, `fade` 0 hard..1 crossfade),
  `run` (one fixture lit per step, `tail`, `floor`), `pulse` (`every_beats`, `decay`, `min`, `spread`),
  `rainbow` (`cycle_beats`, `spread`), `alternate` (`colors[0..2]`, `every_beats`), `sparkle` (`every_beats`, `density`).
- `section.kind`: intro, verse, chorus, build, drop, break, bridge, outro, other.
- Generator entry point: `perform_lighting::generate::generate(&Analysis, style: &str) -> Show` and
  `perform_lighting::analysis::analyze(&AnalysisRequest, progress, cancel) -> Result<Analysis, String>`. Both files are
  placeholders owned by the auto-scripter agent, which replaces them wholesale (keep the names and signatures; add
  fields freely). `generate::STYLES` lists the style presets for the UI (club only).
- Group names a generator should use for MAIN: `all`, `wedges` (10 Rockwedges, stage order), `bars` (5 LED bars).

## Lighting engine (as built, 2026-12-17)

### Crate layout (`perform/lighting`, `perform_lighting`)

| File | What |
|---|---|
| `show.rs` | Show schema v1 (above) + evaluation: `CompiledShow` (times → ms, sorted cues, binary search), `eval_cue` (colour/intensity ramps, fades, software strobe, effects) |
| `venue.rs` | Venue / Fixture / Channel / Group model, JSON in `~/summit/data/lighting/venues/<name>.json`, `resolve_group`, patch `check()` |
| `soundswitch/` | read-only importers: `container.rs` (AA AA 09 55 v3, Qt strings), `venues.rs` (SoundSwitchVenues.bin → Venue), `ssfile.rs` (.ssfile → Show; TrackMap GUID ↔ path), `mod.rs` (active project from SoundSwitch's prefs) |
| `autoloop.rs` | Summit's own autoloops `dynamic`, `upbeat`, `smooth`, `random`: beat-relative shows with `loop_beats` |
| `render.rs` | `Renderer`: per deck show/autoloop at the (extrapolated) position, mix, master/blackout, DMX layout |
| `output/` | `DmxOutput` trait; `artnet.rs` (ArtDMX over UDP), `enttec.rs` (USB Pro framing over a `SerialIo`, raw termios on macOS), `control_one.rs` (SoundSwitch Control One / Micro DMX over USB, nusb) |
| `system.rs` | `LightingSystem` (44 Hz thread, start/drop), `DeckSource` trait, `Status` |
| `jobs.rs` | generate jobs (analyse → generate → save) on worker threads, progress, cancel |
| `analysis.rs`, `generate.rs` | auto-scripter (other agent) |
| `research/` | the SoundSwitch research decoders (Python/Node) + README |
| `examples/` | `ss_venue` (print/save a venue), `lightviz_run` (Art-Net demo), `cpu` (on/off CPU) |

### Venue schema v1 (`venues/<name>.json`)

```jsonc
{ "version": 1, "name": "MAIN", "source": "SoundSwitch: …/SoundSwitchVenues.bin",
  "fixtures": [ { "id": 1246, "name": "Rockwedge LED 54W RGBWA+UV - 1", "kind": "wedge|bar|par|mover|effect|other",
      "profile": "Rockwedge LED 54W RGBWA+UV", "maker": "Rockville", "mode": "Mode 2",
      "universe": 1, "address": 1,                 // 0-based universe (Art-Net; SoundSwitch "Universe One" = 0), 1-based address
      "channels": [ { "offset": 0, "kind": "intensity", "name": "Intensity", "default": 0 }, … ],
      "cells": 1, "position": [-4.5, 0, 2], "beam_angle": 30 } ],   // metres, x right, y up, z to audience
  "groups": [ { "name": "wedges", "fixtures": [1246, …] }, { "name": "bars", "fixtures": [1404, 1403, 1400, 1401, 1402] } ],
  "notes": ["…import assumptions…"] }
```

Channel kinds: intensity, red, green, blue, white, amber, uv, strobe, function, function_speed, pan, pan_fine, tilt,
tilt_fine, gobo, color_wheel, other. DMX mapping: fixtures with an intensity channel get colour at full and the
dimmer carries intensity; fixtures without one get colour × intensity. Strobe/function/movement channels rest at
`default` (strobes are done in software by gating intensity).

**MAIN as imported** (matches SOUNDSWITCH.md): 10 Rockwedges, ids 1246–1255, universe 1 @ 1, 11 … 91, Mode 2 = 10 ch
(Intensity, R, G, B, **White, Amber**, UV, Strobe, Function, Function Speed; the profile lists Amber before White but
the offsets say W = 4, A = 5); 5 bars, ids 1400–1404, universe 0 @ 268, 260, 207, 154, 101. **Correction to the
research:** SoundSwitch's bar profile ("224LED RGB 3IN1 Indoor Bar", OPPSK) has one 8-ch mode (Intensity, R, G, B,
Built In Effects, LED Segment, Static Color, Strobe), not 53 ch. That fits the patch (260 + 8 = 268, no overlap) and
LightViz's scene4 (`oppskbar_8ch`). The odd address 268 is real (bar "Center"). The Control One drives two universes
("Universe One & Two" in SoundSwitch's log).

SoundSwitchVenues.bin decode (`soundswitch/venues.rs` header has the byte layout): venue name → profiles (name,
maker, GUID, modes = channel records with type id + offset, then "Cell n", "SSON", mode name) → patch records
("Fixture N"; GUID at +0xBA, flag, universe, address, mode id) → instances (id, name). Still inferred: instance ↔
patch link (by order within a profile, consistent in MAIN and home), and mode choice when a profile has several
(largest mode that fits the address spacing; the patch's mode id isn't linked to a mode yet).

### Renderer

- 44 Hz thread (`summit-lighting`), absolute deadlines (no drift, no burst after a stall). Each frame: read the
  engine's `Frame` (same path as `pe_frame`; the audio thread is never touched), extrapolate each playing deck's
  position from the snapshot's host time (`pos + dt × rate`, wrapped inside an active loop), evaluate.
- Per deck: the show bound to the deck's load generation (loading another track drops it), else the selected
  autoloop locked to the deck's grid (bpm, beat_offset; 120 BPM if unknown), else dark.
- **Mix: the lights follow the mix by themselves** (`lighting/src/mix.rs`, all four decks, `Settings.follow = Auto`,
  the default). Nothing to operate: no crossfader, no deck reserved, the same with any controller because Summit is
  the mixer. Every frame, from each deck's channel strip (`DeckInput.mix`: fader, EQ, filter, stems, crossfader side,
  platter speed) and the show's section at the playhead:
  - *presence* (how loud the deck is in the room: band gains × what the section has per band, ^0.6) and *dominance*
    (the same weighted 0.7 / 0.2 / 0.1 low / mid / high: who owns the bass owns the mix). A deck under 3–6 %
    presence is out: fader down, cut, killed, crossfaded out, stopped → no light, whatever its cue button says.
  - **roles**: one *lead* (colours, sections, builds, drops, movement, the beat clock, fog before drop); one *second*
    primary (the other track of the blend); the rest are *layers*. A deck is a layer when the user says so, or by
    evidence: a file under 40 s, a loop ≤ 16 beats already running when it came into the mix, stems down to drums /
    vocals, no generated show next to a deck that has one. Evidence never demotes the deck that leads.
  - **handover**: the lead moves when another primary owns 1.25× more of the mix (the bass swap; lows in / lows cut;
    a fader coming down in a long blend), on that deck's next beat (at once if the swap was on the beat, 0.6 s at
    most), not again within 2 s. Both basses up = ratio 1 = the lead stays. A lead nobody hears for 0.7 beat gives
    the look to the other track, else to a layer that is all there is to hear (which hands it on to the next track
    in at once). `Settings.hold = Some(deck)` pins it.
  - **blend**: the second primary's show enters on a share of the fixtures, outside in and symmetric per fixture
    kind (`mix::Shares`): half the rig when fully in, more when its show carries more of the room than the lead's,
    all of it while the lead is not heard. On its fixtures the brighter of the two wins, so the rig is never darker
    than the lead alone.
  - **drive**: the lead's show runs at the level of the most present show in the room (presence × section energy),
    not at its own fader.
  - **layers**: their show's intensity on top as pulses on their own beat (≤ 0.5), in the lead's colours.
  - Paused decks only count when nothing plays (static preview at the playhead).
  Optional modes: `Faders` (every deck's show weighted volume² × crossfader curve; intensity = min(1, Σ wᵢ·Iᵢ),
  colour = Σ wᵢ·Iᵢ·cᵢ / Σ wᵢ·Iᵢ) and `Loudest` (only the heaviest deck, 0.1 hysteresis). Yardstick:
  `lighting/tests/mixeval` (`cargo run --release -p perform_lighting --example mix_eval`); what each setup can tell
  the lights: `MIX_INPUTS.md`.
- Master dimmer, blackout → DMX universes (only the venue's universes) → output. Off: a blackout frame, then the
  output is closed.

### C ABI (perform/ffi feature `lighting`, default on; header `perform_engine.h`, lighting section)

`pe_light_enable(h, venue)` (NULL = MAIN; name | path | JSON; imports from SoundSwitch on first use) /
`pe_light_disable` / `pe_light_enabled`; shows: `pe_light_load_show(h, deck, json|NULL)`,
`pe_light_load_track(h, deck, track_id)` (1 loaded / 0 none → autoloop), `pe_light_has_show(id)`,
`pe_light_show_json(id)`, `pe_light_remove_show(id)`, `pe_light_import_soundswitch_show(h, id, path, bpm)`;
generation: `pe_light_generate(h, track_id, path, bpm, beat_offset_s, duration_s, style, &job)` (works while off),
`pe_light_job(h, job, PELightJob*)`, `pe_light_job_json`, `pe_light_job_cancel`; output:
`pe_light_set_output(h, kind, target, universe)` (0 none, 1 Art-Net "host[:port]", 2 Enttec "/dev/cu.…" + universe,
3 Control One / Micro DMX, target = serial or NULL), `pe_light_serial_ports_json()`, `pe_light_usb_devices_json()`
(read-only enumeration); `pe_light_command(h, json)` (`blackout`, `master`,
`follow` (mode auto | faders | loudest), `hold` (deck 0..3 | null), `role` (deck, auto | primary | layer | off),
`autoloop`; accepted while off); state: `pe_light_frame(h, PELightFrame*)` (128 B: enabled,
running, fps, render µs, master, blackout, for each of the 4 decks light source / weight / position / role / kind /
the user's role, follow mode, lead, second, share, hold, pending handover, jobs running),
`pe_light_fixtures(h, PELightFixture*, cap)` (24 B each: id, r g b w a uv, intensity, pan, tilt — the visualizer's
per-frame input, venue order; positions/beam angles from `pe_light_venue_json`), `pe_light_dmx(h, universe, out512)`,
`pe_light_venue_json`, `pe_light_status_json`, `pe_light_venues_json()`, `pe_light_import_venue(name)`.

Swift: `engine.lighting` (`mac/Sources/PerformEngine/Lighting.swift`): `enable(venue:)`, `disable()`, `isEnabled`,
`loadShow(deck:json:)`, `loadSavedShow(deck:trackId:) -> Bool`, `Lighting.hasShow/showJSON/removeShow(trackId:)`,
`importSoundSwitchShow`, `generate(...) -> job`, `job(_:)`, `jobDetails(_:)`, `cancel(job:)`,
`generateAndWait(... progress:) async -> path`, `setOutput(.none | .artNet(target:) | .enttec(port:universe:) |
.controlOne(serial:))`, `Lighting.serialPorts()`, `Lighting.usbDevices()`, `setBlackout/setMaster/setFollowMaster/setAutoloop`, `frame() -> Frame`,
`fixtures(into: &[LightFixture]) -> Int`, `dmx(universe:)`, `venue() -> Venue`, `status() -> Status`,
`Lighting.venues()`, `Lighting.importVenue(_:)`.

Android: `perform_jni` doesn't depend on `perform_ffi` or `perform_lighting` (checked with `cargo tree`);
`cargo check --target aarch64-linux-android -p perform_jni --no-default-features` passes.

### Measured

- CPU (`cargo run --release -p perform_lighting --example cpu`, M-series, process CPU via getrusage): off 0.000 %
  of a core (no thread exists); on, two decks on autoloop, no output 0.06 %; with Art-Net (2 universes) 0.18 %;
  render + send 16.5 µs per frame at 44.2 fps; after disable back to 0.000 %. Disable returns in < 100 ms (tested).
- LightViz (`examples/lightviz_run`, "Good Time" imported from its .ssfile for MAIN, fake playhead play 60 s → seek
  120 s → rate 1.06): 885 frames sent in 20 s (44.2 Hz); the bridge forwarded 1324 frames, **1324/1324
  byte-identical** to a sent frame (465 of 470 distinct frames seen); intensity drops to 0 at ~122 s as the script says.
  No screen capture (evidence = the DMX bytes LightViz received).

### Left to do

- SoundSwitch import: strobe, position/movement, gobo/effect/attribute-cue clips (TODOs in `ssfile.rs`); per-cell
  channels for multi-cell profiles; linking the patch mode id to a mode; verifying the instance ↔ patch order and
  native render against SoundSwitch's own Art-Net output (needs SoundSwitch's GUI once).
- Hardware strobe channels (rate maps per profile) and movement (pan/tilt presets) in the show schema.
- Control One: the supervised first live test (see below).
- Persisting the chosen output / settings across launches (UI side).

### SoundSwitch Control One output (`output/control_one.rs`, protocol from CONTROL_ONE.md)

- Devices: `15E4:0054` Control One (2 universes), `15E4:0053` / `005A` Micro DMX (1 universe). Discovery
  (`discover()`, `pe_light_usb_devices_json`, `Lighting.usbDevices()`) only enumerates; it opens nothing.
- Open (on the driver's own thread): set configuration 1 (errors ignored), claim interface 0, bulk OUT EP 0x01; send
  the control packet `73 54 52 74 02 00 08 00 | 00 00 01 00 | 01 00 01 00` (jack 0 and 1 → mode 1; Micro DMX: mode 1 +
  LED brightness FFFF). Then every 25 ms (40 Hz) one 522-byte frame per universe, `73 54 52 74 01 00 02 02 UU 00` +
  512 slots, 100 ms write timeout. Venue universe 0 → UU 0 (DMX 1), 1 → UU 1 (DMX 2): **unverified**, as are the jack
  mode values.
- The render thread only copies universes into a slot, so a stuck USB write can't stall rendering.
- Errors: claim busy → "…in use by another app: quit SoundSwitch…"; unplug / stall / timeout → interface released,
  message for the UI, rescan every second (hot-plug reconnect; the control packet is re-sent). Errors show as the
  output error (`pe_light_status_json` `output_error`, `PELightFrame.output_ok`).
- Off / output change: a blackout frame on both universes, then the interface is released and the thread joined.
- **Real device only via an explicit `pe_light_set_output(h, PE_LIGHT_OUTPUT_CONTROL_ONE, serial|NULL, 0)`**
  (Swift `setOutput(.controlOne(serial:))`). Tests use a mock transport (`tests/control_one.rs`: packet formats,
  open/init/stream at 40 Hz, busy → SoundSwitch message → retry, unplug → release → reconnect, blackout + release on
  drop, Micro DMX, errors surfacing in `LightingSystem` status).
- `cargo run -p perform_lighting --example control_one -- --dry-run` prints the exact transfers of the planned
  first test (control packet, all-zero frames, then MAIN wedge 1 at dimmer 25 / red 255, then blackout), produced by
  the real driver code against a printing transport. `--list` = read-only enumeration.
- Supervised first test, when the user OKs it: quit SoundSwitch, plug the unit in, select the Mac's USB port on it,
  DMX OUTPUT MODE = USB (or MIXED) for both outputs; enable lighting with output Control One; check the wedge on
  DMX 2 lights red at 10 % and the bars on DMX 1 stay dark (confirms the universe byte mapping).

## Auto-scripter (as built, 2026-12-18): `analysis.rs`, `generate.rs`

Any track gets a scripted show in well under a second: decode (symphonia, read-only) + analysis ≈ 0.2–0.7 s for a
4–9 minute track on one core of the M4 Pro, generation < 1 ms. Deterministic: same audio + parameters + seed = same show.

### Analysis (`analysis::analyze(&AnalysisRequest, progress, cancel)`, or `analyse_pcm(pcm, sr, bpm, offset_s)`)

One pass: mono, decimated to ~22 kHz → 2048-pt STFT (hop 512) for band energies (low 30–150 Hz, mid 150–2500,
high 2.5–11 kHz), 24 log bands ("MFCC-lite"), chroma, spectral flux; plus a 5.8 ms time-domain onset envelope
(loudness-weighted log-energy rise, low band ×2) for the beat grid. Then everything runs per beat:

| Output (`Analysis`) | How |
|---|---|
| `bpm` (refined), `bpm_input` | Whole-track comb search ±0.6 % around the given BPM, coarse → fine, then a round BPM (integer / .5) if it fits as well. **Summit's stored BPMs are often 0.1–0.5 % off** (127.6 for 128, 141.6 for 142, 125.3 for 125): over a track that drifts 1–2 beats. Refined BPM matches rekordbox's on 56/60 and 57/60 tracks (the rest: live, variable-tempo recordings). No BPM → estimated (autocorrelation + the same search). |
| `beats`, `beat_offset_ms` | Constant grid. The caller's phase (the engine's) is kept only when the tempo needed no correction and it scores ≥ 85 % of the best phase; otherwise a whole-beat search. `beat_offset_ms` is the **first downbeat** (= Show `beat_offset_ms`, beat 0). |
| `downbeat_phase`, `bars` | Phase of 4 voted by bass onsets, harmonic (chroma) change and novelty on the beat, plus a small prior that the beat where the music starts is a downbeat. |
| `phrase_phase`, `phrases` | 8-bar grid phase from bar-level novelty, prior on the music-start bar (DJ edits start on a phrase). |
| `sections` (`Segment`: kind, start/end s, beats, bars, energy, low, high, trend, `reason`, `cuts`) | Foote checkerboard novelty (4- and 8-bar kernels) on a beat self-similarity matrix of chroma + timbre + band energy, plus an energy-step novelty → boundaries on bar starts weighted toward the phrase grid (8-bar 1, 4-bar 0.6, 2-bar 0.2, odd 0.1), min 4 bars apart, long stretches split every 16 bars. Labels (show `SectionKind`): **drop** = this track's top energy tier with full bass (tier relative to the track's own spread, ≤ 45 % of the track), **build** = ≤ 16 bars leading into a drop / energy jump, rising or bass-less, **break** = bass out after a drop, **intro** / **outro** by position, else **verse** (groove). Consecutive same-kind sections are merged (`cuts` keep the inner phrase edges). `reason` says why. |
| `curves` (per beat: `low`, `mid`, `high`, `loudness` 0..1 within the track, `loudness_db`, `novelty`) | for intensity-follows-energy and the UI |
| `kicks`, `onsets` (s) | low-band / broadband flux peaks, adaptive threshold |
| `risers` (start, end, rise_db), `impacts` (s) | high-band rise ≥ 4 dB over 4–8 bars into a boundary (r > 0.7); big broadband / bass-return jumps (top 3 % onsets with +3 dB, or ≥ +4 dB / bass +8 dB at a boundary) |

Measured (release, one core): synthetic 6 min 155 ms; 60 library tracks (mean 4 min): decode median 154 ms /
max 420 ms, analysis median 130 ms / max 318 ms (≤ 0.4 s per 6 minutes); "Feel (Extended)" 7.5 min mp3: 300 + 176 ms.

### Generator (`generate::generate(&Analysis, style_or_params_json)`, `generate_with(&Analysis, &GenParams)`)

`generate`'s second argument is a style name **or** a `GenParams` JSON object (missing fields take that style's
preset), so the UI's parameter sheet goes through the existing `pe_light_generate(…, style, …)` unchanged. Shows use
`timebase: "beats"`; groups `wedges` (primary), `bars` (secondary), `all` (accent overlay, last = wins).

Accent markers (off-grid stabs, shouts, hits, gaps) are a last pass over the finished show: see
`LIGHTING_ACCENTS.md`.

`GenParams` (all 0..1 unless noted; `STYLES` = club only: the club rig, 10 wedges + 5 pixel bars. The retired
presets chill, party, big_room and restraint still parse and load as club):

| field | meaning | club |
|---|---|---|
| `seed` | variation; "Regenerate" bumps it | 1 |
| `intensity` | overall level | 0.85 |
| `palette` | auto / warm / cool / neon / pastel / rainbow / mono (`custom_colors[0]`) / custom (`custom_colors`) | auto→club |
| `colour_variety` | 0 one palette per track, 0.5 per section (+ sister palette every other phrase), 1 per phrase | 0.5 |
| `strobe` | 0 never; ≥ .25 build-end strobe; > 0 drop hit; ≥ .6 impact hits; > .75 faster / longer | 0.5 |
| `movement` | 0 washes only … 1 runs / sparkle / 4-bar drop phrases | 0.6 |
| `chase_speed` | step multiplier (0.25–4, quantised to musical steps) | 1 |
| `blackout_before_drop` | 1 beat of black before each drop (2 at build drama ≥ 0.5) | yes |
| `dark_intro` | quiet intros stay dark until their last phrase | yes |
| `primary_group`, `secondary_group` | venue groups | wedges, bars |

Rules (each section's `why` lists the reason, the looks and the palette; `meta.notes` the tempo correction etc.):
- Sections are cut into phrase chunks on bar lines (8 bars; 4 in drops at movement > 0.8; merged-section cuts kept).
  Each chunk gets a look: wash (colour fade), beat chase, alternate, running light with tail, staggered pulse wave,
  sparkle on 8ths, rainbow. Drops/verses draw from a seeded, movement-weighted pool (no immediate repeats).
- **Intensity follows energy**: chunk level = role base × (0.55 + 0.45 × chunk loudness) × `intensity`. Bases calibrated
  on what SoundSwitch did per section kind on the user's scripts: intro 0.25/0.1 (wedges/bars; dark first phrases),
  verse 0.65 alternating 0.45, build ramp 0.35 → 0.95 with chase 1 → ½ → ¼ beat, drop 1.0 with bars 0.6 / 0.15 on
  alternate phrases, break 0.25 / bars 0.45 (bars carry breakdowns, slow fade-in), outro 0.45 fading to 0.
- Phrase-end **fill**: last bar of each full 8-bar phrase in drops/verses = fast run in the accent colour, bars out.
- Accents on `all`: hold/black before drops, white strobe hit on the drop downbeat, accelerating white strobe over
  the last 1–2 bars of a build, white decaying hits on impacts (strobe ≥ 0.6). Strobe ≤ 8 Hz (¼ beat at 128).
- Palettes: 3 colours [main, contrast, accent] per palette; per section kind (drops share an order so drop 2 echoes
  drop 1 in the next palette), sister palette on alternate phrases.
- Silent stretches (energy ≈ 0, after the music ends) are dark.

### Autoloops (`generate::autoloop(&GenParams, level, variant)`, `autoloop_bank(&GenParams, per_level)`, `autoloop_level`)

Endless 8-bar (`loop_beats` 32) beat-relative shows with `meta.bpm = 0` (the renderer locks them to the deck's grid,
as it already does for autoloops), two contrasting 4-bar halves. `level` < .34 low (washes), < .67 mid (chases,
pulses), else high (fast chases, runs, sparkle). Energy-aware: `autoloop_level(live_level, previous_band)` maps the
deck's smoothed level to a band with hysteresis (up .30/.62, down .22/.52); without live levels use mid (beat-only).
`sample_rig(&CompiledShow, &GenParams, n_primary, n_secondary, t_ms)` renders a show for tests / thumbnails.

### Evaluation against the user's SoundSwitch auto-scripts (`research/autoscript_eval/`)

120 SoundSwitch-scripted tracks (active project, MAIN fixtures decoded from the .ssfile) with a rekordbox grid from
`~/Documents/rekordbox.xml` (read-only export): 60 tuned on, 60 held out. SoundSwitch "look changes" = bars where the
MAIN rig's look over the next 2 bars differs from the previous 2 (wedge/bar level ±0.3, palette Jaccard < 0.5, or
pulsing on/off), at the sharpest bar of each run.

| metric | tuning set | holdout |
|---|---|---|
| tempo within 0.07 % of rekordbox | 56/60 | 57/60 |
| beat phase within 70 ms of rekordbox (mp3s sit 20–55 ms early: decoder-delay convention, same in the engine) | 84–92 % | 88 % |
| downbeat right (tracks with constant rekordbox tempo) | 84–92 % | 71 % |
| SoundSwitch changes on our 4-bar grid ±1 beat (oracle: best single 4-bar phase per track = 67 %) | 52 % | 50 % |
| our section boundaries matching a SoundSwitch change ±1 beat / ±1 bar | 39 % / 57 % | 30 % / 49 % |
| SoundSwitch changes matched by a section boundary ±1 beat / ±1 bar (SS changes every ~4 bars inside sections too) | 18 % / 27 % | 15 % / 24 % |
| rendered show: SS changes matched by a show change, same bar / ±1 bar | 18 % / 44 % | 18 % / 42 % |
| rendered show: our changes matching an SS change, same bar / ±1 bar (without the phrase-end fills: 45 % / 68 %) | 28 % / 65 % | 25 % / 59 % |

Show dynamics (median per track, club preset, tuning set): SoundSwitch vs Summit: dark bars 19 % vs 3 %, palette
changes 0.67 vs 1.6 /min, distinct colours 6 vs 11, mean wedge intensity 0.50 vs 0.39, wedge intensity s.d. across
bars 0.43 vs 0.24, beat-pulsing bars 13 % vs 7 %, look changes 4.2 vs 2.8 /min. Deliberate differences: more colour
(SoundSwitch users' top complaint is "the same 2–3 colours"), fewer black bars (SoundSwitch blacks out 56 % of intro
bars and ~20 % of drop bars).

## Pro DJ Link deck source (Controllers agent interface; wired by the live-lighting agent, see "Deck source" below)

Lets the lights follow other DJs on CDJs/XDJs (perform/CONTROLLERS.md › Pro DJ Link). Nothing in `perform/lighting`
changed; the source is a second `DeckSource` implementation in crate `perform_prodjlink`:

- `perform_ffi::controllers::prodjlink_deck_source() -> Option<LinkDeckSource>` (Some while the listener runs).
  Wiring it is the lighting owner's call, e.g. a setting `{"type":"source","name":"engine"|"prodjlink"}` in
  `pe_light_command` that restarts `LightingSystem` with this source instead of `EngineSource`.
- Summit lighting decks 0..3 ← the players chosen in Controllers › Pro DJ Link (`prodjlink.assign`; automatic = the
  lowest-numbered players in order). No deck is reserved for lighting. The same mix brain runs on what the link
  gives: on air = heard at full, off air = out (no faders or EQ on the link), so the lead stays where it is while
  two players are on air and moves when the leading one goes off air.
- `DeckInput` per deck: `loaded` = player heard; `playing`; `rate` = player pitch; `volume` = 0 when the mixer says
  off air, else 1; crossfader side THRU; `published_at` 0 (position is computed at `read()` time); loops NaN.
  - **CDJ-3000** (absolute position packets): `position` = real playhead (extrapolated), `bpm`/`beat_offset` from the
    matched Summit track (`prodjlink.set_match`) or the player's BPM and 0. A generated show for the matched track
    lines up; load it with the matched `track_id` (`pe_light_load_track`).
  - **Other players** (beats only): `position` is a **beat clock** (bar-aligned beat count + phase since the last
    beat, at the track BPM), `beat_offset` 0. Beat-relative looks (autoloops) follow exactly; a track-timed show
    can't be positioned — use an autoloop.
- `load_gen` changes when the player's track changes (new length / rekordbox id) or the assignment/match changes, so
  the renderer rebinds the show.

**Wired (live-lighting agent, 2026-12-18):** `perform/ffi/src/lighting_link.rs` `FollowSource` wraps the engine source and
the link source; see "Live lighting API › Deck source".

## Live lighting API (live-lighting agent, as built 2026-12-18)

Everything below lives inside `LightingSystem` (off = nothing runs). The live layer runs after the deck mix and before
master/blackout, and is skipped entirely while idle (no overrides, no scene, no fog, no build).

### Storage: JSON files, not the core DB (yet)
`summit_core` is behind perform_ffi feature `core` (off by default, not in `build-engine.sh`), so live data is JSON under
`~/summit/data/lighting/` (`SUMMIT_LIGHTING_DIR` in tests). The documents map 1:1 onto the core `scenes` / `cue_stacks` /
`shows` tables for a later move:
- `scenes.json`, `stacks.json`;
- `fog.json` (never saved armed);
- `profiles/user-*.json`;
- `controls/control-one.json` (MIDI map);
- `venues/<name>.json`;
- `shows/<id>.json` (active), `shows/<id>.generated.json`, `shows/<id>.versions/<ms>.json` (30 kept);
- `analysis/<id>.json`.

### Crate modules
| module | what |
|---|---|
| `live.rs` | overrides, scenes and cue stacks in play, show / scene / mix modes, fog controller, beat clock |
| `scene.rs` | Scene / SceneLayer / CueStack / StackStep / Follow and their stores |
| `edit.rs` | `ShowEditor` (ops, undo/redo 200, user-edit save), splice, regenerate one section, versions |
| `profiles.rs` | fixture profile library (built-ins + from venues + user), `VenueEditor` / `VenueOp`, multi-venue |
| `control.rs` | MIDI control surface: parse, `ControlMap`, MIDI learn, Control One default map, LED feedback, SysEx builders |
| `build.rs` | the Build effect |

### FFI
- `char *pe_light_call(h, method, params_json)` returns `{"ok":true,"result":…}` or `{"ok":false,"error":"…"}`; free it
  with `pe_string_free`.
- `pe_light_live(h, *PELightLive)` is the per-frame struct.
- Swift: `mac/Sources/PerformEngine/LightingLive.swift` (`extension Lighting`).

| namespace | methods |
|---|---|
| live | `palette`, `live.status`, `override.press/toggle/release/release_all`, `mode.set {mode}`, `mix.set {value}` |
| fog | `fog.settings {settings?}`, `fog.arm {on}`, `fog.burst {ms?}`, `fog.hold {on}`, `fog.stop` |
| scenes | `scene.list/get/save/delete/go/release/record` |
| stacks | `stack.list/get/save/delete/load/go/back/goto/release` |
| show editor | `show.open/get/apply {op}/undo/redo/save/close {discard?}/versions/restore/adopt_generated/regenerate_section` |
| venues | `venue.list/get/create/rename/delete/open/apply/undo/redo/save/close/use`, `profiles.list`, `profile.save/delete` |
| control | `control.status/ports/connect/check/disconnect/mock/midi_in/map/map.set/map.reset/binding.delete/learn/learn.cancel/refresh` |
| source | `source.status` |

**Override JSON:** `{"id","kind":{"type":…},"groups"?,"priority"?,"fade_in_ms","fade_out_ms","latched"}`.

| kind | fields | default priority |
|---|---|---|
| `strobe` | `hz`, `every_beats`, `duty`, `color?` | 50 |
| `blackout` | — | 100 |
| `color` | `color` | 10 |
| `intensity` | `level`, `color?` | 20 |
| `flash` | `color?`, `decay_ms` | 60 |
| `freeze` | — | 30 |
| `chase_speed` | `factor` | — |
| `build` | `bars`, `until_drop`, `manual`, `params` | 40 |

**Show edit ops** (`{"op":…}`):
- cues: `add_cue`, `move_cue`, `resize_cue`, `delete_cue`, `set_cue {patch}`, `set_cues`, `move_cues`, `delete_cues`;
- ranges: `copy_range`, `copy_section`, `clear_range`, `splice`;
- structure: `set_section`, `add_track`, `remove_track`;
- builds and regeneration: `insert_build`, `regenerate_section`.

**User-source rule:** a saved edit sets `show.edit` (version, parent, base generator/seed/style). Re-generation then
writes `<id>.generated.json` and never overwrites the active show. `adopt_generated` swaps it in after archiving the old
one.

### Build effect (`build.rs`)
**Curves** (progress p from 0 to 1, beat-synced):
- accelerating chase: 1 → ½ → ¼ → ⅛ beat by quarters (each step sooner at movement > 0.8, never under ⅛: a step a DMX frame reads as flicker);
- swell (30 % → 100 %), or tension (the room dims, only the chase pulses);
- wash to white (`desaturate`);
- strobe over the last 60 % × `strobe`, period ½ → ⅙ beat (13 Hz at 128 BPM; the 44 Hz rig cannot show faster evenly), depth ramping to full gating;
- pan/tilt sweeps widening and speeding up, plus derby/gobo `FunctionSpeed` spin, on fixtures with Pan/Tilt or of
  kind mover/effect;
- last beat: black (`blackout_hit`) or held white (`hold_hit`);
- drop: a white hit (`hit`, `blackout_hit`, `hold_hit`) or none (`straight`).

**Params** (`BuildParams`; JSON defaults):
- `intensity` 1, `strobe` 0.6, `movement` 0.6, `tension` false, `desaturate` 0.8;
- `release` "hit", `fog` true, `colors` [];
- show cues only: `hit_beats`, `user`.

**Live** (`OverrideKind::Build`):
- Start: bar-quantised from the press.
  - `bars` N: ends on a bar line N bars on;
  - `bars` 0: the next 8-bar phrase line, at least 2 bars away;
  - `until_drop`: the leading deck's next Drop section (`DropCue`);
  - `manual`: no end, progress held at 0.97 until released.
- Release, or reaching the end, is the drop: a `build-hit` flash (white, 1.5 beats, at least 600 ms) unless `straight`.
- Fog: one burst at p ≥ 0.8 if `params.fog` (fog must be armed; limits apply).
- Status: `OverrideStatus.progress/beats_left`; `PELightLive.build_progress/build_beats_left` and `PE_LIGHT_OV_BUILD`.
- Control One: the Tap button (0x36) by default. Tap = to the phrase line; hold > 0.5 s = manual, release = drop.
  Action `build {bars, until_drop, params}` and `build_drop`.

**Show cue:** `Effect::Build` (`{"type":"build",…}`).
- `insert_build {start, end, groups (default "all", on top), params, hit_beats (2)}` makes one cue covering build + hit,
  marked `user`.
- `regenerate_section` keeps user builds that overlap the section.

**Auto-scripter:** `GenParams.build_drama` (club 0.6, chill 0.2, party 0.8, big_room 1.0).
- If above 0, Build sections get a Build cue on `all`: 4 bars, 8 bars above drama 0.4, 16 bars above 0.75.
- Strobe = `strobe × (0.5 + 0.5 × drama)`, movement from the style, tension when drama > 0.85 on a quiet build.
- The release is `straight`: the existing black hold and drop strobe stay separate accent cues.
- `build_drama` 0 gives the previous look (chase + end strobe).

**API for other blocks:** `build::{BuildParams, build_frame, build_motion, cue_phase, end_beat, chase_step}`,
`live::DropCue`, `Renderer::next_drop`, `Live::wants_drops`.

### Deck source: Summit decks or Pro DJ Link (`ffi/src/lighting_link.rs`)
- Switch with `pe_light_command {"type":"source","name":"engine"|"prodjlink"}`. It applies live (no restart; output,
  live state and editors stay) and is kept across enable/disable. Engine mode costs one atomic load per frame.
- Pro DJ Link:
  - deck inputs come from `LinkDeckSource`;
  - the matched Summit track's show (`prodjlink.set_match`) loads on a loader thread and reaches the render thread
    through the new `DeckSource::take_show` with the player's `load_gen`;
  - shows load only for players with an absolute playhead (CDJ-3000); beats-only players and unmatched tracks get
    the autoloop;
  - while the listener isn't running, the lights follow Summit's own decks (the choice stays, and the players lead
    again when the listener runs).
- `source.status`: `{source, link_running, following, decks:[{player, track_id, show, absolute, why}]}`, where `why` is one of
  "show", "no match", "no show for this track", "beats only", "no player", "show can't be read". `following` is what the
  lights follow right now ("engine" | "prodjlink").
- Switching back to the engine restores the shows last loaded with `pe_light_load_track` if those tracks are still on
  the decks. While following Pro DJ Link, `pe_light_load_track` only remembers.
- Tested with the listener's simulation (`prodjlink.start {simulate:true}`, no sockets) in `ffi/tests/lighting_live.rs`.

### Safety
- Fog: unarmed at start and never saved armed.
  - Bursts are capped (`max_burst_ms`), with a cooldown, a duty-cycle window and a minimum gap.
  - It is not affected by master or blackout: only the fog controller drives Fog channels.
  - A refused request shows `fog.blocked` with the reason.
- The control surface opens **MIDI input only**. LED feedback goes to a `NullSink` and is logged
  (`control.status led_log`); nothing is sent to the Control One. See CONTROL_ONE.md › MIDI control surface.
- Tests output Art-Net to 127.0.0.1 only.

### Tests
- `lighting/tests`:
  - `live.rs`: overrides, priorities, envelopes, scenes, modes, stacks, fog, idle cost;
  - `editors.rs`: show editor, user-edit save, venue editor, profiles, stores;
  - `control_surface.rs`: map, learn, LEDs, a running system;
  - `build.rs`: curves, live bar/phrase/drop/manual, fog, the mover, show cue + hit, regenerate keeps builds;
  - `ssfile_import.rs`: NFC/NFD path lookup.
- `generate.rs`: `builds_use_the_build_effect_scaled_by_drama`.
- `ffi/tests/lighting_live.rs`: pe_light_call, a build in the live layer and the editor, and Pro DJ Link source
  switching against the simulated rig.

## Colour schemes (schemes agent, 2026-12-18)

Named, parameterised palettes with roles (base / contrast / accent / punctuation), 26 of them, chosen per track
and drop from the music, together with the effects that suit them (scheme × effect affinity). They are realised
per fixture type: the wedges' amber, UV and white dies, and RGB on the bars. `GenParams.scheme`
("auto" | "off" | id) and `scheme_params`; `Show.schemes` (spans + why); a live `scheme` override;
`schemes.catalog`. Design, research and evidence: `LIGHTING_SCHEMES.md`.

## Drop sync: the show ↔ audio link ([dropsync], `dropsync.rs`, notes in DROPSYNC.md)

- **Where a show's times come from.** A generated show is a beat timeline on the grid its own analysis found
  (`meta.bpm`, `meta.beat_offset_ms`); compiled to ms once, played against the deck position. The deck's grid
  does not enter unless the show follows it (below).
- **Drop anchors.** Before a generation the app writes `sync/<track>.json` (`dropsync.put {track_id, grid?,
  drops: [{ms, from}]}`): the deck grid (recorded only) and drops in absolute audio ms. The job moves the
  analysis' nearest drop section (≤ 2 bars) onto each anchor before the generator runs. `Show.sync` records
  `{grid, analysis_version, anchors}`.
- **Following a deck grid.** `pe_light_follow_grid(h, deck, on)`: section starts keep their audio time, pulled
  at most half a beat to the grid's nearest beat; beats in between ride the grid's (dynamic grids too). The
  grid's bar line never moves a drop. The app follows a user grid and a deck in Dynamic mode.
- **Sync check.** `dropsync.check {track_id, ref}` / `check_many {refs}` with `ref` from core
  `lighting.sync_refs {uids}` (active grid, stored drop sections, drop cues). Status `ok | drop_off | cue_off |
  grid | none`; a drop within ¾ beat of its reference is in sync; a show anchored on one reference is judged
  against that one. UI: the Drops lane and the header badge on the show timeline (Realign), the why popover,
  Realign shows in the shows panel. Realign = generate again with the same variation + anchors (Undo restores).
- Dev: `cargo run --release -p perform_lighting --example dropsync_probe` (scratch `SUMMIT_LIGHTING_DIR`)
  generates through the job path and steps the live renderer around given audio times.
