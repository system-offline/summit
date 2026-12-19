# DIRECTION.md: how Summit films a light show

The Director's creative bible, revision 3 (the user's framing note of 2026-12-19, on top of the redirect of 2026-12-18).
Every rule here is implemented in `perform/video/director/` (crate `summit_director`) and written into each shot's
`why`. The file format is in `EDL.md`.

## 1. The brief, in the user's words

> "i want a realtime playing of song with synced lighting, panning around and showing the lighting and stage from
> different angles. No people in scene. We're flexing the lighting, not making some goofy 'oooh look at the peeeples'
> video"

and, after watching the first films:

> "I find generally the well-framed shots in front of the lighting work best - close ups and weird angles hardly ever
> work. Let's focus on good framing and impact. The effect of zooming in slowly during builds and cutting to a slighty
> further out view more towards the ground I think is really effective. Let's try for more things like that"

So the film is four things and nothing else:

1. **The song, in real time.** The whole track plays; the lights in every frame are the show at that instant of the
   audio. No slow motion, no time-lapse, no speed ramps. `show time = audio time`, always, and a test enforces it.
2. **An empty room.** No crowd, no DJ, no silhouettes, no hands. The rig and its light are the only subject.
3. **Framed from the front.** The camera stands in front of the rig, on or near its centre line, with a level horizon
   and a lens between 18 and 35 mm. The whole rig is in frame, or the clean middle of it. A test enforces it on every
   frame of every shot.
4. **Impact from the music.** A slow push-in through each build, released on the drop by a hard cut back out to a wider
   frame near the floor; pull-backs in breakdowns; trucks, cranes and locked-off wides in between, cut on the phrase.

What revision 3 removed: every close-up (`macro_lens`, `rack_focus`, `fixture_push`), every odd angle (`top_down`,
`side_profile`, `beam_row`, `bar_track`, `drone_flyover`, the 25°–65° `orbit_arc`, the floor-level sideways
`low_beam` and its dutch tilt), targeted shots that framed one fixture, and shallow depth of field. Measured over the
51 analysed tracks, Showcase full cuts went from 26 % of screen time in a front-on frame of the whole rig (54 % odd
angles, 6 % close-ups) to 72 % (plus 28 % the middle of the rig from the front; no close-ups, no odd angles). The audit
is `cargo run --release -p summit_director --example audit`.

What revision 2 removed: the crowd and every crowd shot, handheld shake, whip pans, flash-to-white, the dutch-angle
drop shot, the hang before the drop, the hyperlapse, one-beat cutting in builds, the Festival / Club / Hype styles, and
titles by default.

## 2. Reference

