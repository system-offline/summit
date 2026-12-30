# Audio Output & Devices

## Scope
- `perform/engine/src/buffer.rs`
- `perform/engine/src/output.rs`
- `mac/Sources/Summit/Perform/AudioOutputModel.swift`
- `mac/Sources/Summit/Perform/AudioOutputMenu.swift`

## Inputs
- User output selection (`OutputPick`: device UID/name, stereo vs controller multi-channel layout, master/phones pairs) and buffer size choice (`BufferChoice`, `0` = `DEFAULT_FRAMES = 128`).
- CoreAudio system and per-device property change notifications (`kAudioHardwarePropertyDevices`, `kAudioHardwarePropertyDefaultOutputDevice`, `kAudioDevicePropertyStreamConfiguration`, `kAudioDevicePropertyDataSource`, `kAudioDevicePropertyJackIsConnected`, `kAudioObjectPropertyName`).
- Stream health counters (`Health::dropouts`, stall watchdog via `health::STALL_AFTER`) and `cpal` stream error callbacks.

## Outputs
- Live `cpal` output stream feeding master and headphone channels (or per-deck stems), with automatic `OutputResampler` / `MultiResampler` conversion when device rate differs from engine rate.
- `OutputInfo` status snapshot (`device`, `buffer_frames`, `device_sample_rate`, `resampling`, `switches`, `error`, `last_event`, `buffer_note`, `uid`, `fallback`, `master_pair`, `phones_pair`, `channels`).
- Native `NSMenu` device/layout/buffer picker (`AudioOutputMenu`) and `headroomDb` preference synced to both the engine and Library `PlayerStore`.

## Threading
- `Core` lives outside the `cpal` stream so devices can be torn down and reopened without losing transport state.
- Audio callback calls `Core::render` and optional sinc resampler with preallocated buffers, zero locks, and zero allocations.
- Device probes and stream opens run on helper threads (`Opening`, guarded by `PATIENCE` / `OPEN_STALL`) so hanging drivers never block the monitor loop or main thread.
- `CoreAudioDeviceWatcher` runs exclusively on a dedicated serial `DispatchQueue` and publishes device-list refreshes to `@MainActor` `AudioOutputModel.shared`.

## Latency Class
- `musical (<10 ms)` for audio callback buffering, sample-rate conversion, and device routing.

## Invariants
- Default buffer request is `DEFAULT_FRAMES = 128` (`5.3` ms round-trip double-buffer cost at 48 kHz); offered sizes are `SIZES = [64, 128, 256, 512]` (ADR-0008).
- `min_buffer_frames(rate)` enforces at least `128` frames at `>= 88_200` Hz (`32` below) so high-rate stretcher callbacks do not overrun (ADR-0008).
- `StepUp::look` ignores the first `SETTLE = 2` s after stream open and raises one step in `SIZES` (capped at `512`) only after `TROUBLE = 3` distinct dropout looks within `WINDOW = 10` s; the user's saved choice is never overwritten, and `BufferChoice::forget_raise` resets on device/size change (ADR-0008).
- When `supported.sample_rate() != sr` (such as Bluetooth headphones at 44.1 or 24 kHz), `stream_attempts` tries `(supported.sample_rate(), cpal::BufferSize::Default, None)` first before forcing the engine rate or a fixed buffer (ADR-0008).
- `CoreAudioDeviceWatcher.scheduleFollowUps` schedules `0.5` s and `1.5` s `queue.asyncAfter` refreshes (canceling prior pending items) after device-list changes so Bluetooth handshakes (0→2 channels, late names) settle cleanly (ADR-0008).
- `AudioOutputModel.headroomDb` defaults to `-6.0` dB and propagates to both Perform's engine and Library `PlayerStore` (ADR-0001).

## Fitness Test
- `cargo test --offline -p perform_engine --test output --test output_devices --test output_pick --test output_rate --test output_convert --test output_stalls`
- `swift test --filter AudioOutputPickerTests` (in `mac/`)
- `scripts/contract-check.sh`
