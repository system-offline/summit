# Vocal regions

Where in a track a voice is: sung lead, rap, spoken word, or backing / chops. Drawn as a band on the Perform
lanes (zoomed and overview) and in the Grid & Cue editor. Toggle: Perform's mic button next to the zoom buttons
(⌥⌘V); on by default and remembered across launches (`summit.vocals.show`). The editor's "Vocals" label in
the sections strip is the same toggle.

## What you see

- **Band:** a translucent fill under the waveform, a strip along the top edge, and a 1 px edge at each end
  (edges only in the zoomed lanes). Beat lines, cue markers, loops and the playhead are drawn after the
  waveform, so the band never covers them.
- **Colour = kind:** pink lead, orange rap, green spoken, pale pink backing / chops.
- **Opacity = confidence.**
- **Dashed strip and edges = a guess from the mix** (no stems prepared). Solid = from the vocal stem.
- **The "why":** the toggle's tooltip lists, per deck, the regions, kinds, share of the track, the source and
  the analysis time. In the editor, the label reads "Vocals 45% · stem" (or "· guess"), and its tooltip
  gives the same detail.

## Detection (`perform/analysis/src/vocals/`)

Both detectors share one feature pass (`feat.rs`). The audio is box-decimated to about 15 kHz and split into
mid and side. Frames are 512 samples with a 256-sample hop (17.4 ms at 44.1 kHz). For each frame the pass
computes:

- 16 log-band energies (90 Hz – 7 kHz)
- an 8-coefficient cepstrum and its frame-to-frame change (formant motion)
- vocal-band (300–3400 Hz) flatness, energy share, flux and stability
- the side/mid ratio
- voicing and pitch, from the normalised autocorrelation (Boersma window correction)
- pitch jumps

- **Stem (gold):** the source when the track's vocal stem is prepared. The stems cache is read only;
  `perform_ffi` finds `vocals.flac` and `meta.json`.
  - A frame is active when its energy is within about 30 dB of the mix's level. The mix level comes from
    meta `levels_db.vocals`, so demucs bleed in instrumentals stays out.
  - The frame must also be voiced, or be loud enough to be a consonant.
  - Activity is smoothed, then turned into spans with hysteresis. Gaps under 0.7 s are closed and blips
    under 0.3 s are dropped.
- **Mix (a guess):** the source when the track has no stems.
  - A 70→16→1 MLP runs over the mean and standard deviation of each base feature in a ±0.4 s window
    (`model.rs`).
  - It was trained offline by `examples/vocals_lab.rs train` on the stem detector's output for 71 of the
    user's tracks (training IDs below). The weights are Rust constants; there is no ONNX, Python or cloud at
    run time.
  - Threshold 0.7 on the smoothed probability. Confidence is capped at 0.9.
  - Kinds: the mix can't tell rap from singing, so it guesses only two things. Short fragments in a track
    of fragments are labelled backing. Everything else is labelled lead, or rap when the track's genre tag
    says rap or hip hop.
- **Kinds (stem):** long runs are cut into 4–8 s pieces at their quietest frame, and each piece gets a kind
  from its syllable rate, voiced share and level:
  - **backing:** the piece is at least 9 dB under the track's loudest vocal, or it is a short fragment in a
    track made of chops.
  - **rap:** a fast syllable rate. The threshold is lower when most of the track is rap-like.
  - **spoken:** little voicing and a slow syllable rate.
  - **lead:** everything else.

  The rap threshold is the only track-level rule. There's no vocal-activity model in `perform/ml` or
  `~/summit/models`, and none was added.
- **Blob:** `vocals`, JSON (`Vocals`: `version`, `source`, `duration_ms`, `spans[{start_ms, end_ms, kind, confidence,
  source}]`, `coverage`, `elapsed_ms`, `detector`), version `VOCALS_VERSION` = 1.
