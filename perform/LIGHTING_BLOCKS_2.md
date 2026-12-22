# Summit Lighting — building blocks, batch 2: show, theatre, club and art lighting designers

Research and design only, 2026-12-18. No code changed. This continues `LIGHTING_BLOCKS.md` (batch 1: Skrillex, Four
Tet, Justice), whose blocks 11–20 are being implemented. Show model references are to `LIGHTING.md` (show schema v1,
effects, auto-scripter) and to the primitives batch 1 adds: `wave`, `reveal`, `aperture`, `hits`, `notes`, `freeze`,
the `layer` tag and set clock, and the `restraint` style / knob.

The user asked: "go out and find some famous lighting designers for shows and do another batch of take 20, drop the
10 most conventional." Part 1 is the research, part 2 lists all 20 blocks from most to least conventional, part 3
details the ten kept (11–20), and the appendix lists the ten dropped.

**Rig assumed (unchanged):** SoundSwitch MAIN. 10 Rockwedge RGBWA+UV uplighters in a line (x = −4.5 … +4.5 m, z = 2),
5 RGB LED bars behind them (z = 0.5), software strobe at 44 Hz. Movers, fog and strobes may come later.

**No duplicates with batch 1.** Each block below was checked against batch 1's twenty: Kick Pulse, Colour Chase, Drop
Hit, Build Riser, Pre-drop Black, Rainbow Flow, Odd/Even Alternate, Hat Sparkle, Phrase Fill, Mirror Chase, Earned
Colour, Slow Sheet, Unfurl, Compression, Zoetrope Accents, House Lights → Drop, Single Source, Note Lights, Slow
Accretion and Freeze Frame. Where a new block sits near one of them, its entry says how it differs.

---

## 1. Research

**Sourcing note.** Several trade-press pages (Live Design in particular) refuse automated fetches. Their content here
comes from search-engine summaries and is marked "(search summary)" in the source list. A first search attributed the
"Darkness Designer" quote to Patrick Woodroffe. Fetching the page showed that it is Paul Pyant's, and it is attributed
to him below. Points that rest on general knowledge rather than a source are marked *(unsourced)*.

### Willie Williams (U2, 1982–present)

- **Principle: hold strong simple looks and get out of the way.** "I like to build very strong, bold, simple lighting
  looks, and pretty much leave them there." "A lot of the show is very simply lit… But then of course there are other
  times when you have to push all the buttons." "I wanted times when basically I just get out of the way, and we let
  the band do it."[T1] He also said: "if you… come out talking about the lighting, then something is terribly
  wrong."[T1]
- **Structure.** The rare all-buttons moments only work because most of the show holds still. Williams called
  iNNOCENCE + eXPERIENCE "actually very minimal in a spread-all-over-the-arena kind of a way"[T2] (search summary).
- **A single image as a frame.** The 2015 tour opened with Bono under a single bare bulb, an idea Bono had during the
  360° tour as a contrast to the huge steel structure. It evokes the Cedarwood Road bedroom where he started. In 2018
  the same bulb closed the show.[T2][T3] The show's first image was also its last.
- **Audience.** "We use lighting design to guide audiences" (Showlight 2025)[T1b] (search summary).

### Rob Sinclair (Tame Impala, Massive Attack, Peter Gabriel, Adele)

- **Principle: timing and restraint, light on the stage and not on the audience.** He prefers to "concentrate light on
  stage rather than in the audience". He avoids downstage blinders, which create "a barrier between stage and
  audience", and he tries not to lean on moving fixtures. "Timing really is everything."[T4]
- **Techniques.**
  - **Silhouettes:** "a way of selectively showing someone, of amplifying motion."[T4]
  - **A recurring "big line of backlight on the floor".**[T4]
  - **Tiny colour steps:** on a white-only tour, colour moved in "small increments", for example from a quarter to a
    half CTB.[T4]
- **Entrances and exits.** Lasers can "outstay their welcome", so their arrival and departure are planned.[T4] Every
  feature gets a dramaturgy: it comes in, it does its job, and it leaves.
- **"Unfinished light":** a show is "never a complete work". It keeps being refined on the road.[T4]

### Patrick Woodroffe (Rolling Stones, Olympic ceremonies) and Paul Pyant (theatre/opera)

- **Woodroffe on darkness for listening.** Stevie Wonder would say every night, "Hey Patrick, take away the lights!",
  and Woodroffe took down all the light in the auditorium so the audience listened in total darkness.[T5] (search
  summary; Live Design refuses fetches)
- **Pyant:** "Sometimes I think I should be re-christened 'Darkness Designer!'"; "Nothing is more exciting than to be
  in a totally black space." He also calls light "the glue that holds everything together".[T6]
- **Lesson.** Darkness is not just a transition (batch 1's pre-drop black) or a ground with one lamp in it (batch 1's
  Single Source). It can be the cue itself, held while the music plays, so the audience is left to listen.

### Paule Constable and Jennifer Tipton (theatre and dance)

- **Constable: light carries dramaturgy and emotional temperature.** In theatre, "the link between them all, and all
  performance, is storytelling. Light is incredibly important because it can shift the space quickly"[T7] (search
  summary). On *Ivanov*: "the emotional temperature of the scene is reflected in the light needed"[T7] (search
  summary). Her work is summed up as "storytelling and dramaturgy and darkness"[T8] (search summary).
- **Tipton: light is like music.** She feels "light is like music"; it makes the audience "feel… see… think", and about
  99.9 % of audiences never notice it.[T9] She also holds that in dance darkness is forbidden, because you must see the
  movement, whereas in theatre you can listen[T9] (paraphrase). That is the reverse of Woodroffe's Stevie Wonder
  moment, and the rule follows from the medium: the eye leads in dance, the ear in music.
