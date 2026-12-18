# Beat Lab: research notes (Lab A)

Goal (user): "absolutely cracked sub-millisecond-perfect beat sync, regardless of what shenanigans goes on in the
song". This file: what the field does (§1), what "sub-ms" has to mean and how to measure it (§2), the designs worth
building (§3), the ground-truth set and how good it is (§4), open questions (§5).
Ground-truth format: `groundtruth/FORMAT.md`.

Sourcing: §1 was compiled by a web-research pass on 2026-12-18. A URL means the page was read; **[unverified]**
means it is from memory or a search summary and was not checked. Numbers in §2–§4 that are not sourced are either
arithmetic shown inline or measured here (and say so).

## 0. Summary

- **Nobody measures what we want.** Every published beat tracker is scored at ±70 ms on 10–23 ms frames against
  tapped annotations that are themselves 30–100 ms off. The tightest evaluation found is ±30 ms. The best neural
  trackers (Beat This!, 2024–26 follow-ups) are the right tool for *which events are beats* (metrical level,
  downbeats, robustness) and are structurally unable to say *where* a beat is to better than a frame.
- **Commercial grids are coarse too.** rekordbox stores beats as integer milliseconds and BPM×100; Mixxx calls 25 ms
  "inaudible"; an NI patent treats < 5 ms as synced. Decoder offsets of 12–50 ms between products are bigger than
  all of that.
- **Sub-ms is reachable, and cheaply, by a second stage the literature doesn't have:** time every drum hit from the
  audio (per-hit onset start on the drums stem, cross-checked on the mix), then fit the grid to those times with a
  robust regression. Measured here on synthetic tracks with analytic truth: per-hit timing has |bias| < 0.1 ms and
  0.01–0.08 ms scatter (§4.2); a grid fitted to 150+ such hits is good to a few µs in phase.
