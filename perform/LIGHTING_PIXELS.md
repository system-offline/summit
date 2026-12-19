# Pixel bars

The five LED bars in the MAIN rig are **OPPSK "224LED RGB 3IN1 Indoor Bar"** units (SoundSwitch calls them
"224LED Bar"). Each has 224 RGB LEDs (SMD5050) in 16 segments of 14, at 60 W. SoundSwitch could only drive them in
8-channel mode, where a whole bar shows one colour. Summit can drive the **53-channel mode**: a dimmer, 16 RGB cells,
and strobe on each bar. That turns the 5 bars into a 5 × 16 pixel canvas.

Code: `perform/lighting/src/pixels/` (Rust), `perform/ffi/src/lighting_pixels.rs` (C API),
`mac/Sources/PerformEngine/LightingPixels.swift` and `mac/Sources/Summit/Lighting/LightPixelGallery.swift` (UI).
Tests: `perform/lighting/tests/pixels.rs`. Benchmark: `perform/lighting/examples/pixels_cpu.rs`.

## 1. The fixture

Source: the manual on this Mac (`~/Documents/lightviz/oppskbar.pdf`, "Washer Wall Light") and the LightViz
profiles `oppskbar_{3,5,8,24,48,53}ch.json` that were made from it.

| Mode | Channels | What you get |
|---|---|---|
| 3CH | R G B | One colour per bar |
| 5CH | Dimmer, R G B, strobe | One colour per bar |
| 8CH (SoundSwitch's mode) | Dimmer, R, G, B, built-in effects, LED segment, static colour, strobe | One colour per bar |
| 24CH | 8 head channels + 16 segment dimmers | One colour, 16 dimmable segments |
| 48CH | 16 × (R G B) | 16 RGB cells, no dimmer or strobe |
| **53CH** (ours) | CH1 dimmer · CH2–49 16 × (R G B) · CH50 built-in effects (0–9 = pixel channels active) · CH51 pattern effects (0–9 none) · CH52 program speed · CH53 strobe (0–9 none, 10–255 slow→fast) | 16 RGB cells, dimmer, strobe |

The user remembered "48 or 52"; it is **48 or 53**. We use 53CH: the master dimmer gives clean fades, and strobe is
built in. Summit keeps CH50–53 at 0, so the bar's own programs never take over.

Setup on the unit: four buttons (MENU / UP / DOWN / ENTER). **Addr** picks the mode (3CH … 53CH) and then the start
address. **Set → dir** sets the pixel direction (left/right). Summit assumes cell 1 is at the bottom of a standing bar;
if it's at the top, flip `dir` on the bar, or click ↕ next to that bar in Pixel bars → "Set up the bars" (the venue
fixture's `flip`, saved in "MAIN (pixel bars)": output writes logical cell k to segment 16 − k; effects, the 3D stage
and previews stay bottom-up). The manual doesn't say which end segment 1 is, so check one bar with the Rise pad.
No DIP switches.

## 2. Address plan

Universe 1 (DMX 1) holds the bars; universe 2 holds the wedges. The Control One has two universes.

| Bar | Now (8CH) | Pixel mode (53CH) | Occupies |
|---|---|---|---|
| 1404 View Left | 101 | 101 | 101–153 |
| 1403 View Center Left | 154 | 154 | 154–206 |
| 1402 Right | 207 | 207 | 207–259 |
| 1401 View Center Right | 260 | 260 | 260–312 |
| 1400 Center | 268 | **313** | 313–365 |

Four bars keep their addresses: someone had already spaced them 53 apart. Only the Center bar moves, because 268
would overlap View Center Right. The wedges (Rockwedge, 10 ch at 1, 11 … 91 on universe 2) are unchanged. Nothing
overlaps (`Venue::check` passes), and everything fits in 512.

The venue variant is **"MAIN (pixel bars)"**. It is derived from the saved MAIN (`pixels::venue::pixel_bars_venue`),
saved as `~/summit/data/lighting/venues/MAIN (pixel bars).json` on first use, and selected in the app under
Lighting › Pixel bars › Bars: *Pixel bars (53-ch)*. MAIN itself is never modified. Switching back to *One colour
(8-ch)* restores the old rig exactly. The steps for the user are in `HARDWARE_TODO.md` ("Pixel bars").

## 3. Model

