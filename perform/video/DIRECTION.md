# DIRECTION.md: how Summit films a light show

The Director's creative bible. It says what the film is for, what it borrows from the best concert films, which shots
exist, and how the edit follows the music. Every rule here is implemented in `perform/video/director/` (crate
`summit_director`) and written into each shot's `why`. The file format is in `EDL.md`.

## 1. What the film is for

The user sends it to someone who is deciding whether to book an event with lighting. They will watch it on a phone or a
laptop, probably once, probably without asking for it twice. So:

- **It sells the rig, not the camera.** Every shot must have light in it. A beautiful move across a dark wall is a
  failure.
- **It shows scale first, detail second, then scale again.** The viewer has to understand the room before a close-up of
  a lens means anything, and has to see the room again when the music peaks.
- **It is cut to the music, exactly.** A light show is rhythm made visible. A cut that lands 80 ms off the kick makes the
  whole rig look out of time. Cuts sit on bar lines; the camera surges on beats.
- **It is honest.** The lights in the film are the show the rig will play, evaluated by the same code that drives the DMX.
  The camera and the haze flatter it; nothing is added that the fixtures cannot do.

## 2. What we take from the best

These are craft observations from watching the films, not citations. Where a fact is sourced it is linked.

| Reference | What it does | What we take |
|---|---|---|
| **Justice, *IRIS: A Space Opera*** (2019) | The tour's light show filmed in an empty space with no audience, so the production is the only subject ([Dancing Astronaut](https://dancingastronaut.com/2019/02/justice-prep-premiere-new-live-film-iris-space-opera-sxsw/), [entertainment.ie](https://entertainment.ie/movies/movie-reviews/iris-a-space-opera-by-justice-417541)). Slow, deliberate, motion-control moves; long holds; symmetry | The closest thing to our brief. The **Architectural** preset is this film: empty room, locked-off and crane shots, dissolves, symmetry on the centre line |
| **Daft Punk, Alive 2007** (the pyramid) | One object, seen whole. The show's power is the full picture changing on the beat | The drop always goes to the **widest frame**. Never cut away from the whole rig on the biggest moment |
| **Eric Prydz, HOLO / EPIC** | Depth illusions designed for one viewpoint: head-on, centred | A dead-centre, level, front-of-house frame is a legitimate hero shot, not a lazy one. Our `hero_wide` and `hyperlapse` sit on the centre line |
| **Boiler Room** | One camera behind or beside the DJ, the crowd as backdrop, nothing hidden | The `silhouette` shot from behind the booth: the desk dark against the light, the room beyond |
| **Fred again.. Boiler Room** | Handheld, close, inside the crowd; the energy is proximity | `crowd_pov` and `dutch_drop`: head height or held overhead, shaky, hands in the foreground. The **Intimate club** preset lives here |
| **Cercle** | Very long takes, drone orbits, patience; the place is the star | Breakdowns and intros: `drone_flyover`, slow `orbit_arc`, shots up to 16 s. Moves never hurry in a quiet section |
| **Coachella / festival livestreams** | A live director calling a jib, a cable cam, long lenses from front of house and handhelds in the pit, cutting on phrases, faster through a build | The multi-camera grammar as a whole: each of our rigs is one of those cameras, and the cut rate follows the song's energy. The **Festival** preset |
| **Festival aftermovies** | Fast montage, speed ramps, whip pans, flash frames, the best ten seconds of everything | The **Hype reel** preset and the highlight cut: one-beat cuts at the top of a build, whips across splices, the hang before the drop |
| **Es Devlin, Willie Williams showreels** | Stage as sculpture: plan views, silhouettes, a single light source in darkness, reveal by darkness | `top_down` plan reveals, cutting to a single lens (`macro_lens`) so the wide reads bigger afterwards, letting a blackout stay black |
| **Lighting-rental sales reels** | Name the kit on screen, keep it short, end on a logo | Title card, lower thirds naming the fixtures, end card. Section 6 |

The look itself (palettes, haze, contrast) follows the reference board at `~/summit/data/lighting-refs/` (professional
show photographs with palette statistics). The Director sets four dials per style (haze, exposure, crowd, wet floor,
`EDL.md` "Look"); the Cinematographer owns how they render.

