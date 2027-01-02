# XDJ-AZ jog screens and 10.1" display from Summit

Research and proof of concept, 2026-12-17/18. The unit was connected to this Mac over USB-C in SOFTWARE CONTROL
mode. rekordbox, Serato and djay were not launched. Static analysis used only the rekordbox 7 app bundle on disk.
Nothing was sent that could write settings or firmware: no DFU, no USB control requests, no feature reports. Only HID
output reports of display data types and MIDI LED/indicator notes were sent.

Code: `perform/xdjaz` (crate `perform_xdjaz`, with protocol encoder and tests, a macOS IOHID transport, and the
`xdjaz_demo` example). Scratch tools (Swift): `/private/tmp/claude-501/s/597899920548/scratchpad/xdjaz/tool/`.

## Status in one paragraph

The protocol rekordbox uses for the AZ's screens is now known from the binary. The unit is **not a framebuffer**: it
draws its own jog-screen and 10.1" UI from structured data the host sends. That data is JPEG artwork, UTF-16 text,
3-band waveforms, cue and grid data, and a per-deck state block with times and BPM. All of it goes over one
vendor-HID interface in 1024-byte reports, and the AZ needs **no authentication handshake**. **Nothing is confirmed on
hardware yet.** In every test the unit stayed in its "USB - MIDI" software-control mode: the 10.1" header showed
"MIDI / USB - MIDI" and the jogs showed "rekordbox". In that mode it sends no HID input and ignores HID output, and it
reports the jogs over MIDI instead. The open question is what makes the unit pick its HID session instead of USB-MIDI.
See "Mode problem" below.

## USB enumeration (confirmed, local)

The unit appears as two USB devices behind its internal hub.

| Device | VID:PID | bcdDevice | Interfaces |
|---|---|---|---|
| XDJ-AZ (main) | 2B73:004B | 1.30, serial FBMP014411CC | 0: Audio Control ("XDJ-AZ MIDI"); 1: MIDI Streaming (2 bulk EPs); **2: HID "XDJ-AZ HID"** (2 interrupt EPs) |
| XDJ-AZ (audio) | 2B73:004A | 1.03 | 0: Audio Control; 1, 2: Audio Streaming. **No HID.** |

- **Audio** (004A): CoreAudio "XDJ-AZ AUDIO", 10 output channels and 6 input channels at 44.1 kHz.
- **MIDI**: one CoreMIDI port "XDJ-AZ" (source and destination).
- **HID report descriptor** (interface 2):
  `06a0ff 0901 a101 0902 a100 06a1ff 0903 0904 1580 257f 3500 45ff 7508 960001 8102 0905 0906 1580 257f 3500 45ff
  7508 960004 9102 c0 c0`
  - Vendor page 0xFFA0, usage 1.
  - **Input: 256 bytes. Output: 1024 bytes.** There are no report IDs and no feature reports.
  - ReportInterval 1 ms.
- **No USB network interface.**
- Chrome holds a plain `AppleUSBHostDeviceUserClient` on both devices. That is device enumeration only; no
  AlphaTheta web page was open.

### MIDI traffic

At connect the unit sends a state dump:
- `94 3D 7F`, `94 41 7F`
- `B4 35 7F`, `B4 41..44 40`
- `B0..B3 64 7F`

When the unit sends `B0 64 xx`, rekordbox answers with the `@Dump` SysEx below.

Jog, in USB-MIDI mode:
- Turning from the side sends `B0 21 xx` (relative: 0x41 is +1, 0x3F is −1).
- Pressing the top plate and turning sends `B0 22 xx`.
- Touch sends note `90 20`.
- A burst of CC 0x3A–0x3F on channel 1 also appeared during jog handling and is not yet mapped.

## Where the logic lives in rekordbox (local, static)

All of it is in `rekordbox.app/Contents/MacOS/rekordbox` (arm64 slice, symbols present):

| Class | Role |
|---|---|
| `djplay::HidMapXDJAZ` | Whole unit: the 0x21 control packet for 4 decks, app-name text, browser lists, small album art. Owns four `HidMapXDJAZSub`. |
| `djplay::HidMapXDJAZSub` | One per deck: song text, waveforms, cue/hot-cue/grid, large album art. |
| `ControllerDisplay2Builder::setFieldMapForXDJAZ` | Bit/byte layout of a deck block in the 0x21 packet. |
| `*2Builder`, `LargeAlbumArtBuilder`, `ThreeBand*WaveformBuilder`, … | Payload formats and fragmentation. |
| `PdjUsbHidOutputHelper`, `DeviceHid`, `MAC_HidInput` | Transport: `IOHIDDeviceSetReport(dev, Output, reportID 0, buf+1, len-1)`. This is the only HID write call in the binary. |
| `DeviceAuth` / `DeviceAuth2` | MIDI/HID challenge-response, documented publicly by swiftb0y. **XDJ-AZ is not on either supported-device list, so there is no auth.** |
| `MidiMapXDJAZ` | Registers only two SysEx messages: `@Dump` (`F0 00 40 05 00 00 04 0B 00 03 01 F7`) and `@SerialNumber` (`F0 00 40 05 00 00 04 0B 00 51 …`). It also sends play-status (`… 0x31 …`) and beat (`… 0x32 …`) SysEx. None of these switches modes. |