- **Lazy:** the analyzer runs only from `vocals.get`, when a deck lane or the editor first asks. It is never
  queued by `analysis.queue_missing`.
  - It decodes on its own (`wants_pcm` = false): the vocal stem when there is one (the mix isn't needed),
    otherwise the mix.
- **Upgrade to the stem:** `vocals.get` checks whether stems now exist for a track whose stored spans came
  from the mix; the check is one `meta.json` read. If they do, it re-runs the track and returns
  `"status": "upgraded"`.
  - In Perform, a lane whose deck's stems turn ready asks again once.

### Methods

- `vocals.get {id | uid, compute?: true}` → `{vocals, status: done|computed|upgraded|missing|failed, stems_ready, …}`
- `vocals.collisions {a: {id|uid, position_s, rate?}, b: {…}, bpm, bars?: 16, beats_per_bar?: 4, min_confidence?: 0.5}`
  → `[{start_s, end_s, a_track_s, b_track_s, a_kind, b_kind, severity}]`: where the two decks' vocals will
  overlap in the next N bars. Times are wall-clock seconds from now plus each track's own time. Severity
  is kind weight × confidence.
  - This is the seam for the future collision lane; nothing draws it yet. The Rust function is
    `vocals::collisions(DeckVocals, DeckVocals, horizon_s, min_conf)`.

## Evaluation

Reference: the stem detector on HTDemucs vocal stems, separated into a scratch cache for the evaluation. The
mix detector is scored against it frame by frame (10 ms frames over the span masks). The 12 evaluation tracks
were not in the training set.

| id | genre | track | stem cover | mix cover | P | R |
|---|---|---|---|---|---|---|
| 201 | Pop | Backstreet Boys – I Want It That Way | 91% | 87% | 0.99 | 0.96 |
| 419 | Techno | Boys Noize – Buchla 100 (instrumental) | 3% | 13% | 0.00 | 0.00 |
| 632 | Rap | Kendrick Lamar – HUMBLE. | 90% | 60% | 0.99 | 0.66 |
| 699 | Rock | Tom Petty – I Won't Back Down | 70% | 73% | 0.86 | 0.89 |
| 871 | R&B | Michael Jackson – Thriller | 83% | 81% | 0.95 | 0.93 |
| 1580 | Melodic House & Techno | Framewerk – Metropolis (sparse vocal shots) | 24% | 32% | 0.65 | 0.88 |
| 1982 | Tech House | Joshwa – Work Your Body (chops) | 45% | 37% | 0.89 | 0.72 |
| 2030 | House | KING BOOO! – This Is It | 62% | 54% | 1.00 | 0.87 |
| 2183 | Hip Hop | Lil Baby ft 21 Savage – Outfit | 93% | 94% | 0.99 | 0.99 |
| 2795 | Techno | Rafael Cerato, Charles D – Right Now | 57% | 61% | 0.89 | 0.95 |
| 3064 | Tech House | Sofi Tukker, Mia Moretti – Throw Some Ass (chants) | 25% | 5% | 0.71 | 0.16 |
| 3131 | Drum & Bass | Sub Focus ft Kelli-Leigh – Calling For A Sign | 62% | 48% | 0.98 | 0.75 |

Overall (spans, threshold 0.7): **P 0.90, R 0.84, frame accuracy 0.86**. The threshold sweep:

| threshold | P | R |
|---|---|---|
| 0.5 | 0.81 | 0.91 |
| 0.6 | 0.85 | 0.88 |
| 0.7 | 0.90 | 0.84 |
| 0.8 | 0.94 | 0.78 |

0.7 was chosen because a band where nobody sings costs more trust than a missed line. With the first
20-track training set the numbers were P 0.74, R 0.94; Boys Noize alone read 34% vocal.

Weak spots:

- Chants and spoken hooks over a full house beat (Sofi Tukker, recall 0.16).
- Rap over a sparse 808 beat (HUMBLE, recall 0.66).
- Synth leads in instrumentals: 13% false coverage on Boys Noize, all of it short "backing" fragments.

**What was verified, and how:**

- The stem detector was checked by eye on spectrograms (`vocals_lab plot`, `VOX_PLOT_STEM=1` draws the stem
  itself) for Backstreet Boys, HUMBLE, Thriller, Lil Baby, Joshwa, Sub Focus, Framewerk and Boys Noize.
  - The spans cover the visible vocal energy.
  - Instrumental intros and outros are empty.
  - Bleed on Boys Noize is rejected.
- No listening test was done. The reference is demucs plus the stem detector, not human labels, so the
  P / R figures measure agreement with the stem, not ground truth.
- Kinds have no labelled set. They were checked by genre and by eye:
  - HUMBLE reads rap after its intro, Lil Baby mostly rap.
  - Backstreet Boys, Sub Focus and KING BOOO! read lead.
  - Joshwa's chops read backing; Thriller's quiet intro voices read backing.
  - Thriller's Vincent Price section reads only partly spoken.

## Timing (M-series, 6-minute tracks, release build)

The two runs below were measured while other agents were building.

| step | run 1 mean / max (ms) | run 2 mean / max (ms) |
|---|---|---|
| decode the mix | 197 / 520 | 253 / 682 |
| mix detector | 45 / 66 | 63 / 96 |
| decode the vocal stem (FLAC) | 89 / 143 | 113 / 179 |
| stem detector | 40 / 57 | 52 / 87 |

- The mean per track is well under 0.5 s.
- The longest file (Thriller, a 6-minute m4a) exceeds it on the mix path, because the decode alone is
  0.5–0.7 s.
- The stem path doesn't decode the mix, so it is faster.

## Rendering

- **Perform lanes (Metal):** `VRLane.rects` turns the deck's spans into rects. They go in the "under the
  waveform" batch, and the waveform columns and all markers are drawn on top.
  - Dashes come from two new kinds in the rect shader (4 / 5: dashed along x / y). They are anchored to the
    band's start, so they move with the music instead of shimmering.
  - The store's generation is part of each lane's redraw signature, so an unchanged lane still skips the
    GPU entirely.
  - Off = `nil` bands = no rects and no reads.
- **Grid & Cue editor:** `VRDraw.band` in the SwiftUI canvases, drawn before the waveform.

## Lab

```sh
# lists: id \t genre \t name \t path (paths from the library DB, read only)
VOX_STEMS=<scratch stems cache> cargo run --release -p summit_analysis --example vocals_lab -- train train.tsv
VOX_STEMS=… VOX_SWEEP=1 cargo run --release -p summit_analysis --example vocals_lab -- eval eval.tsv [out_dir]
VOX_STEMS=… [VOX_PLOT_STEM=1] [VOX_DEBUG=1] cargo run --release -p summit_analysis --example vocals_lab -- plot FILE out.ppm
```

- **Evaluation IDs:** 201, 419, 632, 699, 871, 1580, 1982, 2030, 2183, 2795, 3064, 3131.
- **Training IDs:** 53, 150, 268, 641, 766, 900, 948, 1015, 1082, 1235, 1398, 1407, 1696, 1963, 2135, 2842,
  3121, 3748, 3840, 4034, 1029, 2841, 1946, 2466, 2109, 232, 1567, 2122, 294, 506, 1306, 3020, 2024, 1257, 49,
  180, 3183, 3330, 2726, 751, 98, 3673, 604, 637, 2384, 1242, 1682, 639, 3134, 1585, 702, 898, 555, 3689,
  3738, 1502, 1665, 849, 3069, 2824, 996, 3627, 2616, 1017, 2269, 2106, 1780, 1094, 1584, 3281, 3787.
- The stems for both sets were separated with `perform/stems/examples/stems.rs prepare` into a scratch cache
  (`SUMMIT_STEMS_CACHE`), about 9 s a track on the GPU.
