# Hardware Controllers

## Scope
- `perform/engine/src/domain.rs`
- `perform/engine/src/controller/takeover.rs`
- `perform/engine/src/controller/map.rs`
- `perform/engine/src/controller/runner.rs`
- `perform/engine/src/controller/units.rs`
- `perform/engine/src/midi_io.rs`
- `perform/engine/src/xdjaz.rs`
- `perform/engine/src/xdjaz_map.rs`
- `perform/engine/src/xdjaz_spec.rs`
- `perform/engine/src/xdjaz_hold.rs`
- `perform/engine/src/xdjaz_surface.rs`
- `perform/xdjaz/src/control_codec.rs`
- `perform/xdjaz/src/midi_macos.rs`
- `perform/xdjaz/src/protocol.rs`
- `perform/xdjaz/src/lib.rs`
- `mac/Sources/Summit/Controllers/ControllersModel.swift`
- `mac/Sources/Summit/Controllers/ControllersLink.swift`
- `mac/Sources/Summit/Controllers/ControllersScreen.swift`
- `mac/Sources/Summit/Controllers/ControllerUnits.swift`
- `mac/Sources/Summit/Controllers/AppKit/CKViewController.swift`

## Inputs
- Raw MIDI and HID byte streams stamped with host arrival time (`unit_midi_in(u, bytes, t)`), mapped via `ControllerMap` (`summit.controller-map/1` JSON format) and `Runner::feed_at`.
- Lock-free engine `Snapshot` values (FFI ABI v11) carrying `DeckSnap.{at_cue, rules_bits, master_blocker, has_last_loop}` and `Snapshot.auto_cue` for soft takeover, LED feedback, and deck sync state.
- Discrete controller UI requests (`LOAD`, `TRACK SEARCH`, instant double) and Pro DJ Link status packets.

## Outputs
- Timestamped `Command` batches sent via `Inner::controller_commands_at` to `CoreHandle::command_at` (`Msg::At(cmd, host_s)`), including `Command::CycleAutoCue`.
- Outbound MIDI LED updates driven by `xdjaz_spec.rs` constants and `xdjaz_surface.rs` address uniqueness checks, plus `CtlEvent::Pickup` notifications for controls waiting on pickup.
- XDJ-AZ HID display reports (`0x21` deck state via `control_codec.rs`, `0x22` to `0x33` deck metadata/waveforms/artwork, `0x2a` Browse, `0x3a` DetailedBrowse, `0x2b` AlbumArt) and paced MIDI LED and jog-ring bursts.
- Controllers configuration screen state (`CtlModel`), Pro DJ Link UI (`CtlLinkView`), and instant double actions.

## Threading
- MIDI and HID input run on dedicated input callbacks and threads. Each `Unit` locks only its own `Runner` while translating bytes and pushing `Msg::At` commands, preventing presses from overtaking `unit_gone` releases.
- A dedicated `perform-coremidi` daemon thread initialized via `midi_io::ensure_coremidi_runloop()` pumps `CFRunLoopRun()` before any worker calls CoreMIDI so hot-plugged USB MIDI devices deliver `kMIDIMsgSetupChanged` reliably.
- The audio thread reads `Msg::At` from `rtrb` with no locks and no allocation.
- `CtlModel` polls engine JSON and CoreMIDI port scans on a background queue while visible, applying only diffs on `@MainActor`.

## Latency Class
- `musical (<10 ms)` for live MIDI and HID performance input, soft takeover, and timestamped command delivery.