The SysEx header is `F0 00 40 05` (AlphaTheta), followed by the PID 0x004B spread one nibble per byte: `00 00 04 0B`.

## Output protocol (static; derived, not yet hardware-confirmed)

Every report is 1024 bytes and starts with a 6-byte header. The AZ uses rekordbox's large-packet constants
(`0x401` / `0x3FA`), set in the `HidMapXDJAZ` and `HidMapXDJAZSub` constructors. The 64-byte defaults are for older
units.

| Byte | Field |
|---|---|
| 0 | `deck << 4` (deck 1–4; 0 = whole unit) |
| 1 | data ID |
| 2–3 | fragment index, 1-based, u16 LE |
| 4–5 | fragment count, u16 LE |
| 6–1023 | up to 1018 payload bytes, zero-padded |

| ID | Sender | Payload |
|---|---|---|
| 0x21 | unit | Control/state. Bytes 2–3 are not a fragment header: byte 2 = bitmap of decks (d1 0x08, d2 0x04, d3 0x02, d4 0x01), echoing input byte 0x12. Then four 80-byte deck blocks at offsets 4, 84, 164, 244. In deck *k*, field byte *b* is at `80(k−1)+b`. |
| 0x22–0x26 | deck / unit | Song-information text, UTF-16LE, ≤256 bytes, 1 fragment. Deck 0 + 0x26 is the application name; rekordbox sends `"rekordbox"`. |
| 0x2a | unit | Browser rows (`BrowsingInformation2WithBpmAndKeyBuilder`, title row 0 + up to 11 rows 1..=11). Decoded and implemented in `protocol::browse`: 8-byte header (`[line_idx, selected\|icon, 0, bpm_tenths, bpm_lo, bpm_hi, browse_key_1_24, 0]`) + UTF-16LE text (<=254 bytes) + NUL. |
| 0x2b | unit | Browser thumbnail art (`AlbumArt2Builder`): u16 LE length + JPEG (<= 65535 bytes; `[0, 0]` clears). Implemented in `protocol::album_art`. |
| 0x2c | deck | Whole waveform (`Waveform2Builder`, 4200-byte buffer). Not decoded yet. |
| 0x2d / 0x30 | deck | Cue points / hot cues. Not decoded yet. |
| 0x2e | deck | Detailed waveform, u16 samples. Not decoded yet. |
| 0x2f | deck | Beat grid, u32 list. Not decoded yet. |
| 0x31 | deck | Beat FX. |
| **0x33** | deck | **Large album art (jog screen)**: 3-byte LE length (bits 6–7 of the 3rd byte = art type when 0/1) + JPEG, max 0x4AFDE bytes. rekordbox sends the track's own artwork JPEG unchanged, with no resize (JUCE JPEG, quality 0.85 when re-encoding). |
| **0x37** | deck | **3-band overview**: `0x80` + 1200 × 3 bytes. |
| **0x38** | deck | **3-band detailed waveform**: u32 LE column count + N × 3 bytes. |
| 0x3a | unit | Detailed browsing info (`DetailedBrowsingInformationBuilder`, `setEnabledAlbum(true)`, `setEnabledColorName(false)`). Implemented in `protocol::detailed_browse` with 9 records (`id 0..=8`: title, artist, `MM:SS` duration, `bpm*100`, key text, genre, rating `0..=5`, color ID `0..=8`, album), each `[id, 0, 0, 0]` + UTF-16LE (<=254 bytes) + NUL. Summit tags occupy the `genre` slot, and cue notes or comments occupy the `album` slot. |

Deck block fields, from `setFieldMapForXDJAZ` as (field, byte, bit, width) and the setters:

| Field | Byte | Meaning / encoding |
|---|---|---|
| 0x1b | 13, 32 bit | current time: `[minutes (bit 7 = negative), seconds, ms u16 LE]`, clamped to 99:59.999 |
| 0x1c | 17, 32 bit | total time, same encoding |
| 0x1d | 21, 16 bit | track number |
| 0x1e / 0x1f | 24 / 26, 16 bit | BPM / tempo (BCD-like digits; see `setBpm`) |
| 0x31 / 0x33 / 0x34 / 0x35 | 28 / 31 / 34 / 37 | loop in / loop out / cue / slip time |
| 0x36, 0x38, 0x39, 0x3f | 42, 44, 46, 48 | sync-slave BPM, countdown beats, original BPM |
| 0x37, 0x43, 0x44 | 56, 59, 60 | jog cue-marker time, type, colour |
| 0x46 / 0x47 | 62 / 63 | key / key shift |
| 0x21–0x30, 0x42, 0x45, 0x4b–0x4e, 0x5e | 4–12 | single-bit LED/mode flags |

## Input protocol (static; the unit has not sent any yet)

Input reports are 256 bytes, with byte 1 = 0x20.

| Bytes | Meaning |
|---|---|
| 2, bit 0x08 / 0x04 | left / right layer shows deck 3 / deck 4 |
| 0x12, bits 3..0 | decks 1–4 under host control |
| 0x16.. | left-jog block (decks 1/3) |
| 0x35.. | right-jog block (decks 2/4) |
| block +2, bit 4 | jog touch |
| block +2, bit 5 | direction |
| block +2, bit 6 | moving |
| block +0x13 | u16 LE jog counter |
| 0x11, bits 3/4 | screen buttons ("Info" / "TrackFilter" units) |

