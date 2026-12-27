---
name: lighting-audit
description: Audit the generated lighting show for a song (or a batch of songs) for variety, drop impact, darkness, colour discipline and symmetry, from rendered stills, clips and metrics. Use after changing perform/lighting generation (generate.rs, blocks, schemes, builds, drops, params), when asked "how does the show look for <song>", "audit the lighting", "is there enough variety", or to compare params / before-after.
---

# Lighting audit

Target look: Skrillex / Justice / Dog Blood club lighting. One main colour plus one secondary colour, deep darkness, crisp symmetric geometric hits, clean and not busy.

## Run

Build once (the driver also builds `song_strip` if it is missing):

```sh
cd perform && ~/summit-wt/.bin/heavy cargo build --release -p perform_lighting --example song_strip
```

Run the audit from `perform/lighting/tools/audit/`:

```sh
python3 audit.py song "<audio path>" --bpm 138 --name "Fine Day Anthem" --out <dir> [--params P.json] [--no-clips]
python3 audit.py song --uid <track uid> --out <dir>    # path + bpm read-only from ~/summit/data/summit-core.db
python3 audit.py batch --out <dir> [--list songs.tsv] [--params P.json] [--jobs 5] [--no-clips]
```

- With no `--list`, the batch uses the 5 reference songs. A list is a TSV file: `name<TAB>path<TAB>bpm`.
- Write output to a scratch directory, never into the repo. Music files and the DB are read-only.
- To compare params, run the batch twice into two directories and compare the `index.md` files and PNGs side by side.
- Stills take about 3 s per song. Clips take longer. Use `--no-clips` while you iterate.

## Artifacts (per song, `<dir>/<slug>/`)

| file | read it for |
|---|---|
| `colorscript.png` | The whole song. One row per fixture: wedges W1-W10 left to right, then bars B1-B5 left to right. Time runs left to right. The top band shows the sections. The LVL plot shows the rig's mean level (white) and its peak level (grey). Use it to check variety across sections, drop 1 against drop 2, stuck fixtures and dark space. |
| `contact.png` | Key sections: intro, the first verse, every build, drop and break, and the outro. Each row has 12 stage tiles, half a beat apart. Each tile is the brightest state in its half beat, so flashes stay visible. Build rows end on the drop (-6 to -0.5 beats). Drop rows start on beat 1. Use it to check geometry, symmetry, edge reach and the build-to-drop handoff. |
| `clip_<section>.mp4`, `clip_mid_*.mp4` | 26 s across each of the first 3 drops (choruses if the song has no drop) and 20 s mid-verse, with audio. These are for the human. You cannot watch them, so point the user at them. |
| `metrics.json`, `report.md` | Per-section numbers, repetition scores and auto flags. |
| `<dir>/index.md` | Batch only. One summary row per song and all flags. |

Metric definitions: lit means the max channel is 40 or more (0-255, colour × intensity). Dark means it is below 20.
- `hues`: distinct colours. A 30° hue bin counts if it holds at least 5% of the coloured lit time. Adjacent bins merge into one colour, so amber (orange + red) counts once. White is excluded.
- `dim white`: fixture-time held at low-level white. This catches grey washes, for example bars parked at 16% white.
- `dark`: the share of fixture-time that is dark.
- `level`: the mean of max channel / 255.
- `flash/min`: frames where the rig level jumps by more than 0.5, per minute.
- `outer`: the share of time W1 and W10 are lit.
- `bars`: the share of time the bars are lit.
- `looks`: quantized hue/on-off patterns that hold at least 1% of the section.
- `chg/beat`: pattern changes per beat. Use it to judge busyness.
- `sym`: wedge mirror symmetry, where 1 means mirrored.
- `drop/prev`: the drop's level divided by the level of the section before it.
- `repetition`: 0.5 × pattern match + 0.25 × palette cosine + 0.25 × level correlation, over 16 beats. Drops are aligned at their start and builds at their end.

## Audit procedure

1. Run the audit. Read `index.md`, or `report.md` for a single song.
2. Open `colorscript.png` and `contact.png` for every song. Do not score from the metrics alone: the flags are heuristics.
3. Score each song 1-5 on the rubric. Cite a section and a time for every point under 4.
4. Go through the failure-mode checklist.
5. Write the findings into the batch `report.md`: scores, confirmed failures with times, and false flags.
6. When the user gives a verdict, append it to `feedback-log.md` (format below). If a verdict contradicts the rubric or a threshold, change the rubric, or the threshold in `audit.py` (`flags()`, `LIT`, `DARK`), in the same change.

## Rubric (1-5 each)

- **Variety across sections.** Each section kind has its own look. Later drops change something: a pattern, the secondary colour, the bars' role. Penalize when the colorscript blocks look like copy-paste.
- **Drop impact.** The pre-drop dark gap or riser lands as a crisp full hit on beat 1. `drop/prev` should be at least 1.5. Penalize a late hit, a soft fade-in or a drop that is no brighter than the build.
- **Darkness / negative space.** Use the black between hits. Drops should still have at least 30% dark fixture-time. Verses and breaks should be mostly dark, with few fixtures lit.
- **Colour discipline (1 + 1).** At most 2 hues per section and at most 3 for the song, plus white used for hits only. The hue must not jump at the drop unless the jump is the intended contrast.
- **Symmetry / edge reach.** Drops and architectural impacts mirror around the centre (`sym` ≥ 0.9 in drops). Grooves, verses, and non-drop choruses should contrast symmetric moves with track-appropriate directional L↔R sweeps (smooth rolling waves on smooth/half-time tracks, crisp side-to-side cuts on gritty/driving tracks) rather than locking the entire song into in/out symmetry. Sweeps reach W1 and W10; outer wedges are not lit all the time.
- **Busyness.** Clean shapes that read on the beat. Penalize more than about 6 changes per beat, many unrelated looks in one section, or a wash.

## Failure-mode checklist

- [ ] Outer wedges stuck on: W1/W10 rows solid across non-drop sections (`outer` > 60%).
- [ ] Every build identical: build repetition > 0.8, or the build rows in `contact.png` match.
- [ ] Drop 2 same as drop 1: drop repetition > 0.8.
- [ ] Hue jump at the drop: the colour changes at the build-to-drop boundary with no intent (`hue_jump_deg` ≥ 90).
- [ ] Bars dark during drops: B rows black in drop blocks (`bars` < 20%).
- [ ] Wash / mud: everything lit at mid level with no black (`dark` < 30% at `level` > 0.5), grey (dim white) blocks in the colorscript (`dim white` > 15%), or long solid full-level holds in LVL.
- [ ] Late or missing hit: the drop's first contact tiles are dark, or the hit lands after beat 1.
- [ ] Dead sections: a long intro, break or outro that is fully black where the music has energy, or the reverse.
- [ ] Too many hues: more than 2 per section.

## Feedback log

`feedback-log.md` sits next to this file. Append one entry per user verdict and never rewrite old entries:

```
## YYYY-MM-DD <song> (<params / commit>)
- verdict: <user's words, verbatim where possible>
- artifact: <png / clip and time>
- rubric change: <what changed in SKILL.md or audit.py, or "none">
```

Before each audit, read the log so that the scoring follows the most recent verdicts.
