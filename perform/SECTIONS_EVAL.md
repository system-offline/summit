# Sections: truth, scorer and label-free checks

The lighting is generated from the section list, so the section list has to be right. This is how a segmenter
(sections v3, `agent/secdsp`, `agent/secml`, anything) is judged. Evaluation only: nothing here runs in the app.

```sh
cd perform
cargo run --release -p summit_analysis --example section_eval -- --algo v3 \
    --stability --versions --calibrate --agree v3free --out /tmp/v3.json
```

About 10 s for the whole set (4 threads), 25 s with `--stability`. Audio is decoded read-only.

## Two kinds of evidence, and how far each goes

1. **A labelled anchor set** (42 tracks, all genre groups). It is *evidence labelling, not listening*: see
   "How the anchor set was made". The user's hot cues were hints only, never the source. It is a sanity anchor,
   small on purpose; the user corrects it on the review page and the corrections win.
2. **Label-free checks** that need no labels and run on any track: form plausibility, energy order, repetition,
   vocal evidence, stability under perturbation, consistency across versions of a song, agreement between
   methods. Each is *calibrated* on the anchor set (can it tell the truth from a truth with a known fault?),
   per genre group, so we know how far to trust it. **Score with both.** A segmenter that wins on the labels but
   fails the label-free checks on the rest of the library has overfitted to 42 tracks.

## Adding your algorithm

`examples/section_eval.rs`, `run_algo`: add a match arm that returns `Vec<PredSection>`
(`PredSection::new(start_ms, end_ms, label)`; the lighting class comes from the label, or set `lclass`). You get
the PCM, and the grid as a `BeatGrid` (the truth grid: constant, or tempo-mapped with one marker per bar).
Or write `DIR/<uid>.json` (`[{start_ms, end_ms, label, lclass?}]`) from any tool and run `--algo json:DIR`.

Built-in: `v3` (sections v3 on the truth grid, the way the "structure" analyzer runs it), `v3own` (on the stored
analysed grid, wrong bar lines included), `v3free` (BPM only: the bar line guessed, what a show without a grid
gets), `bars16` (a boundary every 16 bars, all "verse": the floor), `truth`.

Labels → lighting class (`LClass::of_label`): `chorus`, `drop` → **peak**; `build`, `riser` → **build**;
`break`, `breakdown`, `bridge` → **low**; `intro`, `outro` → **edge** (free against groove and low, counted as
groove against peak and build); everything else → **groove**.

## Truth files (`perform/analysis/eval/sections_truth/`)

- `labels.txt`: the hand-written labels, in bars, with the evidence notes per track. The source.
- `<uid>.json`: generated from it (`tools/build_truth.py`): `grid` (`bpm`, `first_downbeat_ms`, `markers` for a
  tempo-mapped grid), `bars_ms` (every downbeat), `sections` (`start_ms`, `start_bar`, `label`, `lclass`,
  `alt`, `uncertain`, `note`), `end_ms`, `events` (stop / fill), `vocal_spans_ms` (from the vocal stem),
  `confidence`, `evidence`, `group`, `version_group`, `user_cue_hints`, and `grid_analysed` where the truth grid
  differs from the stored one.
- `overrides/<uid>.json`: a track corrected on the review page. Read instead of the file above.
- Labels: intro, verse, prechorus, build, chorus, drop, breakdown, bridge, instrumental, solo, outro.
  Lighting classes: `peak`, `build`, `groove`, `low`. `alt` = a second class that is just as right (a verse over
  the full beat: groove or peak). `uncertain` = the boundary need not be found, and is not a false one if it is.
- Groups: `song` (country, pop, rock: verse–chorus), `hiphop`, `disco`, `house`, `edm`, `bass` (DnB, dubstep,
  trap, future bass), `edit` (remix / DJ edit / short edit).

## Metrics on the anchor set (`section_eval::score_track`)

- **Boundary hit rate** (recall over certain truth boundaries, precision over predictions, F1) at
  **± 1 beat** = less than a beat away, i.e. on the right beat (`ON_BEAT` 0.95: a bar line one beat off is a
  miss), **± ½ bar**, **± 1 bar**. Beat length from the truth grid at that point.
- **Chorus / drop entries** separately (starts of a peak after a non-peak): the boundary lighting cares most about.
- **Signed offset** in beats, predicted − truth (+ = late), for truth boundaries with a prediction within 2 bars;
  the histogram shows the one-bar-late class directly.
- **Label accuracy per frame** (50 ms): 4 classes (`acc4`), and 3 lighting-weighted classes (`acc3`: peak vs
  build vs low-energy), with recall per class.
- **Lighting cost**: seconds lit with the wrong class, weighted (`light_weight`): build during a peak 1.0, peak
  during a breakdown 1.0, peak during a build 0.8, peak lit low 0.8, peak lit groove 0.5, groove lit peak 0.6,
  groove lit build 0.5, build lit groove 0.4, low/groove confusion 0.2. Reported per minute (the ranking
  number) and as the named seconds: **build lit during a chorus/drop**, **drop lit during a breakdown or
  build**, **chorus/drop not lit as one**.
- **Over- / under-segmentation**: predicted boundaries with no truth boundary within a bar, truth boundaries
  with no prediction within a bar, and the section-count ratio.

## Label-free checks (`section_eval::check_*`)

| check | what it asks | needs |
|---|---|---|
| **form** | boundaries on bar lines; sections of whole 4-bar units; no slivers; a build leads into a peak and is ≤ 24 bars; ≥ 2 peaks in a track over 2½ min; peaks 10–70 % of the track | nothing |
| **energy** | a bar lit as peak is not quiet, a bar lit as low is not among the loudest, and a peak is entered on the bar where loudness + bass step up most (± 2 bars, when there is a ≥ 3 dB step) | audio |
| **repetition** | bars with the same class in different sections sound more alike than bars of different classes; each boundary sits on the bar where the self-similarity changes most (± 2 bars) | audio |
| **vocals** | a vocal entry after ≥ 4 bars without a voice, and a vocal stopping for ≥ 4 bars, each has a boundary near it | vocal spans (stem spans in the truth file; else the mix detector) |
| **stability** (`--stability`) | the same boundaries (F1 on the right beat) after −6 dB, a tilt EQ, cutting the first bar, and 2 % faster | audio, 4 more runs |
| **versions** (`--versions`) | original / extended / edit / instrumental of one song, aligned bar-to-bar by their audio: the same music gets the same boundaries and classes | pairs (`version_group`) |
| **agreement** (`--agree B`) | boundary F1 and class agreement between two independent segmenters; the disagreements are the review list | a second algorithm |

**Calibration** (`--calibrate`): each check is run on the truth and on the truth with one fault: every boundary
one bar late (the Tunes Since '89 fault), every build two bars into its peak (the Don't You Want Me fault),
peaks and grooves swapped, every second boundary removed. The number is the share of tracks where the truth
scores higher (ties half): 100 = the check always sees the fault, 50 = blind. Form / energy / repetition / vocals:

