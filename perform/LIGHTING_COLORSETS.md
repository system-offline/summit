# Lighting: colour sets (a colour theme for the night)

`perform/lighting/src/colorsets/` · tag `[colorsets]` · tests `lighting/tests/colorsets.rs` · measure
`cargo run --release -p perform_lighting --example colorsets_measure -- <analysis dir> [<shows dir>]` ·
UI `mac/Sources/Summit/Lighting/LightColorSets.swift` · FFI `perform/ffi/src/lighting_colorsets.rs`

The user asked for a global colour theme for the night: "30 minutes predominantly green, then blue, then red".
Other colours are still allowed, but only a few: green, lime, cyan, white; then blue, cyan, purple, white,
lavender; then red, orange, gold and another red. Those three together make one set. While playing, you choose
the set and then pick one of its themes. It should cost about nothing next to Energy Low / High, and nothing at
run time.

Names: "venue" already means the fixture rig in Summit (`venue.rs`, "Venue MAIN"), so the user-facing names are
**Colour set** (e.g. "Saturday club") and **Theme** (e.g. "Green"). In code they are `ColorSet` and `ColorTheme`.

## Using it

- **Lighting toolbar**, next to Energy: `Colours [Saturday club ▾] [Green] [Blue] [Red]`. The menu has
  *None: each show's own colours*, then your sets, then *Edit colour sets…*. Click a chip and every deck
  crossfades to that theme over two bars. Shortcuts ⌥⌘1 to ⌥⌘6 pick the themes by position (Controls menu).
  ⌘1 to ⌘9 are the screens, and plain 1 to 4 are the visualiser's cameras, so these don't collide. The control's
  tooltip says, per deck, where its variant came from. Energy is on the Lighting page only, so this control is too.
- **Generate sheet** has a `Colour set: [None ▾]` row, so "Generate with Saturday club" reads as written. The
  show is also made in each of the set's themes. Bulk generation and the listening pass (release 23) carry it,
  because it is a generation parameter (`GenParams.colorset`). A track's stored parameters keep its set.
- **Editor** (*Edit colour sets…*): an in-place panel. Esc, a click outside, or Done closes it. You can create,
  rename and delete sets and themes (up to 6 themes, each with up to 6 colours). Colours are set with a colour
  well. Right-click a colour to move it earlier or later, or to remove it. Each theme row previews how the rig
  makes its colours: wedges (the recipe as it looks) and bars (RGB). Its tooltip gives the channel values. "+
  white" means strobes and hits still flash white. ⌘Z and ⇧⌘Z undo and redo. The footer shows the disk used by
  variants.
- **Timeline "why" line**: the theme's chips and name. The tooltip says whether this track's variant was
  generated with the show or recoloured from the show's own colours.

## What a theme does to a show

A theme is an ordered list of sRGB colours. The first leads (the room colour), the second is the contrast, and the
rest are accents. White is always allowed as punctuation (strobes, hits), even if the theme doesn't list it. A
white listed in the theme becomes the punctuation colour, so a warm white makes warm strobes.

Every colour becomes an **ink**: the recipe per fixture type, with the scheme library's rules
(`schemes::Swatch`). A colour within 20 RGB units of a library swatch uses that swatch's hand-made recipe.
Otherwise the rules are worked out: the amber die for orange to gold (an RGB orange is thin and greenish on
LEDs), UV under violets and purples, and the white die for whites and for the white part of tints (lavender,
mint). Bars use the colour's RGB.

### Generated variants (the plan, emitted in the theme's colours)

`GenParams.theme` (set only on a variant, never by the app) changes nothing in the plan: sections, scheme choice,
motif, ideas, cue times and levels are all the same. It only changes how `SchemePlan::finish` realises colours.
The planner's roles map onto the theme:

| planner role | theme colour |
|---|---|
| base (the room colour) | the first, in every section |
| contrast | the second colour; in sections the planner gave the track's drop scheme, the third (one colour along) |
| accent | the third; a monochrome scheme's accent (a shade of its base) stays the first |
| punctuation, whites | the theme's white |

So a theme is predominantly its first colour (the test checks that it leads on every style). The music still
decides where the second and third colours come in: drops change colour as before, just within the theme. After
the realisation, `colorsets::lock` maps anything a pass wrote outside the roles into the theme by hue family
(blocks' own colours, rainbows, pixel patterns without colours). The Low variant is the same plan emitted with
`Energy::LOW` and the theme, in the same way as today's Low.

### Derived variants (any show, no analysis)

Edited shows, SoundSwitch imports, autoloops, shows made before colour sets, and shows whose analysis is gone are
all handled by `colorsets::derive`. It ranks the show's hue families by how much light they make (level ×
duration). The most used family becomes the theme's first colour, the next its second, and so on. Families past
the theme's count take the nearest theme hue after the same rotation. Whites go to the theme's white, black stays
black, and the brightness of each colour is kept. Effects with their own colours are recoloured too: chases,
moves, builds, sweeps, blocks and pixels (pixel bars get the bar recipe). A rainbow becomes a chase through the
theme's hues. Timing, levels, strobes and structure are untouched. The Low of a derived variant is
`soften::derive` of it.

## Storage