## 3. Shot vocabulary

Seventeen shots. Each is a function of the stage geometry and of where the light is during the shot
(`director/src/shots.rs`). Distances below are for MAIN (rig 9 m wide; wedges at z = 2, bars at z = 0.5; room 18 × 19.2
× 4.8 m).

| Shot | Rig | Lens | What the camera does | Used for |
|---|---|---|---|---|
| `wide_establishing` | static / dolly | 24 mm f/4 | Front-of-house riser (2.7 m, above the crowd), whole rig in frame, a slow creep or locked off | Intros, outros, the calm reference frame |
| `hero_wide` | dolly | 18 mm f/4 | The widest frame, dead centre from the riser, lands hard and settles (ease out-expo) | **The first frame of every drop** |
| `crane_rise` | crane | 24→28 mm | From head height inside the crowd (silhouettes in front) up and clear of it, tilting down | Openings, drops, breaks |
| `dolly_push` | dolly | 28→35 mm | Push-in down the centre line, **accelerating** (ease in-quad) | The start of a build |
| `orbit_arc` | orbit | 32 mm f/2.8 | 25°–65° arc around the rig at 8 m, rising; beams slide against each other (parallax) | Anywhere with energy; the workhorse |
| `low_beam` | dolly | 18 mm f/2.8 | 22 cm off the floor in the pit, tracking sideways, looking up the beams through the haze | Builds, drops; makes ten wedges look like a wall of light |
| `top_down` | drone | 14 mm f/4 | From the ceiling, the rig as a plan, slowly rotating (roll) | Chases and symmetric looks read best from here |
| `dutch_drop` | handheld | 20 mm f/4 | Held overhead in the crowd, tilted 15°, punching in, shaking | Drops (hype: every second drop opens on it) |
| `rack_focus` | static | 85 mm f/1.8 | Down the row of lenses, focus pulled from the nearest to the farthest | Verses, breaks, builds: detail with depth |
| `silhouette` | dolly | 16 mm f/2.8 | From behind the booth looking out: the desk in silhouette against the beams | Breaks, intros; the only shot from behind the line |
| `crowd_pov` | handheld | 50 mm f/2 | Head height in the crowd, out-of-focus heads and hands in the foreground | Choruses, drops, club style |
| `macro_lens` | beam-follow | 100 mm f/2 | 1 m from one lens, drifting; the lens fills the frame | Builds (the match-cut run), breaks |
| `beam_ride` | beam-follow | 16 mm f/2.8 | The fixture's point of view: starts at the lens and rides up its beam, the neighbours' beams alongside | Builds, verses |
| `hyperlapse` | static | 20 mm f/5.6 | Locked-off wide while the show runs at many times speed and lands in sync | The opening of a 60 s highlight: the track so far in two bars |
| `side_profile` | dolly | 35 mm f/2.8 | From the side wall: the beams as a fan in profile, tracking towards the stage | Drops, verses; shows the lean of the beams |
| `drone_flyover` | drone | 20 mm f/4 | From high at the back of the room, descending over the floor towards the rig | Intros, breaks, festival drops |
| `pull_back` | crane | 28→24 mm | Back and up to the wide | **The last shot of every film** |

Targeted shots (`macro_lens`, `beam_ride`, and the framing of `low_beam` and `crowd_pov`) are aimed at the light: the
brightest fixture, or the light's centre of mass, over the shot's own time range. That is the "never point at nothing"
rule, applied before the shot is built.

Sizes: wide (the whole rig), medium (most of it, with depth), close (a few fixtures), macro (one lens).

## 4. Edit grammar

### 4.1 Where the cuts go

- **Every cut is on a bar line.** In a build's last bars cuts go to half bars and beats. A slow track (a half bar of a
  second or more) may also cut on half bars in a drop. Nothing else is allowed, and a test enforces it.
