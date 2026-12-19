# Sections from a music structure model

A track's sections (intro, verse, build, chorus/drop, breakdown, bridge, outro) are what the lighting follows.
Summit's own analysis (`summit_analysis::sections`, "v3") finds them from energy and novelty; it is good on club
tracks and poor on songs (a chorus is not louder than a verse). This adds a trained structure model as a second
segmenter behind a switch: Settings › Library database › **Sections** › Model (setting `sections_algo = "ml"`,
or `SUMMIT_SECTIONS_ALGO=ml`). Off by default. No Python and no network at run time.

How segmenters are judged: `perform/SECTIONS_EVAL.md`.

## Which model

| Model | Code | Weights | Needs | Size | Verdict |
|---|---|---|---|---|---|
| **All-In-One** (Kim & Nam 2023, `mir-aidj/all-in-one`) | MIT | `taejunkim/allinone` on Hugging Face, tagged MIT (the model card is empty) | 4 stems (htdemucs) → log-filtered spectrograms | 8 folds × ~300 K parameters; 2.4 MB per ONNX file, 19 MB in all | **Chosen** |
| SongFormer (2025) | CC-BY-4.0 | needs MuQ (weights CC-BY-NC) and MusicFM | two large self-supervised encoders | ~3 GB | Not usable: non-commercial encoder, 150× the size |
| LinkSeg | no licence | – | – | – | Not usable |
| MERT-based probes | – | MERT is CC-BY-NC | – | 95–330 M parameters | Not usable |
| MSAF-style classics (Foote, SF, OLDA, spectral clustering) | MIT/BSD | none | features only | – | Boundaries only, no trained labels; this is what v3 and `agent/secdsp` already do in spirit |

All-In-One reports on Harmonix (8-fold cross-validation) boundary hit rate at 0.5 s F ≈ 0.66 and frame label
accuracy ≈ 0.74; SongFormer reports ≈ 0.70 and ≈ 0.80. The gap is small next to the licence and size gap.

Licence notes, for a commercial release:

- All-In-One code MIT. Weights carry an MIT tag on the Hub and nothing else. Trained on the Harmonix Set
  (annotations MIT; the audio is commercial music the authors did not distribute). **Unverified**: no explicit
  statement from the authors that the weights are MIT; the tag is all there is.
- The spectrogram front end is madmom's (source BSD). madmom's *trained models* are CC BY-NC-SA and are **not
  used**: only the filterbank and STFT arithmetic is re-implemented in Rust.
- The original attention layers come from NATTEN (MIT); they are re-implemented, not linked.
- Stems come from Summit's existing separator (htdemucs; see `perform/stems`). Its weights have no declared
  licence of their own (the demucs repository is MIT); that question exists already and is not new here.
- Other ports seen: `openmirlab/all-in-one-infer` (MIT, PyTorch), `ssmall256/all-in-one-mlx` (MIT),
  `SuzukiDaishi/allinone_onnx` (no licence; not used).

## What the model is

Input: the four stems (bass, drums, other, vocals), each as mono 44.1 kHz → frames of 2048 at hop 441 (100 per
second) → 81 log-spaced bands, 30 Hz–17 kHz, 12 per octave, area-normalised triangles → `log10(1 + x)`.
Shape `[1, 4, frames, 81]`.

Output per frame: beat, downbeat and section-boundary activations, and ten function classes (start, end, intro,
outro, break, bridge, inst, solo, verse, chorus). Eight folds are averaged.

The network is 11 blocks of dilated neighbourhood attention over time plus attention across the stems. NATTEN's
C++ kernels do not export, so `tools/sections/allin1_pure.py` rebuilds them from gathers with the same module
names; the published checkpoints load with `strict=True`.

## Export (build time only)

```sh
cd ~/summit
uv run --project perform/ml/tools/sections python perform/ml/tools/sections/export_allin1.py
```

Downloads the eight checkpoints (1.4 MB each) and writes `~/summit/models/allin1/harmonix-fold{0..7}.onnx`
(2 367 404 bytes each, 19 MB). `--folds 0,1` exports fewer; `--out DIR` writes elsewhere. The tool checks every
graph against PyTorch at three lengths (largest difference seen 8e-6). The project pins torch below 2.8 because
the TorchScript exporter is the one that handles the scripted index helpers.