The closest film to this brief is **Justice's *IRIS: A Space Opera*** (2019): the tour's light show filmed in an empty
space with no audience, so the production is the only subject
([Dancing Astronaut](https://dancingastronaut.com/2019/02/justice-prep-premiere-new-live-film-iris-space-opera-sxsw/),
[entertainment.ie](https://entertainment.ie/movies/movie-reviews/iris-a-space-opera-by-justice-417541)). What we take
from it (a craft observation, not a citation): slow motion-control moves, long holds, symmetry on the centre line, and
cuts that wait for the music.

The look itself (palettes, haze, contrast) follows the reference board at `~/summit/data/lighting-refs/`. The Director
sets three dials (haze, exposure, wet floor); the Cinematographer owns how they render.

## 3. Shot vocabulary

Ten shots (`director/src/shots.rs`), all from the audience side. Distances are for MAIN (rig 9 m wide; wedges at z = 2,
bars at z = 0.5; room 18 × 19.2 × 4.8 m); "back" is the distance from the middle of the rig. Every shot is f/4, level,
and built from the stage geometry, so a wider or narrower rig is framed the same way. No shot shakes.

| Shot | Lens | Camera | What it does | Used for |
|---|---|---|---|---|
| `wide_hold` | 24 mm | 1.5 m high, 8.6 m back | The whole rig, dead centre: locked off when it is quiet, the slowest creep in when it is not | Openings, intros, breaks, the reference frame |
| `push_in` | 24 → 30 mm | 1.5 m, 8.6 → 5.4 m back | Dolly and zoom together down the centre line, already moving on its first frame and a little faster on its last | **The bars before every drop** |
| `low_wide` | 20 mm | 0.45 m, 6.9 m back | Back out and down: the whole rig from near the floor, looking up 15°. Locked off for the first half, then a slow drift in | **Every drop** |
| `floor_wide` | 18 mm | 0.22 m, 6.1 m back | The same, lower and wider: the lowest, widest frame of the film | **The biggest drop of the track** |
| `truck` | 24 mm | 1.3 m, 8.2 m back | A lateral truck across the front at constant speed, ±2 to 2.4 m; the view follows a third of the way, so the rig slides through the frame and the two rows shear | Drops, choruses, verses: the loud parts |
| `pull_back` | 30 → 24 mm | 1.4 m, 5.2 → 9 m back | Slowly back from the middle of the rig to the wide | **Breakdowns; the last shot of every film** |
| `crane_down` | 24 mm | 2.9 → 0.7 m, 8.4 m back | Down the centre line to under the beams | Intros, breaks, the start of a build |
| `crane_up` | 24 mm | 0.6 → 2.9 m, 8 m back | Up the centre line until the floor (and the light on it) opens out | Drops, choruses, outros |
| `centre` | 35 mm | 1.1 m, 6.7 m back | The middle three quarters of the rig (six of ten wedges), symmetric | A size change between two wides |
| `low_centre` | 28 mm | 0.35 m, 5.3 m back | The same from near the floor, looking up, rising half a metre | Drops, verses |

**Framing rules** (a test checks them on nine frames of every shot): camera in front of the rig and within 20° of its
centre line; looking within 12° of straight upstage; horizon level (roll is always 0); between 0.15 and 3 m high; 18 to
35 mm; at least 60 % of the rig's width in frame. A wide shot holds every fixture; a medium shot is on the centre line.
On the two tighter shots the floor under the front row is placed four fifths of the way down the frame, so the fixtures
stay in and what a tighter lens crops is the top of the beams.

Tried and dropped after looking at frames: a half-rig shot from straight in front (the rig repeats, so it reads as
`centre` without the symmetry) and a three-quarter wide 24° off the centre line (the one off-axis frame; next to the
frontal wides it only looked skewed).

## 4. Edit grammar

### 4.1 The impact: push in, cut back out

The films are built around the track's **impact points**: its drops, or its choruses when it has no drops.

- **The push-in.** The bars before an impact are one `push_in`. Through a build it runs as long as the build, in a
  power-of-two number of bars, up to the style's limit (Showcase 22 s, Minimal 32 s); without a build, or with one too
  short to read (under 6 s), it is the last phrase before the impact, whatever section that is. Travel is capped at
  0.4 m/s, so a short push covers less ground instead of rushing. It is still moving when the impact lands.
- **The cut back out.** The impact is a **hard cut on the downbeat** to `low_wide`: wider than where the push ended,
  further back, near the floor, looking up into the whole rig. It holds, locked off, for the first half of the shot and
  then drifts in. Never a dissolve.
- **The biggest drop** (ranked by loudness, brightness and the step up, as the highlight picker does) gets `floor_wide`.
- In a highlight cut the segment starts a quarter of its length before the drop, so every highlight opens on the push.

### 4.2 Where the other cuts go

- **Every cut is on a bar line.** No exceptions; a test enforces it.
- **Long takes, cut on the phrase.** Shot length in bars, before the style's pace: break 16, drop and chorus 4,
  everything else 8. It is halved until it fits the longest hold for the section's energy, and doubled until it reaches
  the style's shortest shot (Showcase 6 s, Minimal 10 s). Measured over the 51 analysed tracks: a median shot of 7.9 s
  in Showcase and 15 s in Minimal.
- **Quiet parts dissolve.** A cut becomes a one-bar dissolve when both shots are below energy 0.45, or when it enters a
  break, bridge or outro. Minimal dissolves everywhere except into an impact.
- The film fades in over a bar and fades out over the last two.

### 4.3 The shape of a section

- **Intro:** `wide_hold` (the opening shot, locked off or barely creeping), then a crane down.
- **Verse / groove:** trucks across the front, the centre, cranes, a held wide.
- **Build:** before its push-in starts, calm frames: a held wide, a crane down, the centre.
- **Drop:** `low_wide` or `floor_wide`, then trucks, a crane up, the low centre, in four-bar shots.
- **Break / bridge:** opens on a `pull_back`; the longest takes; held wides and slow cranes.
- **Outro:** wide and calm; the last shot is the `pull_back`, and the fade.

### 4.4 Camera movement

- **Smooth, always.** Pushes and pulls creep (at most 0.4 m/s); cranes and held frames ease in and out on a sine; the
  truck and the push-in run through the cut at speed, so the cut lands on a moving frame. No shake, no beat pulse.
- **Locked to the music.** A move starts and ends on bar lines, and its timing keys sit on beats. The drop's frame is
  still for exactly the first half of its shot (two bars of four).
- **Motion follows energy.** Travel is `0.35 + 0.9 × energy × style.motion` of each shot's full move; trucks are
  weighted `0.5 + energy`, held wides `1.4 − 0.8 × energy`. A quiet intro is locked off; a drop travels.
- **Speed limits** (EDL.md): dolly 3 m/s, crane 2.5; the view turns at most 90°/s. No shot in the vocabulary exceeds
  1 m/s.

### 4.5 Exposure follows the show

A dim passage of the show would film as a near-black frame. Each shot measures the rig's mean brightness over its own
time range (0 to 1) and asks for an exposure lift in its `look`: nothing from 0.3 up, rising linearly to **+1.2 stops** as
the show gets dimmer, in steps of 0.05. A blackout (below 0.01) gets no lift, so black stays black. The lift is a
per-shot constant; quiet parts dissolve, and the renderer blends the look across the dissolve. The ceiling
(`MAX_EXPOSURE_LIFT` in `engine.rs`) is the number to agree with the Cinematographer.

### 4.6 Continuity rules (enforced, and tested)

- **Never point the camera at nothing.** A candidate is rejected if, while lights are on, some of them are in frame in
  fewer than 60 % of the sampled moments (a centre shot while only the ends of the rig are lit, say).
- **Every cut changes the frame.** With every camera in front of the rig the 30° rule of revision 2 cannot hold. What
  replaces it: across a cut the image size changes by 1.3×, or the view direction by 11° (a low frame looking up
  against an eye-level one). Two wides that differ only by a sideways shift never meet at a cut: seen in a rendered
  film, a truck's last frame against the push-in's first read as a jump. The same shot never follows itself. The shot
  before a push-in is also checked against the push's first frame. Where the music makes the cut a dissolve, two like
  frames are soft rather than a jump, so there the rule only weighs against a candidate (×0.3) instead of ruling it out.
- **The 180° rule** holds by construction: no camera is ever behind the rig (tested).
- **Variety.** The last shot's type is all but excluded; the four before it are penalised less and less. Across the film
  the vocabulary is evened out: a shot used less than the others so far is favoured, and no type the director is free
  to choose may take more than a third of the film.
- If no candidate passes, the cut rule is relaxed and the EDL's `notes` say at which shot. On the 51 analysed tracks,
  in both styles and all three lengths, none needed it.

### 4.7 How a shot is chosen

The push-ins, the impacts, the opening and the final shot are placed by the grammar. For every other slot each shot is
built (the truck both ways) and scored:

`grammar weight (section) × style taste × energy fit × (0.7 + light in frame ÷ best candidate's) × novelty × balance × seeded jitter (±15 %)`

`balance = ((1 + mean uses per type) ÷ (1 + this type's uses))^1.5`, and ×0.02 once a type would pass a third of the
film. A shot the section's grammar leaves out keeps a last-resort weight of 0.03, so a cut can always be made to read.

"Light in frame" samples the show nine times across the shot with the lighting renderer's own evaluator, projects each
fixture's lens and three points along its beam through the shot's camera, and sums brightness × how large it reads. The
result is stored on the shot (`score.interest`, `coverage`, `lit_seen`). The seed changes which shots are chosen and
which way the trucks run; it never moves a cut.

## 5. Styles

| | Showcase (default) | Minimal |
|---|---|---|
| Idea | The rig from the front, on the move | The same framing, mostly locked off |
| Shot length × | 1 | 2 |
| Shortest shot aimed for | 6 s | 10 s |
| Longest hold, quiet → loud | 28 → 13 s | 48 → 22 s |
| Longest push-in | 22 s | 32 s |
| Camera travel × | 1.0 | 0.45 |
| Favours | everything equally | held wides, pull-backs, cranes; half as many trucks |
| Transitions | cuts; dissolves in quiet parts | dissolves, except into an impact |
| Look (haze, wet floor) | 1.0, 0.6 | 0.7, 0.85 |

Both styles use the same vocabulary and the same push-in and cut back out. The ids (`showcase`, `minimal`) are
unchanged from revision 2: finished films' sidecars carry them.

## 6. Lengths and titles

- **Full track** is the default: program time equals track time.
- **Highlight (30 or 60 s)**, optional: still real time, just less of the track. The picker (`director/src/highlight.rs`)
  ranks the drops by how loud and bright their first four bars are and how big the step up is, takes the best one (two
  from 45 s), and keeps a quarter of the time before it and the rest after. Every boundary is a bar line; a splice
  between two pieces dips to black.
- **Titles are off by default.** With `overlays: true` the film gets a title card, one or two lower thirds ("10 wedge
  uplighters · 5 LED bars", built from the venue) and an end card. No other text ever appears.

## 7. What the Director asks of the renderer

See `EDL.md` section 6. In short: an empty room (no crowd, no DJ), haze that makes the beams read whole from near the
floor, and a floor that takes the light, since the floor is in every frame.