- `colorsets.json` in the lighting data folder holds the sets. If the file is missing, the example set
  ("Example: green / blue / red", the user's three themes) is used until you save. Deleting the example sticks.
- `shows-themes/<theme key>/<id>.json.gz` and `<id>.low.json.gz` hold the variant pair, gzipped. The key is a hash
  of the theme's **colours**, so renaming a theme keeps its variants and changing a colour makes new ones.
  Each variant is stamped `theme: {set, theme, key, of: <fingerprint of the show>, derived}`.
- `store::variants_for(show, set, theme)` follows `energy::store::low_for`:
  1. a stored pair whose stamp is this show's fingerprint (and that lines up) → **stored**;
  2. otherwise, for a machine-made show with a cached analysis that today's generator reproduces exactly from the
     show's own parameters: generate the pair and store it → **generated**;
  3. otherwise derive from the show's cues and store it → **derived**.
  
  An edit, an undo, a new variation or a restored version all end up at "the stored variant is not this show's",
  and the right one is made the first time it is needed. One pair is kept per track and theme. Removing a show
  removes its variants.
- A themed show's own Low is found by `energy::store::low_for(themed)` (stored with it, otherwise softened). It
  never touches `shows-low/`, the show's own Low.

## Playing it (zero per-frame cost)

`colorsets::live::ThemeLive` sits **in front of** each deck's evaluation in the renderer (`render.rs` pass 2).
`pick` returns the deck's prepared variant for the active theme, and the deck then evaluates that one show, as it
always did. There is no per-frame colour mapping anywhere.

- **No colour set:** `pick` checks one `Option` and one length, then returns. Everything is byte-identical to before
  (`tests/colorsets.rs::no_colour_set_changes_nothing`, the energy goldens, and the renderer returning exactly the
  plain frames after a set is switched off).
- **Variants** are made on a short-lived worker thread (file read about 1 ms; derive under 1 ms), for **every
  loaded deck**, playing or not, so a deck you are about to bring in already has its variant. Until a variant
  arrives the deck keeps playing what it had.
- **A change of theme** keeps the old variant until the new one arrives, then `ThemeLive::fade` blends the old one
  out over **8 beats (2 bars)** of the deck's tempo. This is intensity-weighted, like the energy crossfade, and
  costs one extra evaluation per deck during those two bars only. The light never goes dark and every fixture
  stays between the two variants (`a_change_of_theme_crossfades_over_two_bars_and_never_goes_dark`). At Low the
  old variant's Low fades out.
- **Energy** gets each variant's own Low with it (`EnergyLive::provide`), so Low and High switch within the theme
  without a file lookup.
- **Autoloops** (decks without a show) are derived in the theme the same way.
- A newly loaded track starts in the theme (there is nothing to fade from).

## Cost (measured, `colorsets_measure`, 107 cached analyses, club preset, the example set)

| | per track |
|---|---|
| analysis + show (the job as before) | ~0.43 s (analysis dominates; generating High + Low takes 0.6 ms) |
| **a theme (High + Low variant), generated** | **0.8 ms** (≈ 0.2 % of the job) |
| a theme on disk (gzip, generated) | 16 KB (60 KB as plain JSON) |
| a theme derived from a saved show (174 shows, mostly SoundSwitch imports) | 0.2 ms, 91 KB gzip |
| colours outside their theme | 0 of 321 generated variants, 0 of 174 derived |

With three themes, a library of 735 shows costs about 35 MB generated, or up to about 200 MB if every
SoundSwitch import is derived (only the ones that play are).

## FFI and app

- `pe_light_command {"type":"colorset","set":"<id>"|"","theme":"<id>"}` sets the night's theme. It is accepted
  while lighting is off and applied on enable. The app remembers it in `light.colorset` / `light.colortheme`.
- `pe_light_call`: `colorsets.list` → `{sets, active, disk}`; `colorsets.save {sets}` → `{sets}` (ids filled
  in); `colorsets.realise {colors}` → per colour the wedge / bar recipe and how each looks;
  `colorsets.status` → per deck `{source, fade}`; `colorsets.variant {track_id, set, theme, show?}` →
  `{source, why, outside, show?}`.
- Swift: `Lighting.setColorSet`, `colorSets()`, `saveColorSets`, `colorInks`, `colorSetStatus`, `colorVariant`
  (`PerformEngine/LightingColorSets.swift`).
- The generation job reports `stage: "themes"` while it makes the variants ("Making the colour set's themes…"),
  and `themes: n` when done.

## Pitfalls

- **"Venue" was taken**, so the feature is called *colour set*.
- **The live Scheme override** (`OverrideKind::Scheme`, the Scheme pad) still recolours per frame on top of
  whatever plays, including a theme. That is a performance effect; colour sets are the precomputed path.
- **Disk:** a derived variant of a large SoundSwitch import is about 90 KB (gzip). Variants of a theme whose colours
  were changed are left behind under the old key until removed by hand; the editor shows the total.
- **One variant pair per track and theme.** After an edit and then an undo, the generated variant is made again
  (≈ 1 ms with the analysis cached), or derived if there is no analysis.
- **Old shows (made before release 20 or with another generator build) are derived, not generated**, because
  today's generator would make a different show from their analysis. They still play in the theme.
- **Hue families:** a show whose two most used colours are the same family (red and crimson) maps both to the
  theme's first colour. That is by design: it keeps the theme "predominantly" its first colour.
- **The show video** renders the show as saved. Render a themed one from `colorsets.variant {show: true}`.
