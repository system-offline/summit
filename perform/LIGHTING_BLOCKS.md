# Summit Lighting — building blocks from Skrillex, Four Tet and Justice

Research and design only, 2026-12-18. No code changed. Show model references are to `LIGHTING.md` (show schema v1,
effects, auto-scripter) and `lighting/src/build.rs` (Build effect).

The user asked for 20 reusable "building blocks" the generator can compose, ordered from most to least
conventional, with blocks 1–10 dropped and 11–20 reviewed in detail. The research is in part 1, the full list of 20
in part 2, the ten blocks for review in part 3, and the dropped ten in the appendix.

**Rig assumed:** SoundSwitch MAIN. 10 Rockwedge RGBWA+UV uplighters in a line (x = −4.5 … +4.5 m, z = 2) and
5 RGB LED bars behind them (x = −4.5 … +4.5 m, z = 0.5; group order is already left to right). Strobe is done in
software (44 Hz frames). Movers, fog and strobes may come later. The wedges' **white and amber** channels allow real
warm whites (about 2700–3200 K); the bars are RGB only, so their whites are approximate.

---

## 1. Research

Sourcing note: the trade press covers Four Tet and Justice well. Skrillex's own touring LDs (Cory FitzGerald for
Mothership 2014, Jaycob Luque more recently) have given few on-record interviews about cueing. Several key pages
(Live Design's "Sonny and Flare", EDM.com's Ed Warren MSG interview) refuse automated fetches, so their content
here comes from search summaries and syndicated copies. Points that rest on general knowledge rather than a source
are marked *(unsourced)*.

### Skrillex

**Productions.** *Mothership* 2011: Production Club (Corey Johnson), with visuals by Roboto and Miguel Risueño:
3D projection mapping, a game engine and real-time motion capture.[S1][S2] *Mothership* 2012–14: the spaceship DJ
booth, MK2 and then MK3 "Dark Fighter". It was lined with LEDs, ran on hydraulics and could rise up to 20 ft. Cory
FitzGerald was lighting designer from 2014.[S1][S3][S4] Coachella 2014: in the Sahara tent, trusses lowered to just
above the crowd and rose back up two storeys, with lasers over the crowd.[S5]

**Reviews.**
- At a 2014 tour stop, "the curtain between the crowd and Skrillex dropped and the stage exploded with lights… Lights
  pulsated from every point on the stage."[S6]
- The *Quest for Fire* era (2023–25) went the other way, towards stripped-back sets. At MSG in February 2023 with
  Four Tet and Fred again.., Ed Warren lit the room and there was no video. At Coachella 2023 a fan described "a few
  strobes, haze, lasers, lights, and no visuals".[S7][S8][S9]
- Red Rocks 2025: "the lighting and atmosphere of the stage grew and grew until it felt like a proper Skrillex
  headline-set".[S10]
- Ultra 2025: the lighting dimmed for "Blood in the Water", leaving only two gauntlets lit beside him.[S11]

**What makes it distinctive**
- **The drop is a contrast event, not a brightness event.** At MSG the show opened in a "well-lit stadium". "When the
  massive drop hit and the house lights extinguished, his rebirth was complete." After that, "a simplified strobe rig
  and thunderous speakers was all the trio needed visually."[S8] The house-light drop was the only pre-planned cue of
  the night: "None of the show, except for the first drop of the house lights, was pre-planned or timecoded."[S7]
- **Strobe on the beat and the drops, with regular breaks**, and the room lit evenly: "Everyone needed to be seen and
  everyone needed to know they were seen."[S7] Strobes rest regularly; they are not a constant texture.
- **Less at once.** FitzGerald on the Skrillex team: shows "get 'muddy' with the use of too many things at once, and
  each element starts to lose its impact", so the team works "to balance that out and highlight those moments". The
  operators work by "feeling the music and flow" because the set changes nightly.[S12] He also says "Timing is
  everything".[S13]
- **Geometry that physically closes in.** Trusses come down to just above the crowd, then rise again (Coachella 2014),
  and the booth itself rises (MK3).[S4][S5]
- **Moments of near-darkness around one source** (the gauntlets in "Blood in the Water").[S11] The hard silence or
  blackout right before a drop is a long-standing Skrillex-set trope *(unsourced)*.
- **For a small rig:** the contrast tricks transfer for free (a lit room going dark, a single source, strobe with
  rests); hydraulics and lasers don't.

### Four Tet (Kieran Hebden): Ed Warren, Squidsoup

