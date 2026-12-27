# Summit: Perform — design

Two-deck DJ mixing inside Summit, on the Mac and on the FiiO JM21, driven by a Hercules DJControl MIX.
Headphones only for now: one stereo output, with the master and the cue mixed into it.

## Shape

One real-time engine, written in Rust, shared by both apps. Everything else in Summit stays as it is.

```
            ┌────────────────────── perform-engine (Rust) ──────────────────────┐
 MIDI bytes │ control: DJControl MIX map → Command                               │
 ─────────► │ decks ×2: decode (symphonia) → time-stretch (keylock) → EQ/filter  │
            │ mixer: master bus + cue bus → headphone blend / split → output     │──► audio out (cpal:
            │ analysis: waveform summary, beat-grid phase (BPM comes from Summit) │     CoreAudio / AAudio)
            └───────────────▲───────────────────────────────▲────────────────────┘
                            │ PyO3 module                    │ JNI (cdylib, aarch64-linux-android)
               Summit server (Python, Mac)         Summit Android app (Kotlin)
               + Perform page in the web UI         + Perform screen in Compose
               + MIDI via CoreMIDI (in Rust)        + MIDI via android.media.midi (BLE), raw bytes → engine
```

- The controller → audio path never crosses Python or Kotlin on its way to the sound card: MIDI bytes go straight into the
  engine, which owns its own audio thread. The UI only reads state (positions, waveforms, levels) and sends the same
  commands the controller does.
- The library comes from Summit: tracks, BPM, Camelot key, tags, playlists. Search by tag/vibe is the Perform browser.
- Not a full Rust rewrite of Summit: the analysis pipeline (CLAP, Discogs-EffNet, UMAP, HDBSCAN) is Python-native and
  runs offline, so a port buys no speed you'd feel and stalls Perform by months. Revisit only for a measured bottleneck.

## Audio

- Engine renders internally as two separate stereo buses, **master** and **cue**, mixed only at the output stage, so a
  second physical output (speakers) later is a routing change, not a rewrite.
- Headphone modes (Shift + PFL on the controller, and a button in the UI):
  - **Blend**: headphone = (1−m)·cue + m·master, m from the cue-mix control.
  - **Split**: left = mono cue, right = mono master.
- Formats in the library: mp3 (2049), m4a AAC/ALAC (1349), aiff/aif (536), wav (145). One decoder for all of them
  (`perform/codec`, see **Codecs** below).
- Keylock: Signalsmith Stretch (MIT). Pitch fader range ±8% default, ±16/±50 selectable.
- Read-only: the engine opens library files for reading only (Summit CLAUDE.md rule). Any caches go under `data/`.

## Controller: Hercules DJControl MIX

Source: Mixxx's mapping (`Hercules DJControl MIX.midi.xml`, `Hercules-DJControl-MIX-scripts.js`), message numbers only.
Mixxx documents USB; BLE messages are assumed identical and must be checked on the device.

| Control | Status | Note / CC | Encoding |
|---|---|---|---|
| Shift | 0x90 | note 0x03 | held when ≥ 0x40 |
| Vinyl (scratch mode) | 0x91 | note 0x03 | toggle |
| Play / Cue / Sync / PFL — deck A | 0x91 | notes 0x07 / 0x06 / 0x05 / 0x0C | button; shifted on 0x94 |
| Play / Cue / Sync / PFL — deck B | 0x92 | notes 0x07 / 0x06 / 0x05 / 0x0C | button; shifted on 0x95 |
| Jog touch A / B | 0x91 / 0x92 | note 0x08 | button |
| Jog top (scratch) A / B | 0xB1 / 0xB2 | CC 0x0A | relative: 0x01 cw, 0x7F ccw; shifted (seek) on 0xB4 / 0xB5 |
| Jog edge (nudge) A / B | 0xB1 / 0xB2 | CC 0x09 | relative |
| Pitch fader A / B | 0xB1 / 0xB2 | CC 0x08 MSB + CC 0x28 LSB | 14-bit; soft takeover |
| Volume A / B | 0xB1 / 0xB2 | CC 0x00 | 7-bit |
| EQ low A / B | 0xB1 / 0xB2 | CC 0x02 | 7-bit |
| Filter A / B | 0xB1 / 0xB2 | CC 0x01 | 7-bit |
| Crossfader | 0xB0 | CC 0x00 | 7-bit |
| Master volume / headphone volume | 0xB0 | CC 0x03 / CC 0x04 | 7-bit |
| Pads A / B | 0x96 / 0x97 | hot cue 0x00–03 (shift clear 0x08–0B), loop 0x30–33, FX 0x20–23, sampler 0x10–13 | button |

- LEDs: same status/note as the button, 0x7F on, 0x00 off (hot-cue pads reportedly 0x7E; unverified).
- On connect send `B0 7F 7F` (controller reports all knob and fader positions); on exit `B0 7F 00` (LEDs off).
- To check on the device: BLE message parity, pad-mode buttons (not in Mixxx's map), the Filter/Bass toggle.
- Mac over Bluetooth: pair once in Audio MIDI Setup › MIDI Studio › Bluetooth Configuration. USB needs nothing.

## Build order

1. Engine crate + a test harness: load two files, play, pitch with keylock, crossfade, cue blend/split; unit tests on
   the mixer maths and the MIDI map; render-to-WAV tests so audio is checked without speakers.
2. Mac: PyO3 module in the Summit server, a Perform page (two decks, waveforms, browser from Summit), controller over
   CoreMIDI. Screenshots at desktop and phone width per CLAUDE.md.
3. Android: NDK build of the engine, JNI, Perform screen in Compose, BLE MIDI. Install on the JM21 with the existing
   updater.
4. Beat-grid phase and sync, hot cues saved in Summit's database (not rekordbox's), waveform colouring.

## Interface contract (all three sides build against this)

Cargo workspace at `perform/`:

- `perform/engine` — crate `perform_engine`. `Engine::new(OutputConfig)` opens the default output with cpal and owns the
  audio thread. `load(deck, path, bpm: Option<f64>)` decodes on a worker thread (state shows `loading`).
  `command(Command)`, `midi_in(&[u8])` (DJControl MIX map → Commands), `state() -> State`,
  `waveform(deck) -> Waveform`. Lock-free hand-off to the audio thread (no locks or allocation in the callback).
- `perform/py` — PyO3 module `summit_perform`, built with maturin, a path dependency of Summit's `pyproject.toml`:
  `Engine()`, `.load(deck:int, path:str, bpm:float|None)`, `.command(json:str)`, `.state() -> str` (JSON),
  `.waveform(deck) -> bytes`, `.midi_ports() -> list[str]`, `.connect_midi(name:str|None) -> bool` (None = first port
  whose name contains "DJControl"; True if connected now; either way the engine reconnects when the controller comes
  back). `.command` raises `ValueError` on bad JSON or values.
  Additive: `Engine(output=None|"default"|"null", sample_rate=None, buffer_frames=None, midi=True)` (`"null"` = no
  sound card, for tests; `midi=False` = don't watch for the controller), `.midi_in(bytes)` (feed controller bytes by
  hand), `.sample_rate`. `Engine()` already watches for a DJControl port, so `connect_midi` is only needed to pick
  another port. Type stub: `perform/py/summit_perform.pyi`.
