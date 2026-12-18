# DIRECTION.md: how Summit films a light show

The Director's creative bible, revision 2 (after the user's redirect on 2026-12-18). Every rule here is implemented in
`perform/video/director/` (crate `summit_director`) and written into each shot's `why`. The file format is in `EDL.md`.

## 1. The brief, in the user's words

> "i want a realtime playing of song with synced lighting, panning around and showing the lighting and stage from
> different angles. No people in scene. We're flexing the lighting, not making some goofy 'oooh look at the peeeples'
> video"

So the film is three things and nothing else:

1. **The song, in real time.** The whole track plays; the lights in every frame are the show at that instant of the
   audio. No slow motion, no time-lapse, no speed ramps. `show time = audio time`, always, and a test enforces it.
2. **An empty room.** No crowd, no DJ, no silhouettes, no hands. The rig and its light are the only subject. The camera
   may go anywhere in the room, including the floor in front of the stage.
3. **A camera that shows off the lighting.** It moves slowly and smoothly from one good angle to the next, and it is
   always looking at where the light is.

What was removed from revision 1: the crowd and every crowd shot (`crowd_pov`, `silhouette`), handheld shake, whip pans,
flash-to-white, the dutch-angle drop shot, the hang before the drop, the hyperlapse, one-beat cutting in builds, the
Festival / Club / Hype styles, and titles by default.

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

Fifteen shots (`director/src/shots.rs`). Each is a function of the stage geometry and of where the light is during the
shot. Distances are for MAIN (rig 9 m wide; wedges at z = 2, bars at z = 0.5; room 18 × 19.2 × 4.8 m). No shot shakes.

| Shot | Rig | Lens | What the camera does | Used for |
|---|---|---|---|---|
| `wide_establishing` | static / dolly | 24 mm f/4 | The whole stage from the floor, eye height; a slow creep, or locked off when it is quiet | Intros, outros, the reference frame |
| `hero_wide` | dolly | 18 mm f/4 | The widest frame, low (1 m) and dead centre, easing in | **The first shot of every drop** |
| `crane_rise` | crane | 24→28 mm | From 45 cm off the floor up to 4 m, tilting down over the rig | Openings, breaks, drops |
| `dolly_push` | dolly | 28→35 mm | Slow push-in down the centre line | The start of a build |
| `orbit_arc` | orbit | 32 mm f/2.8 | 25°–65° arc around the rig at 8 m, rising; the beams slide against each other | Everywhere; the workhorse |
| `low_beam` | dolly | 18 mm f/2.8 | 22 cm off the floor, tracking sideways, looking up through the beams | Builds, drops, choruses |
| `top_down` | drone | 14 mm f/4 | From the ceiling: the pattern of the rig and its light on the floor, slowly turning | Chases and symmetric looks |
| `rack_focus` | static | 85 mm f/1.8 | Down the row of lenses, focus pulled from the nearest to the farthest | Verses, breaks, builds |
| `macro_lens` | beam-follow | 100 mm f/2 | 1 m from one lens, drifting | Breaks, builds |
| `beam_row` | dolly | 24 mm f/2.8 | A low dolly parallel to the front row, starting beyond one end of it, 1 m in front and outside every cone, looking along the row and up: the cones recede one behind the other, so the beams read as a sequence. (It replaces `beam_row`: end-on, a wide wash is only even fog) | Builds, verses |
| `fixture_push` | dolly | 50 mm f/2 | A slow push across the floor into one working fixture | Builds, breaks, verses |
| `bar_track` | dolly | 28 mm f/2.8 | Low, along the back row (the bars), so a chase runs past the lens | Whenever the rig is chasing or strobing |
| `side_profile` | dolly | 35 mm f/2.8 | From the side wall: the beams as a fan in profile, tracking towards the stage | Drops, verses |
| `drone_flyover` | drone | 20 mm f/4 | From high at the back of the room, descending towards the rig | Intros, breaks |
| `pull_back` | crane | 28→24 mm | Back and up to the wide | **The last shot of every film** |

Targeted shots (`macro_lens`, `fixture_push`, and the framing of `low_beam`) are aimed at the light: the
brightest fixture, or the light's centre of mass, over the shot's own time range. `bar_track` is weighted by how much
the rig is moving (0.4× on a held wash, up to 2.4× on a chase).

**Dutch angles: rarely.** The only tilted frame is `low_beam` at energy above 0.85, one time in four, by 8°. `top_down`
turns slowly about its own axis (that is rotation of a plan view, not a tilt).

## 4. Edit grammar

### 4.1 Where the cuts go

- **Every cut is on a bar line.** No exceptions; a test enforces it.
- **Long takes.** Shot length in bars, before the style's pace: break 16, drop and chorus 4, everything else 8. It is
  halved until it fits the longest hold for the section's energy, and doubled until it reaches the style's shortest shot
  (Showcase 6 s, Minimal 10 s). Measured on three real tracks in Showcase: 15 to 22 shots per track, a median of 7 to
  13 s, the longest 22 s. Only a section shorter than that gives a shorter shot.
- **A drop always starts a shot**, on its downbeat, as a **hard cut** to `hero_wide`: the widest lens in the film, with
  the whole rig in frame.
- **Quiet parts dissolve.** A cut becomes a one-bar dissolve when both shots are below energy 0.45, or when it enters a
  break, bridge or outro. Minimal dissolves everywhere except into a drop.