**Productions.** The early DJ sets used "nothing but a set of desk lamps, the entire venue blacked out for the whole
set".[S14] With Squidsoup (2015 onwards, ICA, Alexandra Palace, Brooklyn): a volume of about 40,000 individually
addressable LEDs, 30 × 30 × 5 m, hung among the crowd with Hebden in the round. It ran as a real-time particle system
mapped onto the LEDs, built to let him improvise.[S15] Ed Warren's shows (Berlin Velodrom, Alexandra Palace 2024):
58 one-metre motorised Chauvet PXL Curve 12 battens hung as one long bar over the audience, busked on a ChamSys.[S16]
Also with Fred again.. and Skrillex at MSG 2023: three small London clubs that "started extremely minimal with desk
lamps and grew as the night went on", then MSG with "minimal" and "sparse" as the brief, a single mirrorball for one
Four Tet track, and "add more lights to the show slowly, restrain myself as much as I could".[S14]

**What makes it distinctive**
- **Darkness is the default; light is earned.** The desk-lamp era was a whole set in the dark.[S14] At Alexandra
  Palace the show opened on a house-light look and about an hour in the venue dropped to darkness.[S16]
- **Colour discipline over hours.** "I only used white or shades of off-white" for the first hour, 3000–6500 K by
  mood, "That way, when I eventually introduced color, it had a more jarring, dramatic impact."[S17]
- **Slow spatial reveals measured in minutes.** The battens "come up pixel by pixel, from each end toward the centre".
  When they met, "all 58 of them slowly started tilting. Over a course of 15 minutes the tilt got larger and larger,
  until it eventually engulfed the entire dancefloor… You could hear people cheering when the sheet of light finally
  reached their end of the floor."[S16] In Berlin the first light after the desk lamps was "a 2,700K thin, slow-moving
  sheet of light sweeping across the room".[S14]
- **Pacing in blocks.** "I like to structure these shows in segments of 30-minutes": a new fixture, movement, colour
  or effect each half hour, which "keeps my brain from overloading".[S16]
- **Light plays the notes.** Squidsoup's lights "flickered to the chilled piano-driven beats… but also twinkled to
  samples of birdsong". "Blocks of colour chased one another to create tension". "Waves of light made the colossal
  room feel smaller, more intimate".[S18] Other reviews: "fast-moving walls of light that swept in sequence across the
  room", the lights "glow… and change color gently at some points", and they "shape-shift".[S19]
- **The room as a reminder.** "I lit the walls only briefly, almost as a reminder that they were still there. Just
  enough to pull people back from feeling like they were floating in another dimension."[S17]
- **Strobe follows the drummer, not the clock.** Warren: "a good LD follows the drummer first and foremost". He
  matches strobes to "the important accents… Snare hits, drum rolls, guitar stabs", and "A flash of blinding light
  followed by a moment of complete darkness gives a kind of old time zoetrope effect."[S20]
- **Restraint with effects.** He uses mirrorballs "less and less during the show, to make them even more impactful"
  and pairs them symmetrically, counter-rotating.[S21]
- **For a small rig:** almost all of this transfers: darkness, whites, slow reveals in stage order, accent strobes.
  The wedges' amber and white channels give real warm whites.

### Justice: Vincent Lérisson

**Productions.** Lérisson has been the LD since 2007. The duo treat him as a third member. *Woman Worldwide*
(2017–18): the "Toblerones", triangular pieces with LED, video and mirror faces; it won him the 2019 Opus stage
award.[S22][S23] *Hyperdrama* (2024–25): the "Mitobs", custom three-sided moving heads on recycled VL2500 bases. One
face is warm-white LED pixels, one a small screen, one a mirror. They are flown on Mégaoctet servo automation, with
mirrors on the back wall, plus a "wall of giant projectors" (Prolights EclPanel TWCXL with mirrored shutters) used for
output, strobing and pixel mapping. The show travels with 23 t of lighting.[S22][S24][S25]

**What makes it distinctive**
- **Shades of white, one exception.** "We agreed that we could use all the different shades of white." The only
  colour is red, for "Stress", "which has always been intense since the beginning".[S22] A reviewer: "that one
  horror-movie moment when the lights go red and they play 'Stress'".[S26]
- **The rig is the instrument and it moves in space.** Before releases "a raft of lights descend from the ceiling to
  just above their heads, adding tension before the euphoric release".[S27] The rigs move quickly over the band's
  heads.[S26]
- **Pitch black most of the time.** Gaspard Augé: "We have very small lights a bit everywhere because we're in pitch
  black most of the time." They rehearsed for six months so the moving rig wouldn't distract from the music.[S26]
- **Busked, no timecode.** "We don't use any timecode at all"; the crew knows the music.[S22] The show "isn't
  programmed or on rails", "no two shows are identical".[S28]
- **Reflections and mirrors** multiply a few sources. Lérisson tests physically because "3D visualisation just isn't
  the same as being there".[S22]
- **For a small rig:** the white-only discipline and the signature-colour exception cost nothing. Compression (light
  closing in) can be faked with a narrowing lit width. Mirrors are cheap later additions.

### Cross-cutting lessons for Summit's generator

