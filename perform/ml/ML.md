# Summit: ML in the app (no Python)

Status (2026-12-18): built, tested and measured. Crate `summit_ml` (perform/ml), linked into the Mac app through
`perform_ffi --features core` (feature `ml`). Nothing runs Python at run time; Python is used once, at build time, to
export the models.

| Part | Where | State |
|---|---|---|
| Model front ends (CLAP log-mel, MusiCNN mel), ported from HF / essentia | `src/dsp.rs` | Done, bit-level parity |
| ONNX Runtime sessions (CLAP audio, CLAP text, Discogs-EffNet) | `src/models.rs` | Done |
| Track embeddings (6 windows, mean, audition window; EffNet patches) | `src/embed.rs` | Done |
| CLAP text ("search a vibe") | `src/text.rs` | Done |
| Vibe search, similar, suggest, Discover | `src/index.rs` | Done |
| Placing new tracks on the existing map | `src/layout.rs` | Done |
| Analyzer on the core job queue (`embed`), `ml.*` methods, pause | `src/service.rs`, `src/api.rs` | Done |
| FFI routing (`sc_call "ml.*"`), registration in `sc_open` | `perform/ffi/src/core_db.rs` (delimited block) | Done |
| Swift `SoundServices` | `mac/Sources/SummitCoreKit/NativeSoundServices.swift` | Done, not yet the default in `CoreBackend` |
| UI: Settings › Sound features (status, progress, triggers, "why") | `mac/Sources/Summit/Settings/MLSoundSection.swift` | Done |
| Full re-layout (UMAP + HDBSCAN over the whole library) | – | Not ported (see "Left") |
| Beat This! coarse beat tracker (resampler, log-mel, chunking, peak picking, model) | `src/beat_this.rs` | Done, parity measured; the beat-grid analyzer uses it when the model file is installed (see "Beat This") |
| All-In-One structure model (stem spectrograms, 8 folds, sections on bar lines) | `src/allin1.rs`, `perform/analysis/src/sections_ml.rs` | Done, parity measured; opt-in (Settings › Sections), see `SECTIONS_MODELS.md` |

## Runtime per model

| Model | Runtime | Why |
|---|---|---|
| CLAP audio (laion/larger_clap_music_and_speech, HTSAT) | ONNX Runtime, CPU EP, 4 threads | Exact export (cos 1.0 vs PyTorch). CoreML EP measured: no faster (243 ms vs 228 ms per 6 windows; ANE 686 ms) and only 528 of 4760 nodes run in CoreML; dynamic batch fails in the MLProgram path. Keeps everything in Rust, testable with `cargo test`. |
| CLAP text (RoBERTa + projection) | ONNX Runtime CPU + HF `tokenizers` (Rust) with the model's `tokenizer.json` | Identical token ids; ~5–10 ms per query. |
| Discogs-EffNet (bsdynamic-1) | ONNX Runtime CPU | Already ONNX (the Python pipeline ran it with onnxruntime). CoreML EP: same speed (63–64 ms per 64 patches). |

| Beat This! small0 (beats, downbeats) | ONNX Runtime, CPU EP, 4 threads | Same beats as PyTorch. CoreML EP (CPU+GPU): slower on 83 of 88 paired track runs, 2–10 s to load; see "Beat This". |

Core ML from Swift was not used: the analyzers live in the Rust job queue, and a Swift callback would add a second
model host for no measured gain. The `coreml` EP is compiled in and can be tried with `SUMMIT_ML_EP=coreml`.

## Parity with the stored (Python) embeddings

- Decoding is the core's own (symphonia); downmix to mono is **(L + R)/√2**, as `ffmpeg -ac 1` did (getting this
  wrong costs 3 dB in both log front ends and drops CLAP to ~0.988, EffNet to ~0.95).
- Resampling: rubato FFT (Python: ffmpeg swr to 48 kHz, soxr to 16 kHz). Fed the Python's own 48 kHz signal, the
  Rust front ends match to 2e-6 dB (CLAP) and the embeddings to cos 1.0000000 / 0.999996.
- **120 real tracks** (copy of summit-core.db, music read-only): CLAP min 0.9959, p5 0.9980, median 1.0000;
  EffNet min 0.9996, median 1.0000. 120/120 ≥ 0.99 on both. (`cargo run --release -p summit_ml --example ml --
  parity DB 120 11`.) The ignored test `library_parity_100_tracks` checks the same bar.