**Touch on the 10.1"**: the AZ is not a full touchscreen to the host. VirtualDJ documents only DECK INFO and the
waveform seek area as touch-active in PC mode. Those touches presumably arrive as input bits here, but that is not
mapped yet.

## Mode problem (the blocker)

- The 10.1" shows "MIDI" / "USB - MIDI" and all four decks at 0:00. SOURCE offers only CLOUD LOG IN and SOFTWARE
  CONTROL, and there is no protocol choice on the screen.
- The manual (p. 129–130) says: SOURCE → SOFTWARE CONTROL → LOAD n, "Launch the DJ software. The unit starts
  communication."
- In rekordbox, the AZ session becomes "Device Available" only after the unit spontaneously sends HID input
  (`DeviceHid::run`). rekordbox sends nothing special first: no auth, no `@Activate`, no product-info request (those
  exist only for other models).

Tests so far, with no HID input received in any of them:

1. Artwork 0x33 to decks 1/2, sent first in 64-byte fragments and then in 1018-byte fragments.
2. MIDI LoadedIndicator `9D 00/01 7F`. LOAD 1/2 LEDs went dark, so MIDI is accepted.
3. 0x21 state at 10 Hz with running clocks.
4. 0x26 app name "SUMMIT". The jogs still showed "rekordbox".
5. A silent CoreAudio stream to the AZ, at the same time as the above.
6. HID held open and polled (app name + 0x21 every 200 ms) across a USB replug. Re-opened 1.5 s after
   re-enumeration, then SOURCE → SOFTWARE CONTROL → LOAD 1/2. The header stayed "USB - MIDI", the jogs stayed
   "rekordbox", and no HID input arrived. (One all-zero 256-byte input report did arrive 0.2 s after the very first
   open, before the replug, and nothing after it.)

Remaining hypotheses, in order:

- **(a)** ~~The unit picks HID only if the host is polling the HID IN endpoint when SOFTWARE CONTROL or LOAD is
  entered.~~ Ruled out by test 6.
- **(a2)** Untested host-side triggers found in the binary, all read-only requests or display data:
  - the `@Dump` SysEx `F0 00 40 05 00 00 04 0B 00 03 01 F7`, which rekordbox sends 1 s after init and on `B0 64`;
  - the `@SerialNumber` SysEx (id 0x51);
  - play-status (0x31) and beat (0x32) SysEx.

  None of these looks like a mode switch, but rekordbox does send `@Dump` and we never have.
- **(b)** The unit recognises a specific USB-level detail of rekordbox's session that macOS IOHID does not reproduce.
- **(c)** HID mode exists only for licensed partners: rekordbox, Serato, djay and VirtualDJ (which poses as
  rekordbox).

If static analysis is exhausted, the ground truth needs a capture of rekordbox talking to the AZ. That means either:
- a Windows/Linux VM with USB passthrough and USBPcap/Wireshark (none installed here; UTM is free), or
- a hardware USB analyzer.

Either way rekordbox must run, which touches the rekordbox library, so it needs the user's explicit permission.

## Update 2026-12-18: session trigger found (confirmed)

The user ran a copy of rekordbox 7 with a logging-only interposer (`scratchpad/xdjaz/shim/shim.c`). Its log is
`scratchpad/xdjaz/rbshim.log`, and the UMP traffic decoded to MIDI 1.0 is in `rbdecoded.txt`.

- **The trigger is a MIDI SysEx keep-alive, `F0 00 40 05 00 00 04 0B 00 50 02 F7`, sent every 200 ms.** rekordbox
  sent it 485 times. The unit answers each one with a 256-byte HID input report (`00 20 c0 …`) about 50–100 ms
  later. The 10.1" header changes from "USB - MIDI" to "rekordbox".
  - This message is not in `MidiMapXDJAZ`'s SysEx table, which is why static analysis missed it.
  - CoreMIDI carries rekordbox's MIDI as UMP (MIDI 1.0 in MIDI 2.0 packets). On the wire it is ordinary SysEx.
- **Confirmed from Summit's side.** The unit's first HID input arrived 0.45 s after our first keep-alive (and 0.085 s
  in a later run).
- **The unit accepts output.** Every HID output report returns success, at about 830–880 reports/s.
- **rekordbox's startup order:**
  1. keep-alive;
  2. 0x31 play-status for decks 0–3, then `@Dump`, then `00 51 00` (serial-number request; the unit replies
     `… 51 "BFBMP014411CC"`);
  3. after about 2 s, 0x21 control packets at about 1–5 Hz;
  4. per deck: 0x22–0x25 and 0x27 text, 0x2c (5 fragments), 0x2e, 0x2f, 0x30, 0x2d, 0x33, 0x37 (4 fragments) and
     0x38, all empty because no track was loaded;
  5. 0x2a/0x3a/0x2b browser data (0x2b = 2-byte length + a 4360-byte JPEG);
  6. 0x26 "rekordbox";
  7. at quit, an empty 0x26 in a 64-byte report.
- **Not rendered yet.** Our 0x26 "SUMMIT", artwork, text and waveforms changed nothing on screen. The same is true of
  an exact replay of rekordbox's whole recorded session (1494 MIDI + 271 HID messages, original timing) with only the
  name swapped. The top-left keeps saying "rekordbox".
