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

## Runtime per model

| Model | Runtime | Why |
|---|---|---|
| CLAP audio (laion/larger_clap_music_and_speech, HTSAT) | ONNX Runtime, CPU EP, 4 threads | Exact export (cos 1.0 vs PyTorch). CoreML EP measured: no faster (243 ms vs 228 ms per 6 windows; ANE 686 ms) and only 528 of 4760 nodes run in CoreML; dynamic batch fails in the MLProgram path. Keeps everything in Rust, testable with `cargo test`. |
| CLAP text (RoBERTa + projection) | ONNX Runtime CPU + HF `tokenizers` (Rust) with the model's `tokenizer.json` | Identical token ids; ~5–10 ms per query. |
| Discogs-EffNet (bsdynamic-1) | ONNX Runtime CPU | Already ONNX (the Python pipeline ran it with onnxruntime). CoreML EP: same speed (63–64 ms per 64 patches). |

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
| `discogs-effnet-bsdynamic-1.onnx` (+ `.json`) | 18 MB | Essentia models: CC BY-NC-SA 4.0 per essentia.upf.edu (not stated in the .json; non-commercial, fine for personal use) |

Export once: `cd ~/summit && uv run --project perform/ml/tools python perform/ml/tools/export_models.py` (uses the
Hugging Face cache; `HF_HUB_OFFLINE=1` works once it's cached). The tool has its own tiny project
(`perform/ml/tools/pyproject.toml`: torch, transformers, onnx) so the repo root has no Python project; uv makes
its venv in `perform/ml/tools/.venv` (gitignored) on first run. This is the only Python left in the app's build, and
it runs once per model change, never at run time.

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