Without the files the app runs v3 and Settings says so.

## In Rust

| Part | Where |
|---|---|
| Front end (filterbank, spectrogram, stem levels), model run, the reference's own peak picking | `perform/ml/src/allin1.rs` |
| Sessions: one per fold, CPU, 1 thread each, folds side by side | `perform/ml/src/models.rs` ("All-In-One") |
| Decoder: frames → sections on bar lines, lighting classes, confidence, why | `perform/analysis/src/sections_ml.rs` |
| Provider: stems from the cache or separated in memory, then the model | `perform/ffi/src/sections_model.rs` |
| Hook into the structure analyzer and the lighting analysis | `core_adapter.rs` (`structure_outputs_for`), `perform/lighting/src/analysis.rs` |
| `sc_call`: `sections.model`, `sections.set_algo`, `sections.why` | `perform/ffi/src/core_db.rs` |
| Settings row | `mac/Sources/Summit/Settings/SecmlSectionsRow.swift` |

The model pass is a post-pass on v3's analysis: it replaces the sections and boundaries and keeps the grid,
curves, events and Drop 1. `sections.rs` is not touched, so it composes with whatever `agent/secdsp` does there.

### Decoder

The model gives activations at 100 frames a second. The lighting needs sections that start on bar lines.

1. **Evidence per bar line**: the largest boundary activation within half a bar. The bass or the drums coming
   in or going out on a bar line (10 dB, held two bars each side) counts as evidence 0.2 whatever the model
   says: the model misses many of a club track's entries and exits.
2. **Choose boundaries** by dynamic programming over bar lines: evidence minus a price of 0.07 per boundary, a
   small bonus for sections of 8 bars (0.04) or 4 bars (0.02), a penalty under 4 bars. A line with less
   evidence than the price is never chosen.
3. **Function**: the class with the highest mean probability over the section.
4. **Lighting class** from the function and which stems are playing (drums, bass, vocals, each against its own
   usual level): chorus → chorus when the drums play, else breakdown; verse → verse, but drop when the full
   beat plays with no vocal (the model calls a club drop a verse), breakdown when neither drums nor bass;
   inst/solo → drop or chorus when full, verse with drums only, else breakdown; bridge → bridge with drums,
   else breakdown; intro/start → intro; outro/end → outro. There is no separate "solo" class: `SectionKind`
   has none and the lighting matches it exhaustively in about ten files.
5. **Builds**: the bars before a peak where the bass is out (two bars or more, at least 2 dB under the peak),
   or a beatless climb of 3 dB, snapped to 4, 8 or 16 bars.
6. Neighbours of the same class merge; the inner bar lines are kept as `cuts`.

Each section carries a confidence (function probability and boundary evidence) and a sentence saying why, for
example `model: chorus 84% (then verse 7%), drums and bass; bass in on this bar`. The report (`sections_why`
blob, `sections.why`) also holds the evidence per bar line, timings, where v3's Drop 1 sits against the model's
sections, and `bar_phase_note` when the model's boundaries sit a fixed number of beats off the bar lines.

The parameters were set from first principles and from looking at stem levels on a handful of tracks, not fitted
to the labelled set.

## Parity with the published pipeline

Reference: the original code with NATTEN 0.14.6, madmom's spectrogram, torch 2.1.2, 8-fold ensemble
(`tools/sections/reference.py`; the venv recipe is in its docstring section below).

| What | Result |
|---|---|
| ONNX vs the NATTEN-free PyTorch model, 3 lengths, 8 folds | max abs diff ≤ 8e-6 |
| Rust spectrogram vs madmom, same stem WAVs (Heads Carolina, 209 s) | max abs diff 1.3e-5 (values 0–2.5) |
| Rust activations vs the published ensemble, same track | beat 5.6e-6, downbeat 3.7e-6, section 4.3e-6, function 1.9e-5; top function equal on every frame |
| The reference's own segments | identical, all 13 (same times, same labels) |
| `cargo test -p summit_ml --test allin1` (formula inputs, fixture from the published pipeline) | spectrogram 1.3e-5, activations 1.8e-7 |