- **LOAD.** The LOAD buttons arrive as MIDI notes `90 51` / `91 51`. HID input byte 0x12, which rekordbox maps to
  deck flags, stayed 0. rekordbox itself ignored LOAD in that run.
- **Licence.** rekordbox showed "user authentication error". The re-signed copy can't read its keychain login, so it
  probably ran without a valid licence and never took deck control.

### Open hypotheses for rendering

1. **The app label comes from the keep-alive, not 0x26.** The `02` in `00 50 02` may be the app ID ("rekordbox"),
   and 0x26 is a secondary string. Other values of that byte are untested. Their meaning is unknown, so per the
   safety rules I haven't tried them.
2. **Deck content renders only for "loaded" decks.** We never set the 0x21 deck bitmap (byte 2) to non-zero during a
   live session: rekordbox sent 0, and our live test echoed input byte 0x12, which was 0. A forced `0x0c` plus
   artwork is the cheapest next test.
3. **Real "track loaded" packets differ from the empty ones captured.** A second capture with a track loaded on deck 1
   in the rekordbox copy would show them. Loading by dragging in rekordbox should work even without a licence; the
   HID map was active and sending in this run.

## Update 2026-12-18 (later): track display working

**Confirmed on hardware.** The user saw the result on the unit. A second rekordbox capture (`rbshim2.log`) with a
track dragged onto deck 1 showed the artwork, title and waveform on jog 1 and the 10.1". A replay of that session
with Summit's title, artist and artwork swapped in showed **Summit content on the AZ**. After loading, the 10.1"
top-left reads "WAVEFORM". That is the unit's own view name, not the app name; 0x26 has never visibly changed
anything, and the "rekordbox" label on the idle screen probably comes from the keep-alive's `02` byte.

### What "loaded" requires

On the AZ, rekordbox does **not** use 0x37/0x38 (3-band) or 0x2b for decks. A loaded deck is drawn from the
following, sent in this order. All values are in `perform/xdjaz/src/protocol.rs`, with tests built from the
logged bytes.

| ID | Payload (deck = 1..4 in byte 0 high nibble) |
|---|---|
| 0x21 | Deck block for deck k at packet offset 80(k−1). Detailed field layout below. Unloaded decks clear loop/loaded bits while still reporting deck-level controls (tempo range, tempo %, master tempo, master, sync, quantize, key sync, slip). |
| 0x22 / 0x23 / 0x24 | Title / artist / album, UTF-16LE |
| 0x25 | BPM×100 as text ("13200") |
| 0x27 | Key as text, Camelot ("4A") |
| 0x30 | Hot cues: total time (4 bytes) + 8 × 6-byte slots `[kind, color, min, sec, ms_lo, ms_hi]` (`kind`: 0 empty, 1 cue, 2 loop, 3 active loop; `color`: Pioneer pad color `0x00..=0x40`; static disassembly of rekordbox 7 `HotCuePointBuilder::setData`, pending live hardware confirmation) |
| 0x2d | Memory cues: total time (4) + `u8` count (`0..=10`, verified `CuePoint2Builder::getNextExtent` `0x10111fd60`) + 10 slots (empty slot `00 00 9e 2f 27 01`) |
| 0x33 | Artwork: 3-byte LE length + 240×240 JPEG (19 fragments for 19 KB); falls back gracefully when `> 0x4afde` bytes |
| 0x2c | Overview: `0x80` + 600 × [colour1 u16 LE RGB565, colour2 u16 LE, height1 (0–63), height2 (0–63), type (0–7)] (`Waveform2Builder::setData`) |
| 0x2f | Grid: u16 LE count (capped at `MAX_GRID_BEATS = 35_880` / `0x8c28`) + [beat-in-bar u8, time ms u24 LE] per beat |
| 0x2e | Detail: u32 LE count + u16 LE entries, 150/s, packed like PWV5 r(15–13) g(12–10) b(9–7) h(6–2); 35460 entries = 3:56.4 |
| 0x31 / 0x32 (MIDI SysEx) | `play_status_sysex` (`0x31`, 25 B, Q4.20 `rate*10000*104.8576` verified at `0x101b43a30`) and `beat_notify_sysex` (`0x32`, 36 B) |
| 0x41–0x48 | KUVO metadata (ISRC, genre, composer, lyricist, label, info, comment); not needed for the display |

Verified `lldb` corrections against rekordbox 7 arm64:
- **Time encoding** (`ControllerDisplay2Builder::setCurrentTime`, `0x10111d6b0`): negative sign bit `0x80` sits on byte 1 (seconds), clamped to `15_359_999` ms (`255:59.999`).
- **Key table** (`0x102f2191c` == `0x102ed33bc`): `0x21` byte 62 and `0x2a` byte 6 share the exact same Pioneer `1..=24` key code table.
- **`0x21` deck flags & jog cue**: `control_with_flags` echoes `0x20` byte `0x12` in wire byte 2; byte 5 carries `AUTO_CUE` (bit 2) and `JOG_TOUCH` (bit 4); bytes 56..59 carry jog cue ms; byte 60 carries jog cue color.
- **`0x2a` loaded highlight**: `BrowseLine.loaded` sets `icon=0x0f, flags=0x02`.
- **Non-blocking priority HID queue**: `XdjAz` supports `set_nonblocking_hid(true)` + `flush_hid_budget(max)` with per-`(deck, data_id)` priority ordering (`0x102ee3778`) so `0x21`/metadata/cues preempt bulk `0x2e`/`0x33` fragments.
- **Additional MIDI parity**: `9n 21` (`SlipReverse`/`Reverse` + LED), `9n 17`/`9n 19` (`@JumpDouble`/`@JumpHalf`), `9n 51` 300 ms double-click instant double, `9n 22..29` immediate priority-100 re-emit (`0x3B`/`0x1E`), CDJ paused top-jog scrub (`!touch || !vinyl`), and `BD 0n 56` / `BD 04+n 00` unload ring clear with `+48°` jog ring offset.