- Text: 60 queries (incl. Japanese, accents, empty, 300 chars): identical token ids, cos 1.0000 on all.
- Similar (combined space, top 10) vs numpy over the same vectors: 20/21 identical order, the 21st a permutation of
  exact ties (duplicate tracks).

## Speed (M4 Pro, release)

| What | Time |
|---|---|
| Embed one track (CLAP 6 windows + EffNet, after decode) | ~1.0–1.3 s for a 4–7 min track (120-track mean 1.3 s with the stems agent's GPU jobs running alongside) |
| Decode (core) | ~0.2–0.4 s |
| Model load (first use) | CLAP audio ~3–4 s, text ~0.3 s |
| Vibe search (warm, 4 035 tracks) | 5–10 ms median (text model ~5–9 ms + dot products) |
| Similar / suggest | ~2.5 ms |
| Discover | ~14 ms |
| Index build (4 035 × 3 kinds) | first call, cached until `embeddings` changes |
| Place one new track | < 1 ms per space; leave-one-out over 400 tracks 75–260 ms |

## Map placement

New tracks are placed like UMAP's `transform` initialises a point: 15 nearest placed neighbours (cosine, in the
space's embedding), UMAP smooth-kNN weights, weighted mean of their 2D and 3D positions; sub-cluster by weighted
vote, family = that sub-cluster's parent region. Existing points and region names never change.

Leave-one-out against the Python layout (400 tracks per space):

| Space | Sub-cluster agreement | Family agreement | Median position error | Median nearest-neighbour distance |
|---|---|---|---|---|
| combined | 98.0 % | 98.3 % | 0.24 | 0.05 |
| effnet | 96.5 % | 96.8 % | 0.17 | 0.04 |
| clap | 89.8 % | 92.5 % | 0.22 | 0.05 |

(The map spans about ±10.)

## Beat This (neural coarse beat tracker)

`summit_ml::beat_this` is `beat_this.inference.Audio2Beats(checkpoint_path="small0", dbn=False)` without Python:

```rust
pub fn available() -> bool;                                   // the model file is there
pub fn track(mono: &[f32], sample_rate: u32) -> Result<BeatThisOut, String>;
pub fn track_with(mono: &[f32], sample_rate: u32, ep: Ep, threads: usize) -> Result<BeatThisOut, String>;
pub struct BeatThisOut { beats: Vec<f64>, downbeats: Vec<f64>,  // seconds
                         frames: usize, ep: Ep, threads: usize, front_ms: f64, model_ms: f64, total_ms: f64 }
```

Mono → 22 050 Hz → log-mel (1024 / hop 441 = 50 fps, 128 slaney bands 30–11 000 Hz, `ln(1 + 1000·x)`) → model in
chunks of 1500 frames (border 6, "keep first") → peaks (max within ±3 frames, logit > 0, adjacent merged, downbeats
moved onto the nearest beat). Without the model file `available()` is false and `track` returns `Err`; the caller
falls back to the DSP tracker.

**Model file.** `beat_this_small0.onnx` in the models directory (`~/summit/models`, or `$SUMMIT_MODELS`), next to
the others. It reaches a machine the same way CLAP and EffNet do: `*.onnx` is gitignored and nothing puts models
in `Summit.app` (`mac/scripts/bundle.sh` copies none), so it is made once on the Mac that runs the app, by the
models' export script (needs the `beat_this` package and torch — `perform/beatlab/algo/.venv` has them and is used
when the calling Python has not; the `small0` checkpoint is downloaded from CPJKU on the first run):

```
cd ~/summit && uv run --project perform/ml/tools python perform/ml/tools/export_models.py beat_this
```

(`export_models.py` without names makes every model; an existing `beat_this_small0.onnx` is kept. The step runs
`perform/beatlab/algo/export_onnx.py small0 <models>/beat_this_small0.onnx`; the result is byte-identical from run
to run, SHA-256 `afb24968…562cf5a`.) There is no download at run time: an ONNX export of Beat This is not published
anywhere, so a fetch-if-missing like the stems weights' would need the file hosted first.