- **Lesson for a generator.** Theatre lighting tracks *meaning over time*: the same dramatic situation returns with the
  same light, and the tone of a scene sets its colour temperature. A DJ track has a structure of the same kind (hooks
  and choruses that return, harmonic mood), and Summit's analysis already sees it (self-similarity, chroma).
- **Not sourced.** That Tipton is known for low dance sidelight comes from general knowledge, not a fetched source.

### Club operators: Panorama Bar (Robert Grunwald, Natalie Heckl)

- **Grunwald, on the night as the unit.**
  - "To play with brightness and darkness is the key for me. But seeing it in a longer context than just in a 8 min
    track."
  - "It can be total darkness in the right moment or just bright lights at the climax."
  - "Maybe you just use one color for a long time and then change it when the right moment comes."
  - "You just start with a single lamp in the corner and add more and more lights."
  - "The lights always has to support the sound and the vision of the DJ."[T10]
- **Heckl** builds the show live, with no timecode, carrying the crowd through the DJ's journey[T11] (search summary).
- **Daylight as a light source.** At Panorama Bar the only daylight comes from the "intermittent flashing of the
  blinds" during sets[T12] (search summary). That a blinds-open moment is a peak ritual of the room is widely reported
  *(unsourced here)*.

### Robert Henke (Lumière, lasers)

- **Principle: one signal drives both sound and light.** He sends one set of commands, for example "circle" with size
  and speed, which is "interpreted by the laser computers as shapes and at the same time within Max for Live". He also
  feeds the laser control voltages back into the audio "to add a layer of glitchy digital noise", "completely in sync
  with the visual patterns".[T13]
- **Timbre equals texture.** "If you have a chaotic, noisy shape you hear a chaotic, noisy sound"[T14] (search
  summary). The shapes are scripted in the same language as his synthesis[T15] (search summary).
- **Quiet light.** He explored "the lowest possible level of brightness before the lasers stop working" and playing
  the lasers "very 'quietly' in a musical sense".[T13] Light has a dynamic range, and pianissimo is part of it.
- **Structure.** The piece ends with "Love", asking the audience to "forget about the abstract part".[T13]
- **Improvised:** "I put something in, I get something out and I react to it."[T13]

### Ryoji Ikeda (datamatics, test pattern) and United Visual Artists (Massive Attack, *100th Window*)

- **Ikeda: data as the image, made at the edge of perception.** *test pattern* converts "any kind of data (text,
  sounds, photos and movies) into barcode patterns and binary patterns of 0s and 1s". Its visuals are "converted and
  generated from sound waveforms in real-time" at "some hundreds of frames per second at certain points". It is stark
  black and white, testing "the threshold of human perception".[T16][T17]
- **UVA: information instead of imagery.** For Massive Attack's *100th Window* tour (2003) the band wanted a heavy
  visual element with no video. UVA built "LED typographic displays" fed by "real-time data gathering"[T18], described
  as a giant screen showing only information, information that is real even if abstracted[T18b] (search summary). Each
  show's content was updated on the day.
- **Lesson.** The rig can be a *readout*: it shows the music's data literally (its onsets as bits) rather than
  illustrating its mood.

### Jim Campbell (low-resolution LED works)

- **Principle: movement carries the information.** Campbell started from Bell Labs research on how low an image's
  resolution can go before it can no longer be recognised. "It is the movement that gives you the information"; his
  images "commonly don't even exist without their movement". Viewers are "decoding" them, filling in the blanks from a
  few hundred points of light.[T19] (search summary of LEDinside, Boing Boing and KQED)
- **Lesson.** With 10 wedges, the rig can still show a *body*: a lit thing with mass that is thrown, slows down and
  bounces. Motion that obeys physics reads as an object even when the resolution is tiny.

### James Turrell and Olafur Eliasson (perception)

- **Turrell, Ganzfeld.** *Breathing Light* is a Ganzfeld piece built "to entirely eliminate the viewer's depth
  perception"[T20]. Ganzfeld is "the loss of depth perception that arises when experiencing a lack of aural and visual
  stimulation", and his works "are best experienced over long periods"[T20b]. He wanted the work "to be light, not to
  depict or paint light"[T22] (search summary).
- **Turrell, Skyspaces.** In *Skyspace: The Way of Color*, LEDs inside the room change colour at dawn and dusk, and
  "colored light and the passage of time alter their perception of the sky's color"[T21]. The sky itself doesn't
  change; changing its *surround* makes it look different.
- **Eliasson, monofrequency light.** *Room for one colour* (1997): yellow mono-frequency lamps "reduce viewers'
  perception to shades of yellow and black"[T23]. *The Weather Project* (2003) turned the Turbine Hall into a
  "monochrome landscape" with the same lamps[T23b].
- **Lesson.** The eye adapts, and the generator can use that. Change below the threshold of noticing; the surround
  changing how a fixed light looks; adaptation to one colour leaving an afterimage in its complement. The
  afterimage/adaptation physiology is textbook vision science *(unsourced here)*.

### Shorter notes

- **LeRoy Bennett (Nine Inch Nails, Prince):** backlit panels producing "dark, massive shapes moving through the
  light"; the band performing in shadow behind a front screen[T25] (search summary).
- **Es Devlin:** "In concerts and theater, the audience is as essential to the ritual as the performers… calibrating
  the role of audience as protagonist"; mirrors "expanding very small spaces into infinite ones"; "The zoetrope is an
  important part of my jigsaw"[T26]. The zoetrope idea is already in batch 1 (Zoetrope Accents), and mirrors need
  hardware.
- **Daft Punk *Alive* (Martin Phillips):** the pyramid was timecoded, but the LD insisted he could run the whole show
  by hand if SMPTE failed, and both band and LD improvised around set cues[T27] (search summary). Fixed structure with
  live freedom on top is the same split as Summit's generated show plus live overrides.