- **Section changes are always cuts** (or the transition that section calls for). A shot never straddles a drop.
- **Shot length follows the section and its energy.** Target seconds, before the style's pace:

  | Section | Target | Why |
  |---|---|---|
  | Intro, outro | 10 s | Let the room read |
  | Break | 12 s | Long takes, slow drift |
  | Bridge | 9 s | |
  | Verse | 7 s | |
  | Build | 6 s falling to a beat | See 4.2 |
  | Chorus | 5 s | |
  | Drop | 3.6 s | And long-short-short when energy is above 0.85 |

  The target is scaled by `1.3 − 0.6 × energy`, multiplied by the style's pace, and snapped to a power-of-two number of
  bars, so shots tile phrases.
- **No shot outstays its energy.** The longest hold runs from the style's `hold_low` at energy 0 to `hold_high` at energy
  1 (Festival: 16 s to 5 s). Longer slots are split on a bar line.

### 4.2 The build and the drop: the one moment that must work

1. **The build opens long**: a `dolly_push` down the centre line that accelerates with the riser.
2. **The cutting doubles into the drop.** Laid out backwards from the drop's downbeat: two half-bar cuts (Hype: four
   one-beat cuts), then one bar, one bar, two bars, two bars, then long. So the viewer feels the acceleration even with
   the sound off.
3. **The framing tightens as it rises.** Weights shift from wide to close to macro across the build.
4. **The last cuts are a match-cut run**: the same macro framing on successive lenses, stepping across the rig. It is the
   one place a jump between near-identical frames is right, because the subject changes and the frame does not.
5. **The hang** (Festival, Hype): through the last beat the light show slows to a third of its speed, then snaps back to
   arrive exactly on the downbeat. The music does not slow. It is the visual version of the breath before the drop.
6. **The drop is a hard cut on the downbeat from the tightest shot of the film to the widest**, with a flash to white
   (Festival, Hype) that peaks on the cut. `hero_wide` lands fast and settles.
7. Then the drop runs on its own grammar: orbit, low beam, top-down, dutch, crowd.

### 4.3 The other sections

- **Intro:** slow and wide. The first shot is never a close-up. Fade in over a bar.
- **Verse:** medium shots with depth: orbit, side profile, low beam, rack focus.
- **Chorus:** like a drop with less violence; Festival and Hype whip into it.
- **Break / bridge:** dissolve in (one bar). Long takes: slow orbit, crane, silhouette, top-down, rack focus.
- **Outro:** wide and calm; the last shot is the `pull_back`, fading out over two bars under the end card.

### 4.4 Camera movement

- **Moves are timed on the beat grid.** The timing curve's keys sit on beats and half beats.
- **Moves surge on the beat.** Velocity is the ease profile times a pulse that peaks on each beat and decays; its depth is
  the style's `beat_pulse` × the shot's energy. At energy 0.2 it is invisible; on a drop the camera breathes with the kick.
  Lenses and locked-off frames (macro, rack focus, top-down) never pulse.
- **Travel scales with energy**: `0.35 + 0.9 × energy × style.motion` of each shot's full move.
- **Speed limits** keep it physical: dolly 3 m/s, crane 2.5, orbit 3.5, handheld 2, drone 6, beam-follow 2.5; pans under
  90°/s. A move that would break its limit is shortened, not sped up.
- **Handheld shake** scales with energy and the style.

### 4.5 Continuity rules (enforced, and tested)

- **Never point the camera at nothing.** A candidate is rejected if, while lights are on, some of them are in frame in
  fewer than 60 % of the sampled moments. If the whole rig is dark, the shot stays (a blackout is a look).
- **The 30° rule.** A cut must change the view direction by at least 30° or the image size by 1.6×. Match cuts are the
  designed exception.
- **The 180° rule.** The rig's axis is the line. Crossing it flips the direction of every chase, so a cut may cross only
  at a section change, at a splice, or through a neutral shot (`top_down`, `macro_lens`, `beam_ride`).
- **Variety.** The last shot's type is all but excluded; the last seven are penalised less and less.
- If no candidate passes, the rules are relaxed in this order: 30°, then 180°, and the EDL's `notes` say so. On the six
  real shows tested, none needed it.

### 4.6 How a shot is chosen

