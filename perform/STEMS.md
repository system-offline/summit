# Summit: Perform: stems

Goal: live per-deck control of **vocals / drums / bass / inst** in Perform, as in rekordbox 7's STEMS and on the XDJ-AZ
(STEMS pad mode).

Status (2026-12-18): researched, built, tested and measured.

| Part | Where | State |
|---|---|---|
| Separator (in process, no Python) | `perform/stems/native/htdemucs.cpp` (C++ on MLX/Metal), `perform/stems/src/native.rs` | Done (2026-12-18, replaces the Python worker) |
| Python worker (dev fallback) | removed 2026-12-18 with the rest of Summit's Python (in git history) | Gone: `SUMMIT_STEMS_BACKEND` no longer exists |
| Job queue, cache, attaching stems to decks | `perform/stems` (crate `perform_stems`) | Done |
| Deck playback | `perform/engine/src/stems.rs`, plus small hooks | Done |
| C ABI | `perform/ffi/src/stems.rs` (`pe_stems_*`) | Done |
| Swift wrapper | `mac/Sources/PerformEngine/Stems.swift` | Done |
| Perform UI | `mac/Sources/Summit/Perform/PerformStems.swift` | Done |
| XDJ-AZ pads | Mapping noted for the XDJ-AZ agent (§6) | Not wired in by me |

---

## 1. Decision