**Never a silent fallback.** `sc_open` registers the Summit Beat Tracker when the file is there and the DSP
tracker when it is not, and the app says which:
- `sc_call "beatgrid.tracker"` → `{tracker: "sbt" | "dsp", model_path, model_present, restart_needed}` (`tracker` =
  what this open registered; `restart_needed` = the file arrived or went since). Settings › Library database ›
  **Beat grids** shows "Summit Beat Tracker (neural + sample-accurate)" or "Basic tracker — neural model not
  installed" with the expected path and what to do.
- `sc_call "beatgrid.why" {id | uid}` → `{why, analyzer_version, updated_at}`: the track's `beatgrid_why` blob. The
  grid editor shows it under the grid tools: tracker (or "Basic tracker — … gave no usable grid: reason"), class
  (machine-tight / live / unsure), unsure beats, and the static grid's confidence.

Input `spect` float32 [1, 1500, 128], outputs `beat` and `downbeat` logits [1, 1500]. The exported length is
fixed, so a piece shorter than 30 s is padded with silence to 1500 frames (the reference runs the shorter chunk;
the 12 s test signal gives the same beats either way).

**Resampler.** Kaiser-windowed sinc, one filter per output phase (any rational ratio), fitted to soxr HQ's
measured 44.1 → 22.05 kHz filter (−6 dB at 0.9569 of Nyquist, within 0.03 dB of soxr through the transition
band). The difference to soxr is ~90 dB below the signal.

**Parity (2026-12-18, 44 fixtures in `perform/beatlab/algo/parity`, Python = torch on MPS; torch on CPU gives the
same beats on the 8 tracks checked):**

