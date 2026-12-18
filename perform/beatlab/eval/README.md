# Beat lab evaluation harness (Lab C)

One command, from anywhere:

    perform/beatlab/eval/run.sh                    # leaderboard → RESULTS.md, plots → plots/<track>.png, plots/_cdf_*.png
    perform/beatlab/eval/run.sh --algos sbt,summit_auto --no-plots      # the fast inner loop (a few seconds when cached)
    perform/beatlab/eval/run.sh --only s04,core3039                     # some tracks
    perform/beatlab/eval/.venv/bin/python truthcheck.py                 # independent spot check of the truth → TRUTHCHECK.md
    perform/beatlab/eval/.venv/bin/python selftest.py                   # known-answer tests of the metrics

Everything is cached under `cache/` (gitignored, safe to delete): decoded PCM, predictions, scores. A prediction is
rescored only when its file, the truth file or the metrics change. Music files and `~/Documents/rekordbox.xml` are
only ever read.

## Adding an algorithm (Lab B)

Either of:

1. **Drop predictions** in `beatlab/algo/pred/<name>/<track id>.json` and run `run.sh`. Picked up automatically.
2. **Register a command** in `eval/algos.json`; the harness runs it for every track whose output is missing or older
   than a watched file:

       {"myalgo": {"cmd": ["algo/target/release/myalgo", "{audio}", "{out}"], "watch": ["algo/target/release/myalgo"], "jobs": 8}}

   `{audio}` the original file (decode with `summit_codec`), `{wav}` mono 16-bit PCM of exactly that decode
   (`cache/pcm/<id>.wav`), `{out}` the JSON to write, `{id}`. Paths are relative to `perform/beatlab/`.

Prediction JSON (times in seconds from sample 0 of the `summit_codec` decode):

    {"beats": [0.2137, 0.6824, ...],          // required
     "beat_in_bar": [1, 2, 3, 4, ...],        // optional, same length (1 = downbeat)   or
     "downbeats": [0.2137, 2.0887, ...],      // optional
     "seconds": 1.3}                          // optional: analysis time, shown in the table

Track ids and audio paths: `cache/list.tsv` (written by every run).

## What is measured (`metrics.py`)

- **Phase error** per truth beat: nearest grid line − truth, in ms. Truth = the drum hit's onset start where Lab A
  trusts it (conf ≥ 0.8), else the smooth pulse; also separately against onsets only and pulse only (`on_*`, `pu_*`
  in `cache/results.json`). Median/p95/p99/max over hit beats, bias, and the share of all truth beats within
  0.5 / 1 / 2 / 5 ms (raw, and with the track's own bias removed).
- **Drift**: slope (ms/min), the p95 excursion and the span of the 16-beat rolling median error.
- **Metrical level**: ok / double / half / half_odd / offbeat / triple / third / lost.
- **Downbeats**: F (±70 ms) on downbeat times, and the share of hit beats with the right bar position.
- **Tempo curve**: |estimated / true − 1| of the 4-beat local tempo (median, p95), at the estimate's own level.
- **Two-deck sync** (`sync_flam`): each track as master against up to 4 partners within ±12 % tempo, both grids from
  the same algorithm, 2-minute overlap from 30 % into the master. `lock` = continuous beat sync on the grids;
  `oneshot` = tempo matched and aligned once. Output: the distance between the two tracks' true kicks as heard.
- **Literature**: F-measure, CMLc/CMLt, AMLc/AMLt (mir_eval).
- **Oracles**: `oracle_onset` (truth), `oracle_pulse` (perfect smooth grid), `oracle_const` (best single-tempo grid).

## Baselines

`summit_auto|constant|dynamic` (perform/analysis via `rs/` = `blprep`, which also writes the PCM every other
algorithm reads), `rekordbox` / `rekordbox_raw` (rekordbox.xml `<TEMPO>` markers; `rekordbox` is moved onto our timeline: for MP3
Pioneer's is the untrimmed decode plus 0–2 frames, see `stage_rekordbox`), `madmom_dbn`, `madmom_downbeat`, `beat_this`, `beatnet`, `essentia_multifeature`,
`essentia_degara`, `librosa_dp` (`baselines.py`, in `.venv`; `uv venv --python 3.11 .venv` + the packages in
`requirements.txt`).

## Decoder offsets

Checked, not assumed: `synth.py` encodes one synthetic track to MP3 (LAME), AAC (Apple and ffmpeg), ALAC and AIFF;
`summit_codec` returns all five at 0.00 samples from the original WAV with the same length. Every Python baseline
reads that PCM, so none of them sees a decoder delay.