- `perform/android` — cdylib `perform_jni` for `com.willlauer.summit.perform.PerformEngine`: `nativeCreate(): Long`,
  `nativeLoad(h, deck, path, bpm)`, `nativeCommand(h, json)`, `nativeState(h): String`, `nativeMidi(h, ByteArray)`,
  `nativeWaveform(h, deck): ByteArray`, `nativeDestroy(h)`. Kotlin owns BLE MIDI and forwards raw bytes.
  Types: `h: Long`, `deck: Int`, `bpm: Double` (≤ 0 or NaN = unknown). Errors throw `RuntimeException`
  (`nativeCommand` with bad JSON, a null handle). Instance methods or companion `@JvmStatic` both work (the receiver is
  ignored). Additive, for LED feedback: `nativeMidiConnected(h, connected: Boolean)` (call on BLE connect/disconnect:
  resets soft takeover and queues `B0 7F 7F` + a full LED refresh) and `nativeMidiOut(h): ByteArray` (poll ~every
  20 ms; send the bytes, whole 3-byte messages, to the controller).

- `perform/ffi` — crate `perform_ffi`, staticlib `libperform_ffi.a` for the native Mac app (Swift, in-process). Header
  `mac/Sources/CPerformEngine/include/perform_engine.h` (hand-written; `ffi/tests/ffi.rs::layout_matches_header` and
  `_Static_assert`s keep the structs in step), Swift wrapper `mac/Sources/PerformEngine`, built by
  `mac/scripts/build-engine.sh`. `pe_create(PEConfig*)` / `pe_destroy`, `pe_load(h, deck, path, bpm|NaN, &gen)`,
  `pe_command_json(h, json)` and `pe_command(h, PECommand*)` (typed, no JSON: kind + deck + arg/arg2 + value),
  `pe_frame(h, PEFrame*)` (per-display-frame fast path: all per-deck transport/mixer fields, levels, engine time,
  `host_time`, `seq`; ~0.1 µs, no allocation), `pe_state_json` (slow path), `pe_waveform` (+ `pe_bytes_free`), MIDI
  (`pe_midi_in`, `pe_midi_ports_json`, `pe_connect_midi`, external-controller calls), errors as negative return
  codes + thread-local `pe_last_error()`. Callable from any thread; never blocks the audio thread.
  Engine additions for it (additive, 2026-12-17): `Snapshot.host_ticks` (host clock at publish —
  `mach_absolute_time` on Apple, the `CACurrentMediaTime` base — so UIs extrapolate positions to the display time),
  `state::{host_ticks, host_seconds, Frame, DeckStatus}`, `Engine::frame()` (resolved per-frame state, no JSON) and
  `Engine::load_with_gen()` (returns the load generation, shown as `Frame::load_gen`, to await a load).

Commands are JSON, `{"type": ..., "deck": 0..3, ...}` (4 decks since 2026-12-18; decks 2/3 = C/D, idle and not
rendered while empty). Knobs are 0..1 with 0.5 = centre/flat unless noted.

