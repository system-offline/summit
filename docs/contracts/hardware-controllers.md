# Hardware Controllers

## Scope
- `perform/engine/src/controller/takeover.rs`
- `perform/engine/src/controller/map.rs`
- `perform/engine/src/controller/runner.rs`
- `perform/engine/src/controller/units.rs`
- `perform/engine/src/midi_io.rs`
- `perform/engine/src/xdjaz.rs`
- `perform/engine/src/xdjaz_map.rs`
- `perform/xdjaz/src/midi_macos.rs`
- `perform/xdjaz/src/protocol.rs`
- `perform/xdjaz/src/lib.rs`
- `mac/Sources/Summit/Controllers/ControllersModel.swift`
- `mac/Sources/Summit/Controllers/ControllersLink.swift`
- `mac/Sources/Summit/Controllers/ControllersScreen.swift`
- `mac/Sources/Summit/Controllers/ControllerUnits.swift`
- `mac/Sources/Summit/Controllers/AppKit/CKViewController.swift`

## Inputs
- Raw MIDI/HID byte streams stamped with host arrival time (`unit_midi_in(u, bytes, t)`), mapped via `ControllerMap` (`summit.controller-map/1` JSON format) and `Runner::feed_at`.
- Lock-free engine `Snapshot` values read for soft takeover, LED feedback, and deck sync state.
- Discrete controller UI requests (`LOAD`, `TRACK SEARCH`, instant double) and Pro DJ Link status packets.

## Outputs
- Timestamped `Command` batches sent via `Inner::controller_commands_at` -> `CoreHandle::command_at` (`Msg::At(cmd, host_s)`).
- Outbound MIDI LED updates driven by engine state, plus `CtlEvent::Pickup` notifications telling the app which hardware controls are waiting for pickup.
- XDJ-AZ HID display reports (`0x21` deck state, `0x22`..`0x33` deck metadata/waveforms/artwork, `0x2a` Browse, `0x3a` DetailedBrowse, `0x2b` AlbumArt) and paced MIDI LED/jog-ring bursts.
- Controllers configuration screen state (`CtlModel`), Pro DJ Link UI (`CtlLinkView`), and instant double actions.

## Threading
- MIDI/HID input runs on dedicated input callbacks/threads; each `Unit` locks only its own `Runner` long enough to translate bytes and push `Msg::At` commands (preventing presses from overtaking `unit_gone` releases).
- A dedicated `perform-coremidi` daemon thread initialized via `midi_io::ensure_coremidi_runloop()` pumps `CFRunLoopRun()` before any worker calls CoreMIDI so hot-plugged USB MIDI devices deliver `kMIDIMsgSetupChanged` reliably.
- Audio thread reads `Msg::At` from `rtrb` with no locks and no allocation.
- `CtlModel` polls engine JSON and CoreMIDI port scans on a background queue while visible, applying only diffs on `@MainActor`.

## Latency Class
- `musical (<10 ms)` for live MIDI/HID performance input, soft takeover, and timestamped command delivery.

## Invariants
- Every live controller message enters the engine as `Msg::At(cmd, host_s)` and is placed at `Core::event_offset` within its audio block (`MAX_SPLITS = 8`, `EV_CAP = 64`), maintaining a constant one-buffer input-to-audio delay (ADR-0009).
- Soft takeover waits `Takeover::SETTLED = 0.25` s after a control's own send before treating a diverging engine snapshot as an external override requiring pickup (ADR-0009).
- Tempo-slider pickup tolerance scales via `pitch_window(thr, range)` against `PITCH_RANGE = 8.0` % so wide pitch ranges retain the same physical tempo step (ADR-0009).
- `CtlEvent::Pickup` coalesces to the newest state per `(control, deck)` so fast fader sweeps never flood the event queue.
- `PerformModel.onFrame` polls discrete controller UI events every 3rd display frame (`eventPoll % 3 == 0`, ~50 ms at 60 Hz) (ADR-0009).
- `ControllersModel.timer` polls off the main thread at `0.1` s only while the Controllers screen is visible, and `CKViewController.buildHeader` defers tab pane swap by `0.009` s via `ShellRunLoop.after` so the button responds immediately (ADR-0009).
- `midi_io::ensure_coremidi_runloop()` runs once before any CoreMIDI / `midir` call across Perform and Lighting (ADR-0009).
- `perform_xdjaz::midi_macos::MidiOut::send` keeps SysEx intact in one `MIDIPacket` and splits non-SysEx LED/jog-ring streams into individual `MIDIPacket` entries sent in batches of up to 8 messages with a `2` ms inter-batch pause (matching `XDJ-AZ.midi.csv` `MidiOutInterval = 2` ms) so Pioneer USB-MIDI does not drop bursts (ADR-0009).
- On XDJ-AZ session start/restart, `xdjaz.rs` sends `DUMP_SYSEX`, pushes initial LEDs/rings immediately, schedules a `1` s delayed relight, and clears the LED cache on `send_midi` failure so dropped LEDs retry (ADR-0009).
- XDJ-AZ `0x2a`/`0x3a`/`0x2b` browser payloads follow rekordbox's wire layout (title + up to 11 rows with BPM and Camelot browse key code `1..=24`, 9 detail fields `0..=8`, thumbnail JPEG `<= 65535` bytes) and resend automatically on session reconnect.
- XDJ-AZ buttons `0x43` and `0x44` are dual-function `4-BEAT/1/2X` and `8-BEAT/2X` controls that start a 4-beat or 8-beat loop when idle and halve or double the active loop (including manual loops derived from loop span and BPM) via `resize_loop`, clamped to `[MIN_LOOP_BEATS, 64.0]`. `0x0B` and `0x0C` reuse `resize_loop` while looping and otherwise call memory cues.
- XDJ-AZ loop LEDs drive `0x06` (`IN`) from `loop_in_marked || loop_adjust == 1` (blinking) or active looping, `0x07` (`OUT`) from `loop_adjust == 2` (blinking) or active looping, and `0x08` (`RELOOP`) from active looping. The conflicting `0x45` LED write is omitted so halving a 4-beat loop leaves `IN` lit.
- XDJ-AZ `CC 0x1E` (Vinyl Speed Adjust) emits `VinylMethod::TouchRelease` so the hardware knob adjusts both touch stop and release/backspin recovery times.
- XDJ-AZ `0x21` deck-state reports keep tempo range, deck status, and loop display fields in parity with the engine snapshot.

## Fitness Test
- `cargo test --offline -p perform_xdjaz`
- `cargo test --offline -p perform_engine --test controller_hands --test controller_parity --test controller_timing --test xdjaz_virtual --test xdjaz_csv_audit`
- `scripts/contract-check.sh`