- **Model: HTDemucs** (Demucs v4 hybrid transformer, 4 stems), the `htdemucs` checkpoint.
- **Runtime: MLX** (Apple's array framework, Metal GPU), **in process**: a C++ port of `demucs-mlx`'s HTDemucs
  (`perform/stems/native/htdemucs.cpp`) against Apple's prebuilt MLX runtime, built by the `perform_stems` crate and
  loaded with dlopen on first use. **No Python at run time** (§1.1). The Python worker that came first is kept only
  as an opt-in dev fallback and the parity reference.
- **When:** separate **offline** (on demand, on load if you turn that on, or in a background batch), cache the result,
  and play the stems in real time from the cache.
- **Speed:** a 5.5–6-minute track separates in about **7–8 s** on this Mac (M4 Pro, 24 GB), the same as the Python
  worker (§3).

### Models

| Model | Stems | Quality (MUSDB18-HQ, mean SDR) | Speed here | Weights licence | Verdict |
|---|---|---|---|---|---|
| **HTDemucs** (Demucs v4) | vocals, drums, bass, other | ~9.0–9.3 dB (with extra training data) | **5.9 s for 5.5 min** (MLX) | Repo is MIT. No separate weights licence was found (trained on MUSDB plus Meta's internal data). | **Chosen.** Best quality for the time, 4 stems that map straight onto rekordbox's, and a mature Apple Silicon port. |
| HTDemucs-ft (4 fine-tuned models) | same | about +0.3 dB over HTDemucs | about 4× slower (~24 s) | same | Not used. Could be a "quality" option later: the worker takes a `model` field and `SUMMIT_STEMS_MODEL` sets it. |
| BS-RoFormer / Mel-RoFormer | vocals (+ 4-stem variants) | ~9.8+ dB (better vocals) | heavier transformer; no maintained MLX 4-stem port | Mixed: some community checkpoints are CC BY-NC-SA, some MIT | Not now. The best vocals, but its 4-stem checkpoints are community-trained, and integrating one is a bigger job. Revisit when one has a maintained Metal port. |
| MDX-Net (KUIELab / UVR) | mostly vocals / instrumental | good on vocals | fast (ONNX) | varies | Not used: mostly 2-stem. |
| Spleeter (Deezer) | 2/4/5 | ~5.9 dB | very fast | MIT | Not used: clearly worse quality (bleed, "underwater" artefacts). |

All of these are fine for personal use. For HTDemucs the code is MIT and the weights come with the repo.
`demucs-mlx` (MIT) publishes MLX conversions of Meta's checkpoints with pinned SHA-256 digests, and those digests are
checked on download.

### Runtimes on Apple Silicon

Measured or reported numbers for HTDemucs:

| Runtime | Number | Notes |
|---|---|---|
| **MLX (`demucs-mlx` 1.6.1, MLX 0.32.5)** | **55× real time measured here** (328 s of audio in 5.9 s warm, GPU) | The package reports 114× on an M4 Max (40-core GPU). The M4 Pro has a 20-core GPU, about half. The weights load in 0.1 s once cached. **Chosen.** |
| PyTorch MPS (`demucs` 4.1) | reported 42× on an M4 Max (2.6× slower than MLX on the same machine) | Torch is already in Summit's venv. Slower, and part of the STFT falls back to the CPU. |
| ONNX Runtime CPU (`demucs-onnx`) | reported 5× real time on an M4 Pro CPU (RTF 0.20) | Far too slow for "a few seconds". |
| ONNX Runtime + CoreML EP | no measured figure published; first graph compile reported at "5+ min" on an M4 Pro | The STFT/iSTFT have to stay outside the graph. Risky. |
| Core ML conversion (`htdemucs-coreml`) | reported 42× on an M1 Ultra GPU | Would need a Swift or Obj-C host. Comparable speed to MLX, more integration work. |
| candle / ort from Rust | no HTDemucs port; ort means ONNX, as above | Would mean writing the model by hand. |

### 1.1 In process, no Python (2026-12-18)

The first version ran `demucs-mlx` in a Python worker. The user's decision: no Python at run time, everything baked into
the app. Options evaluated for an in-process separator:

| Option | Verdict | Why |
|---|---|---|
| (a) **mlx-rs** (Rust bindings to MLX) + a Rust port | Not usable here | `mlx-sys` 0.7 builds MLX from source with CMake, which compiles the Metal kernels with `xcrun metal`. That tool ships only with Xcode; this Mac has the Command Line Tools only (`xcrun -f metal` fails, verified). No option to link a prebuilt MLX. |
| (b) **mlx-swift** + a Swift port (a `demucs-mlx-swift` exists), called from Rust through a C callback | Not usable here | Same blocker: mlx-swift's SwiftPM target compiles `.metal` sources, which needs Xcode's Metal toolchain. Also splits the separator out of the Rust crate (no `cargo test`). |
| (c) Core ML conversion | Not chosen | Conversion needs coremltools; the STFT/iSTFT and the shift/overlap logic stay outside; a Swift/Obj-C host; no measured gain over MLX. |
| (d) ONNX Runtime + CoreML EP | Not chosen | As above: reported multi-minute first compile, STFT outside the graph, CPU EP 5× real time. |
| **(a′) MLX's own C++ API + a C++ port, inside `perform_stems`** | **Chosen** | Apple publishes MLX prebuilt (the `mlx-metal` wheel on PyPI: `libmlx.dylib`, the compiled kernels `mlx.metallib`, and the C++ headers; MIT). The C++ API mirrors the Python one op for op, so `demucs-mlx`'s model ports line by line, the result runs the same Metal kernels, and the separator stays in the Rust crate (`cargo test` covers it). |

How it fits together:

- `perform/stems/tools/fetch-mlx.sh` downloads the pinned `mlx_metal-0.32.5-py3-none-macosx_14_0_arm64.whl`
  (SHA-256 checked; a wheel is a zip, so curl + unzip, no Python) into `perform/target-mlx/mlx-0.32.5/` (gitignored).
  `build.rs` runs it on the first build if that folder is missing.
- `perform/stems/build.rs` compiles `native/htdemucs.cpp` with the system `c++` into `libsummit_htdemucs.dylib`
  (linked to `libmlx.dylib`; rpath `@loader_path` for the bundle, the fetched runtime for dev) and copies it next to
  the crate's artifacts (`target/<triple>/release/`). If it can't (not Apple Silicon, offline first build), the crate
  still builds and the service reports "native separator not built: …".
- `src/native.rs` dlopens the dylib **on first use** (so MLX and the GPU aren't touched until a track is separated),
  looking at `$SUMMIT_STEMS_NATIVE_LIB`, then `<exe>/../Frameworks/` (the .app), then the build path (`cargo test`,
  `swift build`). `libmlx` finds `mlx.metallib` next to itself.
- The app bundle: `mac/scripts/build-engine.sh` copies the dylib, `libmlx.dylib` and `mlx.metallib` (153 MB) into
  `mac/Engine/lib/`; `mac/scripts/bundle.sh` puts them in `Summit.app/Contents/Frameworks/` (ad-hoc signing with
  `--deep` passes, verified on a test bundle). The engine static library doesn't link MLX, so `Package.swift` is
  unchanged.
- Weights: the same file `demucs-mlx` uses, `~/summit/models/stems/htdemucs.safetensors` (MLX layout, read directly;
  no conversion step). If it's missing it is downloaded once with `/usr/bin/curl` from the demucs-mlx Hugging Face
  repo and checked against the SHA-256 that demucs-mlx pins (`SUMMIT_STEMS_NO_DOWNLOAD=1` turns that off). The
  config JSON next to it is checked against the architecture the port implements.

The port (`native/htdemucs.cpp`, ~900 lines) follows `demucs-mlx` 1.6.1 exactly, including its speed tricks: phased
stride-4 transposed convolutions, fused-GEMM 1×1 convolutions, the DConv chain in channels-last layout, fused QKV
projections with float16 attention (as demucs-mlx's default), the waveform branch on a second GPU stream, and the
forward compiled per batch shape (`mx::compile`). The STFT/iSTFT are torch-compatible (centre reflect padding, periodic
Hann, window-square normalisation). The shift trick uses demucs-mlx's offset for `seed=0` (12623 samples), segments of
7.8 s with 25 % overlap and triangular overlap-add, batches of 2 segments (what demucs-mlx auto-picks on an M4 Pro),
with the GPU running batch k+1 while the CPU overlap-adds batch k.

Everything else stays in Rust (`perform_stems`):

- decoding with the **engine's own decoder**, so the stems line up with the deck sample-for-sample;
- the queue, the cache and the timings; the FLAC encoding (`flacenc`, fixed predictors), levels and residual;
- attaching stems to decks.

Inside the crate, a small `Separator` trait has one implementation, `NativeSeparator`. (The `PythonWorker` dev fallback
was removed on 2026-12-18; it is in git history.)

### Offline or real time

- **rekordbox 7** separates **in real time on the deck**. Preferences › Extensions › STEMS has a "STEMS Analysis
  Process" with a "Prioritize sound quality" mode, needing an Apple M1 or later on a Mac. It offers 3 stems (VOCAL,
  INST, DRUMS) or 4 stems (adds BASS, since 7.2.8), with ACTIVE STEM mute/solo, STEM ISO levels and STEM FX. Reviews
  call its quality "so-so" against the best offline separators. The real-time load is the known cost: the FAQ's
  troubleshooting is about dropouts and buffer sizes.
- **The XDJ-AZ** does not separate audio itself. Its STEMS pad mode is a controller page (SHIFT + the beat-loop pad mode
  button) for software stems: rekordbox, Serato and VirtualDJ. In rekordbox the pads drive ACTIVE STEM.
- **Summit: offline, cached.**
  - HTDemucs needs about 8 s of context per segment, so a real-time version means either a lighter, worse model or
    seconds of latency.
  - Offline, the full model runs at GPU speed once per track. Playback then costs about what plain playback costs
    (measured below) and can never drop out because of separation.
  - The price is a short wait the first time. "Prepare stems automatically when loading" hides it, and batches can be
    prepared ahead from the browser.

---

## 2. How it works

```
 Perform UI ── right-click › Prepare stems / deck "Prepare stems" / auto on load / batch
      │ pe_stems_prepare / pe_stems_deck_loaded
      ▼
 perform_stems (Rust, job runner thread)              libsummit_htdemucs.dylib (C++, MLX/Metal; dlopen'd once)
   queue (on-demand first, batch after; batch held   ─► shd_separate: segments ─► HTDemucs forward (GPU)
   while paused) ─► decode with the engine's decoder     ─► overlap-add, progress per batch, cancel flag
   ─► 44.1 kHz (rubato) ─► f32 in memory ──────────────►  ◄─ 4 stems, planar f32
   ─► scale, 3 × FLAC (flacenc, parallel), levels, residual ─► meta.json
   ─► cache  ~/summit/data/cache/stems/<fnv(path|size|mtime)>/
      │ deck ready + stems ready
      ▼
 decode 3 FLACs (parallel) ─► engine rate ─► StemSet (i16) ─► Msg::Stems ─► deck (audio thread)
```

**Cache.** For each track there is a directory with:

- `vocals.flac`, `drums.flac`, `bass.flac`: 16-bit, 44.1 kHz, scaled by `scale ≤ 1` so nothing clips;
- `meta.json`: the "why" data (model, device, decode/separate/encode/total ms, sizes, per-stem level vs the mix, Demucs
  residual).

Notes:

- The key is the file's path, size and mtime, so a changed file gets new stems.
- Music files are only opened for reading.
- **Inst is not stored.** The engine derives it as mix − vocals − drums − bass. That saves 25 % of the disk and makes
  the four stems sum to the original **exactly**. Inst therefore holds Demucs' "other" plus its residual (−29 to
  −38 dB below the mix on real tracks).

**Deck playback** (`engine/src/stems.rs`). The deck mixes the stems **at the source**, before varispeed, keylock,
loops and scratch:

```
out = g_inst·mix + (g_vocals − g_inst)·vocals + (g_drums − g_inst)·drums + (g_bass − g_inst)·bass
```

- **Sync is structural.** There is one read head and one stretcher per deck, so the stems can't drift. Seek, loops, hot
  cues, beat jumps, scratch, vinyl brake/start, reverse and keylock apply to all four identically.
- **Mix ↔ stems switching is seamless.** With every gain at 1, the stem coefficients are 0 and the deck runs its normal,
  bit-exact mix path (tested). Muting a stem just moves gains.
- **Click-free.** Every gain change ramps linearly over 12 ms (`STEM_FADE_MS`). While the deck is silent, gains go
  straight to their targets.
- **Real-time rules hold.**
  - Stem sets arrive through the core's lock-free queue (`Msg::Stems`, checked against the load generation).
  - A non-real-time keeper (`stems::keep`, swept by the housekeeping thread) holds a reference to every attached set,
    so the audio thread never frees memory.
  - The keylock priming buffer is preallocated.
- **Memory:** stems are held as i16. That is +189 MB per deck for a 5.5-min track at 48 kHz (the mix itself is
  ~126 MB as f32).

**Commands** (JSON, also typed through the FFI):

```
{"type":"stem","deck":0,"stem":0..3,"action":"toggle|on|off|solo|reset","level":0..1 (optional)}
```

- Stems are numbered 0 vocals, 1 drums, 2 bass, 3 inst.
- `solo` on the soloed stem brings all stems back.
- Stems and pads reset on every load.
- The state shows in `DeckSnap.stems` (`ready`, `active`, `on[4]`, `level[4]`) and in `pe_stems_deck_json`.

---

## 3. Measurements (M4 Pro 14-core, 24 GB, macOS 15; 2026-12-18)

**Native separator (current, 2026-12-18).** Measured while other agents were building (load average 35–120 on 14
cores), so absolute numbers are noisy; Python and native were run interleaved on the same input.

Separate only (`stems -- mix FILE IN.f32`, then `stems -- separate IN.f32 OUT.f32 3` vs demucs-mlx's
`Separator(seed=0).separate_tensor` on the same f32), warm, two runs each:

| Track | Length | Python demucs-mlx | **Native** |
|---|---|---|---|
| BS48 (mp3) | 5:28 | 6.47 / 6.73 s | **6.09 / 6.79 s** |
| Frostbite (aiff) | 5:48 | 7.15 / 7.06 s | **6.79 / 6.85 s** |
| Witch Doktor (m4a, 48 kHz) | 7:23 | 8.72 / 8.91 s | **8.75 / 8.69 s** |

End to end through the service (`stems -- prepare FILE…`: decode + resample, separate, 3 FLACs, meta), one process:

| Track | Decode | Separate | Write FLAC | **Total** | Cache |
|---|---|---|---|---|---|
| Frostbite (first job: includes the model load) | 0.11 s | 6.91 s | 1.27 s | **8.45 s** | 80.2 MB |
| BS48 | 0.33 s | 6.50 s | 0.83 s | **7.74 s** | 69.1 MB |
| Frostbite again | 0.09 s | 6.85 s | 0.50 s | **7.50 s** | 80.2 MB |
| Witch Doktor | 1.30 s | 8.49 s | 0.39 s | **10.26 s** | 80.4 MB |

- **Same speed as the Python worker**, i.e. a 6-minute track in ~8 s end to end. The forward is GPU-bound and both
  run the same MLX kernels; the native path saves the PCM temp file and the worker round trip.
- **Cold:** loading the dylib + MLX the first time after a build took 4.8 s once (dyld + disk), then 0.1–0.2 s; the
  model loads in 0.1–0.3 s. The first separation by a **new binary** pays Metal's one-off kernel compilation
  (11.9 s instead of ~7 s for BS48; 6–7 s extra on a 20 s clip); later processes of the same binary run at warm speed
  from the first job (Frostbite, fresh process: 8.21 s cold vs 8.04–8.30 s warm). The Python worker had the same
  one-off (11.5 s).
- **FLAC:** written in process with `flacenc`, fixed predictors only. Its default LPC search cost 2.3–4 s per track
  under load (0.69 s CPU-parallel per stem); fixed predictors take 0.30 s per stem for ~8 % more bytes (cache
  69–80 MB per track, ~13 MB per minute, vs ~12 with libsndfile). flacenc writes the last block's size as the minimum
  block size, which symphonia rejects ("unexpected end of file"); the crate patches STREAMINFO to min = max.

**Parity with demucs-mlx** (the Python worker, same settings: htdemucs, seed 0, overlap 0.25, fp16 attention): float
stems of both on the same engine-decoded input, residual energy of (native − Python) relative to each Python stem:

| Track | Drums | Bass | Other | Vocals |
|---|---|---|---|---|
| BS48 | −100.3 dB | −80.9 dB | −82.2 dB | −91.1 dB |
| Frostbite | −100.7 dB | −95.0 dB | −91.7 dB | −91.3 dB |
| Witch Doktor | −92.7 dB | −86.3 dB | −82.4 dB | −86.7 dB |

- Max absolute sample difference 1e-4 to 5e-4: float rounding (different op order, kernel fusion), far below 16-bit
  resolution once the stems are written. On the cached 16-bit FLACs (generated 20 s song, both backends through the
  service) the residual is −78 to −82 dB, the 16-bit floor; levels and Demucs residual in meta.json match to 0.1 dB.
- `stems -- check` on the native cache gives the same numbers as the Python cache in the table below (BS48 inst
  −21.3 dB vs other −21.7; Witch Doktor −12.2 vs −12.6; Frostbite −13.2 vs −13.3; lag 0).

**Python worker (first version, kept for reference).** `stems -- prepare FILE…`, warm worker, quiet machine:

| Track | Length | Source | Decode + resample | Separate (GPU) | Write FLAC | **Total** | Cache |
|---|---|---|---|---|---|---|---|
| Eli Brown – BS48 (mp3) | 5:28 | 44.1 kHz | 0.27 s | 5.94 s | 0.53 s | **7.35 s** | 64.7 MB |
| Papa Nugs – Frostbite (aiff) | 5:48 | 44.1 kHz | 0.11 s | 6.45 s | 0.55 s | **7.39 s** | 75.6 MB |
| Witch Doktor (eddie thoneick rmx) (m4a) | 7:23 | 48 kHz | 1.24 s | 8.42 s | 0.75 s | **10.79 s** | 77.3 MB |

- That is about 45× real time overall, so **a 6-minute track takes ~8 s.**
- Cold first start: the worker starts in ~1 s once the venv exists. The first separation in a fresh process paid a
  one-off Metal kernel build (11.5 s instead of 6 s, once per OS boot). The weights download (160 MB) happens once.
- Faster options measured on BS48:
  - `overlap=0.1` instead of 0.25: 5.0 s vs 5.9 s separate (−15 %).
  - fp16 attention and `compile=True`: no gain.
  - Kept at the default for quality.
- **Model weights:** `~/summit/models/stems/htdemucs.safetensors`, **168 MB** (`htdemucs_config.json` 4 kB). The path
  is gitignored.
- **Cache size:** ~12 MB per minute of audio (3 × 16-bit FLAC).

**Stems vs the original** (`stems -- check FILE RATE`: engine decode of the file vs the cached stems at the engine
rate):

| Track @ engine rate | Vocals | Drums | Bass | Inst (derived) | Demucs "other" | Demucs residual | Best lag per stem |
|---|---|---|---|---|---|---|---|
| BS48 mp3 @ 48 kHz | −15.1 | −0.3 | −21.8 | **−21.3** | −21.7 | −37.6 | 0 / 0 / 0 |
| Witch Doktor m4a (48 kHz source) @ 48 kHz | −12.9 | −1.7 | −8.5 | **−12.2** | −12.6 | −28.7 | 0 / 0 / 0 |
| Frostbite aiff @ 44.1 kHz | −13.3 | −1.3 | −8.3 | **−13.2** | −13.3 | −36.9 | 0 / 0 / (flat for bass) |

- Levels are dB relative to the mix.
- The derived inst sits within 0.1–0.6 dB of Demucs' own "other". That shows the stems line up with the deck's decode,
  including the 48 → 44.1 → 48 kHz round trip. A misalignment would leave a large error in inst.
- The four stems sum to the mix exactly by construction.
- Loading stems onto a deck (3 FLAC decodes + resample, in parallel) takes **260–635 ms**.

**CPU per deck** (`stems -- cpu FILE`: release build, 48 kHz, 256-frame blocks, one core):

| Case | Mix | Stems (mutes active) |
|---|---|---|
| 1× | 0.23 % | 0.24 % (vocals off), 0.23 % (vocals + bass off) |
| +6 % pitch (varispeed sinc) | 0.51 % | 0.58 % |
| Keylock +6 % | 0.83 % | 0.84 % |
| Scratching (±8 tick jogs) | 2.16 % | 3.43 % |

- Stems are nearly free: the separation already happened offline, and there is one stretcher per deck.
- The worst case, scratching with two stems muted, reads 4 buffers through the sinc kernel. Even that is 3.4 % of one
  core.

---

## 4. Tests

**`engine/tests/stems.rs`**: synthetic stems, so no model is needed. Runs in `cargo test --workspace`.

- **All stems on = the mix, bit-exact**, through seek, pitch, loop, beat jump and scratch, with and without keylock.
- **Sum of the four soloed stems = the mix** through the same seek / loop / jump / scratch / pitch performance (max
  error < 2e-4). This is the sync test: any drift between stems would break the sum.
- **Keylock:** a deck with vocals muted plays exactly what a deck loaded with the instrumental plays, through the same
  performance. Time-stretching isn't linear, so this is the right check, not a sum of solos. Signalsmith Stretch also
  amplifies even 16-bit-level input differences over seconds, up to −36 dB, which is why the reference is built from
  the same 16-bit vocals.
- **Click-free toggle:** muting a loud 60 Hz bass stem and bringing it back never steps more than the sine itself, and
  lands at the right level.
- **Stems follow the load:** reset on a new track; stale sets (old load generation) are ignored.
- **JSON command parsing and validation.**
- **CPU bound:** a sanity check (< 25 % of a core even in debug).

**`stems/tests/service.rs`**:

- The cache key changes with the file.
- Status works with no jobs.
- **`default_backend_never_starts_python`** (runs by default, no GPU): PATH holds fake `python`, `python3` and `uv`
  that write a marker file and exit 1; with no weights (downloads off) a job fails on the weights, the worker shows
  `runtime: native`, no pid, and the marker is never written.
- **`pause_holds_batch_jobs_but_not_on_demand`** (runs by default): paused, a batch of 3 stays queued; an on-demand job
  runs; a queued batch track asked for on demand is promoted and runs; resuming runs the rest.
- Ignored (need the GPU and the weights): `cargo test --release -p perform_stems -- --ignored --test-threads 1`
  - **`end_to_end_separation`**: separates a generated 48 kHz WAV natively and checks the derived inst matches
    Demucs' "other" (−8.8 vs −9.0 dB) and the lengths line up.
  - **`separates_without_python`**: a real native separation with the fake-Python PATH; ready, marker absent.
  - **`cancel_stops_native_separation`**: cancel-all mid-separation stops the job ("cancelled") within ~0.3 s; the
    model stays loaded.
  - (removed 2026-12-18 with the worker; the numbers below are its last run)
  - **`native_matches_python_worker`**: the same file through both backends (needs the worker's venv): per-stem
    residual of the cached FLACs < −40 dB (measured −78.4 to −81.7 dB), levels within 0.2 dB, residual within 0.5 dB.

**`perform/stems/examples/stems.rs`**: `prepare`, `check`, `cpu`, plus `mix` (the separator's exact input as f32) and
`separate` (native separation of that input, cold/warm timings) for the parity and speed measurements above.

---

## 5. App (Mac)

**Deck row** (`PerformStemPads`, under LOOP; shown when the deck has "more" controls). It is labelled **STEMS** and its
state depends on the track:

- **Ready:** four flat pads, **VOCAL / DRUM / BASS / INST**, coloured, lit while on.
  - Click mutes or unmutes.
  - Option-click solos (option-click again brings all back).
  - Right-click › Solo / All.
  - An **ALL** button appears while anything is muted.
- **Not ready:**
  - A **Prepare stems** button with a hint.
  - Or a progress bar ("separating 42 %").
  - Or "Queued (n ahead)" with **NOW**.
  - Or "Loading stems…".
  - Or the error with **RETRY**.
- **No track:** the deck's usual reason, e.g. "Load a track first".

**ⓘ popover: the "why" view.**

- An **auto-prepare on load** switch.
- For this track: model and device, time (decode / separate / write) for its length, size per FLAC, stem levels vs the
  mix, Demucs residual, and attach time.
- For the service: worker state (with the runtime: "MLX 0.32.5 gpu", or "paused for live mode") and error, running
  job, queue length, cache (tracks, size, folder), weights (size, folder), stems in memory, last job.
- **Cancel all** and **Delete this track's stems.**

**Right-click, any track list** (the shared track menu: Library, playlists, Perform and Lighting browsers;
`mac/Sources/Summit/Perform/StemsQueue.swift`). Stems stay lazy: nothing is separated unless asked for.

- **Prepare Stems** for one track (front of the queue, on demand; "Prepare Stems Now" promotes a queued one).
- **Prepare Stems for N Tracks · 3 already ready · 2 in progress** for a Cmd-/Shift-click selection (background
  batch: cached and queued tracks are skipped; held in Live mode; deck loads jump ahead). All cached: a disabled
  **Stems Ready**.
- **Progress:** a quiet top-bar entry while anything is queued or running ("STEMS 3/12 · 1:10"); click for the
  current track, overall progress, time left, the Live-mode pause and **Cancel All**.
- **Rows:** a faint waveform after the title when the stems are cached, an hourglass while queued or separating.
  The cached set comes from scanning the cache (meta.json `path`, checked against the same FNV key as `cache_key`)
  only when the cache has entries or a menu opens.

---

## 6. XDJ-AZ

Facts:

- AlphaTheta's rekordbox CSV (PIONEER.md) gives the pad mode buttons as `90 22–25`. With SHIFT they are `26/27/28/29`:
  keyboard, **stems**, key shift, sampler.
- `xdjaz_map.rs` already tracks `PadMode::Stems` and receives pad offsets `0x0D` (pad) / `0x0E` (shift + pad) in that
  mode. It logs them as "stems: not in the engine yet".
- VirtualDJ's AZ layout and Serato's diagram agree that stems mode is entered by SHIFT + a pad mode button.

Proposed mapping for the XDJ-AZ agent (I have **not** edited their files):

| Pad (stems mode) | Message (deck 1; decks 2–4 = channels 6–8 / 10–12) | Command |
|---|---|---|
| 1 / 2 / 3 / 4 | `95 0D` / `95 20` / `95 33` / `95 46` (pad *n* = 0x13·(n−1) + 0x0D) | `stem {deck, stem: 0 vocals / 1 drums / 2 bass / 3 inst, action: toggle}` |
| SHIFT + 1–4 | offset `0x0E` | `stem {…, action: solo}` |
| 5–8 | `99 0D …` | `stem {deck, stem: 0, action: reset}` on pad 5. Leave 6–8 free (rekordbox uses them for STEM FX). |
| LEDs | same note out, `0x7F` when `DeckSnap.stems.on[k]`, dim/off when muted, all off when `!ready` | |

Order: rekordbox shows VOCAL, INST, BASS, DRUMS; Serato uses vocals, melody, bass, drums. Summit keeps its own index
(vocals, drums, bass, inst), so the AZ map should pick the pad order to match the AZ's printed labels once someone
looks at the unit. **Unverified:** whether the AZ sends 0x0D in stems mode under SOFTWARE CONTROL with Summit; check
with the MIDI log.

---

### Live mode (pause)

`Stems.setPaused(true)` (Swift; C `pe_stems_set_paused`, Rust `Service::set_paused`) holds **batch** jobs (browser
"Prepare stems for N tracks") in the queue. **On-demand** jobs still run: a deck's "Prepare stems", a single-track
right-click, and auto-prepare on load, because the DJ asked for those stems now (a 6-minute track uses the GPU for
~7 s; the audio path is CPU-only and unaffected). A batch track asked for on demand is promoted and runs. A job that is
already running finishes. `paused` shows in the status JSON and the ⓘ view. `setPaused(false)` resumes the queue.

## 7. Left to do

- **The XDJ-AZ pads**: the mapping above, in the AZ agent's code.
- **Stem waveforms:** coloured per-stem lanes, like rekordbox's. The deck shows the mix waveform only.
- **Per-stem level knobs (STEM ISO)** in the UI. The engine has `level`; the UI only does mute and solo.
- **Stem FX** (echo or brake on one stem): not started.
- **A "quality" model option** (`htdemucs_ft`, ~4× slower) and a "fast" option (`overlap 0.1`), from the ⓘ view.
  The native port implements `htdemucs` only; `htdemucs_ft` is four of the same networks (a bag), so it's a small
  extension (load 4 weight sets, weight per source).
- **Native separator:** the MLX runtime adds ~175 MB to the app (`mlx.metallib` 153 MB, `libmlx.dylib` 22 MB). The
  first separation after each new build pays a one-off Metal compile (~5 s). Building MLX from source with only the
  kernels HTDemucs uses would shrink it, but needs Xcode's Metal compiler.
- ~~Remove the Python worker~~: done 2026-12-18 (git history keeps it).
- **Cache management:** a size cap and least-recently-used eviction. Today there is only "delete this track's stems";
  the cache grows ~12 MB per minute of audio.
- **Android:** `pe_stems_*` is Mac-only (feature `stems`; the separator needs Apple Silicon + Metal). The engine's stems work anywhere `Msg::Stems` is
  sent.
- **Screenshots** of the UI at desktop width, done once the shared Swift build is green again (see the report).