| What | Result |
|---|---|
| Log-mel, Python's resampled signal → Rust mel | max abs diff 0.0001–0.0002, mean 0.000002–0.000003 (3 tracks) |
| Log-mel, Rust resampler + Rust mel | max 0.0026–0.0028, mean 0.000015–0.000030; all of it in bands 118–127 (above 10 kHz, the resampler's transition band); bands 0–117 mean 0.000002–0.000005 |
| Model, ONNX Runtime vs torch on the same log-mel | logits within 0.0001, identical beats (4 tracks) |
| Beats | 21 578 of 21 579 Python beats have a Rust beat within 10.5 ms (99.995 %), all within 20.5 ms; the one is 20 ms off (core3051). Beat count equal on all 44 tracks |
| Downbeats | 7 617 of 7 618 within 10.5 ms (99.987 %), all within 20.5 ms |
| CPU vs CoreML provider | same beat and downbeat counts and match shares on every track |

(With a generic 120 dB Kaiser design instead of the soxr fit the log-mel differed by up to 0.05 in the top
bands, and 10 beats of 21 579 moved: marginal peaks are that sensitive.)

**Speed (M4 Pro, release, measured while other teams' builds kept the load average at 23–41 on 14 cores, so these
are upper bounds, not the idle figure):**

| Run | Per 4 minutes of audio (mean over 44 tracks) |
|---|---|
| CPU EP, 4 threads (default) | 2.5 s and 3.1 s in two passes (front end 0.07–0.09 s, the rest is the model: 9 chunks) |
| CPU EP, 1 thread | 4.6 s and 5.8 s |
| CoreML EP, CPU+GPU | 3.8 s and 7.6 s; faster than CPU×4 on 5 of 44 tracks in the first pass, 0 of 44 in the second |
| CoreML EP, other compute units (one 4-minute track, best of 5) | all 1.9 s, NE 3.4 s, CPU only 2.9 s, GPU 1.6 s, against CPU EP×4 2.3 s in the same run |

The target (well under 2 s per track) is **not met under this load**; it has not been measured on an idle
machine. The time is in the model itself: per chunk, Softmax 27 %, MatMul 28 %, Gelu 11 %, Conv 10 % (the
front end's attention over 1500 frames per frequency band). Model load: CPU EP 0.4–0.6 s, CoreML 2–10 s.

Default: CPU EP, 4 threads (`SUMMIT_ML_EP=coreml`, `SUMMIT_ML_THREADS=n` and, for CoreML,
`SUMMIT_BT_COREML_UNITS=all|ane|gpu|cpu` override).

Measure: `cargo run --release -p summit_ml --example beat_this_parity -- DIR [id ...] [--runs cpu4,coreml,cpu1]
[--repeat N]` (writes `DIR/<id>.rscoarse.json`). Tests: unit tests in `src/beat_this.rs` (filterbank and log-mel
vs torchaudio, resampler, chunking, stitching, peak picking; no model) and `tests/beat_this.rs` (end to end vs
Python on a synthetic kick pattern; skipped without the model file).

## Job queue

- Analyzer kind `embed` (version 1): decode once (shared with the other analyzers) → CLAP + EffNet → `embeddings`,
  `embedding_windows`, `tracks.preview_ms` if empty → place on the map.
- Tracks shorter than 60 s or longer than 12 min are skipped, as in the Python app.
- At registration, tracks with imported embeddings are marked `done`, so they are never re-embedded.
- `analysis.queue_missing` (what the app calls) also queues missing embeddings; `ml.queue_missing` does only that.
- **Pause:** Live mode stops the analysis queue (which stops embedding). `ml.pause {paused}` /
  `NativeSoundServices.setPaused(_:)` also holds embedding jobs on its own.

## Models (~/summit/models, gitignored)

| File | Size | Licence |
|---|---|---|
| `clap/clap_audio.onnx` | 281 MB | LAION CLAP weights: Apache-2.0 (laion/larger_clap_music_and_speech) |
| `clap/clap_text.onnx` | 501 MB | same |
| `clap/tokenizer.json` | 3.6 MB | RoBERTa tokenizer (MIT) |
| `beat_this_small0.onnx` | 12 MB | Beat This! (CPJKU), code and weights MIT. Made by `export_models.py beat_this` (which runs `perform/beatlab/algo/export_onnx.py`), see "Beat This" |
| `discogs-effnet-bsdynamic-1.onnx` (+ `.json`) | 18 MB | Essentia models: CC BY-NC-SA 4.0 per essentia.upf.edu (not stated in the .json; non-commercial, fine for personal use) |

Export once: `cd ~/summit && uv run --project perform/ml/tools python perform/ml/tools/export_models.py` (uses the
Hugging Face cache; `HF_HUB_OFFLINE=1` works once it's cached). The tool has its own tiny project
(`perform/ml/tools/pyproject.toml`: torch, transformers, onnx) so the repo root has no Python project; uv makes
its venv in `perform/ml/tools/.venv` (gitignored) on first run. This is the only Python left in the app's build, and
it runs once per model change, never at run time. Names pick models: `export_models.py beat_this` makes only that
one (`clap`, `effnet`, `beat_this`); `$SUMMIT_MODELS` moves the output directory, as in the app. The tool's project
has no `beat_this` package, so that step runs in `perform/beatlab/algo/.venv` (see "Beat This"). The models are not
part of `Summit.app`: a new Mac needs this step (or a copy of `~/summit/models`).

ONNX Runtime itself comes from `ort` 2.0.0-rc.15's prebuilt static library (MIT), linked into
`libperform_ffi.a` (the archive grows to ~270 MB; the app binary much less after dead stripping).

## Tests

- `cargo test -p summit_ml` (in `cargo test --workspace`):
  - `tests/index.rs`: similar / suggest / search / Discover / placement / `ml.*` on a synthetic library (no models).
  - `tests/models.rs`: front ends vs Python on a deterministic signal (no models needed); CLAP audio, EffNet and
    text vs Python (fixtures in `tests/fixtures`, made by the Python pipeline's own code); text query median
    < 50 ms (release); **Python absent**: fake `python`/`python3`/`uv`/`pip` on PATH write a marker; a WAV
    library is embedded through the real job queue, placed and searched, and the marker must not exist.
  - `library_parity_100_tracks` (`--ignored`, `SUMMIT_ML_PARITY_DB=copy.db`).
- Swift: `NativeSoundServicesTests` (SummitCoreKitTests): similar / suggest / Discover / placement / status / pause
  through `sc_call`.
- Measurements: `cargo run --release -p summit_ml --example ml -- parity|text|textref|file|bench|api …`.

## Left

- Make `NativeSoundServices` the default `sound` in `CoreBackend` (the Cut-over agent's file; one line:
  `sound: NativeSoundServices(core: core)`), and call `setPaused` from Live mode (redundant while Live mode stops
  the analysis queue, but explicit).
- A full re-layout (UMAP + HDBSCAN families/sub-clusters) is not ported. Placement keeps the map stable as it grows;
  a "rebuild the map" action would need UMAP and HDBSCAN in Rust (no maintained crate matches umap-learn).
- The `rhythm` vectors (70-d) in the database have no producer in the current Python code either; not ported.
- Discogs `styles` were already dropped by the Python app; the EffNet head's activations are ignored.
