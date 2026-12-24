# Controllers (MIDI maps, MIDI learn, rekordbox import, Pro DJ Link)

Owner: Controllers agent. The XDJ-AZ keeps its own integration (`engine/src/xdjaz*.rs`, `perform/xdjaz`): HID
session, screens and jog rings. Everything else that sends MIDI goes through the data-driven layer below.

## Pieces

| What | Where |
|---|---|
| Map format `summit.controller-map/1` | `engine/src/controller/map.rs` (types, action catalogue `ACTIONS`, validation) |
| Runner (bytes → commands, LEDs, learn, monitor) | `engine/src/controller/runner.rs`; the engine's `Inner::mapper` is a `Runner` (replaces `midi::Mapper`) |
| Built-in maps | `engine/src/controller/maps/*.json` (DJControl MIX) |
| rekordbox CSV importer | `engine/src/controller/rekordbox.rs` |
| JSON API | `engine/src/controller/api.rs` (`Engine::controller_call`), C: `pe_controller_call` (`ffi/src/controllers.rs`) |
| Pro DJ Link listener | crate `perform/prodjlink` (`perform_prodjlink`) |
| Mac UI | `mac/Sources/Summit/Controllers/` (sidebar › Controllers), Swift API `mac/Sources/PerformEngine/Controllers.swift` |
| User maps | `~/summit/data/controllers/<id>.json` (`SUMMIT_CONTROLLERS_DIR` for tests) |

## Map format

```jsonc
{
  "format": "summit.controller-map/1",
  "id": "djcontrol-mix", "name": "Hercules DJControl MIX",
  "source": "builtin",            // builtin | user | rekordbox | learned
  "ports": ["DJControl"],         // port name or case-insensitive substring
  "decks": 2,
  "routing": [0, 1],              // controller deck → Summit deck (null = unused); default identity
  "hello": ["B0 7F 7F"], "goodbye": ["B0 7F 00"],   // sent on connect / disconnect
  "options": {"vinyl_default": true, "jog_ticks_per_rev": 248, "takeover": 0.03, "pitch_takeover": 0.05,
              "led_on": 127, "led_off": 0},
  "inputs": [
    {"midi": "91 07", "deck": 0, "action": "deck.play_toggle", "label": "Play A"},
    {"midi": "B1 08", "lsb": "B1 28", "enc": "abs14", "deck": 0, "action": "deck.pitch", "label": "Pitch A"},
    {"midi": "B1 0A", "enc": "rel_twos", "deck": 0, "action": "deck.jog", "params": {"mode": "auto"}},
    {"midi": "96 00", "deck": 0, "action": "deck.hotcue", "params": {"index": 0}},
    {"midi": "90 01", "deck": 0, "action": "deck.start", "layer": "shift"}
  ],
  "outputs": [{"midi": "91 07", "deck": 0, "state": "deck.playing"}],
  "fallbacks": [{"status": "9*", "label": "note"}],   // "unmapped: <label>" in the why-log
  "unmapped": [{"function": "Slip 1", "midi": "90 40", "reason": "no Summit function for Slip (Button)"}],
  "notes": ["…"]
}
```

- `midi`: status + data1 in hex; note-off (`8n`) matches the note-on. Encodings: `button`, `abs7`, `abs14`
  (value applied on the LSB, MSB-only controllers detected), `rel_twos` (0x01/0x7F, Hercules), `rel_offset` (around
  0x40, Pioneer), `rel_sign`. `invert`, `scale`, `takeover` (default on for absolute), `press_only`, `note`.
- Shift: a binding with `action: "shift"` holds the shift state; `layer: "shift" | "normal"` bindings apply only in
  that state (`any` = always). Controllers that send a different message when shifted (Hercules, Pioneer) need no
  layers.
- Jogs: `deck.jog` with `mode` `auto` (scratch while touched in vinyl mode, else nudge), `nudge`, `scratch`, `seek`;
  deltas are scaled to the engine's 248 ticks/rev by `options.jog_ticks_per_rev`. `deck.jog_touch`, `vinyl_toggle`.
- Actions (the UI lists them from `ACTIONS`): transport, tempo (incl. `deck.pitch`, sync, master, keylock, key
  sync, key shift, tempo range), jog, cues (`deck.hotcue` set-or-play, `deck.hotcue_clear`), loops (`deck.loop`
  {beats} toggles, in/out/reloop/halve/double, beat jump, quantize), mixer (volume, EQ, filter, PFL, crossfader,
  master, headphone level/mix/mode), browser (`app.load` {deck}, `app.browse`, `app.browse_press`, `app.back`: queued
  as `CtlEvent`s and merged into `Engine::take_controller_events` / `pe_controller_events_json`), `ignore`, `none`.