1. **All three restrain.** Summit's current auto-scripter goes the opposite way from SoundSwitch (LIGHTING.md:
   dark bars 3 % vs 19 %, distinct colours 11 vs 6). The research says the artful end of the range is *darker and
   whiter* than SoundSwitch, not brighter and more colourful. This suggests a separate style preset (for example
   `restraint`), not a change to `club`.
2. **Time scales above the phrase.** Reveals over 15 minutes and 30-minute segments need state beyond one track:
   a set clock.
3. **Contrast beats level.** A lit room going dark at the drop, black between strobe flashes, one source in the dark.
4. **Accents come from the drums and the melody, not the grid.** Summit already detects kicks, onsets and impacts.
   Snares, rolls and melodic onsets are the missing classes.
5. **Every one of these shows is busked.** That favours blocks the live layer can fire (overrides, scenes, pads) as
   well as the generator.

---

## 2. Twenty building blocks, most conventional (1) to least (20)

Columns: trigger = when the generator uses it; rig = **now** (works on wedges + bars) / **better with** X / **needs** X.

| # | Block | One line | Trigger | Parameters | Rig | Inspiration |
|---|---|---|---|---|---|---|
| 1 | Kick Pulse | Intensity jumps on each beat and decays | verse / drop grooves with steady kick | every_beats, decay, min, spread | now | universal; Warren "strobe on the beat"[S7] |
| 2 | Colour Chase | Palette steps across the line | verse / drop phrases | colours, step, spread, direction, fade | now | universal |
| 3 | Drop Hit | White flash on the drop downbeat, decaying | drop start, impacts | colour, decay | now | universal; MSG drops[S7] |
| 4 | Build Riser | Accelerating chase, swell, desaturation, ramping strobe into the drop | build sections, risers | strobe, movement, tension, release | now (exists: Build) | universal; Skrillex-style builds |
| 5 | Pre-drop Black | 1–2 beats of black before the drop | last beat(s) of a build | beats | now (exists) | Skrillex drop silences *(unsourced)* |
| 6 | Rainbow Flow | Continuous hue rotation | party style, long grooves | cycle, spread | now | universal |
| 7 | Odd/Even Alternate | Two colours swap between alternate fixtures | verses | colours, every | now | universal |
| 8 | Hat Sparkle | Random fixtures flash on 8ths/16ths | high-band-heavy grooves | every, density | now | universal |
| 9 | Phrase Fill | Fast run in the accent colour on a phrase's last bar | phrase ends in drops/verses | step, colour | now (exists) | universal |
| 10 | Mirror Chase | Symmetric chase from the centre outwards or the ends inwards | drops, builds | origin, step, colours | now | Warren's paired, counter-rotating mirrorballs[S21] |
| 11 | Earned Colour | Whites only (2700–6500 K) until a chosen climax; then colour, plus a one-colour signature exception | track / set arc | white range, earn point, signature colour | now | Warren Velodrom[S17]; Justice whites + "Stress" red[S22] |
| 12 | Slow Sheet | A soft band of light sweeping across the rig over 8–64 bars, off the beat | intros, breaks, long deep grooves | period, width, softness, direction, temperature | now; better with movers | Warren 2700 K sheet[S14], tilting battens[S16]; Squidsoup waves[S18] |
| 13 | Unfurl | Fixtures switch on one by one from the ends to the centre (or centre out) across a section, then stay | first entrance of the beat, intro → groove | order, duration, per-fixture fade, hold | now | Warren Alexandra Palace pixel-by-pixel reveal[S16] |
| 14 | Compression | The lit width closes in over a tension stretch, then snaps open full-width at the release | builds, long tension, second drop | start/end width, centre, edge, release | now; better with movers (tilt down) | Justice descending raft[S27]; Skrillex trusses to the crowd[S5] |
| 15 | Zoetrope Accents | Strobe only on snares, stabs and rolls, black in between | hard drops, breakbeat/dubstep, rolls into drops | source, max rate, colour, black floor | now; better with real strobes | Warren "follow the drummer", zoetrope[S20] |
| 16 | House Lights → Drop | Warm, flat, lit room until the first big drop, which goes black and starts the show | first drop of a track or set | warmth, level, release | now | MSG 2023 house-light drop[S7][S8] |
| 17 | Single Source | Almost dark: one or two dim warm fixtures (a "desk lamp"), with rare brief "room reminders" | intros, ambient tracks, deep breaks | fixtures, warmth, level, breathe, reminder interval | now | Four Tet desk lamps[S14]; Justice "pitch black"[S26]; Warren walls[S17], single mirrorball[S14] |
| 18 | Note Lights | Melodic onsets light individual fixtures by pitch class; light plays the melody | sparse melodic passages (piano, plucks, vocal chops), no kick | mapping, decay, colour, min strength | now (analysis addition) | Squidsoup lights "twinkled to samples of birdsong"[S18] |
| 19 | Slow Accretion | Set-level arc: the rig gains one layer at a time over the night (wash → pulse → movement → strobe → colour) | across a DJ set (set clock) | layer order, minutes per layer, reset rules | now (needs set state) | Warren 30-minute segments[S16], "add more lights… slowly"[S14]; Red Rocks "grew and grew"[S10] |
| 20 | Freeze Frame | When the music stops dead mid-track, the lights freeze in place (or cut) until it returns | mid-track silences / stops / cut-outs | mode (freeze / cut / single), release | now (analysis addition) | Skrillex stop-start drops *(unsourced)*; FitzGerald "Timing is everything"[S13]; Justice in the dark[S26] |

