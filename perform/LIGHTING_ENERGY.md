# Lighting: energy levels

`perform/lighting/src/energy/` · tag `[energy]` · tests `lighting/tests/energy.rs` · measure
`cargo run --release -p perform_lighting --example energy_measure -- <analysis dir>`

One control for the whole mix: **Off / Low / High** (Lighting page, top left). Off is lighting off: nothing
runs. High is the show as it has always been generated. Low is the same show turned down, for earlier in
the night: same colours, same motif, same structure, less of everything that reads as energy. Every
generated show has both; the level applies to every deck and whatever is playing, and a change crossfades
over two beats.

## What "energy" is on a rig

What makes a rig read as high energy, in the order the eye takes it:

1. **Hits**: strobes, white flashes, blackouts followed by full. Sudden change is the strongest signal there
   is; one white flash reads as "peak" even on a dim rig.
2. **Level and ceiling**: how bright, and how far the peaks stand above the average.
3. **Speed**: how fast things travel and how often they change.
4. **Contrast in space**: a single head on a black stage is sharper than the same head over a wash.
5. **Density**: how many things happen at once (pixel patterns, accents, fills).

Scaling the DMX output only touches the second. A strobe at 40 % is still a strobe, and a ⅛-beat chase at
40 % is still frantic. So Low is made in the generator, from the same plan.

## One plan, two emissions

`generate_with(analysis, params)` plans a show first: colour scheme per section, the motif and each
section's variation of it, the motion kit, the ideas. All of that comes from the parameters **as given**.
`GenParams.energy` (High by default; never written for High) does not enter the plan. It selects the
`energy::Energy` profile the plan is **emitted** with:

- `Energy::HIGH` is the identity (every factor 1, every switch on). The High show is byte-identical to the
  show before levels existed: 1 560 shows (51 real tracks and the synthetic story track × 5 styles × 3
  seeds × Ideas auto / manual) fingerprinted on main and on this branch, no difference; the story track's
  30 are pinned in `tests/energy.rs::high_is_the_show_as_it_was`.
- `Energy::LOW` is the Low profile below.

Generation makes both in one job (`jobs.rs`: `generate` then `energy::store::generate_low`, the same
analysis and parameter string). The Low costs about half a millisecond a track.

## The Low profile (`Energy::LOW`)

| part | High | Low | why |
|---|---|---|---|
| section levels (`level`) | × 1 | × 0.6 | the room should still be lit; under about half, the dim sections of a show disappear on LED fixtures |
| ceiling | 1.0 | 0.6 | no cue above it, whatever wrote it |
| strobe (`strobe`) | as set | none | drop hits, build ramps, impact flashes, strobes on patterns, stutter gates |
| white punctuation (`white`) | × 1 | × 0.45 | short white cues read as hits at any level; a white *scheme* is left alone (it is the theme) |
| builds (`build`) | Build effect: chase 1 → ⅛, strobe ramp, wash towards white | none of it: the motif's own swell (level and width rising through the build) | a build still builds; it does not wind up |
| drop (`hits`, `bloom`) | black beat, white strobe hit | no black beat, no hit: the drop's first cue starts at 55 % and swells to its level over 2 beats | a lift in level and colour, never dark, never a flash |
| phrase-end fills (`fills`) | the motif doubled on the last bar | none | fills are density |
| moving phrases (`motion_share`) | 30–95 % by Movement | × 0.55 | the rest play the motif's own look |
| periods (`period`) | as written | × 2 | chase steps, pulses, a move's cycle: half speed, same grid |
| the motif's step | down to ¼ beat, doubled in later drops | never faster than the beat | escalation is energy |
| peaks (`calm_peaks`) | the kit's drop move, doubled in later drops | the kit's groove move (then calm, then drop), never doubled; builds play the calm move, no roll | the kit is the same four moves; Low reaches for the quiet end of it |
| stage used by a move (`spread`) | all | × 0.8 | narrower around the centre |
| level under a move (`floor`) | 0.06–0.16 | + 0.12 | a head over a wash is softer than a head on black |
| pulse depth (`depth`) | as written | × 0.55 | pulses breathe instead of punching |
| colour cuts (`min_fade`) | hard or 15 % | cross-fade ≥ 60 % of a step | |
| fades (`fade`) | as written | × 1.5 | |
| pixel patterns (`pixels`) | amount / variety by style | × 0.5 each, density × 0.7 | fewer patterns, less in each |
| accents (`accents_kept`, `accent_peak`) | all, full | the strongest 40 %, peak × 0.55, photosensitive-safe shaping (soft attack, ≤ 2.5 a second, no stutter) | structural accents (silence gaps, tape stops, swells) are always kept: they are the music's |
| blocks | as picked | zoetrope flashes and freeze frames off; a compression's brightening off; data scroll / physics body / drift at × 0.6 over a floor | hits by nature; the batch-2 blocks write their own levels |

Phrases are cut at the same bars as High, so a colour change falls on the same beat in both and a switch mid-song never changes the colour on stage.

