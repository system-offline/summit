# Summit Lighting — colour schemes, and which effects they suit

Built 2026-12-18. Code is in `lighting/src/schemes/` (`mod.rs` holds the library and colour maths, `affinity.rs` the
matrix, `plan.rs` the choice and realisation). Tests are in `lighting/tests/schemes.rs`, and the UI is in
`mac/Sources/Summit/Lighting/LightSchemes.swift`. This builds on `LIGHTING.md` (show schema, generator),
`LIGHTING_BLOCKS.md` and `LIGHTING_BLOCKS_2.md` (the blocks), and `LIGHTING_PIXELS.md`.

The user asked for this: "We also need some teams working on lighting schemes and coordinating them with the
effects. Some lighting schemes will look better with certain effects... when we want high contrast or minimal
lighting / focused attention, might want to use like an intense orange or red or blue". A later correction said
**SoundSwitch is not the benchmark for colour.** Professional shows are: Skrillex, Four Tet, Fred again..,
Justice and the like. SoundSwitch is kept only for parity, so old shows stay unchanged.

**Rig:** MAIN has 10 Rockwedge RGBWA+UV uplighters (true white, amber and UV dies) and 5 RGB bars.

---

## 1. Research

Sources are [C1]…[C42] at the end. [F] marks a page that was read in full. [S] marks a search summary only, because
the page refused automated fetches. *(unsourced)* marks general knowledge.

### 1.1 How designers pick palettes

- **Few hues per look.** Cory Pattak limits his colour library on purpose. In his words, "certain songs and scenes
  live within a restricted palette", and picking freely from the console is "too busy and fussy" [C1 F]. A
  Chauvet designer uses three colours or fewer at a time [C2 S]. A DJ-lighting guide says two visible colours at
  most [C3 S]. Pierre Claude builds looks from shades of a single colour [C4 S].
- **Monochrome and withholding colour.** Ed Warren (Four Tet, Berlin Velodrom) used only white and off-whites
  (2,700–6,500 K) for the first hour, "so later colour would hit harder". Spots and strobes waited until hour three.
  Then he committed to **one dominant colour, amber**, graded from almost-yellow to orange [C5 F]. Justice
  (Vincent Lérisson) has had a white-only rule for about 20 years. The one exception is red for "Stress", "because
  it was very powerful" [C35 F]. In theatre, Paule Constable treats white states as "the muscle" of a show, and
  saturated colour can arrive only at the climax [C40 S].
- **Warm/cool tension.** Theatre's classic method puts a warm key against a cool fill and varies the balance
  between them. One colour over the whole stage "can look flat" [C6 F].
- **Complements.** Additive complements (red/cyan, yellow/blue, green/magenta) mix towards white [C6 F]. They work
  for contrast *between* fixtures or *in time*, not as a mix *within* one fixture (inference).
- **Saturation costs brightness.** Congo Blue 181 passes about 1 % of the light [C7 S]. On LEDs, deep red and blue
  look dim because the eye's sensitivity peaks in green *(unsourced)*. Saturated looks need level. Brightness comes
  from white and pastels.
- **Haze vs surfaces.** Saturated light gives "an intense atmosphere" [C8 S], and amber in haze makes "the air look
  like it is glowing" [C10 S]. Saturated narrow-band beams stay defined in haze, while pastels melt into it [C9 S,
  weak].
- **Camera.** Pure red or blue LED light records through one sensor channel and clips, giving blotchy, soft, "blue
  burn" footage [C11 S][C12 S]. Videographers ask for no pure blue or red [C13 S]. RGB LEDs bias towards magenta on
  video [C14 F]. *Implication for the video feature:* add a little white or amber to deep blues and reds in
  camera-facing renders (`SchemeParams.saturation` < 1 does this).

### 1.2 Which colours pair with which effects

- **Strobes and blinders are white, or a single section hue, and they are rationed.** Bennett's NIN rigs use walls of
  white strobes and "primarily white blinders" [C15 S][C16 S]. Warren rations strobes over five hours [C5 F].
  Rüfüs Du Sol flash the **whole stage one solid colour** at key moments [C17 S].
- **Crossfades between complements turn muddy.** An RGB fade from yellow to blue passes through a 50/50/50 "dirty
  white", and red to blue passes through pink. The fixes are to fade the old colour out first, route the fade, or cut
  [C18 F]. HSV/HSI interpolation helps [C19 S]. **Rule:** slow waves and washes use analogous hues. Changes between
  complements are cuts or go through black.
- **Rainbow is the beginner's reflex** and "far from the best use of colour" [C21 S]. Many saturated colours at once
  look "messy" [C3 S].

### 1.3 Mood, genre and what to avoid

- **Music–colour emotion (Palmer et al. 2013, PNAS)** [C22 F]: fast, major-key music goes with lighter, more
  saturated, yellower colours. Slow, minor-key music goes with darker, desaturated, bluer colours. The link runs
  through emotion (r = 0.89–0.99), in both the US and Mexico. It was replicated by Whiteford et al. 2018 [C23 S].
  This is how the planner (and Emotional Temperature) maps mode and tempo to colour.
- Warm colours read as warmth and happy times, pale blues as sadder times [C6 F]. Red with white suits techno
  [C25 S]. Red carries heat and intensity [C26 S].
- **Avoid green on faces.** It looks "dead" or "sickly". Green belongs in back or side light only [C6 F][C27 S].
  The library has one green, Acid lime, for short stabs and mostly on the bars.
- **Use the real white and amber dies.** RGB white has spectral gaps and renders skin badly [C28 S][C29 S]. Whites,
  warm tones and sodium come from W and A, not from RGB.
- **UV.** UV-A is far less hazardous than UV-B/C. Don't aim it at faces at close range [C30 S][C31 S].

### 1.4 What the professional reference board shows (measured)

The Reference agent's board is at `~/summit/data/lighting-refs/`. It holds 198 usable stills from Skrillex, Four Tet,
Fred again.., Justice, Eric Prydz, Bicep, Rüfüs, Printworks, Cercle, Boiler Room and others. I measured them myself
with `research/autoscript_eval/refstats.py`, because the board's `STATS.json` hadn't landed yet. For each image:
pixels with value ≥ 0.25 count as lit; hue families are 30° sectors plus one family for white; a family counts at ≥
5 % of the lit pixels.

| | hue families per look (incl. white) | chroma families | white share of lit | dark share |
|---|---|---|---|---|
| **all references, median per image** | **2** | **2** | **0.14** | **0.25** |
| Justice (2 tours) | 2 | 1 | 0.39–0.68 | 0.10–0.30 |
| Four Tet / Squidsoup | 2 | 2 | 0.10 | 0.51 |
| Eric Prydz EPIC | 2 | 2 | 0.07 | 0.40 |
| Printworks | 3 | 2 | 0.04 | 0.06 |
| Skrillex live | 2 | 2 | 0.20 | 0.31 |

One look = one or two hues, white as an accent, a lot of darkness. Looking at the photos by eye agrees: Printworks
is sodium orange plus white shafts, Skrillex is white with a blue neon edge, Justice is white. *Caveat:* some
board images are noise. One "fred-again-arena" image is a fashion photo. Photos also include skin, stage
structure and audience lighting.