rekordbox resends 0x21 at about 5–50 Hz while a deck is loaded (4689 packets in about 90 s).

### `0x21` deck block layout (static disassembly, awaiting live hardware confirmation)

Each deck occupies an 80-byte block starting at packet offset `80 * (deck - 1)` (deck 1 through 4). Deck-level controls are written on every packet for both loaded and unloaded decks so stale bits from `CONTROL_TEMPLATE` on deck 1 are cleared.

| Offset | Bits / width | Field |
|---|---|---|
| 4 | bit 2 (`0x04`) | Cued (loaded only, cleared when playing or paused) |
| 4 | bit 1 (`0x02`) | Paused (loaded only, cleared when playing or cued) |
| 4 | bit 0 (`0x01`) | Slip mode armed |
| 6 | bits 6..4 | Tempo range (`1` = ±6%, `2` = ±10%, `3` = ±16%, `4` = WIDE) |
| 6 | bit 2 (`0x04`) | Master tempo (key lock) |
| 7 | bit 7 (`0x80`) | Tempo master |
| 7 | bits 5..4 | Sync mode (`0` = off, `1` = on, `2` = blink) |
| 8 | bit 3 (`0x08`) | Quantize |
| 8 | bit 2 (`0x04`) | Key sync |
| 8 | bit 0 (`0x01`) | Always set (`0x01`) |
| 9 | u8 | `0xb2` when loaded |
| 10 | bit 2 (`0x04`) | Slip currently active |
| 11 | u8 | `0x00` unloaded, `0xb4` loaded, bit 3 (`0x08`) set when loop is active |
| 12 | bit 7 (`0x80`) | Inverted loop-active bit (`1` = inactive, `0` = active) |
| 12 | bits 6..0 | `BeatLoopSetting` code (`0x00` inactive, `0x01` manual or unmatched active loop) |
| 13..17 | 4 bytes | Current time (`[min, sec \| neg<<7, ms u16 LE]`, clamped `15_359_999` ms) |
| 17..21 | 4 bytes | Total time, same encoding |
| 24..26 | 2 bytes | Effective BPM (`[int_lo, (tenths << 4) \| int_hi]`) |
| 26..28 | i16 LE | Tempo offset in signed hundredths of a percent (`+320` = `+3.20%`) |
| 28..31 | u24 LE | Loop In in ms (bit 7 of byte 30 is inverted loop-active, `0x80` when inactive) |
| 31..34 | u24 LE | Loop Out in ms (`0` when inactive) |
| 34..37 | u24 LE | Cue time in ms |
| 37..41 | 4 bytes | Slip playhead time, same encoding as current time |
| 42..44 | 2 bytes | Effective BPM (copy) |
| 44..48 | 4 bytes | `0xff` x 4 when loaded |
| 48..50 | 2 bytes | Original BPM (`[int_lo, (tenths << 4) \| int_hi]`) |
| 50 | u8 | Effective BPM hundredths in both nibbles (`(eff_h << 4) \| eff_h`) |
| 51 | u8 | Original BPM hundredths in upper nibble (`orig_h << 4`) |
| 59 | u8 | `0x01` when loaded |
| 62 | u8 | Key code (`0` unknown, F minor / 4A = `0x12`, `1 + tonic + 12 * minor`) |
| 63 | u8 | Key shift (`13 + semitones`, clamped to `-12..=12`, neutral `0x0d`) |

`BeatLoopSetting` codes in byte 12 (bits 6..0) when a loop is active use `0x03` (1/128), `0x04` (1/64), `0x05` (1/32), `0x06` (1/16), `0x07` (1/8), `0x08` (1/4), `0x09` (1/3), `0x0a` (1/2), `0x0b` (3/4), `0x0c` (1), `0x0d` (2), `0x0e` (4), `0x0f` (8), `0x10` (16), `0x11` (32), `0x12` (64), `0x13` (128), `0x14` (256), `0x15` (512), `0x17` (3/2), `0x18` (3), `0x19` (5), `0x1a` (6), `0x1b` (7), and `0x1c` (9). Unmatched or manual active loops use `0x01`.

Loaded detection checks `byte 11 & 0xb4 != 0` rather than `byte 4 & 0x04 != 0`, because byte 4 bit 2 now indicates Cued and clears while playing or paused.

### Input

LOAD 1/2 arrive as MIDI notes `90 51` / `91 51`, not HID. HID input stays `00 20 c0 …`, and byte 16 toggles
0x80 on each report. Jog touch and turn in HID mode are not mapped yet. In MIDI mode the jog sends `B0 21` (side)
and `B0 22` (top). `perform_xdjaz::protocol::parse_input` implements rekordbox's documented layout and is still
unconfirmed.

