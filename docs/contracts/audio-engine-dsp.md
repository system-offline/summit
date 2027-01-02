# Audio Engine & DSP

## Scope
- `perform/engine/src/core.rs`
- `perform/engine/src/deck.rs`
- `perform/engine/src/dsp.rs`
- `perform/engine/src/limiter.rs`
- `perform/engine/src/command.rs`
- `perform/engine/src/heard.rs`

## Inputs
- `Msg` commands pushed through the lock-free `rtrb` ring buffer (`Msg::Cmd`, `Msg::At(cmd, host_s)`, `Msg::Sent(cmd, host_s)`, `Msg::Load`, `Msg::Loading`, `Msg::LoadFailed`, `Msg::Stems`, `Msg::Double`, `Msg::Grids`, `Msg::Sample`).
- Decoded stereo audio (`Arc<Track>`), stem sets (`Arc<StemSet>`), beat grids (`Arc<GridSet>`), and sample slot buffers (`Arc<SampleAudio>`).
- Per-block host timestamp (`Core::set_host_time`) and device output latency estimate (`Core::set_device_latency`, clamped to `MAX_LATENCY_S = 3.0` s).

## Outputs
- Interleaved stereo master and headphone audio buffers (`MAX_BLOCK = 1024` frames per sub-block), plus optional per-deck stem buffers and post-headroom master bus output.
- Lock-free `Snapshot` / `EngineFrame` updates published via `seqlock` and `frame_pub`, including `heard` / `heard_rate` positions aligned to ear latency.
- Deferred heap objects pushed to the `Garbage` ring buffer so the audio thread never frees memory.

## Threading
- Audio thread owns `Core::render` and all `Deck`, `dsp`, `Limiter`, and `Heard` state with zero locks, zero heap allocations, and zero I/O.
- Control threads push via `CoreHandle` (`rtrb` producer) and drain `CoreHandle::take_garbage` off the audio thread.
- If the `Garbage` ring is full or unavailable, `Load`/`Stems`/`Grids` messages stay queued until the next callback so ordering is preserved without freeing on the real-time thread.

## Latency Class
- `musical (<10 ms)` for all audio rendering, transport, scratch, hot-cue, mixer, EQ, FX, and limiter DSP.

## Invariants
- Stale queued presses older than `STALE_AFTER = 0.3` s (`STALE_AFTER_SLEEP = 1.5` s on the first callback after wake) are dropped at `Core::drain` (ADR-0007).
- Timed controller events split one render into at most `MAX_SPLITS = 16` sub-blocks (`EV_CAP = 256` held events, jog coalescing with chronological flush on overflow) so callback cost stays bounded (ADR-0007, ADR-0009).
- Click-prevention ramps stay within `2` to `8` ms: `FADE_MS = 4.0` ms raised-cosine transport fades, `SEAM_XFADE_MS = 3.0` ms loop/jump crossfades, `2.5` ms sharp crossfader / `4.0` ms `xf_on` / `8.0` ms gain/EQ/fader `Smooth` ramps (ADR-0007).
- Scratch tracking uses the burst-aware LPF tuned for 7.2–8.0 ms XDJ-AZ USB-MIDI jog bursts (`BURST_WINDOW_S = 0.022`, `VEL_TAU_STEADY_S = 0.014`, `VEL_TAU_REV_S = 0.004`, `SCRATCH_VEL_TAU_S = 0.005`, clamped to `MAX_SCRATCH = 8.0`). Quick backspin flicks seed `vel`/`vel_prev`/`est_vel`/`scratch_vel` from `release_vel`, touch-stop clamps monotonically with zero backward drift when no burst/residual is active, and backspins hitting sample 0 apply a 32-sample pre-ramp (ADR-0007).
- Quantized hot-cue triggers snap to `Q_STEP = 0.25` (1/4 beat): `< 1/8` beat early schedules `quant_hotcue` and fires inside the matching block before `follow_master`; `< 1/8` beat late jumps immediately preserving beat phase. Slip+HotCue+Quantize ordering preserves slip origin across quantized jumps, `vari_tail` wraps cleanly across active loops, and short manual loops clamp `xf_len`.
- Keylock priming bursts are budgeted per callback via `primes_per_callback` (`3` per `64` frames at `48_000` Hz, minimum `1`) and shared across decks via `primes_left` (ADR-0007).
- Master true-peak limiter holds `CEILING_DB = -1.0` dBTP (`MARGIN_DB = 0.2` dB detector margin); auto-gain targets `TARGET_LUFS = -11.0` LUFS (`BOOST_OVER_DB = 4.0` dB max dynamic peak overage when limiter is on, refreshed live via `refresh_auto_gain()` on limiter toggles), paired with Perform's `-6.0` dB default headroom pad (ADR-0001). External-mixer output applies `soft_clip` continuously above `peak > 0.9` including when the sampler is active.
- `djfilter.rs` and `dsp.rs` apply per-block finite-state recovery resets while keeping `Svf2::tick` inner loops branch-free. `garbage` and `grid_garbage` hold 4 slots with `self.garbage.slots() < 6` admission guard in `core.rs`.
- `Heard` ring entries are spaced by at least `STEP_S = 0.0025` s covering `MAX_LATENCY_S = 3.0` s with `GLIDE = 0.1`; audio and sync never read `heard` (ADR-0007).
- `DeckSnap.stutter_count` is a monotonic per-deck counter incremented in `Deck::paused_audition` without locks or allocations (not reset on track reload) so diagnostic deltas never underflow.
- `JogMode::PitchBend` only bends playing or previewing decks (or trims active loop boundaries / exits backspin) and is a strict no-op when paused so stale-snapshot jog ticks after Hot Cue/Cue release or Pause never trigger `paused_audition`. `JogMode::Scratch` never falls through to `paused_audition` when paused and untouched.
- `Deck` stores write-side `DeckMotor` (`Stopped`, `Playing`, `CuePreview`, `HotcueGate { index, origin }`) and `PlatterMotion` (`Motor`, `Ramp { time_s }`, `Scratch`, `Backspin`, `Stutter { ttl_frames }`) enums rather than scattered booleans and timers, making cross-mode leaks of `ramp_t`, `stutter_ttl`, and hot-cue gate origin unrepresentable. `Deck::cue(true|false)`, `Deck::hotcue` Hot Cue Gate trigger, release, and clear, and settled ramps in `Deck::update_speed` (`sync_drive` within `RAMP_SNAP`, glide arrival `< 1e-7`, and `goal == 0.0` stop) transition `motion` back to `PlatterMotion::Motor` so CDJ CUE and Hot Cue Gate stops never coast past the cue point under stale backspin or vinyl brake ramps.
- Hot-path RT helpers (`core.rs`, `deck.rs`, `limiter.rs`, `fx/build.rs`, `fx/colour.rs`) avoid panicking `.unwrap()` calls; superseded deck decodes cancel via `DeckMeta.cancel` (`ADR-0015`).

## Fitness Test
- `cargo test --offline -p perform_engine --test audit_mixer --test audit_deck_transport --test audit_fx --test keylock_stagger --test scratch_clicks`
- `scripts/contract-check.sh`
