# Summit: Perform — sounding like the XDJ-AZ

Goal: Perform's decks and effects sound as close as possible to an AlphaTheta XDJ-AZ in standalone mode. The user's
complaint: rekordbox's backspin and scratch sound worse than the AZ's.

**The AZ's mixer is hardware.** When the AZ is the controller and sound card, Summit sends each deck on its own stereo
pair and the AZ applies EQ, Color FX, Beat FX and the faders itself (see `PIONEER.md`). So with the AZ, the mixer
already sounds identical. The fidelity gap is all deck-side:

- jog, scratch, backspin and brake physics;
- resampling quality;
- Master Tempo;
- loop and cue edges.

That is where this work went. Mixer voicing matters only for the DJControl MIX / laptop-only setup, so it stays as
marked tunables until the AZ has been measured.

Status (2026-12-18): research done, engine audited, the deck-side wins implemented and tested, capture rig and analysis
scripts written. The AZ was not connected: `system_profiler SPUSBDataType` / `SPAudioDataType` showed no
Pioneer/AlphaTheta device, and nothing was sent to any device.

---

## 1. What the hardware does

**Labels:** **D** = documented (source and page given); **I** = inferred; **A** = anecdotal (forums).

**Sources:**
- XDJ-AZ Operating Instructions (English, v1.30 era, 153 pp., hosted copy
  <https://djcenter.ee/images/kasutusjuhendid/XDJ-AZ_manual.pdf>; the official
  <https://docs.pioneerdj.com/manuals/XDJ_AZ_DRI1941B_manual/> now 404s). Page numbers are the manual's own.
- CDJ-3000 manual: <https://www.fullcompass.com/common/files/87303-CDJ3000UserManual.pdf>
- DJM-A9 manual: <https://cdn01.4wall.com/cms/rentals/files/f6835eb526b3d2.pdf>

### Jog and vinyl

**Jog modes (D, AZ p.74)**
- **VINYL mode:** pressing the jog top stops playback; turning it while pressed scratches; releasing resumes normal
  playback.
- **Normal (CDJ) mode:** the jog only pitch-bends.
- The outer ring always bends.
- Frame search while paused: **one rotation = 1.8 s** of audio. **I:** that is 33⅓ rpm, and the same ratio is used for
  scratch (Perform already uses 1.8 s/rev).

**JOG FEEL knob (D, p.73/75):** mechanical tension (weight) only, not DSP.

**Vinyl Speed Adjust (D, AZ p.75, p.132)**
- A VINYL SPEED ADJUST button turns it on and off.
- **Method** (Utility > Deck):
  - **Touch** (default): how fast playback stops when you press the jog top **or PLAY/PAUSE**. This is the brake.
  - **Release**: how fast normal speed resumes.
  - **Touch&Release**: both.
- **Time:** 1, 2, **3** (default), 4, 5.
- **No seconds are documented for any step.** The CDJ-3000 has the same three methods with a continuous TOUCH/BRAKE
  knob (p.50, p.75), also undocumented in seconds.
- No published measurements found (I).

**Reverse (D, p.69)**
- SHIFT + SLIP REV latches reverse. Holding SLIP REV gives slip-reverse.
- "Acceleration and deceleration according to jog rotation are also reversed."
- Reverse does not carry over to the next track.

**No BRAKE or BACKSPIN effect on the AZ (D).** The brake is the Vinyl Speed Adjust ramp on PLAY/PAUSE. A backspin is a
hand gesture.

**Jog resolution and pitch-bend curve: not documented.**
- A CDJ-3000 firmware note mentions an "improved jog pitch bend curve". That makes the bend a tuned curve, not a fixed
  gain (A, Pioneer community).
- HID users report the CDJ-3000 jog in software feels coarser than standalone (A, Algoriddim and NI forums).

### Resampling: the likely reason rekordbox sounds worse

**Pioneer's interpolator is not documented.**
- The CDJ-3000 processes at 96 kHz / 32-bit float (D, Pioneer press release).
- **The XDJ-AZ runs at 44.1 kHz** (D, p.150), with a 32-bit ESS master DAC and 24-bit elsewhere.
- **I:** files at 48–96 kHz are converted to 44.1 kHz inside the AZ.

**Anecdotes (A)**
- Standalone XDJ backspin is "smooth and high pitched", against "wonky and very loud" in software (VirtualDJ forum
  266167).
- Software scratch is "wobbly" and changes with buffer size (VirtualDJ 238148).
- Mixxx uses linear interpolation for scratching and calls the quality "suboptimal". Its 2025 GSoC project evaluated
  sinc scratching (mixxx.org GSoC 2025 report).

**Inferred causes, in order of how audible they are**
1. **No anti-aliasing at speed.** Linear or cubic interpolation folds everything above `Nyquist/speed` back into the
   audible band. That folding is the harsh, "loud" backspin.
2. **Speed stepped per audio buffer.** Zipper and wobble.
3. **Jog data arrives over USB at ≤1 kHz with jitter.** Software has to smooth it, which adds lag and rounds the
   transients.
4. **A different speed curve.** The firmware's release and brake law versus the software's.

The AZ in standalone mode has none of the USB problems.

### Master Tempo

- **Tempo ranges (D, AZ p.70):**

  | Range | Step |
  |---|---|
  | ±6 % | 0.02 % |
  | ±10 % | 0.05 % |
  | ±16 % | 0.05 % |
  | WIDE ±100 % | 0.5 % |

  At −100 % the track stops.
- Master Tempo is an on/off toggle (p.71). **The algorithm is not documented.**
- **A:** artefacts above about ±4 %: metallic hiss and "whipping" kicks.
- **I:** a time-domain (WSOLA-like) method, not a phase vocoder.

### Mixer (DJControl MIX / laptop-only path only)

- **EQ/ISO switch (D, p.104/134):**
  - EQ mode: −26 to +6 dB per band.
  - ISO mode: −∞ to +6 dB per band.
  - Spec points: HI @10 kHz, MID @1 kHz, LOW @20 Hz. These are measurement points, **not crossovers. The crossovers
    are not documented.**
- **Channel fader curves** 1/2*/3 and **crossfader curves** 1*/2/3 (p.107/134). The shapes are described only
  qualitatively (DJM-A9 p.26).
- **TRIM range:** not documented.
- **Sound Color FX (p.117):** SPACE, DUB ECHO, SWEEP, NOISE, CRUSH, FILTER. FILTER's PARAMETER knob is **resonance**.
- **Beat FX (p.119–127), 14 of them:**

  | FX | BEAT | TIME |
  |---|---|---|
  | DELAY, ECHO | 1/16–16 | 1–4000 ms |
  | PING PONG, SPIRAL, HELIX | 1/16–16 | 10–4000 ms |
  | FLANGER, PHASER, FILTER | 1/16–64 | 10–32000 ms |
  | TRIPLET FILTER | 1/12–12/3 | 10–32000 ms |
  | TRANS | 1/16–16 | 10–16000 ms |
  | ROLL | 1/16–16 | 10–4000 ms |
  | TRIPLET ROLL | 1/12–12/3 | 10–4000 ms |
  | MOBIUS | ±1/16–±64 | ±10–32000 ms |

  REVERB's BEAT/TIME control sets the reverb amount (1–100 %).
- **FX trails continue after FX OFF (D, p.127).**
- **Master Peak Limiter:** On/Off only, with no threshold given (p.137).
- **Master attenuator:** −12 / −6 / 0 dB.
- **Levels:** MASTER1 +6 dBu nominal, +25 dBu max, so about 19 dB of headroom (p.150).

### Loops, cues, quantize, slip

- **Loops (D, p.79–83):** IN/OUT, 4/8-beat auto loops, halve/double, 120 BPM fallback with no grid.
- **Quantize (D, p.85/131):** 1/8, 1/4, 1/2, 1* beat.
- **Slip (D, p.86):** scratch, loop, reverse, pause and hot cue all return to where the track would have been.
- **Crossfades at loop seams and jumps: not documented (I).** Any careful implementation uses a few-millisecond
  crossfade, and the AZ's seams aren't audible. Measure it with the seam capture below.

### Capturing the AZ on a Mac

- **USB audio:** class-compliant (D, p.16), with a "record loopback" of the master mix (VirtualDJ's AZ manual).
- **USB Output Level:** −19 dB by default (−15 / −10 / −5) (D, p.135). It is not clear whether this applies to the
  loopback.
- **Fallback:** MASTER REC to a USB stick (REC***.WAV, "the same audio as MASTER 1/2"). About 90 min/GB, which suggests
  16-bit.
- **Analog fallback:** MASTER1 XLR into a 24-bit interface.

---

## 2. Perform before this work, ranked by how audible each gap is

| # | Area | Perform before | AZ | Audibility |
|---|---|---|---|---|
| 1 | Varispeed interpolation (scratch, backspin, pitch without keylock) | 4-point Hermite, no anti-alias filter | Clean, band-limited (I) | **Severe.** Spurious products at −39 dB at +8 % pitch, −25 dB at 2×. A backspin of a 5 kHz tone put the aliases 9 dB *below* the tone (table below). |
| 2 | Loop seams | Hard splice | Seamless (I) | **Severe** on tonal loops: a click every seam, 22× the signal's normal step. |
| 3 | Vinyl brake/start (PLAY/PAUSE) | Instant, with a 4 ms fade | Vinyl Speed Adjust, 5 steps, ramp | **High.** A whole technique was missing. |
| 4 | Jog release / backspin return | Speed snapped from the hand's speed to 1× | Release ramp (Touch&Release / Release) | **High.** The backspin "wind-up" was missing, and the jump from −4× to +1× was instant. |
| 5 | Speed changes inside a block | Stepped every 64 frames | Continuous (I) | Medium: zipper during scratch. |
| 6 | Hot cue / beat jump while playing | Dip to silence (4 ms out, 4 ms in) | Seamless (I) | Medium: an 8 ms hole on every jump. |
| 7 | Scratch top speed | Clamped at 4× | Hand-limited | Medium: fast backspins capped. |
| 8 | Reverse playback | None | SHIFT+SLIP REV | Missing feature. |
| 9 | Master Tempo character | Signalsmith Stretch (default preset) | Unknown, probably WSOLA-like | Unknown until captured. Probably cleaner than the AZ at ±8 %, maybe not at WIDE. |
| 10 | Mixer voicing: EQ crossovers 220 Hz / 2.8 kHz LR4 isolator (−24 dB/oct), kill = −∞; filter 2-pole Q 0.9; fader x², crossfader dipless cosine; soft clip at 0.9 | — | EQ −26 dB or ISO −∞, curves 1–3, limiter on | Irrelevant with the AZ (its mixer runs). Matters for the DJControl MIX. Kept as tunables until measured. |
| 11 | Slip mode | None | Full slip family | Missing feature, not sound. |
| 12 | Output-stage rate converter (only when the device refuses the engine rate) | Hermite | — | Low. Fallback only; CoreAudio normally converts. |
| 13 | Pitch-bend (nudge) curve | +0.02 per tick, 60 ms decay | Tuned firmware curve | Low to medium. Needs the AZ in hand. |

---

## 3. What changed

All of this is in `perform/engine`. The engine API is unchanged; new commands and state fields are additive.

**Band-limited varispeed** (`engine/src/interp.rs`, new)
- Kaiser-windowed sinc (β 7.9, about 80 dB stop-band), 24 zero crossings, table of 512 points per crossing.
- The cutoff is `0.93 · min(1, 1/|speed|)` of Nyquist, so above 1× the kernel stretches and nothing aliases. It is
  sized up to 8×.
- Weights are normalised per read, so DC gain is exactly 1 at every phase.
- Reversal and passing through zero speed need nothing special.
- Plain playback at 1× on whole frames still takes a bit-exact copy path, so the EQ bypass stays bit-exact.
- No allocation: the tap buffer is per deck and the table is shared and built off the audio thread.

**Per-sample speed:** the deck's speed is interpolated linearly inside each 64-frame control block, so there are no
steps.

**Platter physics** (`deck.rs`: `Vinyl`, `update_speed`)
- **Touch:** the hand stops the platter over `touch` seconds. The motor's leftover push decays into the scratch target.
- **Release:** the platter keeps the hand's speed and the motor pulls it back at a constant 1× per `release` seconds.
  A backspin let go at −6× comes back up through zero.
- **PLAY/PAUSE:** brakes over `brake` seconds.
- **PLAY from stop:** spins up over `start` seconds.
- The last 5 % finishes as an 8 ms glide.
- With all four times at 0 (Vinyl Speed Adjust off, the default as on the AZ) the deck behaves exactly as before.

**XDJ-AZ mapping and new commands**
- `Vinyl::az(on, method, time)` maps the AZ's settings: method Touch / Touch&Release / Release; Touch also sets the
  brake and Release also sets the start, per p.75.
- `AZ_VINYL_TIME_S = [0.2, 0.4, 0.7, 1.1, 1.6]` s for steps 1–5 is a **placeholder until it is measured.**
- New commands:
  - `vinyl_speed {deck, on, method, time}`
  - `vinyl_times {deck, touch, release, brake, start}`
  - `reverse {deck, on}`
- New state fields: `speed`, `reverse`, `vinyl`.

**Reverse**
- Plays backwards at the set tempo and stops at the track start.
- Loops wrap in reverse.
- Cleared on load, as on the AZ.
- Keylock is bypassed while reversed (a gap; see §5).

**Click-free seams**
- Loop wraps, in both directions, crossfade over 3 ms (`SEAM_XFADE_MS`, raised cosine; the old read keeps playing
  through the fade).
- Hot cues, beat jumps, seeks and sync phase moves while playing on the varispeed path now crossfade too, instead of
  dipping to silence.
- The keylock path still dip-fades.

**Scratch ceiling:** raised from 4× to 8× (`MAX_SCRATCH`).

**Offline harness** (`engine/src/script.rs` and `engine/examples/fidelity.rs`)
- Runs a JSON script deterministically:
  - test signals or files on the decks;
  - commands, plus jog *gestures* (backspin throw, baby scratch, hold) expanded into touch and tick messages at
    1 kHz;
  - every event lands on its exact sample.
- Writes `master.wav` and **per-deck stems** `deck_a.wav`/`deck_b.wav` (what an external mixer would get), plus
  `speed.csv`.
- `Core::render_with_stems` is the hook. It is also the first piece of the "external mixer" output mode, which is not
  built yet.
- `Core::set_legacy_resampler` renders the old Hermite path and hard splices for A/B comparisons.

**Tests** (`engine/tests/fidelity.rs`, 9 new; all existing tests unchanged and passing)
- anti-aliasing at 2×;
- passband level when pitched;
- click-free scratch reversals;
- click-free loop seams, with a sanity check that the legacy path does click;
- brake and start distances;
- the AZ mapping;
- the backspin release ramp;
- reverse;
- script determinism, exact event timing, and master = sum of the stems.

### Evidence (before = Hermite and hard splices, after = this work; same scripts, same speed curves)

Steady varispeed, 220 Hz band-limited sawtooth. Energy that isn't a harmonic, below 16 kHz, relative to the signal:

| Speed | Before (Hermite) | After (sinc) |
|---|---|---|
| 0.92× (−8 %) | −45.7 dB | −86.9 dB |
| 1.08× (+8 %) | −38.9 dB | −87.1 dB |
| 1.5× | −32.6 dB | −102.3 dB |
| 2.0× | −24.9 dB | −101.1 dB |

Backspin of a 5 kHz tone (script `backspin_tone5k.json`: the throw releases at about −6×, then Touch&Release time 1
brings it back). Spurious energy relative to the tone, measured with `analyze.py alias`:

| | Before | After |
|---|---|---|
| Whole backspin | −9.4 dB | **−49.3 dB** |
| While the tone belongs above Nyquist (should be silent) | −9.5 dB | **−71.1 dB** |

Loop seams (437 Hz tone, ¼-beat loop at 123 BPM), measured with `analyze.py seams`. Largest sample step, as a multiple
of the 99th-percentile step:

| Before | After |
|---|---|
| **21.8×** at every seam | **1.0×** |

Figures, in `engine/fidelity/evidence/`:

| File | Shows |
|---|---|
| `backspin_tone5k.png` | Before: a web of folded tones during the backspin. After: one clean chirp, and silence while the tone is above Nyquist. |
| `backspin_saw220.png` | Sawtooth backspin. Before: the harmonics alias into noise. After: a clean harmonic fan. |
| `scratch_saw.png` | Baby scratch to ±8×, with the speed trace. |
| `loop_seam.png` | Seam clicks gone. |
| `ramp.png` | Brake and start speed curve recovered by `analyze.py ramp` from the render: linear, 0.70 s per 1× at time 3. This is the same tool that will measure the AZ. |

**CPU per deck** (`fidelity bench`, M-series, 44.1 kHz, 256-frame blocks, the deck's EQ/filter included):

| Case | Before | After |
|---|---|---|
| 1× (bit-exact path) | 0.20 % | 0.20 % |
| +6.3 % pitch | 0.23 % | 0.46 % |
| Scratch ±4× | 0.22 % | 1.7 % |
| Backspin at 8× (288 taps) | 0.22 % | 1.8 % |

For comparison, keylock is 0.74 %. Even the worst case is far inside the budget.

---

## 4. Capture plan: ground truth from the AZ

The rig compares the AZ's master output with Perform's offline render of the same actions.

### One-time setup (user)

1. **Test signals.** Generate them:
   ```
   cargo run --release -p perform_engine --example fidelity -- signals ~/summit/data/fidelity/signals
   ```
   This writes 44.1 kHz / 24-bit WAVs: sweep, 1 kHz and 8 kHz tones, a 220 Hz sawtooth, 120 BPM clicks, noise, and
   looped sweeps. Put them on the AZ's USB stick via rekordbox export, or Summit's export once it exists. For the
   clicks file, the 120 BPM grid has to be analysed.
2. **USB settings on the AZ:**
   - Connect the AZ to the Mac by USB-C. Check in Audio MIDI Setup how many input channels it shows, and which pair is
     the master/record loopback. **The user reports what it shows.**
   - Utility > Mixer: **USB Output Level −5 dB**.
   - **Mic Output to USB: Off.**
   - **Mic Output to Master REC: Off.**
   - **Master Peak Limiter: Off.**
   - **Master Attenuator: 0 dB.**
   - EQ/ISO set as the capture needs.
3. **Capture at 44.1 kHz,** for example `ffmpeg -f avfoundation -i ":<AZ device index>" -ar 44100 -c:a pcm_f32le
   take.wav`, or any recorder.
4. **If the loopback isn't available in standalone mode:** use MASTER REC to the USB stick (16-bit), or MASTER1 XLR into
   an interface.

### Captures

Each row has a matching Perform script under `engine/fidelity/scripts/`. Where none exists yet, the script is written
once the AZ's numbers are known. Steps marked **(user)** need someone at the AZ; everything else is analysis.

| # | AZ action (user) | Signal | Measures | Analysis |
|---|---|---|---|---|
| C1 | Vinyl Speed Adjust ON, method Touch&Release, time 1: PLAY, wait 2 s, PLAY/PAUSE, wait 3 s, PLAY. Repeat for times 2–5. | 1 kHz tone | Brake and start time per step, and the ramp shape | `analyze.py ramp take.wav --tone 1000`. Write the five 1×↔0 times into `AZ_VINYL_TIME_S` and check linear vs exponential. |
| C2 | Same as C1 with method Touch, pressing the **jog top** instead of PLAY/PAUSE and holding 2 s. | 1 kHz tone | Touch brake equals PLAY/PAUSE brake? | `ramp` |
| C3 | Time 1–5, Touch&Release: backspin by hand, then let go. Several throws per setting. | 1 kHz tone | Release law from negative speeds: constant acceleration from −N× as modelled, or something else | `ramp` (it reads negative speeds as the tone frequency, so look at the plot), then `spectrogram` |
| C4 | WIDE tempo, Master Tempo off: set +50 %, then −50 %, then +100 %, about 5 s each. Repeat at ±6/±10/±16 extremes. | 8 kHz tone, saw220, sweep | **The AZ's interpolation kernel.** Spurious and alias levels at fixed speeds, compared with the table in §3. If the AZ sounds better than our sinc, this shows how. | `spectrogram`; `engine/fidelity/steady.py` (steady-state spurs) |
| C5 | Vinyl mode, jog top: baby scratches and backspins, freehand. | saw220, sweep | Character: are there alias products? how fast does the platter follow the hand? | `spectrogram` next to `baby_scratch_saw.json` and `backspin_saw220.json` renders. Not a null test: hands aren't repeatable. |
| C6 | Master Tempo ON at +6, +10, +16 %, and WIDE +30/+50 %. | clicks120, saw220, noise | Time-stretch artefacts: transient smearing, phasiness | `compare` against Perform's keylock render; envelope on the clicks |
| C7 | 4-beat and ½-, ¼-, ⅛-beat auto loops on clicks120 and the 1 kHz tone (slip off). | clicks, tone | Seam crossfade length and shape, and whether one exists | `seams`; zoom the waveform at the seams |
| C8 | Hot cue and beat-jump presses while playing the 1 kHz tone. | 1 kHz tone | Jump splice: crossfade, dip or cut | `seams` |
| C9 | Reverse on/off while playing (SHIFT+SLIP REV). | 1 kHz tone | Reverse transition: instant or ramped | `ramp` |
| C10 | Pitch bend: turn the jog ring a measured ¼ turn in 0.25 s and in 1 s (Normal and Vinyl modes). | 1 kHz tone | Bend curve: speed against ring speed | `ramp`; fit the curve and replace `nudge()`'s +0.02 per tick |
| M1–M6 | **Mixer: DJControl MIX path only.** | | | |
| M1 | EQ mode: each band at kill, −12, 0, +6 (hold 4 s per setting). | sweep loop | | `transfer dry.wav take.wav` gives crossovers and slopes |
| M2 | Same as M1 in ISO mode. | sweep loop | | `transfer` |
| M3 | COLOR FILTER: knob at 9/10/11 o'clock and 1/2/3 o'clock; PARAMETER (resonance) at min/mid/max. | sweep loop | | `transfer` |
| M4 | Channel fader and crossfader: 11 detent positions per curve setting. | 1 kHz tone | | RMS per position gives the fader law |
| M5 | Beat FX ECHO/DELAY/REVERB/ROLL at 1/2 and 1 beat, LEVEL max, FX off after 4 beats. | clicks120 | | `compare`; tail envelope for trails |
| M6 | Level reference: 1 kHz tone at −20 dBFS, all neutral. | 1 kHz tone | | Gain calibration for everything above |

### Comparison workflow

```
# render Perform's side of a capture (same signal, same actions)
cargo run --release -p perform_engine --example fidelity -- render perform/engine/fidelity/scripts/brake_start.json out/brake
# analyse (scripts read files only)
uv run --no-project --with numpy --with scipy --with matplotlib --with soundfile \
    python -I perform/engine/fidelity/analyze.py ramp take_C1_time3.wav --tone 1000 --out c1.png
uv run ... analyze.py compare take.wav out/brake/master.wav --out cmp.png   # null residual, envelopes, spectra
```

**Metrics:**
- spectrograms;
- transfer functions (`transfer`);
- speed and envelope curves (`ramp`, `compare`);
- null-test residual after alignment and gain match (`compare`);
- seam steps (`seams`);
- alias and spurious energy (`alias`).

Captured files go under `~/summit/data/fidelity/`. Library music stays read-only.

---

## 5. Tunables and open items

**Tunables that need the AZ.** Each is a named constant in `engine/src/`:

| Constant | Where | Now | Captures |
|---|---|---|---|
| `AZ_VINYL_TIME_S` | `deck.rs` | [0.2, 0.4, 0.7, 1.1, 1.6] s | C1/C2 |
| Ramp law (constant acceleration plus 8 ms glide, `GLIDE_S`, `RAMP_SNAP`) | `deck.rs` | linear | C1/C3 |
| `SEAM_XFADE_MS` | `deck.rs` | 3 ms | C7/C8 |
| `CUTOFF`, `ZEROS`, `BETA` | `interp.rs` | 0.93, 24, 7.9 | C4 |
| Scratch servo (20 ms target follow, 0.35 velocity smoothing) and `MAX_SCRATCH` | `deck.rs` | 8× | C5 |
| `nudge()` +0.02 per tick, 60 ms decay | `deck.rs` | | C10 |
| EQ (`EQ_LOW_HZ`/`EQ_HIGH_HZ`, `eq_gain`), filter (`filter_params`, `FILTER_Q`), `fader_gain`, `crossfader_gains`, `soft_clip` | `dsp.rs` | | M1–M4 |

**Not done, in priority order:**

1. **External-mixer output mode:** per-deck stereo pairs to a multichannel device at 44.1 kHz. `render_with_stems`
   already produces the signals.
2. **The engine's rate for the AZ.** The engine renders at the default device's rate when it starts, often 48 kHz. With
   the AZ as the output it should start at 44.1 kHz so nothing gets converted. The output-stage fallback converter is
   uses the decks' band-limited sinc (`output::MultiResampler`).
3. **Keylock under reverse and during vinyl ramps:** both currently fall back to varispeed, with a dip-fade at the
   switch.
4. **Slip mode** (scratch, loop, reverse, hot cue).
5. **App UI.** The Mac app needs a Vinyl Speed Adjust control (on, method, time), a reverse button, and a speed readout
   (`speed` is in state). New commands go through `pe_command_json`; typed `PECommand` kinds can be added to the FFI
   later.
6. **Mixer voicing and Beat/Color FX** for the DJControl MIX path, after M1–M6.