### Crate status (`perform/xdjaz`)

- `XdjAz::open()` opens HID and MIDI and starts the keep-alive.
- `load(deck, &Track)` sends everything above from Summit data: title, artist, album, BPM, key, length, a
  240×240 JPEG, 600 overview columns, 150/s detail and the grid.
- `set_position` + `send_state` drive the playhead.
- `pump()` keeps the session alive, collects input and reconnects after an unplug. On reconnect it resends the app
  name, the 10.1" browser view (`0x2a`/`0x3a`/`0x2b`), and all loaded decks.
- `midi_macos::MidiOut::send` keeps SysEx intact and splits non-SysEx LED/jog-ring streams into individual
  `MIDIPacket` entries sent one at a time (`BATCH = 1`) with a 2 ms inter-message pause (matching `XDJ-AZ.midi.csv`
  `MidiOutInterval = 2` ms). On live start, `xdjaz.rs` sends `DUMP_SYSEX`, pushes initial LEDs/rings, schedules
  a 1 s delayed relight, and clears the LED cache on `send_midi` failure so dropped updates retry.
- **Per-deck Software Control attach (`Bn 64 != 0`).** Static arm64 disassembly of rekordbox 7
  `djplay::MidiMapXDJAZ::getMidiInputData` (`0x101b42898`) shows that when a deck enters Software Control and sends
  `B0 64 7F .. B3 64 7F` (each preceded by `9n 22 7F/00` and `Bn 1E 00`), rekordbox calls
  `DeviceManager::initializeDevice("XDJ-AZ")`, which re-initializes MIDI LEDs and starts `HidMapXDJAZ` timer `0x10`
  (`1000 ms`, `0x101435708`) to re-send `0x21`, `0x26`, browser data, and `HidMapXDJAZSub::resendAllData()` for all
  4 decks. Summit flags `reinit_decks |= 1 << deck` in `xdjaz_map.rs`, clears that deck's LED/ring cache
  (including `LoadedIndicator` `9D 0d`), resends app name, flushes LEDs and rings immediately, and schedules a
  debounced 1 s relight that clears `s.shown[d]` / retry state only for non-playing decks and resets `s.shown_browser`.
- `perform-coremidi` (`midi_io::ensure_coremidi_runloop`) pumps a `CFRunLoop` before any worker calls CoreMIDI so
  hot-plugged USB MIDI devices (such as XDJ-AZ) are detected without restarting Summit.
- Measured: about 830–880 reports/s; 2 decks (about 160 reports) in 0.23 s.
- Demo: `cargo run --release -p perform_xdjaz --example xdjaz_demo -- deck1.jpg deck2.jpg 200`.

## Controller in session mode (2026-12-18, built and run on the unit)

Code: `engine/src/xdjaz_map.rs` (map, LEDs, jog ring; pure, tested), `engine/src/xdjaz.rs` (thread: session, MIDI in,
display from the engine's decks, audio routing). The engine starts it with MIDI autoconnect on (the Mac app); the
Python module turns it off.

- **Input arrives over MIDI** while the HID session is live, with the rekordbox CSV layout: deck n on channel n,
  pads 1–4 on channel 5+n, pads 5–8 on 9+n. The HID input report mirrors the buttons (bit flags at 0x16–0x22) and
  carries the jogs at 3× MIDI resolution, but MIDI alone is enough. Captured on the unit: PLAY `00`, CUE `01`,
  TRACK SEARCH fwd `04`, LOOP IN/OUT `06`/`07`, TEMPO RANGE `10`, MASTER TEMPO `11`, VINYL `12`, KEY SYNC `14`,
  DECK 3 → `15` (deck-select state), BEAT JUMP fwd/rev `16`/`18`, QUANTIZE `1A` (sent on channels 0 and 1),
  MASTER `1E`, BEAT SYNC `1F` (a tap arrives as press+release in the same ms; holding sends `47`, instant
  doubles), jog touch `20`, pad modes `22`–`25`, SLIP `2C`, SHIFT `3F`, 4/8-beat loop `43`/`44`, LOAD `51`;
  CC `00`/`20` tempo (14-bit, fader away from the DJ = 0 = slower), `21` side jog, `22` top jog (relative,
  0x40 = 0), `1E` vinyl-speed knob. Pads: hot cue `95 00`/`99 00`, beat loop `95 02`, beat jump `95 09`/`95 1C`.
- **Jog resolution**: rekordbox builds both AZ jog processors with **9720 counts per revolution**
  (`HidMapXDJAZSub::createUnit`, `#0x25f8` into `JogProcessor`/`JogValue`); the HID counter is u16 at jog block
  +0x13, sign from block+2 bit 0x20. The MIDI CCs carry exactly ⅓ of the HID counts (logged side by side), so
  **3240 MIDI ticks per revolution** = one 1.8 s platter turn (`JOG_TICKS_PER_REV`, `SIDE_BEND_SCALE` are tunable).
- **Not sent in session mode (before browser population)** (nothing on MIDI or HID): the browse encoder, its push, BACK, and deck 3/4 transport
  after DECK 3. Summit now populates `0x2a`/`0x3a`/`0x2b` from Perform's active browser list (`PerformBrowserPaneView.pushXdjAzBrowser`), which unlocks browser rendering on the 10.1" screen (hardware encoder reporting with populated browser still to be verified live).
- **Feedback**: button LEDs on the input note (0x7F on); PLAY/CUE blink when paused; SYNC, MASTER, KEY SYNC, MASTER
  TEMPO, VINYL, QUANTIZE, loop, pad-mode and pad LEDs from the engine state; `9D 0n` loaded; jog ring `BD 0n`
  (playhead) and `BD 04+n` (cue) at 1 + 72 × (t / 1.8 s mod 1), every 12 ms when changed.
- **Deck-state timing**: rekordbox sends 0x21 every **8 ms** (125 Hz; p10–p90 7.9–8.1 ms in rbshim2.log) and
  the unit scrolls the detail waveform from those positions. Summit first sent it every 50 ms from the last audio
  snapshot (positions in ~6 ms steps), which the user saw as a laggy waveform. Now: a fixed 8 ms schedule
  (`STATE_EVERY`), positions extrapolated from the snapshot's host time by the deck speed, waveforms/artwork only on
  load. Measured on the unit: 125.0 Hz, p99 deviation 1.6–1.8 ms (HID write time); virtual unit: p99 0.1 ms,
  shown-time error p99 2 ms. `State.xdjaz.state_hz` / `state_jitter_ms` show it live.
- **Display**: each deck's 0x21 block, text, artwork, overview (600 columns), detail (the engine's 150 bins/s) and
  grid are built from the engine's loaded track plus `TrackInfo` (title, artist, key, 240×240 JPEG), resent on
  every load and info change, with position, effective BPM and shifted key every 50 ms.
