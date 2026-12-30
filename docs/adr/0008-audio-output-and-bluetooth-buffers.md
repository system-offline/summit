# ADR-0008: Audio output default buffer, dropout escalation, Bluetooth rate fallback, and CoreAudio settle timers

## Status
Accepted (2026-12-29)

## Context
macOS audio hardware spans low-latency USB DJ controllers, built-in outputs, and Bluetooth headphones whose drivers negotiate non-48 kHz rates and publish devices incrementally (0→2 channels, late names) after the initial CoreAudio notification. Because timed controller events are heard one buffer after arrival plus the device playback buffer, the buffer size counts twice toward input-to-audio latency.

## Decision
Keep the following buffering, fallback, and discovery policy in `perform/engine/src/buffer.rs`, `perform/engine/src/output.rs`, and `mac/Sources/Summit/Perform/AudioOutputModel.swift`:
- **Default buffer size (`buffer.rs`).** Set `DEFAULT_FRAMES = 128` (`5.3` ms round-trip double-buffer cost at 48 kHz, versus `10.7` ms at `256`). Offer `SIZES = [64, 128, 256, 512]` and cap automatic raises at `512`.
- **Automatic dropout escalation (`buffer.rs`, `output.rs`).** Run `StepUp::look` against `Health::dropouts` on the output monitor loop. Ignore the first `SETTLE = 2` s after opening a stream. Raise to the next size in `SIZES` only when dropouts advance on `TROUBLE = 3` distinct looks (100 ms apart) within `WINDOW = 10` s. Never overwrite the user's saved pick; `BufferChoice::forget_raise` resets the temporary raise when changing devices or sizes.
- **Bluetooth native-rate fallback (`output.rs`).** In `stream_attempts`, when `supported.sample_rate() != sr`, try `(supported.sample_rate(), cpal::BufferSize::Default, None)` first, then the device rate with the requested fixed buffer, then the engine rate with the fixed buffer, and finally the engine rate with the default buffer. Bridge rate mismatches in-stream with `OutputResampler` / `MultiResampler` (256-entry sinc table, ~20 engine frames delay).
- **CoreAudio per-device listeners and handshake settle (`AudioOutputModel.swift`).** `CoreAudioDeviceWatcher` listens on a dedicated serial queue for system device/default changes and four per-device selectors (`kAudioDevicePropertyStreamConfiguration`, `kAudioDevicePropertyDataSource`, `kAudioDevicePropertyJackIsConnected`, `kAudioObjectPropertyName`). On `kAudioHardwarePropertyDevices` changes, `scheduleFollowUps()` schedules two `queue.asyncAfter` refreshes at `0.5` s and `1.5` s (canceling prior pending items) so Bluetooth devices that finish configuring after connect appear cleanly in the picker.

## Rejected Alternatives
- **Default to `256` frames.** Rejected because the doubled buffer cost pushes live cue/scratch latency past the `10` ms `musical` budget (`10.7` ms at 48 kHz).
- **Raise the buffer on the first dropout.** Rejected because a single wake-from-sleep glitch or cable bump should not permanently inflate latency for the rest of a set.
- **Force the engine rate (`48` kHz) and fixed `128`-frame buffer on mismatched devices.** Rejected because Bluetooth headphones running at `44.1` kHz or `24` kHz often reject or glitch under forced rate switches and tiny fixed buffers.
- **Poll CoreAudio on a fast main-thread timer.** Rejected to keep main-thread stalls out of live performance and avoid missing transient jack/stream changes between ticks.

## Consequences
- **Pros.** Sub-10 ms default latency on wired and controller hardware, graceful recovery on overloaded systems without losing user preferences, reliable Bluetooth open without forcing sample-rate glitches, and accurate hot-plug discovery on macOS.
- **Cons.** Devices that genuinely drop out endure up to three dropout looks inside `10` s before stepping up. Bluetooth connections may take up to `1.5` s to settle into their final channel count/name in the menu, and mismatched rates incur minor sinc resampler CPU and ~20 frames of delay.