- **Fixtures.** A pixel fixture is a venue fixture with `cells > 1` and per-cell R/G/B channels. Its dimmer and strobe
  are global. `PixelMap` lists each fixture's cell range.
- **Canvas.** `x` is the bar's stage position, normalised across the venue, so the real gaps between bars count.
  `y = (cell + 0.5) / cells`, with cell 0 at the bottom. Wedges and other single-cell fixtures sample the pattern as
  a column mean: a low-res layer under the bars.
- **Show schema.** `Effect::Pixel` is `{"type":"pixel","pattern":"waterfall","colors":[…],"speed_beats":1,
  "direction":"down","density":0.5,"gravity":0.5,"decay":0.25,"mirror":false,"size":0.5,"floor":0,"seed":0,
  "text":"","events":{kicks,snares,hats,impacts,bands}}`. Every field except `pattern` is optional. `events` holds
  cue-relative beats of the track's drums, plus per-beat low/mid/high bands (base64, 4 chars a beat). Without
  `events`, the patterns fall back to the beat grid. The cue's colour, intensity, envelope and strobe apply as for any
  effect.
- **Purity.** Patterns are pure functions of (cue beat, beat, pixel). Seeking, scrubbing and looping all render the
  same frames. There is no per-frame state.
- **Rendering.** `RenderPx` (`pixels/render.rs`) works in four steps:
  1. It takes the topmost active cue per pixel fixture on each deck, and mixes the decks like fixture looks.
  2. It applies live overrides and the master as a ratio on the cells, then layers live triggers (lighten blend) on
     top.
  3. The fixture's own look becomes the summary of its cells: the max intensity drives the dimmer, the weighted mean
     drives the colour.
  4. `write_dmx` writes each cell scaled to that dimmer.
- **Old shows.** Old shows on the pixel venue give every cell the 8-ch colour, so they look identical
  (`old_shows_render_the_same_on_pixel_bars`). Pixel cues on the 8-ch rig show their column mean, so a generated
  show still reads correctly there.
- **Build.** On pixel bars, a Build cue or the live Build button becomes a **fill meter**. The bars fill bottom-up over
  the build, with a pulsing meniscus.

## 4. Effects: the brainstorm (47)

★ = implemented (21 patterns). The rest are ideas for later. Each fits the same pure-function model.

### Within a bar
- ★ **Waterfall.** Drops fall with gravity, leave trails and splash at the bottom. Direction can be down, up or
  sideways.
- ★ **Matrix drip.** Glyph streams with bright heads and flickering tails, at a different speed per column.
- ★ **Fire.** Value-noise flames rise from the floor; the bass makes them taller.
- ★ **Plasma.** Slow sine interference rolling through the palette.
- ★ **Kaleidoscope.** Plasma mirrored about the centre bar and mid-height.
- ★ **Scanner.** Knight Rider: a light bouncing along each bar with a fading tail.
- ★ **Barcode glitch.** Random segments, tears and inversions, changing on 16ths.
- ★ **Text scroll.** A 5×7 font scrolls through the five bars (for example "DROP", "♥", a track name).
- **Breathing gradient.** A two-colour gradient that slides up and down on a 4-bar breath.
- **Rainbow pixel sweep.** A full hue ramp along each bar, rotating on the beat.
- **Strobe chaser.** One cell at a time strobes, climbing the bar on 16ths.
- **Heartbeat.** A lub-dub double pulse from the middle cell outwards, at half the tempo.
- **Gravity sand.** Grains pile up at the bottom; on the drop the bar "flips" and they pour the other way.
- **Starfield.** Sparse twinkles with slow fade-ins, for ambient breaks.
- **Equaliser fill.** Each bar a VU meter of the master level with a peak hold.

### Between bars
- ★ **DNA helix.** Two strands twisting across the bars, crossing at the centre.
- ★ **Comet.** A comet snakes up one bar and down the next (serpentine), mirrored on drops.
- ★ **Bounce.** A ball hops bar to bar on every kick, with squash at the bottom of each arc.
- ★ **Alternate.** Odd/even bars, top/bottom halves, or a checkerboard trade places on the beat.
- **Ping-pong wedges ↔ bars.** A light leaves the floor wedges, climbs a bar, and drops onto the next wedge.
- **Orbit.** A dot circles the 2D canvas (an ellipse across all five bars).
- **Metaballs.** Two or three soft blobs drift and merge across the canvas.
- **Ripple.** A stone dropped in the centre bar; rings spread sideways with damping.
- **Pong.** Two paddles (the outer bars) and a ball; a "point" on every phrase line.
- **Conway's life.** A 5×16 Game of Life seeded from the kick pattern, stepping on the beat.
- **Firework.** A rocket climbs the centre bar and bursts into sparks across the outer bars.
- **Rain curtain.** The waterfall with a wind that leans the drops from bar to bar.
- **Laser grid.** Thin horizontal lines at the same height on all bars, scanning like a beam.

