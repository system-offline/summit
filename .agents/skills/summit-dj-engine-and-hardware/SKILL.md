---
name: summit-dj-engine-and-hardware
description: >-
  Use when editing Summit's DJ audio engine (perform/engine, deck.rs, core.rs,
  domain.rs), hardware controller mappers and display drivers (perform/xdjaz,
  xdjaz_map.rs, xdjaz.rs, xdjaz_surface.rs, xdjaz_hold.rs), FFI/Swift deck sync
  (PerformModel, PerformModel+Controller, GridEditRefresh), or Perform UI and
  Practice Mode views. Enforces seven DJ-software engineering invariants learned
  from live XDJ-AZ debugging.
---

# Summit DJ Engine & Hardware Engineering Invariants

Follow these seven invariants whenever touching transport, DSP, hardware controllers, async deck metadata, or Perform UI.

## 1. Snapshot-lag-safe command intent

Any controller or UI thread lags the audio thread by at least one buffer (11.6 ms at 512 frames / 44.1 kHz). Never emit an overloaded command whose audio-thread behavior flips hazardously when live engine state changes during that window.

- Encode caller intent in a distinct command variant whose audio-thread handler fails safe as a no-op when its precondition no longer holds (for example `JogMode::PitchBend` drops ticks when the deck is paused instead of falling into `paused_audition`).
- Never branch on a delayed snapshot in an input mapper without ensuring the emitted command is safe if the deck toggled state on the audio thread in the meantime.

## 2. Write-side transport and kinematic state ownership

Read-side projections (`TransportState` returned from `Deck::snapshot`) do not stop write-side flags from leaking across modes.

- Store the deck motor state (`DeckMotor`: `Stopped`, `Playing`, `CuePreview`, `HotcueGate { index, origin }`) and platter motion (`PlatterMotion`: `Motor`, `Ramp { time_s }`, `Scratch`, `Backspin`, `Stutter { ttl_frames }`) as the write-side source of truth in `perform/engine/src/deck.rs`.
- Attach mode-local kinematic parameters (`time_s`, `ttl_frames`, `index`, `origin`) to the enum variant that owns them so leaving a mode makes leaking a ramp, stutter, or gate position unrepresentable.
- Enumerate every sibling entry and exit transition (`play`, `pause`, `toggle_play`, `cue`, `hotcue` Trigger/Release/Clear, `jog_touch`, `exit_backspin`, `set_reverse`, `update_speed`) whenever changing transport behavior.

## 3. Single-authority tolerances, eligibility, codecs, palettes, and holds

Split constants and duplicated eligibility checks diverge silently across DSP, hardware LEDs, displays, and UI.

- Keep cue tolerances (`AT_CUE_TOL_S = 0.010`), `is_at_cue`, `master_eligibility`, `pack_deck_rules`, and `TempoRange` solely in `perform/engine/src/domain.rs`.
- Keep `0x21` encoding/decoding solely in `perform/xdjaz/src/control_codec.rs`.
- Keep calibrated Pioneer LED colors and pad palettes solely in `perform/engine/src/xdjaz_spec.rs` (kept in sync with `PerformColors.pads` by `scripts/contract-check.sh`).
- Track momentary physical controls across `SHIFT`, pad-mode, and deck-layer switches through `perform/engine/src/xdjaz_hold.rs` so held controls always emit their matching release.

## 4. Stateful hardware screens, LEDs, and mutate-after-send

External DJ hardware displays and LED registers retain whatever was last sent until explicitly cleared.

- Always send explicit clear packets when a field becomes empty (`0x33` `[0, 0, 0]` for empty artwork, `0x2e`/`0x2f` count `0` for blank detail/grid, zeroed `0x30` slots for cleared hot cues).
- Track display sync state per deck (`ShownDeck`) so a transient HID failure retries only the affected deck instead of storming healthy decks.
- Mutate local mirror state (`self.tracks[k]`, `self.state[k]`, `s.shown[d]`) only after outbound HID sends succeed so transient errors remain retryable on the next poll.
- Distinguish confirmed absence (HTTP 404) from transient fetch errors (timeout, 5xx) so a key/grid refresh never wipes valid artwork on a transient error.

## 5. Monotonic load-generation stamping

Async metadata, artwork, beat-grid, and hot-cue updates race rapid track loads and 1-block audio snapshot handoffs.

- Stamp every async deck update with the deck's monotonic `ready.loadGen` and guard both send and apply boundaries (`loadToken(d)`, `trackIDs[d]`, `expectedGen`).
- Guard controller-thread reads of `grid_snap.decks[d].hotcues` with `grid_snap.decks[d].gen == gen` so the previous track's markers never flash onto a newly loaded deck.

## 6. Real-time audio and HID loop isolation

OS scheduler stalls, HAL RPCs, and blocking MIDI sleeps cause audible dropouts and sluggish scrolling waveforms.

- Keep `Core::render` lock-free, allocation-free, and free of I/O or logging; defer dropped `Arc`s through the `Garbage` ring buffer.
- Never query heavy CoreAudio properties (`AvailableNominalSampleRates`, `BufferFrameSizeRange`, Input scope) on live playback devices.
- Ensure `midi_io::ensure_coremidi_runloop()` runs before CoreMIDI/midir calls so hot-plugged USB MIDI devices deliver setup notifications.
- Pace outbound XDJ-AZ MIDI LED and jog-ring messages through non-blocking coalesced priority queues (`ring_queue` ahead of `led_queue`, buttons ahead of pad registers) at `MIDI_OUT_INTERVAL = 2` ms so the 125 Hz `0x21` display loop never sleeps.

## 7. Musical UI and practice-mode ergonomics

Live performance controls must feel instantaneous and visually calm.

- Fire live transport and unmodified Hot Cue pad presses on `mouseDown`, drop stale queued `mouseDown` events older than `0.15` s, and always let `mouseUp` release held controls.
- Gate deck relayouts behind a layout key so discrete state flips (`playing`, `onAir`, `atCue`, `synced`, `slip`) never shift layout geometry.
- In minimal or practice views, remove visual-beatmatching crutches (scrolling detail waveforms, moving beat grids, BPM text) while preserving structural orientation cues (full-track overview waveform, playhead position, cue markers).

## Provenance & verification

- Tag wire-protocol behavior verified only via static disassembly or `VirtualAz` simulation as pending live hardware confirmation in `perform/XDJAZ_DISPLAY.md` and `docs/contracts/hardware-controllers.md`.
- Run bounded exhaustive interleaving checks via `.agents/skills/verify-dj-interleavings/SKILL.md` whenever changing transport modes, snapshot-lag mapping, or async track-sync paths.