The cargo test's model half needs the eight files and passes with a note without them.

Reference venv (research only, not in the repo): Python 3.10; `numpy<1.24 cython setuptools<70 wheel
torch==2.1.2`; then with `--no-build-isolation`: madmom from git, `natten==0.14.6`; then omegaconf, hydra-core,
huggingface_hub, librosa, soundfile, scipy, tqdm, matplotlib. Do not install demucs there: it upgrades torch
and breaks NATTEN (`reference.py` stubs the import).

## Speed (M4 Pro; other agents' builds and GPU jobs were running, so these are upper bounds)

| Step | Time |
|---|---|
| Stem separation (htdemucs on MLX), 42 tracks | median 4.6 s, 2.4–12.2 s; 1.2 s per minute of audio |
| Spectrograms, four stems | 0.1 s |
| Model, 8 folds, warm | about 6 s for a 3.5 min track |
| Model, first track of a process | 14–20 s (loading eight sessions) |
| Whole pass through the app's provider, first track, no cached stems (Heads Carolina) | 21.7 s: separation 7.6 s, model 14.0 s |
| Decode onto bars | milliseconds |

**It needs stems first.** With the stems in the cache it costs about 6 s a track; without, 10–18 s. Only two
tracks had cached stems here. Two folds instead of eight changed the class on 3 % of bars and are no faster in
practice with the folds side by side (set `SUMMIT_ALLIN1_FOLDS=2` to try).

Separation can fail when the GPU is busy (seen once: Metal command-buffer timeout with other jobs running).
The provider then returns an error and the track keeps v3's sections, with the reason in the report.

## Results

42 labelled tracks; the labels are a sanity anchor, not ground truth. Scored with
`section_eval --algo json:DIR` on predictions from `examples/sections_ml.rs predict` (truth grids, cached
model output).

### Against the labels, per genre group

Boundary F within one beat / one bar, first-beat hit of peaks, class accuracy (3 classes), lighting cost per
minute (lower is better).

| Group | n | F ±1 beat v3 → model | F ±1 bar | Peak entries ±1 beat | Class acc. | Lighting cost |
|---|---|---|---|---|---|---|
| All | 42 | 62 → **67** | 72 → 74 | 76 → **84** | 77 → **87** | 7.72 → **4.97** |
| song | 9 | 50 → **73** | 65 → 81 | 58 → **94** | 67 → **90** | 10.38 → **4.37** |
| hiphop | 3 | 68 → 67 | 76 → 80 | 75 → **92** | 70 → **96** | 11.12 → **2.42** |
| disco | 6 | 65 → **77** | 69 → 77 | 75 → **92** | 81 → 85 | 6.78 → 5.67 |
| edit | 3 | 70 → 72 | 73 → 77 | 100 → 100 | 84 → 91 | 4.65 → 2.28 |
| house | 9 | **64** → 56 | **78** → 66 | **89** → 74 | 77 → **87** | 7.43 → 5.13 |
| edm | 6 | **75** → 68 | **78** → 73 | **92** → 83 | 81 → 85 | 6.85 → 5.09 |
| bass | 6 | 57 → 61 | 66 → 65 | 57 → 62 | **81** → 78 | **5.78** → 7.43 |

Seconds of the 3 h set lit wrongly, v3 → model: a chorus or drop not lit as a peak 805 → 446; a low section lit
as a peak 21 → 152; a build running into the peak 27 → 11. Mean signed boundary offset −0.14 → 0.00 beats.

Reading it:

- **Songs, hip-hop, disco: the model is clearly better.** This is where Harmonix helps: it knows a chorus from
  a verse when the loudness does not change. Heads Carolina: v3 missed chorus 1 and lit verse 2 as a build; the
  model has all three choruses and the bridge on the labelled bar lines.
- **House and EDM: boundaries are worse than v3**, classes better. The model was trained on pop. It often gives
  a club drop no boundary peak, calls drops "verse" or "inst", and splits long grooves. The stem rules in the
  decoder recover part of it.
