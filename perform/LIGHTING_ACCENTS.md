# Lighting: accent punctuation

Accent markers (the analysis layer's off-grid events: synth stabs, vocal shouts, hits, gaps; schema in
`ACCENTS.md` on the analysis branch) become light cues at their exact time. They are punctuation inside the
track's one motif, never a new idea per hit. Code: `lighting/src/accents/` (`data` adapter, `select` selection,
`fx` overlay effect, `gen` cue writer, `fixture` synthetic markers for tests). Edits elsewhere are marked
`// [accents]`.

## How it sits in the show

- One overlay effect, `Effect::Accent`, on up to three tracks pushed last (`layer: accent`). It mixes over the
  look underneath (emitted light blended, the look ducked a little) instead of replacing it, so the motif keeps
  playing under every ping. On pixel bars it is evaluated per segment.
- One accent colour per track: the scheme's accent role; if that does not stand apart from the main colour
  (distance and brightness), the contrast role; else white. Vocal pops are always white.
- Idea "Accent punctuation" (アクセントの句読点, id `accent_punct`, a foundation, not a signature idea). Auto picks
  it when the track has a signature group or at least two strong one-offs. It is a chip in Generate › Ideas
  (click to drop, + to add); there is no separate switch. Conflicts with Zoetrope, redundant with Note Lights.

## Grammar (kind → light)

| Accent | Light |
|---|---|
| Synth stab / signature sound, mid or low band | ping on one wedge pair in the accent colour; pair = centre for linear and edges-in motifs, outer for centre-out; the higher of two pitches takes the neighbouring pair |
| Synth stab / signature, high band (pixel bars on) | a 4-segment dash across all bars; height steps with pitch |
| Vocal shout / chop | white pop on the centre wedges (face light) |
| Orchestral / chord hit | outer wedges and bars hit in the contrast colour |
| Snare-roll final hit | the wedge row snaps once |
| Reverse swell | bars fill upwards over the lead-in, landing on the marker |
| Riser peak | the rig lifts over the lead-in, landing on the marker |
| Impact | full-rig hit, then black to the next beat |
| Sub drop | bars drain downwards |
| Bass drop-out | bars go out for its length |
| Silence gap | true blackout for the gap (60 ms to 2 bars) |
| Tape stop | the rig runs down to black |
| Glitch stutter | the look stutters (off in safe mode) |

Ping length follows `dur_ms`, held to 110–420 ms. Peak scales with strength. A signature group gets one
treatment, one place and one colour for the whole track; a second group (Boldness ≥ 0.6) takes the other place.

## Selection

1. Eligible: confidence ≥ 0.4 (group members ≥ 0.32), strength ≥ 0.15, inside a section that is not silent.
   Kinds the analysis layer rates weak (snare-roll end, riser peak, reverse swell, stutter, vocal chop) need
   confidence ≥ 0.7; a crash is lit like an impact with 0.6 of its confidence.
2. Moments the show already marks (drop hits, build strobes, holds, freezes) are left alone and use no budget.
3. Signature groups: ≥ 4 hits; score = √(count/48) · strength · confidence · (0.6 + 0.4 · off-beat share) · kind
   weight · 0.92^rank (the analysis layer ranks groups by summed confidence, "A" first). Top one, two at
   Boldness ≥ 0.6. A group with fewer than 3 hits left after the limits is dropped.
4. Density: per bar at most round((1.5 + 4.5·Boldness)·(0.4 + 0.6·section energy)), 1 to 8.
5. One-offs: score = strength · confidence · kind weight, ×1.5 at a section edge, ≥ 0.3; per section 1 + bars/8,
   two beats apart; an ungrouped mid-band stab is scaled by 1 − 0.6 · the section's vocal presence (without stems
   sung syllables pass as stabs); per track round((1 + 3·Boldness)·minutes), 2 to 24. Silence gaps (≤ 8) always.
6. Flash rate: any two flashes ≥ 125 ms apart (8 Hz). Photosensitive-safe (Generate › Advanced): ≥ 400 ms,
   half peak, slower attack, no stutter. Strongest wins.

Every marker ends up lit or with a reason (weak, outside, not signature, density, budget, marked, flash rate,
safe): `show.accents.marks`.

## Timing

Cue start = `show.from_ms(t_ms)`: the marker's own time, not the grid. The renderer runs on the deck's
latency-compensated position like every beat cue, so no extra lead is added (`accents.lead_ms`, default 0).
Kinds that land (swell, riser peak, roll end) end on `t_ms` and start `lead_ms` earlier.

## Data path

`GenParams.accents { mode: auto|on|off, safe, lead_ms, set? }`. Markers come inline (`set`) or from the sidecar
`<lighting dir>/accents/<track id>.json`. FFI (`pe_light_call`): `accents.put {track_id, accents}`, `accents.get`,
`accents.remove`, `accents.kinds`. Before generating, the Mac app (`LightAccentBridge.sync`, off the main thread)
asks the library core for the track's markers (`accents.get {uid}`, lazy: the first read analyses the track) and
stores them as the sidecar; a track without markers loses its sidecar. Drops come from the structure sections,
not from a marker kind. Without
markers the generator's output is unchanged.

## In the app

Lighting timeline: an Accents lane (ticks coloured by kind; lit ones full height, left-out ones short and dim).
Selecting a section shows its accent line above Why ("Accents: synth stab ×31 → pixel-bar dashes in amber");
the tooltip lists what was left out and why. The Idea chip's tooltip carries the track line.

## Proof

`cargo test -p perform_lighting --test accents` (exact time, density, flash gaps, safe mode, determinism,
< 5 ms). `cargo run -p perform_lighting --example accent_demo -- synth <dir>` writes a track with off-beat
stabs, its markers, the show and a timing report; `cells` prints bar segments at given times.
