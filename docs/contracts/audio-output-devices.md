# Audio Output & Devices

## Scope
- `perform/engine/src/buffer.rs`
- `perform/engine/src/dsp_safety.rs`
- `perform/engine/src/output.rs`
- `perform/engine/src/output_sink.rs`
- `perform/engine/src/output_coreaudio.rs`
- `perform/engine/src/health.rs`
- `mac/Sources/Summit/Perform/AudioOutputModel.swift`
- `mac/Sources/Summit/Perform/PerformModel.swift`
- `mac/Sources/Summit/Perform/AudioOutputMenu.swift`

## Inputs
- User output selection (`OutputPick` with device UID, name, stereo or controller multi-channel layout, and master/phones pairs) and buffer size choice (`BufferChoice`, where `0` means `DEFAULT_FRAMES = 128`).
- CoreAudio system and per-device property change notifications (`kAudioHardwarePropertyDevices`, `kAudioHardwarePropertyDefaultOutputDevice`, `kAudioDevicePropertyStreamConfiguration`, `kAudioDevicePropertyDataSource`, `kAudioDevicePropertyJackIsConnected`, `kAudioObjectPropertyName`).
- Stream health counters (`Health::dropouts`, `Health::xruns`, `Health::max_gap_us`, `Health::hal_queries`, stall watchdog via `health::STALL_AFTER`), CoreAudio device-alive and rate listeners, and `cpal` fallback error callbacks.

## Outputs
- On macOS, a direct CoreAudio HAL output stream (`HalStream` via `AudioDeviceCreateIOProcID` and `AudioDeviceStart`) routed through `output_sink.rs` feeds master and headphone channels or per-deck stems, with automatic `OutputResampler` or `MultiResampler` conversion when device rate differs from engine rate. It falls back to `cpal` when a device uses a non-float virtual format or refuses HAL creation.
- Unified gain smoothing and headroom clamping run through `GainBank` and `dsp_safety.rs` before samples reach any sink.
- Lightweight macOS device enumeration (`list_devices_macos` and `default_uid_macos`) queries only `Devices`, `DefaultOutputDevice`, `DeviceUID`, `Name`, and output `StreamConfiguration`.
- `OutputInfo` status snapshot (`device`, `buffer_frames`, `device_sample_rate`, `resampling`, `switches`, `error`, `last_event`, `buffer_note`, `uid`, `fallback`, `master_pair`, `phones_pair`, `channels`) published with FFI ABI v11.
- Native `NSMenu` device, layout, and buffer picker (`AudioOutputMenu`) and `headroomDb` preference synced to both the engine and Library `PlayerStore`.

## Threading
- `Core` lives outside the output stream so devices can be torn down and reopened without losing transport state.
- The audio callback calls `Core::render`, `render_split`, or `render_with_stems`, `GainBank`, `dsp_safety.rs`, `output_sink.rs`, and optional sinc resampler with preallocated buffers, zero locks, zero allocations, and cached host-time conversion (`state::host_seconds`).
- Device probes and stream opens run on helper threads (`Opening`, guarded by `PATIENCE` and `OPEN_STALL`) so hanging drivers never block the monitor loop or main thread.
- `CoreAudioDeviceWatcher` runs on a dedicated serial `DispatchQueue` at `.userInitiated` QoS, debounces per-device notifications over 150 ms, and publishes device-list refreshes to `@MainActor` `AudioOutputModel.shared`.
- `PerformModel` holds an automatic `[.userInitiated, .latencyCritical]` `ProcessInfo` activity token whenever any deck is playing, independent of manual `LiveMode`.

## Latency Class
- `musical (<10 ms)` for audio callback buffering, sample-rate conversion, and device routing.

