# Lighting: motion across the rig

`perform/lighting/src/motion/` · tag `[motion]` · tests `lighting/tests/motion.rs`

Generated shows used to spend a lot of their time alternating: odd wedges lit, even wedges dark, swap. This
module gives the generator moves that travel, and draws each move on the wedges **and** the pixel bars as one
picture.

## The measure (kept as a test and an example)

`motion::audit::audit(show, venue)` renders a show on a venue and classifies every bar of music (4 beats, 12
samples a beat), for the wedges and for the bars' cells:

| class | meaning |
|---|---|
| dark | nothing lit |
| static | lit, the level changes by less than 15 % |
| unison | everything does the same thing (one curve) |
| **alternation** | two groups of fixtures taking turns (two curves) |
| **motion** | three or more distinct curves: something travels |

`locked` = wedges and bars both lit and their pictures move together (the centre / spread of the light on the
wedges correlates with the centre / spread / height on the bars, |r| ≥ 0.6 within a beat).

`cargo run --release -p perform_lighting --example motion_audit -- <analysis dir> [--genres map.tsv] [--fx]`
prints the shares per track, per section kind and per genre, and which effect produced each class. On the 47
tracks analysed in the app (club preset, Ideas auto), share of lit bars:

| | wedges alternating | bars alternating | wedges moving | bars moving | wedges + bars locked |
|---|---|---|---|---|---|
| before | 20 % | 27 % | 61 % | 50 % | 30 % |
| after | 6 % | 7 % | 79 % | 77 % | 61 % |

The alternation came from the motif's Chase / Alternate families with two colours and a stagger of one
fixture (`motif:chase2`, the second colour often black), and from the motif's pulse on the bars.
`tests/motion.rs::shows_move_instead_of_alternating` pins the measure on the synthetic story track.

## The vocabulary: `Effect::Motion(MotionFx)`

One canvas: x across the stage (0 … 1, from the plan positions: wedges and bars share it), y up a bar. A move
is a pure function of (beat on the track's grid − `origin`, x, y), so it is beat-locked, scrubs, loops and
costs a few multiplications per cell. Nothing runs when lighting is off (the effect only exists inside a show).

| shape | what it draws |
|---|---|
| `ping_pong` | a head sweeps across and back, eased into the turns |
| `bounce` | a ball crossing the stage in rebounds that land on the beat (1, ½, ¼, ¼ of the cycle), each lower |
| `comet` | one way, with a fading tail |
| `centre_out` / `outside_in` | two heads from the centre to the edges / the edges to the centre |
| `wave` | a sine of brightness with a phase spread across x |
| `fill` | fills across and drains again |
| `colour_sweep` | the next colour wipes across, then back |

Modifiers: `mirror` (two heads, mirrored), `reverse`, `width`, `tail` (afterglow in beats), `duty`, `floor`
(wash under the move), `spread` (how much of the stage), `accel` + `span_beats` (the cycle shortens over the
cue: the roll), `slot` first / second (call & response: each half of the cycle belongs to one group).

How a bar draws it (`bars`): `across` = the head passes the bar and climbs it (`lag`), `along` = the bar's
length is the path (a bounce's height, a fill's level), `graph` = the bar is a level meter of the move at its
x (waves). Venues whose bars are one cell each get the same move per bar.

## The moves the generator uses (`motion::gen::Move`, lanes `motion_<id>`)

`ping_pong`, `bounce`, `comet`, `centre_out`, `outside_in`, `wave`, `mirror` ("Pincer sweep": two mirrored
heads between the edges and the centre), `fill`, `answer` (wedges sweep,
bars answer), `roll` (builds: 1 bar → ⅛, the lit width opening), `colour_sweep`, `groove`.

**Groove lock** (`groove`) plays the track's own low end: `steps` holds one 16-step mask a bar (what most bars of the
phrase share, from the kick and bass onsets; every fourth bar keeps its own). The six middle wedges hit on the beats,
the outer pairs on the notes between, the bars strike in the gaps, and a bar without low end is dark. Other drop moves
over a kick get `pump`: the floor under the moving light jumps on each kick (0.5, up to 0.75 in the biggest drop).
Both only read stored numbers at render time; nothing is analysed live.

**The shape of a peak** (`generate.rs`): on the drop the whole rig hits in one colour and falls away (2 beats on the
first, 4 later, 8 on the climax); a peak of five or more phrases pulls back to 45 % in its quietest inner phrase and
hits again; from 64 beats Mirror sweeps and the pixel languages play every second phrase.

## The director (`motion::gen::Director`)

Per track, a **kit** of four moves from the motif's shape, the track's pulse and the seed stream
`seeds::MOTION` (same seed = same show): a groove move, a drop move, a second (the answer) and a calm one.
Per 8-bar phrase, from the section's variation of the motif:

| section | move |
|---|---|
| dark | none |
| sparse / afterimage / resolve (intros, breaks, outros) | the calm move, slow (2–4 bars a cycle), narrow |
| groove (verses) | phrase 1 the groove move; 2 call & response; 3 the groove move the other way; 4 a colour sweep |
| develop (builds) | the roll into the drop |
| statement (drops, choruses) | the drop move, then reversed, then the second move, then the second reversed |
| escalated (last drop) | the same, twice as fast, starting on the second move |

Repeated sections (chorus 2) get their first appearance's choices. A track whose motif does not alternate
comes home to the motif's own look for a phrase now and then; one whose motif alternates keeps a move on the
wedges and gives the bars to the pixel patterns for that phrase. Movement (the Generate sheet's slider)
scales how many phrases move; under 15 % there are none. Blocks, spatial ideas, accents and the pixel pass go
on top exactly as before (a move's lane is trimmed to where the wedges still play it).

Every phrase that moves says so in its section's why (`motion: Bounce …`), gets a lane on the timeline and
the kit is in the show's notes.

## Settings

`GenParams.motion = { mode: "auto" | "off", off: [move ids] }`. `off` gives the show as it was generated
before this module. A move that is switched off is covered by the others in its pool. In the app: Generate ›
Motion (Auto / Off and one chip per move, remembered).

## Looking at it

`cargo run --release -p perform_lighting --example motion_strip -- moves <outdir> [shape] [kind]` writes a
contact sheet per move (wedges as a row, bars as columns of cells, time left to right);
`… motion_strip -- show <show.json> <out.ppm> <from beat> [beats] [step]` does the same for a stretch of a show.

## Restraint in drops and builds

- **Mirrored:** every move in a drop runs on both halves of the stage together. One light crossing the whole stage is kept for the last phrase of a drop with three or more.
- **Held pictures:** every other phrase of a drop opens on one still picture for its first half (`hold`, `hold_at`), then moves. Groove lock and the colour sweep are never held.
- **One pass a bar** in drops under the flash limit, unless Chase speed is above 1.
- **Builds hold back** (`BuildParams.held_back`, generated builds only): the strobe stays in the build's own colour, on the inner 60 % of the stage, by stage position. White and the full rig wait for the drop. With schemes off, a build still washes to white.
- **Everything glides** (`MotionFx.glide`): a light fades in and out as a move passes over it, so neighbours overlap instead of switching. Groove lock swells from note to note, and in a drop its wedges follow the beats only. The whole rig never flashes on the kick under a moving light; the kick plays on held pictures. Only the drop's own hits are instant. Measure it with `examples/smoothness.rs`.