| group | n | one bar late | build +2 bars | peak↔groove swapped | half the boundaries gone |
|---|---|---|---|---|---|
| ALL | 42 | 48 / 93 / **98** / 76 | **95** / 91 / **97** / 69 | 83 / 75 / 50 / 50 | 93 / 81 / 71 / 82 |
| song | 9 | 44 / 100 / 89 / 61 | 100 / 100 / 100 / 50 | 56 / 78 / 50 / 50 | 94 / 94 / 67 / 67 |
| hiphop | 3 | 50 / 67 / 100 / 50 | – | 33 / 50 / 50 / 50 | 100 / 67 / 67 / 50 |
| disco | 6 | 42 / 92 / 100 / 92 | 100 / 100 / 100 / 50 | 92 / 75 / 50 / 50 | 92 / 83 / 75 / 92 |
| house | 9 | 50 / 100 / 100 / 94 | 100 / 100 / 94 / 78 | 100 / 83 / 50 / 50 | 94 / 78 / 78 / 94 |
| edm | 6 | 50 / 100 / 100 / 83 | 100 / 83 / 100 / 83 | 92 / 92 / 50 / 50 | 100 / 92 / 67 / 100 |
| bass | 6 | 50 / 75 / 100 / 58 | 83 / 75 / 92 / 58 | 100 / 58 / 50 / 50 | 92 / 75 / 75 / 75 |
| edit | 3 | 50 / 100 / 100 / 83 | 83 / 100 / 100 / 67 | 100 / 67 / 50 / 50 | 67 / 50 / 67 / 83 |

What this says, honestly:

- **Where a boundary is** is well covered without labels, in every genre group: repetition and energy see a
  one-bar-late list on 93–98 % of tracks and a build that overshoots on 91–97 %.
- **Which class a section gets** is not. Swapping chorus and verse is invisible to repetition and vocals, and
  energy sees it on 75 % (78 % in songs, 50 % in hip hop): mastered pop is equally loud in verse and chorus.
  The label side rests on the anchor set, on version consistency and on agreement between methods.
- **The vocal check is a relative number.** The truth itself scores 41 %: a stem has ad-libs and chops that are
  not section starts. Compare a segmenter against the truth's level, do not read it as a pass rate. In songs
  it is weak (61–67), in house and disco strong (92–94), because there the vocal comes and goes with sections.
- **Form cannot see timing** (48 on one bar late), by construction: a shifted list has the same shape.
- **Stability** has no calibration (it is a property of the algorithm). `bars16` and `truth` ignore the audio.
- **Versions** depends on the alignment: read the "matched" and "sim" columns. Extended vs instrumental
  (sim 0.96) is trustworthy; a remix against its original (Heads Carolina: 37 % matched, 1 boundary) is not.
- Hip hop has 3 tracks and R&B has none that could be labelled with confidence: those rows are thin.

## Baseline: sections v3 (2026-12-18)

On the truth grid (`--algo v3`), means over tracks, F1 and hits in %:

| group | n | F on beat | F ± ½ bar | F ± 1 bar | peak entry on beat | within a bar | offset (beats) | acc3 | cost / min | over | under |
|---|---|---|---|---|---|---|---|---|---|---|---|
| ALL | 42 | 62 | 63 | 72 | 76 | 85 | −0.14 | 77 | 7.72 | 26 | 27 |
| song | 9 | **50** | 50 | 65 | **58** | 77 | −0.48 | **67** | **10.38** | 24 | **41** |
| hiphop | 3 | 68 | 68 | 76 | 75 | 83 | 0.00 | 70 | 11.12 | 25 | 23 |
| disco | 6 | 65 | 68 | 69 | 75 | 83 | −0.22 | 81 | 6.78 | 29 | 30 |
| house | 9 | 64 | 64 | 78 | 89 | 100 | −0.13 | 77 | 7.43 | 25 | 17 |
| edm | 6 | 75 | 75 | 78 | 92 | 92 | +0.10 | 81 | 6.85 | 28 | 13 |
| bass | 6 | 57 | 57 | 66 | 57 | 62 | 0.00 | 81 | 5.78 | 30 | 34 |
| edit | 3 | 70 | 70 | 73 | 100 | 100 | −0.25 | 84 | 4.65 | 20 | 30 |

- Named seconds over the 42 tracks (3 h 03 min of labelled music): build lit during a chorus/drop **27 s**, drop
  lit during a breakdown or build **21 s**, chorus/drop not lit as one **805 s** (song 250 s, house 355 s,
  hip hop 129 s). The last is the big one: v3 has no chorus, so a chorus is a "verse" unless it is louder.
- Signed offsets, all boundaries: −8: 10, −4: 12, **0: 226**, +1: 1, +2: 1, +4: 12, +8: 5. Into a chorus/drop:
  −8: 1, −4: 5, 0: 82, +2: 1, +4: 3, +8: 2. When v3 has the boundary it is on the bar; the errors are whole bars
  and missing boundaries, not beats (on the right grid).
- Other baselines (ALL): `v3own` F on beat **53**, peak entries on beat 65, cost 7.76; `v3free` 54 / 65 / 8.11;
  `bars16` 28 / 28 / 13.20. The 9-point drop from `v3` to `v3own` is the bar line of the stored analysed grid:
  see "Grid findings".
- Label-free on v3 (ALL): form 92, energy 98, repetition 83, vocals 32 (truth: 96 / 97 / 86 / 41). Stability,
  F1 on beat: gain 99, EQ 94, first bar cut 89 (song 75), 2 % faster 96. Agreement v3 vs v3free: 82 on beat,
  97 within a bar, 97 same class (hip hop 33 on beat: the guessed bar line).
- Versions: Tunes Since '89 extended vs instrumental 100 % boundaries / 96 % class; extended vs original 86 % /
  70 %; Don't You Want Me extended vs edit 78 % / 68 % (the truth labels through the same alignment: 92 % / 84 %).

Worst tracks (cost / min): Low 22.2, Bye Bye 17.6, Shut Up and Dance 17.1, I Want It That Way 15.6, Funkytown
14.0, Don't You Want Me (extended) 11.7, **Heads Carolina, Tails California 11.7**, Tunes Since '89 (original) 11.3.

**Heads Carolina, Tails California (3874).** Truth (bars): intro 0, band in 4, verse 8, chorus 24, verse 40,
chorus 56, turnaround 72, bridge 76, chorus 84, tag 100, outro 111. v3: intro 0, verse 4, **build 40**,
drop 56, verse 76, drop 80, verse 108, outro 112. So: chorus 1 is not found at all (the whole 4–40 is one
verse), verse 2 is lit as a 16-bar build, chorus 2 is right, the last chorus starts 4 bars early. 33 s of
chorus are not lit as one; boundaries on beat F1 49 %. The loudness is flat through the song (mastered); what
separates the chorus is that the same 16 bars return at 24, 56 and 84 (the repetition plot shows it).
**The remix (1952)** is much better (cost 5.8, both drops on the beat): its sections are energy changes.