- **A live drummer is not on a grid.** The hits scatter 1–7 ms (median, on the library's band tracks, §4.4) around
  any smooth tempo curve. So "sub-ms" has two
  different meanings that need two products: a smooth grid that is sub-ms against the *pulse* (the average), and
  per-beat anchors (warp) if every hit must line up. That is a product decision, not an algorithm limit (§2.4, §5).
- **Precision of the stored tempo matters as much as phase:** 0.01 BPM at 128 BPM is 23 ms of drift over 5 minutes.
  Grids must carry f64 tempo and be fitted over the whole track.

## 1. State of the art

### 1.1 Beat and downbeat trackers

All use F-measure at ±70 ms, and CMLt/AMLt at ±17.5 % of the inter-beat interval (mir_eval defaults)
— https://mir-eval.readthedocs.io/latest/api/beat.html

| System | Frames | GTZAN beat / downbeat F1 | Licence | Source |
|---|---|---|---|---|
| madmom RNN + DBN (Böck, Krebs, Widmer 2015–16) | 100 fps | 86.4 / 64.0 (as cited by Böck & Davies) | code BSD, **models CC BY-NC-SA** | https://github.com/CPJKU/madmom |
| Böck & Davies 2020, TCN multi-task | 100 fps | 88.5 / 67.2 | not checked | https://program.ismir2020.net/static/final_papers/223.pdf |
| BeatNet 2021 (CRNN + particle filter) | ~46 ms hop (paper), 50 fps (README) | online 75.4 / 46.5; offline+DBN 80.6 / 54.1 | CC BY 4.0 | https://arxiv.org/pdf/2108.03576 |
| Beat Transformer 2022 (demixed input, DBN) | 43 fps | 88.5 / 71.4 (as cited) | MIT | https://arxiv.org/pdf/2209.07140 |
| All-In-One 2023 (Demucs stems, madmom DBN) | 100 fps | Harmonix 95.8 / 91.5 (GTZAN not reported) | MIT | https://arxiv.org/pdf/2307.16425 |
| **Beat This! 2024** (no DBN) | 50 fps | 89.1 / 78.3 | **MIT, code and weights** | https://arxiv.org/html/2407.21658v1 |
| BEAST 2024 (streaming) | not read | 80.0 / 46.8 at < 50 ms latency | not checked | https://arxiv.org/abs/2312.17156 (summary only) |
| BeatFM 2025 (MERT / MusicFM probes) | n/s | 89.5 / 76.7 and 89.1 / 79.6 | not checked | https://arxiv.org/html/2508.09790v2 |
| Gagneré et al. 2025 (contrastive SSL) | 50 fps | 89.6 / 78.3 | code not public | https://arxiv.org/html/2510.25560v1 |
| Masked diffusion 2026 | 50 fps | 89.7 / 79.5 | not checked | https://arxiv.org/pdf/2608.04624 |
| Beat This! Live (Nov 2026, causal) | 50 fps | 87.9 / 73.4 | not checked | https://arxiv.org/pdf/2611.34277 |

What matters for us:

- **Output is quantised to the frame**: 10 ms (madmom's DBN snaps to the activation peak), 20 ms (Beat This!).
  No paper reports sub-frame interpolation accuracy.
- **They are trained to be tolerant of timing error.** Beat This!'s loss max-pools predictions over ±3 frames
  (±60 ms), because "annotations are not precise down to our spectrogram resolution". Böck & Davies widen targets to
  neighbouring frames. A net trained this way has no gradient towards the exact instant.
- GTZAN beat F1 has been flat at 88.5–89.7 since 2020; the gains are in downbeats (67 → 80).
- Hard material stays hard: SMC (expressive, non-percussive) is 54–63 F1 for everyone. "The SMC Blind Spot" (2026)
  finds the failure is confident activation peaks on the wrong transients, not the decoder —
  https://arxiv.org/html/2605.12287
- Demixed input helps a little on average and more on drum-heavy music: Chiu, Su, Yang 2021 report beat F1 0.762 →
  0.774 with a drum/non-drum ensemble; the drum-only branch is worse on average (0.727) but better on HJDB
  (0.906 vs 0.886) — https://arxiv.org/pdf/2106.08685

### 1.2 How precise is the "truth" these are scored against?

- Driedger, Schreiber, de Haas, Müller (ISMIR 2019): raw taps sit 70–110 ms from the audio cue in their example and
  the deviation wanders; one item had a constant −90 ms latency offset; ~25 % of 41 011 taps moved ≥ 40 ms when
  snapped to onsets. At ±30 ms, tracker F1 was 0.45 against corrected taps and 0.20 against raw taps —
  https://www.audiolabs-erlangen.com/content/05_fau/professor/00_mueller/03_publications/2019_DriedgerSHM_BeatAnn_ISMIR_PrintedVersion.pdf
- Davies & Böck (ISMIR 2014): the tolerance that best matches listeners is ±9 % of the beat, not ±17.5 %; scores are
  "somewhat inflated due to the use of artificially generous parameterisations" —
  https://archives.ismir.net/ismir2014/paper/000238.pdf
- Gadermaier & Widmer (ISMIR 2019), orchestral, three annotators: annotation SD 27–68 ms per recording —
  https://arxiv.org/pdf/1910.07394
- GlobalTap (2026): phase offsets ≥ 20 ms on 71 of 145 excerpts — https://arxiv.org/pdf/2611.11137
- Not retrieved: Davies/Degara/Plumbley 2009 (C4DM-TR-09-06), Grosche/Müller/Sapp 2010. **[unverified]**

So the public datasets cannot validate anything under ~30 ms. A sub-ms claim needs its own ground truth: synthetic
audio with analytic onsets, plus real audio annotated from the waveform (§4).

### 1.3 Tempo estimation

- Accuracy1 = within ±4 % (5 BPM at 125!); Accuracy2 also allows ×2, ×3, ÷2, ÷3. GiantSteps Acc1 / Acc2: Böck &
  Davies TCN 0.870 / 0.965; Schreiber & Müller CNN 0.821 / 0.971; Deep Rhythm 0.836 / 0.979; Percival & Tzanetakis
  0.506 / 0.956 — https://program.ismir2020.net/static/final_papers/223.pdf,
  https://ismir2018.ismir.net/doc/pdfs/141_Paper.pdf
- "Accuracy0" (right to the integer BPM) is only 59.8 % on GiantSteps for the CNN (same paper).
- No source reports global-BPM precision anywhere near the 0.001 BPM a DJ grid needs (§2.3). Octave errors (3–5 %)
  are the published problem; precision is ours to solve, and it is easy once beats are timed (regression, §3.3).

### 1.4 Onsets, attack, perception

- Onset detectors are scored at ±25 ms (madmom default) —
  https://madmom.readthedocs.io/en/v0.16/modules/evaluation/onsets.html. SuperFlux / CNN onset papers were not
  retrieved **[unverified]**.
- Physical onset, perceptual onset and perceptual attack time (P-centre) are different instants: a few ms apart for
  a closed hi-hat, 50–100 ms for a bowed string (summary with references to Gordon 1987, Vos & Rasch 1981, Wright
  2008) — https://en.wikipedia.org/wiki/Perceptual_attack_time. Danielsen et al. 2019 (P-centres are distributions,
  narrow for short fast-attack sounds) was read at abstract level only — https://jyx.jyu.fi/handle/123456789/63979
- Precedence effect: below ~2 ms lead/lag two clicks fuse into one image; fusion for clicks 1–5 ms —
  https://en.wikipedia.org/wiki/Precedence_effect. Temporal *order* needs ~17–20 ms (Hirsh 1959, secondary source).
- Not found: Cramér–Rao bounds for sub-sample delay estimation applied to drums; any study of how audible a 1–5 ms
  offset between two kicks is in a DJ mix. **[unverified / gap]** §2.1 does the arithmetic instead.

### 1.5 DJ software

- **rekordbox**: the exported beat grid (PQTZ) is 8 bytes per beat: beat-in-bar, tempo as BPM×100 (u16), time as
  u32 **milliseconds**. So the stored grid is quantised to 1 ms and 0.01 BPM —
  https://djl-analysis.deepsymmetry.org/rekordbox-export-analysis/anlz.html. The manual says only that analysis has
  "Normal" and "Dynamic" modes. In this library every rekordbox grid is constant-tempo: the extra `<TEMPO>` markers
  in `rekordbox.xml` only move the bar line (measured here: marker-to-marker phase jumps ≤ 1 ms on all 1500 tracks
  that have more than one marker).
- **Mixxx** (open source, so the one we can read): Queen Mary `TempoTrackV2` on a complex-spectral-difference
  function, 11.6 ms steps, beats at frame centres; then `beatutils.cpp` fits constant regions: every beat within
  **25 ms** (`kMaxSecsPhaseError`, commented as inaudible and above the detector's 12 ms jitter), ≥ 16 beats, BPM
  snapped to round values —
  https://raw.githubusercontent.com/mixxxdj/mixxx/main/src/analyzer/plugins/analyzerqueenmarybeats.cpp,
  https://raw.githubusercontent.com/mixxxdj/mixxx/main/src/track/beatutils.cpp. A known bug has it ~10 ms late (on
  the falling slope) — https://bugs.launchpad.net/mixxx/+bug/1833171
- **Serato**: BeatGrid tag = markers (f32 seconds + beats to next) and a terminal (f32 seconds + f32 BPM) —
  https://docs.rs/crate/triseratops/latest/source/src/tag/beatgrid.rs. f32 seconds at 300 s is ~0.03 ms resolution.
  DJ 5.0 beta "Lucid Beatgrids" (2026) auto-detects tempo changes —
  https://www.digitaldjtips.com/serato-fixes-its-beatgrids-in-dj-5-0-beta/
- **Traktor Pro 4** flexible beatgrids, **djay** anchors, **Engine DJ** flexible grids: search summaries only
  **[unverified]**. **VirtualDJ**: rigid vs fluid BPM, multiple anchors —
  https://virtualdj.com/manuals/virtualdj/editors/bpmeditor/index.html. **Ableton**: transient analysis + auto-warp,
  undocumented. Mixed In Key, CDJ-3000 on-player analysis: nothing found.
- Patents: Native Instruments US8680388B2 (band-passed beat events, interval histogram, reference-oscillator phase
  fit; tempo error < 0.1 % after a minute; sync "achieved" below ~5 ms) —
  https://patents.google.com/patent/US8680388B2/en. AlphaTheta US11176915B2 (downbeat from snare parity and first
  kick) — https://patents.google.com/patent/US11176915B2/en