- **Colour and music research:** in a cross-cultural study, music–colour matches were "mediated by emotion"
  (0.89 < r < 0.99 between the emotions of the music and of the colours chosen)[T24]. In the same research programme,
  faster major-mode music went with lighter, more saturated, yellower colours, and slower minor music with darker,
  bluer, desaturated ones[T24] (that detail is from a follow-up paper's summary of this research).

### Cross-cutting lessons (batch 2)

1. **Hold, then move.** Williams, Grunwald and Sinclair all value long holds and planned entrances and exits over
   constant change. Batch 1 already pointed that way (restraint).
2. **Dramaturgy.** Same music, same light (Constable); the opening image returns at the end (Williams); emotional
   temperature follows the harmony.
3. **Darkness for listening.** Darkness can be a long, deliberate cue, not just a transition (Woodroffe, Pyant,
   Grunwald).
4. **The light comes from the signal.** Timbre becomes texture (Henke), data becomes pattern (Ikeda, UVA), and motion
   becomes an object (Campbell).
5. **Design for the eye, not the fixture.** Changes below the threshold of noticing, contrast with the surround, and
   adaptation and afterimage all happen in the audience's eyes (Turrell, Eliasson).

---

## 2. Twenty building blocks, most conventional (1) to least (20)

Rig column: **now** = works on wedges + bars; **better with** X; **needs** X.

| # | Block | One line | Trigger / context | Parameters | Rig | Inspiration |
|---|---|---|---|---|---|---|
| 1 | Spectrum Bars | Each wedge shows one frequency band's level, like a VU meter | party style, any groove | bands, smoothing, colour map | now | generic sound-to-light *(unsourced)* |
| 2 | Hold Look | One bold static look held for a whole section, no motion | vocal sections, anthemic verses, "get out of the way" | look, level, min/max bars | now | Williams "leave them there"[T1] |
| 3 | Backlight Silhouette | Bars full behind the DJ, wedges dark: a hard line of backlight | breakdown entries, dramatic vocals | bar colour/level, wedge floor | now (bars are upstage); better with floor bars | Sinclair floor backlight, silhouettes[T4]; Bennett "dark massive shapes"[T25] |
| 4 | Daylight Flood | Whole rig snaps to cold daylight white (6500 K) for 1–2 bars, then drops back: the blinds opening | rare peaks, euphoric drops, set-level once per hour | temperature, bars held, rarity | now | Panorama Bar blinds[T12] |
| 5 | Edge Light | Only the outer fixtures lit, low and warm, centre dark: sidelight for bodies | grooves where the crowd is the show | width per side, warmth | now; better with low side fixtures | Tipton (dance sidelight, *unsourced*); "darkness is forbidden in dance"[T9] |
| 6 | Monochrome Room | The whole rig in one narrow hue (sodium amber) for a section; all variation is intensity | deep, hypnotic sections | hue, intensity motion | now | Eliasson *Room for one colour*, *Weather Project*[T23] |
| 7 | Micro-Increment Colour | Colour temperature steps by a tiny, fixed increment each phrase across a track | long tracks in `restraint` | step size, direction, range | now | Sinclair "small increments", ¼ → ½ CTB[T4] |
| 8 | Planned Exits | Every feature (strobe, chase, colour) gets an entrance, a maximum stay and an exit | generator rule over all sections | max stay per feature, exit style | now | Sinclair, lasers "outstay their welcome"[T4] |
| 9 | Bookend | The track's (or set's) opening look returns, unchanged, as its last image | intro + outro; set open/close | look, hold | now (set version needs the set clock) | Williams' bare bulb, opening 2015 and closing 2018[T2][T3] |
| 10 | Polyrhythm Phase | A chase in 3 (or 5) over the music's 4, drifting and realigning every few bars | long steady grooves, minimal techno | ratio, colours, realign accent | now | Steve Reich-style phasing *(unsourced)* |
| 11 | **Leitmotif** | Music that returns gets exactly the light it had before; new music gets new light | every track: hooks, choruses, repeated drops | similarity threshold, variation on return, motif count | now (analysis addition) | Constable, storytelling and dramaturgy[T7][T8] |
| 12 | **Emotional Temperature** | Each section's colour temperature and saturation follow its harmonic mood (major/minor, tension) | every section with clear harmony | warm/cool range, saturation, mode weight | now (analysis addition) | Constable "emotional temperature"[T7]; Palmer et al. music–colour emotion[T24] |
| 13 | **Listening Dark** | The whole room goes black for a full passage while the music plays: an invitation to listen | a-cappella vocals, piano interludes, the track's emotional centre | length cap, ember level, return | now | Woodroffe / Stevie Wonder[T5]; Pyant[T6]; Grunwald "total darkness in the right moment"[T10] |
| 14 | **Pianissimo Drop** | A whole drop played at threshold brightness (5–15 %) with full motion, saving the full level for a later drop | first of two drops, or a "cool" drop | level, which drop, motion kept | now (dimmer low end to test) | Henke "lowest possible level of brightness", "very quietly"[T13] |
| 15 | **Timbre Light** | Light texture comes straight from the sound: noisy sound flickers and grains, pure tones glow smooth, bright timbres turn cool | sound-design-heavy passages, risers, noise sweeps, acid lines | flatness→grain, centroid→temperature, envelope rate | now (analysis addition) | Henke "chaotic, noisy shape… chaotic, noisy sound", one signal for both[T13][T14] |
| 16 | **Physics Body** | A soft blob of light with mass is kicked by the kicks, slides, slows and bounces off the ends | grooves with clear kicks, playful tracks, breaks with a bassline | mass/friction, impulse, restitution, width, which hits | now | Campbell "the movement gives you the information"[T19]; Squidsoup particle system (batch 1 [S15]) |
| 17 | **Data Scroll** | The rig as a shift register: every 16th with an onset becomes a lit bit that scrolls across the room | percussive minimal grooves, intros of techno tracks | step, source onsets, direction, decay, bit colour | now | Ikeda *test pattern* (sound → binary/barcode)[T16]; UVA *100th Window* data-only display[T18] |
| 18 | **Ganzfeld Drift** | The whole rig one uniform colour, drifting so slowly no one sees it change, yet minutes later the room is another colour | long ambient/deep passages, background layer under other blocks | path through colour space, rate below threshold, uniformity | now; better with haze | Turrell Ganzfeld, "long periods"[T20]; Skyspace slow change[T21] |
| 19 | **Simultaneous Contrast** | The bars hold one fixed colour while the wedge surround moves through complements, so the bars appear to change colour without changing | grooves that need variation without new colour; `restraint` | fixed colour, surround path, surround level | now (strength to test in the room) | Turrell Skyspace, the surround changing the perceived sky[T21] |
| 20 | **Afterimage** | Saturate the room in one colour long enough to adapt the eye, then snap to neutral: the crowd sees the complementary colour that isn't there | long hypnotic build or break → drop; once per track at most | adapt colour, adapt time, release colour/level | now (strength to test) | Eliasson's adaptation to one colour[T23]; Turrell perception[T22]; afterimage physiology *(unsourced)* |

