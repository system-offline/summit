# ADR-0009: Controller soft-takeover window, UI polling, and timed event scheduling

## Status
Accepted (2026-12-29)

## Context
Hardware DJ controllers send raw MIDI/HID events with host timestamps that arrive asynchronously relative to the audio callback, while multiple control surfaces (physical decks, UI sliders, SYNC, undo, instant double) can move the same engine parameter. Without timestamped scheduling, button presses suffer 0 to 1 buffer of jitter. Without soft takeover, moving a parked hardware fader jumps live audio levels. Without throttled UI polling, controller status reads saturate the main thread.

## Decision
Keep the following timing and polling choices across `perform/engine/src/controller/`, `perform/engine/src/core.rs`, `mac/Sources/Summit/Perform/PerformModel.swift`, and `mac/Sources/Summit/Controllers/`:
- **Soft-takeover settle window (`controller/takeover.rs`).** Use `Takeover::SETTLED = 0.25` s. After a hardware control sends a command at host time `t`, if a snapshot observed after `t + SETTLED` shows a different engine value beyond threshold `thr`, mark `needs_pickup = true` (external change such as track load, SYNC, instant double, or undo). For tempo sliders, scale `thr` via `pitch_window(thr, range)` relative to `PITCH_RANGE = 8.0` % so wider tempo ranges keep the same physical pitch precision.
- **Timed `Msg::At` scheduling (`core.rs`, `engine.rs`, `controller/units.rs`).** Stamp incoming MIDI/HID events with host time and submit them via `CoreHandle::command_at(c, host_s)` (`Msg::At`). `Core::event_offset` places each command at its matching sample inside the current block so input-to-audio latency stays a constant one buffer. Bound split overhead with `MAX_SPLITS = 8` distinct sub-blocks and `EV_CAP = 64` held events per render. Future timestamps (`t > now`) carry over to the next render in `carry`.
- **~50 ms controller event poll (`PerformModel.swift`).** Inside `onFrame`, increment `eventPoll` and call `pollControllerEvents()` every 3rd frame (`eventPoll % 3 == 0`, ~50 ms at 60 Hz) to surface discrete controller UI requests (`LOAD`, `TRACK SEARCH`, instant double) without hitting JSON/FFI every frame.
- **Controllers screen polling and tab swap (`ControllersModel.swift`, `CKViewController.swift`).** While the Controllers screen is visible, `ControllersModel.timer` fires every `0.1` s (10 Hz) to trigger `pollInBackground()`, keeping engine JSON and CoreMIDI port scans off the main thread. In `CKViewController.buildHeader`, `ShellRunLoop.after(0.009)` defers `syncTab()` by one frame so the segmented tab control paints immediately when clicked.
- **Dedicated `perform-coremidi` `CFRunLoop` thread (`midi_io.rs`).** Initialize CoreMIDI on a dedicated thread running `CFRunLoopRun()` before `perform-ports`, `perform-xdjaz`, or `lighting_control` call `midir` so hot-plugged USB MIDI devices are discovered without restarting Summit.
- **XDJ-AZ MIDI LED batch pacing and delayed relight (`perform/xdjaz/src/midi_macos.rs`, `perform/engine/src/xdjaz.rs`).** Send non-SysEx LED/ring messages as individual `MIDIPacket` entries in batches of up to 8 with a `2` ms inter-batch sleep (matching `XDJ-AZ.midi.csv` `MidiOutInterval = 2` ms), plus `DUMP_SYSEX` and a `1` s delayed relight on session start.

## Rejected Alternatives
- **Zero-window soft-takeover mismatch detection.** Rejected because snapshots lag behind a just-sent command until the next audio callback publishes; comparing immediately falsely locks a moving fader into pickup mode.
- **Untimed `Msg::Cmd` for controller presses.** Rejected because applying all events at frame 0 of the next callback introduces up to one full buffer of timing jitter on cues and scratches.
- **Polling controller events every display frame (60 to 120 Hz).** Rejected because discrete UI requests (`LOAD`, `TRACK SEARCH`, instant double) do not need sub-16 ms UI polling, and frequent FFI/JSON reads add main-thread frame time.
- **Synchronous main-thread polling in `ControllersModel`.** Rejected because three JSON engine calls plus a CoreMIDI scan measured ~14 ms per idle frame before moving off main.
- **First-caller CoreMIDI initialization on worker threads.** Rejected because macOS binds `MIDIServer` setup notifications to the first caller's `CFRunLoop`, causing hot-plugged USB MIDI devices (such as XDJ-AZ) to remain invisible until restart.
- **Sending all initial XDJ-AZ LED updates in one unpaced `MIDIPacket`.** Rejected because Pioneer USB-MIDI drops oversized single-packet LED bursts (136 messages / 408 bytes), leaving Play, Cue, and mode LEDs dark.

## Consequences
- **Pros.** Sample-accurate, jitter-free MIDI/HID control timing inside each audio block; safe soft takeover across simultaneous hardware and UI moves; minimal main-thread overhead for controller UI updates; reliable USB MIDI hot-plug discovery; and reliable XDJ-AZ button LED lighting across session start and reconnect.
- **Cons.** An external change to a knob within `0.25` s of a hardware move waits until the settle window expires before arming pickup. Discrete controller UI notifications (`LOAD`, `TRACK SEARCH`, instant double) wait up to 3 display frames (~50 ms at 60 Hz, or longer at idle 8 Hz). The Controllers tab view waits `9` ms before swapping panes after button feedback. A full initial XDJ-AZ LED burst takes ~34 ms across 17 paced batches on the `perform-xdjaz` thread, and the delayed relight resends once after `1` s.