### Audio-reactive
- ★ **Shockwave.** Every kick sends a ring from the centre outward across the bars, and up and down each bar.
- ★ **Spectrum.** Each bar is a band (bass in the middle, highs outside), with falling peaks.
- ★ **Snare sparks.** Sparks burst on each snare, arc across the bars and fall.
- ★ **Lightning.** Jagged bolts with flicker and a whole-rig sky flash on impacts.
- ★ **Step sequencer.** Each bar is a drum lane (kick, snare, hat…). 16 cells = 16 steps, with the playhead running
  and hits lighting their cell.
- **Hat sparkle.** One random cell flashes white per hi-hat.
- **Bass bloom.** The low band swells a glow from the bottom of every bar.
- **Vocal glow.** The mid band (or the vocal stem) breathes the middle cells.
- **Onset confetti.** Every onset drops a coloured pixel that fades.
- **Sidechain pump.** All cells duck on the kick and recover, like a compressor.

### Sections and transitions
- ★ **Fill meter.** The bars fill over a build, with the meniscus pulsing on the beat (this is what a Build cue does on
  pixel bars).
- ★ **Tetris stack.** Blocks fall and stack over a phrase; full rows clear on the phrase line.
- ★ **Particles.** Dust assembles into the full bars on the drop, or dissolves out of them.
- ★ **Wipe.** Each period a new colour sweeps over the last (up, down, left, right, out or in).
- **Countdown.** The bars light 8, 7 … 1 cells over the last bars of a build.
- **Curtain.** Black closes from the outer bars inward before the drop, then opens.
- **Melt.** On a breakdown the current look drips down and pools at the bottom.
- **Freeze-shatter.** The frame holds on the last beat of a build, then shatters into particles on the drop.
- **Section titles.** "DROP", "BREAK" or the track title scroll through in Text mode at section starts.

## 5. Implemented patterns

21 patterns, all parameterised (colour palette, speed, direction, density, gravity, decay, mirror, size, floor, seed,
text, events). They are listed with EN/JA labels in `pixels::catalog()`, which feeds the app's gallery. Every pattern
has a test showing it lights the rig, differs between cells and moves (`every_pattern_renders_per_cell_and_moves`).

| Pattern | Group | Reacts to |
|---|---|---|
| waterfall, matrix, fire, plasma, kaleido, scanner, barcode, text | within | grid (fire: bands) |
| helix, comet, bounce, alternate | across | grid (bounce: kicks) |
| shockwave, spectrum, sparks, lightning, sequencer | audio | kicks / bands / snares / impacts |
| wipe, stack, particles, meter | section | phrase progress |

## 6. Generator

`pixels::gen::apply` runs last in `generate()`, after the building blocks.

- **Knobs.** `GenParams.pixels = {amount, variety}`, where a negative value means the style's default:
  - chill 0.45 / 0.3
  - club 0.65 / 0.5
  - party 0.9 / 0.9
  - big room 0.8 / 0.6
  - restraint 0.3 / 0.2

  The Generate sheet has two sliders for them, "Pixel patterns" and "Pattern variety". At amount 0 the pass is
  skipped and the bars behave exactly as before.
- **Phrasing.** Per section, the pass works in 8-bar chunks (4-bar chunks in drops at high variety). It gates each
  chunk by amount and section kind. It skips spans that building blocks own, and quiet intros when "keep intros dark"
  is on.
- **Pattern choice:**
  - **Build.** Meter, unless the section already has a Build cue (that becomes the meter).
  - **Drop.** The first phrase is a Shockwave if the drop has a kick and amount ≥ 0.6. After that it picks from a
    weighted pool: Bounce on a steady kick, Sparks with ≥ 1.5 snares/bar, Fire weighted by energy, Lightning with
    impacts, plus Barcode, Spectrum, Comet, Waterfall and Wipe.
  - **Break.** Waterfall, Plasma, Matrix, Helix, Kaleido and Particles, slowed down.
  - **Intro and outro.** Plasma, Scanner, Comet and Matrix; the outro fades.
  - **Groove.** Bounce, Sequencer, Comet, Scanner, Alternate, Helix and Barcode. Stack on 32-beat phrases.