**Don't You Want Me (3219 / 3220).** The real builds are 4 bars (bass out at bars 88–92 and 132–136), then
the chorus. On the truth grid v3 finds the chorus bar (F 89 %) but calls the verse before the first chorus a
"drop" (and the 4-bar build a "verse"), the breakdown after it a "build" and the second verse a "drop": 11.7 cost / min
from classes, not from timing. On the stored grid every boundary is a beat off (below).

## Grid findings (they cap what any segmenter "on the grid" can do)

Checked per beat at every large bass / drum entry (`tools/features.py` rows, stems):

- **Stored analysed downbeat one beat early:** Don't You Want Me, both versions (3219, 3220). At all 4
  entries checked, beat 1 of the analysed bar is still the old texture and beats 2–4 the new.
- **One beat late:** The Only Way Is Up (3303: the drop is full from 104.998 s = beat 4 of the analysed bar
  55), Waiting (3278: 96.002 s = beat 4 of bar 49). The user's cues sit on the corrected bar line.
- **Wrong tempo:** Rhyme Dust (2258) is stored as 116 BPM (⅔ of 174). Also seen but not in the set: To Ü
  (106.67 vs 160), APT. (99.33 vs 149), Footloose (87 vs 174).
- 5 of 42 truth grids are therefore overrides (`grid.source = truth-override`, `grid_analysed` keeps the
  stored one). `--algo v3own` scores v3 on the stored grids: on those 5 tracks nothing lands on the beat.
- 13 of 42 are tempo-mapped (live drummers and some edits); `analyse_for_grid` falls back to its own constant
  grid there.

## How the anchor set was made (and what it is not)

Not by ear. For each track (research tools in `perform/analysis/eval/tools/`, Python, never at run time):

1. Stems separated with the app's own HTDemucs into a scratch cache (never the user's cache).
2. `features.py`: per-beat level of the mix, the bass / drum / vocal stems, bands, chroma and log-mel, on the
   stored analysed grid (or the override).
3. `sheet.py`: a text sheet, one character per bar: loudness, bass, drums, vocal, highs, novelty, a repetition
   cluster letter, the user's cues as hints, and the list of ≥ 6 dB edges; `--zoom` prints per-beat values.
   The current analysis is *not* on the sheet.
4. Labels written by hand from the sheet into `labels.txt`, with the evidence per track, a confidence, `?` on
   boundaries that are not certain and a second class where two are right. Bar lines were checked per beat
   where the big steps did not fall on beat 1.
5. `build_truth.py` → JSON; `make_review.py` → plots and the review page.

Composition: song 9 (2 country, 4 pop, rock, alternative, 1 R&B-tagged pop-rock), hip hop 3, disco / nu disco 6,
house / tech house 9, EDM / progressive / electro 6, bass 6 (2 DnB, dubstep, trap, 2 future bass), edits 3.
420 boundaries, 79 marked uncertain. Confidence: 12 high, 29 medium, 1 low (Funkytown).

Limits: verse vs chorus in loud pop rests on repetition and on knowing the song's form, not on hearing it;
rap hook vs verse could not be told on one track (tv off: every beat passage is "groove or peak"); candidates
that could not be settled were left out rather than guessed (Somebody Told Me, Feel It Still, Naughty Girl,
Me Myself and I, Lose Control (12/8), Message in a Bottle, Fight For Your Right, Best Friend, Helena Beat, a
mashup with a doubtful grid), which is why R&B and rock are thin.

## Review page

`~/Documents/Summit Sections/review.html` (made by `tools/make_review.py`; plots in `truth/`). Per track: the
truth strip, the analyses under it, mix and stem lanes, the user's cues as hints, the scores and what the
label-free checks flag. Click anywhere to play from there (the page plays the library file in place; nothing
is copied; mp3, m4a and wav load in Chrome and Safari, AIFF only in Safari). Drag a boundary (snaps to bars, ⌥ for beats), double-click to split, change label / class, undo,
and **Export** the corrected track into `sections_truth/overrides/`: from then on that is the truth.

## dsp4 (`agent/secdsp`, `perform/analysis/src/segment/`) — 2026-12-18

A second DSP segmenter behind a switch; v3 stays the default. Design in the module docs (`segment/mod.rs`): bar
features (beat-ordered chroma, MFCC, levels, onsets, kick regularity, vocal spans), harmony and timbre
self-similarity with checkerboard novelty at 2 / 4 / 8 bars, repetition stripes, boundaries by dynamic programming
with a soft 4- / 8-bar length prior and a soft 4-bar phase pass, 1–2 bar pull-backs as their own short build, form
(club / song) from a logistic fit on genre tags, then labels and a label-free self-check per section.

- **Switch:** `segment::set_algo(Algo::Dsp4)`, the `SUMMIT_SECTIONS_ALGO=dsp4` environment variable, or the
  `sections_algo` row in `settings` (`"dsp4"` / `"v3"`, read by the "structure" analyzer). Per call:
  `sections::analyse_with` / `analyse_for_grid_with` / `core_adapter::structure_outputs_with`. Lighting
  (`analyse_pcm`) follows the process-wide choice. Nothing in the app sets it yet.
- **Output:** the same `Analysis.sections` / `boundaries` (every boundary has a confidence and a why) and the same
  `segments` rows; `Analysis.segmenter` adds the form, each section's function (`pre_chorus`, `solo`, `interlude`
  map onto `verse` / `build` / `bridge` kinds), its repetition group and its self-check confidence.
- **Scorer names:** `--algo dsp4` (truth grid), `dsp4own`, `dsp4free`.
- **Lab:** `cargo run --release -p summit_analysis --example segment_lab -- show|plot|check LIST.tsv …` (the label-free
  checks below, on any track list; no truth needed).

Anchor set (42 tracks, a sanity anchor, three settings were chosen with it in view: the novelty percentile, the
level-step floor and the section price):

| group | n | F on beat | F ± 1 bar | peak entry on beat | within a bar | offset (beats) | acc3 | cost / min | build in peak s | peak lit low s | peak missed s |
|---|---|---|---|---|---|---|---|---|---|---|---|
| ALL v3 | 42 | 62 | 72 | 76 | 85 | −0.14 | 77 | 7.72 | 27 | 21 | 805 |
| ALL dsp4 | 42 | 55 | 64 | 86 | 95 | +0.02 | 86 | **5.77** | 53 | 45 | 558 |
| song v3 → dsp4 | 9 | 50 → 65 | 65 → 74 | 58 → 81 | 77 → 90 | −0.48 → +0.01 | 67 → 86 | 10.38 → 6.02 | 8 → 0 | 2 → 0 | 250 → 224 |
| house | 9 | 64 → 45 | 70 → 58 | 89 → 89 | 94 → 100 | +0.13 → +0.14 | 77 → 88 | 7.43 → 4.92 | 4 → 13 | 2 → 4 | 355 → 91 |
| edm | 6 | 75 → 64 | 75 → 69 | 92 → 92 | 92 → 100 | | 81 → 85 | 6.85 → 5.92 | 0 → 17 | 2 → 28 | 38 → 23 |
| disco | 6 | 65 → 63 | 68 → 68 | 75 → 92 | 83 → 100 | | 81 → 87 | 6.78 → 5.30 | 0 → 6 | 0 → 0 | 2 → 31 |
| bass | 6 | 57 → 47 | 64 → 56 | 57 → 83 | 57 → 83 | | 81 → 85 | 5.78 → 6.17 | 0 → 2 | 15 → 14 | 4 → 45 |
| hiphop | 3 | 68 → 33 | 68 → 49 | 75 → 67 | 75 → 92 | | 70 → 78 | 11.12 → 9.52 | 15 → 9 | 0 → 0 | 129 → 132 |
| edit | 3 | 70 → 61 | 73 → 62 | 100 → 100 | 100 → 100 | | 84 → 88 | 4.65 → 3.67 | 0 → 6 | 0 → 0 | 28 → 13 |