---

## 3. Blocks 11–20 for review

Shared mapping vocabulary: **cue** = show cue (`start/end`, `color`/`color_to`, `intensity`/`intensity_to`, fades,
`strobe`, `effect`); groups `wedges`, `bars`, `all`, `fixture:<id>`; the analysis gives sections, per-beat curves
(`low/mid/high/loudness/novelty`), `kicks`, `onsets`, `risers`, `impacts`, and internally chroma. "New primitive" =
an addition to the show schema (fields are additive with serde defaults, so v1 stays valid).

### 11. Earned Colour

**Looks and feels like:** the track (or the first part of the night) plays in whites only: candle-warm 2700 K on the
wedges' amber + white for intros, cooler 5000–6500 K (white + a touch of blue) for driving parts. Everything else
(chases, pulses) still happens, but in temperature rather than hue. At one moment, usually the biggest drop, colour
arrives for the first time and lands like a punch. A track can instead have a **signature colour**: one hue used only
there (Justice's red for "Stress").

**Show model:** no new effect. It is a **palette policy** in the generator:
- `palette: "whites"`: a palette of 3 colour temperatures expressed as RGBWA. For the bars, which are RGB only,
  white is approximated as about (255, 170, 90) warm and (220, 230, 255) cool.
- New `GenParams`: `earn_colour` (`never` / `first_drop` / `last_drop` / `fraction:0.6`) and
  `signature_colour` (optional `Color`, used only after the earn point and only for that track).
- A small helper `Color::kelvin(k)` → RGBWA.

**How the auto-scripter decides:**
- In the new `restraint` style: always.
- In other styles: when the track's palette entropy would be low anyway (mood/texture tags like "dark", "deep",
  "minimal"), or when `colour_variety` < 0.2.
- Earn point: the drop with the highest energy and the strongest impact. If the track has no drop, colour is never
  earned.
- Signature colour: only with user opt-in per track (a field the timeline editor can set), so it stays rare.

**Feasibility:** fully works today. The wedges' white and amber make convincing whites; the bars are the weak point.
Mitigation: dim the bars or keep them in their cool white during the white phase.

### 12. Slow Sheet

**Looks and feels like:** a soft band of warm light, two or three wedges wide, drifts across the wall from one side to
the other over 16–64 bars, unhurried and not on the beat. The rest of the rig sits at a low floor. On uplighters it
reads as a lit patch sliding along the wall; on movers it would be a beam fan tilting across the floor. It is
hypnotic and calm, and it makes the room feel large.

**Show model:** new effect **`wave`**: `{period_beats, width, softness, direction: forward|backward|ping_pong,
floor, phase}`. It applies a continuous raised-cosine bump over fixture position (index/n for now; later venue x so
`all` can span wedges and bars). `run` with a tail is the nearest existing effect, but it steps per beat and its tail
looks discrete. `wave` is smooth and its period can be many bars. It is stateless and cheap (one cosine per fixture).
With movers: the same phase drives tilt.

**How the auto-scripter decides:**
- Intros and breaks of 16+ bars with low kick density or kick absent.
- Long grooves at low/mid energy in `chill`/`restraint`.
- Period = section length (one pass per section) or half of it with ping-pong.
- Never in drops, unless `movement` is low and the drop is long and steady (deep house).

**Feasibility:** works now with 10 wedges, which give enough points for a smooth band; the 5 bars give a coarser one.
Best run on the wedges with the bars as a dim floor.

### 13. Unfurl

**Looks and feels like:** the room starts dark. As the beat enters, the two outermost wedges fade up, then the next
pair, and so on, reaching the centre on the downbeat of the next phrase. The rig then holds there, fully revealed.
Variants: centre outwards, left to right, random order. It feels like the room is being built in front of you, and
the arrival (the pairs meeting in the middle) is a small event of its own.

**Show model:** possible **today** as per-fixture cues (`fixture:<id>` tracks with staggered `start` and `fade_in`),
but verbose. A clean primitive is a progress-driven effect like Build: **`reveal`**: `{order: ends_in | centre_out |
forward | backward | random, fade, hold_lit: true}`. Fixture i turns on at progress `rank(i)/n`. It composes with
colour and other cues because it only gates intensity (it is a mask).

**How the auto-scripter decides:**
- The first phrase where the kick or bass enters after a dark/sparse intro: the analysis already marks "kick absent →
  present".