- **Colours and events.** Colours come from the wedges' and bars' own cues for that phrase, plus white. Reactive
  patterns get the track's real kicks, snares, hats, impacts and bands.
- **"Why".** Each choice adds a line to the section's "why" (for example "pixel bars: drop: every kick sends a ring
  across the rig (4 kicks/bar)"), and a note goes into the show meta.

## 7. Live

`pe_light_call` methods (`perform/ffi/src/lighting_pixels.rs`):

- `pixel.catalog`: every pattern with labels, about text, group and defaults.
- `pixel.trigger`: either `{pattern, hold?, color?, id?}` (a signature trigger) or a full
  `{id, fx, beats, groups, level, hold}`.
  - Signatures: **shockwave** (one ring from the press, whole rig, 2.5 beats), **waterfall** (8 beats),
    **bounce** (8 beats), **lightning** (impact now, whole rig), **sparks** (snare now). Any other pattern runs its
    default length on the bars.
  - Triggers are lighten-blended over the show. They end with a 15 % tail; a held trigger releases with a 0.25 s fade.
- `pixel.release {id}`, `pixel.release_all`.
- `pixel.status`: running triggers with their progress, and the number of pixel fixtures and cells.
- `pixel.venue {create?}`: the address plan; `create` saves "MAIN (pixel bars)".

Per-frame: `pe_light_cells(h, PELightCell*, cap)` (r, g, b, intensity per cell; `max(1, cells)` per fixture in venue
order). The visualizer draws each bar's 16 cells from it.

Gallery (no lighting system, nothing sent anywhere):

- `pe_light_pixel_preview_new(venue, fx, group)`, `_render(beat, len)`, `_layout_json`, `_free`.
- `pe_light_pixel_info_json(create)` gives the catalog and the plan with lighting off.

App, Lighting screen, right panel, "Pixel bars" tab:

- the Bars switch (One colour 8-ch / Pixel bars 53-ch), with the setup steps and the address plan
- "Fire on the rig" pads (shockwave, waterfall, bounce, lightning, sparks) with live progress
- a live preview of the selected pattern
- the gallery grouped as above (click to preview; right-click to fire)
- while Lighting is off and this tab is open, the 3D stage plays the selected pattern too (`VizPixelSource`, offline)

The 3D stage draws each bar's 16 cells, from `pe_light_cells` when Lighting is on or from the preview when it's off.
A cell sent with weight 0 means "use the fixture colour", so dark cells are sent with weight 1e-6.

Evidence tools:

- `Summit --viz-pixels <outdir> [--only name|panel] [--size WxH]` writes front-of-house stills of every pattern
  (beats 2, 5 and 9) and the panel.
- `cargo run --release -p perform_lighting --example pixels_strip -- <outdir> [frames] [step_beats]` writes frame
  strips read back from the rendered 53-ch DMX (`index.ppm`: one row per pattern, plus live shockwave, waterfall and
  bounce).

## 8. Cost

Measured with `cargo run --release -p perform_lighting --example pixels_cpu`: `Renderer::render` per frame, two decks,
44 Hz, 30 s of frames, on the M-series Mac while other builds were running.

| Case | p50 | p99 |
|---|---|---|
| 8-ch MAIN, autoloop | 0.8 µs | 0.9 µs |
| Pixel venue, autoloop (pixel code idle) | 2.8 µs | 3.0 µs |
| Pixel venue, two plain shows (parity path) | 1.3 µs | 2.6 µs |
| Pixel venue, two decks of a pattern (most) | 7–11 µs | 8–12 µs |
| Pixel venue, waterfall | 11 µs | 27 µs |
| Pixel venue, particles (worst) | 20 µs | 86 µs |
| Fire + plasma + shockwave/waterfall/bounce triggers every 2 s | 19 µs | 80 µs |

At most about 0.2 % of one core. The rare multi-millisecond maxima are OS preemption on the busy machine, not the
renderer. With lighting off nothing runs: `RenderPx` lives inside the renderer, which exists only while lighting is
on. On the 8-ch rig with no pixel cues, the pixel pass is a few early-outs.