| type | fields |
|---|---|
| `play` / `pause` / `toggle_play` | deck |
| `cue` | deck, `down: bool` (CDJ cue: stopped → set/return; held at cue point → preview) |
| `seek` | deck, `seconds` |
| `set_cue` | deck, `seconds` (the cue point exactly there, whatever quantize says; a deck that does not play goes to it) |
| `jog` | deck, `delta` (ticks, ±), `mode`: `scratch` \| `nudge` \| `seek` |
| `jog_touch` | deck, `down` |
| `pitch` | deck, `value` −1..1 (scaled by range) |
| `pitch_range` | deck, `percent`: 8 \| 16 \| 50 |
| `keylock` | deck, `on` |
| `sync` | deck (match tempo to the other deck; phase when both have grids) |
| `volume` | deck, `value` |
| `eq` | deck, `band`: `low` \| `mid` \| `high`, `value` (0 = kill, 0.5 = flat, 1 = +6 dB) |
| `filter` | deck, `value` (0.5 off, <0.5 low-pass, >0.5 high-pass) |
| `pfl` | deck, `on` |
| `crossfader` | `value` (0 = A, 1 = B) |
| `master_volume` / `headphone_volume` | `value` |
| `cue_mix` | `value` (0 = cue only, 1 = master only) |
| `headphone_mode` | `mode`: `blend` \| `split` |
| `hotcue` | deck, `index` 0..7, `action`: `set` \| `trigger` \| `clear`; optional `seconds` for `set` (restore saved cues) |
| `loop` | deck, `beats` (0 = exit loop) |
| `eject` | deck |
| `vinyl_speed` | deck, `on`, `method`: `touch` \| `touch_release` \| `release`, `time` 1..5 (XDJ-AZ Vinyl Speed Adjust; default off) |
| `vinyl_times` | deck, `touch`, `release`, `brake`, `start`: seconds 0..10 for 1× ↔ stop (tuning against captures) |
| `reverse` | deck, `on` (reverse playback; cleared on load) |
| `sync_mode` | deck, `on` (latched beat sync: tempo + phase to the master now, then a continuous phase lock; moving this deck's pitch turns it off) |
| `sync_grid` | deck, `mode` `static` \| `dynamic` (the grid this deck plays, loops, jumps, quantizes and syncs to) |
| `master` | deck (make it the tempo master; otherwise auto: the playing deck, handed over when the master stops) |
| `key_sync` | deck, `on` (keylock on + key shift so the deck's Camelot number matches the master's, within ±6 semitones) |
| `key` | deck, `key` −1..23 (track key: tonic semitone C = 0 + 12 if minor; −1 unknown). `Engine::set_track_info` sends it |
| `key_shift` | deck, `semitones` −12..12 (through the stretcher; turns key sync off) |
| `beat_jump` | deck, `beats` (±, on the grid; 120 BPM without one) |
| `loop_in` / `loop_out` / `reloop` | deck (manual loop; reloop exits or re-enters the last loop) |
| `quantize` | deck, `on` (CUE, hot cues, beat loops and loop points are set on the nearest beat, and a hot cue pressed while playing keeps the place in the beat; off: exactly where pressed) |
| `slip` | deck, `on` (a shadow playhead runs during scratch, reverse, loops and pause; when they end the deck jumps to it) |
| `memory_cue` | deck, `action`: `set` \| `delete` \| `clear`; optional `seconds` (default: current position; delete = nearest within 0.5 s). Up to 32, sorted |
| `call_cue` | deck, `direction` −1 \| 1 (jump to the previous/next memory cue and stop there, CDJ CALL) |
| `crossfader_assign` | deck, `side`: `a` \| `thru` \| `b` (default A, B, A, B) |

State JSON: `{ "sample_rate", "decks": [ { "path", "status": "empty|loading|ready|error", "error", "duration",
"position", "playing", "bpm", "rate", "effective_bpm", "keylock", "pitch_range", "volume", "eq": {low,mid,high}, "filter",
"pfl", "cue_point", "hotcues": [8 × seconds|null], "loop": {start,end,beats}|null, "beat_offset",
"pitch", "synced", "scratching", "load_ms", "speed", "reverse", "vinyl": {touch,release,brake,start} } ×2 ], "crossfader",
"master_volume", "headphone_volume", "cue_mix", "headphone_mode", "levels": {master:[l,r], cue:[l,r]},
"midi": {"connected", "port", "shift", "vinyl", "recent": [{"bytes", "command", "note"}]},
"output": {"device", "buffer_frames", "device_sample_rate", "resampling", "switches", "last_event", "error", "load",
"load_max"}, "seq", "time" }`. `time` is the engine clock so the
UI can interpolate positions between polls.

- 4 decks (2026-12-18): `DECKS = 4` (`command.rs`); `Snapshot`/`Frame`/state `decks` have 4 entries. Additive per deck:
  `slip`, `slip_position` (seconds or null), `memory_cues` (sorted seconds), `crossfader_assign` (`a`/`thru`/`b`).
  Instant double: `Engine::instant_double(deck, from)` (FFI `pe_instant_double`) shares the source's decoded track and
  copies position, play state, tempo, loop, cues and key; refused while the destination is playing. FFI: `PE_DECKS 4`,
  `PEDeckFrame` 248 bytes (adds `master`, `slip`, `quantize`, `key_sync`, `reverse`, `slip_position`, `key_shift`),
  `PEFrame` 1080 bytes; `pe_set_output_route(h, device, pairs, n)` takes one output pair per deck. Android/JNI stays
  on decks 0/1: `nativeCommand` refuses `deck`/`from` ≥ 2 and `nativeState` returns 2 decks.
- Memory cues persist in summit_core's `cues` table (kind `memory`, `end_ms` NULL): `app.cues.get` /
  `app.perform_track` return `memory` (seconds, sorted); `app.cues.put` with `memory` replaces them (a cue within 20 ms
  of a stored one keeps its source, so auto cues stay auto; new ones are `user`), without it leaves them alone. The Mac
  app restores them on load (`memory_cue set`) and saves them with the hot cues.
- Virtual controller harness (2026-12-18), for every controller map (XDJ-AZ, DJControl MIX, DDJ):
  `perform_engine::controller_sim`: `Script` (timed MIDI, built in code or parsed from capture lines
  `"<secs> MIDI <hex>"`), `MidiPort` (`send` input, `take_output` LEDs) with `EngineMidi(&engine)` for the
  `midi_in`/`take_midi_out` path and `VirtualAzPort::attach(&engine)` for a virtual XDJ-AZ
  (`Engine::start_virtual_xdjaz(SimHandle)`, same thread as the hardware, no audio routing), `LedState` for
  LED assertions. `perform_xdjaz::sim`: `VirtualAz` transport (answers keep-alives, records every HID report and
  MIDI message, unplug/replug) and `SimLog` checks: `items()` (fragment reassembly), `text`, `missing_deck_items`,
  `deck_time_ms`/`deck_times`, `deck_bpm`, `leds`, `keepalives`, `control_times`; `interval_stats` and
  `position_error` for timing. Example: `engine/tests/xdjaz_virtual.rs`; captured input in `engine/tests/fixtures`.
  New HID controllers implement `perform_xdjaz::Transport` the same way.
- Additive (2026-12-18, XDJ-AZ): per deck `master`, `key_sync`, `key`, `key_shift`, `quantize`; top-level `master`
  (deck or null) and `xdjaz` (`enabled`, `connected`, `live`, `sessions`, `error`, `audio`, `shift`, `vinyl`, `pad_mode`,
  `recent`: the controller-check log, same shape as `midi.recent`). Engine API: `set_track_info(deck, TrackInfo)`,
  `take_controller_events()` (LOAD/next track/instant double/browse requests the app carries out),
  `set_xdjaz_enabled`, `set_xdjaz_auto_audio`, `set_output_route(Route::Default | Route::External{device, pairs})`.
  FFI: `pe_set_track_info`, `pe_controller_events_json`, `pe_xdjaz_enable`, `pe_xdjaz_state_json`,
  `pe_set_output_route`; Swift: `mac/Sources/PerformEngine/XdjAz.swift`. Details: XDJAZ_DISPLAY.md "Controller".
- `midi.recent` is the controller's "why" view: the last 50 messages, oldest first. `bytes` is hex (`"B1 0A 01"`),
  `command` the command it produced (same JSON as `command()` takes) or null, `note` why when it isn't obvious
  (`"shift layer"`, `"soft takeover: waiting (control 0.940, engine 0.300)"`, `"unmapped: FX pad"`, `"vinyl (scratch)
  mode off"`, ...).
- `output.load` is audio-callback CPU time / buffer duration (smoothed); `load_max` the recent worst.
- The engine follows the system default output (headphones plugged in, AirPods connecting, unplugging). `device` is
  the current device's name, or null while there is none; `error` says why there is none; `switches` counts stream
  reopens and `last_event` says why the last one happened ("default output device changed", "stream error: ...").
  Deck state is never lost across a switch: playing decks carry on (a short gap while the stream reopens), paused
  decks stay paused. With no device at all, a silent clock keeps the decks running in time and a device is retried
  every 500 ms.
- `pitch` is the fader position −1..1 (`rate` = 1 + pitch × range); after `sync` it can sit outside ±1. `synced` clears
  when the pitch moves. `load_ms` is the last decode + analysis time for the deck.

Waveform bytes: header `u32 LE bins_per_second`, then per bin 3 × u8 (low, mid, high band peaks), whole track.

## Engine notes (as built)

- Decode: symphonia 0.6 (mp3, m4a AAC/ALAC, aiff/aif, wav, flac), whole track to f32 stereo; rubato 5 FFT resampler to
  the output rate (one thread per channel), waveform and beat phase computed in parallel on the native-rate audio.
  A 6½-minute track takes ~0.45 s (mp3) / ~0.28 s (aiff) on the M-series Mac, ~150 MB RAM per loaded deck at 48 kHz.
- Keylock: signalsmith-stretch 0.1.3 (Signalsmith Stretch, MIT; C++ built with `cc`), `presetDefault` on the Mac,
  `presetCheaper` on Android. Position is latency-compensated (what you hear is what `position` says). Keylock off by
  default. Scratching, brakes, reverse and pitched playback without keylock run varispeed through a
  speed-tracking Kaiser-windowed sinc (`engine/src/interp.rs`, anti-aliased above 1×, bit-exact at 1×
  on whole frames); platter physics (vinyl touch/release/brake/start ramps, backspin release) in
  `deck.rs`. See `perform/FIDELITY.md` (XDJ-AZ sound matching, capture rig, `engine/fidelity/`).
- Transport: CDJ cue (playing → back to cue and stop; stopped at cue → preview while held; stopped elsewhere → set cue;
  play pressed during preview latches play). Hot cue `trigger` jumps and plays (rekordbox); `trigger` on an empty slot
  sets it. Loops start on the nearest grid beat; without a BPM they assume 120. Play and pause have a 4 ms
  raised-cosine fade; jumps while playing (hot cues, beat jumps, sync phase moves) and loop seams
  crossfade over 3 ms on the varispeed path (dip-fade under keylock). Sync: see "Beat sync and grids" below.
- Mixer, EQ mode (the default, r41): a DJ channel EQ after the DJM club mixers, low shelf 180 Hz → bell 1 kHz (Q 0.7) → high shelf 5 kHz (12 dB/oct shelves), −26 dB to +6 dB, dB-linear knobs; flat is bit-exact; `dsp::DjEq`, measured in `engine/tests/dj_eq.rs`. The isolator below is the other mode (and the 220 Hz / 2.8 kHz split still colors the waveforms and feeds the FX).
- Mixer: EQ is a 3-band isolator (LR4 crossovers at 220 Hz and 2.8 kHz, bands in phase, kill = −24 dB/oct and
  deeper), bypassed bit-exact while all three knobs are flat. Filter: 2-pole low-pass below 0.48, high-pass above 0.52.
  Crossfader: both full in the middle, cosine fade over the far half. Faders/volumes: gain = value². Defaults: master
  and headphone volume 0.8, cue mix 0.5, blend. Soft clip above 0.9 on the headphone output.
- Output device following (`engine/src/output.rs`): the `Core` lives outside the stream (the callback takes it with
  a non-blocking `try_lock`), so a stream can be dropped and rebuilt without touching deck state. Reopen triggers:
  stream errors other than xrun/realtime/busy (CoreAudio `DeviceNotAvailable`/`DeviceChanged`/`StreamInvalidated`;
  AAudio `DISCONNECTED` on headphone unplug arrives as `DeviceNotAvailable`), and a 500 ms poll of the default device
  id (catches backends that don't report a change; on Android the AAudio error is what fires). The new stream asks for
  the engine's sample rate (fixed at start-up, tracks are decoded at it; CoreAudio's default output unit and AAudio
  convert); if a device refuses, the output stage converts with a streaming Hermite resampler (`resampling: true`).
  Test hooks: `Engine::output_test_event(StreamError | NoDevice(bool) | FakeDefault(id))`.
- Real-time: commands → rtrb queue; snapshot ← triple buffer; old tracks go back to a housekeeping thread to be freed.
  `Core::render` has no device dependency (tests render offline). Mac: 256-frame CoreAudio buffer, ~1 % CPU for two
  decks with keylock on one.
- Controller details (all from the table above): vinyl mode starts on; jog top touched + vinyl = scratch, otherwise
  nudge; edge = nudge; 248 ticks per revolution = 1.8 s of audio. Shift layer: shift+play = play/pause, shift+cue =
  back to the start, shift+sync = keylock on/off, shift+PFL = headphone blend/split, shift+jog = seek one beat per tick
  (0.5 s without BPM). Pitch fader: 14-bit, value applied on the LSB (MSB-only controllers detected), top (0) = −
  (slower), CDJ convention — check on the device. Soft takeover on pitch, volume, EQ low, filter, crossfader, master
  and headphone volume after the UI or sync moves them. Loop pads 1/2/4/8 beats; the lit pad again exits. LEDs: play,
  cue (stopped at cue point), sync, PFL, vinyl, hot-cue pads (set), loop pads (active), value 0x7F.
- Controller maps are data since 2026-12-18 (perform/CONTROLLERS.md): the DJControl MIX table above lives in
  `engine/src/controller/maps/djcontrol_mix.json`, run by `controller::Runner` (parity-tested against `midi::Mapper`).
  A virtual-controller harness can drive any map through `Runner::feed` / `Engine::midi_in` and assert on commands and
  LED bytes (see CONTROLLERS.md).
- Dev harness: `cargo run --release -p perform_engine --example perform_dev -- play A B [--null] [--mute]`,
  `bench`, `render A B out.wav`, `midi`. Tests: `cargo test` in `perform/`, and from `~/summit`
  `uv run --with pytest pytest perform/py/tests`.
- Android build: needs the NDK (cargo-ndk sets `CXX`/`CC` for signalsmith's C++, and bindgen may need
  `BINDGEN_EXTRA_CLANG_ARGS=--sysroot=<ndk>/toolchains/llvm/prebuilt/<host>/sysroot`). The cc crate links
  `c++_shared` on Android, so package `libc++_shared.so` with the APK (or build with `CXXSTDLIB=c++_static`).
  `cargo check --target aarch64-linux-android -p perform_jni --no-default-features` (no keylock) passes without the NDK.

## Toolchain

- Rust installed via rustup (2026-12-17), target `aarch64-linux-android`.
- Android NDK — not installed yet (the SDK is).

## Track analysis (`perform/analysis`, crate `summit_analysis`)

Summit's own BPM/grid, key, waveforms, loudness and intro/outro hints, replacing rekordbox's. Files are opened
read-only and only decoded (symphonia, same build as the engine).

- API: `analyze_file(path, &AnalysisOptions) -> TrackAnalysis`, `analyze_pcm(&Pcm)` / `analyze_view(PcmView)`,
  per kind `analyze_grid|key|waveform|loudness(PcmView)`, `analyze_batch(paths, opts, threads, cancel, on_result)`,
  trait `Analyzer` + `SummitAnalyzer`. Feature `core`: `core_adapter::register_all(&queue, opts)` registers
  `beatgrid`, `structure` (sections + 8-bar phrases into `segments`, and auto cues), `key`, `loudness`, `waveform`
  analyzers on `summit_core`'s job queue, and `to_core` / `from_core` / `edit_core_grid` convert grids to and from
  the `beatgrids` rows (perform/core/SCHEMA.md). `core_adapter::call` answers the grid editor's pure methods
  `grid.edit {grid, op, …}` → `{grid, beats, markers}`, `grid.tap {taps}` and `cues.plan_info` (routed by `sc_call`).
- **Sections** (`sections.rs`, moved from `perform_lighting::analysis`, which re-exports it: one source for lighting
  and cues): beat-synchronous novelty → phrases and sections intro / groove (verse) / build / drop / break / outro,
  kicks, onsets, risers, impacts.
- **Where a section starts** (sections v3, 2026-12-18; `perform/DROPSYNC.md` has the diagnosis):
  - The smoothed novelty (16/32-beat kernels) says *that* something changes; it is still 60 % of its peak a bar
    later. The bar is chosen by a sharp per-bar **edge** (`bar_edges`): the two bars after a bar line against the
    two bars before it (timbre/chroma vector + bass + loudness), minus how much those two bars after differ from
    each other (a one-bar stop or fill before a drop is not the section start). `refine_boundaries` moves a picked
    boundary to the strongest edge within ±2 bars when it is ≥ 1.5× the picked bar's own.
  - The **8-bar phrase grid** is the phase the squared edges (+ the novelty) fall on, with a mild prior (0.03) for
    the first bar with sound. Before, a prior of 0.1 on the bar where the loudness came within 15 dB of the median
    always won (the eight phase scores sum to 1), so a quiet first bar put the whole phrase grid, and with it most
    boundaries, one bar late.
  - **On a grid** (`analyse_on_grid` / `analyse_for_grid`): the caller's tempo, beats and bar line as they are (no
    refinement, no downbeat guess), for a constant 4/4 grid that has a real phase (the user's or an analysed one;
    imported grids are a BPM with a placeholder phase 0). The "structure" analyzer uses it, so `segments` start
    on the grid's own bar lines. `analyse_pcm` / `analyse_channels` (any beat; the grid is refined and the bar line
    guessed) is what a caller without a grid gets.
  - **Drop 1 is a section start.** The section analysis scores Drop 1 itself (`Analysis.drop1`); the nearest
    boundary within 2 bars is moved onto it, else one is added, and it is never merged away. The cue planner takes
    that bar, so hot cue D and the section start are the same millisecond.
  - **Why and confidence** per boundary: `Analysis.boundaries` (`confidence` 0..1 = how clearly the change is on
    this bar and not the ones beside it; `moved_bars`; `on_phrase`; `drop1`; `why`), stored in
    `segments.confidence` and at the end of the section's `label` (the Grid & Cue editor's why line for Drop 1).
  - Measured with `examples/drop_eval.rs` (600 tracks, the user's 450 hot cues D, rekordbox grid): nearest section
    start vs D exact 59.1 → 76.7 %, exactly one bar off 7.8 → 1.1 %, 1–3 beats off 16.4 → 8.2 %, within 2 bars
    87.1 → 88.4 %; D on an 8-bar phrase start of the analysis 70 → 83 %; section start = Drop 1 cue 64 → 100 %.
    Without a grid (bar line guessed: wrong on 61 of 391 tracks, unchanged): exact 59.1 → 67.1 %, one bar off
    7.8 → 1.5 %.
- **Auto cues** (`cues.rs`, analyzer kind `structure`, runs after `beatgrid` on first analysis or `cues.auto`):
  load cue at the first downbeat where the music starts; hot cues A Mix in, B Lead-in (the section before the build),
  C Build (8 bars before drop 1), D Drop 1 (the best-scoring bar, `drops.rs`, below), E Mix out (outro start), F Break, G Drop 2 —
  the slot layout the user's own rekordbox hot cues follow; memory cues at section starts; 8/16-bar intro and outro
  memory loops. On the grid's downbeats: section-based cues on the section's own bar (cues v4; before, pulled onto
  the 8-bar phrase grid from Mix in within one bar, which hid late section starts); placed on the user's grid when
  they made one. Stored as `cues.source = 'analyzed'` (= auto) with names and colours; the
  user's / imported cues are never replaced (`library::put_auto_cues`; a taken hot-cue slot moves the auto cue to a
  free one; an auto cue where the user already has one is skipped). Accept (`cues.accept` → `user`), clear
  (`cues.clear_auto`), regenerate (`cues.auto`). The deck's cue save (`app.cues.put`) keeps an unchanged cue's
  source. Evaluation: `examples/cue_eval.rs` against rekordbox.xml hot cues (600 tracks, 2548 cues, rekordbox's
  grid moved onto Summit's gapless timeline with `summit_codec::foreign`, −51 ms on these files): 54 % hit within
  ±½ beat, 76 % within 2 bars; same slot ±½ bar / ±2 bars: A 70 / 88 %, B 25 / 35 %, C 33 / 41 %, D 60 / 64 %,
  E 12 / 16 %, G 15 / 19 % (cues v3; v2 on the same timeline: D 36 / 55 %, A 59 / 88 %).
  Cues v4 (sections v3, on the grid): 62 % within ±½ beat, 76 % within 2 bars; A 78 / 88 %, B 29 / 37 %,
  C 34 / 41 %, D 61 / 65 %, E 15 / 16 %, F 5 / 5 %, G 19 / 20 %. On Summit's own grid (v3 → v4): A 74 / 88 →
  79 / 88, B 27 / 34 → 30 / 38, C 31 / 39 → 34 / 40, D 58 / 64 → 61 / 64, E 13 / 17 → 15 / 16, G 15 / 19 → 15 / 17
  (G: 65 pairs, −2 cues within 2 bars).
- **Drop 1** (`drops.rs`, cues v3; v4: refitted on the v3 sections with one more feature, "a section starts here"
  (+1.79): all-data 61.3 % within ½ bar / 64.9 % within 2 bars, 2-fold CV 59.6 / 63.6 %): every downbeat from 4 bars after Mix in to 85 % of the track is scored by a
  linear model over beat-curve features — the next 8 bars' loudness (vs the track's loudest) and bass, the bass and
  energy jump over 4 bars and over the bar itself, the bass returning after a dip (filter-out), bass-less bars just
  before (still in the break: −), a loudness recovery from a full stop (−), right after a build / break, an 8-bar
  phrase start, position (−frac², the first 16 bars −). Fitted as a conditional logit on the user's own hot cues D
  (450 tracks; 2-fold CV 63 % within 2 bars, 59 % within ½ bar, vs 55 / 42 % for "first drop section ≥ 16 bars").
  What the data says the user prefers: the *first* full drop, not the biggest one later. Riser and snare-roll
  endings, kick re-entry, 16/32-bar phrase starts and the section labels themselves carried no weight once the
  curves were in; per-genre weights didn't beat the shared ones on held-out tracks. The why (top reasons and the
  runner-up bar) is on the Drop 1 cue in the Grid & Cue editor and on the section label. A rekordbox grid moved
  onto the gapless timeline can start a few ms before 0: that downbeat is kept (at 0) as bar 1.
