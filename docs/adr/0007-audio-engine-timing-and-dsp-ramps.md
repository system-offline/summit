# ADR-0007: Audio engine timing, click-prevention ramps, and keylock stagger

## Status
Accepted (2026-12-29)

## Context
Summit's real-time audio engine (`perform/engine/src/core.rs`, `deck.rs`, `dsp.rs`, `limiter.rs`, `heard.rs`) processes four decks, stems, EQ, Beat FX, Color FX, and look-ahead limiting inside a lock-free audio callback. Real-world edge cases require bounded timing constants rather than instantaneous jumps or unbounded work: stalled callbacks after sleep, coarse jog-wheel tick bursts, quantized hot-cue presses slightly ahead of a grid tick, simultaneous keylock stretcher re-primes across decks, step discontinuities on mixer/transport changes, and display clock alignment behind device output latency.

## Decision
Keep the following timing and ramp constants in the `musical (<10 ms)` engine path:
- **Stale press drop (`core.rs`).** Drop queued button presses older than `STALE_AFTER = 0.3` s so commands accumulated during a stall never replay in a burst. Allow `STALE_AFTER_SLEEP = 1.5` s on the first callback after the device wakes from idle sleep (`wake.take_slept()`).
- **Scratch servo (`deck.rs`).** Track `scratch_target` with a proportional velocity law `want_vel = ((scratch_target - pos) / (0.007 * sr)).clamp(-MAX_SCRATCH, MAX_SCRATCH)` (`7` ms position horizon, `MAX_SCRATCH = 8.0`) and a one-pole velocity smoother `k = 1.0 - (-dt / 0.0025).exp()` (`2.5` ms). Coarse MIDI/HID jog ticks glide smoothly without zipper noise.
- **Quantized hot-cue lookahead (`deck.rs`).** With quantization enabled while playing, snap hot-cue triggers to `Q_STEP = 0.25` (1/4 beat). A press within `< 1/8` beat early schedules `quant_hotcue = Some((fire_at, h))` and fires via `fire_due_quant_hotcue` inside the matching block (before `follow_master`, so synced decks align in one jump). A press within `< 1/8` beat late jumps immediately and preserves beat phase.
- **Keylock stretcher stagger (`core.rs`, `deck.rs`).** Bound FFT priming bursts per callback with `primes_per_callback(frames, sr)`: `3` bursts per `64` frames at `48_000` Hz (minimum `1`). Decks share `Core::primes_left` (passed via `Deck::primes_left`); a deck whose budget is exhausted renders one silent chunk (`wait_for_prime`) and primes on the next callback so simultaneous seeks never blow the deadline.
- **Click-prevention ramps (`core.rs`, `deck.rs`, `dsp.rs`).** Use raised-cosine play/pause/seek fades (`FADE_MS = 4.0` ms) and loop/jump seam crossfades (`SEAM_XFADE_MS = 3.0` ms). Use `Smooth` one-pole parameter ramps of `2.5` ms (`CrossfaderCurve::Sharp`), `4.0` ms (`xf_on` side switch), and `8.0` ms (`xf_s` non-sharp curves, `vol_s`, `pfl_s`, `eq_s`, `gain_s`, `master_s`, `headroom_s`, `hp_s`, `cue_mix_s`, `master_cue_s`). Longer non-click transitions (`split_s` and `eq_mix` at `10.0` ms, `mode_mix` at `30.0` ms) crossfade mode switches smoothly.
- **Heard-position history (`heard.rs`).** Sample deck positions into a fixed ring buffer at `STEP_S = 0.0025` s (`2.5` ms) covering `MAX_LATENCY_S = 3.0` s, reading back `device + limiter.delay()` frames and gliding latency changes at `GLIDE = 0.1` (at most 10% fast or slow). Audio and sync never read `heard`.

## Rejected Alternatives
- **Instantaneous gain/transport jumps (0 ms ramps).** Rejected because hard steps produce audible clicks and zipper noise on live fades, crossfader cuts, and loop wraps.
- **Unbounded keylock priming per callback.** Rejected because simultaneous jumps across 4+ key-locked decks (or stem lanes) spike CPU past the 128-frame (`2.67` ms at 48 kHz) callback budget and trigger dropouts.
- **Replaying all stale presses after a stall or device sleep.** Rejected because queued play/cue/hot-cue presses would fire together as an unintended burst once audio resumes.
- **Driving visuals directly from raw engine position.** Rejected because Bluetooth and AirPlay add hundreds of milliseconds to ~2 s of device latency, causing waveforms and lights to lead the audio.

## Consequences
- **Pros.** Click-free transport and mixer moves, zipper-free scratching, bounded real-time CPU under simultaneous keylock jumps, accurate visual/lighting sync over high-latency outputs, and protection against stalled-press bursts.
- **Cons.** A staggered keylock deck waits one extra callback before emerging after a simultaneous multi-deck jump. `Smooth` (`8.0` ms) and `FADE_MS` (`4.0` ms) add minor envelope rounding to instantaneous cuts, though `CrossfaderCurve::Sharp` narrows smoothing to `2.5` ms. `STALE_AFTER = 0.3` s drops presses if a system stall exceeds 300 ms.
