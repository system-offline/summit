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