---

## 2. The scheme model

**Swatch** (`schemes::sw`): one colour, with three values.

- `target`: what it should look like, as sRGB. This is what the generator writes and the UI shows. Each target is
  unique in the library.
- `wedge`: the RGBWA+UV recipe.
- `bar`: the RGB recipe.

The colours that matter for accuracy, and how the wedges make them:

| swatch | wedge (R G B W A UV) | bar (RGB) | why |
|---|---|---|---|
| Sodium orange | 255 25 0 · 0 · 255 · 0 | 255 75 0 | the **amber die**: an RGB orange is thin and greenish |
| Primary red | 255 0 0 | 255 0 0 | true red: no amber, no green |
| Congo blue | 40 0 255 · 0 · 0 · 200 | 45 0 255 | **UV under the blue** reaches the violet-blue (Lee 181) |
| Deep blue | 0 10 255 · 0 · 0 · 60 | 0 20 255 | a touch of UV for depth |
| UV | 45 0 160 · 0 · 0 · 255 | 70 0 230 | the **U channel** with a violet the eye can see under it (UV alone is near black in a drop); the bars' best violet |
| Warm white 2700 K | 0 0 0 · 200 · 210 · 0 | 255 170 90 | W + A dies, not RGB |
| White (punctuation) | 255 255 255 · 255 · 0 · 0 | 255 255 255 | the brightest the wedge can do |

**Scheme** (`schemes::Scheme`):

- **Roles:** `base` (the room colour), `contrast` (the second colour that chases and alternates play against),
  `accent` (a neighbour of base, for variation without a new hue), `punct` (punctuation: strobes, drop hits,
  impacts).
- **Rules:** `kind` (monochrome, complementary, split-complementary, analogous, triad, whites, pastel); `hues`, the
  hue limit; `saturation`; `temperature`; the `energy` range it suits; `valence` (mood); `tension`; style priors;
  genre words; and `strobe_base`, which makes strobes flash in base rather than white (for pastel, ember, noir and
  Ganzfeld).

**User parameters** (`GenParams.scheme_params`):

- `saturation` (×, 0–1.5) and `temperature` (−1 warm … +1 cool) are applied to every realised swatch.
- `max_hues`: 1 swaps a two-hue scheme's contrast for white.
- `max_schemes` per track.

**Section variation, inside one scheme:**

- Drops: [base, contrast, accent], and [contrast, base, accent] on alternate phrases for pairs.
- Grooves: [base, accent, contrast].
- Breaks: [accent, base, white].
- Intros and outros: [base, accent, white].

Slot 3 (the bars in chases, phrase-end fills) is the accent, not white. White stays punctuation. This came from
the reference stats: white is about 14 % of lit pixels, not a role in every look.

### The library (28)

| id | name | kind | base · contrast · accent · punct | suits |
|---|---|---|---|---|
| `sodium` | Single-source sodium | mono | sodium · ember · amber · warm white | deep, minimal, dub; restraint; focus |
| `blood_red` | Blood red focus | mono | red · deep red · crimson · white | techno, industrial; tension |
| `congo` | Deep congo blue | mono | congo · midnight · deep blue · cool white | ambient, deep, dnb; calm focus, melancholy |
| `uv_punch` | UV + white punch | mono | UV · purple · congo · white | rave, acid, trance |
| `mono_teal` | Monochrome teal | mono | teal · deep teal · cyan · cool white | progressive, melodic |
| `mono_magenta` | Monochrome magenta | mono | magenta · rose · purple · white | disco, house, pop |
| `ganzfeld` | Ganzfeld single hue | mono (sat 0.5) | lavender · rose · purple | ambient, drone, beatless |
| `ice_fire` | Ice & fire | complementary | sodium · ice cyan · amber · white | dubstep, bass, big room |
| `techno_rw` | Techno red / white | mono + white | red · white · deep red · white | techno, Berlin basement |
| `red_blue` | Red & deep blue | complementary | red · congo · deep red · white | warm key / cool fill |
| `magenta_cyan` | Magenta / cyan | complementary | magenta · cyan · purple · white | electro, euphoric |
| `split_amber_teal` | Amber vs teal & blue | split-comp. | amber · teal · deep blue · warm white | house, afro, melodic |
| `acid_uv` | Acid lime & UV | complementary | UV · lime · purple · white | acid (lime in short stabs) |
| `sunset` | Analogous sunset | analogous | orange · rose · gold · warm white | balearic, disco, uplift |
| `deep_ocean` | Deep ocean | analogous | deep blue · teal · cyan · cool white | liquid dnb, progressive |
| `rose_violet` | Rose & violet | analogous | purple · rose · lavender · white | melodic, synthpop |
| `ember` | Embers | analogous | ember · deep red · sodium · warm white | long dark grooves, endings |
| `pastel_drift` | Ambient pastel drift | pastel | lavender · peach · mint (never strobes) | ambient, daytime |
| `earned` | Earned colour | whites → colour | crimson after the earn point (Earned Colour block on) | explicit only |
| `tungsten` | Tungsten & amber | whites | warm white · amber · ember · white | Four Tet desk lamps |
| `daylight_steel` | Daylight & steel | whites | cool white · steel · midnight · white | stark, Panorama Bar blinds |
| `noir` | Noir: white & dark | whites | white only | Justice, Ikeda |
| `festival` | Festival primaries | triad | red · deep blue · gold · white | main stage; three hues, never a rainbow |
| `gold_white` | Gold & white | analogous | gold · amber · orange · white | anthems, trance |
| `crimson_gold` | Crimson & gold | analogous | crimson · gold · sodium · white | afro, latin |
| `purple_amber` | Purple & amber | complementary | purple · amber · congo · warm white | house, garage |
| `fire` | Analogous fire | analogous | red · sodium orange · deep red · white | the warm club peak (Printworks, Peggy Gou) |
| `deep_cool` | Deep cool | analogous | deep blue · UV · congo · cool white | the cool counterpart: long grooves, breakdowns (Four Tet, Daft Punk) |
| `laser_green` | Laser green | monochrome | green · teal · deep teal · white | acid, rave, garage; often what a song's last peak earns |
| `ice_cyan` | Ice cyan | analogous | cyan · deep blue · teal · white | trance, progressive, big rooms |

`pastel_drift` and `ganzfeld` are explicit-only now. The reference board has no pastels ("full or nothing").

### Archetypes and the reference-board retune (`schemes::archetype`, `plan.rs`)

The targets come from `data/lighting-refs/REFERENCES.md` › "Targets for Summit". Every scheme maps to one of its
8 archetypes:

| archetype | schemes | how the planner uses it |
|---|---|---|
| Monochrome flood | blood red, congo, mono teal, mono magenta, laser green, sodium, (ganzfeld) | default |
| White architecture | noir, daylight steel, (earned) | × 0.95 |
| Hue + white key | techno red/white, UV punch, gold & white | default; white on every other drop phrase |
| Analogous fire | **fire**, crimson & gold, sunset | default (warm) |
| Deep cool | **deep cool**, deep ocean, ice cyan, rose & violet | default (cool) |
| Signature contrast | ice & fire, red & blue, magenta/cyan, amber/teal, purple/amber | × 0.7 off the drops, × 0.9 on them: in practice a drop scheme |
| Single source / near dark | ember, tungsten, (pastel drift) | × 0.85 above energy 0.4 |
| Full spectrum | festival, acid UV | × 0.5 off the drops, × 0.8 on them: rare |

**Palettes with the retune.** When a scheme is active (Auto or named), the generator follows these palettes:

- **One hue at once, with half the rig dark.** Slot 2 of every non-peak palette is black. The chases alternate
  base and dark, Alternate swaps them, and the bars stay off in washes and pulses. Washes don't fade into black,
  sparkles never use black, and a phrase-end fill never runs black.
- **Drops:** a neighbour (≤ 60°) or white on alternating phrases. Contrast and full-spectrum schemes show their
  opposite pair only on every other drop phrase, about 15 % of a track at most.
- **Builds** peak in the scheme's own hue: the wash to white is 0.15–0.35 instead of 0.4–1.0.
- **Choosing:**
  - red- and blue-based schemes get +0.03;
  - the drop scheme prefers one that shares a hue family with home (+0.04, else −0.02), aiming at 2 families
    per track.
- **Set memory** (`ideas.recent_schemes`, filled by the app's batch generation and by `blocks_eval`):
  - each use of a scheme by the previous three tracks costs −0.05;
  - a warm streak penalises warm schemes, and a cool streak cool ones (−0.12 × mean temperature × the scheme's
    temperature). The aim is 30–50 % warm over a set.
- The live Scheme override keeps black black. Ganzfeld's drift cues stay plain RGB, so the field looks the same on
  wedges and bars.

---

## 3. Scheme × effect affinity (`schemes/affinity.rs`)

Each score runs from 0 to 1 and comes with a reason. Scores come from what each effect needs from colour, applied to
the scheme's traits (kind, saturation, temperature). A few named pairings are added on top. The matrix covers 28
effects and blocks:

- the classic looks: wash, chase, alternate, run, pulse, sparkle, rainbow, strobe, build;
- batch 1: wave, reveal, aperture, zoetrope, notes, freeze, single source, house;
- batch 2: listening dark, Ganzfeld, contrast, afterimage, data scroll, physics body, timbre light;
- **pixel families:** flow (waterfall, comet, plasma…), reactive (shockwave, bounce, sparks, lightning,
  sequencer, barcode), fire, spectrum/meter.

`cargo run --release -p perform_lighting --example schemes_table` prints the matrix.

| needs | high | low |
|---|---|---|
| **strobe / zoetrope / aperture / afterimage**: a saturated field to cut against | saturated monochrome 1.0 ("strobes read best on saturated monochrome"), whites 0.9 | pastel 0.05–0.1 |
| **chase / alternate**: two legible colours | complementary / split 0.95, triad 0.85, colour + white alternate 0.85 | pastel 0.3, monochrome 0.45–0.55 (becomes an intensity chase) |
| **wash / wave / Ganzfeld**: neighbouring hues | analogous / pastel / whites 0.95 | complementary 0.35 ("RGB fades across complements pass through grey") |
| **single source / listening dark**: one warm or deep ember | sodium, tungsten, ember 1.0; congo 0.95 | complements 0.4–0.5 |
| **simultaneous contrast**: a complementary surround | complementary 0.95 | monochrome 0.45 |
| **rainbow** | triad 0.45 at best | everything else 0.05 (breaks the hue limit) |
| **pixel fire** | warm schemes 0.95 | cool / pastel 0.15 |
| **pixel reactive** | saturated mono / pairs 0.9 | pastel 0.2 |

---

## 4. Choosing schemes from the music, together with the effects (`schemes/plan.rs`)

`GenParams.scheme` takes one of three values:

- `"auto"` (the default in every style) chooses from the music.
- `"off"` uses the classic palette families, unchanged.
- A scheme id forces that scheme.

`"auto"` defers to an explicit `palette`, so choosing "warm" still means the old warm family.

1. **Features per section:**
   - energy;
   - brightness;
   - **mood** (valence from the Emotional Temperature analysis: mode × tempo, used only when key clarity ≥ 0.35);
   - harmonic tension;
   - exposed lead.
2. **Likely effects per section**, before any are chosen: the style's look pool for the section kind (drops: chase,
   alternate, run, pulse, strobes × `strobe`), plus the blocks that are on (zoetrope on hard drops, compression in
   builds, single source / slow sheet / listening dark / Ganzfeld in breaks, unfurl in intros), plus pixel families
   × `pixels.amount`.
3. **Score** every scheme on every section:
   - 0.20 energy range fit;
   - 0.18 valence fit (Palmer);
   - 0.10 tension fit;
   - 0.05 brightness → temperature;
   - 0.20 style prior;
   - 0.27 mean affinity with the likely effects;
   - 15 % genre match when `GenParams.genre` is given;
   - a seeded jitter of ≤ 0.035, so Regenerate offers another near-equal scheme.
4. **Coherence:**
   - **Home** scheme: the best score over the whole track, weighted by duration.
   - **Drop scheme:** allowed when colour variety is ≥ 0.3. It takes over at the **first drop** and holds through the
     last drop, so the change is deliberate and happens at the drop. The outro returns to home, like a bookend.
   - **Breakdown scheme:** allowed at variety ≥ 0.7. It covers the longest quiet section inside the drop span.
   - This gives at most 2 changes (4 with a breakdown scheme), always on section boundaries, which sit on phrase
     lines.
5. **Effects chosen with the scheme:** the generator takes each chunk's palette from its section's scheme. Its look
   pool is weighted by `0.25 + affinity`. A monochrome scheme therefore gets fewer two-colour chases and more
   pulses and runs; a complementary scheme gets chases and alternates.
