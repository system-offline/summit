
## Wireless DMX precision (deferred 2026-12-18; research done, waiting on the user)

Report: `~/Documents/Summit Wireless DMX/REPORT.md` (local, not in git). Wedges are Rockville RockWedge LED 54W
RGBWA+UV with a built-in 2.4 GHz receiver (7 group colours); the Donner 2.4G kit is the reverse-engineered nRF24-clone
family (250 kbps, no acks/FEC, 19×28-slot packets, ~33 Hz per universe, one fixed channel). Not Bluetooth.

Software (no hardware needed; do first when resumed):
- One clock for render + Control One send (today 44 Hz render vs 40 Hz send, beating).
- Per-universe "light lead" (send early by measured link latency), in Settings.
- Wireless link model in the 3D stage: preview a show "as the link will show it"; score generation against it.
- Precision mode for generation: minimum flash length, held blackouts, strobe rates that divide the link rate; prefer
  the wedge's own strobe channel (ch 8) for fast strobes. Keep constant refresh (never send-on-change on this link).

Needs the user (ask before any of this):
- Photo/label of the transmitter that drives the wedges; does a Donner receiver follow the same transmitter/group?
- How the pixel bars connect; which Control One output feeds what; static rig? cables to wedges acceptable (~$30 fix)?
- Transmitter/router placement; Mac on 2.4 or 5 GHz; wedge behaviour when the transmitter is off.
- OK to run a camera-measured flash calibration through the Control One (never without it).
- Optional builds: ~$15 receive-only ESP32+nRF24 monitor dongle; custom transmitter on a new dev board speaking the
  Donner-style protocol (>100 Hz for the wedges' 4 packets, chosen channel). Never reflash existing devices.

## DDJ-FLX10 (Beat FX, stem FX, colour FX; added 2026-12-18 by the FX agent, not yet tried on the unit)

The map is rekordbox's own `DDJ-FLX10.midi.csv` run through Summit's importer (read-only from the rekordbox app bundle)
plus the FX fill-in in `perform/engine/src/controller/rekordbox.rs`. It is tested only with simulated MIDI
(`perform/engine/tests/fx_flx10.rs`). Nothing is ever sent to the unit except LED/indicator bytes from the map, and never
firmware or settings messages. On the real controller, check:

- **FX ON (94 47).** rekordbox's CSV has `#FX1-1On` commented out. Summit binds 94 47 as a toggle *and* 94 46
  (`DDJFXOn`, the DDJ's own on/off state) as "on while value > 0". Check which one the button sends (Controllers screen ›
  monitor). If both are sent, check they agree (the state message should win), and whether the LED needs 94 47 or 94 4D
  (`DDJFX1-1State`).
- **FX select (94 20–2D).** Is this a rotary that sends one note per position, or 14 buttons? Is the current position
  sent on connect? Summit substitutes effects it doesn't have: LOW CUT ECHO = Echo, MT DELAY = Delay,
  ENIGMA JET = Flanger, STRETCH = Vinyl Brake, SLIP ROLL = Roll, MOBIUS SAW/TRI = Helix. Ping Pong, Pitch, Noise and
  Filter have no hardware position: they are on the UI and the pads.
- **Beat ◀ ▶ (94 4A/4B), SHIFT + ◀ / ▶ (auto beat 94 66, tap 94 6B):** auto and tap are unmapped.
- **LEVEL/DEPTH (B4 02 / B4 22, 14-bit):** direction, MSB/LSB order, and soft takeover after the UI moves it.
- **Channel select (94 10–14 = CH1–4, MASTER; 94 15/16 = MIC/SAMPLER, unmapped).** Is the lever position sent on connect?
- **FX PART SELECT (96 1B/1C/1D):** VOCAL, DRUMS, INST toggle stem parts (INST = bass + inst). Check that their LEDs
  (same notes) follow Summit, and how they behave with MASTER selected (Summit ignores the part on the master bus).
- **SOUND COLOR FX buttons (96 00–05: SPACE, D-ECHO, CRUSH, PITCH, NOISE, FILTER; +SHIFT 96 08–0D):** the type is global;
  pressing the lit one turns colour FX off. Check the LEDs (96 00–05). The 96 10–15 "state" notes are commented out in
  rekordbox's file and ignored.
- **CFX knobs (B6 17–1A, 14-bit):** drive Summit's colour FX (not the deck filter) on this controller. Check the centre
  detent lands inside Summit's ±2 % dead zone.
- **Pads, PAD FX1 mode (9n 10–1F on channels 7/9/11/13) and PAD FX2 (9n 50–5F):** Summit banks (see `PAD_FX1`/`PAD_FX2`
  in rekordbox.rs); the effect plays while the pad is held. Check note-off vs note-on-0 on release and the pad LEDs
  (lit while the pad's effect plays). Pages 9–16 need the PAGE buttons, which rekordbox's map handles in the controller.
- **Stems pads (KEYBOARD mode, 9n 40–4F):** pads 1–4 mute vocal/drums/bass/inst, 5–8 stem FX while held (echo vocal,
  roll drums, reverb vocal, trans drums), 9–12 solo, 13 all back. Check this is acceptable in place of KEYBOARD.
- **ACTIVE PART buttons (9n 0D/0E/0F per deck):** stem mute toggles (INST = bass + inst), LEDs lit while the part plays.
  SHIFT + part (instant doubles, 96 24–2F) is unmapped. PART ISOLATOR (EQ knobs as part levels) is unmapped.
- **Jog displays and jog ring LEDs:** HID only (perform/PIONEER.md); nothing about FX is shown there yet.
- **Beat FX on the FLX10 itself:** does the DDJ run any FX in hardware when driven by Summit (it shouldn't: rekordbox does
  them in software)? Listen for doubled effects.
- **Build (DDJ-FLX10: 96 08–0B, 94 43, COLOR knobs; DDJ-FLX4: 96 00, 96 08, 94 43 / 95 43, CFX knobs; XDJ-AZ: SHIFT + pads
  1–4 in PAD FX, note offset 08):** only tried with made-up messages. FLX10: does SHIFT + a SOUND COLOR FX button send 96 08–0B
  while Summit drives it, and does the light on 96 00–03 follow? FLX4: does the SMART CFX light follow 96 00? AZ: rekordbox's
  file leaves SHIFT + pads 1–4 without a function; check that the unit sends them, and what it sends when SHIFT comes up first.

## XDJ-AZ MIDI audit (offline against rekordbox CSVs)

Both bundled CSVs (`XDJ-AZ.midi.csv` and `XDJ-AZ MIDI.midi.csv`) are identical except line 1 (`@file`). Wired in
`perform/engine/src/xdjaz_map.rs` and verified offline in `perform/engine/tests/xdjaz_csv_audit.rs`:

- Browser encoder (`B0 4F`), waveform zoom (`B0 60`), Browse Press (`90 33`/`90 61`), Back (`90 32`), Area (`90 5F`),
  and unsupported Tag/Related/TrackFilter buttons (`90 30`/`90 62`/`90 31`/`90 5D`) on channel 0 (with channel 4 fallbacks)
  using two's complement rotary decoding (`0x01 = +1`, `0x7F = -1`).
- `AutoCue` toggle (`9n 34`), `Load` double-click instant double (`9n 51` within 0.5 s) plus `9n 51` LOAD LED.
- `CtlEvent::PadMode` emitted on pad mode buttons (`9n 22..29`), PAD FX1/FX2 bank and page switches (`99+d 08/1B/2E/41`),
  and active PAD FX pad + bank LEDs.
- Beat Jump and Key Shift `Parameter1Left` / `Parameter1Right` shift pads (`99+d 30/43` and `99+d 36/49`).
- Mixer CCs (`B4 0B` crossfader, `B4 11..14` channel faders with soft takeover, `B4 41..44` crossfader assign A/Thru/B).

Check on the real XDJ-AZ:
- Do browser encoder/buttons arrive on channel 0 or channel 4 in HID session mode, and does rotary polarity match `0x01`/`0x7F`?
- Does `9n 51` illuminate the LOAD button alongside `9D 0n`, and does `9n 34` send on AutoCue press?
- Do PAD FX bank/page shift notes (`08/1B/2E/41`), active PAD FX pad LEDs (`04..07`), and `Parameter1` shift pads (`30/43/36/49`) match the unit?
- Do `B4 0B` / `B4 11..14` / `B4 41..44` arrive continuously in session mode without disturbing external-mixer audio?
- Verify deck 3/4 button and pad routing on channels 2/3, 7/8, 11/12.
