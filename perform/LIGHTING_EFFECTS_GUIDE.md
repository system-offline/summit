# Lighting effects guide

<!-- Generated from perform/lighting/guide/effects.json by `cargo run -p perform_lighting --example effects_guide -- md`. Do not edit by hand: edit the JSON (the app's Help › Effects Guide reads the same file). -->

What each effect looks like on the rig, what in the music makes the generator use it, which setting turns it on or off, and how often it appears in your saved shows. The rig: **wedges** = the 10 front fixtures (the primary group), **bars** = the 5 bars (the secondary group), **pixel bars** = the bars in 53-ch mode (16 segments each). Strips: 16 frames, left to right then the second row, the pixel bars above the wedges.

Counts are of your 65 generated shows on 2026-12-20 (SoundSwitch imports not counted).

- [Styles](#styles)
- [Generate sheet settings](#generate-sheet-settings)
- [Motif: the movement across the rig](#motif-the-movement-across-the-rig)
- [Motion kit moves](#motion-kit-moves)
- [Pixel effects](#pixel-effects)
- [Ideas (building blocks)](#ideas-building-blocks)
- [Accent punctuation](#accent-punctuation)
- [Sections: builds, drops and the variation grammar](#sections-builds-drops-and-the-variation-grammar)
- [Colour](#colour)
- [Energy: High and Low](#energy-high-and-low)

## Styles

A style is a starting point: it sets the sliders and nudges which motif and ideas the generator prefers.

### Club

The default preset: intensity 85 %, strobe 50 %, movement 60 %, chase ×1, colour variety 50 %, build drama 60 %, blackout and dark intro on.

![Club](lighting/guide/strips/styles.style.club.png)

**On the rig.** Wedges carry the motif at tempo; bars pulse and sit out every other drop phrase. Pixel patterns default 65 % on 53-ch bars.

**What triggers it**

- Motif choice: no style bonus (music decides).
- Ideas lean towards physics_body, data_scroll, timbre_light, compression, freeze, unfurl, leitmotif, emotional_temperature, pixel_patterns: +0.12 each; earned_colour −0.15.
- Scheme prior 0.8: blood_red, fire, deep_cool, techno_rw; 0.7: uv_punch, red_blue; unlisted schemes 0.15 (weight 0.2 of the score).
- Strobe 50 %: drop-downbeat strobe 1 beat; no impact flashes (need ≥ 60 %).

**How you control it**

- Generate sheet › Feel: Club is the only feel (the club rig: 10 wedges + 5 pixel bars); 'Reset' puts every slider back to it.

**Interactions**

- Palette Auto + Scheme Off gives the 'club' family (orange/green, magenta/cyan, red/blue …).
- Ideas Auto (app default) replaces any preset blocks with its own picks.

**In your shows.** In 60 of 65 generated shows (92 %).

<sub>`styles.style.club` · style `club`</sub>

## Generate sheet settings

The sliders and switches in the Generate sheet, and everything each one changes. Movement in particular does much more than its label says.

### Brightness (was Intensity)

Master level: every section's level, the Build effect, drop hits and impact flashes are multiplied by it (20–100 %).

![Brightness (was Intensity)](lighting/guide/strips/settings.setting.intensity.png)

**On the rig.** Whole rig, wedges and bars alike. It scales; it never adds or removes an effect.

**What triggers it**

- Each phrase level = role level × (0.55 + 0.45 × the phrase's loudness) × Intensity.

**How you control it**

- Generate sheet › Fine tune › Brightness: this show only. Low / High on the Lighting screen turn the whole night down.

**Interactions**

- Energy Low multiplies it by 0.6 and caps every cue at 60 %.
- Restraint lowers non-drop sections further.

**In your shows.** In 65 of 65 generated shows (100 %).

<sub>`settings.setting.intensity` · setting `intensity`</sub>

### Flash (was Strobe)

How much strobing and white punctuation the generator writes: thresholds at > 0, ≥ 25 %, ≥ 60 % and > 75 %.

![Flash (was Strobe)](lighting/guide/strips/settings.setting.strobe.png)

**On the rig.** Whole rig ('all' overlay): white (or the scheme's strobe colour) flashing over whatever plays.

**What triggers it**

- > 0: strobe on each Drop downbeat (not choruses): 1 beat at ½-beat rate; > 75 %: 2 beats at ¼ beat.
- ≥ 25 % and Build drama 0: white strobe over the build's last bar (2 bars > 75 %).
- ≥ 60 %: white flash on every detected impact not within 2 beats of a drop.
- Build effect strobe ramp = Strobe × (0.5 + 0.5 × Build drama).

**How you control it**

- Generate sheet › Flash (None ↔ Every hit). Help line follows the thresholds: drop hits and build ends below 60 %, every impact from 60 %, longer and faster above 75 %.

**Interactions**

- Energy Low removes every strobe and flash.
- With a scheme, strobes take its strobe colour (base colour for ganzfeld, ember, pastel_drift, noir).
- Blocks (zoetrope, accents) strobe on their own terms.

**In your shows.** In 63 of 65 generated shows (97 %).

<sub>`settings.setting.strobe` · setting `strobe`</sub>

### Busy (was Movement, Boldness and the pixel amount)

Not just 'busy': it steers motif choice, step speed, fills, how often moves run, several ideas, sweeps, builds and even scheme choice.

![Busy (was Movement, Boldness and the pixel amount)](lighting/guide/strips/settings.setting.movement.png)

**On the rig.** Low = wedges pulse or wash with a glowing floor; high = chases/runs on 8ths, more moves across wedges + bars.

**What triggers it**

- < 15 %: motif becomes Wash (+1.0, others −1.0); no Motion moves; mirrored answers off.
- < 30 %: no phrase-end fills. < 35 %: Pulse motif +0.15.
- < 40 %: Slow Sheet may take verses; Compression alternates the other way.
- ≥ 55 %: groove mirror sweeps (1-beat steps ≥ 75 %).
- > 75 %: Run/Chase motif +0.08. > 80 %: motif steps on 8ths; drops cut into 4-bar phrases (no drop fills); Build chase reaches ⅛ beat sooner.
- Moving phrases share = 30 % + 70 % × Movement (+15 % for chase/alternate motifs).
- Pulse floor glow = 0.3 × (1 − Movement).
- Ideas: physics_body +0.1 × Movement; pair/pixel sweeps ±(Movement − 50 %); physics body needs ≥ 30 %.
- Scheme fit: Run weight 0.3 + 0.9 × Movement, Wash 0.8 × (1 − Movement).

**How you control it**

- Generate sheet › Busy (Calm ↔ Busy). Its one-line help names what the value does at that point (washes < 15 %, no fills < 30 %, 8ths and 4-bar drop phrases > 80 %).
- With the Effects rows, Busy also sets idea boldness and the bar pattern amount as the same step away from the feel's own values (a feel's preset plays exactly as before).

**Interactions**

- Pixel pattern amount is NOT set by Movement (style default / Advanced › Pixel patterns).
- Energy Low: later passes see Movement × 0.55; moves × 0.55 share.
- Sparkle and Rainbow looks exist only in the classic pools, which the app never uses (motif always on).

**In your shows.** In 65 of 65 generated shows (100 %).

<sub>`settings.setting.movement` · setting `movement`</sub>

### Chase speed

Multiplies the speed of every step: motif steps, chases, pulses and move cycles, snapped to ¼, ½, 1, 2, 4 or 8 beats.

![Chase speed](lighting/guide/strips/settings.setting.chase_speed.png)

**On the rig.** Wedges and bars: same pattern, faster or slower. Range ×0.25–×4.

**What triggers it**

- Step = written beats ÷ Chase speed, snapped to the nearest musical value.

**How you control it**

- Generate sheet › Fine tune › Chase speed.

**Interactions**

- Energy Low halves it (min ×0.25) and the motif never steps faster than the beat.
- Chill and Restraint presets use ×0.5.

**In your shows.** In 65 of 65 generated shows (100 %).

<sub>`settings.setting.chase_speed` · setting `chase_speed`</sub>

### Colours › Change (was Colour variety)

With Scheme Auto (default) it sets how many schemes a track may use; only with classic palettes does it mean per track / section / phrase.

![Colours › Change (was Colour variety)](lighting/guide/strips/settings.setting.colour_variety.png)

**On the rig.** Whole rig colour. Schemes: one hue at a time, the other slot dark, alternating phrases.

**What triggers it**

- Scheme Auto: < 30 % = 1 scheme; 30–70 % = home + a drop scheme from first to last drop; ≥ 70 % = also a breakdown scheme.
- Classic palettes: < 20 % one palette; ≥ 40 % next palette per repeat; ≥ 50 % sister palette on odd phrases; ≥ 75 % per phrase.

**How you control it**

- Generate sheet › Colours › Change: Per track / Per section / Per phrase (10 / 50 / 85 %). With Auto colours or a scheme the tooltip says what it means there: one scheme, a second for the drops, a third for the breakdowns.

**Interactions**

- A fixed scheme ignores it (one scheme throughout).
- Max schemes (scheme_params, no UI) overrides it.

**In your shows.** In 65 of 65 generated shows (100 %).

<sub>`settings.setting.colour_variety` · setting `colour_variety`</sub>

### Build length (was Build drama)

How hard builds into drops wind up: 0 = no Build effect; above 0 the Build effect overlays the end of each build.

![Build length (was Build drama)](lighting/guide/strips/settings.setting.build_drama.png)

**On the rig.** Whole rig: accelerating chase in the build colours, swelling level, washing towards white (or the scheme hue), strobe ramp.

**What triggers it**

- Into a drop: 4 bars at > 0, 8 bars above 75 % (the 4/8/16 base is halved because the motif is always on).
- > 85 % and the build's energy < 0.5: 'tension' (room dims, only the chase pulses).
- Builds not into a drop also get it (16/8/4 bars), no hit.

**How you control it**

- Generate sheet › Fine tune › Build length (short: the last 4 bars, long: 8 bars with the motif). Effects › Builds Off sets it to 0 and also stops Roll and the build strobe ramp.

**Interactions**

- 0 with Strobe ≥ 25 %: a plain white strobe over the last 1–2 bars instead.
- With a scheme the wash goes only 15–35 % to white.
- Energy Low: no Build effect.
- Compression block alternates with it.

**In your shows.** In 65 of 65 generated shows (100 %).

<sub>`settings.setting.build_drama` · setting `build_drama`</sub>

### Blackout before drop

One beat of black (2 in Big room) right before each Drop section.

![Blackout before drop](lighting/guide/strips/settings.setting.blackout_before_drop.png)

**On the rig.** Whole rig goes dark for the last beat of the build, then the drop hits.

**What triggers it**

- Only before sections labelled Drop (not Chorus), and only if the section before isn't silent.

**How you control it**

- Generate sheet › Effects › Blackout before drop: Auto (the feel's), On, Off.

**Interactions**

- Shortens the drama-0 build-end strobe so it ends before the black.
- Energy Low drops it (a soft swell instead).

**In your shows.** In 63 of 65 generated shows (97 %).

<sub>`settings.setting.blackout_before_drop` · setting `blackout_before_drop`</sub>

### Keep quiet intros dark

Quiet intros (energy < 0.6) stay black until their last phrase, where the motif comes in sparsely.

![Keep quiet intros dark](lighting/guide/strips/settings.setting.dark_intro.png)

**On the rig.** Whole rig dark, then the centre wedges at half speed for the last intro phrase.

**What triggers it**

- Intro energy < 0.6 and more than one phrase; a grooving intro (≥ 0.6) is always lit at 45 %.

**How you control it**

- Generate sheet › Fine tune › 'Keep quiet intros dark'.

**Interactions**

- Restraint ≥ 50 % darkens intros regardless (grooving ones too, until the last phrase).
- Chill preset turns it off.

**In your shows.** In 63 of 65 generated shows (97 %).

<sub>`settings.setting.dark_intro` · setting `dark_intro`</sub>

### Restraint

Dims everything except drops: drops × (1 − 0.15 r), builds × (1 − 0.3 r), all else × (1 − 0.5 r).

![Restraint](lighting/guide/strips/settings.setting.restraint.png)

**On the rig.** Wedges and bars outside drops get darker; drops stand out more.

**What triggers it**

- Any value > 0 scales levels (skips sections a block already lit).
- ≥ 50 %: non-grooving intros stay fully dark; grooving intros ≥ 16 bars dark until their last phrase (Unfurl reveals it if on).

**How you control it**

- Generate sheet › Expert… › Building blocks › Restraint (Restraint feel = 70 %).

**Interactions**

- Not cleared by Ideas Auto (unlike the Restraint style's blocks).

**In your shows.** In 0 of 65 generated shows (0 %).

<sub>`settings.setting.restraint` · setting `restraint`</sub>

### Emotion

Strength of Emotional Temperature: key/mood shifts colour (minor cooler, major warmer and richer).

![Emotion](lighting/guide/strips/settings.setting.emotion.png)

**On the rig.** Whole-rig colour temperature and saturation per section; hues stay.

**What triggers it**

- With a scheme: per section temperature −0.7 × strength × valence, saturation down with tension and minor mood.

**How you control it**

- Generate sheet › Expert… › batch-2 blocks › Emotion.

**Interactions**

- Ideas Auto resets it to 0 unless Auto picks Emotional Temperature.
- Details are in the Ideas guide.

**In your shows.** In 39 of 65 generated shows (60 %).

<sub>`settings.setting.emotion` · setting `emotion`</sub>

### Colours (Palette and Scheme in one picker)

Classic palette family: Auto, Warm, Cool, Neon, Pastel, Rainbow. Choosing anything but Auto switches colour schemes off.

![Colours (Palette and Scheme in one picker)](lighting/guide/strips/settings.setting.palette.png)

**On the rig.** Three colours per section [main, contrast, accent]: wedges main/contrast, bars accent.

**What triggers it**

- Palette ≠ Auto with Scheme Auto → classic palettes from that family.
- Auto + Scheme Off → the style's family: club, chill→pastel, party→rainbow, big room→neon, restraint→club.

**How you control it**

- Generate sheet › Colours: Auto from the music, a colour scheme, or a classic palette. One list: a palette no longer silently overrides a scheme.

**Interactions**

- Scheme picker help says so: 'Auto defers to the palette you picked above'.
- Colour variety then means per track / section / phrase.

**In your shows.** In 65 of 65 generated shows (100 %).

<sub>`settings.setting.palette` · setting `palette`</sub>

### Variation

The variation number: same music + same settings + same number = the same show. Each subsystem draws its own stream.

![Variation](lighting/guide/strips/settings.setting.seed.png)

**On the rig.** None by itself; it picks among near-equal motifs, schemes, moves, ideas and looks.

**What triggers it**

- 'Generate' keeps the stored number; 'New variation' rolls 2–99 999.
- Changing one slider never reshuffles other subsystems' choices.

**How you control it**

- Generate sheet › Variation (folded): type a number, copy, Lock; footer › Try another.

**Interactions**

- Motif choice gets up to +0.22 random, schemes +0.035: close runners-up swap.

**In your shows.** In 65 of 65 generated shows (100 %).

<sub>`settings.setting.seed` · setting `seed`</sub>

### Locks (Variation, Motif, Scheme)

Keep parts across a new variation: the number itself, the motif, or each section's scheme.

**On the rig.** Locked motif or schemes stay identical; everything else re-rolls.

**What triggers it**

- Motif lock wins outright (score max).
- Scheme lock applies only if the section count still matches.
- Variation lock: batch regeneration and New variation keep the number.

**How you control it**

- Generate sheet › Variation (folded) › Lock, 'Motif: …', 'Scheme: …' capsules (single track, existing show).

**Interactions**

- Locks belong to the show: they are not remembered for the next track.

**In your shows.** In 2 of 65 generated shows (3 %).

<sub>`settings.setting.locks` · setting `locks`</sub>

### Motif layer (Cohesion)

One motif per track, every section a variation of it, instead of a fresh look per phrase.

![Motif layer (Cohesion)](lighting/guide/strips/settings.setting.cohesion.png)

**On the rig.** The whole track speaks one movement language (e.g. a centre-out pulse): intros small, builds widening, drops full, breakdowns dim echoes.

**What triggers it**

- On when cohesion ≥ 0.5 (default 1); below that the classic per-phrase look pools return

**How you control it**

- Not in the app: no slider or toggle exists; only the params JSON can turn it off

**Interactions**

- Motion kit, mirrored answers, phrase fills and the motif's pixel patterns all need it
- Motion ideas (slow sheet, zoetrope, note lights, physics body, data scroll) are confined to one structural peak
- So classic looks (Sparkle, Rainbow, Run pools, 'chase speeding up' builds) never appear in app-generated shows.
- Not in the app: no slider or toggle exists; only the params JSON can turn it off

**In your shows.** In 65 of 65 generated shows (100 %).

<sub>`settings.setting.cohesion` · setting `cohesion`</sub>

### Sweeps & moves (was Motion)

Per track, a kit of moves across wedges and bars as one picture: a groove move, a drop move, an answer move and a calm move.

![Sweeps & moves (was Motion)](lighting/guide/strips/settings.setting.motion.png)

**On the rig.** Wedges and bars carry the same move from the same bar line; bars draw it their own way (lit as it passes, along their length, or as a graph).

**What triggers it**

- Kit from the motif shape's pools, weighted by half-time / driving pulse, picked by the seed
- Phrases moving = (0.3 + 0.7 × Movement, +0.15 for chase/alternate motifs, max 0.95) × energy (High 1, Low 0.55); first phrase of drops and builds always moves
- Repeated sections reuse their earlier section's choices

**How you control it**

- Generate sheet › Effects › Sweeps & moves: Auto / On / Off, and 'n of 11 moves ›' for the single moves.
- Busy < 15 % still means no moves (a wash motif).

**Interactions**

- Wash motif → no moves
- Energy Low: 0.55× share, half-speed cycles, 80 % spread, peaks use the groove move, no roll
- Chase/alternate motifs: bars are offered to pixel patterns first

**In your shows.** In 21 of 65 generated shows (32 %).

<sub>`settings.setting.motion` · setting `motion`</sub>

### Big moments (was Ideas & Boldness)

Auto chooses, per track, which building-block ideas to use from the music; Boldness sets how many and how loud.

**On the rig.** Not a look: decides which blocks a track gets. Picks appear as chips on the Generate sheet's Ideas row (hover for the why and where).

**What triggers it**

- Each idea needs its passage (its fit); score = fit + style prior (+0.12 / −0.25) ± scheme affinity (≤ 0.075) + tiny jitter
- Boldness: −1.2 × (intensity − (0.35 + 0.65 × Boldness)) when above, +0.1 × (Boldness − 0.5) × intensity
- Budget 2 + round(2 × Boldness) signature ideas: < 25 % → 2, 25–74 % → 3, ≥ 75 % → 4
- Foundations don't count: Leitmotif, Emotional Temperature, Pixel patterns, Accent punctuation
- Greedy by score, needs ≥ 0.45; +0.08 per pairing with an earlier pick; conflicts and redundancies are skipped
- Recent-in-set: −0.15 per time a signature idea was used by the previous 3 tracks of the same multi-track generation

**How you control it**

- Generate sheet › Effects › Big moments: Auto / On (bolder) / Off; the row shows this show's picks and what was left out and why.
- Expert… › 'Use my hand-picked ideas instead of Auto': the only way to hand-pick (a banner shows it in the sheet). Touching a block never switches Auto off by itself.
- Timeline › right-click › Why is this here? › Leave out / Never use it.

**Interactions**

- Why an idea was left out (conflict, redundancy, budget, picked but no place) is in show.ideas.notes, not shown on the Ideas row
- Energy Low uses the High plan, then removes Zoetrope Accents and Freeze Frame
- With the Motif on, only one movement-language idea per track (one span)

**In your shows.** In 65 of 65 generated shows (100 %).

<sub>`settings.setting.ideas` · setting `ideas`</sub>

### Feel (was Style)

The preset the sheet starts from: Club, the only one (older shows saved with Chill, Party, Big room or Restraint load as Club). It sets every slider below. See Styles.

**What triggers it**

- Chosen by you; nothing in the music changes it.

**How you control it**

- Generate sheet › Feel shows the Club line. 'N changes from Club · Reset' and orange dots show what you moved; Reset puts Busy, Flash, Change and Fine tune back, the colours and variation stay.

**Interactions**

- Club's biases are listed under Styles.

<sub>`settings.setting.style` · setting `style`</sub>

### Effects › Chases

The motif's chase, run and alternate looks: lights stepping fixture to fixture on the beat.

**What triggers it**

- Off: the motif is never a chase, run or alternate (a pulse or a wash instead). On: those families get +0.6 in the motif choice (more than any lean from the music).

**How you control it**

- Generate sheet › Effects › Chases: Auto / On / Off.
- Timeline › right-click › Why is this here? names this row for its lights.

**Interactions**

- Every light on the rig comes from exactly one row (plain washes: Feel and Colours; white drop / impact hits: Flash). Tested: perform/lighting/tests/rows.rs.

<sub>`settings.row.chases` · setting `rows.chases`</sub>

### Effects › Pulses

The motif's pulse looks: the rig hitting with the kick.

**What triggers it**

- Off: the motif is never a pulse, an alternate motif's bars alternate instead of pulsing, a wash motif gets no pulse fill. On: pulse +0.6.

**How you control it**

- Generate sheet › Effects › Pulses: Auto / On / Off.
- Timeline › right-click › Why is this here? names this row for its lights.

**Interactions**

- Every light on the rig comes from exactly one row (plain washes: Feel and Colours; white drop / impact hits: Flash). Tested: perform/lighting/tests/rows.rs.

<sub>`settings.row.pulses` · setting `rows.pulses`</sub>

### Effects › Sweeps & moves

The 11 Motion moves, Mirror sweeps and the phrase-end fills.

**What triggers it**

- Off: Motion off, no Mirror sweeps, no phrase-end fills. A switched-off move is never used by a fill either (Comet off is really off).

**How you control it**

- Generate sheet › Effects › Sweeps & moves: Auto / On / Off.
- Timeline › right-click › Why is this here? names this row for its lights.

**Interactions**

- Every light on the rig comes from exactly one row (plain washes: Feel and Colours; white drop / impact hits: Flash). Tested: perform/lighting/tests/rows.rs.

<sub>`settings.row.moves` · setting `rows.moves`</sub>

### Effects › Along the bars

Anything that lights part of a bar: pixel patterns, Waterfall / Bar sweeps / Glitter, moves drawn along or graphed on the bars, accent swells climbing a bar.

**What triggers it**

- Off: every bar lights whole, one colour. On: Pixel effects on (one pixel language per track). Auto: as the generator picks.

**How you control it**

- Generate sheet › Effects › Along the bars: Auto / On / Off.
- Timeline › right-click › Why is this here? names this row for its lights.

**Interactions**

- Every light on the rig comes from exactly one row (plain washes: Feel and Colours; white drop / impact hits: Flash). Tested: perform/lighting/tests/rows.rs.

<sub>`settings.row.bars` · setting `rows.bars`</sub>

### Effects › Builds

Build drama, Roll into the drop, the build strobe ramp, the wash to white.

**What triggers it**

- Off: no Build effect, no Roll, no strobe ramp. On: Build length at least 60 %.

**How you control it**

- Generate sheet › Effects › Builds: Auto / On / Off.
- Timeline › right-click › Why is this here? names this row for its lights.

**Interactions**

- Every light on the rig comes from exactly one row (plain washes: Feel and Colours; white drop / impact hits: Flash). Tested: perform/lighting/tests/rows.rs.

<sub>`settings.row.builds` · setting `rows.builds`</sub>

### Effects › Blackout before drop

The beat (two in Big room) of black before each drop.

**What triggers it**

- Auto: the feel's choice (Chill: off). On / Off: always / never.

**How you control it**

- Generate sheet › Effects › Blackout before drop: Auto / On / Off.
- Timeline › right-click › Why is this here? names this row for its lights.

**Interactions**

- Every light on the rig comes from exactly one row (plain washes: Feel and Colours; white drop / impact hits: Flash). Tested: perform/lighting/tests/rows.rs.

<sub>`settings.row.blackout` · setting `rows.blackout`</sub>

### Effects › Accents

Accent punctuation: single hits on vocal chops, stabs, risers and impacts. *Opt-in: Auto never picks it; add it with + in the Ideas row.*

**What triggers it**

- Off by default (opt-in). On: every track with accent markers gets them.

**How you control it**

- Generate sheet › Effects › Accents: Auto / On / Off.
- Timeline › right-click › Why is this here? names this row for its lights.

**Interactions**

- Every light on the rig comes from exactly one row (plain washes: Feel and Colours; white drop / impact hits: Flash). Tested: perform/lighting/tests/rows.rs.

<sub>`settings.row.accents` · setting `rows.accents`</sub>

### Effects › Big moments

The signature ideas, with plain names: Drop to darkness (Listening Dark), Frozen flashes (Zoetrope Accents), Rhythm ticker (Data Scroll), Kicked ball of light (Physics Body), Slow colour drift (Ganzfeld Drift), …

**What triggers it**

- Auto: picked from the music per track. On: bolder (up to 4). Off: none. Hand-picked: Expert…

**How you control it**

- Generate sheet › Effects › Big moments: Auto / On / Off.
- Timeline › right-click › Why is this here? names this row for its lights.

**Interactions**

- Every light on the rig comes from exactly one row (plain washes: Feel and Colours; white drop / impact hits: Flash). Tested: perform/lighting/tests/rows.rs.

<sub>`settings.row.moments` · setting `rows.moments`</sub>

## Motif: the movement across the rig

Every generated show has one motif: one movement idea (a family and a shape) that every section varies. Chases, runs and travelling pulses sweep across the fixtures; this is the motif, not the Pixel effects switch. Only a Wash holds still, and it only wins when Movement is under 15 %.

### Chase

The track's motif as colour steps travelling across the rig (main ↔ contrast colour, plus a second colour in escalated drops).

![Chase](lighting/guide/strips/motif.motif_family.chase.png)

**On the rig.** Wedges step through colours position by position; bars run the same chase at half speed, mirrored, contrast colour against black. Hard cuts when gritty, crossfades when smooth.

**What triggers it**

- Straight four-on-the-floor: +0.2; driving 16ths: +0.18; half-time: −0.1
- Busy drops (> ~10 onsets/bar): +0.1; gritty texture: +0.1
- Style: party +0.1, chill −0.15; Movement > 75 %: +0.08; Movement < 15 %: −1.0
- Colour scheme affinity at the first drop: +0.3 × (scheme weight − 1) for this family
- Set memory: the last 3 tracks' motifs score lower (same family + shape −0.15, same family −0.06)
- Regenerate / a new Variation number: each candidate gets a seed jitter of 0…+0.22, so a close runner-up can win
- Step: half-time 2 beats; 8ths when driving and Movement > 50 %, or Movement > 80 %; else 1 beat. Crossfade 0 gritty / 0.4 smooth / 0.15 otherwise
- Straight = none below; driving 16ths = onsets on 16th off-beats > 1.5× those on the 8th (≥ 40); swung = ≥ 20 triplet-8th onsets, ≥ 0.6× straight-8th count
- Half-time = drops' kick density < 5 at ≥ 100 BPM; busy = drops > ~10 onsets/bar, sparse < ~7.7; gritty = spectral flatness > 0.36, smooth < 0.22

**How you control it**

- Generate sheet › Movement: < 15 % → never (−1.0)
- Advanced › Chase speed divides the step (snaps to musical values)
- Variation row › lock motif: the locked motif is kept whatever the scores
- Advanced › Cohesion is not in the app: the motif layer is always on (cohesion default 1)

**Interactions**

- Pixel bars: Wipe (Barcode when gritty) at peaks, Waterfall when calm; centre-out chase uses Shockwave / Kaleido
- With Motion on, a chase motif never 'comes home' on the wedges: they always carry a move and the bars go to pixel patterns; move share +0.15
- Afterimage / sparse / resolve sections soften the crossfade (+0.4, max 0.8)

**In your shows.** In 40 of 65 generated shows (62 %).

<sub>`motif.motif_family.chase` · motif_family `chase`</sub>

### Pulse

The motif as intensity pulses on the rhythm, staggered a little across positions so each hit ripples like a ring.

![Pulse](lighting/guide/strips/motif.motif_family.pulse.png)

**On the rig.** Each step the wedges flash and decay, offset 0.18 period per position (a ripple), over a glowing floor; bars pulse at half speed in the contrast colour.

**What triggers it**

- Half-time kick: +0.35; straight: +0.12
- Sparse drops (< ~7.7 onsets/bar): +0.12; smooth texture: +0.1
- Style: chill +0.2, restraint +0.12, big room +0.08; Movement < 35 %: +0.15; Movement < 15 %: −1.0
- Colour scheme affinity at the first drop: +0.3 × (scheme weight − 1) for this family
- Set memory: the last 3 tracks' motifs score lower (same family + shape −0.15, same family −0.06)
- Regenerate / a new Variation number: each candidate gets a seed jitter of 0…+0.22, so a close runner-up can win
- Decay share of the period: 0.35 gritty, 0.75 smooth, 0.55 otherwise; floor 0.08 (0.25 in calm sections) + 0.3 × (1 − Movement), max 0.6

**How you control it**

- Generate sheet › Movement: low values favour it; < 15 % → never (wash instead)
- Variation row › lock motif: the locked motif is kept whatever the scores

**Interactions**

- Pixel bars: Shockwave / Kaleido for centre-out pulses, Spectrum / Plasma otherwise
- Low Movement raises the floor, so the rig glows between pulses rather than going dark

**In your shows.** In 16 of 65 generated shows (25 %).

<sub>`motif.motif_family.pulse` · motif_family `pulse`</sub>

### Run

One lit position running along the rig with a fading tail (a scanner).

![Run](lighting/guide/strips/motif.motif_family.run.png)

**On the rig.** A single wedge lit, running across (or from the centre out) with a 2.5-step tail over a low glow at peaks; bars run the same at half speed, mirrored.

**What triggers it**

- Driving 16ths: +0.3 (and steps on 8ths); swung: +0.1; half-time: −0.1
- Busy drops: +0.1; Movement > 75 %: +0.08; Movement < 15 %: −1.0
- Style: chill −0.15
- Colour scheme affinity at the first drop: +0.3 × (scheme weight − 1) for this family
- Set memory: the last 3 tracks' motifs score lower (same family + shape −0.15, same family −0.06)
- Regenerate / a new Variation number: each candidate gets a seed jitter of 0…+0.22, so a close runner-up can win
- Only linear or centre-out shapes

**How you control it**

- Generate sheet › Movement
- Variation row › lock motif: the locked motif is kept whatever the scores

**Interactions**

- Pixel bars: Comet at peaks, Scanner when calm
- Floor 0.15 + 0.15 × (1 − Movement) at grooves/drops, 0.2 in afterimages so the rig never reads as mostly off

**In your shows.** In 6 of 65 generated shows (9 %).

<sub>`motif.motif_family.run` · motif_family `run`</sub>

### Alternate

Neighbouring wedges swap two colours on every step: every other light A / B.

![Alternate](lighting/guide/strips/motif.motif_family.alternate.png)

**On the rig.** Wedges alternate main/contrast colours, swapping each step; bars don't alternate, they pulse (contrast colour, soft, staggered).

**What triggers it**

- Swung groove: +0.35
- Gritty texture: +0.1
- Style: party +0.1; Movement < 15 %: −1.0
- Colour scheme affinity at the first drop: +0.3 × (scheme weight − 1) for this family
- Set memory: the last 3 tracks' motifs score lower (same family + shape −0.15, same family −0.06)
- Regenerate / a new Variation number: each candidate gets a seed jitter of 0…+0.22, so a close runner-up can win
- Linear shape only

**How you control it**

- Generate sheet › Movement
- Variation row › lock motif: the locked motif is kept whatever the scores

**Interactions**

- Pixel bars: Alternate at peaks, Helix when calm
- With Motion on, wedges always carry a move (never home); move share +0.15

**In your shows.** In 3 of 65 generated shows (5 %).

<sub>`motif.motif_family.alternate` · motif_family `alternate`</sub>

### Wash

A still colour: only the section's width and level change. The calm motif.

![Wash](lighting/guide/strips/motif.motif_family.wash.png)

**On the rig.** Wedges hold a steady colour across the lit width; bars a steady contrast colour. Steps every 8 beats (colour only).

**What triggers it**

- Movement < 15 %: +1.0 (every other family −1.0), so it wins there
- Movement ≥ 15 %: −0.3, so pulse (same bonuses) practically always beats it
- Sparse +0.12, smooth +0.1, chill +0.2, restraint +0.12
- Centre-out shape only

**How you control it**

- Generate sheet › Movement: < 15 % → wash

**Interactions**

- No Motion kit with a wash motif (Director is off)
- Phrase fills turn into pulses; Pixel bars: Shockwave / Kaleido

**In your shows.** In 0 of 65 generated shows (0 %).

<sub>`motif.motif_family.wash` · motif_family `wash`</sub>

### Sweeping (linear)

The motif travels left → right along each group (right → left when mirrored).

![Sweeping (linear)](lighting/guide/strips/motif.motif_shape.linear.png)

**On the rig.** Positions are the fixtures in order: chases and runs sweep from one end of the wedges to the other; bars go the other way.

**What triggers it**

- Even groove (drop vs rest energy gap < 0.3): +0.12
- The only shape for alternate; run may also be centre-out

**How you control it**

- Generate sheet › Movement
- Variation row › lock motif: the locked motif is kept whatever the scores

**Interactions**

- Motion kit pools: grooves ping-pong (1.0, +0.3 half-time) or comet (0.7, +0.5 driving); drops add centre out (0.5)
- Fills and rolls become comets

**In your shows.** In 34 of 65 generated shows (52 %).

<sub>`motif.motif_shape.linear` · motif_shape `linear`</sub>

### Centre-out

Both halves mirrored: the motif starts at the centre wedges and travels to the edges.

![Centre-out](lighting/guide/strips/motif.motif_shape.centre_out.png)

**On the rig.** Symmetric: centre wedges first, outer wedges last (pulses ripple outward like a ring); bars mirrored the other way.

**What triggers it**

- Big drops out of quiet (drop vs rest energy > 0.45): +0.12
- Exposed vocal / lead (> 0.3): +0.1
- Style big room: +0.15
- Wash is always centre-out

**How you control it**

- Generate sheet › Movement
- Variation row › lock motif: the locked motif is kept whatever the scores

**Interactions**

- Motion kit pools: centre out (1.0) and pincer (0.8)
- Pixel bars: Shockwave / Kaleido for pulse and chase

**In your shows.** In 17 of 65 generated shows (26 %).

<sub>`motif.motif_shape.centre_out` · motif_shape `centre_out`</sub>

### Edges-in

Mirrored, closing in: the motif starts at the outer wedges and travels to the centre.

![Edges-in](lighting/guide/strips/motif.motif_shape.edges_in.png)

**On the rig.** Symmetric, outer wedges first, centre last; bars mirrored the other way.

**What triggers it**

- Minor key (mean mode < −0.25): +0.12
- Always −0.05 (the least common shape)
- Only pulse and chase use it

**How you control it**

- Generate sheet › Movement
- Variation row › lock motif: the locked motif is kept whatever the scores

**Interactions**

- Motion kit pools: outside in (1.0), pincer (0.9), ping-pong (0.4)
- Bounce, wave and fill run inward with it

**In your shows.** In 14 of 65 generated shows (22 %).

<sub>`motif.motif_shape.edges_in` · motif_shape `edges_in`</sub>

### Phrase fill

The last bar of a phrase: the motif's fragment at 4× speed, mirrored, in the accent colour.

![Phrase fill](lighting/guide/strips/motif.structure.fill.png)

**On the rig.** Wedges flick quick mirrored passes in the accent colour for one bar (comet / closing passes when the phrase was a move); bars sit that bar out.

**What triggers it**

- Drops/choruses, or grooves with the kick in
- Phrase ≥ 8 bars (so drops at Movement > 80 %, cut into 4-bar phrases, get none)
- Movement ≥ 30 %; Energy High only

**How you control it**

- Generate sheet › Movement: < 30 % → none
- Energy: Low → none

**Interactions**

- A wash motif fills with a pulse
- Moving phrases end on motion passes against the phrase's direction

<sub>`motif.structure.fill` · structure `fill`</sub>

## Motion kit moves

On top of the motif, the Motion kit puts moves across the wedges and the bars in some phrases (30 % + 70 % × Movement of them). Generate sheet › Motion turns the kit off or switches single moves off. On pixel bars these moves also travel along or climb each bar.

### Ping-pong

One light sweeps across the wedges and back, easing into the turns.

![Ping-pong](lighting/guide/strips/motion.motion_move.ping_pong.png)

**On the rig.** A head (≈ one wedge wide, short afterglow) crosses the wedges and returns once per cycle; each bar lights as it passes, climbing bottom to top.

**What triggers it**

- Linear motif: groove pool 1.0 (+0.3 half-time), drop pool 0.8
- Edges-in motif: groove pool 0.4
- Calm pool 0.5
- Phrases moving = (0.3 + 0.7 × Movement, +0.15 for chase/alternate motifs, max 0.95) × energy (High 1, Low 0.55); first phrase of drops and builds always moves
- Cycle: 1 bar (2 bars half-time or > 150 BPM); peaks half that; calm 2×, afterimage/outro 4×; min 2 beats

**How you control it**

- Generate sheet › Motion: Off → never; Movement < 15 % or a wash motif → no moves
- Generate sheet › Motion › Sweeps checkbox (whole family)
- Generate sheet › Motion › Single moves › Ping-pong chip: click to leave it out (the others cover)

**Interactions**

- Advanced › Chase speed scales the cycle
- Also feeds the second-move and fallback pools

**In your shows.** In 16 of 65 generated shows (25 %).

<sub>`motion.motion_move.ping_pong` · motion_move `ping_pong`</sub>

### Pincer

Two mirrored lights sweep between the edges and the centre and back (a mirrored ping-pong).

![Pincer](lighting/guide/strips/motion.motion_move.mirror.png)

**On the rig.** Two heads start at the outer wedges (centre for a centre-out motif), meet and part again; bars light as they pass.

**What triggers it**

- Centre-out motif: groove 0.8, drop 0.6
- Edges-in motif: groove 0.9, drop 0.8
- Calm pool 0.4
- Phrases moving = (0.3 + 0.7 × Movement, +0.15 for chase/alternate motifs, max 0.95) × energy (High 1, Low 0.55); first phrase of drops and builds always moves

**How you control it**

- Generate sheet › Motion: Off → never; Movement < 15 % or a wash motif → no moves
- Generate sheet › Motion › Sweeps checkbox (whole family)
- Generate sheet › Motion › Single moves › Pincer chip: click to leave it out (the others cover)

**Interactions**

- Drawn as a ping_pong shape with mirror on, so motion:ping_pong also counts it

**In your shows.** In 8 of 65 generated shows (12 %).

<sub>`motion.motion_move.mirror` · motion_move `mirror`</sub>

### Comet

One light crosses the stage one way with a fading tail.

![Comet](lighting/guide/strips/motion.motion_move.comet.png)

**On the rig.** A head with a tail half a cycle long crosses wedges and bars together, then the next one; reversed phrases go right → left.

**What triggers it**

- Linear motif: groove 0.7 (+0.5 driving 16ths), drop 0.6 (+0.4 driving)
- Phrases moving = (0.3 + 0.7 × Movement, +0.15 for chase/alternate motifs, max 0.95) × energy (High 1, Low 0.55); first phrase of drops and builds always moves
- Cycle: half a bar; peaks a quarter; calm a full bar (min 1 beat)

**How you control it**

- Generate sheet › Motion: Off → never; Movement < 15 % or a wash motif → no moves
- Generate sheet › Motion › Sweeps checkbox (whole family)
- Generate sheet › Motion › Single moves › Comet chip: click to leave it out (the others cover)

**Interactions**

- Linear motifs' phrase-end fills and rolls also draw comets

**In your shows.** In 14 of 65 generated shows (22 %).

<sub>`motion.motion_move.comet` · motion_move `comet`</sub>

### Centre out

Two lights burst from the centre wedges to the edges.

![Centre out](lighting/guide/strips/motion.motion_move.centre_out.png)

**On the rig.** Mirrored heads fly outward fast then slow; every bar opens from its middle, centre bar first. Answering phrases reverse it into outside-in.

**What triggers it**

- Centre-out motif: groove 1.0, drop 1.0
- Linear motif: drop pool 0.5
- Phrases moving = (0.3 + 0.7 × Movement, +0.15 for chase/alternate motifs, max 0.95) × energy (High 1, Low 0.55); first phrase of drops and builds always moves
- Peaks: half period, less dead time (duty 0.75)

**How you control it**

- Generate sheet › Motion: Off → never; Movement < 15 % or a wash motif → no moves
- Generate sheet › Motion › Sweeps checkbox (whole family)
- Generate sheet › Motion › Single moves › Centre out chip: click to leave it out (the others cover)

**Interactions**

- Its reversed phrases draw an outside_in shape under the motion_centre_out lane

**In your shows.** In 20 of 65 generated shows (31 %).

<sub>`motion.motion_move.centre_out` · motion_move `centre_out`</sub>

### Outside in

Two lights close in from the outer wedges onto the centre.

![Outside in](lighting/guide/strips/motion.motion_move.outside_in.png)

**On the rig.** Mirrored heads converge on the centre wedges; bars close onto their middle. Answering phrases reverse it into centre-out.

**What triggers it**

- Edges-in motif: groove 1.0, drop 0.9
- Phrases moving = (0.3 + 0.7 × Movement, +0.15 for chase/alternate motifs, max 0.95) × energy (High 1, Low 0.55); first phrase of drops and builds always moves
- Peaks: half period, duty 0.75

**How you control it**

- Generate sheet › Motion: Off → never; Movement < 15 % or a wash motif → no moves
- Generate sheet › Motion › Sweeps checkbox (whole family)
- Generate sheet › Motion › Single moves › Outside in chip: click to leave it out (the others cover)

**Interactions**

- Centre-out motifs' fills also draw outside-in passes

**In your shows.** In 17 of 65 generated shows (26 %).

<sub>`motion.motion_move.outside_in` · motion_move `outside_in`</sub>

### Bounce

Two balls of light bounce symmetrically, landing on the beat, each rebound lower.

![Bounce](lighting/guide/strips/motion.motion_move.bounce.png)

**On the rig.** Mirrored balls launch from the centre (in from the edges for edges-in), impacts at 0, ½, ¾, ⅞ of the cycle; bars show the height.

**What triggers it**

- Never in the groove/drop/calm pools: second-move pool 0.4 (+ 0.15 from the generic pool)
- Groove/drop only if every matching sweep is off (generic pool 0.3)

**How you control it**

- Generate sheet › Motion: Off → never; Movement < 15 % or a wash motif → no moves
- Generate sheet › Motion › Bounce checkbox (whole family)
- Generate sheet › Motion › Single moves › Bounce chip: click to leave it out (the others cover)

**Interactions**

- Plays as the occasional answer / later-drop move

**In your shows.** In 5 of 65 generated shows (8 %).

<sub>`motion.motion_move.bounce` · motion_move `bounce`</sub>

### Wave

A wave of brightness rolls across the wedges.

![Wave](lighting/guide/strips/motion.motion_move.wave.png)

**On the rig.** A soft crest travels across (mirrored for centred motifs) over a low floor; bars draw the row as a graph of rising and falling heights.

**What triggers it**

- Calm pool 1.0: intros, breakdowns, outros, kickless quiet grooves
- Grooves and drops if every sweep and bounce is off
- Phrases moving = (0.3 + 0.7 × Movement, +0.15 for chase/alternate motifs, max 0.95) × energy (High 1, Low 0.55); first phrase of drops and builds always moves

**How you control it**

- Generate sheet › Motion: Off → never; Movement < 15 % or a wash motif → no moves
- Generate sheet › Motion › Waves checkbox (whole family)
- Generate sheet › Motion › Single moves › Wave chip: click to leave it out (the others cover)

**Interactions**

- Calm phrases move only if their draw is under share + 0.1

**In your shows.** In 8 of 65 generated shows (12 %).

<sub>`motion.motion_move.wave` · motion_move `wave`</sub>

### Fill & drain

The wedges fill up across the stage and drain again.

![Fill & drain](lighting/guide/strips/motion.motion_move.fill.png)

**On the rig.** The lit stretch grows across (from the centre for centred motifs) and drains the same way over 2 bars (4 when calm); bars fill bottom to top.

**What triggers it**

- Calm pool 0.8
- Grooves and drops if every sweep and bounce is off
- Phrases moving = (0.3 + 0.7 × Movement, +0.15 for chase/alternate motifs, max 0.95) × energy (High 1, Low 0.55); first phrase of drops and builds always moves

**How you control it**

- Generate sheet › Motion: Off → never; Movement < 15 % or a wash motif → no moves
- Generate sheet › Motion › Waves checkbox (whole family)
- Generate sheet › Motion › Single moves › Fill & drain chip: click to leave it out (the others cover)

**Interactions**

- Not the phrase fill (motif.structure.fill)

**In your shows.** In 4 of 65 generated shows (6 %).

<sub>`motion.motion_move.fill` · motion_move `fill`</sub>

### Call & response

The wedges sweep, then the bars answer with the same sweep.

![Call & response](lighting/guide/strips/motion.motion_move.answer.png)

**On the rig.** Wedges play a comet (or centre-out / outside-in for centred motifs) on even cycles, the bars the same on odd cycles, half a bar each.

**What triggers it**

- Groove sections only, the 2nd phrase of every 4 with the kick in
- Non-chase motifs keep their own look there 60 % of the time
- Phrases moving = (0.3 + 0.7 × Movement, +0.15 for chase/alternate motifs, max 0.95) × energy (High 1, Low 0.55); first phrase of drops and builds always moves

**How you control it**

- Generate sheet › Motion: Off → never; Movement < 15 % or a wash motif → no moves
- Generate sheet › Motion › Sweeps checkbox (whole family)
- Generate sheet › Motion › Single moves › Call & response chip: click to leave it out (the others cover)

**Interactions**

- Off → that phrase takes the second move instead

**In your shows.** In 10 of 65 generated shows (15 %).

<sub>`motion.motion_move.answer` · motion_move `answer`</sub>

### Roll

Builds: sweeps close in faster and faster while the lit width opens.

![Roll](lighting/guide/strips/motion.motion_move.roll.png)

**On the rig.** Comets (bursts or closing passes for centred motifs) at 1 bar → ½ → ¼ → ⅛ across the build, accelerating within each half-phrase; spread widens with the build.

**What triggers it**

- Every build (develop variation) while it's on; the build's first phrase always moves
- Energy Low: never (calm or groove move instead)

**How you control it**

- Generate sheet › Motion: Off → never; Movement < 15 % or a wash motif → no moves
- Generate sheet › Motion › Sweeps checkbox (whole family)
- Generate sheet › Motion › Single moves › Roll chip: click to leave it out (the others cover)

**Interactions**

- Off → builds use the groove move

**In your shows.** In 12 of 65 generated shows (18 %).

<sub>`motion.motion_move.roll` · motion_move `roll`</sub>

### Colour sweep

The next colour wipes across the whole rig, then back.

![Colour sweep](lighting/guide/strips/motion.motion_move.colour_sweep.png)

**On the rig.** Everything stays lit; a soft front wipes the next scheme colour across the wedges (bars a moment behind) over 2 bars, the next wipe the other way.

**What triggers it**

- Groove sections only: the 4th phrase of every 4, when the palette has two colours
- Non-chase motifs keep their own look there 40 % of the time
- Phrases moving = (0.3 + 0.7 × Movement, +0.15 for chase/alternate motifs, max 0.95) × energy (High 1, Low 0.55); first phrase of drops and builds always moves

**How you control it**

- Generate sheet › Motion: Off → never; Movement < 15 % or a wash motif → no moves
- Generate sheet › Motion › Sweeps checkbox (whole family)
- Generate sheet › Motion › Single moves › Colour sweep chip: click to leave it out (the others cover)

**Interactions**

- Off → that phrase takes the second move

**In your shows.** In 4 of 65 generated shows (6 %).

<sub>`motion.motion_move.colour_sweep` · motion_move `colour_sweep`</sub>

### Groove lock

The rig plays the track's own kick and bass, and the bars answer in the gaps.

![Groove lock](lighting/guide/strips/motion.motion_move.groove.png)

**On the rig.** The six middle wedges hit on the beats, the outer pairs on the notes between them (left and right in turn, both together for a centred motif), the bars strike one after another where the low end leaves room. A bar where the bass stops goes dark.

**What triggers it**

- Drops and choruses with a kick and at least two low notes a bar
- Opens the drop when the low end is syncopated (1.5 or more notes a bar off the beat); a straight kick gets it as the 2nd phrase (first drop) or the 3rd (later drops)
- The pattern is the one most bars of the phrase share, on 16ths; running 16ths are thinned to 8ths; every fourth bar keeps its own fill

**How you control it**

- Generate sheet › Motion: Off → never; Movement < 15 % or a wash motif → no moves
- Generate sheet › Motion › Beat checkbox, or Single moves › Groove lock chip: click to leave it out (the others cover)

**Interactions**

- Off → that phrase takes the drop move instead
- Mirror sweeps and the pixel languages take every second phrase of a long drop

<sub>`motion.motion_move.groove` · motion_move `groove`</sub>

### Booth Core

Centre two wedges and centre bar hold an intimate monolith while 80% of the stage stays black.

**On the rig.** Centre two wedges and centre bar hold an intimate monolith while 80% of the stage stays black.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.booth_core` · motion_move `booth_core`</sub>

### Side Columns

Outer wedge pairs and outer vertical bars frame a dark centre stage.

**On the rig.** Outer wedge pairs and outer vertical bars frame a dark centre stage.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.side_columns` · motion_move `side_columns`</sub>

### Low Floor

Wide rhythmic floor wedge pulse with all upper bars dark.

**On the rig.** Wide rhythmic floor wedge pulse with all upper bars dark.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.low_floor` · motion_move `low_floor`</sub>

### Upper Wall

Five vertical pixel bars pulse cleanly while the floor wedges rest dark.

**On the rig.** Five vertical pixel bars pulse cleanly while the floor wedges rest dark.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.upper_wall` · motion_move `upper_wall`</sub>

### Split Wall

Left half and right half of the rig alternate in hard-cut wall slams.

**On the rig.** Left half and right half of the rig alternate in hard-cut wall slams.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.split_wall` · motion_move `split_wall`</sub>

### Frame Pulse

Outer rig frame alternates with the inner centre core.

**On the rig.** Outer rig frame alternates with the inner centre core.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.frame_pulse` · motion_move `frame_pulse`</sub>

### Diamond

Centre expands to mid, contracts, then blasts outward to the edges.

**On the rig.** Centre expands to mid, contracts, then blasts outward to the edges.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.diamond` · motion_move `diamond`</sub>

### Chevron 3

Three-zone mirrored step ripple stepping cleanly from centre to edges.

**On the rig.** Three-zone mirrored step ripple stepping cleanly from centre to edges.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.chevron_3` · motion_move `chevron_3`</sub>

### Quartet

Four-fixture symmetric architectural blocks stepping across the rig.

**On the rig.** Four-fixture symmetric architectural blocks stepping across the rig.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.quartet` · motion_move `quartet`</sub>

### Pair Ladder

Five mirrored wedge pairs climb cleanly from centre out to both outer edges.

**On the rig.** Five mirrored wedge pairs climb cleanly from centre out to both outer edges.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.pair_ladder` · motion_move `pair_ladder`</sub>

### Pair Drop

Five mirrored wedge pairs collapse cleanly from both outer edges onto centre.

**On the rig.** Five mirrored wedge pairs collapse cleanly from both outer edges onto centre.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.pair_drop` · motion_move `pair_drop`</sub>

### Cross X

Floor wedges sweep left-to-right while vertical bars counter-sweep right-to-left.

**On the rig.** Floor wedges sweep left-to-right while vertical bars counter-sweep right-to-left.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.cross_x` · motion_move `cross_x`</sub>

### Shutter

Hard architectural half-beat full-rig gate with pitch-black gaps.

**On the rig.** Hard architectural half-beat full-rig gate with pitch-black gaps.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.shutter` · motion_move `shutter`</sub>

### Diagonal Slash

Asymmetric razor cone sweep from stage right to left, mirrored on answer bars.

**On the rig.** Asymmetric razor cone sweep from stage right to left, mirrored on answer bars.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.diagonal_slash` · motion_move `diagonal_slash`</sub>

### Vertical Jets

Synchronised bottom-to-top bar columns firing together with front wedge hits.

**On the rig.** Synchronised bottom-to-top bar columns firing together with front wedge hits.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.vertical_jets` · motion_move `vertical_jets`</sub>

### Matrix Grid

Stepped point-grid dots across the five vertical bars over floor haze.

**On the rig.** Stepped point-grid dots across the five vertical bars over floor haze.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.matrix_grid` · motion_move `matrix_grid`</sub>

### Double Tap

Syncopated 16th-note double-hit stab followed by pitch black.

**On the rig.** Syncopated 16th-note double-hit stab followed by pitch black.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.double_tap` · motion_move `double_tap`</sub>

### Stutter Gate

Rhythmic three-hit industrial gate on beats 1, 2.5, and 4.

**On the rig.** Rhythmic three-hit industrial gate on beats 1, 2.5, and 4.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.stutter_gate` · motion_move `stutter_gate`</sub>

### Half-Time Hammer

Two beats of dark tension followed by one massive architectural smash.

**On the rig.** Two beats of dark tension followed by one massive architectural smash.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.half_time_hammer` · motion_move `half_time_hammer`</sub>

### Odd/Even Columns

Alternating vertical columns with zero-floor hard cuts.

**On the rig.** Alternating vertical columns with zero-floor hard cuts.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.odd_even_columns` · motion_move `odd_even_columns`</sub>

### Corner Stab

Sharp alternating far-left and far-right corner punches.

**On the rig.** Sharp alternating far-left and far-right corner punches.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.corner_stab` · motion_move `corner_stab`</sub>

### Triad Step

Three-group marching blocks stepping across the rig.

**On the rig.** Three-group marching blocks stepping across the rig.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.triad_step` · motion_move `triad_step`</sub>

### Scan Beam

Narrow razor head sweeping across the stage with zero floor.

**On the rig.** Narrow razor head sweeping across the stage with zero floor.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.scan_beam` · motion_move `scan_beam`</sub>

### Pulse Burst

Short bright full-rig burst dropping cleanly into dark negative space.

**On the rig.** Short bright full-rig burst dropping cleanly into dark negative space.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.pulse_burst` · motion_move `pulse_burst`</sub>

### Backbeat Snap

Floor wedges punch beats 1 and 3 while vertical bars answer on 2 and 4.

**On the rig.** Floor wedges punch beats 1 and 3 while vertical bars answer on 2 and 4.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.backbeat_snap` · motion_move `backbeat_snap`</sub>

### Converge Flash

Outside-in pinch closing onto centre and ending in a full-rig snap.

**On the rig.** Outside-in pinch closing onto centre and ending in a full-rig snap.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.converge_flash` · motion_move `converge_flash`</sub>

### Expand Cut

Centre-out burst opening to both outer edges then cutting hard to black.

**On the rig.** Centre-out burst opening to both outer edges then cutting hard to black.

**What triggers it**

- Drawn into a track's club movement kit from the Dog Blood architectural pool

**How you control it**

- Generate sheet › Motion: Off → never

**Interactions**

- Excluded from Lounge energy when peak-only

<sub>`motion.motion_move.expand_cut` · motion_move `expand_cut`</sub>

## Pixel effects

Patterns drawn on the 16 segments of each bar (only when the bars run in 53-ch mode; in 8-ch mode each bar shows one colour). The Pixel effects switch governs these patterns only: sweeps across fixtures come from the Motif and the Motion kit.

### Waterfall & rise

A pixel-bar language for the whole track: segments cascade down the five bars as a wave, and the bars fill upward through builds.

![Waterfall & rise](lighting/guide/strips/pixels.idea.pixel_waterfall.png)

**On the rig.** Bars only; wedges untouched. 53-ch: falling segments with tails, staggered bar to bar; builds fill bottom to top. 8-ch: one colour per bar, a brightness wave across bars.

**What triggers it**

- Needs a quiet intro/break (≥ 8 bars, energy < 0.55) or a build (≥ 4 bars) straight into a drop; otherwise Auto never picks it
- Score 0.38, +0.18 with the quiet passage, +0.12 with a build into a drop, −0.25 × (track mean energy − 0.6) when above 0.6
- Signature idea: competes for the 2–4 signature slots (Boldness); −0.15 per recent track that used it; picked only at ≥ 0.45
- Per section: intro/break/outro slow cascade (one fall a bar); build rise one step a beat; first drop cascade every beat; later drops twice as fast from the centre bar

**How you control it**

- Generate sheet › Ideas row: click its chip to drop it, + adds it (one generation only)
- Generate sheet › Pixel effects: Off removes it; On forces one pixel language (the best-fitting of the three)
- Advanced › Chase speed divides its speeds; Intensity scales its level

**Interactions**

- Redundant with Bar sweeps, Glitter & level and Pixel patterns: one pixel language per track
- Takes the bars in every section ≥ 8 beats not owned by another idea/block (skips a dark quiet intro); Motion moves on the bars are replaced there
- Energy Low: speeds halved via Chase speed, level ×0.6, pixel density ×0.7

**In your shows.** In 45 of 65 generated shows (69 %).

<sub>`pixels.idea.pixel_waterfall` · idea `pixel_waterfall`</sub>

### Bar sweeps

A pixel-bar language: mirror pairs of bars sweep in (or out) like the wedge sweeps, and rings open from the middle of each bar on later drops.

![Bar sweeps](lighting/guide/strips/pixels.idea.pixel_sweeps.png)

**On the rig.** Bars only. 53-ch: whole bars lit in mirror pairs (outer→in or centre→out), comet scans in quiet parts, centre-out rings per bar later. 8-ch: the same pairs as whole-bar flashes.

**What triggers it**

- Needs a drop/chorus with ≥ 3 kicks per bar (four-on-the-floor); otherwise never picked
- Score 0.4 + 0.15 × (kicks/bar − 3, capped at 1) + 0.1 × (Movement − 0.5)
- Signature idea (2–4 per track by Boldness); boldness penalty 0.12 at Boldness 0; picked at ≥ 0.45
- Per section: quiet parts a comet scan once a bar; builds bar pairs on the beat; first drop bar pairs on 8ths; later drops centre-out rings on the beat

**How you control it**

- Generate sheet › Ideas row: click its chip to drop it, + adds it (one generation only)
- Generate sheet › Pixel effects: Off removes it; On may force it if it fits best
- Generate sheet › Movement raises its score; Advanced › Chase speed sets its speed

**Interactions**

- Pairs with Mirror sweeps (+0.08 when choosing): the bars answer the wedges with the same sweep, same direction
- Redundant with Waterfall & rise, Glitter & level and Pixel patterns
- Energy Low: slower via Chase speed, level ×0.6, density ×0.7

**In your shows.** In 45 of 65 generated shows (69 %).

<sub>`pixels.idea.pixel_sweeps` · idea `pixel_sweeps`</sub>

### Glitter & level

A pixel-bar language driven by the drums: random segments sparkle on every hi-hat, and on drops each bar becomes a bass level meter.

![Glitter & level](lighting/guide/strips/pixels.idea.pixel_glitter.png)

**On the rig.** Bars only. 53-ch: single segments flashing on hats; drops a VU meter per bar pumping with kick/bass, later drops opening from mid-bar. 8-ch: flicker and level per whole bar.

**What triggers it**

- Needs a section ≥ 4 bars with ≥ 4.5 hi-hats per bar (busiest such section); otherwise never picked
- Score 0.4 + 0.3 × ((hats/bar − 4.5) / 5, capped) + 0.1 × the strongest drop's bass
- Signature idea; boldness penalty 0.18 at Boldness 0; picked at ≥ 0.45
- Per section: quiet parts sparse glitter; builds rise fill; first drop VU meters; later drops mirrored meters; grooves glitter on every hat

**How you control it**

- Generate sheet › Ideas row: click its chip to drop it, + adds it (one generation only)
- Generate sheet › Pixel effects: Off removes it; On may force it if it fits best

**Interactions**

- Redundant with Waterfall & rise, Bar sweeps and Pixel patterns
- Reads kicks, hats and bass from the analysis per cue, so it follows the actual drums
- Energy Low: level ×0.6, glitter density ×0.7

**In your shows.** In 45 of 65 generated shows (69 %).

<sub>`pixels.idea.pixel_glitter` · idea `pixel_glitter`</sub>

### Mirror sweeps

Symmetric sweeps across the ten wedges: mirror pairs step in or out through builds, a ring bursts or collapses on every drop downbeat.

![Mirror sweeps](lighting/guide/strips/pixels.idea.pair_sweeps.png)

**On the rig.** Wedges only (pairs 1&10 … 5&6), never the bars unless Bar sweeps is also on. Same on 8-ch and 53-ch. Colours alternate per sweep between the wedges' two colours.

**What triggers it**

- Needs a drop/chorus with ≥ 2 kicks per bar
- Score 0.42, +0.18 with a build (≥ 4 bars) into a drop, +0.06 per extra drop (up to 3), +0.12 × (Movement − 0.5)
- Signature idea (budget 2–4); boldness penalty 0.18 at Boldness 0; picked at ≥ 0.45
- Per section: builds step on the beat, 2× then 4× faster; drops a ring every downbeat (later drops every half bar, reversed); quiet parts ≥ 16 beats one sweep every 2 bars
- Grooves only at Movement ≥ 0.55, ≥ 2 kicks/bar, ≥ 32 beats: left↔right or odd/even on the beat

**How you control it**

- Generate sheet › Ideas row: click its chip to drop it, + adds it (one generation only)
- Not affected by Generate sheet › Pixel effects (Off keeps it)
- Generate sheet › Movement raises its score and unlocks groove sweeps

**Interactions**

- Pairs with Bar sweeps; conflicts with Physics body and Data scroll (two motion languages on the wedges)
- Replaces the wedge cues (motif, Motion kit moves) in its sections; their Motion lanes are trimmed
- Energy Low: level ×0.6; a derived Low also doubles its step lengths

**In your shows.** In 6 of 65 generated shows (9 %).

<sub>`pixels.idea.pair_sweeps` · idea `pair_sweeps`</sub>

### Along the bars (was Pixel effects)

Generate sheet switch Auto / On / Off (default Auto, remembered) deciding whether the bars may play segment patterns.

![Along the bars (was Pixel effects)](lighting/guide/strips/pixels.setting.pixel_fx.png)

**On the rig.** Off: no pixel cues at all, so the bars carry whole-bar looks from the motif. On: every track gets one of the three pixel languages. Auto: Ideas decides per track.

**What triggers it**

- Off removes: Waterfall & rise, Bar sweeps, Glitter & level, Pixel patterns (amount forced to 0), and accent bar-dashes (recurring high stabs become wedge pair pings)
- Off does NOT remove: Mirror sweeps on the wedges, motif chases/sweeps across fixtures, Motion kit moves, build fill meters, accent swells/falls
- On 53-ch bars those survivors still draw per segment: Motion moves climb or travel along each bar, Build cues fill the bar, accent swells climb it
- With Off, Motion's bar views also take the phrases pixel patterns would have taken, so more per-bar motion appears
- On: in Auto the best-fitting language (fallback Waterfall) is forced even with no obvious place, using a signature slot

**How you control it**

- Generate sheet › Effects › Along the bars: Off = every bar lights whole, one colour (no pixel patterns, moves pass across the bars, accent swells brighten the whole bar).
- 8-ch rig hint: 'Bars are pixel bars (53-ch, 16 segments)' switches to the MAIN (pixel bars) venue

**Interactions**

- On makes Pixel patterns redundant (one language per track), so generic patterns disappear
- Energy Low halves pixel pattern amount and variety

**In your shows.** In 46 of 65 generated shows (71 %).

<sub>`pixels.setting.pixel_fx` · setting `spatial.pixel_fx`</sub>

### Pixel patterns

Generic pixel-bar patterns picked per 8-bar phrase from the section kind and drums (shockwaves, waterfalls, sparks, plasma …).

![Pixel patterns](lighting/guide/strips/pixels.idea.pixel_patterns.png)

**On the rig.** Bars only, a new pattern per phrase in the scheme's colours plus white. 53-ch: full 16-segment animations. 8-ch: one colour and level per bar (column average).

**What triggers it**

- Needs a pattern amount > 0 and a drop, chorus, build or break; score 0.35 + 0.5 × amount (+0.12 club/party/big room, −0.25 restraint)
- Foundation idea: no signature budget, so Auto picks it on most tracks unless a pixel language is picked
- Per phrase chance = amount (×1.25 builds/drops, ×0.6 intro/outro, 0 in a dark intro); skips block spans and bar Motion moves
- Build: fill meter; drop first phrase: Shockwave if amount ≥ 0.6 and ≥ 2 kicks/bar; drops: Waterfall .8, Bounce .8 (kick), Spectrum .7, Sparks .9 (≥ 1.5 snares/bar) …
- Break: Waterfall, Plasma, Matrix, Helix, Kaleido; intro/outro: Plasma, Scanner, Comet, Matrix; grooves with kick: Bounce, Alternate, Sequencer, Comet, Scanner, Helix

**How you control it**

- Generate sheet › Ideas row: click its chip to drop it, + adds it (one generation only)
- Advanced › Pixel patterns (amount; default by style: club 0.65, chill 0.45, party 0.9, big room 0.8, restraint 0.3)
- Advanced › Pattern variety (< 0.35 one pick per section; > 0.75 wild ones, 4-bar phrases in drops)
- Generate sheet › Pixel effects Off removes it

**Interactions**

- Redundant with the three pixel languages (one per track); in Auto amount × (0.7 + 0.6 × Boldness)
- With a motif, non-build phrases play the motif's own peak/calm pixel pattern
- Energy Low: amount and variety ×0.5, density ×0.7

**In your shows.** In 45 of 65 generated shows (69 %).

<sub>`pixels.idea.pixel_patterns` · idea `pixel_patterns`</sub>

### Pixel pattern catalogue

The 29 bar patterns (pixels::Pattern) the pixel ideas, motif and live pads draw from; 53-ch bars show 16 RGB segments each, 8-ch bars one colour each.

**On the rig.** Within bar: Waterfall, Matrix, Fire, Plasma, Kaleido, Scanner, Wipe, Barcode, Text. Across: Helix, Comet, Bounce, Alternate. Audio: Shockwave, Spectrum, Sparks, Lightning, Sequencer. Section: Stack, Particles, Meter. Segment: Cascade, Rise, Bar chase, Bar pairs, Centre-out, Glitter, VU, Scan.

**What triggers it**

- Text is never picked by Auto (gallery and live pads only); Particles only at high Pattern variety; Lightning needs impacts or wild variety
- Segment families (cascade … scan) are used by the three pixel languages, not by Pixel patterns

**How you control it**

- Lighting › Pixel bars: One colour (8-ch) / Pixel bars (53-ch) venue switch
- Pixel gallery for previews and live pads

**Interactions**

- On 8-ch bars every pattern collapses to the column average per bar, so fine motion reads as flicker or a level change

**In your shows.** In 45 of 65 generated shows (69 %).

<sub>`pixels.structure.pixel_catalogue` · structure `pixel_pattern`</sub>

## Ideas (building blocks)

Signature gestures the generator places where the music offers the right passage. In Auto it picks 2–4 per track (Boldness), plus foundations that don't count. In the Ideas row, click a chip to drop it, + to add one.

### Earned Colour

Whites only, warm to cool by section, until the track's biggest drop; colour arrives there.

![Earned Colour](lighting/guide/strips/ideas.idea.earned_colour.png)

**On the rig.** Every fixture turns to white: 2700 K intros/breaks/outros, 5000 K builds, 6500 K drops (real W/A on wedges, RGB approximation on bars). Full colour from the earn point.

**What triggers it**

- Needs a drop that is the most energetic one and starts ≥ 20 % into the track (a biggest drop at the very start: no fit)
- Score 0.45 + up to 0.35 the later that drop sits (full at 50 % of the track) + 0.1 with two or more drops
- Style: Restraint +0.12, Party −0.25, every other style −0.15 (too much white outside Restraint)
- Intensity 0.6: score penalised below Boldness ≈ 38 % (−1.2 × the shortfall)
- Signature idea: counts against the budget

**How you control it**

- Ideas row (Auto): click the chip to drop it for this generation (struck through; click again to keep), “+” to add it
- Advanced › Building blocks › Earned Colour: Colour arrives at (Biggest / First / Last drop / Never), Warm white (K), Cool white (K)
- Changing any block setting under Advanced switches Ideas to Manual (“Let Auto choose” switches back)

**Interactions**

- Pairs with Unfurl, Single Source, Pianissimo Drop (+0.08 each when choosing)
- Conflicts with Afterimage, Simultaneous Contrast, Ganzfeld Drift
- Redundant with Emotional Temperature (nothing to tint before the earn point)
- Block looks with their own whites (Single Source, Slow Sheet, House) keep their temperature

**In your shows.** In 3 of 65 generated shows (5 %).

<sub>`ideas.idea.earned_colour` · idea `earned_colour`</sub>

### Slow Sheet

A soft warm band drifts once across the rig over a whole quiet section, off the beat.

![Slow Sheet](lighting/guide/strips/ideas.idea.slow_sheet.png)

**On the rig.** Wedges: one soft 2700 K band (~35 % wide) crosses left → right once per section. Bars: dim 8 % warm wash. Colours become warm white.

**What triggers it**

- Needs an intro or break ≥ 16 bars (Minimum section) with no kick or energy < 45 %
- …or a verse / bridge ≥ 16 bars under 55 % energy while Movement < 40 %
- Score 0.45 + up to 0.25 for length (full at 32 bars)
- Style: Chill and Restraint +0.12
- Intensity 0.3: never penalised by Boldness
- Per section, Note Lights and Single Source claim a kick-less section first

**How you control it**

- Ideas row (Auto): click the chip to drop it for this generation (struck through; click again to keep), “+” to add it
- Advanced › Building blocks › Slow Sheet: Minimum section (bars), Band width, Softness, Level, Direction, White (K)
- Changing any block setting under Advanced switches Ideas to Manual (“Let Auto choose” switches back)

**Interactions**

- Pairs with Unfurl
- Redundant with Single Source, Ganzfeld Drift, Note Lights
- Movement language (motif confinement): with the Motif on (Cohesion ≥ 50 %, default 100 %), Auto takes at most one of Slow Sheet / Zoetrope / Note Lights / Physics Body / Data Scroll, and keeps only its one span at the strongest drop or longest break; other spans revert to the motif

**In your shows.** In 0 of 65 generated shows (0 %).

<sub>`ideas.idea.slow_sheet` · idea `slow_sheet`</sub>

### Unfurl

When the beat first enters, the wedges switch on pair by pair until the rig is revealed.

![Unfurl](lighting/guide/strips/ideas.idea.unfurl.png)

**On the rig.** Wedges only: they come on pair by pair, ends to centre, over 8 bars (16 after a long intro), then hold. The outro's last 8 bars switch off in reverse.

**What triggers it**

- Needs the first non-drop section with a kick that follows a kick-less section or the intro
- Score 0.5, +0.15 when the section before is ≥ 16 bars
- Never on a drop (the drop keeps its impact); needs ≥ 2 bars of room
- Style: Club and Restraint +0.12
- Intensity 0.4: score penalised below Boldness ≈ 8 % (−1.2 × the shortfall)

**How you control it**

- Ideas row (Auto): click the chip to drop it for this generation (struck through; click again to keep), “+” to add it
- Advanced › Building blocks › Unfurl: Order (Ends → centre, Centre → ends, Left → right, Right → left, Random), Length (bars, 0 = auto), Furl over the outro
- Changing any block setting under Advanced switches Ideas to Manual (“Let Auto choose” switches back)

**Interactions**

- Pairs with Earned Colour, Slow Sheet
- House Lights → Drop claims the pre-drop sections, so Unfurl can't use them
- Restraint ≥ 50 % also uses it to bring a dark grooving intro's last phrase in

**In your shows.** In 10 of 65 generated shows (15 %).

<sub>`ideas.idea.unfurl` · idea `unfurl`</sub>

### Compression

On builds the lit width closes in to the centre, then snaps open at the drop.

![Compression](lighting/guide/strips/ideas.idea.compression.png)

**On the rig.** Wedges and bars each narrow to their centre 20 %, brighter as they narrow, across the build (replacing the generator's Build effect there); full width on the drop.

**What triggers it**

- Needs a build directly followed by a drop
- Score 0.4 + 0.12 per such build (max 3) + 0.1 × Build drama
- Style: Club, Party, Big Room, Restraint +0.12; Chill −0.25
- Intensity 0.5: score penalised below Boldness ≈ 23 % (−1.2 × the shortfall)
- Only builds ≥ 4 bars; default “Every other build”: Movement ≥ 40 % skips the FIRST build (2nd, 4th… compress), under 40 % the 1st, 3rd…

**How you control it**

- Ideas row (Auto): click the chip to drop it for this generation (struck through; click again to keep), “+” to add it
- Advanced › Building blocks › Compression: Narrowest width, Edge softness, Which builds (Every other build / Every build)
- Changing any block setting under Advanced switches Ideas to Manual (“Let Auto choose” switches back)

**Interactions**

- Pairs with Zoetrope Accents, Timbre Light
- Conflicts with Afterimage
- On a one-build track at Movement ≥ 40 % (Club default 60 %) Auto can pick it and it never fires

**In your shows.** In 5 of 65 generated shows (8 %).

<sub>`ideas.idea.compression` · idea `compression`</sub>

### Zoetrope Accents

In the hardest drop, black with one white flash per snare or stab: plays the drummer, not the grid.

![Zoetrope Accents](lighting/guide/strips/ideas.idea.zoetrope.png)

**On the rig.** Whole rig black, one white flash per snare/stab hit (≤ 8 Hz), from a bar after the drop hit, ≤ 8-bar runs then 8 bars rest. Rolls into drops stutter.

**What triggers it**

- Needs Strobe ≥ 60 % (with “Hard drops only”, the default) — Club's 50 % and Chill's 0 % never qualify
- Needs a drop ≥ 75 % energy with ≥ 2 snare/stab hits per bar
- Score 0.4 + up to 0.3 for energy 75 → 100 % + up to 0.1 for hits per bar (full at 4)
- Style: Party, Big Room, Restraint +0.12; Chill −0.25
- Intensity 0.9: score penalised below Boldness ≈ 85 % (−1.2 × the shortfall)
- Placing: drop within 0.08 of the top drop's energy, ≥ 1.5 snares/bar, ≥ 4 hits per run

**How you control it**

- Ideas row (Auto): click the chip to drop it for this generation (struck through; click again to keep), “+” to add it
- Advanced › Building blocks › Zoetrope Accents: Run (bars), Rest (bars), Flash length (beats), Hard drops only
- Generate sheet › Strobe ≥ 60 % (or Hard drops only off)
- Changing any block setting under Advanced switches Ideas to Manual (“Let Auto choose” switches back)

**Interactions**

- Pairs with Compression, Freeze Frame
- Conflicts with Pianissimo Drop, Accent punctuation
- Energy Low removes it (the plan still lists it)
- Movement language (motif confinement): with the Motif on (Cohesion ≥ 50 %, default 100 %), Auto takes at most one of Slow Sheet / Zoetrope / Note Lights / Physics Body / Data Scroll, and keeps only its one span at the strongest drop or longest break; other spans revert to the motif — so in Auto only one run survives

**In your shows.** In 0 of 65 generated shows (0 %).

<sub>`ideas.idea.zoetrope` · idea `zoetrope`</sub>

### Single Source

Near darkness: one warm centre glow that breathes, with a rare dim room reminder.

![Single Source](lighting/guide/strips/ideas.idea.single_source.png)

**On the rig.** Wedges: only the centre glows 2700 K at 25 %, breathing ±10 % over 16 bars; every ~48 bars all wedges rise to 12 % for a bar. Bars black.

**What triggers it**

- Needs an intro or break with no kick under 35 % energy
- Also a voice alone: a quiet part that is sung in at least 80 % of its bars with almost no low end, or an exposed lead (off with Big moments)
- Score 0.45, +0.15 when ≥ 16 bars
- Style: Chill and Restraint +0.12; Party and Big Room −0.25
- Intensity 0.4: score penalised below Boldness ≈ 8 % (−1.2 × the shortfall)
- Per section, Note Lights claims a kick-less section first

**How you control it**

- Ideas row (Auto): click the chip to drop it for this generation (struck through; click again to keep), “+” to add it
- Advanced › Building blocks › Single Source: Width, Level, Breathing, Room reminder every (bars), White (K)
- Changing any block setting under Advanced switches Ideas to Manual (“Let Auto choose” switches back)

**Interactions**

- Pairs with Earned Colour, Listening Dark
- Redundant with Slow Sheet, Ganzfeld Drift, Note Lights

**In your shows.** In 0 of 65 generated shows (0 %).

<sub>`ideas.idea.single_source` · idea `single_source`</sub>

### Note Lights

In sparse melodic passages each note lights one wedge by pitch: the rig plays the melody.

![Note Lights](lighting/guide/strips/ideas.idea.note_lights.png)

**On the rig.** Wedges: each melodic note lights the wedge its pitch maps to (C left … B right) in 4000 K white, fading over ¾ beat. Bars black.

**What triggers it**

- Needs a non-drop section with no kick, ≥ 8 notes, 1.5–8 notes per bar (Min / Max notes per bar)
- Score 0.55 + up to 0.15 for length (full at 16 bars)
- Style: Chill +0.12; Big Room −0.25
- Intensity 0.5: score penalised below Boldness ≈ 23 % (−1.2 × the shortfall)

**How you control it**

- Ideas row (Auto): click the chip to drop it for this generation (struck through; click again to keep), “+” to add it
- Advanced › Building blocks › Note Lights: Note length (beats), Colour by pitch, Min notes per bar, Max notes per bar
- Changing any block setting under Advanced switches Ideas to Manual (“Let Auto choose” switches back)

**Interactions**

- Redundant with Single Source, Slow Sheet (Note Lights takes kick-less sections first), Accent punctuation
- Movement language (motif confinement): with the Motif on (Cohesion ≥ 50 %, default 100 %), Auto takes at most one of Slow Sheet / Zoetrope / Note Lights / Physics Body / Data Scroll, and keeps only its one span at the strongest drop or longest break; other spans revert to the motif

**In your shows.** In 0 of 65 generated shows (0 %).

<sub>`ideas.idea.note_lights` · idea `note_lights`</sub>

### Freeze Frame

When the music stops dead, the lights stop with it until it returns.

![Freeze Frame](lighting/guide/strips/ideas.idea.freeze.png)

**On the rig.** Whole rig holds its exact look during a stop; a stop right before a drop goes black; stops ≥ 1 bar leave one centre light. An impact return flashes white.

**What triggers it**

- Needs at least one stop in the music ≥ ¼ beat
- Score 0.45 + 0.1 per stop (max 3)
- Style: Club, Party, Big Room, Restraint +0.12; Chill −0.25
- Intensity 0.6: score penalised below Boldness ≈ 38 % (−1.2 × the shortfall)

**How you control it**

- Ideas row (Auto): click the chip to drop it for this generation (struck through; click again to keep), “+” to add it
- Advanced › Building blocks › Freeze Frame: Mode (Auto / Freeze / Black / One light)
- Live pad “Freeze” (right-click for mode) freezes anything on demand
- Changing any block setting under Advanced switches Ideas to Manual (“Let Auto choose” switches back)

**Interactions**

- Pairs with Zoetrope Accents
- Energy Low removes it (the plan still lists it)
- The white return hit needs Strobe > 0

**In your shows.** In 5 of 65 generated shows (8 %).

<sub>`ideas.idea.freeze` · idea `freeze`</sub>

### Leitmotif

Music that returns gets the light it had before; new music gets new light.

![Leitmotif](lighting/guide/strips/ideas.idea.leitmotif.png)

**On the rig.** Without the Motif: a returning section copies its first occurrence's cues (the last return lifted). With the Motif on (default) nothing changes: it only labels returns.

**What triggers it**

- Needs per-section analysis and at least one section whose music returns
- No fit when one motif covers ≥ 70 % of ≥ 4 sections (a loop track)
- Score 0.5 + 0.08 per return (max 4)
- Style: every style +0.12
- Foundation: doesn't count against the budget; chosen after the signature ideas when score ≥ 0.45

**How you control it**

- Ideas row (Auto): click the chip to drop it for this generation (struck through; click again to keep), “+” to add it
- Advanced › Dramaturgy & perception › Leitmotif: Variation on return, Match needed
- Changing any block setting under Advanced switches Ideas to Manual (“Let Auto choose” switches back)

**Interactions**

- Pairs with Emotional Temperature, Physics Body
- Returns in another role, loose matches (< 60 %) or a mostly dark first occurrence keep their own look

**In your shows.** In 49 of 65 generated shows (75 %).

<sub>`ideas.idea.leitmotif` · idea `leitmotif`</sub>

### Emotional Temperature

Colour temperature and saturation follow the harmony.

![Emotional Temperature](lighting/guide/strips/ideas.idea.emotional_temperature.png)

**On the rig.** Every wedge and bar colour shifts per section: major keys and faster tempos warmer and richer, minor cooler and greyer, tense sections greyer. Strength 50 % when Auto picks it.

**What triggers it**

- Needs a clear key (clarity ≥ 35 %) in ≥ 40 % of sections
- Score 0.35 + up to 0.4 for how much the mood changes + 0.1 × share of clear sections
- Style: Chill, Restraint, Club +0.12
- Foundation: doesn't count against the budget

**How you control it**

- Ideas row (Auto): click the chip to drop it for this generation (struck through; click again to keep), “+” to add it
- Advanced › Dramaturgy & perception › Emotion slider (strength; used if Auto picks it), Key clarity needed
- In Auto, Emotion is zero unless this idea is picked

**Interactions**

- Pairs with Leitmotif
- Redundant with Earned Colour

**In your shows.** In 56 of 65 generated shows (86 %).

<sub>`ideas.idea.emotional_temperature` · idea `emotional_temperature`</sub>

### Listening Dark

Once per track, an exposed vocal or lead after the peak plays in darkness.

![Listening Dark](lighting/guide/strips/ideas.idea.listening_dark.png)

**On the rig.** Whole rig black but one 2 % amber ember on the centre bar; past 16 bars only the last 8 go dark. The next phrase fades back in.

**What triggers it**

- Needs, after the loudest drop, a non-intro section ≥ 4 bars where the lead plays alone for ≥ 4 bars
- Score 0.5 + 0.35 × how exposed the lead is
- Style: Chill and Restraint +0.12; Party −0.25
- Intensity 0.8: score penalised below Boldness ≈ 69 % (−1.2 × the shortfall)

**How you control it**

- Ideas row (Auto): click the chip to drop it for this generation (struck through; click again to keep), “+” to add it
- Advanced › Dramaturgy & perception › Listening Dark: Longest dark (bars), Ember level
- Changing any block setting under Advanced switches Ideas to Manual (“Let Auto choose” switches back)

**Interactions**

- Pairs with Pianissimo Drop, Single Source, Accent punctuation
- Redundant with Ganzfeld Drift

**In your shows.** In 0 of 65 generated shows (0 %).

<sub>`ideas.idea.listening_dark` · idea `listening_dark`</sub>

### Pianissimo Drop

The first of two drops plays all its motion at a whisper so the second lands big.

![Pianissimo Drop](lighting/guide/strips/ideas.idea.pianissimo.png)

**On the rig.** Everything in the first drop keeps moving but scaled to 12 % brightness; the second drop plays at full level.

**What triggers it**

- Auto picks it in the Restraint style only; elsewhere add it with + (a first drop at 12 % reads as a broken show unless you asked for it)
- Needs two drops, the first no more than 5 % stronger than the second and within 20 % energy
- Score 0.5 + up to 0.2 the closer the two are
- Style: Restraint +0.12
- Intensity 0.7: score penalised below Boldness ≈ 54 % (−1.2 × the shortfall)
- One-drop tracks: only by hand (Also hold back a single drop); Auto never fits them

**How you control it**

- Ideas row (Auto): click the chip to drop it for this generation (struck through; click again to keep), “+” to add it
- Advanced › Dramaturgy & perception › Pianissimo Drop: Held-back level, Also hold back a single drop, Single-drop level
- Changing any block setting under Advanced switches Ideas to Manual (“Let Auto choose” switches back)

**Interactions**

- Pairs with Listening Dark, Earned Colour
- Conflicts with Zoetrope Accents

**In your shows.** In 20 of 65 generated shows (31 %).

<sub>`ideas.idea.pianissimo` · idea `pianissimo`</sub>

### Timbre Light

The light takes the sound's surface: noise fizzes, filter sweeps slide amber to icy.

![Timbre Light](lighting/guide/strips/ideas.idea.timbre_light.png)

**On the rig.** Over the whole rig: noisy risers make fixtures flicker (≤ 8 changes/s, up to 80 % deep); filter sweeps move colour 2400 K amber → 9000 K icy.

**What triggers it**

- Needs timbre analysis and sections with a riser, noisy sound design (not verses), a noisy build, or a wide filter sweep in a build/break/intro/outro
- Score 0.4 + 0.08 per such section (max 4)
- Style: Club, Party, Big Room +0.12
- Intensity 0.4: score penalised below Boldness ≈ 8 % (−1.2 × the shortfall)

**How you control it**

- Ideas row (Auto): click the chip to drop it for this generation (struck through; click again to keep), “+” to add it
- Advanced › Dramaturgy & perception › Timbre Light: Grain depth, Sweeps move colour temperature
- Changing any block setting under Advanced switches Ideas to Manual (“Let Auto choose” switches back)

**Interactions**

- Pairs with Compression
- Conflicts with Afterimage

**In your shows.** In 35 of 65 generated shows (54 %).

<sub>`ideas.idea.timbre_light` · idea `timbre_light`</sub>

### Physics Body

A soft blob of light with mass: kicks throw it, it slides, slows and bounces off the ends.

![Physics Body](lighting/guide/strips/ideas.idea.physics_body.png)

**On the rig.** Wedges: one soft blob (25 % wide) in the section's colour; each kick throws it along the line, friction slows it, it bounces off the ends.

**What triggers it**

- Needs grooves (verse/bridge/other/intro/outro ≥ 8 bars, energy ≥ 12 %, lead not alone) with a clear key (≥ 50 %; not intro/outro)
- Score 0.4 + 0.08 per groove (max 4) + 0.1 × Movement
- Style: Chill and Club +0.12
- Intensity 0.5: score penalised below Boldness ≈ 23 % (−1.2 × the shortfall)
- Placing also needs kick density ≥ 0.75, energy ≥ 20 %, Movement ≥ 30 %, not the outro (not checked when picking)

**How you control it**

- Ideas row (Auto): click the chip to drop it for this generation (struck through; click again to keep), “+” to add it
- Advanced › Dramaturgy & perception › Physics Body: Friction (per beat), Kick strength, Bounce, Body width
- Changing any block setting under Advanced switches Ideas to Manual (“Let Auto choose” switches back)

**Interactions**

- Conflicts with Data Scroll, Mirror sweeps
- Pairs with Leitmotif
- Movement language (motif confinement): with the Motif on (Cohesion ≥ 50 %, default 100 %), Auto takes at most one of Slow Sheet / Zoetrope / Note Lights / Physics Body / Data Scroll, and keeps only its one span at the strongest drop or longest break; other spans revert to the motif

**In your shows.** In 37 of 65 generated shows (57 %).

<sub>`ideas.idea.physics_body` · idea `physics_body`</sub>

### Data Scroll

The rhythm as a moving barcode: onsets become lit bits scrolling across the rig.

![Data Scroll](lighting/guide/strips/ideas.idea.data_scroll.png)

**On the rig.** Kicks become white bits scrolling left → right along the wedges; hats/snares scroll along the bars (16th steps, 8ths when too fast for 8 Hz).

**What triggers it**

- Needs percussive grooves (key clarity < 50 %, or intro/outro; ≥ 8 bars) with onset density 3–12, energy < 80 %, kick density ≥ 0.5
- Score 0.4 + 0.08 per groove (max 4)
- Style: Club +0.12; Restraint −0.25
- Intensity 0.6: score penalised below Boldness ≈ 38 % (−1.2 × the shortfall)

**How you control it**

- Ideas row (Auto): click the chip to drop it for this generation (struck through; click again to keep), “+” to add it
- Advanced › Dramaturgy & perception › Data Scroll: Bit fade, Colour by source (wedges main colour, bars contrast)
- Changing any block setting under Advanced switches Ideas to Manual (“Let Auto choose” switches back)

**Interactions**

- Conflicts with Physics Body, Mirror sweeps
- Movement language (motif confinement): with the Motif on (Cohesion ≥ 50 %, default 100 %), Auto takes at most one of Slow Sheet / Zoetrope / Note Lights / Physics Body / Data Scroll, and keeps only its one span at the strongest drop or longest break; other spans revert to the motif

**In your shows.** In 28 of 65 generated shows (43 %).

<sub>`ideas.idea.data_scroll` · idea `data_scroll`</sub>

### Ganzfeld Drift

The whole rig one colour, drifting too slowly to notice.

![Ganzfeld Drift](lighting/guide/strips/ideas.idea.ganzfeld.png)

**On the rig.** Wedges and bars one colour, fading in OKLab at ΔE 0.12 per minute: towards blue in minor, amber in major, else another palette colour. A dark intro stays dark.

**What triggers it**

- Needs a run of quiet sections (not drop/build/chorus, < 50 % energy, low bass or few kicks) ≥ 24 bars (Shortest passage)
- Score 0.45 + up to 0.25 for length (full at 48 bars)
- Style: Chill and Restraint +0.12; Party and Big Room −0.25
- Intensity 0.5: score penalised below Boldness ≈ 23 % (−1.2 × the shortfall)

**How you control it**

- Ideas row (Auto): click the chip to drop it for this generation (struck through; click again to keep), “+” to add it
- Advanced › Dramaturgy & perception › Ganzfeld Drift: Shortest passage (bars), Drift per minute (ΔE)
- Changing any block setting under Advanced switches Ideas to Manual (“Let Auto choose” switches back)

**Interactions**

- Conflicts with Simultaneous Contrast, Earned Colour
- Redundant with Slow Sheet, Single Source, Listening Dark

**In your shows.** In 1 of 65 generated shows (2 %).

<sub>`ideas.idea.ganzfeld` · idea `ganzfeld`</sub>

### Simultaneous Contrast

Grey bars inside a changing coloured surround seem to change colour. *Opt-in: Auto never picks it; add it with + in the Ideas row.*

![Simultaneous Contrast](lighting/guide/strips/ideas.idea.contrast.png)

**On the rig.** Up to 2 calm verses: bars fixed grey at 40 %; wedges cycle orange / teal / magenta every 8 bars, so bars look blue / pink / green.

**What triggers it**

- Opt-in: Auto never picks it
- “+” offers it when the track has a verse/bridge/other section ≥ 8 bars (score 0.5)
- Intensity 0.6: score penalised below Boldness ≈ 38 % (−1.2 × the shortfall)

**How you control it**

- Ideas row “+” only
- Advanced › Dramaturgy & perception › tick Simultaneous Contrast; Bar level
- Try it first: Advanced › Dramaturgy & perception › Perception test (plays on the rig)
- Changing any block setting under Advanced switches Ideas to Manual (“Let Auto choose” switches back)

**Interactions**

- Conflicts with Ganzfeld Drift, Earned Colour (“+” hides it when one is picked)

**In your shows.** In 0 of 65 generated shows (0 %).

<sub>`ideas.idea.contrast` · idea `contrast`</sub>

### Afterimage

Hold the room in one saturated colour, then snap to white: the crowd sees a colour that isn't there.

![Afterimage](lighting/guide/strips/ideas.idea.afterimage.png)

**On the rig.** Every fixture holds the drop's most saturated colour at 85 % for ~32 s, then 55 % white for ~4 s on the drop: the room looks the complementary colour.

**What triggers it**

- Opt-in: Auto never picks it
- “+” offers it when a build or break ≥ 8 bars and ≥ 20 s leads straight into a drop
- Intensity 0.8: score penalised below Boldness ≈ 69 % (−1.2 × the shortfall)

**How you control it**

- Ideas row “+” only
- Advanced › Dramaturgy & perception › tick Afterimage; Adaptation (s), Release level, Release to dark grey
- Try it first: Advanced › Dramaturgy & perception › Perception test
- Changing any block setting under Advanced switches Ideas to Manual (“Let Auto choose” switches back)

**Interactions**

- Conflicts with Timbre Light, Compression, Earned Colour

**In your shows.** In 0 of 65 generated shows (0 %).

<sub>`ideas.idea.afterimage` · idea `afterimage`</sub>

### House Lights → Drop

Flat warm room light until the first big drop, which goes black and starts the show; also a live pad. *Opt-in: Auto never picks it; add it with + in the Ideas row.*

**On the rig.** Wedges and bars a flat 3000 K white at 60 % until the first drop, one black beat, then the show. Build strobes in that span are removed.

**What triggers it**

- Not an Auto idea: Auto never turns it on or off
- On: always, if the track has a drop that isn't its first section
- Suggest (Restraint's default): only a note in the show's notes when ≥ 16 bars precede the first drop, that drop is ≥ 0.3 energy above them and has an impact

**How you control it**

- Advanced › Building blocks › House Lights → Drop: In generated shows (Off / Suggest / On), White (K), Level
- Live pad “House”: flat warm room light now, releases itself at the leading deck's next drop or on a second click
- Changing it under Advanced also switches Ideas to Manual

**Interactions**

- Claims every section before the first drop: Note Lights, Single Source, Slow Sheet, Unfurl can't use them

**In your shows.** In 0 of 65 generated shows (0 %).

<sub>`ideas.block.house` · block `house`</sub>

### Slow Accretion

Across a set the rig gains one layer at a time: washes → pulses → movement → strobe → colour. *Opt-in: Auto never picks it; add it with + in the Ideas row.*

**On the rig.** Armed: the night starts with washes only (chases become static colour, strobes dropped, hues become whites); pulses join at 20 min, movement 40, strobe 70, colour 90.

**What triggers it**

- Not an Auto idea: a set clock you arm live; disarmed = everything allowed, no cost
- The clock starts at the first play after arming
- “Within the track too”: each new section (energy > 5 %) may add one layer, pulse → movement → strobe → colour

**How you control it**

- Live “Set clock” pad menu: Arm (start with washes only), Skip ahead 10 minutes, Disarm
- Advanced › Building blocks › Slow Accretion: Tag layers in the show, Within the track too
- Changing those under Advanced also switches Ideas to Manual

**Interactions**

- Degrades every look, including other ideas' cues, to the allowed layers at render time

**In your shows.** In 0 of 65 generated shows (0 %).

<sub>`ideas.block.accretion` · block `accretion`</sub>

## Accent punctuation

Short hits on the track's accent markers (stabs, shouts, impacts).

### Accent punctuation

Short overlay cues on the track's analysed accent markers (stabs, vocal shouts, impacts, silence gaps …), mixed over the running look, never replacing it. *Opt-in: Auto never picks it; add it with + in the Ideas row.*

![Accent punctuation](lighting/guide/strips/accents.idea.accent_punct.png)

**On the rig.** Wedges: pair pings, white face pops, row snaps. Bars: dashes (53-ch a 4-segment band stepping with pitch; 8-ch whole-bar flash), fills and drains. Whole rig: impacts, blackouts, fades.

**What triggers it**

- Needs accent markers from the analysis; a recurring sound (≥ 4 lit hits) scores 0.55 + 0.35 × its group score
- Without a recurring group: ≥ 2 strong one-offs, score 0.42 + 0.04 × count (max 6); needs ≥ 0.45 to place anything
- Opt-in (default off): Auto never adds it; once you add it with +, it plays on every track that has markers (no signature budget, intensity 0.3)

**How you control it**

- Generate sheet › Ideas row: + adds it (it is off by default); click its chip to drop it again
- Generate sheet › Ideas › Boldness: 1 or 2 recurring signatures (2 at ≥ 0.6), per-bar cap, one-off budget
- Advanced › Photosensitive-safe accents
- Advanced › Strobe at 0 drops the black after impact hits

**Interactions**

- Conflicts with Zoetrope (strobe soup); redundant with Note lights; pairs with Listening dark
- Skips moments the show already marks (drop hits, strobes, builds, freezes)
- Pixel effects Off: recurring high stabs get wedge pair pings instead of bar dashes
- Energy Low: keeps the strongest 40 % of pings/stutters/falls, peak ×0.55, stutter → ping, safe mode on

**In your shows.** In 17 of 65 generated shows (26 %).

<sub>`accents.idea.accent_punct` · idea `accent_punct`</sub>

### Accent kinds → light

Which light each analysed accent kind gets, and how accents are chosen.

**On the rig.** Stab/signature → wedge pair ping (high recurring → bar dash); vocal → white face pop; orch hit → outer wedges + bars; roll end → wedge row snap; reverse swell → bars fill.

**What triggers it**

- Riser peak → rig lifts over its last beat; impact → full-rig hit then black; sub drop → bars drain, wedges duck; silence → blackout; tape stop → fade; glitch → stutter; bass out → bars dark
- Recurring group rank: count, strength × confidence, off-beat share (+40 %), kind weight; ≥ 0.12 to qualify; per-bar cap (1.5 + 4.5 × Boldness) × (0.4 + 0.6 × energy)
- One-offs: strength × confidence × kind weight (impact/tape stop 1.1 … stab 0.7, other 0.5), ×1.5 at a section edge, needs ≥ 0.3
- One-off budget (1 + 3 × Boldness) per minute (2–24), 1 + bars/8 per section, ≥ 2 beats apart; silences up to 8 per track, free
- Weak kinds (roll end, riser peak, swell, glitch, vocal) need confidence ≥ 0.7; flashes stay ≥ 125 ms apart

**How you control it**

- Generate sheet › Ideas › Boldness
- Timeline › Accents lane shows every marker, lit ones full height, with the skip reason

**Interactions**

- One accent colour per track (scheme accent, else contrast, else white); signature ping sits opposite the motif (centre-out motif → outer pair)

**In your shows.** In 17 of 65 generated shows (26 %).

<sub>`accents.structure.accent_treatments` · structure `accent_treatments`</sub>

### Accent shapes

The six overlay envelopes every accent cue uses: ping, swell, black, fade, stutter, fall.

**On the rig.** Ping: instant flash, short hold, squared decay, rest of group ducks. Swell: rises into the landing, bars fill up. Black: gate off. Fade: run down. Stutter: gate ½/1 beat. Fall: bars drain.

**What triggers it**

- Ping: stabs, vocals, orch hits, roll ends, impacts; swell: reverse swells, riser peaks; fall: sub drops
- Black: silence gaps, bass out (bars only), after impacts when Strobe > 0; fade: tape stops; stutter: glitch edits

**How you control it**

- Advanced › Photosensitive-safe accents softens pings and drops stutters

**Interactions**

- On 53-ch bars ping bands, swells and falls are per segment; on 8-ch the whole bar
- Energy Low: black/fade/swell always kept (the music's own); only pings, stutters, falls thinned

**In your shows.** In 17 of 65 generated shows (26 %).

<sub>`accents.structure.accent_shapes` · structure `accent_shapes`</sub>

### Photosensitive-safe accents

Advanced checkbox limiting accent flashes to 2.5 per second, at half depth with soft edges; default off, remembered.

**On the rig.** Pings at half peak with a 30 % attack ramp, at least 300 ms long; swells and riser blooms at 70 %; impact hits ≥ 300 ms; no glitch stutters.

**What triggers it**

- Flash onsets kept ≥ 400 ms apart instead of 125 ms; glitch accents skipped (reason: safe)
- Forced on by Energy Low

**How you control it**

- Generate sheet › Advanced › Photosensitive-safe accents (at most 2.5 flashes a second, softened)

**Interactions**

- Only affects Accent punctuation, not the generator's own strobes, drop hits or Zoetrope

**In your shows.** In 33 of 65 generated shows (51 %).

<sub>`accents.setting.safe` · setting `accents.safe`</sub>

## Sections: builds, drops and the variation grammar

How each kind of section plays the motif, and the structural moments: builds, drops, blackouts, strobes, fills.

### Build

Build sections: the motif develops (widening, ½× → 2× speed, level 35 → 95 %), then the Build effect overlays the end.

![Build](lighting/guide/strips/structure.structure.build.png)

**On the rig.** Wedges widen and speed up; bars at 35 %; Build effect over whole rig: chase 1 → ⅛ beat, swell, wash to white, strobe ramp.

**What triggers it**

- Every section labelled Build gets the 'develop' variation.
- Build effect needs Build drama > 0: 4 bars, 8 bars > 75 % (into a drop); 4/8/16 when not into a drop.

**How you control it**

- Advanced › Build drama, Strobe, Movement (chase reaches ⅛ beat sooner > 80 %).

**Interactions**

- Energy Low: no Build effect, the motif's own swell only.
- Compression block may close the aperture on alternate builds instead.

**In your shows.** In 48 of 65 generated shows (74 %).

<sub>`structure.structure.build` · structure `build`</sub>

### Drop strobe hit

White strobe on the first beat(s) of every Drop.

![Drop strobe hit](lighting/guide/strips/structure.structure.drop_hit.png)

**On the rig.** Whole rig strobes white (or the scheme's strobe colour) over the drop's first beat, 2 beats at Strobe > 75 %.

**What triggers it**

- Section labelled Drop (not Chorus), not silent, Strobe > 0.

**How you control it**

- Generate sheet › Strobe.

**Interactions**

- Energy Low removes it: the drop's first cue swells from 55 % over 2 beats.

**In your shows.** In 34 of 65 generated shows (52 %).

<sub>`structure.structure.drop_hit` · structure `drop_hit`</sub>

### Blackout before the drop

A black beat (2 in Big room) right before each drop.

![Blackout before the drop](lighting/guide/strips/structure.structure.blackout.png)

**On the rig.** Whole rig dark, then the drop.

**What triggers it**

- Next section is a Drop; Blackout switch on; not Energy Low.

**How you control it**

- Advanced › 'Blackout on the beat before each drop'.

**Interactions**

- Low: replaced by the build easing down and the drop blooming up.

**In your shows.** In 63 of 65 generated shows (97 %).

<sub>`structure.structure.blackout` · structure `blackout`</sub>

### Intro

Quiet intros: dark (dark intro on) then the motif sparse — centre only, half speed, 30–40 %. Grooving intros: the groove at 45 %.

![Intro](lighting/guide/strips/structure.structure.intro.png)

**On the rig.** Centre wedges only, bars ~12 %; or most of the rig if the intro already grooves (energy ≥ 0.6).

**What triggers it**

- Intro energy < 0.6 → sparse; ≥ 0.6 → groove.

**How you control it**

- Advanced › 'Keep quiet intros dark'; Restraint ≥ 50 %.

**Interactions**

- Unfurl / Single source blocks may light it instead.

**In your shows.** In 65 of 65 generated shows (100 %).

<sub>`structure.structure.intro` · structure `intro`</sub>

### Song form vs club form

With ≥ 2 choruses and no more drops than choruses, the last chorus (≥ 8 bars) is the peak; others hold back.

**On the rig.** Earlier choruses at 88 % and one escalation step lower; the last gets full level and top step.

**What triggers it**

- Song form: chorus count ≥ 2 and drops ≤ choruses. Otherwise club form: drop on drop escalation.

**How you control it**

- None: from the section analysis.

**Interactions**

- The section's 'why' line says '(the last chorus: the song's biggest peak)'.

<sub>`structure.structure.song_form` · structure `song_climax`</sub>

### When strobes fire

Summary of every generator strobe/flash and its threshold.

![When strobes fire](lighting/guide/strips/structure.structure.strobe.png)

**On the rig.** Whole rig ('all' track) white or scheme strobe colour.

**What triggers it**

- Strobe > 0: drop downbeat (1 beat, ½-beat rate; > 75 %: 2 beats, ¼).
- ≥ 25 % with Build drama 0: last 1 bar of builds into drops (2 bars > 75 %).
- Build drama > 0: ramp inside the Build effect over the last 60 % × amount of the build, ½ → ⅙ beat.
- ≥ 60 %: white flash (not a strobe) on impacts.

**How you control it**

- Generate sheet › Strobe; Advanced › Build drama.

**Interactions**

- Energy Low: none.
- Zoetrope / freeze / accent blocks add their own flashes.

**In your shows.** In 34 of 65 generated shows (52 %).

<sub>`structure.structure.strobe` · structure `strobe`</sub>

### Impact flashes

Short white flash decaying over one beat on detected impacts away from drops.

![Impact flashes](lighting/guide/strips/structure.structure.impacts.png)

**On the rig.** Whole rig flashes white (scheme strobe colour with a scheme).

**What triggers it**

- Strobe ≥ 60 %; impact not within 2 beats of a drop start.

**How you control it**

- Generate sheet › Strobe ≥ 60 %.

**Interactions**

- Energy Low removes them.

<sub>`structure.structure.impacts` · structure `impact`</sub>

### Sync check

Before generating, drop sections are moved onto the library's known drops (drop cue, your cue); playback keeps drops on their audio time.

**On the rig.** None visible on the rig; keeps drop hits on the actual drop.

**What triggers it**

- Every generation (both High and Low).

**How you control it**

- Timeline › sync badge ('Sync check'), click for details.

**Interactions**

- A changed beatgrid can't move a drop by whole beats.

<sub>`structure.structure.dropsync` · structure `dropsync`</sub>

### Dark

A silent variation (no width, no level).

![Dark](lighting/guide/strips/structure.variation.dark.png)

**On the rig.** Rig dark.

**What triggers it**

- Never assigned by the grammar: dark intros come from 'Keep quiet intros dark', silent sections (energy < 0.06) go dark separately

**How you control it**

- Not switchable: the section kind decides

**Interactions**

- Exists for close-ups only

**In your shows.** In 0 of 65 generated shows (0 %).

<sub>`structure.variation.dark` · variation `dark`</sub>

### Sparse statement

The motif stated small: centre only, half speed, low.

![Sparse statement](lighting/guide/strips/structure.variation.sparse.png)

**On the rig.** Half speed, lit width 40 → 55 % around the centre, level 30 → 40 %, bars 12 %; softer edges; fades in.

**What triggers it**

- Intros with energy < 0.6
- Breaks not right after a drop (or two sections after)
- Repeated material (same kind class, echo similarity ≥ 0.55, not drops/choruses) reuses the earlier section's variation

**How you control it**

- Advanced › Keep quiet intros dark
- Not switchable: the section kind decides

**Interactions**

- Motion: calm move (wave, fill, slow ping-pong) if the phrase draws under share + 0.1
- Keep quiet intros dark: earlier intro phrases stay black, the motif comes in on the last

**In your shows.** In 45 of 65 generated shows (69 %).

<sub>`structure.variation.sparse` · variation `sparse`</sub>

### Groove

The motif in the groove: most of the rig, at tempo, mid level.

![Groove](lighting/guide/strips/structure.variation.groove.png)

**On the rig.** 1× speed, 80 % width, level 60 % (45 % in a full-energy intro), bars 30 %.

**What triggers it**

- Verses, bridges, other sections (unless just after a drop with energy < 0.55)
- Intros with energy ≥ 0.6
- Repeated material (same kind class, echo similarity ≥ 0.55, not drops/choruses) reuses the earlier section's variation

**How you control it**

- Not switchable: the section kind decides

**Interactions**

- Motion phrases cycle: groove move, call & response / second move, groove move reversed, colour sweep / second move
- Phrase fills when the kick is in

**In your shows.** In 62 of 65 generated shows (95 %).

<sub>`structure.variation.groove` · variation `groove`</sub>

### Develop

Builds: the motif widens and accelerates.

![Develop](lighting/guide/strips/structure.variation.develop.png)

**On the rig.** Speed ½× → 1× → 2× in steps (at 40 % and 75 % of the build), width 30 → 100 %, level 35 → 95 %, bars 35 %.

**What triggers it**

- Every build section

**How you control it**

- Not switchable: the section kind decides

**Interactions**

- Motion: the Roll whenever it's on (first phrase always moves)
- Energy Low: calm/groove move instead of the roll, never faster than the beat

**In your shows.** In 48 of 65 generated shows (74 %).

<sub>`structure.variation.develop` · variation `develop`</sub>

### Statement

The first drop / chorus: the motif in full.

![Statement](lighting/guide/strips/structure.variation.statement.png)

**On the rig.** 1× speed, full rig, full level; odd phrases answer mirrored; bars 60 %, dropping to 30 % of that on odd phrases.

**What triggers it**

- The first drop or chorus

**How you control it**

- Not switchable: the section kind decides

**Interactions**

- Motion: drop move, drop move reversed, motif home (non-alternating motifs), second move reversed
- Phrase fills on

**In your shows.** In 65 of 65 generated shows (100 %).

<sub>`structure.variation.statement` · variation `statement`</sub>

### Escalated

Later drops: the statement pushed further, step by step.

![Escalated](lighting/guide/strips/structure.variation.escalated.png)

**On the rig.** Level 1: 2× speed, bars 70 %. Level 2: + a second scheme colour. Level 3: bars 85 % stepping at wedge speed (not half).

**What triggers it**

- Drop/chorus n gets level n − 1; the last of ≥ 3 drops gets +1; max 3
- Song form (≥ 2 choruses, drops ≤ choruses): the last chorus ≥ 8 bars is the climax (level 3 if ≥ 3 peaks); other choruses ×0.88 level, capped at 2

**How you control it**

- Not switchable: the section kind decides

**Interactions**

- Motion: second move first, at half period, two head colours

**In your shows.** In 62 of 65 generated shows (95 %).

<sub>`structure.variation.escalated` · variation `escalated`</sub>

### Afterimage

The breakdown after a drop: the motif's dim echo.

![Afterimage](lighting/guide/strips/structure.variation.afterimage.png)

**On the rig.** Half speed, width 60 → 50 %, level 40 → 30 %, bars 35 %; edges softened; fades in.

**What triggers it**

- Breaks right after a drop (or two sections after)
- Verses/bridges right after a drop with energy < 0.55
- Repeated material (same kind class, echo similarity ≥ 0.55, not drops/choruses) reuses the earlier section's variation

**How you control it**

- Not switchable: the section kind decides

**Interactions**

- Motion: the calm move, at 4× the groove period for ping-pong

**In your shows.** In 38 of 65 generated shows (58 %).

<sub>`structure.variation.afterimage` · variation `afterimage`</sub>

### Resolve

The outro: the motif narrows to the centre and fades.

![Resolve](lighting/guide/strips/structure.variation.resolve.png)

**On the rig.** Half speed, width 100 → 30 %, level 50 → 35 %, bars 15 %; the last phrase fades to black.

**What triggers it**

- Every outro

**How you control it**

- Not switchable: the section kind decides

**Interactions**

- Motion: calm move, its spread narrowing with the width (min 50 %)

**In your shows.** In 49 of 65 generated shows (75 %).

<sub>`structure.variation.resolve` · variation `resolve`</sub>

### Mirrored answers

In drops, every odd phrase plays the motif mirrored (the call, then the answer).

![Mirrored answers](lighting/guide/strips/structure.structure.answers.png)

**On the rig.** Phrase 1 chases left → right (or centre → out), phrase 2 the other way; the bars always run against the wedges.

**What triggers it**

- Statement and escalated variations, odd phrases (8 bars; 4 bars when Movement > 80 %)

**How you control it**

- Generate sheet › Movement: < 15 % → off

**Interactions**

- Motion phrases mirror on their own pattern instead

<sub>`structure.structure.answers` · structure `answer`</sub>

## Colour

Colour schemes (chosen per track and section from the music) and the classic palettes.

### Scheme: Auto

Default: picks a home scheme per track from the music, plus up to a drop and a breakdown scheme, together with the effects.

![Scheme: Auto](lighting/guide/strips/colour.scheme.auto.png)

**On the rig.** One hue at a time with the other slot dark; a second hue mainly on drops; white is punctuation.

**What triggers it**

- Score = energy fit 0.2, mood (key/tempo) 0.18, tension 0.1, brightness→temperature 0.05, style prior 0.2, effect affinity 0.27.
- Contrast pairs × 0.7 off peaks; full spectrum × 0.5 off peaks; pastel drops × 0.5.
- Set memory: −0.05 per recent use; warm/cool balance over the last 3 tracks.
- Drop scheme needs > 0.03 better on the drops; shares a hue with home where possible.

**How you control it**

- Generate sheet › Scheme › 'Auto: chosen from the music'.

**Interactions**

- Only active with Palette Auto.
- Never picks ganzfeld, pastel_drift, earned (pick-only); excludes Whites schemes when Earned Colour is on.
- Affinity also reweights the motif choice (+0.3 × (weight − 1)).

<sub>`colour.scheme.auto` · setting `scheme`</sub>

### Scheme: Off

Classic palette families (the style's, or the Palette menu's) instead of schemes.

![Scheme: Off](lighting/guide/strips/colour.scheme.off.png)

**On the rig.** Three colours at once: main and contrast on wedges, accent on bars; colour fades allowed.

**What triggers it**

- Scheme Off, or any Palette other than Auto.

**How you control it**

- Generate sheet › Scheme › 'Off: classic palettes'.

**Interactions**

- Colour variety then means per track / section / phrase.
- Builds wash further to white (40–100 %).

<sub>`colour.scheme.off` · scheme `off`</sub>

### Scheme: a named scheme

Forces one library scheme for the whole track (28 schemes: monochrome, complementary, analogous, triad, whites, pastel).

![Scheme: a named scheme](lighting/guide/strips/colour.scheme.fixed.png)

**On the rig.** Same one-hue-plus-dark discipline; complementary/triad show their pair every other drop phrase.

**What triggers it**

- Your pick; ignores Colour variety and set memory.

**How you control it**

- Generate sheet › Scheme menu › scheme name (chips show the swatches).

**Interactions**

- The only way to get ganzfeld, pastel_drift or earned.

<sub>`colour.scheme.fixed` · scheme `fixed`</sub>

### Live Scheme switch

Mid-show: switch every fixture to a scheme; patterns, levels and strobes stay.

**On the rig.** Whole rig recoloured with a 400 ms fade.

**What triggers it**

- Your press; choose again or 'Back to the show's colours' to release.

**How you control it**

- Lighting page › Scheme menu next to House / Freeze.

**Interactions**

- Doesn't change saved shows.

<sub>`colour.scheme.live_override` · scheme `live_override`</sub>

### Monochrome flood

Scheme archetype: blood_red, congo, mono_teal, mono_magenta, laser_green, sodium, ganzfeld.

**On the rig.** Wedges get true amber / UV / white emitters; bars their nearest RGB.

**What triggers it**

- The default archetype: one saturated hue, room dark; full score.
- Red and blue base hues +0.03.

**How you control it**

- Scheme Auto chooses; or pick one by name.

**Interactions**

- Strobes flash in the base colour for ganzfeld, ember, pastel_drift, noir; otherwise in the punctuation swatch (mostly white).

<sub>`colour.scheme.monochrome_flood` · scheme `monochrome_flood`</sub>

### White architecture

Scheme archetype: noir, daylight_steel, earned.

**On the rig.** Wedges get true amber / UV / white emitters; bars their nearest RGB.

**What triggers it**

- Whites only, colour earned or absent; score × 0.95; Party × 0.6.
- Red and blue base hues +0.03.

**How you control it**

- Scheme Auto chooses; or pick one by name.

**Interactions**

- Strobes flash in the base colour for ganzfeld, ember, pastel_drift, noir; otherwise in the punctuation swatch (mostly white).

<sub>`colour.scheme.white_architecture` · scheme `white_architecture`</sub>

### Hue + white key

Scheme archetype: techno_rw, uv_punch, gold_white.

**On the rig.** Wedges get true amber / UV / white emitters; bars their nearest RGB.

**What triggers it**

- One hue plus white punctuation; full score.
- Red and blue base hues +0.03.

**How you control it**

- Scheme Auto chooses; or pick one by name.

**Interactions**

- Strobes flash in the base colour for ganzfeld, ember, pastel_drift, noir; otherwise in the punctuation swatch (mostly white).

<sub>`colour.scheme.hue_white_key` · scheme `hue_white_key`</sub>

### Analogous fire

Scheme archetype: fire, crimson_gold, sunset.

**On the rig.** Wedges get true amber / UV / white emitters; bars their nearest RGB.

**What triggers it**

- Warm reds/oranges/gold; full score.
- Red and blue base hues +0.03.

**How you control it**

- Scheme Auto chooses; or pick one by name.

**Interactions**

- Strobes flash in the base colour for ganzfeld, ember, pastel_drift, noir; otherwise in the punctuation swatch (mostly white).

<sub>`colour.scheme.analogous_fire` · scheme `analogous_fire`</sub>

### Deep cool

Scheme archetype: deep_cool, deep_ocean, ice_cyan, rose_violet.

**On the rig.** Wedges get true amber / UV / white emitters; bars their nearest RGB.

**What triggers it**

- Blues, UV, teal; full score.
- Red and blue base hues +0.03.

**How you control it**

- Scheme Auto chooses; or pick one by name.

**Interactions**

- Strobes flash in the base colour for ganzfeld, ember, pastel_drift, noir; otherwise in the punctuation swatch (mostly white).

<sub>`colour.scheme.deep_cool` · scheme `deep_cool`</sub>

### Signature contrast

Scheme archetype: ice_fire, red_blue, magenta_cyan, split_amber_teal, purple_amber.

**On the rig.** Wedges get true amber / UV / white emitters; bars their nearest RGB.

**What triggers it**

- Opposite hues; × 0.9 on drops, × 0.7 elsewhere.
- Red and blue base hues +0.03.

**How you control it**

- Scheme Auto chooses; or pick one by name.

**Interactions**

- Strobes flash in the base colour for ganzfeld, ember, pastel_drift, noir; otherwise in the punctuation swatch (mostly white).

<sub>`colour.scheme.signature_contrast` · scheme `signature_contrast`</sub>

### Single source

Scheme archetype: ember, tungsten, pastel_drift.

**On the rig.** Wedges get true amber / UV / white emitters; bars their nearest RGB.

**What triggers it**

- Near dark, one warm point; × 0.85 above energy 0.4.
- Red and blue base hues +0.03.

**How you control it**

- Scheme Auto chooses; or pick one by name.

**Interactions**

- Strobes flash in the base colour for ganzfeld, ember, pastel_drift, noir; otherwise in the punctuation swatch (mostly white).

<sub>`colour.scheme.single_source` · scheme `single_source`</sub>

### Full spectrum

Scheme archetype: festival, acid_uv.

**On the rig.** Wedges get true amber / UV / white emitters; bars their nearest RGB.

**What triggers it**

- 3+ hues, rare; × 0.8 on drops, × 0.5 elsewhere.
- Red and blue base hues +0.03.

**How you control it**

- Scheme Auto chooses; or pick one by name.

**Interactions**

- Strobes flash in the base colour for ganzfeld, ember, pastel_drift, noir; otherwise in the punctuation swatch (mostly white).

<sub>`colour.scheme.full_spectrum` · scheme `full_spectrum`</sub>

### Scheme adjustments

Saturation (0–150 %), temperature (warm −1 … cool +1), max hues per section, max schemes per track.

**On the rig.** Whole-rig colour shift; amber added for warm, blue for cool on the wedges.

**What triggers it**

- Defaults neutral; max schemes 0 = from Colour variety.

**How you control it**

- No UI: engine-only.

**Interactions**

- Emotion shifts the same temperature/saturation per section.

<sub>`colour.setting.scheme_params` · setting `scheme_params`</sub>

### Set memory (schemes)

In a batch, the previous 3 tracks' schemes lower a scheme's score and balance warm vs cool.

**On the rig.** Successive tracks drift through different hue families.

**What triggers it**

- −0.05 per recent use; −0.12 × (mean recent temperature × this one) when same side.

**How you control it**

- Automatic in multi-track Generate; Generate on one track keeps its stored memory.

**Interactions**

- Locked or kept variations keep the memory they were made with.

<sub>`colour.setting.recent_schemes` · setting `recent_schemes`</sub>

## Energy: High and Low

Every show can be played at High (as generated) or Low (the same plan, calmer).

### High

The full show as generated; every factor 1.

![High](lighting/guide/strips/energy.energy.high.png)

**On the rig.** Everything as written: strobes, hits, builds, fills, moves.

**What triggers it**

- Lighting level High.

**How you control it**

- Lighting page top-left › Lighting Off / Low / High; switching crossfades over 2 beats.

**Interactions**

- Every generation also writes the Low version.

<sub>`energy.energy.high` · energy `high`</sub>

### Low

The same show turned down for earlier in the night: same colours, motif, sections and timing.

![Low](lighting/guide/strips/energy.energy.low.png)

**On the rig.** Levels × 0.6, ceiling 60 %, half speed, narrower moves over a raised floor, softer pulses, cross-faded colour cuts.

**What triggers it**

- No strobes, impact flashes, black beats or drop hits; drops swell from 55 % over 2 beats.
- No Build effect, no phrase-end fills; moving phrases × 0.55; peaks use the groove move, never doubled.
- Pixels × 0.5 (density × 0.7); accents: strongest 40 %, peak × 0.55; zoetrope and freeze off; white punctuation × 0.45.

**How you control it**

- Lighting page top-left › Lighting › Low.

**Interactions**

- The plan (scheme, motif, kit, ideas) comes from your settings as given, so it matches High exactly.
- A Low is derived from the High's cues for edited or imported shows.

<sub>`energy.energy.low` · energy `low`</sub>