6. **Finish**, after blocks and pixels:
   - fades across complements (> 100°) become holds;
   - white strobes and accents take the scheme's strobe colour;
   - pixel palettes take base / accent / contrast (white is replaced, so the bars don't read white);
   - every swatch becomes its **wedge recipe** on `wedges` and `fixture:` tracks, its **bar recipe** on `bars`, and
     bar RGB plus the wedge's W/A/UV on `all`;
   - `Show.schemes` (spans + why) and each section's why are written.
7. **Emotional Temperature with a scheme:** the harmony shifts the scheme's temperature and saturation per section
   ("…→ cooler (within the scheme)"; it never desaturates: a greyed red is pink). Its lane stays. It does not recolour hues, because that would
   break the fixture recipes and the scheme.

Every choice writes a why. Examples:

- "Blood red focus: sparse, minor-key break; strobes read best on saturated monochrome: one colour, then white or
  black (home scheme)".
- **The journey** (color variety 0.4 and up): when every peak so far wore the same hue, the last drop / chorus earns
  another scheme, at least 60° away (or white) and close in fit; the outro goes home. Which one comes from the song's
  key (one step around the circle of fifths per 30°: C red, G orange, D yellow, A and E green, F sharp cyan, A flat
  blue, E flat violet; a minor key takes its relative major's), turned by how bright the mix is. Without a clear key a bright song may go white. The section says "the last
  peak earns a new color: B after A, from F minor and a dark mix". Not with a chosen scheme, `max_schemes`, or Earned Colour.
- Show notes: "home scheme Techno red / white (fit 0.71)" and "scheme change at the drop: …".

**Earned Colour:**

- In the restraint style, the Earned Colour block already whitens everything until the earn point. Auto then skips
  the whites schemes and picks the colour that is earned.
- The `earned` scheme turns the block on in any style.

---

## 5. Colour accuracy

- Recipes are per fixture type, as in the swatch table: amber for sodium and orange, UV for UV and congo, the
  white die for whites, and true red without amber.
- Blocks 2's renderer calibration has landed (`blocks2/output.rs`). It folds W and A into RGB on RGB-only
  fixtures, and applies a measured per-profile 3×3 matrix when `data/lighting/calibration.json` has one. Schemes
  write the bar recipes directly, so they don't depend on the fold. The matrix still applies on top once it has been
  measured in the room.
- `tests/schemes.rs › fixtures_make_the_colours_with_the_right_emitters` renders through the real MAIN venue to DMX
  and checks four things:
  - sodium lights the Amber channel, and the sodium bars have no blue;
  - UV lights the U channel, and the UV bars show RGB violet;
  - blood red has no amber and no green on the wedges.
- **Not verified on hardware** (no DMX to fixtures). The recipes are by design. Whether wedges and bars match by
  eye in the room needs the calibration matrix.

---

## 6. App

- **Generate sheet › Scheme:** Auto / Off / any scheme, with swatch chips and the scheme's one-line summary. With
  an explicit palette, Auto explains that it defers to it.
- **Live › Scheme menu** (next to House, Freeze and Set clock): switches the whole rig's palette mid-show. This is
  the `OverrideKind::Scheme` override, with a 400 ms fade. Effects, levels, strobes and timing are kept. Colours
  are remapped by hue sector to base / contrast / accent, whites go to punctuation, and each fixture gets its own
  recipe. Choosing it again, or "Back to the show's colours", releases it.
- **Timeline › Why:** the section's scheme as chips plus its name, with the why in the tooltip. The why text no
  longer repeats it.
- FFI: `pe_light_call("schemes.catalog")` returns the schemes with swatches, kinds, summaries (EN/JA) and each
  affinity row.

---

## 7. Evidence

**Parity** (`tests/schemes.rs`):

- `scheme: "off"` writes no `schemes` record and no scheme why, and an explicit palette equals `off`.
- A v1 JSON show loads and re-serialises without the new field.
- A generated show renders byte-identically with and without its `schemes` record (the renderer ignores it).
- A SoundSwitch import ("Good Time") round-trips and renders identically.
- The batch-1 and batch-2 parity tests still pass. They compare old shows and imports against the pre-blocks
  evaluator and the pre-calibration bytes.

**Colour discipline:** 60 of the user's tracks; `blocks_eval` renders 10 wedges + 5 bars every ¼ beat. Medians per
track:

| | hue families / track | per 8-bar look | per moment | white share | dark bars | schemes | changes |
|---|---|---|---|---|---|---|---|
| **pro references** (per still) | — | — | **2** | **0.14** | — | — | — |
| club, scheme off (classic) | 11 | 3 | 2 | 0.07 | 0.04 | — | — |
| **club, auto** | **5** | 3 | 2 | 0.05 | 0.04 | 1 | 0 (2 on 15 / 60 tracks) |
| restraint off → auto | 7 → **3** | 2 → 2 | 2 → **1** | 0.19 → 0.10 | 0.13 | 1 | 0 |
| party off → auto | 11 → **5** | 4 → 3 | 2 | 0.10 → 0.09 | 0.04 | 1 | 0 (≤ 4) |
| chill off → auto | 7 → 5 | 2 → 3 | 2 | 0.32 → 0.02 | 0.01 | 2 | 2 |
| big room off → auto | 11 → **3** | 3 | 2 | 0.17 → 0.11 | 0.04 | 1 | 0 |

- Scheme changes always fall on section boundaries, which sit on 8-bar phrase lines (1.00).
- SoundSwitch, for context only: about 5 colours / 5 hue families per track (LIGHTING_BLOCKS.md).
- **What's left vs the pros:**
  - Darkness. Pros keep about 25 % of the frame dark, and blackness is the restraint blocks' job, not the
    schemes'.
  - White. The pro white share is about 0.14, and chill (0.02) and club (0.05) use less.
- Scheme variety across the 60 tracks:
  - club: magenta/cyan 16, techno red/white 14, purple/amber 13, red/blue 12, split amber/teal 9 …;
  - restraint: sodium 33, blood red 20 …;
  - big room: ice & fire 42, festival 16 …

**Generation time:** release build, all 60 tracks, club. Median 0.58 ms and max 2.95 ms with schemes off; median
0.68 ms and max 3.06 ms with auto. The scheme layer adds about 0.1 ms.

**Snapshots** (`show_frames` → `Summit --viz-show`, front view, "Don't Listen (Tom VR Edit)", drop 1 and break 1):
sodium, blood red, congo, UV punch, ice & fire, sunset, techno red/white and pastel drift are in
`scratchpad/schemes/shots/`. Looked at:

- Sodium reads as amber-orange beams with amber bars.
- Blood red and techno are red only.
- Congo is violet-blue.
- UV is purple.
- Ice & fire alternates orange and cyan wedges.
- Sunset's break is a dim gold wash.

The first pass had near-white bars, because pixel palettes included white. White is now replaced in pixel palettes.
Blood red's crimson accent read magenta because of its UV and blue, so the UV is now taken out.

**Reference-board retune** (`blocks_eval`, 60 tracks played as one set in file order, with Auto ideas and set
memory). The number for each style is the median per track; warm share is the mean over the set:

| | dark fixtures (≤ 10 %) | at moderate energy | white share of light | moments with ≤ 1 hue | opposite hues together | warm share (set) |
|---|---|---|---|---|---|---|
| **target** (REFERENCES.md) | ≈ 0.50 | ≈ 0.45 | ≈ 0.10 | 0.54 | ≤ 0.10 (drops only) | 0.30–0.50 |
| club before → after | 0.39 → **0.53** | 0.32 → **0.54** | 0.14 → 0.19 | 0.56 → 0.80 | 0.13 → **0.00** | 0.56 → 0.57 |
| chill | 0.50 → 0.61 | 0.35 → 0.57 | 0.06 → 0.17 | 0.59 → 0.84 | 0.25 → **0.00** | 0.52 → 0.51 |
| party | 0.37 → **0.51** | 0.29 → **0.50** | 0.09 → 0.15 | 0.25 → **0.70** | 0.19 → **0.00** | 0.36 → **0.45** |
| big room | 0.31 → **0.49** | 0.26 → **0.49** | 0.16 → 0.21 | 0.58 → 0.80 | 0.39 → **0.00** | 0.72 → 0.65 |
| restraint | 0.40 → 0.55 | 0.45 → 0.60 | 0.12 → 0.21 | 0.86 → 0.99 | 0.00 | 0.76 → 0.61 |

"Before" is Auto schemes before the retune. Scheme counts per style, after the retune:

- **club:** techno red/white 15, deep cool 14, UV punch 14, mono magenta 10, fire 9, blood red 6, crimson & gold 6.
  Contrast pairs only as drop schemes: red/blue 5, purple/amber 4.
- **big room:** UV punch 19, fire 17, deep cool 10, techno 9, ice & fire 9 (all on drops).
  It was ice & fire on 40 of 60 tracks.

**Still off target:**

- **White is about 0.2 of the light, against ≈ 0.1.** The strobes, the hue + white schemes' white phrases and
  the blocks' kelvin whites (Slow Sheet, Unfurl, Timbre Light) make it up.
- **Hue families per track: 3–4 at the 1 % threshold, against 2.** Warm whites at 2400–2700 K count as orange, and
  the accent shades count as neighbours.
- **Hue families over a 12-track set: 5–7, against 3–4.**
- **Warm share over a set: 0.45–0.65, against 0.30–0.50.** The blocks' warm whites count as warm, so
  club and big room still lean warm.

Generation time stays under 5 ms. With the release train building on the same machine, the median was 0.3–0.9 ms
and the max 4.0 ms (party).

The next step is strobes in the scheme colour for floods, which the reference board allows at peaks.

---

## 8. Ideas: Auto building blocks (`src/ideas/`)

The Generate sheet had a checkbox and a submenu for every block. Now the generator decides, per track, from the
music.

- **Fit.** Each idea (blocks 11–20 except House and Accretion, the 10 batch-2 blocks and pixel patterns) declares:
  - a precondition: the passage it needs exists, using the same tests the block's pass uses;
  - a fit score with a reason that names the place ("exposed lead after the first peak at 2:14");
  - an intensity (0 subtle … 1 bold);
  - the effect it shows, for the scheme × effect affinity.

  Contrast and Afterimage stay opt-in: "+" offers them, but Auto never picks them.
- **Dramatic budget.** The budget is 2 + round(2 × Boldness) signature ideas per track. An idea whose intensity is
  above 0.35 + 0.65 × Boldness loses score, so "subtle" never picks Listening Dark or Zoetrope. Foundations
  (Leitmotif, Emotional Temperature, pixel patterns) don't count against the budget. Signatures are chosen first,
  then the foundations around them.
- **Compatibility** (`ideas/compat.rs`, 26 rows with reasons, EN/JA):
  - **pairs** add +0.08 and the "pairs with …" text. Examples: Listening Dark + Pianissimo, Earned Colour +
    Unfurl, Compression + Zoetrope.
  - **conflicts** are never picked together. Examples: Physics Body vs Data Scroll (two motion languages on the
    same wedges), Afterimage vs Timbre Light / Compression / Earned Colour (it needs 20 s of still colour),
    Contrast vs Ganzfeld.
  - **redundancies** are left out. Examples: Slow Sheet / Single Source / Ganzfeld all take the quiet parts,
    and Emotional Temperature before an earn point has nothing to tint.
- **Scoring also uses:**
  - the style prior;
  - the scheme affinity, ±0.15 × (affinity − 0.5), adding "suits ‹scheme›" when ≥ 0.75;
  - set variety: −0.15 for each previous-track use, through `ideas.recent`, which the app fills during batch
    generation;
  - a seeded ±0.02.
- **Why.** After generation, each pick is checked against its lane: picks that found no place are dropped with a
  note. The why names the first place it fired, for example: "Pianissimo Drop: two drops of similar size (0:46
  and 2:17): the first at 0:46 plays at 12 %, the second hits full". `show.ideas` holds the picks, what "+" may
  add (ideas that fit and conflict with no pick) and the notes on what was left out.
- **Modes and parity.**
  - `ideas.mode` is "manual" by default in Rust. A params JSON without `ideas` keeps its exact show (tested).
  - The app sends "auto".
  - Settings saved before ideas that had blocks set by hand restore as manual.
  - Touching a block under Advanced switches to manual, and "Let Auto choose" switches back.

**Generate sheet:**

- the top level is Style, Palette, Scheme, **Ideas** (chips; click one to drop it, "+" adds a compatible one,
  the why is on hover), **Boldness**, Intensity, Strobe and Movement;
- everything else (colour variety, chase, builds, pixels, every block by hand) sits under one **Advanced**
  disclosure, collapsed by default and remembered;
- the timeline's why line lists the track's ideas, with their whys on hover.

**Evidence:**

- `ideas_eval <analyses> <style> <boldness> <n>` runs the user's tracks as one set, with set memory, at club and
  Boldness 0.5:
  - 24 tracks gave 21 distinct signature sets, never the same set twice in a row;
  - the median was 3 signatures per track;
  - generation took a median of 0.6 ms and at most 2.6 ms.
- Usage over the 24 tracks: pixel patterns 23, leitmotif 20, emotional temperature 16, compression 12, unfurl 10,
  timbre light 9, earned colour 8, physics body 8, pianissimo 8, data scroll 5, freeze 4, note lights 3,
  slow sheet 1.
- Listening Dark never fits this corpus: its analyses predate `lead_beats`, and the block's own test needs it.
- `tests/ideas.rs`:
  - parity for manual and old JSON;
  - picks fit, fire, explain themselves, and neither conflict nor repeat;
  - "+" offers only compatible ideas;
  - Boldness scales the budget;
  - dropping and adding ideas;
  - the next track gets different signatures;
  - the catalog;
  - generation time.

## 9. Spatial families (`src/spatial/`)

Built 2026-12-18 from the user's feedback: "we're missing some interesting effects with the wedges, for example
having pairs start at the outside and sweep in, or start at the inside and sweep out. Also I have not yet seen any
waterfalls or other pixel effects - this should be toggleable on or off and should not always need to be used, but
it can be one of our composable building blocks for the generation."

Spatial families are movement families with parameters. The generator, Auto (Ideas) and the Motif all build from
them. Code: `spatial/mod.rs` (wedge sweeps and the motif API), `spatial/pixel.rs` (pixel families),
`spatial/ideas.rs` (ideas, toggle, compat rows) and `spatial/gen.rs` (placement). Tests: `tests/spatial.rs`. Tool:
`examples/spatial_frames.rs`. UI: `mac/Sources/Summit/Lighting/LightSpatial.swift`.

### Wedge sweeps: `Effect::Sweep` (`{"type":"sweep","family":"pairs_in",…}`)

Mirror pairs on MAIN are 1 & 10, 2 & 9, … 5 & 6, by group order, which runs left to right.

| family | what it does |
|---|---|
| `pairs_in` | Outside → in: one mirror pair per step, from the outer wedges to the centre pair |
| `pairs_out` | Inside → out: from the centre pair to the edges |
| `ping_pong` | In, out, in |
| `burst` | A smooth ring from the centre to the edges, with a tail (one-shot each period by default: on the downbeat) |
| `collapse` | A smooth ring from the edges onto the centre |
| `chase` | One light along the row (`reverse` runs right → left) |
| `bounce` | One light end to end and back |
| `twin` | Both halves chase in parallel, the same way |
| `sides` | Left half ↔ right half (two colours stay on their sides) |
| `odd_even` | Odd ↔ even wedges |

Parameters:

- `step_beats`: one step per 1/8, 1/4, beat …
- `sweep_beats`: the whole sweep over N beats, for example one bar.
- `every_beats`: one-shot on each period's downbeat. 0 means it loops.
- `reverse`: invert.
- `tail`: in steps.
- `span`: spread, the middle share of the row.
- `density`: two heads at ≥ 0.5.
- `floor`.
- `accel`: build acceleration. The step halves for the last half, then the last quarter. Boundaries snap to whole steps.
- `colors`: `[head, answer]`. The answer colours every other sweep, or the second group for sides and odd/even.
  Without it, the cue's colour is used.

Everything is a pure function of (cue beat, fixture), stepped on the cue's own beats. The tests prove that:

- symmetric families light i and n−1−i identically, for every parameter combination and for n = 4, 5, 9, 10;
- the look never changes inside a step;
- a burst restarts on every downbeat;
- builds accelerate on whole steps.

Scheme colours are realised per fixture like chases (`realise_cue`).

### Pixel families: `Pattern::{Cascade, Rise, BarChase, BarPairs, CentreOut, Glitter, Vu, Scan}`

They are pixel patterns, so the renderer (CH2–49 per segment; CH50–53 stay 0), the gallery, live triggers and the
8-ch fallback all handle them. They are quantised to whole segments, coloured from the scheme (base and accent, one
hue when there's only one) and black everywhere else.

- **Cascade (waterfall)**: one segment a step falls down each bar with a tail, with the 5 bars staggered as a wave.
  With `mirror` the wave starts at the centre bar.
- **Rise**: a fill, one step a beat, with the meniscus flashing on the beat. On the last beat it strobes on 16ths.
- **Bar chase** and **Bar pairs**: whole bars step across the rig. Bar pairs travel outside → in or inside → out,
  like the wedges. `gravity` sets the acceleration.
- **Centre-out**: a ring opens from the middle of each bar.
- **Glitter**: segments sparkle on each hi-hat.
- **VU**: a bass level with the kick and a falling peak.
- **Scan**: a raster comet, one row band lower each pass.

`size` < 1 is spread: only the bars around the centre play.

### Ideas and the toggle

| idea | wedges / bars | intensity | fits when |
|---|---|---|---|
| Mirror sweeps `pair_sweeps` | wedges | 0.5 | a drop with a kick (more with a build into it, more drops, Movement) |
| Waterfall & rise `pixel_waterfall` | bars | 0.35 | a quiet intro/break ≥ 8 bars or a build into a drop (less for relentless tracks) |
| Bar sweeps `pixel_sweeps` | bars | 0.45 | a four-on-the-floor drop (≥ 3 kicks/bar) |
| Glitter & level `pixel_glitter` | bars | 0.5 | busy hats (≥ 4.5 non-kick, non-snare onsets a bar) |

All four ideas are **signatures**: they count against the dramatic budget, so a track gets them only when they
out-score the other ideas.

Compat rows:

- Mirror sweeps **pairs** with Bar sweeps: one movement across the whole rig.
- Mirror sweeps **conflicts** with Physics Body and Data Scroll: two motion languages on the wedges.
- The three pixel languages are **redundant** with each other and with the generic Pixel patterns. A track gets
  *one* pixel language.

Over the user's 21 analysed tracks (`ideas_eval`, club and party, Boldness 0.5), each idea was used on this many
tracks:

| | club | party |
|---|---|---|
| Mirror sweeps | 4 | 6 |
| Bar sweeps | 4 | 6 |
| Waterfall & rise | 3 | 4 |
| Glitter & level | 2 | 3 |
| Pixel patterns (generic) | 8 | 7 |

Generation stays fast. Generating with the ideas asked for over the same 21 analyses took a median of 0.27 ms and
at most 0.61 ms in a release build.

**Pixel effects** (`GenParams.spatial.pixel_fx`) is the Generate sheet's top-level switch next to Strobe and
Movement. It is remembered in UserDefaults `light.pixelFx` and defaults to Auto.

- **Auto**: Auto decides.
- **Off**: no pixel ideas and no generic pixel patterns. `pixels.amount` is 0, so the bars only get whole-bar
  looks.
- **On**: the best-fitting pixel language is asked for.

When the rig still drives the bars in 8-ch mode, the row explains that pixel effects collapse to one colour per bar.
It offers a one-click **"Bars are pixel bars (53-ch, 16 segments)"**, which selects the existing "MAIN (pixel bars)"
venue. MAIN itself is never changed.

### Placement (`spatial/gen.rs`): one idea per track, sections as its variations

Each track has one direction, in or out, shared by the wedges and the bars.

| section | wedges | bars (waterfall / bar sweeps / glitter) |
|---|---|---|
| intro, break, outro (≥ 4 bars) | sparse statement: one stepped sweep over a bar, every 2 bars | slow cascade (1 fall a bar) / scan / sparse glitter |
| build | pairs on the beat (½ beat under 4 bars), accelerating ×2, ×4 | rise / bar pairs accelerating / rise |
| first drop | burst or collapse ring on every downbeat, floor 0.2, the answer colour every other bar | cascade on the beat, 2 drops / bar pairs on 8ths / VU |
| later drops | escalated: every half bar, the other direction | mirrored cascade at 2× / centre-out rings staggered / mirrored VU |
| grooves | sides or odd/even on the beat (Movement ≥ 0.55, kick, ≥ 8 bars) | cascade every 2 beats / centre-out / glitter |

The pass runs at the top of `pixels::gen::apply`, after every block. It skips block spans, except the level and
palette rules (Pianissimo, Earned Colour). It replaces the wedges' and bars' looks there and adds lanes (`show.blocks`
with the idea id), so the generic pixel patterns stay out of those sections and Ideas' "fired" check and the
timeline's Blocks lane show where each idea is used.

### For the Motif (`motif/`)

```rust
use crate::spatial::{self, Family, Variation};
let v = Variation { speed: 2.0, spread: 0.6, density: 0.5, invert: true, accel: 0, every_beats: 4.0, tail: 1.0, floor: 0.0 };
let fx = spatial::sweep(Family::PairsIn, /*step_beats*/ 1.0, &v, vec![base, answer]);   // SweepFx
let cue = spatial::sweep_cue(start, end, base, level, fx);                               // Effect::Sweep cue
let px = spatial::pixel_fx(Pattern::Cascade, &v, vec![base, accent]);                    // PixelFx (any pixel pattern)
spatial::families();   // every family: id, kind (wedges | pixels), EN/JA name and about, symmetric
spatial::sweep_look(&fx, cue_beat, cue_len, idx, n, base_rgbwau);   // (colour, level), pure
```

The Variation axes map onto the motif grammar:

| motif variation | Variation |
|---|---|
| speed ½× / 2× | `speed` |
| spread narrow → full | `spread` |
| density | `density` |
| inversion | `invert` |
| building | `accel` |
| statement on the downbeat | `every_beats` |

The motif agent's `Shape::CentreOut` / `EdgesIn` are `Family::PairsOut` / `PairsIn` here. A motif built on a
spatial family should mark its sections in `show.blocks`, so the generic passes leave them alone.

### Evidence

- `spatial_frames <venue> <out.json> [family|all] [beats] [step] [analysis dir]` prints an ASCII strip of each
  family (10 wedges, a row per ¼ beat) and writes `--viz-show` frames. With an analysis directory it also times
  generation.
- `Summit --viz-pixels <dir> --only <pattern> --beats 0:8:0.125` writes per-frame 3D-stage stills of a pixel
  family for clips.
- Stills and clips for the user are in `~/Documents/Summit Lighting Effects/`.

---

## 9. Motif: one idea per track (`src/motif/`)

The user's critique of release 4 ("Human (OYB remix)"): lots of different ideas tossed together instead of one
vision built on. Before this, every 8-bar phrase drew a new look from a pool (chase, alternate, run, pulse,
sparkle…), so a track used about 5 movement families and changed family about 4 times a minute. Now every show has
one **Motif**, and every section is a variation of it.

1. **Profile** (`motif::profile`), read from the analysis that already exists:
   - pulse character: straight, driving 16ths, swung (onsets on the triplet 8th), or half-time (kick density);
   - density (onsets per bar in the drops);
   - texture (spectral flatness: gritty or smooth);
   - exposed-lead share;
   - dynamics (drop energy against the rest);
   - mode;
   - which section repeats which (`traits.echo_of`, or the motif letter for older analyses).
2. **Motif** (`motif::choose`): one movement family and spatial shape, one rhythmic signature and one palette anchor.
   - Families: pulse, chase, run, alternate or wash. Shapes: centre-out, sweeping (linear) or edges-in.
   - Rhythmic signature: half-time, on the beat, or on 8ths.
   - Palette anchor: the first drop's main colour.
   - The choice is scored from the profile, Style, Movement, the scheme's effect affinity, the set memory
     (`ideas.recent_motifs`: the last 3 tracks' motifs score lower) and a seed jitter, so Regenerate can pick a
     close runner-up.
   - Stored in `Show::motif` with a why in EN and JA. Example: "Motif: centre-out run, primary red, on 8ths — 16ths
     drive the groove, busy (132 BPM); every section varies it".
3. **Variation grammar** (`motif::variations`, `motif::looks`): a section may only change the motif along these
   axes: intensity, speed (½× or 2×), spread (the lit width of the rig, around its centre), density (bars in or
   out), colour within the scheme, inversion (mirror), and building in a build.

   | Section | Variation |
   |---|---|
   | Intro, interlude | stated sparsely: the centre of the rig, ½ speed, low (a dark intro waits for its last phrase) |
   | Verse, groove | most of the rig (80 % width), at tempo |
   | Build | developing: widening from 30 % to the full rig, ½× → 1× → 2× in steps; the Build effect covers only its last 4–8 bars |
   | Drop 1 | the full statement: full rig; odd phrases answer it mirrored; the fill is the motif's own fragment, doubled |
   | Drop 2+ | escalated: 2× speed, then a second scheme colour, then the bars doubling (the last drop of three or more is the climax) |
   | Break or verse after a drop | the afterimage: dim, half the rig, ½ speed, a glow under it |
   | Outro | resolving: narrowing to the centre, ½ speed, fading |

   - Repeated material (not drops) takes the earlier section's variation again: "(as Verse 1)".
   - Pixel bars play the same movement: one peak pattern and one calm pattern per track. Centre-out uses shockwave
     and kaleido, a run uses comet and scanner. Both take the scheme's colours. Escalated drops play them mirrored
     and faster.
4. **Ideas through the motif.**
   - Ideas that bring a second movement language (`MOTION_IDEAS`: Slow Sheet, Zoetrope, Note Lights, Physics Body,
     Data Scroll) are picked at most once per track.
   - `motif::confine` keeps that idea's span at one structural peak (the strongest drop or the longest breakdown) and
     restores the motif's cues elsewhere. `Show::motif.contrast` records that one moment.
   - The other ideas already are variation axes: Pianissimo (intensity), Compression and Single Source (spread),
     Unfurl (develop), Emotional Temperature and Earned Colour (colour).
   - Leitmotif no longer copies cues over a returning section: with a motif, the grammar recalls the look and drops
     still escalate.
5. **Renderer:** one effect, `{"type":"motif","family","shape","colors","step_beats","reverse","width","floor",
   "soft","stagger"}` (`motif::motif_look`). It maps each fixture to a position under the shape, applies the
   family, then the width mask.
6. **Spatial families** (`motif::SPATIAL`, marked `// [spatial]`): another module can register movement families,
   such as wedge pair sweeps or pixel-bar blocks.
   - Each entry gives an id, EN and JA names, a nearest built-in, `fit(profile, params)` and `cue(SpatialCall)`.
   - `SpatialCall` carries the variation axes: shape and mirror, `step_beats` (speed), `width` (spread), `floor`
     (density), the scheme's colours, and whether the call is for the secondary group.
   - Registered families compete with the built-ins when the motif is chosen. Their cues replace `Effect::Motif`.
7. **Params:** `cohesion` (default 1). 0 keeps the classic per-phrase pools, for A/B comparison and older tests.
   - There is no slider in Generate. Regenerate already varies the motif and Boldness governs the Ideas, so a
     Cohesion slider would only expose the old "tossed together" mode.

**App.** The Why line shows "Motif: centre-out run, primary red, on 8ths" before the Ideas; its tooltip gives the
motif's why and the contrasting moment. A picked section shows its variation next to its scheme tag, e.g.
"Drop 2 · 1:56–2:25 · Techno red / white · Motif escalated: full rig, 2× speed", in EN and JA. Batch generation passes
`recent_motifs`.

**Evidence** (`examples/blocks_eval.rs` cohesion metrics; 60-track set played as a set, Ideas Auto; before =
`cohesion 0`):

| club, median per track | before | after |
|---|---|---|
| movement families on the wedges (≥ 3 % of lit time) | 5 | 2 (the motif + its one contrasting moment; only the motif in 20 of 60 tracks) |
| pixel patterns | 3 | 1 |
| family changes per minute | 4.10 | 0.25 |
| repeated-section similarity (family mix + hue mix) | 0.60 | 0.75 |
| drop-to-drop similarity | 0.69 | 0.94 |
| dark fixtures (moderate energy) | 0.53 (0.54) | 0.54 (0.61) |
| generate, median / max | 0.44 / 1.82 ms | 0.44 / 1.74 ms |

Big room, chill, party and restraint move the same way: families 4–5 → 1–2, family changes per minute 2.2–4.5 →
0–0.36, drop similarity 0.62–0.74 → 0.88–0.94. "Human (feat. Echoes) [OYB Remix]" went from 5 families (alternate,
chase, pulse, run, wash) and 4.28 changes per minute to one motif, "centre-out run, primary red, on 8ths", with 0
changes per minute. Its repeated sections are 0.66 → 0.90 alike and its drops 0.82 → 0.94.

## 10. Variations: tweak without losing the show (`src/seeds.rs`)

- **One seed = one variation.**
  - `GenParams.seed` is the variation number. Each subsystem draws from its own stream, `seeds::stream(p, SALT)`:
    `LOOKS`, `PALETTE`, `MOTIF`, `IDEAS`, `SCHEMES` and `PIXELS`.
  - Changing one setting never reshuffles another subsystem's choices. The motif's scheme affinity is read from the
    scheme plan made before the ideas, so Boldness or an idea chip changes only the ideas, not the motif.
  - Salts for the other lighting agents are reserved: `SPATIAL` and `ACCENTS`.
  - Tests in `tests/seeds.rs`:
    - Strobe changed only: the same motif, schemes and ideas, and identical wedge and bar tracks. Only the strobe and
      accent overlay differs.
    - Boldness changed only: the same motif.
- **The show stores its settings** (`Show::params`: the `GenParams` as given, with its seed, locks and set memory).
- **Generate keeps a track's variation.** Opening Generate on a show pre-fills the sheet with that show's settings and
  number.
  - Generate keeps each track's own seed and the set memory it was made with, so only what changed differs.
  - **New variation** (dice, in the sheet and the track menu) rolls the seed.
  - The number can be typed, copied, and **locked**. A locked track keeps its number in batch regeneration and on New
    variation.
- **Locks** (`GenParams.locks`):
  - `motif`: the motif id. A new variation keeps the motif and re-rolls the rest.
  - `schemes`: the scheme of each section, kept when the section count matches.
  - `seed`: the app keeps the number.
  - The sheet shows Motif and Scheme as lock chips.
- **Undo:** Generate over existing shows registers with the app's undo manager. ⌘Z or the toast's Undo restores the
  previous show files.
- The timeline's Why line shows "Variation 48213".

## Sources

- [C1] "The Complexities of Color" (Cory Pattak), Chauvet Professional. https://chauvetprofessional.com/news/the-complexities-of-color/
- [C2] Chauvet Professional designer interview (Dave Quinn). https://chauvetprofessional.com/?p=41633
- [C3] "7 Most Common Lighting Mistakes DJs Make", BetopperDJ. https://betopperdj.com/blogs/news/the-7-most-common-lighting-mistakes-djs-make-and-how-to-fix-them-like-a-pro-ld
- [C4] "Pierre Claude: Lighting With Less", Chauvet Professional. https://chauvetprofessional.com/news/pierre-claude-lighting-with-less/
- [C5] "Color Talk with Ed Warren – Four Tet at Berlin's Velodrom", Chauvet Professional. https://www.chauvetprofessional.com/news/color-talk-with-ed-warren-four-tet-at-berlins-velodrom
- [C6] "Choosing and Using Colour", Theatrecrafts. https://theatrecrafts.com/pages/home/topics/lighting/choosing-and-using-colour/
- [C7] LEE 181 Congo Blue / Rosco E-Colour 181. https://usa.leefiltersdirect.com/products/181-congo-blue
- [C8] "White and coloured", ERCO. https://www.erco.com/en/guide/design-examples-indoor/white-and-coloured-4917
- [C9] Haze spatial texture guide, UKing. https://www.uking-online.com/blogs/stage-lighting-dmx-knowledge-hub/haze-spatial-texture-guide
- [C10] "Color Talk: Jonathan Rikner's Sculpted Amber", Chauvet. https://chauvetprofessional.com/news/color-talk-jonathan-rikners-sculpted-amber/
- [C11] "How to avoid blue clipping in low light shooting", Wolfcrow. https://wolfcrow.com/how-to-avoid-blue-clipping-in-low-light-shooting/
- [C12] "Why do red or blue LED stage lights make concert photos look soft or blown out?", Unique Photo. https://www.uniquephoto.com/community/qa/why-do-red-or-blue-led-stage-lights-make-concert-photos-look-soft-or-blown-out
- [C13] Creative Cow forum. https://creativecow.net/?p=788294
- [C14] "Seeing Colors: Cameras, LED Lighting, and Color Fidelity", Panasonic. https://connect.na.panasonic.com/blog/av/proav/seeing-colors-cameras-led-lighting-and-color-fidelity-in-video-production
- [C15] "SGM X-5 Strobes as Hard as Nails", Live-Production.tv. https://www.live-production.tv/news/products/sgm-x-5-strobes-hard-nails
- [C16] "NIN opts for GLP's LED hybrid strobe", LSi Online. https://lsionline.co.uk/news/nin-opts-for-glp-s-led-hybrid-strobe
- [C17] "Martin LED lights Rüfüs Du Sol", LSi Online. https://lsionline.com/martin-led-lights-rufus-du-sol
- [C18] "Colour Mixing Crossfades", On Stage Lighting. https://onstagelighting.co.uk/led-stage-lighting/colour-mixing-crossfades/
- [C19] "HSV & Color Spaces", Applied EE. https://applied-ee.github.io/embedded/docs/led-systems/color-management/hsv-and-color-spaces/
- [C21] "How Do I Create Great Lighting Effects With Color?", Learn Stage Lighting. https://www.learnstagelighting.com/blog/create-lighting-effects-color%2F
- [C22] Palmer, Schloss, Xu, Prado-León (2013), "Music–color associations are mediated by emotion", PNAS 110(22). https://pmc.ncbi.nlm.nih.gov/articles/PMC3670360
- [C23] Whiteford et al. (2018), i-Perception. https://journals.sagepub.com/doi/10.1177/2041669518808535
- [C25] "A Flash of Emotion: Psychological Effects of Club Lighting", Electronic Beats (search summary only). https://electronicbeats.net/investigating-the-psychological-effects-of-club-lighting
- [C26] FX Design commentary. https://www.fxdesign.co.uk/?p=186018
- [C27] Blue Room forum "Green light". https://www.blue-room.org.uk/topic/68240-green-light/
- [C28] Stage Supply guide. https://stagesupply.co.uk/?p=183124
- [C29] TPi #269. https://issuu.com/mondiale/docs/tpi269_digitallr/98
- [C30] US Army PHC, UV-A hazard alert. https://ph.health.mil/PHC%20Resource%20Library/HazardAlertforUltraviolet-AFlashlightsandBlackLightsUsedforInspections_FS_24-014-0815.pdf
- [C31] Chauvet UV Blacklight. https://chauvetprofessional.com/fixture/uv-blacklight/
- [C35] "Inside Justice's Hyperdrama Tour", ALIA. https://alia.com.au/inside-justices-hyperdrama-tour-custom-fabrication-design-philosophy
- [C40] Swan Lake lighting Q&A, New Adventures. https://new-adventures.net/behind-the-scenes/swan-lake/backstage/lighting

Not found, so nothing is claimed: published colour descriptions for Bicep, Eric Prydz HOLO, Fred again.. USB002,
Boiler Room, Cercle, Kraftwerk and Daft Punk. Their stills on the reference board are measured in §1.4.
