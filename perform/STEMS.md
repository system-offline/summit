# Summit: Perform: stems

Goal: live per-deck control of **vocals / drums / bass / inst** in Perform, as in rekordbox 7's STEMS and on the XDJ-AZ
(STEMS pad mode).

Status (2026-12-18): researched, built, tested and measured.

| Part | Where | State |
|---|---|---|
| Separation worker | `perform/stems/worker/worker.py` (Python, MLX) | Done |
| Job queue, cache, attaching stems to decks | `perform/stems` (crate `perform_stems`) | Done |
| Deck playback | `perform/engine/src/stems.rs`, plus small hooks | Done |
| C ABI | `perform/ffi/src/stems.rs` (`pe_stems_*`) | Done |
| Swift wrapper | `mac/Sources/PerformEngine/Stems.swift` | Done |
| Perform UI | `mac/Sources/Summit/Perform/PerformStems.swift` | Done |
| XDJ-AZ pads | Mapping noted for the XDJ-AZ agent (§6) | Not wired in by me |

---

## 1. Decision

- **Model: HTDemucs** (Demucs v4 hybrid transformer, 4 stems), the `htdemucs` checkpoint.
- **Runtime: MLX** (Apple's array framework, Metal GPU) through `demucs-mlx`, in a long-lived Python worker.
- **When:** separate **offline** (on demand, on load if you turn that on, or in a background batch), cache the result,
  and play the stems in real time from the cache.
- **Speed:** a 5.5–6-minute track takes about **7 s** end to end on this Mac (M4 Pro, 24 GB).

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

**Why a Python worker and not a Rust crate:** the fast path (MLX, Metal kernels for the transformer and the STFT) only
exists in Python (`demucs-mlx`) and Swift (`demucs-mlx-swift`). A pure Rust route means ONNX, which is 10× slower on the
CPU and has an unproven CoreML compile, or porting the model.

The worker is small: about 150 lines, JSON lines over stdin/stdout. Everything around it is Rust in `perform_stems`:

- decoding with the **engine's own decoder**, so the stems line up with the deck sample-for-sample;
- the queue, the cache and the timings;
- attaching stems to decks.

This matches VISION.md ("Python shrinks to an optional ML worker"). The worker gets its own uv environment
(`perform/stems/worker/pyproject.toml`), so it doesn't touch Summit's.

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
 perform_stems (Rust)                                                 worker.py (Python, MLX/Metal)
   queue (on-demand first, batch after) ─► decode with the engine's   ─► HTDemucs, progress per segment
   decoder ─► 44.1 kHz (rubato) ─► .mix.f32 ─────── JSON lines ───────►  writes vocals/drums/bass.flac
   ◄─ progress / done (timings, levels, residual) ──────────────────────
   meta.json ─► cache  ~/summit/data/cache/stems/<fnv(path|size|mtime)>/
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

**Separation.** `cargo run --release -p perform_stems --example stems -- prepare FILE…`, warm worker:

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
- **End-to-end** (`#[ignore]`, needs the GPU worker): `cargo test --release -p perform_stems -- --ignored`. It
  separates a generated 48 kHz WAV with the real worker (0.74 s for 20 s of audio) and checks that the derived inst
  matches Demucs' "other" (−8.8 vs −9.0 dB).

**`perform/stems/examples/stems.rs`**: the `prepare`, `check` and `cpu` measurements above.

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
- For the service: worker state and error, running job, queue length, cache (tracks, size, folder), weights (size,
  folder), stems in memory, last job.
- **Cancel all** and **Delete this track's stems.**

**Browser right-click:**

- **Prepare stems** for one track (front of the queue).
- **Prepare stems for N tracks** for a selection (background batch, with a toast saying how many were already done).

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

## 7. Left to do

- **The XDJ-AZ pads**: the mapping above, in the AZ agent's code.
- **Stem waveforms:** coloured per-stem lanes, like rekordbox's. The deck shows the mix waveform only.
- **Per-stem level knobs (STEM ISO)** in the UI. The engine has `level`; the UI only does mute and solo.
- **Stem FX** (echo or brake on one stem): not started.
- **A "quality" model option** (`htdemucs_ft`, ~4× slower) and a "fast" option (`overlap 0.1`), from the ⓘ view.
- **Cache management:** a size cap and least-recently-used eviction. Today there is only "delete this track's stems";
  the cache grows ~12 MB per minute of audio.
- **Python and Android:** `pe_stems_*` is Mac-only (feature `stems`). The engine's stems work anywhere `Msg::Stems` is
  sent.
- **Screenshots** of the UI at desktop width, done once the shared Swift build is green again (see the report).