- LED states: `vinyl`, `shift`, `deck.playing|at_cue|synced|pfl|keylock|loaded|master|quantize|key_sync|loop_active`,
  `deck.hotcue` {index}, `deck.loop` {beats}.

**DJControl MIX port, unchanged in behaviour:** `tests/controller_djcontrol.rs` runs the whole `midi_map.rs`
table suite against the data map, and `tests/controller_parity.rs` feeds 320 000 random messages (every status the
controller sends plus noise, running status, split packets, realtime bytes, note-offs) and random engine states
to both the old `midi::Mapper` and the `Runner`: identical commands, why-notes, LED bytes, shift and vinyl state.
(A one-word change in the JSON makes it fail.) `midi::Mapper` stays as the reference.

- Values: a light with a state such as `fx.depth`, `fx.param`, `deck.volume`, `filter.resonance`, `crossfader` sends the
  value itself (`lo`..`hi` in its `params`, default 0..127), for rings around a knob.
- Steps: `fx.kind_step`, `fx.beat_step`, `fx.channel_step` take a relative encoder, or a button with `scale` 1 / -1.
  `fx.kind_pick`, `fx.beat_pick`, `fx.channel_pick`, `fx.steps_pick`, `filter.character_pick` take a normal knob: its first
  position is only noted. `options.center_zone`: how far around the middle a knob still counts as the middle.

## Several controllers (`engine/src/controller/units.rs`)

Unit 0 is the main controller; `unit.add` puts others beside it, each with its own map, `Runner` (shift, held buttons,
soft takeover, 14-bit pairs, learn), port and lights. A knob moved on one makes the same knob on the others wait until it
passes the new value. A unit that is unplugged or switched off lets go of what it held; the rest plays on. Ports are
looked at once a second on a thread of their own. No thread holds two units' locks, and none of it runs on the audio
thread. Two units with exactly the same port name can't be told apart. The app keeps each unit's settings (preference
`perform.units`); with `units.set` every known controller that is plugged in connects by itself. Decks A to F are 0 to 5 in `routing`.

## MIDI learn and the monitor

- `learn.arm {action, deck, params?, layer?}` → the next press (buttons: note-on > 0) or move is bound and **not
  executed**. Encoding from the action kind; a CC followed by CC+0x20 becomes `abs14`; relative style
  (`rel_offset` vs `rel_twos`) from the values seen. The binding replaces what was on that control in the same
  layer (`learn.state.result.replaced`, for undo). Every change bumps `revision`; the app autosaves (a built-in
  becomes "… (mine)" on the first edit).
- `monitor {since}`: every message with the binding label, action, deck, command JSON and note (200 kept).
- Undo is the app's (`map.set_inputs` with the previous list).

## rekordbox importer