- **Bass music (drum & bass, dubstep, trap): no better than v3, cost worse.** Half-time drops and bass that
  lands in the "other" stem defeat both the model and the stem rules.
- The model lights more low sections as peaks (152 s): the price of calling every chorus with drums a peak.

So the honest recommendation is per genre, or a combination: the model for song form, v3 (or `agent/secdsp`)
for club tracks. That switch is not built; today it is one setting for the whole library.

`agent/secdsp` had no finished, scored build when this was written, so there is no comparison with it.

### Label-free checks

| Check | v3 | Model | Note |
|---|---|---|---|
| Form (lengths in multiples of 4 bars) | 92 | 94 | |
| Energy order | 98 | 95 | lower for the model: choruses that are not louder |
| Repetition | 83 | 78 | song 72 → 82; house 91 → 79, bass 91 → 78 |
| Vocal entries and exits get a boundary | 32 | 42 | song 29 → 46 |

Versions of one song (same music should get the same sections; class agreement through the alignment):

| Pair | v3 | Model | The labels themselves |
|---|---|---|---|
| Don't You Want Me, PDM remix vs edit | 68 % | 83 % | 84 % |
| Heads Carolina, original vs remix | 76 % | 100 % | 97 % |
| Tunes Since '89, extended vs original | 70 % | 84 % | 81 % |
| Tunes Since '89, extended vs instrumental | 96 % | 96 % | 100 % |
| Tunes Since '89, original vs instrumental | 56 % | 82 % | 79 % |

Stability: the same track changed and run through separation and the model again (`sections_ml stability`),
9 tracks across song, hip-hop, disco, house, EDM, bass and edit. Share of bars that keep their class / F of
boundaries on the same bar line:

| Change | Class kept | Boundary F | v3 boundary F (all 42) |
|---|---|---|---|
| −6 dB | 97 % | 92 % | 99 % |
| Tilt EQ | 97 % | 97 % | 94 % |
| First bar cut off | 95 % | 88 % | 89 % |
| 2 % faster | 95 % | 88 % | 96 % |
| 2 folds instead of 8 | 97 % | 94 % | – |
| 1 fold instead of 8 | 90 % | 86 % | – |

The least stable track is the bass one (Rumble: 77–86 % of bars keep their class), the most stable the songs.
The model is not gain-invariant (the separator is not), so it is a little less stable than v3 under gain and
speed, and as stable under EQ and trimming.

### The model as a check on the grid

On 39 of the 42 tracks the model's downbeat output agrees with the labelled grid. On three it puts the
downbeat two beats later, with 88–95 % of its downbeat weight there, and its section boundaries sit two beats
after the bar lines too: **Tunes Since '89 (2034), Bye Bye (3875), All Of The Lights (2075)**. Either those
three grids are half a bar off or the model is wrong the same way on both heads; worth a listen. The report
carries this as `bar_phase_note`. Nothing moves the grid on its own.

### Plots

`~/Documents/Summit Sections/ml/`: labels vs v3 vs model, the model's boundary activation and the stem levels
per bar, for Heads Carolina (original and remix), Tunes Since '89 and Don't You Want Me (PDM edit). Made by
`tools/sections/plot_sections.py`.

## Limits and what is not done

- One switch for the whole library; no per-genre choice and no blend with v3.
- No "solo" lighting class.
- Tracks already analysed keep their sections until analysed again.
- The Settings row shows which segmenter is active and why the model cannot run. Each section's reason goes
  where v3's reasons go. There is no separate screen for the per-bar evidence (`sections.why` returns it).
- In the app the provider separates on its own thread with its own copy of the stems model; a process-wide lock
  in `perform_stems::native` keeps it from running at the same time as the stems service. Checked by a test
  that runs the provider end to end, not by a long session in the app.
- The weights' licence rests on a Hub tag (see above).

## Fused with the analysis (2026-12-18)

The model no longer replaces the analysis' sections: its frames are one voter in `sections_algo = "auto"`
(perform/analysis/src/fuse.rs; results and the lazy-separation rules in perform/SECTIONS_EVAL.md, "auto"). The
settings are `auto` | `analysis` | `model`; `sections.set_algo` no longer takes "ml" / "dsp".