- Worse than v3: boundary F (dsp4 makes about 1.3 × the truth's section count: short pull-back builds and extra
  verse / chorus splits count against precision), seconds of build inside a truth peak (53 vs 27) and of a peak lit
  low (45 vs 21), and bass / hiphop are not better. `dsp4own` 6.09, `dsp4free` 5.70 cost / min (v3own 7.76, v3free 8.11).
- Stability on the anchors (F ± 1 beat against the unperturbed run; v3 → dsp4): gain 99 → 99, EQ 94 → 88, trim 89 →
  92, speed 96 → 87. Versions: boundary agreement is lower than v3's (55 / 50 / 81 / 44 % vs 78 / 86 / 100 / 100 %),
  class agreement higher (84–100 % vs 56–96 %).

Label-free checks on 575 library tracks (12 per genre tag with ≥ 9 tracks, 24 untagged, 40 version families;
`segment_lab check`, v3 → dsp4). "Cost" here is a proxy (missed vocal entries and level steps, bars of build past a
lift, peak looks on quiet bars), not the anchor cost; dsp4 uses vocal spans and level steps as evidence, so those two
columns partly measure what it was built to do.

| group | n | proxy cost / min | vocal entry on the bar / ± 1 | level step on the bar / ± 1 | level-step misses early : late | builds ending on a lift | starts kept under perturbation | same label |
|---|---|---|---|---|---|---|---|---|
| ALL | 575 | 1.68 → 1.46 | 45 / 68 → 58 / 87 % | 70 / 86 → 74 / 94 % | 280 : 700 → 472 : 568 | 93 → 92 % | 96 → 92 % | 96 → 93 % |
| club genres | 263 | 2.00 → 1.71 | 45 / 69 → 57 / 87 % | 69 / 86 → 74 / 94 % | 133 : 372 → 221 : 311 | 96 → 92 % | 96 → 93 % | 96 → 94 % |
| song genres | 160 | 1.33 → 1.21 | 46 / 70 → 60 / 88 % | 68 / 84 → 70 / 92 % | 90 : 148 → 136 : 117 | 84 → 94 % | 94 → 90 % | 94 → 91 % |
| mixed / untagged | 152 | 1.49 → 1.28 | 45 / 66 → 61 / 86 % | 75 / 90 → 76 / 95 % | 57 : 180 → 115 : 140 | 95 → 91 % | 96 → 91 % | 97 → 93 % |

- Form against the genre tag: 238 of 263 club-genre tracks called club form, 134 of 160 song-genre tracks song form.
- Versions (186 ordered pairs): section starts found at the same music in the other version 47 → 55 %, with the
  same look 33 → 34 %.
- The self-check is weakly calibrated: by thirds of the track self-check (64 / 70 / 76 %), proxy cost 1.62 / 1.59 /
  1.19 per min; on the anchors, cost 6.9 / 4.9 / 5.6 per min, r = −0.21 (n = 42). It flags implausible forms; it does
  not yet tell a verse / chorus swap.
- Time after decode, one core, mean of 575 tracks: v3 106 ms; dsp4 156 ms (segmenter 0.8 ms, mix vocal detector
  50 ms, the rest is the shared STFT).
- Plots: `~/Documents/Summit Sections/dsp/` (Heads Carolina 3874 and 1952, Don't You Want Me 3220, Tunes Since '89 2035).

## auto: v3 + dsp4 + the structure model, fused (`agent/secfuse`, `perform/analysis/src/fuse.rs`) — 2026-12-18

`sections_algo = "auto"` is the default. One analysis pass (one STFT) runs v3 and dsp4; when the caller has the
structure model's frames (`sections_ml::fetch`) they are a third voter. Settings › Sections: **Auto** (this),
**Analysis** (the same fusion without the model), **Model** (the model's vote outweighs the rest). `v3` and `dsp4`
remain as development values of `SUMMIT_SECTIONS_ALGO`.

### How it decides

1. **Common bar lines.** Every method's sections are put on one set of bar lines (the deck's downbeats when the
   analysis ran on a grid of its own, else the analysis bars).