- Duration = 1 phrase (8 bars) by default; 2 phrases for long intros.
- Also usable in reverse ("furl") over the outro.
- `centre_out` when the music enters from a single element (one vocal, one synth); `ends_in` otherwise.

**Feasibility:** fully works now. The rig being a straight line at stage left–right makes the geometry legible.

### 14. Compression

**Looks and feels like:** during a tension stretch the lit part of the rig narrows: 10 wedges, then 6, then 2 in the
middle, getting brighter as it shrinks. It feels like the room is pressing in, like the ceiling coming down. At the
release the whole width snaps on at once. With movers later: beams tilt down towards the audience's heads and then
throw back up.

**Show model:** a new progress-driven mask effect, **`aperture`**: `{width_from: 1, width_to: 0.2, centre: 0.5,
edge: 0.15, brighten: true, release: snap | fade}`. Alternatively it could be an option on Build:
`BuildParams.aperture`. Build's `tension` mode dims the room but keeps the chase over all fixtures, so it is a
different gesture. As an aperture option, a build could combine its chase with a closing width. Live: an override
kind, so it can be held on a pad.

**How the auto-scripter decides:**
- Builds that are long (≥ 8 bars) and rising.
- Breaks with a riser but no snare roll, where Build's chase would feel too busy.
- The second drop's build, to differ from the first (no immediate repeats, as the generator already does for looks).
- Rotation: on Build vs Compression for alternate builds, weighted by `movement` (low movement → Compression).

**Feasibility:** works now. The width reads clearly on a line of 10. Combine with the pre-drop black for maximum
contrast.

### 15. Zoetrope Accents