Unchanged, always: the colour scheme and palette of every section, the motif (family, shape, colours), the
section plan and its timing, the motion kit, the lanes, dropsync / buildsync alignment (the Low carries its
High's sync record).

Where it happens:

- `generate.rs`: master level, strobe amount, build drama, the black hold, fills and every
  quantised period go through the profile (`× 1` at High). After the plan is emitted, the later passes
  (blocks, pixels, accents, scheme finish) get `Energy::late_params`: the same parameters turned down.
- `motion/gen.rs` (`Director`): share of moving phrases, cycle length, which move of the kit a peak and a
  build play, spread, floor.
- `energy/soften.rs`: `breath` (the drop's swell) and `apply`, the last step: whatever a pass still wrote
  that the profile forbids is removed or tamed at cue level (strobes, hits, white flashes, hard cuts, pulse
  depth, accent count, the ceiling).

### A Low without the analysis: `soften::derive`

User-edited shows, SoundSwitch imports, autoloops, and shows whose analysis is gone can't be re-emitted.
`derive(high)` makes their Low from the High's cues alone: the same cue-level pass plus the levels and
periods, Build cues and black holds removed, moves slowed. It is always aligned with the show it came from
(it *is* that show), so it is also the fallback whenever a generated Low does not line up with its High.

## The measure

`energy::measure::measure(show)` renders a show on the MAIN-shaped rig (10 wedges, 5 bars) at 16 samples a
beat. On the 51 tracks analysed in the app (club preset, Ideas auto):

| | High | Low (generated) | Low (derived) |
|---|---|---|---|
| mean level | 0.184 | 0.116 | 0.110 |
| peak rig level | 0.77 | 0.36 | 0.36 |
| 95th percentile | 0.50 | 0.32 | 0.29 |
| mean in drops / elsewhere | 0.328 / 0.113 | 0.209 / 0.067 | 0.203 / 0.062 |
| flashes a minute (rig level up ≥ 0.25 within ⅛ beat) | 4.8 | 0.1 | 0.1 |
| strobing (s a track) | 4.9 | 0.0 | 0.0 |
| travel (rig widths a beat) | 0.182 | 0.049 | 0.060 |
| activity (level change per fixture per beat) | 0.579 | 0.116 | 0.141 |

Same scheme, motif and sections in 51 of 51; the lowest per-section colour match (cosine of the mean
colour, High vs Low) is 0.79. A drop is still three times the rest. `tests/energy.rs` holds each of these
relations on the story track (generated and derived, four styles, several seeds).

## Storage

- `shows/<id>.json` is the High show, exactly as before. Every reader, the timeline editor, versions, undo,
  the sync check and show videos see what they always saw.
- `shows-low/<id>.json` is its Low, with `energy: {level: "low", of: <fingerprint of the High>}`.
- `energy::store::low_for(high)` finds the Low of the show in hand:
  1. the stored Low, if its stamp is this High's fingerprint and its sections line up → **stored**;
  2. else, for a machine-made show with a cached analysis: if today's generator makes this very High
     again from that analysis and the High's own parameters (`show.params`), the Low is generated from
     the same and stored → **generated**. (A show from an older build has another plan: regenerating
     would give the Low of a different show. The 724 shows saved before release 20 are in this case.)
  3. else softened from the High's cues → **derived**. Generate the track again to get a stored pair.

So nothing has to keep the two files in step: a new variation, a lock, an undo, a restored version, a
regenerated section, an edit or a show from before levels existed all end at "the stored Low is not this
show's" and the right one is made the first time it is needed. Removing a show removes its Low.

## Playing it

The decks hold their shows as loaded (the High): every way a show reaches a deck (the app, the timeline
editor, Pro DJ Link) is unchanged. `energy::live::EnergyLive` sits behind each deck's evaluation in the
renderer (two hook lines in `render.rs`, one method pair in `pixels/render.rs`):

- at High it compares one pointer per deck and returns;
- at Low it evaluates the deck's Low and blends the deck's fixture looks and pixel cells towards it by the
  deck's mix (0 = High … 1 = Low);
- a change of level moves every deck's mix over **2 beats** of its own tempo: a crossfade of the two
  variants (intensity-weighted colour, like the deck mix), so there is no jump and no dark frame
  (`tests/energy.rs::a_change_of_level_crossfades_and_never_jumps_or_goes_dark`: every fixture and cell
  stays between its High and its Low);
- a deck's Low is found on a short-lived worker thread (`low_for` reads files); until it arrives the deck
  is dimmed towards the Low's level by the same mix, so the change is smooth either way;
- a newly loaded track, or a deck coming back into the mix, starts at the level (nothing to fade from);
- decks without a show: the autoloop is softened the same way (`derive`).

The mix weighting, follow modes, live overrides, master and blackout come after, unchanged.

Cost: at High, nothing. At Low a contributing deck is evaluated twice (its High, then its Low); the High
pass could be skipped at mix 1 by moving the hook in front of the evaluation, left out to keep the
renderer change to added lines. Off: `pe_light_disable`, nothing exists.

## FFI and app

- `pe_light_command {"type":"energy","level":"high"|"low"}` (kept while off, applied on enable).
- `pe_light_call`: `energy.status` → `{level, decks: [{mix, source}]}`; `energy.low {track_id}` → the Low
  show (for a show video of it); `energy.measure {track_id}` → the measure of both.
- Swift: `Lighting.setEnergy`, `energyStatus()`, `lowShowJSON(trackId:)` (`PerformEngine/LightingEnergy.swift`);
  the control and its model in `Summit/Lighting/LightEnergy.swift`. The level is remembered
  (`light.energy`); lighting itself still starts off at launch, and whatever turns it on (the control, a
  restored session) plays the remembered level.
- Show videos render the High (the show file). `Summit --video-make <low show.json> …` renders a Low.

## Not done

- The level lives on the Lighting page only (by request); nothing on Perform yet.
- Build movement (pan / tilt of moving heads) follows the High's Build cues at either level; MAIN has no movers.
- The timeline shows the High; the Low has no timeline of its own (its lanes and sections are the High's).