- **Audio**: while the session is live the output switches to "XDJ-AZ AUDIO" (10 out, 44.1 kHz), deck 1 on
  channels 1–2 and deck 2 on 3–4, pre-fader with Summit's EQ/filter bypassed (`Route::External`).
  Switches back to the default output when the unit goes away.
- **4 decks, slip, memory, needle, stems (2026-12-18, virtual unit only; HARDWARE_TODO.md):** decks 3/4 on MIDI
  channels 2/3 (pads 7+n / 11+n), display slots 3/4, audio pairs `AZ_PAIRS = [0, 2, 4, 6]` (outs 1–2 … 7–8).
  From the CSV: SEARCH `02`/`03` (±1 beat), TRACK `04`/`05`, MEMORY `0A`, CALL ◀/▶ `0B`/`0C`, DELETE `0D`, needle
  touch `36` + CC `1C`/`3C` (14-bit, paused decks only, `NEEDLE_WHILE_PLAYING`). SLIP `2C` → `slip`. Holding BEAT
  SYNC (`47`) instant-doubles from the master (else the paired deck) onto a stopped deck: the app is told through
  `take_controller_events` (`InstantDouble`) so its deck metadata follows. STEMS pads (SHIFT + BEAT LOOP; offsets
  `0D`, `0E` with SHIFT): pad 1 VOCAL, 2 INST, 3 DRUMS, 4 MUTE/SOLO switch, 5 all back, 6 BASS; SHIFT + pad solos;
  LEDs dark until the deck's stems are ready (`PAD_STEMS`). Tests: `engine/tests/xdjaz_virtual.rs`,
  `engine/tests/deck_features.rs`, `xdjaz_map` unit tests.

## Unified architecture and LED specification (2026-12-29)

Summit now routes XDJ-AZ state, display encoding, DSP safety, and LED output through single-source modules.

- `domain.rs` owns `AT_CUE_TOL_S = 0.010` (10 ms), `is_at_cue`, `eval_deck`, `master_eligibility`, `pack_deck_rules`, `TransportState`, `MasterEligibility`, and `TempoRange`.
- `GainBank`, `dsp_safety.rs`, and `output_sink.rs` centralize gain smoothing, finite-output guards, and sink formatting.
- `control_codec.rs` owns encoding and decoding of `0x21` deck blocks through `decode_control_deck`. `sim.rs` no longer uses raw `p[o +` byte indexing.
- `xdjaz_spec.rs` owns Pioneer XDJ-AZ RGB, mode, and standby velocities taken from rekordbox 7 `MidiMapXDJAZ`.
- `xdjaz_hold.rs` tracks held controls across `SHIFT`, pad mode switches, and deck layer switches (`DECK 3`).
- `xdjaz_surface.rs` defines `PhysicalLed` and checks address uniqueness through `PhysicalLed::assert_unique_addresses()`.
- FFI ABI v11 exposes `DeckSnap.{at_cue, rules_bits, master_blocker, has_last_loop}`, `Snapshot.auto_cue`, and `Command::CycleAutoCue`.

### RGB, mode, and standby velocity table (rekordbox 7 `MidiMapXDJAZ`)