### 1.6 Alignment (DTW)

Best reported audio-to-audio alignment: Ewert, Müller, Grosche 2009 (chroma + onset features, 20 ms frames): mean
onset error 34 ms overall, 19 ms on piano, 13–14 ms best piece —
https://www.audiolabs-erlangen.com/content/resources/MIR/SyncRWC60/2009_EwertMuellerGrosche_HighResAudioSync_ICASSP.pdf.
Nothing under 10 ms was found. DTW is a coarse tool here (aligning a breakdown to its repeat), not a precise one.

### 1.7 Decoder offsets

- LAME: encoder delay 576 samples; decoders add 528–529 — https://lame.sourceforge.io/tech-FAQ.txt. AAC priming is
  2112 samples (Apple TN2258) — https://developer.apple.com/library/archive/technotes/tn2258/_index.html
- The "26 ms problem" (pestrela): MP3s with a Xing/INFO header but no valid LAME tag are decoded one frame (26 ms at
  44.1 kHz) apart by rekordbox and Traktor — https://github.com/digital-dj-tools/dj-data-converter/issues/3. Mixxx's
  rekordbox import carries a table of per-decoder offsets of 12–50 ms —
  https://raw.githubusercontent.com/mixxxdj/mixxx/main/src/library/rekordbox/rekordboxfeature.cpp
- Summit: one decoder for everything (`summit_codec`), trims matched to Apple's (`perform/DESIGN.md` › Codecs). All
  ground truth here is in that timeline. An imported rekordbox grid on an MP3 can still be 0 / 26 / 50 ms off; it
  should be re-phased from the audio rather than trusted (§3.6).

### 1.8 What the literature does not have

1. Beat-tracking error distributions in ms against sample-accurate truth.
2. Any tracker with sub-frame output, or an evaluation of one.
3. A convention for *which instant of a kick* a DJ grid marks.
4. The audibility of 1–5 ms kick misalignment.
5. Spline / Kalman smoothing of beat sequences evaluated for precision (Cemgil's Kalman tempogram and the NI
   oscillator exist; no precision numbers) — https://www.doi.org/10.1613/JAIR.1121 (abstract only).

## 2. What "sub-millisecond beat sync" means

### 2.1 The perceptual target: two kicks, offset τ

Two things happen when two kicks are summed τ apart (arithmetic, not sourced):

- **The low end.** For a component at frequency f the sum has gain 2·cos(π f τ). At f = 60 Hz: τ = 1 ms → −0.15 dB,
  2 ms → −0.6 dB, 3 ms → −1.5 dB, 5 ms → −4.6 dB, 8.3 ms → total cancellation. (Two *different* kicks have different
  phases anyway; this is the extra loss from mistiming.) **1 ms keeps the low end intact; 3 ms starts to cost.**
- **The click.** Identical clicks comb with the first notch at 1/(2τ): 1 ms → 500 Hz, 0.25 ms → 2 kHz. From ~2 ms up
  two clicks stop fusing (precedence literature, §1.4) and the attack smears, then flams (~10 ms and up, the range
  where Mixxx and NI consider sync "achieved" is already audible as softening).

So the target for the *relative* error between two decks is **≤ 1 ms, ideally ≤ 0.5 ms**; each grid then needs
**≤ ~0.35 ms RMS** against the same convention (errors add in quadrature), and no shared bias is needed as long as
every track uses the same convention.

### 2.2 The convention: `onset_start/1`

**The beat is the instant the drum hit starts** — the foot of the transient — not the energy peak and not the
P-centre. Reasons:

- Aligning starts aligns the clicks (no flam, no comb). Peaks of different kicks trail their starts by different
  amounts (measured here on the test tracks: 1–6 ms), so aligning peaks misaligns attacks.
- It is the only point that can be located to a fraction of a sample: the peak of a 50 Hz body is flat for
  milliseconds.
- It is what DJ grids aim at. `beats.rs` already carries `CONVENTION = 3.5 ms` (rekordbox's grids sit that much
  before the flux-peak attack, median over 250+ non-MP3 tracks).

Operational definition (exact text in `groundtruth/FORMAT.md`): on the > 1 kHz zero-phase band, the Hilbert envelope
smoothed 0.25 ms; baseline = median 8–2 ms before the rise; the onset is the last upward crossing of
baseline + 10 % of (attack peak − baseline), linearly interpolated. A constant-fraction discriminator: independent
of level, defined on any hit. The 10 % point of a 0.3–0.5 ms attack is 0.05–0.1 ms after its analytic start
(measured in §4.2: −0.04 to +0.02 ms median against the analytic start, in noise).

Limits of the convention, to be honest about:

- A **soft kick** (808, 5+ ms attack, no click) has no sharp foot. Its 10 % point is 1–2 ms after the analytic
  start, and noise moves it by ±1–1.5 ms (measured, `s09`). Such beats carry `soft_attack`, σ ≥ 1 ms. For these the
  relative alignment of the low-band waveform against the track's own kick template is the better tool (§3.2).
- A **clap / layered snare** has several bursts ~10 ms apart; the convention takes the first.
- **Layered kick + snare / kick + bass** that start a few hundred µs apart: the earliest wins.

### 2.3 The error budget for a grid

| Source | Size | Remedy |
|---|---|---|
| Decoder offset between analysis and playback | 12–50 ms if two decoders | one decoder (done) |
| Tracker frame quantisation | 5.8 ms hop today; 10–20 ms for neural trackers | per-hit refinement (§3.2) |
| Flux-peak vs onset-start (which point of the kick) | 1–6 ms, track-dependent | measure the onset start itself |
| **Tempo precision** | 0.01 BPM at 128 BPM = 78 ppm = **23 ms over 5 min**; a "snapped" 128.00 on a 127.93 track = 26 ms over 90 s (`s02`) | fit over all hits; store f64; never snap unless the residual says so |
| Storage quantisation | rekordbox export: 1 ms and 0.01 BPM | keep f64 internally; export per-beat when needed |
| Per-hit timing noise | 0.01–0.1 ms (sampled drums), 0.05–0.3 ms (played, on the stem) | average: σ/√N |
| Live microtiming | 3–15 ms RMS per hit | a different product (§2.4) |
| Playback: deck phase, resampler group delay, buffer latency | engine-side; identical across decks if the resampler is the same | fractional-sample phase align in the engine (§5) |