## Invariants
- Default buffer request is `DEFAULT_FRAMES = 128` (`5.3` ms round-trip double-buffer cost at 48 kHz). Offered sizes are `SIZES = [64, 128, 256, 512]` (ADR-0008).
- `min_buffer_frames(rate)` enforces at least `128` frames at `>= 88_200` Hz (`32` below) so high-rate stretcher callbacks do not overrun (ADR-0008).
- `usb_safe_floor(safety_plus_lat, is_usb_multich, is_external)` raises the buffer floor only when driver `safety_plus_lat >= 256` frames (capped at `512`) instead of forcing 512 frames on XDJ-AZ/FLX10, and `compute_hal_buffer` never overrides an explicit user `want_frames` choice (setting `OutputInfo::buffer_note` only when raised) (ADR-0008).
- `OutputResampler` and `MultiResampler` expose `delay_seconds()`, wired with `set_host_time` across Stereo, Split, and External CoreAudio resampling paths so playhead and sync latency compensation remain exact.
- `StepUp::look` consumes `dropouts + xruns`, ignores new hits during the first `SETTLE = 2` s after stream open without erasing prior hits from before a watchdog reopen, and raises one step in `SIZES` (capped at `512`) after `TROUBLE = 3` distinct hits within `WINDOW = 10` s (ADR-0008).
- `Health` records worst inter-callback wall-clock gap in `max_gap_us` and live CoreAudio queries in `hal_queries`. `HealthLog::poll` emits `worst gap X.X ms` and `hal_queries N` when nonzero and resets both counters per window.
- `Health::record_diag` writes non-real-time diagnostics into a bounded 256-entry ring buffer drained under `diag.lock()` (logging drop counts when overflowing) to the sibling `<stem>-diag.<ext>` file (`~/Library/Logs/Summit-diag.log`, 4 MiB rotation) so audio-fault logs in `Summit.log` stay silent during healthy playback.
- `dsp_safety.rs` and `GainBank` keep audio outputs finite and click-free across device switches, mute transitions, and external-mixer bypasses.
- `output_sink.rs` owns the sink formatting boundary for the direct CoreAudio HAL backend (`output_coreaudio.rs`), including mono fold and multi-buffer interleaved writes.
- On macOS, `device_key` short-circuits when `d.id()` succeeds without calling `d.description()`. `cpal` fallback callbacks never pass `0.0` or non-finite host times to `Core::set_host_time`.
- On macOS, `output_coreaudio::list_devices_macos` and `default_uid_macos` never query `AvailableNominalSampleRates`, `BufferFrameSizeRange`, or Input scope on live devices.
- When `supported.sample_rate() != sr` (such as Bluetooth headphones at 44.1 or 24 kHz), `stream_attempts` tries `(supported.sample_rate(), cpal::BufferSize::Default, None)` first before forcing the engine rate or a fixed buffer (ADR-0008).
- `CoreAudioDeviceWatcher.scheduleFollowUps` schedules `0.5` s and `1.5` s `queue.asyncAfter` refreshes (canceling prior pending items) after device-list changes so Bluetooth handshakes settle cleanly. Per-device notifications debounce over 150 ms (ADR-0008).
- `AudioOutputModel.headroomDb` defaults to `-6.0` dB and propagates to both Perform engine and Library `PlayerStore` (ADR-0001).
- External-mixer mode (`Route::External`, used automatically when XDJ-AZ is live with `AZ_PAIRS = [0, 2, 4, 6]`) sets `Core::set_bypass_fx(true)` and routes each deck's isolated pre-fader stem to its own stereo output pair via `output_coreaudio::open_hal_stream` or `build_ext` fallback, stamping sub-buffer host time only when valid and positive. `PerformModel.load` passes `ready.loadGen` into `sendTrackInfo`, `PerformModel.isDrivingVisibly` reports active unoccluded display-link driving without altering audio output routing, `PerformModel.renderAll()` coalesces sink `CATransaction` commits while reporting heartbeats to `RuntimeWatchdog`, and `PerformModel.recordFrameTiming(...)` resets its interval window across occlusion, sleep gaps, and rate transitions (see `hardware-controllers.md`, `lighting-dmx.md`, and `compositor-and-live-stability.md`).
- On macOS, `output_coreaudio::hal_topology_gen()` listens to `kAudioHardwarePropertyDevices` and `kAudioHardwarePropertyDefaultOutputDevice` so `perform-output` performs `0` steady-state `hal_queries` while healthy and wraps fallback HAL queries in `within(500 ms, ...)`. `AudioOutputModel.autoSwitch` is suppressed while `LiveActivityGate.shared.isActive` (`ADR-0014`).
- `within_guarded` limits detached `perform-output-ask` threads to 1 in flight with `500 ms -> 5 s` exponential backoff, `repick` preserves the live stream on HAL timeout, and `output_buffer_channels()` bounds-checks `m_number_buffers` against buffer `size` (`ADR-0015`).

## Fitness Test
- `cargo test --offline -p perform_engine --test dsp_gates --test output --test output_devices --test output_pick --test output_rate --test output_convert --test output_stalls --test audio_glitches`
- `cargo test --offline -p perform_engine --test xdjaz_virtual external_mixer_stems_are_strictly_isolated`
- `swift test --filter AudioOutputPickerTests` (in `mac/`)
- `scripts/contract-check.sh`