2. **Boundaries.** All methods' section starts (and, weakly, their phrase cuts) are clustered within 2 bars; the
   bar with the most weight is kept. A bar where the bass or the drums step in or out (stems when there, else the
   mix's bass band) gets a bonus, so a model boundary one bar off a stem entry lands on the entry.
3. **Labels.** Each piece between two boundaries gets the class (edge / groove / build / peak / low) with the most
   weighted votes over its bars. Weights by dsp4's form classifier (audio evidence, not the genre tag): song form
   model 1.6, dsp4 1.0, v3 0.6; club form model 1.0, dsp4 1.05, v3 0.95; no model dsp4 1.0, v3 0.6.
4. **Evidence rules** (each one measured against the level or the stems, each switchable in `fuse::Params`):
   a peak without drums loses its votes; in club form a peak well under the track's loudest bars, or with its
   lead and vocals stripped out, is the groove; in song form a "chorus" where the voice is out and the level is
   under the top is the passage after it; a low part within 1 dB of the top level is not low; an intro / outro
   only at the ends; a build must lead into a peak; the start of a peak is where the level (or, with stems, the
   bass) steps up, bars before that are its build; with stems, the bars before a peak where the bass is pulled
   out of a groove that had it are a build; a method's 1–2 bar pull-back before a fused peak is kept.
5. **Drop 1.** Scored on the fused list; a section a bar or two away is Drop 1; in club form a fused peak that
   runs across a method's Drop 1 (groove and drop voted one peak) is split there, so the Drop 1 cue and a section
   start stay the same moment (tests/dropsync.rs).
6. **Why.** `Analysis.fused` (`fuse::Report`, stored as the `sections_why` blob, `sections.why`): per section the
   deciding method (analysis / model / both / stems), a confidence (vote share and boundary agreement) and each
   method's vote; per track the form, whether the model ran, its stems' source and timings, or why it did not.
   The segment label starts with "decided by the model (84%) · v3 verse · dsp4 chorus · model chorus".

### Labelled anchor set (42 tracks; cost/min, lower is better)

| group | n | v3 | dsp4 | model alone (secml) | **auto** | analysis (no model) | Model setting |
|---|---|---|---|---|---|---|---|
| ALL | 42 | 7.72 | 5.77 | 4.97 | **3.20** | 5.23 | 4.72 |
| bass | 6 | 5.78 | 6.17 | 7.43 | **3.62** | 5.56 | 6.34 |
| disco | 6 | 6.78 | 5.30 | 5.67 | **3.80** | 4.96 | 5.70 |
| edit | 3 | 4.65 | 3.67 | 2.28 | **1.94** | 3.11 | 2.19 |
| edm | 6 | 6.85 | 5.92 | 5.09 | **2.20** | 4.19 | 4.98 |
| hiphop | 3 | 11.12 | 9.52 | 2.42 | **2.42** | 9.14 | 2.42 |
| house | 9 | 7.43 | 4.92 | 5.13 | **3.50** | 4.79 | 5.09 |
| song | 9 | 10.38 | 6.02 | 4.37 | **3.55** | 5.74 | 4.07 |

| | v3 | dsp4 | model alone | **auto** | analysis |
|---|---|---|---|---|---|
| build look inside a peak, s (all 42) | 27.1 | 52.5 | 11.4 | **1.7** | 5.5 |
| peak look on a low part or a build, s | 20.8 | 45.4 | 151.6 | **17.9** | 21.0 |
| peak entries within ±1 beat / ±1 bar | 76 / 85 % | 86 / 95 % | 84 / 87 % | **91 / 96 %** | 79 / 88 % |
| section starts F ±1 beat / ±1 bar | 62 / 72 % | 55 / 64 % | 67 / 74 % | **68 / 76 %** | 56 / 65 % |

Auto is at or under the best single method in every group (hip-hop ties the model), and under v3 on both
"wrong look" seconds. Analysis is at or under v3 and dsp4 in every group; its peak-on-low seconds are 0.2 s over
v3's. Two folds instead of eight: auto 3.45, peak-on-low 42.4 s, so the eight stay.

### Label-free checks on the wider sample (they do not agree with the labels about the model)

`segment_lab check LIST OUT --pair A,B --frames DIR [--params …]` (the proxy cost of the dsp4 section, now with
its parts). 575 tracks for the analyses; 297 of them have cached model frames (`sections_cache`).

| proxy cost / min | v3 | dsp4 | analysis | auto (with the model) |
|---|---|---|---|---|
| 575 tracks | – | 1.46 | **1.34** | – |
| 297 tracks with frames, ALL | 1.60 | 1.52 | **1.34** | 1.68 |
| club genres (138) | 1.72 | 1.70 | **1.48** | 1.71 |
| mixed / untagged (81) | 1.65 | 1.31 | **1.16** | 1.43 |
| song genres (78) | 1.33 | 1.40 | **1.28** | 1.89 |

- **Analysis (fusion without the model) is better than v3 and dsp4 on every label-free measure that matters**:
  builds ending on a lift 92 → 98 %, build bars past the lift 0.11 → 0.06 per track, level steps on the bar
  74 → 77 %, stability under gain / tilt / stretch unchanged (starts kept 92 → 91 %, same label 93 → 93 %).
- **With the model the proxy gets worse (1.34 → 1.68)**, most in song genres. Its parts: "peak look on quiet
  bars" 0.35 → 0.47 per min (songs 0.45 → 0.81: choruses the energy feature calls quiet), level steps one bar off
  0.47 → 0.55, "break look at full level" 0 → 0.05. Versions of one song agree a little more with the model
  (same label 36 → 41 %).
- These two kinds of evidence pull apart and neither is truth: the proxy is built from dsp4's own features
  (bar energy, the mix vocal detector), so it favours whatever follows them; the labels are hints from hand cues.
  The default is Auto because the labelled gain is large in every group (5.23 → 3.20) and the proxy loss is
  small; a user who finds choruses lit on quiet passages can pick Analysis. Weights and rules were chosen where
  both agree or one is flat: the song-form model weight (2.5 → 1.6) and the loud-low rule came from the proxy
  with the anchors flat; nothing was kept that helped the anchors and hurt the proxy.

### Where the model runs (never library-wide)

- **Library queue** (`structure` analyzer, version bump, Settings change): prepared stems only
  (`sections_ml::Stems::Cached`); a track without them gets the fused analysis and a note "the model listens when
  the track is loaded on a deck or a show is made for it". No separation, held while a deck plays like every
  queue job.
- **Deck load** (`sections.ensure`, called by PerformModel.load): one track at a time on its own thread, may
  separate in memory (nothing written to the stems cache), waits while the analysis queue is paused
  (PerformBackgroundHold, Live mode).
- **Show generation**: up to 3 tracks at once may separate; a bigger batch makes every show first with
  `"bulk": true` (prepared stems and kept frames only), then listens track by track (round 2, below). The last 6
  tracks' frames stay in memory and every track's frames are kept on disk, so the model listens to a file once.
- **Failure**: a separation error or no answer from the GPU in 180 s leaves the fused analysis, with the reason
  in the track's why and in Settings for ten minutes; the next load tries again.
- **Time** (M4 Pro, other agents' jobs running): fused analysis about 0.25 s per track after decode; the model
  pass 3.8–11.3 s separation + 6.4–13.2 s model per track under load (5–7 s + 3–6 s on a quiet machine); three
  tracks through `sections.ensure` end to end in 58 s (`perform/ffi/examples/sections_ensure.rs`, scratch DB).
- **Model files**: `~/summit/models/allin1/harmonix-fold{0..7}.onnx` (19 MB), made by
  `perform/ml/tools/sections/export_allin1.py`. `mac/scripts/bundle.sh` ships no ML model (beat_this, CLAP and
  EffNet are read from `~/summit/models` too), so there is nothing to add to the bundle.

### Limits

- The lighting analysis runs on its own bar phase (it is not told the deck's bar line; dropsync moves the drops
  onto the grid afterwards). On its own phase the fusion finds the same peaks but fewer of the short stem-based
  builds (anchors "autofree": peak entries within a beat 77 % against 91 % on the grid).
- "both" in the why means the analysis and the model agree on the class; v3 alone may still disagree (the votes
  are shown).
- The generator's unit-test fixtures use v3's sections (`analysis::analyse_pcm_v3`): they test what the lights do
  with a section list. buildsync, dropsync and the Drop 1 tests run on the fused default.
- Stability of the model path under gain / stretch was not re-measured here (it needs separation per variant);
  secml's numbers for the model alone are in perform/ml/SECTIONS_MODELS.md.

## Song form: rock, pop, alternative (`agent/songalgo`) — 2026-12-19

The report: "The lighting generation for Paramore Miracle did very poorly, it still missed the drops."

### Miracle, end to end (track 2721, 163 BPM, Alternative)

Truth, from the four separated stems per beat (`sections_truth/afffc786eeb04c6d.json`, bar = 1.472 s, bar 0 at
378.75 ms): intro 0–13, verse 13–28 (pre-chorus from 21), **chorus 28–42 (41.61 s)**, verse 42–57,
**chorus 57–72 (84.31 s)**, bridge at full band level 72–91, breakdown 91–95, verse 95–107, a 2-bar drum stop,
**chorus 109–121 (160.87 s)**, tag at chorus level 121–137, outro. What marks a chorus: guitars above 2 kHz
+6 dB and cymbals +3 dB on beat 1. The mix level rises only 1–3 dB: the master is as loud in the verse.

What went wrong, in the order it mattered:

1. **No model, and the analysis alone called chorus 2, the bridge and the tag "verse".** The show came from a
   bulk generation (no prepared stems, so `model_used: false`). dsp4 had the boundaries but ranked choruses by
   loudness, and at equal loudness one 70-bar "verse" ran from 60 s to 163 s. One chorus of three was lit.
2. **The bar line was a beat early.** The active grid is an imported one with its first beat at 0 ms; the song
   opens with a one-beat pick-up. The lighting job takes only the tempo and any beat from the grid and finds the
   bar line itself (`downbeat_phase`), which chose the pick-up. Every section start and hit was one beat early.
3. **Chorus 3 came 7 beats late** (the analysis put it after the stop and the first bar), and with the model,
   chorus 2 came two bars late (the model's boundary at bar 59 outweighed the analysis' at 57).
4. After 1–3 were fixed, the settle pass (`buildsync`) pulled chorus 1 a beat early onto the snare fill.

| Miracle | before | after |
|---|---|---|
| analysis only (what bulk generation runs), cost/min | 11.40 | 1.31 |
| chorus entries lit as a peak within a beat | 1 of 3 on the grid, 0 of 3 in the lighting job | 3 of 3, both |
| peak seconds not lit | 50 | 7 |
| with the model (auto), cost/min | 0.75 (2 of 3 entries) | 0.00 (3 of 3) |
| show: rig level on the first beat of chorus 1 / 2 / 3 against the beat before | hit a beat early / none / none | 92 vs 18 / 57 vs 15 / chorus look from the build's last flash |

Pictures for the user: `~/Documents/Summit Song Drops/` (rig strips before/after at each chorus entry, whole song).

### What changed

- **Fullness** (`segment/mod.rs::fullness`): per bar, dB against the track's body: 0.3 level + 0.4 mids + 0.3 top.
  It separates chorus from verse where loudness does not (anchor choruses: mids +3–5 dB, top +1–3.5 dB).
- **Song-form chorus** (`segment/label.rs::find_chorus`): the repeated sung passage is still the seed, judged at
  its full level; then every sung passage as full as it is lit like it (the second chorus over other chords, a
  bridge at full band level, the tag). Kept under it: the passage right before a chorus that steps up into it
  (the lift needs something to lift from), and a chorus sung over a stripped backing. A group needs two separate
  occurrences, not two adjacent pieces. No arrangement contrast (< 1.2 dB): only the repeated passage, as before.
- **Repetition with a bar of slack** (`span_sim`): a repeat that starts a bar or two off still matches.
  Average-link grouping in song form; club form keeps the old grouping (its numbers are unchanged).
- **Bar line from the backbeat** (`sections.rs::backbeat_parity`): kick on two beats and snare on the other two
  in ≥ 40 % of the loud bars, four times as often as the reverse: a bar cannot start on the snare. A kick on
  every beat says nothing. Bar line right on 25 of 30 constant-grid anchors (21 before, none lost).
- **Fusion** (`fuse.rs`, `early_bars`, song form): one or two bars before a peak that a method already hears as
  chorus, at the chorus' level and a step over the bars before, are the chorus' first bars.
- **Settle** (`lighting/buildsync.rs`): one beat before the bar line with the bigger rise still on the bar line
  is a pick-up, not the entry. Of 206 moves on 119 tracks, 4 are no longer made; the four club drops whose
  bass is fully in a beat early still move.

### Anchor set (cost/min; peak entries within a beat %; peak seconds not lit), before → after

| group (n) | analysis, on the grid | analysis, own bar line | auto (with the model) | auto, own bar line |
|---|---|---|---|---|
| ALL (42) | 5.23 → 4.75; 79 → 80; 552 → 396 | 5.19 → 4.82; 69 → 77; 549 → 369 | 3.48 → 3.35; 89 → 89; 319 → 272 | 3.34 → 3.23; 77 → 84; 303 → 245 |
| song (9) | 5.74 → 4.17; 73 → 85; 220 → 117 | 5.80 → 4.17; 62 → 85; 220 → 117 | 3.67 → 3.45; 84 → 84; 58 → 43 | 3.72 → 3.45; 73 → 84; 59 → 43 |
| hiphop (3) | 9.14 → 7.66; 58 → 50; 139 → 100 | 7.83 → 8.09; 33 → 33; 106 → 42 | 5.95 → 4.80; 75 → 75; 64 → 32 | 5.34 → 4.35; 33 → 33; 47 → 5 |
| disco (6) | 4.96 → 4.96 | 4.91 → 4.96; 75 → 92 | 3.80 → 3.80 | 2.71 → 2.98; 75 → 92 |
| house (9) | 4.79 → 4.79 | 4.79 → 4.72; 69 → 80 | 3.50 → 3.54 | 3.59 → 3.52; 78 → 89 |
| edm (6) | 4.19 → 4.19 | 4.43 → 4.43 | 2.20 → 2.20 | 2.22 → 2.22 |
| bass (6) | 5.56 → 5.27; 65 → 57; 31 → 18 | 5.43 → 5.16; 65 → 57 | 3.62 → 3.62 | 3.61 → 3.59 |
| edit (3) | 3.11 → 3.11 | 3.58 → 3.58 | 1.94 → 1.94 | 2.42 → 2.42 |

Miracle is not in these 42 (it is the 43rd truth file and was tuned on). Per track, analysis on the grid:
I Want It That Way 9.51 → 3.16, Beat It 8.50 → 4.06, Heads Carolina 6.30 → 2.14, California Gurls 2.00 → 0.00,
All of the Lights 11.28 → 7.85. Worse: Free Fallin' 1.43 → 2.79, Bye Bye 9.70 → 10.69 (36 → 14 s not lit, more
wrong elsewhere), Shut Up and Dance 5.27 → 5.73 (its quiet opening chorus is no longer a peak). Unchanged:
I Gotta Feeling 8.98, Low 12.60 → 11.60 (neither has a fuller chorus; the model gets both).

What got worse, plainly: hip-hop entries on the beat without the model stay poor (33–50 %); disco on its own
bar line with the model 2.71 → 2.98 (one track); Waiting (house, sung) auto 2.76 → 3.08, an 8-bar verse now lit
as a chorus; bass, analysis only: one peak entry fewer on the beat (65 → 57 %) at a lower cost.

### Label-free checks (v3 → analysis; 49 song-genre tracks and 40 club-genre tracks, none from the held-out set)

| | song genres, before | song genres, after | club genres, before | club genres, after |
|---|---|---|---|---|
| cost/min (analysis) | 1.43 | 1.39 | 1.31 | 1.29 |
| level step on a section start, ±1 bar | 84 % | 83 % | 93 % | 93 % |
| vocal entry on a section start, ±1 bar | 79 % | 80 % | 85 % | 85 % |
| builds ending on a lift | 79 % of 28 | 90 % of 29 | 99 % of 74 | 99 % of 74 |
| peak look on quiet bars (×2, /min) | 0.41 | 0.34 | 0.34 | 0.32 |
| tracks with at most one peak section | 6 of 49 | 3 of 49 | | |
| share of bars lit as a peak | 24 % | 34 % | | |
| form matches the genre tag | 44 of 49 | 44 of 49 | 36 of 40 | 36 of 40 |

Club genres barely move, as intended. On song genres more of the song is lit as a peak without more peak looks
on quiet bars. These checks cannot say whether the extra peaks are choruses; the held-out set does that.

### Limits

- Bar line: 5 of 30 anchors still wrong (two hip-hop, three club); on the song sample the bar line agrees with
  the analysed grid on 32 of 40 tracks whose grids share a beat lattice. Half-time and swung kits give no backbeat.
- Many song-genre tracks are stored at half tempo (72–85 BPM); nothing here corrects the tempo octave.
- No arrangement contrast (Low, I Gotta Feeling, Free Fallin'): the analysis alone still under-lights; the
  model is the fix, and bulk generation runs without it until the stems are prepared.
- The last chorus is not yet made the biggest peak of the song; all choruses get the same peak treatment.
- `SETTLE_VERSION` was not raised for the pick-up rule (4 moves in 206), so saved shows are not flagged stale.

### Lab tools

`segment_lab bars LIST OUT` (per-bar features), `segment_lab phase LIST` (bar line against the list's downbeat),
`lighting/examples/song_show` (the generation job offline: sections after settle, rig level around given times,
`--strip` for per-fixture colours), `ml/examples/stems_dump`. Traces: `SUMMIT_SEGMENT_TRACE`, `SUMMIT_PHASE_TRACE`.

## Song form, round 2: the model in every batch, the last chorus, half tempo (`agent/songform2`) — 2026-12-20

Round 1 ended with "bulk generation runs without the model until the stems are prepared". That was the largest
gap between what the lab measures and what the user gets: the sections of a batch were the *analysis* column,
the lab's best was the *auto* column.

### 1. A batch now gets the model's view (what changed for the user)

- **Two passes** (`LightModel.generate` → `listenPass`, mac/Sources/Summit/Lighting/LightModel.swift). Pass 1 is
  the old batch: every show from the fused analysis, 0.43 s a track, so the shows are there at once. Pass 2
  listens: for each track the model has not heard, the job separates the stems in memory, runs the model, and the
  show is made again with its own stored settings, seed, locks and set memory (only the sections may differ). Two
  tracks at a time: one's stems are separated on the GPU while the model listens to the other on the CPU.
- **Kept frames** (`perform/ffi/src/sections_model.rs`, `data/cache/sections/<file key>-f8.mf.z`, deflated
  `ModelFrames::to_bytes`, 0.18–0.29 MB a track). Keyed like the stems cache (path, size, modification time) and
  by the fold count. Read before anything else, also by the library queue and the deck load, so a track is
  listened to once; the next show, regenerate, re-analysis or deck load costs nothing extra. The frames used
  right after the listen are the kept ones (rounded the same way), so the first show and later ones agree; the
  frames of the 24 timing tracks were byte-identical one, two and three tracks wide.
- **Visible** (UI first): a bar under "Light shows" while pass 2 runs ("Section model listening: 100 of 300 ·
  about 22 min left", a progress bar, × = stop: every show stays as it is); the toast after pass 1 says how many
  tracks will be listened to and for how long; a toast at the end says how many shows got new sections. A track's
  row shows the job's stage in its tooltip (`JobState.stage`: analyse / stems / model / show). No new track
  starts while a deck plays ("waits while a deck plays"). A show the user edited, regenerated or removed since
  pass 1 is left alone. After a listen the track's library sections and auto cues follow (`sections.ensure`,
  no second listen). If the model cannot listen at all (three failures in a row from the start) the pass stops
  and says why.
- **Time** (M4 Pro, 24 song-genre tracks of 3–5 min, `perform/ffi/examples/bulk_show.rs`, scratch folders):

  | | s a track | 300 tracks |
  |---|---|---|
  | pass 1 (as before: no model) | 0.43 | 2 min |
  | pass 2, one at a time (separation 4.5 s + model 5.5 s) | 9.6–10.3 | 50 min |
  | **pass 2, two at a time (shipped)** | **6.5** | **33 min** |
  | pass 2, three at a time | 6.3 | 31 min |
  | a track whose frames are kept (any later show) | 0.43 | 2 min |

  End to end in a test app on scratch folders (6 tracks, `--param gen:a+b+…`): all six shows remade with the
  model, six frame files kept.
- Not done: a cheaper mix-only model path. The model is trained on four stems; a version on pseudo-stems would
  need its own validation, and the wait is now behind shows that already exist.

What the batch gets, on the anchor set (43 tracks, on the grid; all 43 have frames now — round 1's auto numbers
ran two tracks, All of the Lights and California Gurls, without frames):

| group (n) | before: analysis, cost/min | chorus/drop entries ±1 beat / ±1 bar | peak seconds not lit | after listening: auto, cost/min | entries | not lit |
|---|---|---|---|---|---|---|
| ALL (43) | 4.67 | 80 / 88 % | 403 s | 3.13 | 91 / 96 % | 242 s |
| song (10) | 3.89 | 87 / 90 % | 125 s | 3.20 | 86 / 94 % | 43 s |
| hiphop (3) | 7.66 | 50 / 75 % | 100 s | 2.42 | 92 / 100 % | 2 s |
| disco (6) | 4.96 | 92 / 100 % | 31 s | 3.80 | 92 / 100 % | 31 s |
| house (9) | 4.79 | 85 / 94 % | 93 s | 3.54 | 100 / 100 % | 112 s |
| edm (6) | 4.19 | 86 / 94 % | 25 s | 2.20 | 92 / 100 % | 36 s |
| bass (6) | 5.27 | 57 / 57 % | 18 s | 3.62 | 79 / 79 % | 5 s |
| edit (3) | 3.11 | 83 / 100 % | 13 s | 1.94 | 100 / 100 % | 13 s |

**The section algorithms themselves are unchanged in round 2**: both columns are byte-for-byte what main gives
(checked: analysis, analysisfree, auto, autofree per-group tables identical before and after). So the club
genres are exactly as good as before per column, and better for a batch because the batch moves to the right
column. On the anchors the song group gains little on entries (87 → 86 % on the beat, 90 → 94 % within a bar)
and much on what is lit (125 → 43 s of chorus not lit); on round 1's held-out set the same step was 54 → 71 %.
Worse with the model on single anchors: Heads Carolina 2.14 → 4.53, Shut Up and Dance 5.73 → 8.06, Free Fallin'
2.79 → 3.61, California Gurls 0.00 → 0.90, Sweet But Psycho 0.00 → 0.95, Funkytown 8.15 → 11.06, house "peak not lit" 93 → 112 s.

Label-free, 49 song-genre tracks (analysis → auto, same code as main): cost/min 1.39 → 1.62 (the proxy favours
its own features, as in "auto" above), vocal entry on a start ±1 bar 80 → 83 %, level step ±1 bar 83 → 86 %,
missed entries/steps 0.59 → 0.48, peak look on quiet bars 0.34 → 0.60 per min. 40 club-genre tracks (v3 →
analysis) unchanged from round 1: 1.72 → 1.29.

### 2. Songs whose chorus is not fuller, without the model: not solved, and why

Low (11.60), I Gotta Feeling (8.98), All of the Lights (7.85) stay as they were without the model; with it 2.38,
3.02, 0.69. In Low the hook and the verses run over one unchanged loop: no level, fullness or harmony contrast
for the analysis to hold on to. Telling a sung hook from a rapped verse needs a voice feature the analysis does not have.
Two things were tried and dropped:

- "The sung bars after the last chorus are its tag": on the four anchors where the analysis ends the last chorus
  a few bars early (Miracle, Free Fallin', I Want It That Way, Heads Carolina) those bars are 1.1–9 dB less full
  than the chorus (the song is winding down). A rule strict enough to be safe (≤ 1 dB) fires on none; loosened,
  it lights Miracle's outro as a chorus.
- Song-form fusion weights (model / dsp4 / v3): 1.6 / 1.0 / 0.6 is on a plateau; every other ordering tried
  (1.3/1.0/0.6, 1.6/1.3/0.6, 1.0/1.0/0.6, 1.3/1.3/0.5, 1.6/1.6/0.6) is worse on the anchors (ALL 3.13 → 3.28–3.36,
  hip hop 2.42 → 4.43–4.60); 2.0/1.0/0.6 and 1.6/1.0/0.3 change nothing.

The answer to these songs is the listening pass.

### 3. Tempo octave

How it hurts, measured on 60 song-genre tracks stored under 96 BPM (none chosen by looking at results): the
analysis at the stored tempo finds two or more peak sections on 56; four get at most one. Bars are eight real
beats long at half tempo, so a four-bar chorus is two bars: under the form rules' minimum. Runnin' Down a Dream
(stored 84.95, played at 170): one "drop" of 14 s in 4½ minutes; at 169.9 BPM four choruses and the solo.

What does not work as a detector: the backbeat at twice the tempo alone. Slow songs with busy percussion show
a "kick, snare" alternation on the half beats too (In Your Eyes, Forgiven, Latin Simone); of the stored-vs-
analysed grid pairs in the library, 105 imported grids have an analysed grid at twice the tempo, and that is
wrong as often as right on the ones I know (Stuck in a Moment, Have You Seen Her are slow songs).

What ships (`sections::analyse_with`, off the caller's grid only: the lighting job): a given tempo under 96 BPM,
**and** at most one peak section found, **and** no backbeat on the given beats → the analysis is run again at
twice the tempo and used when the backbeat is clear there (≥ 50 % of the bars, at most a quarter as often the
other way) **and** it finds two or more peaks. On the 60: exactly one track changes (Runnin' Down a Dream, 1 → 5
peaks); none of the 30 control tracks at 96–135 BPM can (the rule needs < 96). The stored grid, the library's
sections and cues are never touched; the show runs on the doubled beats (the warp onto the deck grid spreads
them over the grid's beats between section starts), and its notes say "stored at half tempo: 85.0 BPM given, the
kick and snare alternate at 169.9 BPM …". With the model the rule rarely fires: the model finds the choruses
at the stored tempo (Runnin' Down a Dream after a listen: three choruses at 84.95).

Limits: a half-tempo song without a plain kick/snare backbeat (Sabotage: no backbeat either way; Born For This:
0.58 against 0.16, short of the ratio) stays at its stored tempo. Born For This gets three choruses there
anyway. The lights of such a track pulse on every second real beat.

### 4. The last chorus is the song's biggest peak (`lighting/src/motif/mod.rs::song_climax`)

Before: escalation went up chorus by chorus and stopped at the top step, so from the third or fourth peak on
every chorus had the same look, and all were at full level. Now, in song form (the peaks are choruses; club
drops are untouched): the last chorus of at least 8 bars is the climax (a short tag after it is not), it gets the
top escalation step and full level; the choruses before it are held at 88 % and stay one step under.

| mean rig level per chorus | 1 | 2 | 3 (last) |
|---|---|---|---|
| Miracle, analysis only, before | 67.9 | 73.5 | 74.2 |
| Miracle, analysis only, after | 60.2 | 66.3 | 74.2 |
| Miracle, with the model, before | 68.0 | 68.5 | 84.9 |
| Miracle, with the model, after | 60.3 | 61.9 | 84.9 |

Tests: `lighting/tests/songform.rs` (five choruses and a tag: the last long chorus is the only top step and the
brightest on the rig by ≥ 5 %; two choruses; one chorus and club drops unchanged).

### 5. What got worse in round 1, looked at (analysis only)

- **Free Fallin'** 1.43 → 2.79: two things. The last 4 bars of the final chorus (bars 82–86) are now "verse":
  they are 2.8 dB less full than the chorus, and round 1's fullness rule ends the chorus there. And the
  instrumental at 46–53 is "bridge" (low) where the labels say groove. Chorus 3 is still one bar late (62 for
  61: it starts on an odd bar).
- **Bye Bye** 9.70 → 10.69: chorus seconds not lit fell 36 → 14, but the 8 sung bars before chorus 1 and 2
  (17–25, 50–58) are now a "build" (a pre-chorus lit as a build costs against the labels' "groove"), chorus 2
  starts 3 bars early (58 for 61), and bars 79–86 of the bridge are "verse".
- **Shut Up and Dance** 5.27 → 5.73: the quiet opening chorus (bars 2–10, voice over a stripped backing) is no
  longer a peak, by round 1's own rule; the second chorus runs from the pre-chorus (43 for 48) through the
  instrumental to 66.
- With the model: Bye Bye 10.69 → 5.18; Free Fallin' 2.79 → 3.61 and Shut Up and Dance 5.73 → 8.06 get worse
  again. These two are the anchor set's open cases in song form.

### Pictures and tools

`~/Documents/Summit Song Drops/round2/`: for Miracle, Runnin' Down a Dream and I Gotta Feeling, the rig level
over the whole song with the sections, and the rig strip around each chorus entry; before = release 22's batch
(no model), after = round 2 after the listening pass. Runnin' Down a Dream: one lit passage before, three
choruses and the solo after. I Gotta Feeling: the drop entry at 3:43 on the model's bar.

`perform/ffi/examples/bulk_show.rs` (a batch the way the app runs it, `--bulk`, `--wide N`, scratch folders
only); snapshot hooks `--param shows,listen:100/300[/held]` and `gen:a+b+c` (a batch) on the Lighting screen.

### Limits

- The kept frames take about 0.25 MB a track (1 GB for 4 000 tracks); nothing prunes them yet.
- Pass 2 uses the GPU for 4–5 s a track; it does not start a track while a deck plays but lets the two in flight
  finish.
- The listening pass belongs to the app session: quitting stops it (the shows stay; the tracks already heard
  keep their frames, so the next batch only listens to the rest).
- `SETTLE_VERSION` and the show version were not raised: shows made before are not flagged stale. Regenerate to
  get the last-chorus look.