For 1 ms over a 5-minute track the tempo must be right to 3.3 ppm (0.0004 BPM at 128). Regression over N timed
hits gives that easily: with per-hit σ = 0.05 ms and N = 500 beats, the phase is known to ~0.005 ms and the period to
~1.5·10⁻⁵ ms per beat (σ·√12 / N^1.5).

### 2.4 Three kinds of track, three kinds of truth

1. **Machine tempo** (most of the library): onset = pulse. A constant (or piecewise-constant) f64 grid can be
   exact. Target: |grid − onset| ≤ 0.25 ms on ≥ 95 % of trusted beats.
2. **Steady live** (a band, a click-less drummer): the *pulse* is a smooth curve; hits scatter around it by the
   player's microtiming. A smooth grid is scored against the pulse (target ≤ 1 ms where the pulse itself is known
   that well, see §4.3), and can never be better than the player's scatter against onsets. Syncing such a track to
   a machine track at "sub-ms" means warping it per beat — an audible, artistic change (it removes the feel).
3. **Rubato / holds / fills**: no pulse for a stretch. The right output is "this section is not on a grid" with its
   bounds, per-beat anchors inside it, and a restart after it.

Every truth file carries both `onset` (physical) and `pulse` (smooth) per beat, and sections of these kinds.

### 2.5 Metrics

On beats with an onset and `conf ≥ 0.8`, `sigma_ms ≤ 0.3`, with e = grid beat − onset (nearest grid beat within ±¼
beat):

- **bias** = median(e) (convention offset; should be ~0 and equal across tracks),
- **precision** = 1.4826·MAD(e − bias) and RMS,
- **hit rates** at 0.25 / 0.5 / 1 / 2 / 5 ms,
- **worst** = 99th percentile and max |e|, with the time it happens (a breakdown re-entry, the tempo step),
- the same against `pulse` for smooth grids,
- **drift**: slope of e against time (ms per minute) — a tempo error shows here before it shows in the hit rates,
- the classic F(±70 ms), CMLt, AMLt, so that octave / half-beat errors are counted separately from precision,
- **pair test** (the real product metric): two tracks, tempo-matched by their grids, phase-locked at one beat; the
  distribution of the offset between their trusted onsets over the next 64 beats.

## 3. Designs

### 3.1 Architecture: decide *which* events coarsely, measure *when* precisely

```
decode (summit_codec) ─► coarse beats (±20 ms is plenty)            which events are beats, level, downbeat
        │                  current DP tracker / Beat This!-class net
        ├─► drums stem (HTDemucs, already in the app, ~8–10 s/track)
        ▼
per-hit timing: onset start of the kick/snare nearest each coarse beat   ±0.05–0.3 ms each
        ▼
instrument templates: same sample every time? ─► cross-correlation timing  ±0.01 ms each
        ▼
robust global fit: constant ► piecewise ► spline; breaks; outliers      phase to µs, tempo to < 1 ppm
        ▼
sections + confidence: steady / drift / rubato / no drums; "warp this"
```

The coarse stage and the precise stage fail differently, so they can check each other: a coarse beat with no hit
under it is a no-drum beat (carry the pulse through); hits that sit consistently half a beat off say the coarse
phase is wrong.

### 3.2 Per-hit timing (the part nobody publishes)

- **Constant-fraction onset** (§2.2) on the drums stem, repeated on the mix right at the stem's time as a
  cross-check. Measured here: the HTDemucs drums stem does **not** shift onsets — stem-minus-mix median −0.004 ms,
  MAD 0.014 ms on synthetic; on the real tracks see the per-track `stem_minus_mix_ms` (§4.4). On dense rock the mix
  alone finds < half of the hits (guitars and cymbals fill the > 1 kHz band); the stem finds nearly all.
- **Template (matched-filter) timing**: median of all hits of one instrument (iterated: align, median, re-align);
  each hit is then timed by normalised cross-correlation against it with parabolic peak interpolation.
  - Sampled drums (median ρ ≥ 0.98): 0.009–0.013 ms scatter (measured, `s01`/`s02`). Use the template time.
  - Played drums (ρ 0.7–0.96): the template is *worse* than the per-hit onset (0.4–0.7 ms vs 0.06 ms measured on
    `s04`), because each hit has its own shape. Use the per-hit onset; keep the template as a cross-check.
  - **The template must not define the convention.** Its high band is only the part of the attack that repeats;
    on drums with a noisy attack the template's own "foot" came out 0.45–0.55 ms early (measured). The absolute
    offset has to come from the per-hit onsets (median over the group); the template supplies relative timing only.
- **Soft kicks**: time the low band (30–110 Hz) of each hit against the low-band template (phase of a 50 Hz wave is
  measurable to ~0.1 ms even though its start is not), and pin the absolute offset once per track from the
  best-defined hits. Not built yet; `s09` is the test.
- **No drum on the beat** (half-time, two-step, syncopation): don't snap to whatever is nearest. Time the hits that
  are there (snare on 3, the "and" kicks: these are exact subdivisions in machine music) and let the fit carry the
  beat. `offbeat_onsets` in the truth files are there to test that subdivisions are used, not mistaken for beats.

### 3.3 The global fit

Onset time against beat index is a line for machine music. So:

1. **Constant test**: robust (bisquare) linear regression over all trusted hits. If the residuals are white with
   MAD < ~0.15 ms and show no run structure, the grid is constant: slope = period (f64), intercept = phase.
   Snap the BPM to a round value only if the snapped line still has no drift (slope of residual vs time
   < 0.2 ms/min); `s02` (127.93) is the trap.