---

## 3. Blocks 11–20 for review

Mapping vocabulary as in batch 1. **Cue** = show cue (`start/end`, `color`/`color_to`, `intensity`/`intensity_to`,
fades, `strobe`, `effect`). **Groups** are `wedges`, `bars`, `all` and `fixture:<id>`. **Batch 1 primitives:**
`wave` (smooth raised-cosine band with a period/phase), `reveal` (progress mask), `aperture` (width mask), `hits`
(event flashes), `notes` (pitch-mapped events), `freeze` (evaluate at a frozen time), `layer` tag plus set clock, and
`restraint`. "New primitive" = an additive schema field with serde defaults, so v1 stays valid.

### 11. Leitmotif

**Looks and feels like:** the first chorus gets a look, say deep blue wash on the wedges with a slow white wave on the
bars. When the chorus returns three minutes later, that exact look returns with it, so the room *recognises* the
hook. A breakdown that quotes the intro's pad gets the intro's light. Material that is genuinely new gets light the
room hasn't seen yet. On the last return the motif may intensify (same look, bars added, higher level): a theatrical
reprise. The show stops feeling like a random sequence of looks and starts to have a plot.

**Show model:**
- **Analysis addition:** `motifs`. Cluster sections (or phrase chunks) by the beat self-similarity matrix the
  segmenter already builds (chroma + timbre + band energy), using average-linkage clustering with a similarity
  threshold. Each chunk gets `motif: u8` and `occurrence: u8`.