**Looks and feels like:** the rig is black. Every snare, clap, stab or drum-roll hit fires a single bright white flash,
and nothing fires on the grid. The room looks like a sequence of frozen photographs (Warren's "old time zoetrope").
On a roll into a drop the flashes stutter at the roll's rate, then the drop lands. It is aggressive, and it feels more
musical than a fixed-rate strobe because it plays the drummer's part.

**Show model:**
- **Analysis addition:** classify onsets into `snares` (mid-band onset with a broadband transient, low band quiet),
  `stabs` (mid/high harmonic onset with a short envelope) and `rolls` (runs of ≥ 4 snare-class onsets at ≥ 8th-note
  density).
- **Show:** either many short cues (works with today's schema, but hundreds per track) or a new event-driven effect,
  **`hits`**: `{times: [beat…], decay, colour, floor: 0}`, evaluated by binary search like cues.
- **Safety caps:** keep the existing ≤ 8 Hz cap, plus a minimum dark gap between flashes. Make it an explicit
  per-style switch, because the whole look is flashing.

**How the auto-scripter decides:**
- Drops and verses whose drum pattern is busy off the kick (half-time dubstep, breaks, DnB, trap). It is a better
  match than Kick Pulse where kick density is low but snare density is high.
- Rolls into impacts get the stutter.
- Needs `strobe` ≥ 0.6 (like the impact hits today).
- Rested regularly: never more than 8 bars in a row, then 8 bars of something else (MSG: "with regular breaks").

**Feasibility:** works now on software strobe, and a wedge at full white is bright. Better with a real strobe later.
The analysis classification is the main work.

### 16. House Lights → Drop

**Looks and feels like:** the track begins with the room plainly lit: all wedges and bars flat warm white (about
3000 K, amber + white) at around 60 %. There is no motion; it looks like the club's work lights are still on. The
build happens under "house lights". On the drop, everything goes black for a beat and then the real show begins.
It is a one-time reset of the room. It only works once, so it is precious.

**Show model:** existing cues only: a static warm cue on `all` from track start (or from the build) to the first
drop, then the existing pre-drop black and drop hit. A **set-level guard** ("used once per set") is new: generated
shows can't know the set, so either (a) it's a generator option the user ticks for a set opener, or (b) a scene /
live override "house" that the DJ fires and that auto-releases at the next detected drop (like Build's "ends at the
next drop").

**How the auto-scripter decides:**
- Off by default in generated shows.
- Suggested (in the "why" view) for tracks with a long intro, a single strong first drop (top-tier impact) and a high
  drop/intro energy ratio.
- In live mode: the DJ's "house" pad, auto-released on the next drop. This is how Warren used it: the only
  pre-planned cue of the night.

**Feasibility:** fully works now. The wedges' amber and white sell "house lights" convincingly.

### 17. Single Source

**Looks and feels like:** near darkness. One or two fixtures (a centre wedge, or one bar) glow at 15–30 % warm white,
like a desk lamp in an empty room. Intensity breathes very slowly (± 10 % over 16 bars). Every few minutes, for one
bar, all wedges come up very dim on the walls, "a reminder that they were still there", and go back down. It is
intimate and focused; people look at each other, not the lights.

**Show model:** existing primitives: `fixture:<id>` cues with `intensity`/`intensity_to` ramps, plus an occasional
dim wash cue on `wedges`. The only new things are generator rules and a `GenParams.restraint` (0..1) knob that
lowers base levels and chooses this look for quiet sections. The fixture choice uses venue positions (the nearest to
centre, or the DJ position if known).

**How the auto-scripter decides:**
- Ambient or beatless intros and breaks (kick absent, low loudness) in `restraint`/`chill`.
- Whole tracks with an "ambient/deep" mood tag.
- Reminder interval: 32–64 bars, on a phrase line, during a quiet bar.
- Never in drops.
- It also directly counters the current generator's "3 % dark bars".

**Feasibility:** fully works now. It is the cheapest block and possibly the biggest change in feel.

### 18. Note Lights

**Looks and feels like:** in a sparse melodic passage (a piano line, plucks, a vocal chop), each note lights one
wedge, placed by pitch from left (low) to right (high). It fades in tens of milliseconds to a second. The rig "plays"
the melody: a rising arpeggio climbs across the room, and a repeated note keeps hitting the same spot. Between notes
it is dark or at a low floor. This is the Squidsoup effect of lights "twinkling" to birdsong and piano.

**Show model:**
- **Analysis addition:** per onset, a pitch class (argmax of chroma in the onset frame), a strength and a "melodic"
  flag (harmonic, i.e. low spectral flatness, and not low-band).
- **Show:** new event effect **`notes`**: `{events: [{t, pc, s}], map: pitch_to_index | cycle, decay, colour,
  colour_by_pitch: bool}`. Twelve pitch classes are folded onto 10 wedges; with octave information later, low → left.
  It can be emitted as cues today, but there would be many.

**How the auto-scripter decides:**
- Sections with no kick, moderate onset density (2–8 per bar) and strong chroma clarity: piano intros, breakdowns
  with a lead line, melodic techno breaks.
- Off when onsets are too dense (it turns into noise; use Hat Sparkle instead).
- Colour: whites by default, or `colour_by_pitch` on the circle of fifths for `party`.

**Feasibility:** works now on the 10 wedges (10 "keys"). The analysis side is new but modest: chroma and onsets
already exist.

### 19. Slow Accretion

**Looks and feels like:** over a DJ set the lighting "vocabulary" grows. For the first 20–30 minutes only washes and
whites. Then pulses are allowed, then movement (chases, runs, waves), then strobe, then colour, so that the peak hour
has everything. Each track's show is the same file, but what it may *use* depends on where the night is. In a single
long track, the same idea compresses: each new section may add at most one layer.

**Show model:** a new **render-time layer budget**:
- Cues get an optional `layer` tag (`wash`, `pulse`, `movement`, `strobe`, `colour`, `accent`); the generator sets
  it.
- The renderer applies a mask from a **set clock**. It falls back gracefully: masked layers drop to their parent wash
  colour/intensity.
- The set clock is started by the user ("start set" in Lighting) or by the first play after a long idle.
- Schedule: an editable list, for example `[wash 0, pulse 20, movement 40, strobe 70, colour 90]` minutes.
- The per-track version is a generator rule (no schema change).

**How the auto-scripter decides:** it is not a per-track choice; the user arms it per set. The generator always tags
layers, so any show can be gated. In autoloop mode the same budget limits the autoloop level.

**Feasibility:** works now. It is mostly software. It needs the `layer` tag and the set clock, which crosses tracks:
the one block here that does.

### 20. Freeze Frame

**Looks and feels like:** the music stops dead mid-track (a half-bar cut, a silence before the drop, an a-cappella
gap), and the lights stop with it. Whatever look was running freezes exactly where it was, with no fade. Chases halt
mid-step and colours hang. When the sound returns, everything resumes, or the return gets a hit. The variant `cut`
goes to black instead, and `single` leaves one fixture on. The lights behave as if they were made of the music.

**Show model:**
- **Analysis addition:** `gaps`: stretches ≥ ½ beat where loudness drops more than ~20 dB below the local level and
  then returns, excluding the track's start and end.
- **Show:** new effect **`freeze`** `{at: beat, mode: freeze | cut | single}` on an `all` cue covering the gap. The
  renderer evaluates the layers underneath at time `at` instead of now. That is stateless and cheap, since the
  evaluator is a pure function of time.
- **Live:** a "freeze" override (hold on a pad) that freezes the current output.

**How the auto-scripter decides:**
- Every detected gap.
- Mode by context: `cut` before a drop (it replaces the generic pre-drop black when an actual silence exists, so the
  black matches the real silence length); `freeze` mid-groove; `single` for longer a-cappella gaps.
- The return gets the drop hit if it is an impact.

**Feasibility:** fully works now. It is a stateless effect plus a gap detector.

### Suggested next step (for discussion)

A `restraint` style preset composed from 11 + 12 + 13 + 16 + 17 + 20, with 15 for hard drops. This would be the
"Warren/Lérisson" counterpart to `club`/`party`, and it fits the evaluation finding that Summit is currently brighter
and more colourful than both SoundSwitch and these designers. New primitives in rough cost order:
1. `wave`, `reveal`, `aperture`, `freeze` (pure evaluators)
2. `hits` / `notes` plus their onset classes
3. the `layer` tag and set clock

---

## 4. As built (blocks 11–20, 2026-12-18)

**Show schema v2** (`lighting/src/show.rs`, `SHOW_VERSION = 2`; v1 shows and SoundSwitch imports load and render
identically: `blocks::tests::parity_*`). New, all optional:

| field / effect | meaning |
|---|---|
| `blocks: [{block, start, end, why}]` | spans the timeline's Blocks lane shows, with reasons |
| `cue.layer` | `wash`/`pulse`/`movement`/`strobe`/`colour`/`accent` (untagged cues are inferred) |
| `wave {period_beats, width, softness, direction, floor, centre}` | a soft band drifting across the group; `centre` = start / static position (Physics Body drives it) |
| `reveal {order, fade, furl}` | mask: fixtures switch on (or off, `furl`) one by one over the cue |
| `aperture {width_from, width_to, centre, edge, brighten, release}` | mask: the lit width closes to the centre, brighter as it narrows |
| `hits {times, decay_beats, floor}` | black with one flash per listed (off-grid) beat |
| `notes {events, map, decay_beats, colour_by_pitch}` | one fixture per note, by pitch class |
| `freeze {at, mode: freeze/cut/single}` | holds the look at `at`, or black, or one light |
| `whites {kelvin, spread, steps}` | palette rule: recolours what's underneath to colour temperatures (real W/A on RGBWA) |

Masks (`reveal`, `aperture`, `whites`) shape the look on the tracks below them. **Analysis** (`analysis/src/events.rs`):
`hits` (snare / stab), `rolls`, `notes` (pitch class), `gaps` (dead stops), ≈0.6 ms per 6-minute track.
**Generator:** `GenParams.restraint` (0…1) and `GenParams.blocks.<id>` (each block's switch and parameters,
deep-merged over the style); the `restraint` style turns on 11, 12, 13, 14, 15, 16 (suggest), 17, 20
(`blocks/compose.rs`). Classic styles are unchanged. **Live:** House pad (`override.press {"type":"house"}`,
releases itself at the next drop), Freeze Frame (`{"type":"freeze_frame","mode":…}`), the set clock
(`accretion.arm/disarm/status`, `LiveCmd::Accretion`). **App:** Restraint in the style picker, "Building blocks"
in the Generate sheet (from `blocks.catalog`), House / Freeze / Set clock next to Build, a Blocks lane in the
timeline. Offline snapshots: `show_frames` example → `Summit --viz-show <frames.json> <outdir>`.

Eval (60 tuning tracks, rendered 10 wedges + 5 bars, median per track): SoundSwitch dark bars 18 %, 5 colours;
club 4 %, 14 colours (11 hue families); restraint 10 %, 12 quantised colours (7 hue families, most of them
temperatures of white before the earn point).

---

## Appendix: dropped blocks 1–10 (conventional)

1. **Kick Pulse:** intensity jumps on each beat and decays.
2. **Colour Chase:** palette steps across the line.
3. **Drop Hit:** white flash on the drop downbeat, decaying.
4. **Build Riser:** accelerating chase, swell and ramping strobe into the drop (exists as Build).
5. **Pre-drop Black:** 1–2 beats of black before the drop (exists).
6. **Rainbow Flow:** continuous hue rotation.
7. **Odd/Even Alternate:** two colours swap on alternate fixtures.
8. **Hat Sparkle:** random fixtures flash on 8ths/16ths.
9. **Phrase Fill:** fast run in the accent colour on a phrase's last bar (exists).
10. **Mirror Chase:** symmetric chase from the centre outwards or the ends inwards.

---

## Sources

- [S1] Production Club / Corey Johnson, Mothership history: <https://www.livedesignonline.com/special-report/sonny-and-flare-skrillex-tours-a-monster-a-set> (search summary; page refuses automated fetch); <https://www.production.club/productions/skrillex-cell>
- [S2] Miguel Risueño interview, Magnetic Mag: <https://magneticmag.com/2019/04/industry-insider-production-club-creative-director-lead-stage-designer-miguel-risueno-on-the-art-of-show-design/>
- [S3] Production Club, Spaceship MK3 / Dark Fighter: <https://www.production.club/productions/skrillex-mothership-tour>; <https://www.production.club/productions/skrillex-spaceship>
- [S4] 577.studio credits (FitzGerald LD, Davey Martinez operator): <https://www.577.studio/work/skrillex-mothership-tour>; Live Design MK3 plots: <https://www.livedesignonline.com/concerts/lighting-plots-skrillexs-spaceship-mk3>
- [S5] Billboard, Coachella 2014 (search summary): <https://www.billboard.com/culture/events/coachella-2014-skrillex-takes-control-of-the-cockpit-during-6051841/>
- [S6] The Pitch KC, Mothership tour stop: <https://thepitchkc.com/arts-entertainment/music/article/20565068/skrillex-welcomed-an-enthusiastic-crowd-to-his-mothership-on-saturday-night>
- [S7] LSi, "MagicQ powers Madison Square Garden party" (Ed Warren): <https://lsionline.com/news/magicq-powers-madison-square-garden-party>; EDM.com interview: <https://edm.com/interviews/skrillex-fred-again-four-tet-msg-rave-how-ed-warren-designed-lighting-lasers/>
- [S8] Variety via Yahoo, MSG concert review: <https://ca.news.yahoo.com/skrillex-fred-again-four-tet-230718889.html>
- [S9] Coachella 2023 coverage (Pedestrian, fan description): <https://www.pedestrian.tv/music/coachella-skrillex-fred-again-closing-set/>
- [S10] Run The Trap, Red Rocks 2025: <https://runthetrap.com/2025/05/17/review-skrillexs-red-rocks-set-was-five-hours-of-unfiltered-genius/>
- [S11] Miami New Times, Ultra 2025 (search summary): <https://www.miaminewtimes.com/music/ultra-miami-2025-day-two-review-skrillex-delivers-an-iconic-set-22772350/>
- [S12] GRAMMY.com, how DJs incorporate visuals (FitzGerald on Skrillex): <https://www.grammy.com/news/steve-aoki-skrillex-avicii-how-do-djs-incorporate-visuals-their/>
- [S13] Vari-Lite insights, Cory FitzGerald: <https://www.vari-lite.com/global/news/insights/cory-fitzgerald>
- [S14] Desk lamps, MSG restraint, single mirrorball, Velodrom sheet (Chauvet / EDM.com, search summaries): <https://edm.com/gear-tech/skrillex-fred-again-four-tet-msg-rave-how-ed-warren-designed-lighting-lasers/>; <https://edmhoney.com/?p=128214>
- [S15] Access All Areas, Squidsoup × Four Tet: <https://accessaa.co.uk/squidsoups-innovative-lighting-project-with-fourtet/>
- [S16] Chauvet, Ed Warren / Four Tet at Alexandra Palace: <https://chauvetprofessional.com/news/ed-warren-thinks-big-with-chauvet-professional-for-four-tet-at-alexandra-palace/>
- [S17] Chauvet, Color Talk with Ed Warren, Berlin Velodrom: <https://www.chauvetprofessional.com/news/color-talk-with-ed-warren-four-tet-at-berlins-velodrom>
- [S18] Evening Standard via Yahoo, Four Tet at Alexandra Palace: <https://uk.news.yahoo.com/four-tet-alexandra-palace-review-080951828.html>
- [S19] Concert review, Four Tet Brooklyn (Squidsoup): <https://www.yahoo.com/entertainment/concert-review-four-tet-concert-203849475.html>; Guardian (Kitty Empire) via inkl: <https://www.inkl.com/news/four-tet-review-lets-there-be-lights-and-a-touch-of-magic>
- [S20] Chauvet, Ed Warren "Spontaneous Light": <https://chauvetprofessional.com/news/ed-warren-spontaneous-light/>
- [S21] Chauvet, Ed Warren "Mirror Ball Magic": <https://chauvetprofessional.com/news/ed-warren-mirror-ball-magic/>
- [S22] ALIA, inside Justice's Hyperdrama tour: <https://alia.com.au/inside-justices-hyperdrama-tour-custom-fabrication-design-philosophy>
- [S23] Woman Worldwide / Opus award (search summaries): <https://alia.com.au/?p=71867>; Mixmag, Woman live debut: <https://mixmag.net/read/justice-share-a-video-from-their-woman-live-show-debut-news>
- [S24] Musiclights, Justice and EclPanel TWCXL: <https://musiclights.it/en/news/633/The-Justice-Tour-s-Brilliant-Comeback-with-EclPanel-TWCXL>
- [S25] AVL Times, Baracca 360 for Justice: <https://www.avltimes.com/post/110-baracca-360s-to-accompany-justice-at-the-paris-accor-arena>
- [S26] SPIN, Justice Hyperdrama interview: <https://www.spinmagazine.com/2024/04/justice-hyperdrama-interview/>
- [S27] Rolling Stone UK, Justice at Alexandra Palace: <https://www.rollingstone.co.uk/music/justice-london-alexandra-palace-live-review-photos-hyperdrama-47682/>
- [S28] Pollstar, Justice's management on the light show: <https://news.pollstar.com/2024/09/19/the-french-touch-justices-management-talks-bands-mind-blowing-light-show/>