2. **Piecewise constant**: breakpoints where the residual changes slope (edits, tempo steps on a downbeat —
   `s08`, the KidCutUp transition track). Segments re-phase independently; the beat count across a break need not be
   an integer (a hold: `s06`).
3. **Smooth curve** (live): beat time as a smoothing spline / local-quadratic fit of onset time against index, or
   equivalently a Kalman (RTS) smoother with state (phase, period) and per-hit measurement noise σ. Local *linear*
   fits are biased on a ramp (−1.8 ms on `s03` at ±8 beats, measured); use a quadratic or a state model with tempo
   velocity. Outliers (ghost notes, fills, flams) are down-weighted by the robust loss, not thresholded.
4. **Model choice per section**, by residual: constant < piecewise < curve < "not on a grid". The scale of the fit
   adapts: ±8 beats where the residual is white, down to ±2 where it is not.
5. **Carrying the pulse through silence**: in machine music a breakdown is an integer number of beats and the kick
   returns in phase; test that (residual after the gap) rather than assume it. In live music, the gap gets a
   widening uncertainty and the grid re-locks on the first hits after it.

The stored grid: f64 per-beat times (≈ 12 KB for 6 minutes, `SCHEMA.md` already allows it), with markers flagged as
transient-anchored; constant sections collapse to one marker.

### 3.4 Votes from the music's own repetition

- **Bar self-similarity**: cross-correlate each bar's drum stem (or the mix) against the median bar of its section;
  the lag is a per-bar phase estimate that uses *all* hits in the bar, including hats and offbeat kicks, and so
  averages over 8–16 events instead of 1. Expected gain ~√10 in played music where single hits are the limit. It
  also catches a grid that is off by a 16th (the correlation peaks at the wrong lag).
- **Repeat alignment for no-drum sections**: a breakdown that reprises the drop's chords can be aligned to it
  (DTW on chroma + onsets, §1.6: tens of ms) — enough to confirm the beat count across it, not to phase it.
- **Subdivision lattice**: fit a lattice at 1/4 beat (or the swung lattice) to *all* drum onsets; the beat phase
  is then constrained by every hit. Swing shows up as a consistent offset of the odd 16ths (`s07`: 62 %).

### 3.5 Confidence and "this is rubato, warp it"

Per section: number of trusted hits, residual MAD against the chosen model, model order needed, largest gap
without a hit, agreement between kick-only and snare-only fits (they should give the same pulse; a constant
difference is a convention offset between instruments, measured and removed), agreement with the coarse tracker.
The UI's "why" view is this table plus the residual plot (onset − grid in ms against time), which is the single
most informative picture: flat line = perfect; slope = tempo error; sawtooth = piecewise grid on a ramp; cloud =
live; step = edit.

Flag `rubato` when a ±2-beat fit is needed, or the inter-beat interval changes > 10 % within 4 beats, or a single
interval exceeds its neighbours by > 25 % (a hold). Those sections get per-beat anchors and an "off-grid" mark so
sync/quantise can refuse or warp deliberately.

### 3.5b Two grids per track (user request, 2026-12-18)

The user wants a static (single-BPM) grid and a dynamic grid for every track, and a switch for which one sync
follows, because dynamic grids "get wildly off" in ambient sections. Both fall out of §3.3 from the same timed hits:

- **static** = the robust straight line through all trusted hits (for a played track: the best constant
  compromise, with its residual plot telling the user where it is out and by how much);
- **dynamic** = the local pulse, **bending only where there are trusted hits**. Across a drumless span it holds the
  tempo and phase implied by the hits on both sides (integer beat count across the span when the two sides agree,
  as in machine music; otherwise a re-lock after the span with the span marked low-confidence). It never follows
  untrusted onsets: that is exactly what sent this ground truth's own pulse half a beat off in the breakdowns of
  *Generate* before the straight-line rule (§4.4).

### 3.6 Other things worth doing

- **Re-phase imported grids from the audio** (rekordbox MP3 offsets 0/26/50 ms; constant grids on live tracks): keep
  the user's BPM level and bar line, re-time the beats.
- **Without stems** (phone, or stems off): the same per-hit method on the mix works for electronic music (it is what
  `s01`–`s03` measure). Separation is needed for dense live mixes only, so run it lazily when the mix-only fit has
  too few trusted hits.
- **A neural coarse stage** (Beat This!, MIT weights) is worth having for metrical level and downbeats on the hard
  tracks (the current tracker picks 131 for a 98 BPM track, 110 for 165, §4.4), not for timing. If one is adopted,
  its output only seeds §3.2.
- **Learned onset-start regression** (a small net on ±10 ms of stem around a hit, trained on synthetic hits with
  analytic starts and on template-timed sampled drums as free labels) could replace the 10 % rule for soft attacks.
  Speculative; only if the low-band template method (§3.2) is not enough.

## 4. Ground truth

Everything is in `groundtruth/`: `FORMAT.md` (schema and conventions), `truth/*.json`, `index.json`,
`synth/gen_synth.py`, `tools/`. No library audio is in the repo: real tracks are referenced by core id and path and
decoded read-only through `summit_codec` (`tools/bl_decode`) into scratch.

### 4.1 The set

- **10 synthetic tracks** (`s01`–`s10`, 90–110 s each, exact truth): constant 128; constant 127.93 with a beatless
  intro and a 32-beat breakdown; a 120→132 ramp; three live-drummer models (±0.8 / 2.5 / 4 % tempo wander, 1.5 / 4 /
  5 ms hit jitter, ghost kicks, tom fills, a ritardando into a 1.37-beat hold); swing with more kick energy off the
  beat than on it and flammed claps; half-time plus abrupt 140→105→140 steps; a soft 6 ms-attack kick under sharper
  offbeat hits, with a sidechain-only intro; 174 BPM two-step with a beatless intro. Rendered at 8× and decimated, so
  hits start at fractional samples; truth is the analytic start.