- **Generator:** look choice keyed by motif rather than drawn per chunk. The first occurrence picks a look from the
  pool as now; later occurrences copy it (`variation_on_return`: 0 = identical, 0.5 = same look with level/bars
  lifted, 1 = same palette but a new look). Today only drop palettes echo ("drop 2 echoes drop 1 in the next
  palette"); this generalises the echo to every section kind and to the look itself.
- **Schema:** an optional `motif` field on `sections` so the "why" view can say "returns as motif B (3rd time)" and the
  timeline can colour-code recurrences. No new effect.

**How the auto-scripter decides:**
- Always on as a policy. Its strength comes from `variation_on_return`, which is low for `restraint`/`club` and higher
  for `party` (where novelty matters more).
- No-repeat rules still apply *between different motifs*.
- When a track has only one motif (a loop-based tool track), this is a no-op, and Planned Exits / Slow Accretion keep
  it moving.

**Feasibility:** fully works now. The SSM and novelty are already computed, so the clustering is cheap. The risk is
over-matching: in four-on-the-floor music everything looks similar in timbre. Mitigation: weight chroma higher and
require a section-level match, not only a beat-level one.

### 12. Emotional Temperature

**Looks and feels like:** a minor-key breakdown sits in cool, slightly desaturated blue-white. When the harmony lifts
to the relative major in the next section, the room warms towards amber and the colours get richer, without anyone
noticing a "colour change" as such. Tense, dissonant passages (dense chroma, no clear key) drain towards grey-white.
The colour feels *right* for the music, because it tracks the music's mood rather than a palette rotation.

**Show model:**
- **Analysis addition:** per section, a `mode` estimate (correlation of mean chroma with Krumhansl major/minor key
  profiles; signed confidence, −1 minor … +1 major) and a `tension` value (chroma entropy / key-clarity). Tempo and
  loudness already exist.
- **Generator:** a palette policy, like batch 1's Earned Colour. Each section's palette is shifted on two axes:
  - **temperature/hue:** warm (amber/yellow) ↔ cool (blue/cyan), from mode × tempo;
  - **saturation and lightness:** from mode, tension and energy.
  It follows the direction found by Palmer et al.[T24]: major + fast → lighter, more saturated, yellower; minor + slow
  → darker, desaturated, bluer. It uses the `Color::kelvin` helper batch 1 adds. The wedges' white and amber do the
  warm end well.
- **Schema:** none. New `GenParams.emotion` (0 = off, 1 = palette fully driven by harmony) and the section `why`:
  "minor, clear key → cool".

**How the auto-scripter decides:**
- On by default at 0.5 in `club`/`chill`/`restraint`, low in `party` (whose rainbow palette is the point).
- Applied only where key clarity is above a threshold. Drum-only sections keep the neighbouring section's
  temperature.
- It composes with Earned Colour: in the whites phase only the temperature axis applies, which is exactly the
  2700–6500 K range.

**Feasibility:** works now. The mode estimate from chroma is crude but adequate at section level (whole sections,
not beats). The mapping direction is sourced[T24]; the exact amounts are ours and should be tuned by ear.

### 13. Listening Dark

**Looks and feels like:** the track drops into its a-cappella or its piano interlude, and the room goes black, all the
way: no single lamp, no floor, at most a 1–2 % ember on one bar so the space doesn't vanish entirely. It holds for 4
to 16 bars. People stop looking and start listening; the vocal suddenly fills the room. The return is gentle: one
fixture fades in on the next phrase, or the beat comes back with the full rig.

**How it differs from batch 1:**
- **Pre-drop Black** is 1–2 beats.
- **Freeze Frame's** `cut` follows a *silence* in the music. Listening Dark happens while music *plays*.
- **Single Source** keeps a lit lamp as the focal point. Here there is no focal point at all.

**Show model:** existing cues: a black (or ember) cue on `all`, last-wins, over the passage. The return uses batch 1's
`reveal` (`centre_out`, short) or a plain fade.
- **Analysis addition:** a `vocal_presence` / "exposed lead" flag per section: kick absent, low band low, mid-band
  harmonic energy high, low spectral flatness. The exposed-melody heuristic batch 1's Note Lights uses can share this
  code.
- **Live:** a "dark" pad that holds the black while pressed. Woodroffe's version was cued live every night.

**How the auto-scripter decides:**
- At most once per track. Only on an exposed-lead break of ≥ 4 bars that follows the track's peak (its emotional
  centre), never in the intro (that is Single Source's job).
- Length cap 16 bars; for longer breaks, the black covers the last 8 bars before the return.
- Off in `party`. Requires `restraint` ≥ 0.3 or the `chill`/`club` styles.
- Safety: generated darkness never exceeds the cap, and the venue's emergency/exit lighting is outside Summit's
  control *(note for the user)*.

**Feasibility:** fully works now.

### 14. Pianissimo Drop

(2026-12: Auto picks it in the Restraint style only; elsewhere it is added by hand. As an automatic choice it dimmed
the first drop of one track in three to 12 %, which reads as a broken show.)

**Looks and feels like:** the first drop hits with all its motion (chases, pulses, the drop hit), but at 5–15 % of
full, as if seen from far away or through smoked glass. Eyes adapt within seconds, so the patterns stay legible
*(unsourced: dark adaptation)*. It reads as cool and controlled, a promise. The second drop lands at full level and
feels twice as big because the room has a reference point. The inverse variant: a deep-house track whose whole drop
stays quiet, so the lights whisper while the bass is loud.

**Show model:**
- **Schema:** a per-section intensity scale, `section.level` (default 1.0), applied multiplicatively at render after
  all tracks are layered. It is a tiny addition that also helps the UI (a level handle per section in the timeline).
  Alternatively the generator scales every cue's intensity in the section, with no schema change, but then the user
  can't adjust it as one value.
- **Generator:** `GenParams.dynamics` (0..1) chooses whether a track with ≥ 2 drops holds back its first drop. The
  held-back drop's strobe/impact hits are scaled too (a quiet strobe still reads).

**How the auto-scripter decides:**
- Tracks with two or more drops of similar energy, where the generator would otherwise light them alike. The first
  drop goes pianissimo and the later (or louder) one goes full.
- Not for single-drop tracks, except in `restraint` with deep/minimal tags, where the whole drop is held at around
  30 %.
- Never in `big_room`.

**Feasibility:** works now in software. **Hardware check needed:** many LED fixtures step visibly at the bottom of an
8-bit dimmer (1/255 = 0.4 % per step; at 5 % there are only ~13 steps) *(unsourced, general LED behaviour)*. The
wedges have a separate dimmer channel. Test 5–15 % on the Rockwedges and bars for stepping and flicker, and set the
block's floor where fades stay smooth. A dimmer curve per profile may be needed.

### 15. Timbre Light

**Looks and feels like:**
- A white-noise riser makes the wedges *fizz*: each fixture flickers independently in a fine grain that gets denser as
  the noise gets louder.
- A sine-like sub or a pure pad makes the rig glow smooth and still.
- A resonant acid line sweeping up makes the colour slide from amber to icy white as the filter opens.

It is not strobing on the beat. The light has the same *surface* as the sound, which is Henke's "chaotic, noisy shape
↔ chaotic, noisy sound".

**Show model:**
- **Analysis addition:** two curves at 1/16-beat resolution (or the STFT hop, ~23 ms, downsampled):
  - spectral **flatness** (noisiness, 0 = tonal, 1 = noise);
  - spectral **centroid** (brightness), normalised within the track.

  Stored on the Analysis, not the show.
- **New primitive: `envelope` effect.** `{rate_beats: 0.0625, values: [u8…] (base64), target: intensity | grain |
  temperature, range: [a, b]}`. It is a sampled control curve evaluated by index, stateless, and it reuses the
  pattern of `hits`/`notes` (event data carried in the cue). Several `envelope`s can stack on one cue: centroid →
  temperature (via `Color::kelvin`), flatness → grain.
- **`grain`:** per-fixture pseudo-random intensity jitter, from a hash of (fixture index, frame bucket), so it is
  deterministic and stateless. Grain frequency is capped by the ≤ 8 Hz strobe rule per fixture. A noisy texture across
  10 fixtures can stay under that cap per fixture and still read as fizz.

**How the auto-scripter decides:**
- Risers (already detected), noise sweeps, and sections where the flatness variance is high (sound design is moving).
- Filter sweeps: centroid range > threshold within a section → temperature mapping on.
- Off in plain four-on-the-floor grooves with static timbre, where it would do nothing.
- In builds, it may replace Build's chase where the build is a noise riser and not a snare roll (Build's chase suits
  rolls; Timbre Light suits sweeps).

**Feasibility:** works now. Flatness and centroid come from the existing STFT pass. Data size: 1/16-beat × 2 curves
× ~1000 beats is about 32 KB of bytes per track at most, and only stored for sections that use it.

### 16. Physics Body

**Looks and feels like:** a soft blob of light, about two wedges wide, sits at the left end. The kick *throws* it to
the right; it slides, slows down and gets kicked again, bouncing off the right wall and coming back. On a busy
bassline it jitters about; in a sparse section it glides across the whole room on one kick. With 10 points of light it
reads as a *thing* with weight, because its motion obeys physics (Campbell: "the movement gives you the information").
A variant: two bodies, wedges and bars, that collide.