- Options: BPM range (default 70–180, octave errors fold into it), grid mode `auto` (constant unless the tempo
  clearly and smoothly drifts) / `constant` / `dynamic`, which kinds to run, `debug` (the "why" data: tempo
  candidates, on/off-beat and downbeat evidence, key scores, pitch profile).
- Grid = rekordbox-style tempo markers (`time`, `bpm`, `beat_in_bar`), one for a constant grid; maps 1:1 to rekordbox
  XML `<TEMPO>`. Hand edits are pure functions in `grid.rs`: `grid_set_bpm`, `grid_halve`/`grid_double`, `grid_shift`,
  `grid_set_downbeat` (shift so a beat lands on t and make it beat 1), `grid_relabel_downbeat`, `grid_add_marker`,
  `grid_move_marker`, `grid_set_marker_bpm`, `grid_remove_marker`, `grid_make_constant`, `grid_set_locked`,
  `tap_tempo`, `snap_bpm`, `BeatGrid::snap|nearest_beat|beats`; every edit sets `source = user`;
  `merge_reanalysis` keeps locked/user grids.
- Methods: onset novelty at ~11 kHz (512-pt STFT, hop 64 = 5.8 ms, log spectral flux, broadband/kick/clap bands);
  tempo from an autocorrelation harmonic comb with a log-normal prior in the range; the novelty folded onto one beat
  period for ±1.5 % of tempos (0.02 then 0.002 BPM) — the sharpest fold gives tempo and phase, snapped to a whole or
  half BPM when that costs < 3 %; an on/off-beat check (kick and clap evidence); Ellis DP beat tracking + anchored
  piecewise tempo markers (±10 ms) when dynamic; downbeat from section changes, kick onsets, claps on 2 & 4 and the
  first strong beat. Key: spectral peaks C2–C7 at ~5.5 kHz → bass and upper chroma → a linear 24-key model trained
  on the library. Loudness: BS.1770-4 / EBU R128 (integrated, LRA, 4× true peak). Waveforms: 150 bins/s 3-band peaks
  (the engine format, `to_engine_bytes`), `mip(k)` levels, a 1200-bin overview.