For each slot every shot in the vocabulary is built in both mirror images and scored:

`grammar weight (section) × style taste × (0.35 + light in frame ÷ best candidate's) × novelty × seeded jitter (±15 %)`

"Light in frame" samples the show nine times across the shot with the lighting renderer's own evaluator, projects each
fixture's lens and three points along its beam through the shot's camera, and sums brightness × how large it reads. The
score is stored on the shot (`score.interest`, `coverage`, `lit_seen`).

## 5. Styles

Same song, four films.

| | Festival | Intimate club | Architectural / minimal | Hype reel |
|---|---|---|---|---|
| Reference | Festival livestream | Boiler Room, Fred again.. | *IRIS*, design showreels | Aftermovie |
| Pace (shot length ×) | 1.0 | 1.15 | 2.0 | 0.6 |
| Camera travel × | 1.0 | 0.7 | 0.35 | 1.4 |
| Longest hold, quiet → loud | 16 → 5 s | 16 → 6 s | 24 → 12 s | 8 → 3 s |
| Favours | drone, crane, top-down, orbit | crowd, silhouette, low beam, macro, rack focus | wide, top-down, side profile, rack focus, crane | dutch, low beam, crowd, beam ride, orbit |
| Avoids | | drone | crowd, dutch (never) | wide, rack focus |
| Build | accelerating, half-bar cuts | accelerating, half-bar cuts | one long push-in | accelerating, one-beat cuts |
| Drop | flash to white, hang | hard cut | hard cut | flash, hang, dutch on every second drop |
| Other transitions | whip into choruses | | dissolves everywhere | whips |
| Shake / beat pulse | 0.7 / 0.3 | 1.3 / 0.25 | none | 1.0 / 0.45 |
| Look (haze, exposure, crowd) | 1.0, 0, crowd | 1.3, −0.2, crowd | 0.6, 0, empty room | 1.2, +0.1, crowd |

Measured on "Fine Day Anthem" (138 BPM, 3:36): Festival 64 shots, Club 54, Architectural 22, Hype 96.

The seed changes which shots are chosen and which way they mirror. It never moves a cut: the cut points belong to the
music.

## 6. The pitch-reel arc

Overlays are optional (`overlays: false` gives a clean film) and deliberately few:

1. **Title card**, centred, from 0.3 s over the opening shot: the track title, and "Light show · MAIN".
2. **Lower third**, lower left, 4 s, starting on a cut in a calm shot after about a fifth of the film: "10 wedge
   uplighters · 5 LED bars" (built from the venue: counts by fixture kind), "MAIN rig".
3. **Second lower third** (full cut only) after about half: "Auto-generated by Summit", "Cut to the music · 138 BPM · 64
   shots".
4. **End card**, centred, over the last 4 s as the camera pulls back and the picture fades: "Summit Lighting" and the rig
   summary.

Lower thirds never start on a drop's first shot or inside a match-cut run, and never overlap.

The arc of the full cut is the song's: room → detail → build → drop (widest) → … → pull back. The arc of the highlight is
compressed to: build → drop → out.

## 7. Two lengths

- **Full track:** program time equals track time.
- **Highlight (30 or 60 s):** the picker (`director/src/highlight.rs`) ranks the track's peaks (drops; without drops,
  choruses; without those, the biggest jumps in energy) by how loud and bright the first four bars are and how big the
  step up is in both sound and light. Under 45 s it takes the best one; from 45 s the best two that do not overlap. Each
  piece runs from a quarter of its budget before the peak (the build's last bars, so the drop has something to drop from)
  to the rest after it. Every boundary is a bar line, so the splice keeps the pulse. Splices are a whip (Festival, Hype)
  or a dip to black. A 60 s Festival or Hype highlight opens on the `hyperlapse` teaser when its first shot is long enough (1.5 s).

## 8. What the Director asks of the renderer

See `EDL.md` "For the renderer". In short: haze that makes beams visible from low angles, depth of field that honours
aperture and focus distance, motion blur from the warped show time, a crowd that never blocks a riser camera, and the
show evaluated at the EDL's `show_ms`, not always at the frame's track time.