- The film fades in over a bar and fades out over the last two.

### 4.2 The shape of a section

- **Intro:** wide and slow. The first shot is never a close-up.
- **Verse:** medium shots with depth: orbit, side profile, low beam, bar track, a push into a fixture.
- **Build:** starts on the `dolly_push`; later shots tighten (weights shift from wide to close across the build); the
  last shot before the drop is a close one, so the cut to the widest frame lands hardest.
- **Drop:** `hero_wide`, then orbit, low beam, top-down, side profile, bar track.
- **Break / bridge:** the longest takes: slow orbit, crane, top-down, rack focus, a push into one fixture.
- **Outro:** wide and calm; the last shot is the `pull_back`.

### 4.3 Camera movement

- **Smooth, always.** Every move follows a sine ease-in-out (the drop's hero eases out; the build's push eases in). There
  is no shake and no beat pulse.
- **Locked to the music.** A move starts and ends on bar lines, and its timing keys sit on beats.
- **Travel scales with energy**: `0.35 + 0.9 × energy × style.motion` of each shot's full move. A quiet intro barely
  drifts; a drop travels.
- **Speed limits**: dolly 3 m/s, crane 2.5, orbit 3.5, drone 6, beam-follow 2.5; the view turns at most 90°/s. With long
  takes the real speeds are far lower (an orbit covers about 8 m in 7 to 14 s).

### 4.4 Exposure follows the show

A dim passage of the show would film as a near-black frame. Each shot measures the rig's mean brightness over its own
time range (0 to 1) and asks for an exposure lift in its `look`: nothing from 0.3 up, rising linearly to **+1.2 stops** as
the show gets dimmer, in steps of 0.05. A blackout (below 0.01) gets no lift, so black stays black. The lift is a
per-shot constant; quiet parts dissolve, and the renderer blends the look across the dissolve. On the three sample
tracks the lifts used run from +0.05 to +1.0. The ceiling (`MAX_EXPOSURE_LIFT` in `engine.rs`) is the number to agree
with the Cinematographer.

### 4.5 Continuity rules (enforced, and tested)

- **Never point the camera at nothing.** A candidate is rejected if, while lights are on, some of them are in frame in
  fewer than 60 % of the sampled moments.
- **The 30° rule.** A cut must change the view direction by at least 30° or the image size by 1.6×.
- **The 180° rule.** The rig's axis is the line; crossing it flips the direction of every chase. All current shots are on
  the audience side, so it holds by construction; the check stays for shots added later.
- **Variety.** The last shot's type is all but excluded; the last seven are penalised less and less. Across the film the
  vocabulary is evened out: a shot used less than the others so far is favoured, and no type may take more than a
  quarter of the film (the drop's `hero_wide` aside: there is one per drop). On the three sample tracks every type
  appears 2 to 6 times across the Showcase cuts and no type more than twice in one film.
- If no candidate passes, the 30° rule is relaxed first and the EDL's `notes` say so. On the six real shows tested, none
  needed it.

### 4.6 How a shot is chosen

For each slot every shot in the vocabulary is built in both mirror images and scored:

`grammar weight (section) × style taste × (0.7 + light in frame ÷ best candidate's) × novelty × balance × seeded jitter (±15 %)`

`balance = ((1 + mean uses per type) ÷ (1 + this type's uses))^1.5`, and ×0.02 once a type would pass a quarter of the film.

"Light in frame" samples the show nine times across the shot with the lighting renderer's own evaluator, projects each
fixture's lens and three points along its beam through the shot's camera, and sums brightness × how large it reads. The
result is stored on the shot (`score.interest`, `coverage`, `lit_seen`). The seed changes which shots are chosen and
which way they mirror; it never moves a cut.

## 5. Styles

| | Showcase (default) | Minimal |
|---|---|---|
| Idea | Smooth, varied angles | Fewer, longer shots; architectural |
| Shot length × | 1 | 2 |
| Shortest shot aimed for | 6 s | 10 s |
| Longest hold, quiet → loud | 28 → 13 s | 48 → 22 s |
| Camera travel × | 1.0 | 0.45 |
| Favours | everything equally | wide, top-down, side profile, crane, orbit; fewer close shots |
| Transitions | cuts; dissolves in quiet parts | dissolves, except into a drop |
| Look (haze, wet floor) | 1.0, 0.6 | 0.7, 0.85 |
| Shots on "Fine Day Anthem" (3:36) | 22 | 14 |

## 6. Lengths and titles

- **Full track** is the default: program time equals track time.
- **Highlight (30 or 60 s)**, optional: still real time, just less of the track. The picker (`director/src/highlight.rs`)
  ranks the drops by how loud and bright their first four bars are and how big the step up is, takes the best one (two
  from 45 s), and keeps a quarter of the time before it and the rest after. Every boundary is a bar line; a splice
  between two pieces dips to black.
- **Titles are off by default.** With `overlays: true` the film gets a title card, one or two lower thirds ("10 wedge
  uplighters · 5 LED bars", built from the venue) and an end card. No other text ever appears.

## 7. What the Director asks of the renderer

See `EDL.md` section 6. In short: an empty room (no crowd, no DJ), haze that makes beams read from the floor and along a row of cones, depth of field that honours aperture and focus distance, and a floor that takes the light, since the
floor is now in most frames.