- Timeline: grids are in symphonia/ffmpeg decode time (what the engine plays). rekordbox's MP3 grids sit 0, ~25 or
  ~50 ms later than ours depending on the file (not predictable from the MP3 headers); other formats agree within
  ~1 ms. Exporting grids to rekordbox needs that per-file MP3 offset (or keeping rekordbox's own grid for MP3s).
- Measured (2026-12-18) against rekordbox.xml on 300 held-out tracks (+1000 tuning tracks): see the analysis report;
  ~0.7–1.2 s per 6-minute track on one core (ALAC decode is the slowest part).
- Tuning tools: `cargo run --release -p summit_analysis --example eval -- LIST OUT.jsonl` (batch, JSONL with debug)
  and `--bench FILE` (per-stage timings).

## Codecs (`perform/codec`, crate `summit_codec`)

One decoder for every crate that turns a file into samples: the engine's deck load (`track::decode_file`), stems,
`summit_analysis` (BPM/grid/key/cues), the lighting auto-scripter (`perform_lighting::analysis::decode_file`) and
`summit_core::media::decode`. So a beat at sample N in playback is at sample N in every analysis
(`tests/codec_path.rs` in engine, analysis and lighting pin it). Files are opened read-only.

- **symphonia** (Mac and Android): MP3, AAC-LC, ALAC, FLAC, AIFF, WAV, with the gapless trims made Apple-exact:
  - MP4 (m4a): symphonia's isomp4 ignores edit lists and iTunSMPB, so AAC came out with the encoder priming in
    front (2112 frames = 47.9 ms late at 44.1k) and the padding at the end. `mp4.rs` reads moov (edit list first,
    else iTunSMPB, as Apple's AudioFile does) and the decode drops / truncates to match.
  - MP3: symphonia trims only from a LAME/Xing/Lavc header. Without one, Apple still drops the 529-frame decoder
    delay (and pads the end by the same, its filterbank flush); with an ID3 `iTunSMPB` comment Apple uses that
    instead of the LAME header (trim = 529 + its delay, length = its valid frames). Both are done here.
- **AudioToolbox** (macOS, ExtAudioFile; `at.rs`): HE-AAC / HE-AAC v2 (SBR/PS; symphonia decodes only the LC core:
  half rate, half bandwidth), AAC with an LC core at ≤ 24 kHz (usually implicit SBR), and anything symphonia rejects
  that Core Audio reads. On Android explicit HE-AAC is a clear "Mac only" error; low-rate AAC is best effort.
- **FairPlay** (`drms`/`drmi`/`enca`/`p…` sample entries or a `sinf`: Apple Music downloads, pre-2009 iTunes
  purchases): refused with "protected by Apple DRM … only Music can play it" (was "no audio track"). The library
  has one (Ellie Goulding, "Ritual", `paac`); Core Audio can't decode it either.
- `Info` on every result: codec, backend, source bit depth, priming trimmed, gapless length (for "why" views).
- The engine decodes whole files into memory, so seeks are sample indices into the decoded buffer: sample-accurate by
  construction for every format (no container seek tables involved).

**Fidelity vs Apple** (2026-12-18, `afconvert` to WAV from read-only library files, our decode compared sample by
sample after a ±4000-frame lag search; integer references for lossless):

| format | files | result |
|---|---|---|
| ALAC 16-bit 44.1k | 20 | bit-exact, length exact, offset 0 |
| ALAC 24-bit 44.1k | 20 | bit-exact at 24 bits (f32 × 2²³ = Apple's integers), offset 0 |
| ALAC 48k (16 + 24-bit) | 18 (all) | bit-exact, offset 0 |
| AIFF 16/24-bit, 44.1/48k | 20 | bit-exact |
| WAV 16/24-bit, 44.1/48k | 20 | bit-exact |
| AAC-LC 44.1k | **491 (all)** | offset 0 and exact length on all (was +2112 frames late, +2141..3043 long); 129.4–132.6 dB SNR vs Apple |
| random m4a (ALAC+AAC) | 120 | offset 0, exact length (1 = the FairPlay file) |
| MP3 | 200 random | offset 0 on 197; 3 = DJ-pool files with an ID3v2.4 `iTunSMPB` that Apple's parser skips (we apply it: ours 528 frames = 12 ms earlier). Before: 5 of the first 20 were 529 or 1057 frames late. SNR vs Apple 90 dB where Apple doesn't clip (Apple's MP3 decoder is 16-bit inside and clips overs; ours keeps them, so whole-file SNR reads 33–90 dB on loud masters). Some lengths end 529/1152 frames short (a truncated last frame symphonia drops): end only |
| HE-AAC | 0 in the library | synthetic: rate, length and offset exact via AudioToolbox; symphonia alone gave 22.05 kHz, half the length |

Synthetic fixtures (`codec/tests/fixtures/make.py`: tones + click bursts at known frames, LSB detail for 24-bit;
afconvert ALAC 16/24 at 44.1/48/96k + mono, AAC-LC 44.1/48/22.05k + mono, HE-AAC v1/v2, ffmpeg AAC with an edit list,
lame MP3 with and without the header, AIFF 24) and `codec/tests/fidelity.rs`: lossless bit-exact against the source
PCM, lossy at offset 0 against the source clicks, symphonia vs AudioToolbox on the Mac, FairPlay refusal, 6 MB cover
art in moov, an iTunSMPB MP3, and (ignored, slow) 16-minute ALAC-24 / AAC files made at test time.

**Speed** (release, page cache warm, best of 3, machine under load avg ~100 from other agents, median of 5 files):

| format | full decode | per minute of audio | time to first audio (`load_track` → 48 kHz: decode + resample + waveform + grid) |
|---|---|---|---|
| ALAC 16 44.1k | 0.64 s (337× RT) | 178 ms | 0.96 s |
| ALAC 24 44.1k | 1.52 s (208×) | 288 ms | 2.05 s |
| ALAC 48k | 1.48 s (239×) | 251 ms | 2.24 s (7.4-min tracks) |
| AAC-LC | 0.10 s (1967×) | 30 ms | 0.20 s |
| MP3 | 0.35 s (955×) | 63 ms | 0.68 s |
| AIFF / WAV | 0.04 s | 10 ms | 0.3–0.5 s |
| 16-min ALAC 24 / AAC | 4.4 s / 1.5 s | | |

AudioToolbox for comparison: ALAC 105–248 ms/min (1.2–1.7× faster than symphonia), AAC 90 ms/min and MP3 140 ms/min
(3× and 2× slower). ALAC stays on symphonia (bit-exact, and the phone needs it); AudioToolbox only where it's needed.

**Timeline change.** Anything Summit computed on the old decode sits 47.9 ms late on AAC files (2112 frames) and 12-24 ms
late on MP3s that have no LAME header or carry an iTunSMPB comment. To fix it:


## Beat sync and grids (sync engine, 2026-12-18)

**Two grids per track.** *Static*: one tempo from a downbeat. *Dynamic*: rekordbox-style tempo markers or one
marker per beat (flag bit 2 = low confidence from that marker on). The app sends both with
`set_grids(deck, gen, json)` (FFI `pe_set_grids`; `GridsSpec` in `engine/src/grid.rs`), built by the core's
`app.perform_track` (`grids`, `sync_grid`). Until then a deck uses a constant grid estimated at load from the BPM.
Each deck has a mode (`sync_grid` command; per track remembered in `tracks.sync_grid`, else setting
`perform.sync_grid`, else static). Beat phase, quantize, beat loops (with quantize on, start on the nearest beat, end N grid beats
later), beat jumps, jog seek, hot-cue snapping and sync all use the selected grid. In the engine a grid is a sorted
list of beat frames, linear between beats, edge tempos extrapolated (`Grid::beat_at` / `frame_at`: a binary search
plus one interpolation, no allocation); markers expand exactly like `summit_analysis::BeatGrid::beats`. A static
grid is the one-beat case.

**Sync is a phase-lock loop** (`Core::drive_sync`, every audio block, for each synced deck and its leader):
- Feed-forward: the follower speed that keeps the current beat relation exactly through the coming block — the
  master's beat position at the block end (its speed including the pitch glide), mapped ×½/×1/×2 onto the
  follower's grid. It is the instantaneous tempo ratio, exact across beat and marker boundaries inside the block.
- Feedback: PI on the measured beat-phase error (seconds of output; follower beats wrapped at 1, or ½ in half-time),
  τ = 0.35 s, integral time 4τ, output bounded to ±1 % of speed, anti-windup (integrate only unsaturated, integral
  capped at half the authority). No dead zone. In low-confidence spans the gain drops to ¼.
- Live grids (median per-beat second difference > 0.1 % of a beat: a drummer) with keylock off: the feed-forward is
  low-passed over a bar and the correction runs over two bars at ±0.3 %, so pitch doesn't wobble beat to beat; the
  flam is then bounded by the hits' own scatter. With keylock on the deck follows every beat.
- Errors over 20 ms (master hot cue / unquantized jump, grid switch far off) and every (re)start jump into phase
  (3 ms crossfade). Scratching, vinyl ramps and reverse on either deck pause the loop. Nudging a synced deck keeps
  the resulting offset (Mixxx-style). Master changes keep the lock and restart the integrator. Synced decks play
  their commanded rate without the 8 ms pitch glide (`Deck::sync_drive`).

**Audible position.** Varispeed: `pos` is the sinc read point (linear phase, no delay) — exact. Keylock:
`pos` = read head − (input latency + input consumed over the last output-latency frames, from a per-call history)
+ a measured transient bias of the stretcher, 9 ms × (tempo − 1) clamped at ±5 % (default preset; 0 on Android's
cheaper preset, unmeasured). Before: in + out × tempo, off by 0.18 ms at +2 % and up to ±0.4 ms with the tempo moving.

**Measured** (`engine/tests/sync_dynamic.rs`, 2 minutes per case, each deck's own output, kick-to-kick flam):

| case | p50 | p99 | max |
|---|---|---|---|
| tempo steps 120–123 (whole-BPM map) vs 124 const, Dynamic, keylock off | 0.000 ms | 0.007 ms | 0.008 ms |
| ramp 118→130, Dynamic, keylock off | 0.000 | 0.000 | 0.000 |
| steps / ramp, Dynamic, keylock on (follower) | 0.011 / 0.021 | 0.100 / 0.066 | 0.117 / 0.097 |
| master ramp + follower steps, keylock off / on | 0.000 / 0.047 | 0.008 / 0.159 | 0.009 / 0.177 |
| loops + beat jumps on both decks, keylock off / on | 0.000 / 0.046 | 0.007 / 0.134 | 0.009 / 0.268 |
| master switch 0→1→0 mid-sync, keylock off / on | 0.000 / 0.036 | 0.006 / 0.105 | 0.008 / 0.115 |
| played (122 ± 1.5 BPM drift, 3 ms hit scatter), Dynamic, keylock off | 2.1 | 7.6 | 8.1 (≈ the scatter; 2.7 ¢ rms pitch) |
| played, Dynamic, keylock on | 0.13 | 0.47 | 0.56 |
| any of these on the Static grid | 26–29 | 48–50 (most kicks > 50 ms apart) | |

**Static grid fit (the deck dims STATIC).** An analysed tempo-mapped grid stores a static grid with a
confidence: the share of the track's beats within 10 ms of that one-tempo lattice (`Beatgrid.static_grid.confidence`;
`app.perform_track` → `grids.static.confidence`, with `source` ending in `_static`). Below **0.5**
(`PerformTrackInfo.poorStaticFit`) the deck's grid button dims STATIC and its tooltip reads "Static grid fits poorly
(confidence 0.07)…"; it stays clickable. A constant track (no markers, no stored static grid: its one grid is the
static grid) is never dimmed. The threshold is from the 44 parity fixtures (`parity_fixtures_map_to_rows` in
`analysis/tests/sbt_grid.rs`), of which 27 have a tempo-mapped grid:

| group | n | static confidence |
|---|---|---|
| one tempo does not hold | 19 | 0.02–0.36 (median 0.06; 18 of 19 ≤ 0.23). The synthetic ramps, rubato and wandering tempo: 0.02–0.03; synthetic played takes (`s04_live_rock`, `s05_live_tight`): 0.10, 0.23; 13 library tracks: 0.04–0.36 (9 live, 3 unsure, 1 machine-tight with tempo steps) |
| in between | 2 | 0.55 (`s09_soft_sidechain`: constant tempo, soft hits, every beat unsure — Static is the right grid) and 0.66 (`syn_step_120_132`: Static is right for two thirds of the track) |
| one tempo holds | 6 | 0.74–1.00 (4 live library tracks that keep their tempo: 0.74, 0.85, 0.89, 0.98; machine-tight: 0.87, 1.00) |

0.5 is the middle of the widest gap (0.36–0.55). It leaves both in-between tracks undimmed; 0.7 would dim both,
and the first of them is a track where Static is the better grid. The 17 constant fixtures have no static grid.

The XDJ-AZ screens get the selected grid's real beats and bar positions (`grid_beats`) and the local tempo
(bar-averaged); summit does not send Pro DJ Link beat packets (listen only), so there is nothing to keep in step there.
- `ANALYSIS_VERSION` and `CUES_VERSION` are now 2, so the jobs queue re-runs analyzed grids, sections and cues.
- The 20 `summit-autoscript` shows were re-analysed on the new decode, first on copies. Only one beat grid moved: a
  header-less MP3, by −12.0 ms. The other 19 match to 0.1 ms; their AAC show had already been made on the new decode.
  Full regeneration would have dropped the palettes chosen in the generation sheet, which the shows don't store. So
  only `meta.beat_offset_ms` was updated, in place, with a "timeline checked 2026-12-18 …" note on every show. Each
  old file is kept in `.versions/`.
- Imported grids hold BPM only (rekordbox and legacy imports have `first_beat_ms` 0), so they have nothing to move.

**Other tools' timelines** (`summit_codec::foreign`, measured 2026-12-18). Method: compare Summit's analyzed grid on
the new decode with rekordbox.xml `TEMPO Inizio` (30 files per class) and with SoundSwitch script cue starts (all
imported shows). Each figure is the tool minus Summit, in ms, median.

| class | rekordbox raw | rekordbox after offset | SoundSwitch raw | SoundSwitch after offset |
|---|---|---|---|---|
| AIFF / WAV | −0.4 | −0.4 | −3.8 (14) | −3.8 |
| ALAC | +0.8 | +0.8 | −3.3 (16) | −3.3 |
| AAC (iTunSMPB, 2112) | +47.5 | −0.4 | −4.5 (32) | −4.5 |
| MP3, no header (529) | +10.7 | −1.3 | +3.0 (33) | −4.5 |
| MP3, LAME (529 + 576) | ~23 / ~49, two classes | −1.1 (17/30 within 15 ms) | +42 (40, one class) | −4 |
| MP3, iTunSMPB (529 + delay) | ~22 / ~49 | −1.2 | 13, 15 (4) | |

- **rekordbox / CDJs never trim.** The offset is Summit's whole trim (the priming for AAC; 529 + header delay for MP3),
  plus one MPEG frame on most MP3s that carry a Xing/Info frame. That extra frame can't be predicted from the headers
  (EXPORT.md), so export measures it per file against a rekordbox grid when it can. Implemented in
  `export/src/mp3.rs` (AAC was 0 before, so exported m4a grids and cues were 48 ms early on CDJs).
- **SoundSwitch** decodes AAC/ALAC with Apple's frameworks: same timeline as Summit. On MP3 it uses the untrimmed
  decode, plus the Info frame when there is one. A further −4.5 ms is measured on every MP3 class and on no other.
- **Fix for SoundSwitch.** Before this change, imported MP3 shows played ~46 ms late (LAME) or ~12 ms late (no
  header). `ssfile::align_to_summit` now moves an imported show onto Summit's timeline once, at import and whenever
  an older import is loaded, and records the move in `show.timeline {from, shift_ms, basis}`. Files on disk are
  rewritten only when the show is next saved.
- **"Why" view:** `pe_codec_info(path)` (Swift `PerformCodecInfo.of(path:)`) gives the codec, the backend, bit depth,
  source channels, sample rate, frames trimmed and the basis for the trim, from the headers only.
- **The residual ~4 ms** between SoundSwitch cues and Summit's grid, the same on every format, is SoundSwitch's own
  placement (its cues lead the beat). It is not a decode offset and is left alone.

## Beat FX, stem FX and colour FX (FX agent, 2026-12-18)

Code: `engine/src/fx/` (`mod.rs` types, `unit.rs` one Beat FX unit, `colour.rs` colour FX, `kit.rs` DSP parts).
Tests: `engine/tests/fx.rs`, `fx_rt.rs` (allocation-free, CPU), `fx_flx10.rs` (controllers).

- **Units.** Three Beat FX units: FX1, FX2, PAD FX (momentary). Each runs one effect: echo, ping pong, delay, reverb,
  spiral, flanger, phaser, filter (LFO sweep, resonant), roll, trans, pitch, vinyl brake, helix, noise, triplet filter,
  triplet roll, mobius, pump, gate, endless phaser. Beat time 1/32 … 16 (with 3/4) or free ms (1–4000; 32000 for
  cyclic FX). LEVEL/DEPTH 0..1 (per effect: wet + feedback, depth, gate depth, pitch ±12 st around 0.5). On FX OFF,
  Echo/PingPong/Delay/Spiral stop feeding new dry input and decay naturally at their current feedback setting (bounded
  by `LONGEST = 90s` safety cap, never artificially cut at 8 beats), with wet gain capped cleanly at unity at full depth.
- **Clock.** The deck's selected grid (static or dynamic) at its audible position × the set tempo (so sync's
  corrections and the master's fader move the FX with the music); `CF.A` / `CF.B` follow a playing gridded deck on that
  crossfader side (falling back to master); `SAMPLER` and `MASTER` follow the tempo master, else a playing deck with a
  grid; 120 BPM without one.
- **Routing (`fx_channel`: 0..7 = deck, 252 = `CF.A`, 253 = `CF.B`, 254 = `SAMPLER`, 255 = `MASTER`).** Whole channel
  and stem FX run **post fader and post crossfader** (so Echo/Reverb/Spiral/Helix tails keep ringing after the channel
  fader or crossfader closes, as on a DJM), into the deck's crossfader bus (`CF.A` / `CF.B` when targeted) and master
  bus. External mixer (`bypass_fx`, XDJ-AZ mixes): pre fader into the channel's output instead. `SAMPLER` processes the
  sampler bus before master FX (tails ring out after one-shot samples finish). `MASTER` runs on the master bus before
  master volume.
- **Stem FX (`fx_part`, bits 1 vocals, 2 drums, 4 bass, 8 inst).** Each active Beat FX stem lane is separated **after**
  time-stretching (under keylock, a preallocated per-unit `Stretcher` + 1.5 ms peak-delay alignment stretches the dry
  stem cleanly in lockstep with the rest of the deck, so wet FX tails never enter `signalsmith-stretch`), mirrors the
  deck's fade/gain/EQ/filter, and runs **post-fader and post-crossfader** through `FxUnit::process` (while PFL cue and
  pre-fader meters still include the full deck). No stems prepared: the unit does nothing and reports `needs_stems` —
  never falls back to the whole mix.
- **DJ Filter & Colour FX.** One knob per channel (0.5 = off, ±2 % dead zone), global type: filter (24 dB/oct 2-stage
  TPT SVF, LP 18 kHz→22 Hz with body taper below 120 Hz and smooth final-4% sub-bass kill fade; HP 20 Hz→15 kHz with
  top body taper above 5 kHz), space (reverb), dub echo (3/4 beat, LP/HP feedback), sweep (notch/band-pass), noise
  (generates on any channel 1–8 including empty Decks C/D), crush, pitch (±12 st), smash. Post EQ, pre fader (Space and
  Dub Echo also run post-fader `colour_out` tails). When `ColourKind::Filter` is selected, `Command::Filter` and
  `Command::Colour` guard against dual in-series double-filtering by smoothly centering the other filter knob so only
  one `DjFilter` runs per channel. Engine defaults (`Deck::new` isolator=true, `Shape::default` {0.4, 1.0, 0.0}) are
  kept stable for Rust DSP unit tests; the Mac app pushes the user's blind-test taste profile (`resonance: 0.9, drive:
  0.5`, EQ mode) on `attach(engine:)`.
- **Build Macro in External-Mixer (`bypass_fx`) Mode.** `Build` runs on each deck's audio stream before the `bypass_fx`
  mixer skip so pad-triggered builds (such as XDJ-AZ `SHIFT + PAD FX 1–4` `BuildHold`) still work when an external
  mixer handles EQ/Filter/CFX. However, `BuildKnobs` (remapping Color FX knobs to Build) is disabled and released
  whenever `bypass_fx` is active so hardware Color FX knobs on an external mixer can never double-process with software
  Build.
- **Real time.** Preallocated in `Core::new` (≈4 MB ring per unit, 1 MB per channel); smoothed parameters; 10 ms on/off
  and effect-switch fades; send-type tails decay after OFF and the unit goes idle (zero cost) once below −100 dB.
  Capture effects (roll, vinyl brake, helix) keep recording the dry signal while armed, so a roll starts on the last
  grid boundary (its first pass is the live signal, seamless).
- **Commands:** `fx_select`, `fx_beats`, `fx_beat_step`, `fx_time`, `fx_depth`, `fx_on`, `fx_channel`, `fx_part`,
  `fx_pad` {unit, deck, kind, beats, part, down}, `colour_select`, `colour` {deck, value}, `stem_part` {deck, part,
  action}. State: `state().fx` and `pe_fx_json`.
- **Controllers:** actions `fx.*`, `colour.*`, `deck.stem_*` (controller/map.rs); the rekordbox importer maps
  FX1/FX2 Beat FX functions, CFX type buttons + knobs, FX PART SELECT, ACTIVE PART buttons and pad FX / stems pads.
  DDJ-FLX10 specifics and what to check on the unit: `HARDWARE_TODO.md`.