**How it differs from batch 1:** Slow Sheet (`wave`) moves at constant speed on a fixed period, and chases and runs
step on the grid. Here the motion is *caused* by the music's hits and has inertia, so its timing is never quite on
the grid.

**Show model:**
- **Generator-side simulation:** deterministic and seeded. A 1-D particle on [0, 1] with mass, friction, restitution
  at the ends, and an impulse per kick (or snare / onset class from batch 1's Zoetrope analysis), with strength from
  the onset strength. It is simulated at 1/16 beat at generation time.
- **New primitive: `path`.** Keyframed positions `{rate_beats, x: [u8…]}` (base64) that drive the centre of batch 1's
  `wave` band instead of its periodic phase: `wave.centre: path`. Evaluation stays a pure function of time (index
  plus interpolation), so seeking and looping work. The blob shape, width and softness come from `wave`.
- **Live variant:** the render thread can run the same physics from live kicks, since the renderer already sees deck
  positions and the show's kicks. Optional, later.

**How the auto-scripter decides:**
- Sections with a clear kick or bass pattern and moderate energy (verses, grooves, playful breaks), where a chase would
  be the default.
- Friction is set from tempo and density so the body doesn't pin against a wall: tuned so the mean position stays
  central and it reaches an end only on strong hits.
- Movement ≥ 0.5. Not in drops at `big_room` (too small a gesture), but good in `club` grooves and `chill`.

**Feasibility:** works now on the 10 wedges. The bars, with 5 points, are coarse; a second body on the bars works as
a slower companion. With movers later, the same path drives pan.

### 17. Data Scroll

**Looks and feels like:** the room becomes a ticker. Every 16th note that has an onset lights the leftmost wedge, and
each step everything moves one wedge to the right. The rhythm literally scrolls across the room as a moving barcode:
a four-on-the-floor kick is a regular dotted line, and a syncopated hat pattern is a ragged one. Two rows can carry
two sources: wedges = low/kick onsets, bars = high/hat onsets. Each stays black and white, Ikeda-stark, or takes one
colour. It is cold, precise and hypnotic, and it is the music's data shown, not interpreted.

**Show model:**
- **New primitive: `scroll` effect.** `{step_beats: 0.25, bits: "base64 bitstring", direction: forward | backward |
  centre_out, decay: 0..1, colour, floor}`. Fixture i at time t shows bit `floor(t/step) − i`, with the trailing decay
  inside a step. It is stateless and O(1) per fixture. Data: one bit per 16th, about 4000 bits (500 B) for a 6-minute
  track.
- **Generator:** the bits come from `kicks` / `onsets` (or batch 1's snare/stab classes) quantised to the 16th grid,
  with a confidence threshold.

**How the auto-scripter decides:**
- Percussive, sparse-to-moderate sections: minimal techno grooves, intros where drums enter alone, tool tracks.
- It needs onset density between about 3 and 12 per bar. Too few gives an empty line; too many fills the line solid
  and becomes noise.
- Tempo guard: at 16ths above ~120 BPM a single fixture can toggle at over 8 Hz. The generator switches to 8th steps,
  or sets a minimum on-time with decay so no fixture flashes faster than the existing ≤ 8 Hz rule.
- `restraint`/`club` mainly. In `party`, `colour_by_source`.

**Feasibility:** works now. A line of 10 is a natural 2.5-beat window at 16ths (5 beats at 8ths).

### 18. Ganzfeld Drift

**Looks and feels like:** every fixture shows the same colour at the same level: no pattern, no position, no beat.
Over 3–8 minutes the colour drifts, for example from pale rose through lavender to deep blue. Each step is below what
the eye notices, so nobody sees it change, yet when someone looks back the room is a different colour. Combined with
haze, the room loses its edges. It is the opposite of a "look change": change you only notice afterwards.

**How it differs from batch 1 and existing effects:**
- **Rainbow Flow** rotates visibly and is spatially spread.
- **Slow Sheet** is spatial.
- **Earned Colour** is a policy about *whether* colour may appear.
- This block is about change below the threshold of noticing, across a uniform field.

**Show model:**
- Mostly existing: a long cue on `all` with `color` → `color_to` over many bars.
- **Two additions** make it work:
  1. **Perceptual interpolation.** `color_space: "oklab"` on a cue (default stays linear RGB), so equal time steps
     give equal perceived steps. RGB-linear fades lurch through muddy midpoints and visible jumps.
  2. **Temporal dithering at low levels.** At 8 bits a slow fade from (180, 120, 200) to (60, 80, 220) moves each
     channel by one step every few seconds, and a single-step jump can be visible at low intensity. The renderer
     alternates adjacent DMX values across frames to approximate fractional values, at 44 Hz, which the eye
     integrates *(unsourced; standard LED dimming practice)*.
- **Uniformity:** the wedges (RGBWA) and the bars (RGB) must show the *same* colour, so the field must look uniform.
  That needs a per-profile colour calibration, starting with a measured matrix per fixture type. This is the same
  issue as Earned Colour's bar whites, and it is worth solving once.
- **Rate below threshold:** the generator limits ΔE(OKLab) per second to a small constant (`drift_rate`, tuned by eye).

**How the auto-scripter decides:**
- Long ambient or deep passages (≥ 32 bars, kick absent or steady and soft), and whole `chill`/`restraint` tracks as
  the *background layer* that other blocks sit on.
- In a set, with the set clock: the base colour of the night drifts across the hour.
- The path is chosen by Emotional Temperature (block 12) when that is on.

**Feasibility:** works now without haze, but the Ganzfeld effect proper needs haze (fog may come later). On bare
uplit walls it reads as a uniform colour wash that drifts imperceptibly, which is still the useful part. Dithering
and calibration are general renderer improvements.

### 19. Simultaneous Contrast

**Looks and feels like:** the bars (upstage, behind the DJ) hold one colour all section, for example a neutral
grey-white at 40 %. The wedges around them wash the walls in a saturated colour that changes per phrase: orange, then
teal, then magenta. Against orange walls the bars look bluish; against teal they look warm pink. They appear to change
colour every phrase while sending identical DMX the whole time. This is Turrell's Skyspace move: change the frame and
the unchanging thing changes.

**Show model:**
- No new primitive. It is a generator recipe: `bars` constant cue, `wedges` colour sequence chosen as rough
  complements of the colour the bars should *appear* to take. It is a small helper over Emotional Temperature's colour
  maths: target appearance → surround hue = target hue + 180°, high saturation.
- The "why" view explains it: "bars fixed (200, 200, 200); wedges orange → bars appear blue".

**How the auto-scripter decides:**
- Groove sections where the generator wants per-phrase variation but the style limits the number of distinct colours
  (`restraint`, Earned Colour's whites phase, where the wedges' warm/cool whites can act as the surround). There it
  gives apparent colour on the bars while the bars stay white.
- Not in drops (too subtle for peak energy).
- At most one or two sections per track.

**Feasibility:** works now in principle. **Strength uncertain** *(unsourced, needs testing)*. Simultaneous contrast is
strongest when the fixed area is small and surrounded, and when it is low saturation. The bars are small and sit
inside the wedge-lit wall, which is the right geometry. Whether the effect is strong enough at club distances and
levels must be tested by eye in the room. Treat it as a candidate pending a 10-minute test.

### 20. Afterimage

**Looks and feels like:** through a long hypnotic build or break, the room is held in one saturated colour, deep red,
on every fixture, unchanging, for 20–40 seconds. Then, on the drop (or the phrase line), everything snaps to neutral
white at a moderate level. For a few seconds the white room looks *cyan*: a colour that exists only in the crowd's
eyes, the complement of what they adapted to. Then it fades to true white. A variant releases to dark grey, which
shows the afterimage more clearly but with less energy. It is the strangest block here, and it costs nothing.

**Show model:**
- No new primitive: a long saturated cue on `all` followed by a neutral cue, last-wins.
- Generator constraints:
  - Adaptation time ≥ ~20 s of *unchanging* saturated colour: no chase, no pulse, no strobe, and only slow intensity
    motion if any.
  - The release colour must be neutral (white or grey) at moderate level (40–70 %, not full, which bleaches the
    effect).
  - The release must hold ≥ 4 s with no other colour.
  - These durations are rough psychophysics *(unsourced)* and need tuning by eye.
- Optional: a `ColorPolicy::Afterimage { adapt, release }` composite in the generator so the "why" view names it.

**How the auto-scripter decides:**
- Once per track at most, and rarely across a set (a set-level guard, like House Lights → Drop): the effect is
  surprising once and only a curiosity the third time.
- Context: a build or break ≥ 8 bars at ≥ 120 BPM (≥ 16 s), where Compression/Build would otherwise run, released on a
  drop with a strong impact, or a long breakdown released on the beat's return.
- Release to white suits Earned Colour's whites phase perfectly: a "colourless" drop that looks coloured.
- Off in `party` (which never holds still long enough).

**Feasibility:** works now in principle. Afterimage strength depends on how much of the visual field the colour fills:
uplit walls give a moderate field, and haze would help. **Needs a test in the room**. If the afterimage is too weak at
club scale, the block degrades gracefully into a dramatic saturated-hold → white-release transition, which still
works as a look.

### Suggested next steps (for discussion)

- **Cheap and broadly useful first:**
  - Leitmotif (11) and Emotional Temperature (12) are generator policies on existing analysis, with no new effect.
  - Listening Dark (13) uses existing cues plus an exposed-lead flag.
  - Pianissimo (14) is one `section.level` field.
- **New primitives, in rough cost order:**
  1. `scroll` (17)
  2. `path` as `wave.centre` (16)
  3. `envelope` + `grain` (15)
  4. OKLab interpolation and temporal dithering in the renderer (18; they also improve every fade in every show)
- **Perceptual blocks (19, 20) need a short supervised test in the room** before they go into the generator. A
  "perception test" scene in the Lighting UI (hold red 30 s → white; fixed bars with a changing surround) would answer
  it in five minutes, and fits the UI-first rule.
- Style fit: 11/12/13/18 belong in `restraint` and `chill`; 15/16/17 in `club`; 14 and 20 are dramatic devices for any
  style except `party`/`big_room`.

---

## Appendix: dropped blocks 1–10 (most conventional)

1. **Spectrum Bars:** each wedge shows one frequency band's level, like a VU meter.
2. **Hold Look:** one bold static look held for a whole section, no motion (Williams).
3. **Backlight Silhouette:** bars full behind the DJ, wedges dark, as a hard line of backlight (Sinclair, Bennett).
4. **Daylight Flood:** a brief cold-daylight white flood for 1–2 bars at a rare peak, like the blinds opening (Panorama
   Bar).
5. **Edge Light:** only the outer fixtures lit, low and warm, as sidelight for bodies (Tipton).
6. **Monochrome Room:** the whole rig in one narrow hue, all variation in intensity (Eliasson).
7. **Micro-Increment Colour:** the colour temperature steps by a tiny fixed amount each phrase (Sinclair).
8. **Planned Exits:** every feature gets an entrance, a maximum stay and an exit (Sinclair's lasers).
9. **Bookend:** the opening look returns unchanged as the last image of the track or set (Williams' bare bulb).
10. **Polyrhythm Phase:** a chase in 3 over the music's 4, drifting and realigning.

---

## Sources

- [T1] U2.com, "Willie Williams Explains Everything": <https://www.u2.com/news/title/willie_williams_explains_everything_1450>
- [T1b] Showlight 2025, "We use lighting design to guide audiences" (search summary; Chauvet profile): <https://chauvetprofessional.com/?p=38873>
- [T2] Live Design, "Willie Williams On U2's Innocence + Experience, Part 1" (search summary; page refuses fetch): <https://www.livedesignonline.com/concerts/willie-williams-u2-s-innocence-experience-part-1>; tour images / Denver review: <https://www.livedesignonline.com/concerts/u2-innocence-experience-tour-images>
- [T3] Wikipedia, Innocence + Experience Tour (bulb conceived by Bono during 360°): <https://en.wikipedia.org/wiki/Innocence_%2B_Experience_Tour>; U2.com, Experience + Innocence closing bulb (search summary): <https://www.u2.com/news/title/rich-in-spectacle-and-surprise>
- [T4] Chauvet Professional, "Rob Sinclair – Unfinished Light": <https://chauvetprofessional.com/news/rob-sinclair-unfinished-light/>
- [T5] Live Design, "Patrick Woodroffe And The Politics Of Failure" (search summary; HTTP 403 on fetch): <https://www.livedesignonline.com/news/patrick-woodroffe-and-politics-failure>
- [T6] Chauvet Professional, "Paul Pyant: Balanced Light": <https://chauvetprofessional.com/news/paul-pyant-balanced-light/>
- [T7] Live Design, "Q&A: Paule Constable" (search summary): <https://www.livedesignonline.com/theatre/q-a-paule-constable>
- [T8] Live Design, "Ballet Shoes: Paule Constable Lights The Fossil Family's Journey" (search summary): <https://www.livedesignonline.com/theatre/ballet-shoe>
- [T9] Wikipedia, Jennifer Tipton (citing Current Biography Yearbook 1997; NYT 1991 profile): <https://en.wikipedia.org/wiki/Jennifer_Tipton>
- [T10] Electronic Groove, interview with Robert Grunwald (Panorama Bar lights): <https://electronicgroove.com/interview-robert-grunwald-lights-panorama-bar/>
- [T11] Red Bull, light and sound engineers at The Hydra / Printworks (Natalie Heckl; search summary): <https://redbull.com/gb-en/light-and-sound-engineers-at-the-hydra-printworks>
- [T12] DJ Mag Top 100 Clubs 2013, Berghain (blinds in Panorama Bar; search summary): <https://direct.djmag.com/top100clubs/2013/18/Berghain>
- [T13] Ableton, "Robert Henke: Lumière": <https://ableton.com/en/blog/robert-henke-lumiere-lasers-interview>
- [T14] Hyperallergic, "From the Club to the Gallery, Electronic Music Made Visual" (search summary): <https://hyperallergic.com/from-the-club-to-the-gallery-electronic-music-made-visual>
- [T15] Vice / Creators Project on Lumière (search summary): <https://www.vice.com/en/article/jpv85k/electronic-music-pioneer-robert-henke-brings-the-laser-light-show-into-the-new-millennium>
- [T16] YCAM, Ryoji Ikeda *test pattern [nº1]*: <https://special.ycam.jp/datamatics/en/testpattern.html>
- [T17] CreativeApplications.Net, Ryoji Ikeda profile (search summary): <https://www.creativeapplications.net/project/ryoji-ikeda-profile/>
- [T18] UVA, Massive Attack *100th Window*: <https://www.uva.co.uk/features/massive-attack-100th-window>
- [T18b] Crack Magazine, "Data Distortion: the political visuals of Robert Del Naja and UVA"; Wikipedia, United Visual Artists (search summary): <https://crackmagazine.net/article/long-reads/robert-del-naja/>; <https://en.wikipedia.org/wiki/United_Visual_Artists>
- [T19] Jim Campbell: LEDinside "Philips: The LED Art of Jim Campbell", Boing Boing, KQED (search summary): <https://ledinside.com/node/20145>; <https://boingboing.net/2009/11/10/jim-campbell-the-art.html>; <https://kqed.org/arts/11086747/watch-jim-campbells-led-images-swimming-through-space>
- [T20] LACMA, *James Turrell, Breathing Light*: <https://www.lacma.org/art/exhibition/james-turrell-breathing-light>
- [T20b] MASS MoCA, James Turrell gallery guide: <https://massmoca.org/wp-content/uploads/2019/05/James_Turrell_gallery_guide.pdf>
- [T21] Smarthistory, *Skyspace: The Way of Color*: <https://smarthistory.org/seeing-america-2/skyscape-sa>
- [T22] Guggenheim, Turrell overview transcript (search summary): <https://www.guggenheim.org/wp-content/uploads/2021/08/Turrell_overview_transcript.pdf>
- [T23] Tate press release, *Olafur Eliasson: In real life* (*Room for one colour*): <https://www.tate.org.uk/press/press-releases/olafur-eliasson-real-life-0>
- [T23b] Tate, *The Weather Project*: <https://www.tate.org.uk/whats-on/tate-modern/unilever-series/unilever-series-olafur-eliasson-weather-project>
- [T24] Palmer, Schloss, Xu & Prado-León, "Music–color associations are mediated by emotion", PNAS 110(22), 2013: <https://pmc.ncbi.nlm.nih.gov/articles/PMC3670360>. The major/fast → light/saturated/yellow detail is from a follow-up paper's summary of the programme (search summary): <https://pmc.ncbi.nlm.nih.gov/articles/PMC6240980>
- [T25] Live Design, "You've Got Nails" / NIN coverage (LeRoy Bennett; search summary): <https://www.livedesignonline.com/you-ve-got-nails>
- [T26] SSENSE, "Through the Looking Glass with Stage Designer Es Devlin": <https://www.ssense.com/en-au/editorial/culture/through-the-looking-glass-with-stage-designer-es-devlin>
- [T27] Live Design, "Daft Punk Alive 2006/07, Top Concert Tour Design of All Time" (search summary): <https://www.livedesignonline.com/projects/daft-punk-alive-2006-07-top-concert-tour-design-all-time>