| Constant | Value | Surface usage |
|---|---|---|
| `MODE_PRIMARY_ON` | `0x3B` | Active primary mode buttons `0x22..=0x25` |
| `MODE_PRIMARY_DIM` | `0x01` | Inactive primary mode buttons `0x22..=0x25` |
| `MODE_SHIFT_ON` | `0x1E` | Active shifted mode buttons `0x26..=0x29` |
| `MODE_SHIFT_OFF` | `0x00` | Inactive shifted mode buttons `0x26..=0x29` |
| `LOAD_DEFAULT` | `0x7F` | `LOAD` (`0x51`) cold-boot default |
| `UNLOADED_STANDBY` | `0x01` | Empty deck `PLAY` (`0x00`) and `CUE` (`0x01`) dim standby |
| `HOT_CUE_COLORS` | `[0x2E, 0x07, 0x1B, 0x3B, 0x13, 0x25, 0x0A, 0x20]` | Set Hot Cue pads 1 to 8 (matching `PerformColors.pads` Pink, Sky Blue, Lime, Purple, Green, Orange, Cyan, Yellow) |
| `BEAT_LOOP_ON` | `0x24` | Active Beat Loop pad |
| `BEAT_LOOP_DIM` | `0x64` | Inactive Beat Loop pad |
| `BEAT_JUMP_COLORS` | `[0x25, 0x25, 0x2A, 0x2A, 0x2A, 0x2A, 0x25, 0x25]` | Beat Jump pads 1 to 8 (`BeatJumpView::PADCOLOR_FULL`) |
| `PAD_FX_ON` | `0x34` | Active Pad FX pad |
| `PAD_FX_DIM` | `0x74` | Inactive Pad FX pad |
| `STEM_MUTED_DIM` | `0x40` | Muted stem pad when stems are ready |
| `SAMPLER_PLAYING` / `SAMPLER_LOADED` | `0x38` | Playing or loaded Sampler pad (`SamplerControlPanel::PADCOLOR_FIXED_FULL`) |
| `SAMPLER_EMPTY_DIM` | `0x78` | Empty Sampler pad dim standby (`0x38 + 0x40`) |

All pad mode registers are populated simultaneously (never zeroed on mode switches) so hardware always displays each mode's colors cleanly across mode changes.

### Surface behavior contracts

- `AT_CUE_TOL_S` is `0.010` (10 ms). At `cue + 0.005` s, `is_at_cue`, `DeckSnap.at_cue`, `PLAY`/`CUE` LEDs, and `0x21` `PlayStatus::Cued` agree on true. At `cue + 0.015` s, all four agree on false so no surface implies cue preview when pressing `CUE` sets a new cue.
- `MASTER` (`0x1E`) is allowed on a playing gridded deck or a sole stopped gridded deck. It refuses with `RefusalFlash` (double-blink over 450 ms) when stopped beside another playing gridded deck (`MasterEligibility::AnotherDeckPlaying`) or when gridless (`MasterEligibility::NoBpm`).
- Gridless `SYNC` (`0x1F`) refuses with `RefusalFlash`. It leaves `synced` false and keeps the hardware tempo fader emitting `Command::Pitch`.
- `SHIFT + JogTouch` (`0x48`) on a playing deck does not enter scratch mode and does not stop playback.
- A held Hot Cue Gate pad still emits `HotcueAction::Release` after switching to BeatLoop (`0x23`) or switching to `DECK 3`.
- `SLIP + PAUSE` stops cleanly without advancing `slip_pos` while paused.
- In `0x3a` right-hand browser detail panes, Summit tags fill the `genre` slot and cue notes or comments fill the `album` slot.
- The `INFO` button has a hardware limitation. In Software Control mode, XDJ-AZ firmware renders a fixed split-pane layout.

### Executable fitness checks

- `perform/engine/tests/surface_matrix.rs` checks LED address uniqueness, cold-boot standby, all five deck states, RGB mode and pad colors, `MASTER` refusal double-blink, 10 ms `at_cue` parity, gridless `SYNC`, `SHIFT + JogTouch`, held Hot Cue Gate releases, `SLIP + PAUSE`, and `Command::CycleAutoCue`.
- `perform/engine/tests/dsp_gates.rs` checks `GainBank`, `dsp_safety.rs`, and `output_sink.rs` DSP invariants.
- `scripts/contract-check.sh` bans inline cue tolerances (`position - .*cuePoint` and `cue_point.*0\.02`), raw `p[o +` indexing in `perform/xdjaz/src/sim.rs`, and hardcoded `PAD_ON.*0x7F` in `perform/engine/src/xdjaz*.rs`.

## Sources

- rekordbox 7 bundle (local): symbols and disassembly of the classes above, and `MidiMappings/XDJ-AZ.midi.csv`
  (`LoadedIndicator` = `9D 0n`, `JogPlayPauseIndicator` = `BD 0n`).
- swiftb0y, *CDJ HID Protocol* (https://github.com/swiftb0y/CDJHidProtocol): extended header, FNV-1a auth, vendor
  constants. It matches rekordbox's `DeviceAuth::makeHash` (FNV-1a), the PioneerDJ secret `0x680131FB`, and the
  10-byte device-ID table at file offset 0x2EC8A25.
- AlphaTheta XDJ-AZ Operating Instructions, DRI1936C, p. 129–130:
  https://downloads.support.alphatheta.com/manuals/all-in-one-dj-systems/XDJ-AZ/XDJ-AZ_DRI1936C_manual_EN.pdf
- VirtualDJ XDJ-AZ manual and forum (jog screens show cover and pad info only; partial touch):
  https://virtualdj.com/manuals/hardware/alphatheta/xdjaz/layout/browser.html,
  https://virtualdj.com/forums/262812/VirtualDJ_Technical_Support/XDJ-AZ.html
