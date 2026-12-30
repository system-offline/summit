# Hardware Controllers

## Scope
- `perform/engine/src/controller/takeover.rs`
- `perform/engine/src/controller/map.rs`
- `perform/engine/src/controller/runner.rs`
- `perform/engine/src/controller/units.rs`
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
- Controllers configuration screen state (`CtlModel`), Pro DJ Link UI (`CtlLinkView`), and instant double actions.

## Threading
- MIDI/HID input runs on dedicated input callbacks/threads; each `Unit` locks only its own `Runner` long enough to translate bytes and push `Msg::At` commands (preventing presses from overtaking `unit_gone` releases).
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

## Fitness Test
- `cargo test --offline -p perform_engine --test controller_hands --test controller_parity --test controller_timing`
- `scripts/contract-check.sh`