- **18 real tracks**: 5 Smallpools (AAC); live-played rock with long instrumental passages (Rush *YYZ* and *The
  Camera Eye*, Dave Matthews Band *Pig*, Foo Fighters *Best Of You*, The Police *Walking On The Moon*, Paul Simon
  *Diamonds On The Soles Of Her Shoes*, Gorillaz *5/4*; ALAC); a tape-loop groove (Bee Gees *Stayin' Alive*, MP3);
  live electronic (Daft Punk *Giorgio by Moroder*, and *Around the World / HBFS* from Alive 2007; AAC); an
  instrumental with a non-round tempo (Bonobo *Fire on the Water (Instrumental)*, AIFF); a DJ tempo-transition edit
  (MP3); and one clean machine-tempo control with long breakdowns (Eric Prydz *Generate*, MP3).
  Chosen from the library by: artist (Smallpools); rekordbox grids with many markers; and disagreement between
  rekordbox's BPM and the current analyzer's (9 To 5: 98 vs 131; The Camera Eye: 165 vs 110; Mason Jar: 129.6 vs
  135; Fire on the Water: 72.9 vs 146).
  The library has little purely instrumental live music; the rock tracks above are the closest.

### 4.2 How precise is the annotator? (measured on the synthetic set)

`tools/validate_on_synth.py`: the annotator is seeded with a deliberately wrong grid (every beat 12 ms late plus a
±8 ms wobble) and its output compared with the analytic truth, per trusted beat (`conf ≥ 0.8`, `sigma_ms ≤ 0.3`),
timed on the HTDemucs drums stem with the mix cross-check, exactly as for real tracks:

| track | trusted | median error (ms) | MAD (ms) | p95 abs (ms) | max abs (ms) |
|---|--:|--:|--:|--:|--:|
| s01 constant | 189 | −0.049 | 0.012 | 0.073 | 0.081 |
| s02 breakdown | 171 | −0.067 | 0.024 | 0.102 | 0.107 |
| s03 ramp | 189 | −0.064 | 0.033 | 0.238 | 0.253 |
| s04 live rock | 140 | +0.014 | 0.062 | 0.380 | 1.360 |
| s05 live tight | 115 | +0.001 | 0.083 | 0.591 | 1.270 |
| s06 rubato | 129 | +0.019 | 0.060 | 0.250 | 1.186 |
| s07 swing / syncopation | 133 | −0.018 | 0.047 | 0.163 | 0.262 |
| s08 half-time / steps | 195 | −0.060 | 0.036 | 0.264 | 0.279 |
| s09 soft kick | 8 | −0.338 | 0.050 | 0.748 | 0.753 |
| s10 two-step | 99 | −0.045 | 0.018 | 0.180 | 0.879 |

So a trusted real-track onset is expected to be within **±0.1 ms typically, ±0.6 ms at the 95th percentile, and
about 1.4 ms worst case** of the true onset start, with a bias under 0.07 ms. Caveats: synthetic drums are easier
to separate than real ones, and `s09` shows the method refuses (8 trusted of 169) rather than guesses on soft
kicks. Untrusted onsets are worse (p95 up to 10 ms) and must not be used for sub-ms scoring.

Other measurements:

- **Codecs** (the same synthetic track encoded in scratch, decoded by `summit_codec`, cross-correlated with the
  original): LAME 320 MP3 with header 0.001 samples; Apple AAC 256, ffmpeg AAC 256, ALAC, FLAC 0.001 samples.
  **An MP3 written without a Xing/LAME header comes out 576 samples (13.06 ms) late**: the encoder delay is not in
  the file, and Apple's decoder does the same. It does not hurt grid-vs-playback consistency (same decoder); it does
  mean such a file is 13 ms off any other copy of the same recording.
- **Lossy coding does not move the onset rule**: on the MP3 320 / AAC 256 decodes of `s01` the trusted-onset median
  error is −0.049 / −0.051 ms (WAV: −0.049); on a 192 kbps MP3 of `s04`, +0.015 ms (WAV: +0.017), mix-only.
  (Lab C's −2.7 ms pre-echo bias is for a "6 dB above baseline" foot detector, which is more sensitive to pre-echo
  than a 10 %-of-peak crossing.)
- **The drums stem does not shift onsets**: stem − mix on the same hits, synthetic −0.004 ms median, 0.014 MAD;
  real tracks −0.01 to −0.44 ms median (table below; the large values are dense mixes where the mix-side estimate
  is the noisy one).
- **Lab C's independent check** (`eval/TRUTHCHECK.md`, steepest-slope instant, no template, different band): median
  difference to these onsets within ±0.3 ms on every track with enough trusted beats but one (core1123, low
  evidence), and ±0.035 ms on the synthetic set. Its large single-beat differences on played tracks (5–8 ms) appear
  on the synthetic live tracks too, where the truth is analytic: they are hi-hats near the beat being timed by the
  check, which is why §"Which instrument is the beat" in FORMAT.md exists.

### 4.3 What the pulse is worth

On machine-tempo tracks the pulse is one robust straight line through the trusted onsets, carried through drumless
spans (measured on `s01`/`s02`/`s07`/`s10`: within 0.06–0.15 ms of truth everywhere, including the breakdowns).
On played tracks it is a local quadratic fit (±8 beats, narrowing to ±2 where the residual demands), with automatic
breaks at tempo steps and holds. Its error against the generator's pulse on the synthetic live tracks: MAD 0.8 ms
(1.5 ms jitter), 2.0 ms (4 ms), 2.9 ms (5 ms), worse right at a hold. **So on a played track the pulse is only known
to about ±1–3 ms: a smooth grid cannot be validated to sub-ms on live music by anyone**, because the thing it is
supposed to match is itself an estimate from ~10 noisy hits. Sub-ms scoring on played tracks is against `onset`
(per-beat anchors), not `pulse`.

### 4.4 The tracks

| id | track | codec | BPM (median) | beats | onsets | trusted | median abs(onset − pulse) ms, trusted | tempo | evidence | rekordbox / current-analyzer BPM | share of beats rekordbox's grid is within 60 ms of | stem − mix ms (median / MAD) |
|---|---|---|--:|--:|--:|--:|--:|---|---|---|--:|---|
| core1054 | Daft Punk – Around the World / Harder, | aac | 126.04 | 721 | 528 | 99 | 0.37 | played | ok | 126.02 / 125.994 | 0.184 | -0.0878 / 0.1952 |
| core1079 | Daft Punk – Giorgio by Moroder | aac | 113.19 | 1031 | 873 | 423 | 1.32 | played | ok | 113.18 / 113.185 | 0.611 | -0.0136 / 0.0325 |
| core1123 | Dave Matthews Band – Pig | alac | 121.62 | 842 | 606 | 68 | 18.68 | played | low | 123.2 / 120.745 | 0.274 | -0.0721 / 0.2996 |
| core1466 | Eric Prydz – Generate (Original Mix) | mp3 | 127.00 | 910 | 607 | 355 | 0.03 | machine | ok | 127.0 / 126.995 | 0.0 | -0.0308 / 0.0516 |
| core1547 | Foo Fighters – Best Of You | alac | 130.83 | 558 | 400 | 27 | 4.58 | played | low | 131.0 / 119.655 | 0.29 | -0.4396 / 0.5875 |
| core1705 | Gorillaz – 5/4 | alac | 96.40 | 256 | 185 | 44 | 0.95 | machine | ok | 96.4 / 96.396 | 1.0 | -0.126 / 0.1917 |
| core2491 | Mike Posner & Davi – I Went Back To Ibiza - Kid | mp3 | 102.00 | 412 | 345 | 131 | 0.31 | played | ok | 101.99 / 102.0 | 0.051 | -0.0438 / 0.0721 |
| core2730 | Paul Simon – Diamonds On The Soles Of H | alac | 110.81 | 646 | 522 | 196 | 2.81 | played | ok | 110.68 / 110.181 | 0.356 | -0.019 / 0.0406 |
| core282 | Bee Gees – Stayin Alive (Album Versio | mp3 | 103.57 | 492 | 448 | 211 | 1.76 | played | ok | 103.56 / 103.563 | 1.0 | -0.0405 / 0.0628 |
| core2861 | Rush – YYZ | alac | 140.79 | 624 | 503 | 220 | 5.83 | played | ok | 140.75 / 140.765 | 0.833 | -0.0701 / 0.1238 |
| core2863 | Rush – The Camera Eye | alac | 165.26 | 1824 | 1313 | 353 | 5.37 | played | ok | 165.18 / 109.86 | 0.454 | -0.2979 / 0.4317 |
| core3038 | Smallpools – American Love | aac | 156.90 | 467 | 363 | 101 | 1.19 | played | ok | 156.49 / 157.0 | 0.332 | -0.1456 / 0.2499 |
| core3039 | Smallpools – Killer Whales | aac | 145.54 | 541 | 413 | 137 | 0.42 | played | ok | 145.67 / 143.859 | 0.275 | -0.0667 / 0.2374 |
| core3043 | Smallpools – Mason Jar | aac | 132.03 | 482 | 356 | 65 | 1.49 | played | ok | 129.57 / 135.0 | 0.286 | -0.3651 / 0.524 |
| core3049 | Smallpools – 9 To 5 | aac | 98.00 | 214 | 151 | 59 | 11.41 | played | ok | 98.01 / 131.355 | 0.056 | -0.0351 / 0.095 |
| core3051 | Smallpools – (Submarine) | aac | 144.68 | 471 | 243 | 10 | 4.55 | played | low | 143.43 / 145.0 | 0.24 | -0.8046 / 1.0725 |
| core3246 | The Police – Walking On The Moon | alac | 146.43 | 734 | 505 | 102 | 6.83 | played | ok | 146.31 / 141.235 | 0.29 | -0.0082 / 0.0198 |
| core395 | Bonobo – Fire on the Water (Instrum | pcm | 73.00 | 223 | 201 | 86 | 0.43 | played | ok | 72.93 / 145.992 | 0.049 | -0.0099 / 0.0969 |
| s01_const_edm | synthetic – s01_const_edm | pcm | 128.00 | 190 | 190 | 190 | 0.00 | exact | exact |  /  |  |  /  |
| s02_breakdown | synthetic – s02_breakdown | pcm | 127.93 | 211 | 171 | 171 | 0.00 | exact | exact |  /  |  |  /  |
| s03_ramp | synthetic – s03_ramp | pcm | 126.51 | 209 | 209 | 209 | 0.00 | exact | exact |  /  |  |  /  |
| s04_live_rock | synthetic – s04_live_rock | pcm | 117.69 | 215 | 215 | 215 | 2.75 | exact | exact |  /  |  |  /  |
| s05_live_tight | synthetic – s05_live_tight | pcm | 96.10 | 175 | 175 | 175 | 0.96 | exact | exact |  /  |  |  /  |
| s06_rubato | synthetic – s06_rubato | pcm | 104.41 | 187 | 187 | 187 | 3.13 | exact | exact |  /  |  |  /  |
| s07_swing_synco | synthetic – s07_swing_synco | pcm | 100.00 | 165 | 145 | 145 | 0.00 | exact | exact |  /  |  |  /  |
| s08_halftime_step | synthetic – s08_halftime_step | pcm | 140.00 | 239 | 223 | 223 | 0.00 | exact | exact |  /  |  |  /  |
| s09_soft_sidechain | synthetic – s09_soft_sidechain | pcm | 122.00 | 201 | 169 | 169 | 0.00 | exact | exact |  /  |  |  /  |
| s10_sparse_intro | synthetic – s10_sparse_intro | pcm | 174.00 | 259 | 243 | 243 | 0.00 | exact | exact |  /  |  |  /  |

Reading the table:

- "median abs(onset − pulse)" over trusted hits is the microtiming of the playing. It is a lower bound: the pulse is
  fitted to those same hits, and narrows to ±2 beats where they demand it. 0.03 ms for the machine control
  (*Generate*); 0.3–0.5 ms for sequenced or tightly edited drums (*Killer Whales*, the Alive 2007 track, the
  transition edit, *Fire on the Water*); 1–3 ms for *American Love*, *Mason Jar*, *Giorgio by Moroder*, *Stayin'
  Alive*, *Diamonds*; 5–7 ms for *YYZ*, *The Camera Eye*, *Walking On The Moon*, *Best Of You*; 11–19 ms for
  *9 To 5* and *Pig*, where beat assignment is doubtful (notes in §4.5) and the number is not only the playing.
  Over all onsets (not only trusted) the scatter is larger: 2–12 ms MAD.
- rekordbox's constant grid is within 60 ms of the true beat on 20–35 % of the beats of most live tracks, 5 % on
  *Fire on the Water* (72.93 stored, 73.00 measured: 0.1 % is 176 ms over the track) and *9 To 5*, 0–3 % on
  *Generate* and the transition edit (half a beat out / a different tempo at the start). That is the user's
  "shenanigans": right somewhere, half a beat out elsewhere.
- `evidence: low` tracks have too few trusted onsets for sub-ms claims; use them for robustness (does the grid stay
  on the right beat) only.

Inspected by eye (plots in scratch, `plots/<id>_overview|sample_zoom|flagged|none.png`): the ±3 ms zoom sheet of
*Killer Whales* (48 unflagged hits: the mark sits at the foot of the stem's envelope rise in all but 4 soft kicks);
the overview and flagged sheets of *Generate* (found the drumless-span wander, fixed by the straight-line pulse) and
*YYZ* (the ±10–20 ms scatter is in the consecutive trusted hits themselves, e.g. inter-beat intervals 416, 434, 417
ms at 101–103 s with stem and mix agreeing to 0.04 ms: it is the playing); *Best Of You* flagged sheet (snares
where template and per-hit time differ by 2–4 ms: left untrusted). **Not every flagged beat was resolved by hand**;
flagged beats carry `conf ≤ 0.6` and are excluded from trusted scoring instead. Bar positions and the metrical level
of *9 To 5*, *The Camera Eye* and *Pig* were taken from rekordbox's BPM and not verified by ear.

rekordbox columns are in Summit's timeline: rekordbox and CDJs never trim encoder delay, so its grid is shifted
back by 47.9 ms on AAC and by 529 + LAME delay (+ one 1152-sample frame when the file has a Xing/Info frame,
assumed) on MP3, 0 on ALAC / PCM (`tools/rb_offset.py`, rules from `summit_codec::foreign`; per track in
`rekordbox_offset_ms`). The truth itself never used rekordbox times, only its BPM as a prior and its bar labels;
`bar_pos` and the agreement shares were recomputed with the offset. On *Stayin' Alive* the trusted onsets sit
+22.8 ms from the converted grid, close to one MP3 frame (26.1 ms): that file is probably in the class where
rekordbox does *not* count the Info frame.

Rekordbox grid of core1466 (*Generate*), asked by the coordinator: confirmed from `rekordbox.xml` (read-only) and
the audio. After the timeline conversion (51.2 ms), its grid lines fall 209.5 ms after the kicks (p10–p90 −210.1 to
−209.0 ms; the beat is 472.4 ms), i.e. 0.44 beat off, for the whole track. Kick-band energy by phase within
rekordbox's raw beat peaks at 0.50–0.65. Without the +1 frame assumption it would be 0.39 beat; either way it is
not on the kick. The current analyzer's grid is on the kicks. The transition edit (core2491) shows the same
picture: 265.7 ms (0.45 beat) off, constant.

### 4.5 Known weaknesses of this truth

1. Trusted onsets need the stem and the mix to agree, so they are biased towards hits that are exposed in the mix
   (louder, less masked). Masked hits are `stem_only`, `conf 0.7`.
2. `pulse` on played tracks is ±1–3 ms (§4.3).
3. Soft kicks are refused, not timed.
4. Beat identity comes from a DP tracker with rekordbox's BPM as prior: wrong-level or slipped beats are possible on
   *Pig*, *9 To 5* and *The Camera Eye* (tempo changes, odd metres). `candidate_disagreements` lists where the three
   candidate grids part ways.
5. The current-analyzer candidates were produced by a binary built before the codec timing fix; they are only used
   as coarse candidates and in the agreement shares, which may be slightly pessimistic for AAC.
6. No listening test was done (headless).

## 5. Open questions

1. **Product: what should sync do on a played track?** Options: (a) follow the smooth pulse (±5–10 ms flams against
   a machine track, natural feel); (b) warp per beat to the anchors (tight, changes the feel, needs a good
   stretcher); (c) refuse / warn. The user has since said they want both a static and a dynamic grid per track and a
   switch for which one sync follows; that fits (a)/(b) as "dynamic: pulse" and "dynamic: anchors".
2. **Ambient / drumless sections are where dynamic grids go wrong** (the user's complaint, and what happened in this
   truth before the straight-line fix). Rule proposed: a dynamic grid may only bend where there are trusted hits;
   across a span without them it continues at the tempo on either side and re-locks after, and the span is marked
   low-confidence in the UI. Needs B to implement and C to score (`sections.kind = no_drums`, `pulse_scale`).
3. **Soft kicks**: is low-band template phase good enough (§3.2)? Needs building; `s09` is the test.
4. **Is 1 ms the right audible threshold?** §2.1 is arithmetic. A listening test with two kicks at 0 / 0.5 / 1 / 2 /
   3 / 5 ms would settle the target, and whether onset-start or low-band phase alignment sounds better.
5. **The engine**: is deck phase alignment sub-sample (fractional resampler phase), and is the stretcher's latency
   identical on both decks? Otherwise a perfect grid is wasted. Not examined here.
6. **Downbeats and metrical level** are not part of this truth beyond rekordbox's labels. A neural tracker (Beat
   This!, MIT) may be the best source; its licence and a CoreML/MLX port need checking.
7. **Stem cost**: 8–10 s per track on the GPU (96 s for an 11-minute track). Run only when the mix-only fit lacks
   trusted hits?
8. **Exporting to rekordbox** quantises to 1 ms and 0.01 BPM: per-beat export keeps phase to ±0.5 ms; a constant
   grid exported as one marker drifts (23 ms over 5 min in the worst case). Export per-beat or many markers.