Reads `/Applications/rekordbox 7/rekordbox.app/Contents/Resources/MidiMappings/*.midi.csv` (read-only, at run
time; nothing of AlphaTheta's is checked in). Deck columns are a channel ORed into the status or a whole message;
`KnobSliderHiRes` → `abs14` with the LSB at CC+0x20; `JogRotate`/`Difference` → `rel_offset`; browse `Rotary` →
`rel_twos`; pads per channel; Indicator/LED outputs for play/cue/sync/PFL/hot cues/loaded. Everything else is
listed in `unmapped` with a reason (FX, sampler, slicer, keyboard, gain, slip …). All 69 bundled maps convert and
validate (`tests/controller_import.rs`, FLX4: 145 controls, 54 LEDs). Assumptions to check with the monitor on
real hardware: jog resolution (720 ticks/rev assumed), tempo-fader direction, beat-loop pad numbering
(`PAD5..12_BeatLoop` = ¼…32 beats), PadMode1 = hot cue on controllers with assignable pad modes.

## XDJ-AZ coordination (shared format)

The XDJ-AZ map (`xdjaz_map.rs`) keeps its hand-written logic (pad modes, session, rings). The format covers its
MIDI layout (4 decks, pads on channels 5–12, 14-bit tempo, relative jogs, the importer reads `XDJ-AZ.midi.csv`:
261 controls, 144 LEDs) if the AZ agent wants to move its plain-MIDI part to data later. The Controllers screen
lists an XDJ-AZ port as "handled by the XDJ-AZ integration" and never connects the generic runner to it. The AZ
agent's "controller check" view and this monitor show the same `{bytes, command, note}` entries.

**Virtual controller harness (XDJ-AZ agent).** The Runner is pure (`feed(bytes, &Snapshot) -> Vec<Command>`,
`led_updates`, `take_events`), so a harness drives any data map — the DJControl MIX or an imported DDJ map — by
building `Runner::with_map(map)` (or through the engine with `Engine::midi_in` and `controller_call("map.set")`)
and asserting on commands and LED bytes. The tests above already do this without hardware.

## Pro DJ Link (passive)

`perform_prodjlink`: binds UDP 50000/50001/50002 with `SO_REUSEADDR|SO_REUSEPORT` (coexists with rekordbox),
receives only — **no keep-alive, no device-number claim, nothing sent** (`tests/link.rs::listener_never_transmits`
checks the source). Parses keep-alive `06` (devices), beat `28` (BPM, pitch, beat-in-bar), CDJ-3000 absolute
position `0b` (track length, playhead), mixer on-air `03`, and CDJ status `0a` on 50002 when it arrives.

What passive listening gives, and what it doesn't:

| Data | Passive | Notes |
|---|---|---|
| Devices on the link | yes | keep-alives are broadcast |
| BPM, pitch, beat-in-bar, beat timing | yes | beat packets are broadcast, only while playing |
| Playhead + track length | CDJ-3000 only | absolute position packets |
| On air | with a DJM that broadcasts `03` | |
| Play/master/sync flags, beat counter, rekordbox id | **only if status packets reach this Mac** | players unicast `0a` to devices that announced themselves; a passive listener sees them only when rekordbox on this Mac announced, or via a mirrored switch port |
| Title/artist/grid from the player | **no** | needs dbserver (a device number 1–4) or NFS: active participation. Not done. |

Active participation that would add data (documented, **not built**): a keep-alive as a virtual CDJ (device 7+) to
receive status packets; dbserver/NFS metadata queries. Both send to the network and need the user's say-so.

**Track identity** comes from Summit's library, not the player's database: `matcher::rank` scores library tracks by
length (±1.5 s; CDJ-3000 reports whole seconds) and BPM (±0.5 %), plus a title when known; `confident` only when the
best is clearly ahead. In the app: Pro DJ Link › Find in library.

**2026 encryption risk:** AlphaTheta's 2026-08 security firmware (CDJ-3000 3.64, CDJ-3000X, RMX-IGNITE; more to
come; no downgrade) encrypts Pro DJ Link. Unknown whether beat/status stay plaintext. The listener counts packets
with the magic but a layout shorter than documented as `short` ("unreadable" in the UI) and keeps the last ones
in `rejects`, so a change is visible rather than silent. No real CDJs were available: tests use synthetic packets
built to the Deep Symmetry layouts (`packet::synth`), real sockets on loopback, and the simulated rig
(`prodjlink.start {simulate: true}`: CDJ-3000 + CDJ-2000NXS2 + DJM, no sockets).

**Lighting deck source:** `perform_prodjlink::LinkDeckSource` implements `perform_lighting::DeckSource` (contract in
perform/LIGHTING.md, "Pro DJ Link deck source"); `perform_ffi::controllers::prodjlink_deck_source()` returns one
while the listener runs.

## JSON methods (`pe_controller_call(h, method, params)`)

`actions`, `builtin`, `rekordbox.list {dir?}`, `rekordbox.import {path}`, `map.validate {map}` (no engine needed);
`state`, `map.get`, `map.set {map}`, `map.set_inputs {inputs}`, `monitor {since}`, `learn.arm {…}`, `learn.cancel`,
`connect {port, map?}`, `events`; `prodjlink.start {simulate?}`, `prodjlink.stop`, `prodjlink.state`,
`prodjlink.assign {deck, player?}`, `prodjlink.match {player, candidates, title?, artist?}`,
`prodjlink.set_match {deck, track_id?, bpm?, beat_offset?}`. Reply `{"ok": …}` / `{"error": "…"}`.

## Engine hooks (shared files, delimited)

`engine/src/lib.rs` (`pub mod controller`), `engine/src/engine.rs` (`Runner as Mapper`, `pub(crate) inner`,
`pub(crate) force_leds`, `pub(crate) midi_connection`, map hello on external connect, runner events merged into
`take_controller_events`), `engine/src/midi_io.rs` (hello/goodbye from the active map), `ffi/src/lib.rs`
(`pub mod controllers`), `ffi/Cargo.toml`, workspace `Cargo.toml` (`prodjlink`), the C header.