## Invariants
- Every live controller message enters the engine as `Msg::At(cmd, host_s)` and is placed at `Core::event_offset` within its audio block (`MAX_SPLITS = 8`, `EV_CAP = 64`), keeping a constant one-buffer input-to-audio delay (ADR-0009).
- Soft takeover waits `Takeover::SETTLED = 0.25` s after a control's own send before treating a diverging engine snapshot as an external override requiring pickup (ADR-0009).
- Tempo-slider pickup tolerance scales via `pitch_window(thr, range)` against `PITCH_RANGE = 8.0` % so wide pitch ranges retain the same physical tempo step (ADR-0009).
- `CtlEvent::Pickup` coalesces to the newest state per `(control, deck)` so fast fader sweeps never flood the event queue.
- `PerformModel.onFrame` polls discrete controller UI events every display frame (no `% 3` throttle), backed by a lightweight 60 Hz `controllerTimer` active only while a controller is connected and the frame loop is idle/hidden (`ADR-0009`), and `PerformModel+Controller` wakes immediately on handled controller events.
- `ControllersModel.timer` polls off the main thread at `0.1` s only while the Controllers screen is visible. `CKViewController.buildHeader` defers tab pane swap by `0.009` s via `ShellRunLoop.after` so the button responds immediately (ADR-0009). `CKViewController.reveal(_:)` and `shellScreenDidShow()` never call synchronous `CATransaction.flush()` (ADR-0013).
- `midi_io::ensure_coremidi_runloop()` runs once before any CoreMIDI or `midir` call across Perform and Lighting (ADR-0009).
- `perform_xdjaz::midi_macos::MidiOut::send` keeps SysEx intact in one `MIDIPacket` using stack buffering (`[u8; 96]`) for short packets, splits non-SysEx streams through `split_midi_messages`, and provides `send_now_unpaced` for clean `finalize()` shutdown (ADR-0009).
- On `Source::Hardware`, incoming CoreMIDI events pass through a bounded lock-free `HwMidiQueue` (`try_lock` on the callback) to a dedicated `perform-xdjaz-in` worker thread so the CoreMIDI callback never blocks on engine locks or `instant_double`. `is_diag_suppressed_cc` suppresses high-rate jog, tempo, fader, and unmapped `B4` floods while retaining real events in the 256-entry diag ring.
- Outbound XDJ-AZ MIDI uses tiered priority queues (`sysex_queue` > `hi_led_queue` > fair 2:1 `ring_queue`/`led_queue`) drained one message every `2` ms (`MIDI_OUT_INTERVAL`), and outbound HID uses a priority-sorted per-`(deck, data_id)` non-blocking fragment queue (`flush_hid_budget(4)` on hardware, matching rekordbox `0x102ee3778`). `xdjaz_surface::project` emits only active pad mode registers (cutting 452 LEDs to ~136 LEDs per full sync).
- XDJ-AZ rekordbox 7 parity: `protocol.rs` encodes the Pioneer 1..=24 key code table (`0x102f2191c`/`0x102ed33bc`), negative time sign bit `0x80` on byte 1 seconds (clamped `15_359_999` ms), `0x2d` memory cue `u8` count (`0..=10`), `control_with_flags` echoing `0x20` byte `0x12`, `jog_touch`/`auto_cue`/`cue_kind`/`cue_color`, `MAX_GRID_BEATS = 35_880`, `large_art` overflow fallback (`> 0x4afde`), `BrowseLine.loaded` (`icon=0x0f, flags=0x02`), `0x31` play-status SysEx (25 B, Q4.20 `rate*10000*104.8576`), and `0x32` beat-notify SysEx (36 B). `xdjaz_map.rs` handles `9n 21` (`SlipReverse`/`Reverse` + `PhysicalLed::SlipReverse`), `9n 17`/`9n 19` (`@JumpDouble`/`@JumpHalf`), `9n 51` 300 ms double-click instant double, `9n 22..29` immediate priority-100 re-emit (`0x3B`/`0x1E`), CDJ paused top-jog scrub (`!touch || !vinyl`), and `BD 0n 56` / `BD 04+n 00` unload ring clear with `+48°` jog ring offset.
- `domain.rs` is the sole authority for `AT_CUE_TOL_S = 0.010` (10 ms), `is_at_cue`, `eval_deck`, `master_eligibility`, `pack_deck_rules`, and `TempoRange`. `DeckSnap.at_cue`, hardware LEDs, `0x21` `PlayStatus::Cued`, and the Mac UI agree at `cue + 0.005` s (true) and `cue + 0.015` s (false) without silent cue overwrites.
- `control_codec.rs` owns encoding and decoding of `0x21` deck blocks through `decode_control_deck`. `perform/xdjaz/src/sim.rs` never uses raw `p[o +` indexing.
- `xdjaz_surface.rs` enforces unique physical LED addresses via `PhysicalLed::assert_unique_addresses()`.
- `xdjaz_spec.rs` owns Pioneer XDJ-AZ RGB, mode, and standby LED velocities from rekordbox 7 `MidiMapXDJAZ`. Active primary modes `0x22..=0x25` emit `MODE_PRIMARY_ON` (`0x3B`) and inactive emit `MODE_PRIMARY_DIM` (`0x01`). Active shifted modes `0x26..=0x29` emit `MODE_SHIFT_ON` (`0x1E`) and inactive emit `MODE_SHIFT_OFF` (`0x00`). Cold-boot empty deck `PLAY` (`0x00`) and `CUE` (`0x01`) emit `UNLOADED_STANDBY` (`0x01`), `LOAD` (`0x51`) defaults to `LOAD_DEFAULT` (`0x7F`), Hot Cue pads emit `HOT_CUE_COLORS` (`[0x2E, 0x07, 0x1B, 0x3B, 0x13, 0x25, 0x0A, 0x20]`, matching `PerformColors.pads` Pink, Sky Blue, Lime, Purple, Green, Orange, Cyan, Yellow via `SUMMIT_HOT_CUE_RGB` and `PIONEER_DEVICE_PAD_RGB`, verified within 6 degrees hue and checked for drift by `scripts/contract-check.sh`), BeatLoop writes both `+0x02` and `+0x03` with `BEAT_LOOP_ON` (`0x24`) and `BEAT_LOOP_DIM` (`0x64`), BeatJump emits `BeatJumpView::PADCOLOR_FULL` (`[0x25, 0x25, 0x2A, 0x2A, 0x2A, 0x2A, 0x25, 0x25]`), PadFx emits `PAD_FX_ON` (`0x34`) and `PAD_FX_DIM` (`0x74`), muted stems emit `STEM_MUTED_DIM` (`0x40`), and Sampler emits `SAMPLER_PLAYING`/`SAMPLER_LOADED` (`0x38`) and `SAMPLER_EMPTY_DIM` (`0x78`). `xdjaz_surface::project` populates all pad mode registers simultaneously (never zeroing inactive modes) and orders output as Deck 1 & 2 buttons + active pads, then Deck 3 & 4 buttons, then Deck 3 & 4 active pads, then remaining inactive pad registers.
- On per-deck Software Control attach (`Bn 64 != 0`, matching rekordbox 7 `MidiMapXDJAZ::getMidiInputData` -> `DeviceManager::initializeDevice` + `HidMapXDJAZ` 1000 ms timer `0x10`), `xdjaz_map.rs` records `reinit_decks |= 1 << deck` and calls `invalidate_deck_leds(deck)` (clearing that deck's LED cache including `LoadedIndicator` `0x9D 0d` and jog rings without touching other decks), and `xdjaz.rs` consumes `take_reinit_decks()`, resends app name, flushes LEDs and rings immediately, and schedules a debounced 1 s relight that clears `s.shown[d]` + `s.load_retry_after[d]` + `s.load_failures[d]` only for non-playing decks and resets `s.shown_browser` so active playing decks never stall or jump to `CurrentMs = 0`.
- On every successful full `s.az.load()` (whether `ShownDeck.gen` changed or `meta_hash` triggered a second full load), `xdjaz.rs` calls `AzMapper::invalidate_deck_pad_leds(d)` and forces an immediate LED flush so `< 20 ms` track swaps with identical populated Hot Cue slots always re-emit pad LEDs, mode buttons, and `LoadedIndicator` (`0x9D 0d`). Pressing any pad mode button (`9n 22..=29`) also calls `invalidate_deck_pad_leds(deck)` so hardware pads and mode buttons re-assert immediately even when cached values already matched.
- `xdjaz_map.rs` drops `d2 == 0x40` zero-delta jog ticks and suppresses paused non-touch jog jitter below 4 same-direction ticks within `120` ms (resetting on disconnect, `let_go`, `0x20` touch changes, `0x12` VINYL toggle, `0x00` play, `0x01` cue, and Hot Cue pad press/release). When playing, previewing, or touched on the outer ring, jog ticks emit `JogMode::PitchBend` (strict no-op if the deck is paused when processed on the audio thread, closing the 1-block snapshot-lag stutter race). Once broken while paused, Vinyl mode emits `JogMode::SilentScrub` (moves playhead silently with zero 75 Hz stutter and honors `post_release_nudge_guard_s`), while CDJ mode emits `JogMode::Nudge` (engine drops `delta == 0.0` while still auditioning intentional small CDJ turns).
- `xdjaz_hold.rs` tracks held controls across `SHIFT`, pad mode, and deck layer switches (`DECK 3`). A held Hot Cue Gate pad still emits `HotcueAction::Release` after switching mode or layer.
- `MASTER` (`0x1E`) refuses with `RefusalFlash` (double-blink over 450 ms) when stopped while another gridded deck plays (`MasterEligibility::AnotherDeckPlaying`) or when gridless (`MasterEligibility::NoBpm`).
- Gridless `SYNC` (`0x1F`) refuses with `RefusalFlash`, never sets `synced` true, and keeps the hardware tempo fader emitting `Command::Pitch`.
- `SHIFT + JogTouch` (`0x48`) on a playing deck never enters scratch mode or stops playback.
- `SLIP + PAUSE` stops playback cleanly without advancing `slip_pos` while paused.
- XDJ-AZ `0x2a`, `0x3a`, and `0x2b` browser payloads follow rekordbox's wire layout and resend on reconnect. In `0x3a` right-hand detail panes, Summit tags occupy the `genre` slot and cue notes or comments occupy the `album` slot. The `INFO` button is firmware-bound to a fixed split-pane layout in Software Control mode.
- XDJ-AZ `send_track`, `update_artwork`, and `unload` always emit `DataId::LargeArt` (`0x33`, 3-byte zero length `[0, 0, 0]` when empty) to clear stale jog-screen artwork from previously loaded decks. `unload` sends both `0x33` and `0x21` before mutating internal state so transient errors retry cleanly. `PerformModel.sendTrackInfo` pushes text and key with empty artwork synchronously on load using `ready.loadGen` and guards async `/art/{id}` delivery by `loadToken(d)`, `trackIDs[d]`, and `ready.loadGen` so artwork applies incrementally via `update_artwork` without stale overwrites; `GridEditRefresh` passes `clearArtworkFirst: false` and only sends `artwork: nil` on HTTP 404 (never on transient errors).
- XDJ-AZ `send_track` and incremental `update_hot_cues` encode `DeckSnap.hotcues` (guarded by `grid_snap.decks[d].gen == gen` to avoid cross-track flashes during snapshot handoff) into `DataId::HotCues` (`0x30`, 4-byte total track time + 8 × 6-byte `[kind, color, min, sec, ms_lo, ms_hi]` slots using `HOT_CUE_COLORS[i]`, derived from static disassembly of rekordbox 7 `HotCuePointBuilder::setData`, pending live hardware confirmation) so Hot Cue markers appear on the full-track overview waveform and stay live across cue edits and reconnects.
- XDJ-AZ buttons `0x43` and `0x44` start a 4-beat or 8-beat loop when idle and halve or double the active loop via `resize_loop`, clamped to `[MIN_LOOP_BEATS, 64.0]`. `0x0B` and `0x0C` reuse `resize_loop` while looping and otherwise call memory cues.
- XDJ-AZ loop LEDs drive `0x06` (`IN`) from `loop_in_marked || loop_adjust == 1` (blinking) or active looping, `0x07` (`OUT`) from `loop_adjust == 2` (blinking) or active looping, and `0x08` (`RELOOP`) from active looping. The conflicting `0x45` LED write is omitted so halving a 4-beat loop leaves `IN` lit.
- XDJ-AZ `CC 0x1E` (Vinyl Speed Adjust) emits `VinylMethod::TouchRelease` so the knob adjusts both touch stop and release recovery times.
- Practice Mode (`pe_xdjaz_set_practice_mode`, toggled from `Summit -> Practice Mode (Hide BPM & Scrolling Waveforms)` at `Cmd+Shift+P`) hides all BPM readouts across Summit views, clears BPM fields on the XDJ-AZ (`0x21`, `DataId::BpmText`, and `0x2a`/`0x3a` browse panes), and blanks XDJ-AZ moving detail waveform (`DataId::Detail` `0x2e`, count 0) and beat grid (`DataId::Grid` `0x2f`, count 0) on load (`s.az.load`), live toggle (`XdjAz::update_detail_and_grid`, tracked per deck in `ShownDeck.practice` so retries stay per deck), and incremental grid updates (`s.az.update_grid(..., &[])`), restoring detail and grid when toggled off while keeping the full-track overview (`DataId::Overview` `0x2c`) and `0x21` playhead intact (verified against virtual `sim`; physical XDJ-AZ behavior for count `0` pending live hardware confirmation).
- The right-hand Perform Controller side panel is removed. XDJ-AZ, audio output, and display telemetry live in the hidden `Controls -> Perform Telemetry...` modal (`Opt+Cmd+D`). An always-on bounded 256-entry diagnostic ring buffer (`Health::record_diag`, `DeckSnap.stutter_count`) persists XDJ-AZ session transitions, `Bn 64` deck attaches, `s.az.load`/unload/failure outcomes, notable MIDI events including emitted `CtlEvent`s (suppressing unemitted raw jog ticks), deck transport transitions, and stutter deltas to the sibling `~/Library/Logs/Summit-diag.log` file (4 MiB rotation) without polluting audio-fault lines in `Summit.log`.
- `PerformModel` routes controller `LOAD` across registered visible `PerformBrowserHook` panes (Perform, Lighting Tracks, and Lighting Shows) in MRU order, choosing the first visible pane whose selection exists in its visible rows when the frontmost pane is empty or filtered out. `BROWSE`, `NEXT`, and `BACK` operate strictly on the active hook's own rows/selection, and each hook owns its own `onAzLive` callback so only the active controller browser pushes updates to the XDJ-AZ 10.1" browse screen.
- `scripts/contract-check.sh` strips `//` comments before scanning static bans (inline cue tolerances, raw `p[o +` byte indexing in `perform/xdjaz/src/sim.rs`, and hardcoded `PAD_ON.*0x7F` in `perform/engine/src/xdjaz*.rs`), checks `PerformColors.pads` vs `SUMMIT_HOT_CUE_RGB`, supports `--root` and `--diff`/`--staged` contract-doc coupling checks (override with `[no-contract-change]`), and is self-tested by `scripts/contract-check-test.sh`.
- `perform-ports` skips CoreMIDI client recreation when `midi_io::setup_gen()` is unchanged and polls in-memory `MidiIo::is_dead()` every `2 s` to catch non-topology dead output disconnects (`ADR-0014`).
- `midi_listeners_ok()` enables a 1 s scan fallback if CoreMIDI client creation fails; `xdjaz.rs` detects `sessions` deltas, backs off failed deck loads (`1 s / 2 s / 5 s`), and avoids `.unwrap()` in `Timing::stats`; `hid_macos.rs` unregisters/unschedules before freeing `_ctx` and prefers `PrimaryUsagePage == 0xFFA0` with fallback (`ADR-0015`).

## Fitness Test
- `cargo test --offline -p perform_xdjaz`
- `cargo test --offline -p perform_engine --test formal_interleavings --test surface_matrix --test controller_hands --test controller_parity --test controller_timing --test xdjaz_virtual --test xdjaz_csv_audit`
- `scripts/contract-check.sh`
