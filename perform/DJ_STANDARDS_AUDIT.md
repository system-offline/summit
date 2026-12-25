# Summit Audio Processing Audit Against DJ Standards

**Reference baseline:** Pioneer DJ / AlphaTheta club mixers (**DJM-A9**, **DJM-900NXS2**), **DDJ-FLX10** mixer/deck section, **XDJ-AZ**, and **rekordbox Performance mode** (open-format DJ workflow).  
**Scope audited:** Rust audio engine (`/Users/wlauer/summit/perform/engine/src/`) and macOS app (`/Users/wlauer/summit/mac/Sources/Summit/Perform/`, `/Users/wlauer/summit/mac/Sources/PerformEngine/`) — read-only code audit covering all 10 audio/transport areas, explicitly distinguishing **App defaults** from **Engine defaults**.  
**Excluded:** EQ band shapes (shelf/bell vs. isolator topology — tracked separately as 1.2).

---

## 1. Executive Summary

Summit's core DSP engineering is unusually strong for a DJ engine: 24-zero-crossing dynamic anti-aliased Kaiser-sinc varispeed, BS.1770 true-peak look-ahead limiting, keylock peak-shaving, phase-aligned headphone limiting, bass-mono reverb/echo wet paths, and post-fader Color FX tail instances (`Space` / `Dub Echo`).

However, several **live-performance DJ ergonomics and mixer-architecture gaps** will immediately trip up an open-format DJ coming from a **DDJ-FLX10** or **XDJ-AZ** in rekordbox Performance mode. The **8 highest-impact (High severity) findings** are:

1. **Headphone Master tap is post-Master Volume** (`core.rs:1661-1684`) — turning down the Master output knob kills Master in your headphones, breaking headphone beatmatching whenever monitors/PA are low or muted.
2. **Linear CUE/MASTER blend causes a −6 dB center dip, Split Mono ignores `cue_mix`, and `MASTER CUE` is missing** (`dsp.rs:262-270`, `rekordbox.rs`) — headphones lose 6 dB at 12 o'clock, Split Mono has no Cue/Master balance control, and DDJ-FLX10's `MasterCue` button is unmapped.
3. **No selectable crossfader curves (fixed dipless cosine only)** (`dsp.rs:252-258`) — open-format scratching, chirps, and hard hip-hop/pop crossfader cuts on the DDJ-FLX10 Magvel fader are impossible.
4. **No per-channel live level meters (screen or DDJ-FLX10 LEDs)** (`state.rs:94-95`, `PKMixerView.swift:563-594`, `rekordbox.rs:682-688`) — DJs have zero real-time per-channel visual feedback when setting TRIM or cutting EQ.
5. **No Hot Cue Gate Playback while paused, and no quantized hot-cue trigger timing** (`command.rs:47-51`, `deck.rs:1614-1635`) — open-format cue-drumming / tone-play / wordplay auditioning while paused is impossible.
6. **Stem Beat FX run pre-fader (and pre-stretcher under keylock)** (`deck.rs:688-733,2945-2950`) — pulling a channel fader down immediately kills Vocal/Drum Echo & Reverb tails, and keylock runs wet FX tails through the phase vocoder.
7. **Tempo range mismatch & missing Pioneer ranges (`±6%`, `±10%`, `WIDE ±100%`)** (`deck.rs:514,1132-1143`, `PKControls.swift:542`, `xdjaz_map.rs:36`) — engine starts at `±8%` (outside Pioneer's cycle), Mac UI only offers `±8/±16/±50%`, and `set_rate` vs `set_pitch` disagree at `WIDE`.
8. **DDJ-FLX10 jog resolution assumed 720 ticks/rev, aggressive pitch-bend (±50% clamp), ~20 ms scratch servo lag, and silent CDJ-mode jog cueing** (`rekordbox.rs:24`, `deck.rs:1091-1108,2038-2046`).

---

## 2. Ranked Findings

### HIGH SEVERITY

#### [H1] Area 7 — Headphone Master Tap Is Post-Master Volume
- **What Summit does:**
  - In `perform/engine/src/core.rs:1661-1684`, `mixbus` is multiplied by `self.mpar[..n]` (`master_s`, i.e., `fader_gain(master_volume)`) into `self.mbuf`, limited by `lim[0]`, and then `self.mbuf` is passed directly as `master` into `headphone_mix()` (`core.rs:1679-1684`).
  - **Engine default** (`core.rs:293`) & **App default** (`PerformModel.swift:172`): `master_volume = 0.8` (−3.88 dB), `headphone_volume = 0.8`.
- **What DJ standard does:**
  - On **Pioneer DJM-900NXS2**, **DJM-A9**, **XDJ-AZ**, and **DDJ-FLX10** (rekordbox Performance mode), the headphone Master bus is tapped **pre-Master Level knob** (after Master summing and Master Beat FX, before the Master Level output attenuator). Turning Master Level all the way to 0 silences the speakers while leaving full-level Master in the headphones.
- **Severity:** **High** — Any time a DJ turns Master down (bedroom/hotel prep, soundcheck, muting PA between sets, or backing off master level mid-gig), Master disappears or shifts level in their headphones relative to Cue, breaking beatmatching and cueing.
- **Recommended change:** Tap headphone `master` from a pre-`master_s` master bus (run through a dedicated headphone-master limiter or post-Master-FX pre-Master-Volume tap, phase-aligned with `lim[1]` on `cuebus`). Keep `master_s` strictly on the physical Master output and recording tap (or optionally pre-master-knob for recording too).

#### [H2] Area 7 — Linear CUE/MASTER Mix Law (−6 dB Center Dip), Split Mono Ignores `cue_mix`, Missing `MASTER CUE`
- **What Summit does:**
  - **Blend mode** (`perform/engine/src/dsp.rs:262-270`, `core.rs:1679-1685`): `[(1.0 - m) * cue + m * master]` — linear crossfade. At center (`cue_mix = 0.5`, both Engine `core.rs:295` and App `PerformModel.swift:174` default), both Cue and Master are attenuated by **−6.02 dB** (`0.5×`). If no deck has PFL on, headphones are simply 6 dB quieter at default `cue_mix = 0.5`.
  - **Split Mono mode** (`dsp.rs:263-266`): `[0.5 * (cue_L + cue_R), 0.5 * (master_L + master_R)]`. **`cue_mix` is completely ignored** in Split mode.
  - **Master Cue button**: Not implemented in `Command` (`command.rs`) or `Core` (`core.rs`); DDJ-FLX10's `MasterCue` button is unmapped in `controller/rekordbox.rs`.
- **What DJ standard does:**
  - On **DJM-900NXS2 / DJM-A9 / DDJ-FLX10 / XDJ-AZ**, the headphone `MIXING` (CUE/MASTER) knob maintains strong level at 12 o'clock without a −6 dB dip (dipless or constant-power law — exact Pioneer analog/DSP taper curve `"not verified"` from official schematics).
  - In **MONO SPLIT** mode on DJM-900NXS2 / DJM-A9 / DDJ-FLX10 / XDJ-AZ, the `MIXING` knob **continues to adjust the Cue-to-Master level ratio** between left ear (Cue) and right ear (Master).
  - All Pioneer mixers provide a dedicated **MASTER CUE** button to toggle Master into the headphone cue bus independently of channel CUE buttons.
- **Severity:** **High** — Open-format DJs who rely on Split Mono in loud booths cannot push the incoming cued track louder than the master in their ear; Blend users lose 6 dB of headphone headroom at 12 o'clock and lose DDJ-FLX10's `MASTER CUE` button.
- **Recommended change:**
  1. Change `headphone_mix` Blend law to constant-power (`cos(m·π/2)` / `sin(m·π/2)`, −3 dB at center) or dipless (1.0/1.0 at center with cosine fade on far half, matching `crossfader_gains`).
  2. Apply the same `cue_mix` gain law to Left (mono Cue) and Right (mono Master) in Split Mono mode.
  3. Add `Command::MasterCue { on: bool }` and map rekordbox `MasterCue`.

#### [H3] Area 1 — No Selectable Crossfader Curves (Fixed Dipless Cosine Only)
- **What Summit does:**
  - `crossfader_gains(x)` (`perform/engine/src/dsp.rs:252-258`) implements a single fixed dipless curve: unity (`1.0`) for both sides at center (`x = 0.5`), cosine fade `cos(d·π)` over the far half (`0.5..1.0` for A, `0.0..0.5` for B). Smoothed over 8 ms (`core.rs:297`).
  - Neither Engine (`command.rs`, `core.rs`) nor Mac App (`AudioOutputModel.swift`, `PKMixerView.swift`) offers selectable crossfader curves, cut lag adjustment, or crossfader reverse.
- **What DJ standard does:**
  - **Pioneer DJM-900NXS2 / DJM-A9 / DDJ-FLX10 / rekordbox Performance mode** provide **3 selectable crossfader curves** (verified in DJM-900NXS2 & DJM-A9 manuals):
    1. **Sharp / Cut (Scratch)** — opens to full volume within ~1–2 mm of the edge (configurable cut lag in rekordbox / DDJ-FLX10 Utility).
    2. **Constant / Intermediate (Dipless)** — balanced transition (closest to Summit's current curve).
    3. **Gradual / Smooth Blend** — continuous dip/fade across full travel for long house/techno blends.
  - Plus **THRU** (crossfader disable) and **Crossfader Reverse (Hamster)** in rekordbox / DJM Utility.
- **Severity:** **High** — With a cosine fade over 50% of fader travel, channel B is still −3 dB at 75% travel and only cuts out at the physical stop. Open-format scratching, quick hip-hop/top-40 slam cuts, and chirp/transformer techniques on the DDJ-FLX10 Magvel fader are unusable.
- **Recommended change:** Add `Command::CrossfaderCurve { curve, cut_lag }` supporting at least **Sharp/Cut** (full open after configurable 1–5% cut lag, 2–3 ms smoothing), **Constant/Dipless** (current default), and **Smooth/Linear** (or constant-power across full travel), plus an optional **Disable/Thru** and **Reverse** toggle; expose in mixer settings and map hardware curve switches where MIDI-exposed.

#### [H4] Area 8 — Missing Per-Channel Live Level Meters (Screen & DDJ-FLX10 LEDs)
- **What Summit does:**
  - `Snapshot` (`perform/engine/src/state.rs:94-95`) only publishes `master_level: [f32; 2]` and `cue_level: [f32; 2]`.
  - `PKMixerView.swift:563-594` (`PKMeters`) only renders Master (`MIX`) and Cue (`CUE`) stereo meters; there are **no per-channel level meters** beside the channel faders.
  - Per-channel true-peak data (`Meters::ch[0..7]`, tapped post-Color FX / pre-fader at `core.rs:1551`) is only exposed as 10 s / 60 s numeric text in the 2 Hz Fidelity Ledger deck popover (`FidelityViews.swift:92`).
  - On hardware controllers (`controller/rekordbox.rs:682-688`, `controller/runner.rs:1573-1603`), `Indicator` / `IndicatorHiRes` LEDs are unmapped, so the **DDJ-FLX10's 4 channel LED meters and master LED meter stay dark**.
  - On screen, `PerformLevelMeterView` (`LiveViews.swift:127-205`) maps `−48..0 dBFS` continuously with no dB tick labels, no nominal-0 dB / headroom scale, and no latching CLIP indicator on the meter.
- **What DJ standard does:**
  - **DJM-900NXS2 / DJM-A9 / DDJ-FLX10 / XDJ-AZ** all provide dedicated **pre-fader, post-Trim/EQ/ColorFX per-channel LED meters** (15-segment on DJM-900NXS2/A9, multi-segment on DDJ-FLX10) AND a stereo **Master LED meter**, calibrated with green below nominal 0 dB, orange from 0 dB to +6/+9 dB, red above +7/+10 dB, and a latching **CLIP/OVER** LED (verified in DJM-900NXS2 / DJM-A9 manuals).
- **Severity:** **High** — Gain-staging by eye (spotting a quiet/loud track before bringing the fader up, seeing bass-swap energy, or noticing a channel clipping after EQ/filter boost) is impossible in real time without per-channel meters on screen and on the DDJ-FLX10 hardware.
- **Recommended change:**
  1. Add `channel_levels: [[f32; 2]; DECKS]` (pre-fader, post-Color FX, fast attack / ~300 ms decay matching master/cue) + per-channel and master clip flags to `Snapshot` / `PEFrame`.
  2. Render per-channel meters in `PKMixerView` alongside each channel fader, and add nominal dB markings (e.g., −18 / −12 / −6 / 0 dBFS or DJM-style calibrated scale with clear yellow/red zones and a latching CLIP indicator).
  3. Map rekordbox `Indicator` / `IndicatorHiRes` channel & master level outputs in `rekordbox.rs` + `runner.rs` so DDJ-FLX10 LED ladders come alive.

#### [H5] Area 6 — No Hot Cue Gate Playback While Paused & No Quantized Hot Cue Trigger Timing
- **What Summit does:**
  - `Command::Hotcue` (`perform/engine/src/command.rs:47-51,98-104`) only has `HotcueAction::{Set, Trigger, Clear}` — no release (`down: bool`) event.
  - `Deck::hotcue` (`perform/engine/src/deck.rs:1614-1635`): triggering a set hot cue always calls `self.jump(h); self.play();` whether the deck is playing or paused.
  - `Deck::hotcue` quantizes the *stored position* when setting an empty pad (`self.quantized(self.target_pos())`), but when triggering a set pad while **playing** with `quantize == true`, it jumps **immediately** rather than quantizing the jump timing to the beat grid (note: `PerformModel.swift:1270-1285` preserves beat phase on waveform clicks, not hot cue pads).
  - **Engine default** (`deck.rs:536`) & **App default** (`PerformModel.swift:160`): `quantize = false`.
- **What DJ standard does:**
  - **rekordbox Performance mode** (with DDJ-FLX10 / XDJ-AZ) includes **"During Pause, GATE playback is applied"** (verified in rekordbox Controller › Deck › Hot Cue preferences): while paused, pressing a Hot Cue plays only while held and pauses/returns to that Hot Cue on release (pressing PLAY while holding latches playback). When unchecked, it mimics standard CDJ continuous playback.
  - With **Quantize ON**, Pioneer CDJ / XDJ-AZ / rekordbox quantize **hot cue trigger jumps** to the selected beat-quantize value (e.g., 1/4, 1/2, or 1 beat) so slightly off-time pad hits land locked to the beat.
- **Severity:** **High** — Open-format DJs on DDJ-FLX10/XDJ-AZ rely heavily on Hot Cue Gate mode for cue-drumming, wordplay, tone-play, and silent-pause cue previewing before dropping a track on the 1.
- **Recommended change:** Add `down: bool` (or `HotcueAction::Release`) and a `hotcue_gate: bool` deck/mixer option (defaulting to configurable on/off; when paused and held, behave like CUE preview from that hot cue, latching if PLAY is pressed while held). Also add beat-quantized trigger scheduling (e.g., nearest 1/4 or 1 beat, configurable) when `quantize == true` and playing.

#### [H6] Area 4 & Area 9 — Stem Beat FX Are Pre-Fader and Pre-Time-Stretcher (Tails Cut on Fader Down & Stretched by Keylock)
- **What Summit does:**
  - When a Beat FX unit has a stem `part != 0` on deck `d`, `Core::render_block` routes it via `LaneHook` inside `Deck::render_fx` (`perform/engine/src/core.rs:1503-1522`, `deck.rs:688-733`):
    1. **Pre-fader, pre-EQ, pre-Filter, pre-Trim**: `run_lanes` sums stem FX output back into the deck buffer *before* Gain/Trim, EQ, Filter, Color FX, and Channel Fader (`deck.rs:716-731`). Pulling the channel fader or crossfader down **immediately silences the Vocal Echo / Drum Reverb tail**!
    2. **Pre-time-stretcher under keylock**: When `using_stretch == true`, stem lanes are split and processed **before** `signalsmith-stretch` (`deck.rs:2854-2950`). Wet Reverb/Echo/Delay tails on an isolated vocal stem are therefore fed *through* the phase-vocoder stretcher, smearing reverb tails, altering their timing/pitch if tempo moves, and requiring a fade/re-prime whenever keylock toggles (`deck.rs:744`).
- **What DJ standard does:**
  - On **DDJ-FLX10** (FX PART SELECT: Vocal / Drums / Inst) and **rekordbox Performance mode**, Beat FX echo/reverb tails on an isolated stem are expected to **ring out after you pull the channel fader down** (the signature open-format vocal-echo-out transition!). Exact internal DDJ-FLX10 hardware DSP tap order for Part FX is `"not verified"`, but post-fader spillover on stem echo-out is the primary real-world use case of FX Part Select.
  - Furthermore, time-based FX (Echo, Reverb) should never be fed *into* a phase-vocoder time-stretcher.
- **Severity:** **High** — The #1 open-format use of DDJ-FLX10's FX PART SELECT is **"Vocal Echo Out → pull fader down → drop next track"**. Because Summit's stem Beat FX sit pre-fader, pulling the fader kills the vocal echo tail dead!
- **Recommended change:** Move stem Beat FX processing **after** the time-stretcher (process the separated stem lane post-stretcher, or run a parallel post-fader wet return bus fed by `stem_signal * channel_fader_gain * xf_gain`) so: (a) wet FX tails are never phase-vocoded by keylock, and (b) stem Echo/Reverb/Spiral/Helix tails survive pulling the channel fader or crossfader down, matching whole-channel Beat FX spillover.

#### [H7] Area 5 — Tempo Range Mismatch Across Engine (`±8%`), Mac UI (`±8/16/50%`), and Pioneer Hardware (`±6/10/16/WIDE`)
- **What Summit does:**
  - **Engine default** (`perform/engine/src/deck.rs:514`): `range: 0.08` (**±8%**).
  - **Mac App UI** (`PKControls.swift:542`, `PKRangePicker.full`): only offers **`±8%`, `±16%`, `±50%`** — missing `±6%`, `±10%`, and `WIDE (±100%)`.
  - **Generic controller runner** (`controller/runner.rs:25`): `PITCH_RANGES = [8.0, 16.0, 50.0]`.
  - **XDJ-AZ & rekordbox-imported controllers (DDJ-FLX10)** (`xdjaz_map.rs:36`, `rekordbox.rs:400`): `TEMPO_RANGES = [6.0, 10.0, 16.0, 100.0]`.
  - Because `Deck::new` starts at `±8%` (which is **not** in `[6, 10, 16, 100]`), pressing `TEMPO RANGE` on an XDJ-AZ finds `cur == None` and wraps to `±6%` (`xdjaz_map.rs:312-315`), whereas on DDJ-FLX10 `runner.rs:1066` steps from `8%` to `10%`.
  - **Inconsistent WIDE clamp**: `Deck::set_pitch` (`deck.rs:1132-1135`) computes `rate = 1.0 + value * range`, allowing `0.0` at `-1.0` in `WIDE (±100%)`, whereas `Deck::set_rate` (`deck.rs:1141-1143`) clamps to `0.25..2.667` (`MAX_TEMPO / 1.5`) and `Command::validate` (`command.rs:441-445`) prints the stale error `"pitch range must be 8, 16 or 50"`.
- **What DJ standard does:**
  - **Pioneer CDJ / XDJ-AZ / DDJ-FLX10 / rekordbox** standard tempo ranges are **`±6%`, `±10%`, `±16%`, `WIDE (±100%)`**, with **`±6%`** (or `±10%` in user My Settings) as the standard starting range. Open-format DJs routinely jump 70→128 BPM using `±16%` or `WIDE`.
- **Severity:** **High** — Open-format DJs switching between genres (hip-hop ↔ house ↔ DnB) need `±6 / ±10 / ±16 / WIDE` consistently on screen and hardware; starting at `±8%` breaks muscle memory on the pitch fader throw and creates mismatch between screen and DDJ-FLX10/XDJ-AZ.
- **Recommended change:** Standardize on Pioneer's **`[6.0, 10.0, 16.0, 100.0]`** (`±6`, `±10`, `±16`, `WIDE`, defaulting to `±6%` or `±10%` — configurable in preferences; optionally retain `±8%` only if desired for Technics-style users) across Engine (`deck.rs`), Mac UI (`PKRangePicker`), and controller runner (`runner.rs`), and verify `rate == 0.0` behavior in `WIDE` mode (both varispeed and keylock gracefully handling 0% / paused speed).

#### [H8] Area 5 — DDJ-FLX10 Jog Resolution Assumption (720 Ticks/Rev), Aggressive Pitch Bend, Sluggish Scratch Servo, Silent CDJ-Mode Cueing
- **What Summit does:**
  - **Assumed DDJ-FLX10 jog resolution**: `controller/rekordbox.rs:24,782` sets `PIONEER_JOG_TICKS = 720.0` (based on DDJ-400) for all rekordbox-imported controllers unless manually calibrated via `measure_jog` (`known.rs:94`). Full-size Pioneer mechanical jogs (DDJ-1000 / DDJ-FLX10) send far more ticks/rev than 720 (exact DDJ-FLX10 MIDI ticks/rev `"not verified"` without live capture; XDJ-AZ is verified at `3240.0` MIDI / `9720.0` HID in `xdjaz_map.rs:27-29`). Uncalibrated, DDJ-FLX10 scratching and nudging will run ~3×–4.5× too fast!
  - **Pitch-bend sensitivity**: `Deck::nudge` (`deck.rs:1106-1108`) adds `delta * 0.02` clamped to **`±0.5` (±50% tempo!)** with a 60 ms exponential decay (`deck.rs:2022-2027`). Even with exact jog calibration (`248` engine ticks/rev), spinning the outer jog ring at 1 rev/s produces `248 * 0.02 * 0.06 ≈ +0.30` (**+30% tempo bend**!).
  - **Scratch servo lag**: `Deck::update_speed` (`deck.rs:2038-2046`) tracks `scratch_target` with a **20 ms** proportional divider `(scratch_target - pos) / (0.02 * sr)` plus a `0.35` per-block smoother — creating ~20–25 ms of elastic/rubbery lag on fast baby scratches and chirps.
  - **Silent CDJ-mode jog cueing**: When paused with Vinyl OFF (`!self.scratch && !self.running`), `Deck::jog` (`deck.rs:1091-1097`) calls `jump()` silently; `!running` outputs zeros (`deck.rs:699`). There is **no CDJ frame-stutter audition** when turning the jog while paused.
- **What DJ standard does:**
  - **DDJ-FLX10 / XDJ-AZ / CDJ-3000**: calibrated per-model jog resolution (1 full platter turn = 1.8 s at 33⅓ rpm); outer-ring nudge typically bends tempo gently (~±4–12% at moderate turn speed, exact CDJ curve `"not verified"`); tight, low-latency scratch tracking; and in **CDJ (Vinyl OFF) paused mode**, turning the jog audibly loops the current ~13 ms CD frame (`1/75 s`) so the DJ can hear the exact kick transient and press CUE by ear.
- **Severity:** **High** — Jog feel is the tactile core of live beatmatching and scratching on a DDJ-FLX10 / XDJ-AZ. Oversensitive pitch-bend causes audible pitch warble on micro-nudges; uncalibrated 720-tick assumption makes DDJ-FLX10 unusable out-of-the-box; silent CDJ-mode jog breaks cue-point hunting by ear.
- **Recommended change:**
  1. Measure and hardcode known jog resolutions per Pioneer model (starting with DDJ-FLX10) in `rekordbox.rs` / `known.rs`.
  2. Reduce `nudge` gain (e.g., from `0.02` to ~`0.005–0.008` per engine tick) and lower the bend clamp (e.g., `±0.16` or `±0.20`, or make it non-linear with fine control at slow speeds).
  3. Tighten scratch servo response (`~5–8 ms` tracking constant instead of `20 ms`, keeping velocity smoothing only fast enough to suppress MIDI tick stepping).
  4. Implement optional CDJ frame-stutter audition (~13–15 ms loop around `pos` while jogging a paused deck in non-Vinyl mode).

---

### MEDIUM SEVERITY

#### [M1] Area 1 — No Selectable Channel Fader Curves & Non-Unity Double-Click Reset (`0.8`)
- **What Summit does:**
  - `fader_gain(v) = v²` (`perform/engine/src/dsp.rs:245-248`), fixed with 8 ms smoothing (`deck.rs:561`). At 50% travel, gain is `0.25` (−12.04 dB); at 80%, `0.64` (−3.88 dB).
  - **Engine default** (`deck.rs:557`): `volume: 1.0` (0 dB unity).
  - **App UI default & reset** (`PerformModel.swift:37,147`, `PKMixerView.swift:544`): `PerformDeckUI.volume = 0.8` and `PKChannelFader` double-click reset is `0.8` (−3.88 dB — overwritten by engine's `1.0` on startup, but double-clicking drops the channel by −3.88 dB!).
- **What DJ standard does:**
  - **DJM-900NXS2 / DJM-A9 / DDJ-FLX10 / rekordbox** offer **3 selectable channel fader curves** (top-heavy, linear/gradual, bottom-heavy — verified in DJM-900NXS2 & DJM-A9 manuals). Top of fader (`1.0`) is unity (0 dB), which is the natural reset/full-up position.
- **Severity:** **Medium** — Open-format DJs who use quick upfader drops prefer linear or bottom-heavy curves, while long-blend DJs prefer top-heavy (`v²` / `v³`). Double-clicking a channel fader to −3.88 dB causes unexpected volume drops relative to hardware faders slammed to top.
- **Recommended change:** Add 3 selectable channel fader curves (e.g., Fast/Bottom-heavy `v^0.7` or log-early, Linear `v`, Smooth/Top-heavy `v²` default), and set Mac UI `PKChannelFader.defaultValue` / `PerformDeckUI.volume` to `1.0` to match the engine and hardware unity.

#### [M2] Area 2 — TRIM Knob Range Is `−12..+12 dB` (Cannot Mute to `−∞`, Slightly Hotter Top Than DJM `+9 dB`)
- **What Summit does:**
  - `Command::Trim` validates `-24.0..=12.0` dB (`command.rs:437-440`).
  - Both **Mac UI** (`PerformModel.swift:1326`: `(x - 0.5) * 24`) and **Controller runner** (`controller/runner.rs:34-36`: `trim_from_knob(v) = (v - 0.5) * 24.0`) map `0..1` linearly to **`−12 dB .. +12 dB`** (0 dB at 12 o'clock).
  - Turning a DDJ-FLX10's TRIM knob all the way counter-clockwise still outputs audio at **−12 dB** instead of silence.
- **What DJ standard does:**
  - **Pioneer DJM-900NXS2 / DJM-A9 / DDJ-FLX10 / XDJ-AZ** TRIM range is **`−∞` (full silence) to `+9 dB`** with 0 dB at 12 o'clock (verified in DJM-900NXS2 & DJM-A9 manuals).
- **Severity:** **Medium** — On a DDJ-FLX10, DJs expect full-CCW TRIM to silence a channel (or give >12 dB cut on an unusually loud/mis-analyzed file), and expect +9 dB max boost at full-CW (matching the physical silkscreen on the FLX10/DJM).
- **Recommended change:** Use a two-half TRIM taper: `0.5..1.0` → `0..+9 dB` (or `+12 dB` if preferred, matching silkscreen `+9 dB` for DJM parity), and `0.0..0.5` → `−∞..0 dB` (e.g., smooth dB curve down to −24/−36 dB then fade to 0.0 at bottom, like `eq_gain` or a piecewise curve), and unify `command.rs`, `runner.rs`, and `PerformModel.swift`.

#### [M3] Area 2 — No Explicit Software Headroom Setting (`master_volume = 0.8` Acts as a Hidden −3.88 dB Pad)
- **What Summit does:**
  - **Engine default** (`core.rs:293`) & **App default** (`PerformModel.swift:172`): `master_volume = 0.8` (`fader_gain(0.8) = 0.64` = **−3.88 dB**).
  - Auto-gain targets **`−11.0 LUFS`** (`limiter.rs:312`, capped at `−1.0 dBTP` plus up to `+4.0 dB` `BOOST_OVER_DB` into the limiter for dynamic tracks, `limiter.rs:325`).
  - There is **no separate Headroom pad** (0 / −3 / −6 / −9 / −12 dB). If a DJ moves the DDJ-FLX10's hardware `MASTER LEVEL` knob to 100% (`1.0`), the hidden −3.88 dB pad disappears and two stacked tracks at −11 LUFS + EQ/filter boost immediately hammer the −1.0 dBTP master limiter.
- **What DJ standard does:**
  - **rekordbox Performance mode** provides an explicit **Headroom** preference (`0 / -3 / -6 / -9 / -12 dB`, verified) independent of Master Level, allowing clean gain staging when summing 2–4 decks and FX without relying on keeping the Master knob artificially backed off. (Exact rekordbox Auto Gain LUFS target `"not verified"`.)
- **Severity:** **Medium** — On a DDJ-FLX10, DJs commonly set software Master to full or nominal and control room volume via PA/monitors; losing the hidden −3.88 dB pad causes unexpected master limiting during 2–4 deck open-format blends.
- **Recommended change:** Add an explicit **Headroom** setting (`0 / -3 / -6 / -9 dB`, default `-6 dB` or `-3 dB` given `-11 LUFS` auto-gain) applied pre-Master-Volume (or before Master Limiter), decoupling internal bus headroom from the Master Level knob.

#### [M4] Area 3 — Filter LP Stops at 60 Hz (With +3 dB Body Boost) and HP Stops at 7 kHz
- **What Summit does:**
  - `low_pass_hz(a)` (`perform/engine/src/dsp.rs:286-288`): sweeps `18,000 Hz` down to **`60 Hz`**, AND `DjFilter` (`djfilter.rs:215,338`) applies up to **`+3.0 dB` (`BODY_LP`)** makeup gain as LP closes toward 60 Hz!
  - `high_pass_hz(a)` (`dsp.rs:289-291`): sweeps `20 Hz` up to **`7,000 Hz`** (with up to **`+5.0 dB` `BODY_HP`** makeup, capped by the BS.1770 loudness guard `LOUDER = 1.06`, `djfilter.rs:210,342`).
  - Neither extreme cuts to silence/full-kill.
- **What DJ standard does:**
  - On **DJM-900NXS2 / DJM-A9 / DDJ-FLX10**, sweeping the Color FX Filter all the way CCW (LP) rolls well below 60 Hz (sub-bass disappears/nearly mutes; exact cutoff Hz `"not verified"` in official manual), and full CW (HP) reaches well above 7 kHz (~10–14+ kHz / near-kill) so a DJ can completely wash out a track using only the filter knob.
- **Severity:** **Medium** — On club subs, a 60 Hz LP filter with +3 dB makeup leaves a full-strength 40–55 Hz 808/sub-bass booming at full CCW; full CW at 7 kHz leaves bright hi-hat splash audible when trying to HPF-exit a track.
- **Recommended change:** Extend `low_pass_hz` down to ~`20–25 Hz` (with an optional soft fade-to-kill over the final 5% of travel, and taper `BODY_LP` back off below ~120 Hz) and extend `high_pass_hz` up to ~`12–16 kHz` (keeping the deliberate singing resonance, 24 dB/oct slope, drive, and mid-sweep loudness intact).

#### [M5] Area 3 — Dual In-Series Filter Architecture (`Deck::dj` + `Core::colour[d]` Filter)
- **What Summit does:**
  - Every deck has a built-in `Deck::dj` filter (`deck.rs:3003`, `Command::Filter`) **in series** with `Core::colour[d]` (`core.rs:1540`, `Command::Colour`, which defaults to `ColourKind::Filter`, `core.rs:334`).
  - When a Color-FX controller like DDJ-FLX10 is connected, `rekordbox.rs:703-707` reassigns the hardware CFX knobs to `colour.param` (`Command::Colour`) and `PKMixerView.swift:38-41` hides the mixer's `FILTER` knob in favor of `COLOR`.
  - If `deck.filter` was previously moved off center on screen (or via another controller) and `colour` is also turned in `Filter` mode, **both filters run simultaneously in series** (48 dB/oct + double pre-filter drive), and the user cannot reset `deck.filter` from the DDJ-FLX10.
- **What DJ standard does:**
  - **DJM-900NXS2 / DJM-A9 / DDJ-FLX10 / XDJ-AZ** have **one** per-channel Sound Color FX knob (Filter is one of the selectable Color FX types — not a separate second filter knob in series).
- **Severity:** **Medium** — Accidental double-filtering / orphaned filter state when switching between mouse/screen prep and DDJ-FLX10 live play.
- **Recommended change:** Either unify `deck.filter` with `colour` when `colour_kind == Filter` (keeping a single filter per channel, or clearly auto-centering/showing an indicator if `deck.filter != 0.5` while `colorKnobs` hides it).

#### [M6] Area 4 — Beat FX Channel Select Gaps (`CF.A` / `CF.B` / `SAMPLER`), Missing `1/32` Step, Echo Depth & Tail Truncation
- **What Summit does:**
  - **Channel select** (`fx/mod.rs:39`, `command.rs:475`): supports individual decks `0..7` and `MASTER` (`255`). Does **not** support `CROSSFADER A`, `CROSSFADER B`, or `SAMPLER` as Beat FX targets (note: Sampler sums into `mixbus` before Master FX at `core.rs:1648-1660`, so it can only get Master FX, not dedicated Sampler FX).
  - **Beat step list** (`fx/mod.rs:53`): `BEATS = [1/16, 1/8, 1/4, 1/2, 3/4, 1, 2, 4, 8, 16]`. Missing **`1/32`** (and `1/64` in the step list, though `FxBeats` accepts down to `1/64`).
  - **Echo depth & FX OFF tail truncation**: At `depth = 1.0`, Echo wet gain is `d * (1.8 - 0.6 * d) = 1.2` (+1.6 dB) summed onto unattenuated 100% dry (`fx/unit.rs:593`). Additionally, when switched OFF, `delays.end_in()` forces the feedback down so the tail drops −40 dB within **8 beats** (or 4 repeats) regardless of how high `LEVEL/DEPTH` was set (`fx/unit.rs:589`, `fx/delays.rs:265-269,344-345`).
- **What DJ standard does:**
  - **DJM-900NXS2 / DJM-A9 / DDJ-FLX10** Beat FX `CH SELECT` includes `CH 1–4`, **`CF.A`**, **`CF.B`**, **`MASTER`** (plus `MIC`/`SAMPLER` on DJM/rekordbox).
  - **DJM-900NXS2 / DJM-A9** Roll and Trans step down to **`1/32`** (or `1/16` depending on effect — exact DJM-A9 minimum beat per effect `"not verified"` beyond 1/16–1/32).
  - On DJM Echo, switching FX OFF stops feeding new input and lets the existing delay loop decay naturally at the current `LEVEL/DEPTH` feedback setting (spillover) rather than artificially accelerating decay to 8 beats.
- **Severity:** **Medium** — Missing `CF.A`/`CF.B` and `1/32` affects creative build-ups/rolls, and 8-beat forced Echo cutoff can clip long dubby echo-outs shorter than expected when turning FX OFF instead of pulling the fader.
- **Recommended change:** Add `CF.A`, `CF.B`, and `SAMPLER` to `FxChannel`; include `1/32` in Roll/Trans/Echo beat step lists; relax or remove the 8-beat forced decay clamp on Echo FX OFF (keep only the `LONGEST = 90s` safety cap so natural feedback rings out cleanly).

#### [M7] Area 6 — Loop, Cue & Beat-Jump Edge Cases (Quantize Inconsistencies, No Auto-Cue, No Active Loop / Loop Adjust)
- **What Summit does:**
  1. **`Deck::cue()` ignores `quantize`** (`perform/engine/src/deck.rs:1045`): setting a cue point while paused stores raw `self.target_pos()` even when `quantize == true` (unlike `hotcue`, `loop_in`, `loop_out`, `memory_cue`).
  2. **`Deck::set_loop()` always snaps to grid, ignoring `quantize == false`** (`deck.rs:1639-1641`): `loop_start()` unconditionally calls `g.nearest_beat(p)`, so a DJ cannot grab an off-grid beat loop even with Quantize turned OFF.
  3. **No Auto-Cue on track load**: `reset_for_new_track()` always sets `pos = 0.0, cue_point = 0.0` (`deck.rs:969,980`). `PerformModel.swift:1007-1012` only moves off `0.0` if a previously saved Summit `cuePoint` exists. Tracks with leading silence cue at dead air.
  4. **No Active Loop** (saved loop that auto-engages when playhead reaches it) and **no Loop In/Out Adjust** (pressing `LOOP IN`/`LOOP OUT` during an active loop to trim boundaries with the jog wheel).
  5. **Loop ½× / 2× missing on Mac UI and XDJ-AZ** (`PKDeckView.swift:318-329` only shows `1/2/4/8/EXIT`; `xdjaz_map.rs:318-330` omits halve/double — only `runner.rs:1098-1107` implements them for MIDI controllers).
  6. **Beat Jump Mac UI sizes**: `PerformModel.swift:296` only cycles `[1, 2, 4, 8, 16, 32]` (missing fractional jumps `1/2`, `1/4`, `1/8`, `1/16` and `64` beats).
- **What DJ standard does:**
  - **CDJ / XDJ-AZ / DDJ-FLX10 / rekordbox**: `Quantize` applies consistently to CUE set, Hot Cue set/trigger, Beat Loop, and Manual Loop (and turning Quantize OFF allows free off-grid loops); **Auto Cue** (default ON, `-60 dB` or `1st Memory Cue`, verified) skips leading silence on load; **Active Loop** and **Loop In/Out Adjust** are standard CDJ/rekordbox features; Loop ½× / 2× are dedicated buttons; Beat Jump supports fractional beats (`1/16..64`).
- **Severity:** **Medium** — Leading silence on newly loaded tracks, inability to grab unquantized loops on live-drummer/vocal tracks, and missing Active Loop safety nets slow down open-format transitions.
- **Recommended change:** Respect `self.quantize` consistently in both `cue()` and `loop_start()`; add Auto-Cue on load (configurable: First Audio −60 dB / First Beat / First Memory Cue / Off); add Loop ½× / 2× to Mac UI and XDJ-AZ map; add Active Loop and Loop In/Out Adjust as follow-ups.

#### [M8] Area 8 — Fidelity Ledger Master Limiter/Clip Counter Erroneously Reads the Headphone Pre-Clip Buffer
- **What Summit does:**
  - In `perform/engine/src/core.rs:1678-1692`:
    ```rust
    let pre = &mut self.tmp[..2 * n]; // filled with (headphone blend/split) * headphone_volume
    ...
    self.meters.master_block(master, pre);
    ```
  - Inside `meter.rs:437`: `let lim = self.reducing || pre_clip[0].abs() > 0.9 || pre_clip[1].abs() > 0.9;` increments `m_cur.limited_frames` and `m_cur.limiter_events`, which the Fidelity Ledger displays as **"Master Output soft clip / Limiter engaged"** (`fidelity.rs:300-304`, `FidelityStrings.swift:192-199`).
  - Therefore, in **Split (DDJ-FLX10)** or **Stereo** mode, turning up **Headphone Volume** (so `pre > 0.9`) falsely reports **Master** limiting/soft-clipping even when the Master bus is completely clean!
- **What DJ standard does:**
  - Master clipping/limiting meters must strictly reflect the **Master output bus**, never the headphone monitor amplifier.
- **Severity:** **Medium** — Gives misleading red/amber Master distortion warnings during a live set whenever the DJ cranks their headphones in a loud booth.
- **Recommended change:** Pass `master` (the pre-soft-clip master bus `self.mbuf`) as `pre_clip` to `meters.master_block(master, master)` in Split/Controller mode (or track headphone soft-clip separately from master soft-clip).

---

### LOW SEVERITY

#### [L1] Area 1 — Crossfader Assign (`A / THRU / B`) Missing from Mac UI & Ignored by `PerformModel` Helpers
- **What Summit does:** Engine supports `Command::CrossfaderAssign` (`A / Thru / B`, 4 ms smooth fade, `core.rs:291,599-603`, default even decks = A, odd decks = B), and `rekordbox.rs:410-412` maps hardware assign switches. However, `PKMixerView.swift` has no A/THRU/B UI control, and `PerformModel.swift:826,851` (`updateReference()` and `audibleDecks()`) hardcode `d % 2 == 0` instead of reading `xf_assign` — misreporting which deck is audible/reference when a deck is set to `THRU` or swapped on a DDJ-FLX10.
- **What DJ standard does:** DJM-900NXS2 / DJM-A9 / DDJ-FLX10 / rekordbox expose per-channel `A / THRU / B` crossfader assignment and honor it everywhere (including played-track detection).
- **Severity:** **Low** — Affects 4-deck `THRU` workflows and automatic "Matches" reference / played-track logging.
- **Recommended change:** Expose `xf_assign` in `EngineFrame` / `PerformDeckUI`, honor it in `updateReference()` / `audibleDecks()`, and add a compact A/THRU/B toggle per channel in `PKMixerView`.

#### [L2] Area 2 — Master Limiter OFF Still Silently Engages `soft_clip` at −0.92 dBFS (Mismatch With Recording Tap)
- **What Summit does:** When `Limiter { on: false }` is set, `core.rs:1465` (Split Master output) and `core.rs:1688` (Headphone output) still run `soft_clip(x)` (`dsp.rs:274-283`), which begins nonlinear waveshaping at `|x| > 0.9` (**−0.92 dBFS**). Meanwhile, `self.rec` (`core.rs:1669-1673`) taps `self.mbuf` *before* `soft_clip`, so live output soft-clips below 0 dBFS while 16/24-bit recordings hard-clip at 0 dBFS.
- **What DJ standard does:** Disabling a mixer's peak limiter (e.g., DJM-900NXS2/A9 Utility Peak Limiter OFF) provides a clean linear path up to 0 dBFS without adding nonlinear harmonic distortion between −0.92 dBFS and 0 dBFS.
- **Severity:** **Low** — Only matters when the user explicitly disables the look-ahead limiter (default ON).
- **Recommended change:** When `Limiter` is OFF, hard-clamp at `±1.0` (or keep `soft_clip` strictly as a user-explicit option / safety above `0.98`), so disabling the limiter gives a linear path up to full scale.

#### [L3] Area 3 — Engine vs. App Filter Default Divergence & `Noise` Color FX Silent on Empty Decks C/D
- **What Summit does:**
  - **Engine default** (`djfilter.rs:34-36`): `Shape { resonance: 0.4, width: 1.0, drive: 0.0 }`.
  - **Mac App default** (`AudioOutputModel.swift:120,151-155`): `FilterShape(resonance: 0.9, width: 1.0, drive: 0.5)` (sent on `attach(engine:)`).
  - **Engine default** (`deck.rs:564-569`): `isolator: true` (290 Hz low crossover). **Mac App default** (`AudioOutputModel.swift:156`): `eqIsolator = false` (EQ mode, −26 dB, 220 Hz).
  - In `core.rs:1516`, `live[d]` is always `true` for decks 0–1 (A/B) even when empty, so `Noise` Color FX plays on an empty Deck A/B channel, but for empty decks 2–3 (C/D), `live[d]` is `false`, so `Noise` Color FX produces silence on empty C/D channels!
- **What DJ standard does:** On DJM-900NXS2 / DJM-A9 / DDJ-FLX10, `Noise` Sound Color FX generates noise on any channel (1–4) regardless of whether a track is loaded.
- **Severity:** **Low** — Headless/Android/test runs behave differently from the Mac app due to default drift; 4-deck DJs using an empty channel 3 or 4 as a dedicated Noise sweep riser get silence.
- **Recommended change:** Sync Engine defaults (`Deck::new` `isolator: false`, `Shape::default` or explicit profile) with Mac App defaults, and include `self.colour_kind == ColourKind::Noise && self.colour[d].active()` in `live[d]` (`core.rs:1516`).

#### [L4] Area 5 — Vinyl Speed Adjust Missing from UI / XDJ-AZ Unmapped; Keylock Remains Active at Exact 0.00% Pitch
- **What Summit does:**
  - `VinylSpeed` / `VinylTimes` exist in `command.rs:107-110` and `deck.rs:33-83` (default `Vinyl::INSTANT`), with unmeasured placeholder `AZ_VINYL_TIME_S = [0.2, 0.4, 0.7, 1.1, 1.6]` s. Not exposed in Mac UI, and XDJ-AZ's physical Vinyl Speed Adjust knob CC `0x1E` is unmapped (`xdjaz_map.rs:519`).
  - `Deck::want_stretch()` (`deck.rs:994-1002`) keeps `signalsmith-stretch` in-path even when `keylock == true`, `rate == 1.0`, and `key_shift == 0.0` (which `fidelity.rs:248` itself flags as a small fidelity cost).
- **What DJ standard does:** XDJ-AZ / CDJ-3000 expose Vinyl Speed Adjust directly on hardware; Master Tempo at 0.00% bypass behavior on Pioneer hardware is `"not verified"`.
- **Severity:** **Low** — Minor ergonomics gap for brake/start transitions and marginal transparency at 0.00% with keylock on.
- **Recommended change:** Map XDJ-AZ CC `0x1E` to `VinylSpeed` / `VinylTimes`, expose brake/start time in deck settings, and consider optional transparent bypass of `signalsmith-stretch` when `|rate - 1.0| < 1e-4 && key_shift == 0.0` (with 3 ms crossfade on pitch move).

#### [L5] Area 9 — `Build` Macro Still Runs in External-Mixer (`bypass_fx`) Mode
- **What Summit does:** In `core.rs:1525-1531`, `self.build[d].process(...)` runs *before* the `let bypass = self.decks[0].bypass_fx;` check (`core.rs:1532`), so Build FX run on the deck streams even in External-Mixer (XDJ-AZ) mode — actually useful since XDJ-AZ maps `SHIFT + PAD FX 1–4` to Build (`xdjaz_map.rs:362-366`), though worth noting in the signal chain since EQ/Deck Filter/Color FX are all bypassed in that mode.
- **What DJ standard does:** External-mixer mode typically bypasses software mixer EQ/Filter/CFX while allowing software deck/pad FX (as rekordbox does for Pad FX / Release FX).
- **Severity:** **Low** — Informational/consistency note (intentional for XDJ-AZ Build pads, but ensure `BuildKnobs` cannot accidentally double-process if an external mixer's Color FX are also used).
- **Recommended change:** Document explicitly in `DESIGN.md` / external-mixer UI; no audio break.

#### [L6] Area 10 — Post-Limiter Output SRC Overshoot, `fidelity.rs` Sinc Label Typo, and 16-Bit Dither Scale Detail
- **What Summit does:**
  - `OutputResampler` / `MultiResampler` (`output.rs:1244,1327,1452,1580-1635`) runs **after** the Master Limiter and `soft_clip`. When `device_sr != engine_sr`, band-limited sinc resampling can produce minor Gibbs ringing overshoots slightly above `1.0` (if limiter is off), and `build` / `build_split` (`output.rs:1284,199-215`) do not `.clamp(-1.0, 1.0)` before `T::from_sample` (unlike `build_ext` at `output.rs:1388-1389`).
  - `perform/engine/src/fidelity.rs:146` says `ALGO_VARISPEED = "Kaiser-windowed sinc, 16 zero crossings"`, whereas `interp.rs:20` actually uses **`ZEROS = 24`** zero crossings.
  - `Dither::for_device` (`output.rs:1674-1680`) quantizes `f32` to `step(v, 32_768.0) / 32_768.0` for `I16` devices (whereas `record.rs:769,875` uses `32_767.0`), then passes that `f32` to `cpal::FromSample<f32>` (which can suffer slight float→i16 boundary rounding mismatch depending on `dasp_sample`). No 24-bit TPDF dither on 24-bit WAV/FLAC recordings (`record.rs:833-838` uses plain rounding — negligible at −144 dBFS).
- **What DJ standard does:** True-peak limiting sits at the final output rate (or leaves ≥1 dBTP margin, which Summit's −1.0 dBTP limiter *does* when ON), and integer conversion clamps cleanly with direct integer dither.
- **Severity:** **Low** — Rarely hit in practice (auto-rate matching avoids output SRC on idle, and CoreAudio typically opens `F32`, not `I16`), and the limiter's −1.0 dBTP ceiling absorbs normal sinc overshoots.
- **Recommended change:** Clamp `[-1.0, 1.0]` before `T::from_sample` in `build` and `build_split`; fix `ALGO_VARISPEED` string in `fidelity.rs:146` from `16` to `24`; unify `Dither` to produce `i16` directly when writing to `I16` streams.

---

### DELIBERATE DESIGN CHOICES (NOT FAULTS)

The following behaviors are intentional design decisions matching user preferences and product direction, and are **not** audited as faults:

1. **Tempo-Only Sync Default (Item 1.1)**
   - **Design intent:** `SYNC` matches tempo only and never jumps/moves the track; tempo+beat phase lock is opt-in.
   - **Current codebase note:** `perform/engine/src/core.rs:823-1080` (`drive_sync`, `sync`, `align_paused`) on `main` still implements tempo+beat phase-lock pending merge of `ready/sync-tempo` (item 1.1).
2. **Filter Sound Character (2026-12-24 Blind Test Taste)**
   - **Implementation:** `AudioOutputModel.swift:120` (`resonance: 0.9, width: 1.0, drive: 0.5`, `filterCharacter: "classic"`) driving `djfilter.rs` — steep 24 dB/oct 2-stage TPT SVF, singing self-damped high resonance (`Q2` up to `12.0` with 1 ms diode-style envelope damping), 2× oversampled ADAA `Soft` drive, body-compensated loud sweep (`BODY_LP`/`BODY_HP` guarded to `1.06×` BS.1770 loudness), plus 4 selectable characters (`Smooth`, `Classic`, `Warm`, `Acid`).
3. **Clean, Bright Beat FX Echo**
   - **Implementation:** `fx/delays.rs:41,72,102` — minimal saturation (`CLEAN = 0.02`), open 9.5 kHz 2-pole Butterworth loop low-pass, dry ducking (`0.55`), bass-mono wet path (`200 Hz`), and subtle stereo widening (`wide: 0.4`), kept distinct from dirty `Dub Echo` and `Spiral`.
4. **Long, Bright Beat FX Reverb**
   - **Implementation:** `fx/mod.rs:177,192`, `fx/reverb.rs`, `fx/unit.rs:601-642` — default `8.0` beats decay (~4.0 s at 120 BPM, ~4.7 s at 102 BPM) and bright default `param = 0.6` on an 8-line Hadamard-diffused modulated FDN with bass-mono wet output and dry ducking.
5. **Dual EQ Modes: True DJ EQ (App Default, −26 dB) + Full-Kill Isolator**
   - **Implementation:** `dsp.rs:236-242` (`EQ_FLOOR_DB = -26.0`, +6 dB boost), `AudioOutputModel.swift:156` (`eqIsolator = false` default), switchable in Audio Output menu and EQ right-click menu. *(EQ band shape itself is tracked separately as 1.2.)*
6. **Audiophile Safety & Transitions (`Limiter`, `PeakShave`, `echo_follow`)**
   - **Implementation:** 4× BS.1770 true-peak look-ahead master & cue limiters (`limiter.rs`), keylock `PeakShave` (`peakshave.rs`), post-fader `Space`/`Dub Echo` tail instances (`core.rs:1612-1623`), and `echo_follow` tempo-tracking echo-out tails (`core.rs:1330-1356`).

---

## 3. Appendix A — Verified End-to-End Signal Chain

```mermaid
flowchart TD
    SRC["1. Audio File<br/>summit_codec::decode_stereo → f32 stereo<br/>(track.rs:107)"] --> FSRC["2. Offline File SRC (if file_sr ≠ engine_sr)<br/>rubato::Fft&lt;f32&gt; chunk=1024 parallel L/R<br/>(track.rs:69,129-155)"]

    FSRC --> STEMS["3. Source Read + Stems Mix<br/>g_inst·mix + Σ(g_k - g_inst)·stem_k, 12 ms linear ramp<br/>(stems.rs:254-380)"]

    STEMS -->|"Varispeed (!keylock &amp;&amp; key_shift==0<br/>OR scratch / reverse / vinyl ramp)"| VARI["4a. Varispeed Resampler<br/>24-zero Kaiser sinc (β=7.9, fc=0.93/speed)<br/>3 ms seam xfade + 4 ms transport fade<br/>(interp.rs, deck.rs:2125-2258)"]
    VARI --> SFXV["4b. Stem Beat FX (part ≠ 0, varispeed)<br/>FxUnit::process on separated stem lane → summed back<br/>(deck.rs:695-698,741-770)"]

    STEMS -->|"Keylock OR key_shift ≠ 0<br/>(not scratch/reverse/ramp)"| KEYSH["4c. Key Shift Pre-Resample<br/>Phases polyphase Kaiser sinc @ 2^(st/12)<br/>(phases.rs, deck.rs:2835-2898)"]
    KEYSH --> SFXS["4d. Stem Beat FX (part ≠ 0, keylock)<br/>FxUnit::process PRE-STRETCHER in source domain<br/>(deck.rs:2854-2950)"]
    SFXS --> STR["4e. Signalsmith Stretch<br/>default preset: 120 ms block / 30 ms hop<br/>(deck.rs:468-474,2958-2959)"]
    STR --> PSHV["4f. PeakShave (1.5 ms look-ahead)<br/>shaves stretch-grown peaks to track.peak ≤ 1.0<br/>+ 3 ms xfade + 4 ms transport fade<br/>(peakshave.rs, deck.rs:2960-2963)"]

    SFXV --> GAIN["5. Auto-Gain + Trim<br/>gain_s (8 ms): 10^((auto_db + trim_db)/20)<br/>(deck.rs:716-728)"]
    PSHV --> GAIN

    GAIN -->|"bypass_fx == false"| EQ["6. 3-Band EQ / Isolator<br/>LR4 24 dB/oct (220/2800 Hz EQ, 290/2800 Hz Iso)<br/>bit-exact bypass when all knobs = 0.5<br/>(deck.rs:2990-3002, dsp.rs:141-242)"]
    EQ --> DFLT["7. Deck Filter (Deck::dj)<br/>2-stage SVF 24 dB/oct, drive, body makeup<br/>(deck.rs:3003, djfilter.rs)"]
    DFLT --> BLD["8. Build Macro (Core::build[d])<br/>(also runs when bypass_fx == true)<br/>(core.rs:1525-1531)"]
    GAIN -->|"bypass_fx == true (Ext Mixer)"| BLD

    BLD -->|"bypass_fx == false"| CFXPRE["9. Color FX — Pre-Fader (Core::colour[d])<br/>(saves dry pre-CFX to self.dry if Space/DubEcho)<br/>(core.rs:1533-1541)"]
    CFXPRE --> CHMTR["10. Channel True-Peak Meter (Fidelity Ledger)<br/>Meters::feed(d) — pre-fader, post-Color FX<br/>(core.rs:1550-1552)"]

    CHMTR -->|"× pfl_s (8 ms)"| CUEBUS["Cue Bus Sum (cuebus)<br/>(core.rs:1636-1640)"]
    CHMTR -->|"× fader_gain(vol) × xf_gain(assign)<br/>(v² × dipless cosine, 8 ms smooth)"| POSTF["11. Post-Fader Channel"]

    POSTF --> CFXPOST["12. Color FX — Post-Fader Tail (Core::colour_out[d])<br/>Space &amp; Dub Echo fed by self.dry × fader × xf<br/>(core.rs:1612-1623)"]
    CFXPOST --> CHFX["13. Whole-Channel Beat FX (part == 0, ch == d)<br/>post-fader, post-crossfader, echo_follow<br/>(core.rs:1625-1632)"]
    CHFX --> MIXBUS["14. Master Bus Sum (mixbus)<br/>+ Sampler output (core.rs:1648-1655)"]

    SAMP["Sampler (64 slots)<br/>(sampler.rs)"] -->|"Master mix"| MIXBUS
    SAMP -->|"if sampler.cue"| CUEBUS

    MIXBUS --> MFX["15. Master Beat FX (channel == MASTER)<br/>(core.rs:1656-1660)"]
    MFX --> MVOL["16. Master Volume<br/>mbuf = mixbus × fader_gain(master_volume)<br/>(core.rs:1661)"]

    MVOL --> MLIM["17a. Master Look-Ahead True-Peak Limiter<br/>4× 32-tap sinc, −1.0 dBTP, ~1.9 ms delay<br/>(limiter.rs, core.rs:1663-1666)"]
    CUEBUS --> CLIM["17b. Cue Look-Ahead True-Peak Limiter<br/>identical delay for phase alignment<br/>(limiter.rs, core.rs:1664)"]

    MLIM --> REC["18a. Recording Tap &amp; Live Peak Meter<br/>master_level, rec (WAV f32/24/16, FLAC 24/16)<br/>(core.rs:1667-1675)"]
    CLIM --> REC

    MLIM -->|"Master Out (Split mode)"| MSC["19a. Master soft_clip (|x| &gt; 0.9)<br/>(core.rs:1463-1466)"]
    MLIM -->|"POST-MasterVolume!"| HPMIX["19b. Headphone Mix (Blend linear / Split mono)<br/>× fader_gain(headphone_volume)<br/>(dsp.rs:262-270, core.rs:1677-1685)"]
    CLIM --> HPMIX
    HPMIX --> HPSC["19c. Headphone soft_clip (|x| &gt; 0.9)<br/>(core.rs:1686-1689)"]

    MSC --> OSRC["20. Output Streaming Resampler (if dev_sr ≠ eng_sr)<br/>MultiResampler 24-zero Kaiser sinc<br/>(output.rs:1580-1635)"]
    HPSC --> OSRC
    OSRC --> DITH["21. 16-bit TPDF Dither (I16 devices only)<br/>&amp; cpal::FromSample → CoreAudio / DAC<br/>(output.rs:1652-1681)"]

    BLD -->|"bypass_fx == true"| EXTFX["Ext-Mixer Path: Pre-fader Beat FX<br/>+ Sampler + soft_clip (if gain_db &gt; 0)<br/>→ clamp ±1.0 → MultiResampler → DAC pairs<br/>(core.rs:1453-1460,1557-1565, output.rs:1388)"]
```

---

## 4. Appendix B — Engine Defaults vs. Mac App Defaults

| Parameter | Engine Default (`perform/engine/src/`) | Mac App Default (`mac/Sources/Summit/Perform/`) | Match? | Notes / Impact |
|---|---|---|---|---|
| **EQ Mode** | **Isolator** (`isolator: true`, full kill, 290 Hz low XO) — `deck.rs:564-569` | **EQ** (`eqIsolator = false`, −26 dB cut, 220 Hz low XO) — `AudioOutputModel.swift:156` | **Differs** | App sends `eq_isolator: false` on `attach(engine:)` (`AudioOutputModel.swift:212`). |
| **Filter Shape** | `res: 0.4, width: 1.0, drive: 0.0` — `djfilter.rs:34-36` | `res: 0.9, width: 1.0, drive: 0.5` — `AudioOutputModel.swift:120` | **Differs** | App sends blind-test taste on `attach(engine:)` (`AudioOutputModel.swift:210`). Deliberate user taste; headless/tests use engine default. |
| **Filter Character** | `Classic` — `djfilter.rs:48` | `"classic"` — `AudioOutputModel.swift:155` | Match | 24 dB/oct 2-stage TPT SVF. |
| **Channel Volume** | `1.0` (0 dB unity) — `deck.rs:557` | `0.8` (−3.88 dB) in `PerformDeckUI` & `PKChannelFader.defaultValue` — `PerformModel.swift:37,147`, `PKMixerView.swift:544` | **Differs** | Overwritten by engine's `1.0` once audio starts, but double-click resets UI fader to `0.8` (−3.88 dB). |
| **Channel Fader Curve** | `v²` (fixed) — `dsp.rs:245-248` | Same (no selector) | Match | No selectable curves. |
| **Crossfader Position / Curve** | `0.5`, dipless cosine (fixed) — `core.rs:292`, `dsp.rs:252-258` | `0.5`, same (no selector) — `PerformModel.swift:171` | Match | No selectable curves / cut lag. |
| **Crossfader Assign** | Even = `A`, Odd = `B` — `core.rs:290` | Not exposed in UI; helpers hardcode `d % 2 == 0` — `PerformModel.swift:826,851` | **Differs** | UI helpers ignore hardware `THRU`/swap. |
| **Master Volume** | `0.8` (−3.88 dB) — `core.rs:293` | `0.8` — `PerformModel.swift:172` | Match | Acts as implicit headroom pad. |
| **Headphone Volume** | `0.8` (−3.88 dB) — `core.rs:294` | `0.8` — `PerformModel.swift:173` | Match | — |
| **Cue Mix / HP Mode** | `0.5`, `Blend` (`split: false`) — `core.rs:295-296` | `0.5`, `.blend` — `PerformModel.swift:174-175` | Match | Linear blend (−6 dB dip at 0.5); Split ignores `cue_mix`. |
| **Trim Range** | Command accepts `−24..+12 dB` — `command.rs:437` | UI & Controller runner map `0..1` → `−12..+12 dB` — `PerformModel.swift:1326`, `runner.rs:34` | **Differs** | Neither reaches `−∞` mute. |
| **Auto-Gain** | `true` (−11.0 LUFS, −12..+6 dB, +4 dB `BOOST_OVER_DB`) — `deck.rs:483`, `limiter.rs:312-325` | `true` — `AudioOutputModel.swift:150` | Match | Sent on `attach(engine:)`. |
| **Master & Cue Limiter** | `Core::new`: `limiting: false` (`core.rs:343`); Live `output_thread`: `true` (`output.rs:582`), `lim.on: true` (`limiter.rs:117`) | `limiter = true` — `AudioOutputModel.swift:149` | Match (live) | Offline renders bypass limiter; live output enables it. |
| **Pitch Range & Choices** | Default `±8%` (`deck.rs:514`); Runner `[8, 16, 50]` (`runner.rs:25`); XDJ-AZ / FLX10 `[6, 10, 16, 100]` (`xdjaz_map.rs:36`, `rekordbox.rs:400`) | UI `PKRangePicker`: `[8, 16, 50]` — `PKControls.swift:542` | **Differs** | Missing `±6%`, `±10%`, `WIDE` in UI; engine default `±8%` outside Pioneer cycle. |
| **Keylock / Master Tempo** | `false` — `deck.rs:515` | `false` — `PerformModel.swift:136` | Match | — |
| **Quantize (Deck)** | `false` — `deck.rs:536` | `false` — `PerformModel.swift:160` | Match | — |
| **FX Quantize** | `true` — `fx/unit.rs:111` | Follows engine (`true`) — `PerformFX.swift:220` | Match | — |
| **Beat FX Defaults** | FX1: Echo, ½ beat, depth 0.5, OFF, `MASTER`; FX2: Echo, ½ beat, depth 0.5, OFF, Deck B (`1`); Reverb: 8 beats, `param: 0.6` — `fx/unit.rs:106-143`, `fx/mod.rs:176-192` | Follows engine on first launch (`PerformFX.swift:75`) | Match | — |
| **Color FX Default** | `Filter`, knob `0.5`, `param: 0.5` (Filter uses `filter_shape.resonance`) — `core.rs:334`, `fx/colour.rs:70-73` | Follows engine; Filter `param` synced with `filterShape.resonance` (`0.9`) — `PerformFX.swift:109-119` | **Differs (Filter param)** | Driven by App's `filterShape.resonance = 0.9`. |
| **Vinyl Speed Adjust** | `Vinyl::INSTANT` (0 s all) — `deck.rs:78` | Not exposed in UI | Match (off) | XDJ-AZ CC `0x1E` unmapped. |
| **Audio Buffer Size** | `OutputConfig::default()`: `128` frames (`buffer.rs:14`, `engine.rs:47`); `null`: `256` (`engine.rs:54`) | `nil` (uses engine default `128`, selectable `64/128/256/512`) — `AudioOutputModel.swift:59,158` | Match | Auto-steps up after 3 dropouts in 10 s; min `128` at ≥88.2 kHz (`output.rs:52`). |
