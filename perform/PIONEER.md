# Pioneer / AlphaTheta in Summit

Research notes, 2026-12-17. This covers five things: the XDJ-AZ as a controller and sound card for Summit, other Pioneer
controllers, following CDJs over Pro DJ Link, exporting USBs for CDJs, and what is installed on this Mac. Nothing was
sent to any device, and rekordbox was not launched. Facts marked **local** come from this Mac (the rekordbox 7 bundle
and the CoreMIDI device cache). Everything else has a source, listed at the end.

## Verdicts

| Topic | Verdict | One line |
|---|---|---|
| XDJ-AZ as a MIDI controller (Software Control mode) | **works** | Class-compliant USB MIDI on macOS, no driver and no handshake. rekordbox ships the message map. |
| XDJ-AZ as Summit's sound card | **works, with an engine change** | The mixer is in hardware, so Summit has to send each deck to its own stereo pair ("external mixer" mode) at 44.1 kHz. |
| XDJ-AZ jog ring and pad LEDs | **works** | Plain MIDI out. Jog ring position is CC 0–3 on channel 14, values 1–72. |
| XDJ-AZ jog displays and the 10.1" screen | **blocked for now, possible with effort later** | Uses a vendor HID path that is undocumented. Serato and djay drive it, so it can be done, but it needs USB captures. |
| Other Pioneer DDJ controllers | **works (MIDI); HID extras are blocked** | rekordbox's 69 CSV maps share one format, so a single CSV importer covers them. |
| Following CDJs/XDJs over Pro DJ Link | **works with effort** | UDP protocol, well documented. Risk: firmware from 2026 encrypts Pro DJ Link, and the XDJ-AZ exposes only 2 of its 4 decks. |
| Summit appearing on the link as a player or media server | **works with effort; not recommended now** | `prolink` (Rust) serves media to CDJs, but only on old NXS firmware. Outside the export-only scope. |
| Export: `export.pdb` (Device Library) | **works with effort** | Use `rekordbox-pdb` (MIT) or `rbox` (GPL). CDJ-3000 and older players need this format. |
| Export: OneLibrary `exportLibrary.db` (XDJ-AZ, CDJ-3000X, Opus Quad) | **works with effort** | The XDJ-AZ reads **only** OneLibrary. It is a SQLCipher database; `rbox` can create one. ANLZ files come from Summit's own analysis. |

---

## 1. XDJ-AZ as a controller for Summit

### What is on this Mac (local)

- CoreMIDI has seen an XDJ-AZ before. `~/Library/Preferences/ByHost/com.apple.MIDI.*.plist` has a device named
  `XDJ-AZ`, manufacturer `AlphaTheta Corporation`, driver **`com.apple.AppleMIDIUSBDriver`** (Apple's class-compliant
  driver), USB VID:PID **`2B73:004B`**, one entity `XDJ-AZ` with one source and one destination, and `offline = 1`. It
  is not plugged in now: `system_profiler SPUSBDataType` shows no Pioneer or AlphaTheta device.
- rekordbox 7 ships Mac drivers in `/Applications/rekordbox 7/drivers/` for older units (DDJ-1000/800/RB/RR/RZ/RZX/SZ/
  FLX10/REV5/REV7, XDJ-RX/RX2/RX3/XZ, many DJMs), **but none for the XDJ-AZ**. That matches Serato and VirtualDJ:
  the XDJ-AZ is class-compliant on macOS and needs a driver only on Windows. `/Library/Audio/MIDI Drivers` and
  `/Library/Extensions` are empty, and `/Library/Audio/Plug-Ins/HAL` does not exist.
- `rekordbox.app/Contents/Resources/MidiMappings/` has `XDJ-AZ.midi.csv` and `XDJ-AZ MIDI.midi.csv`. They are
  identical apart from the device name; the second name is probably the Windows-driver port name. These files are
  rekordbox's own message map.
- The rekordbox binary has the classes `MidiMapXDJAZ`, **`HidMapXDJAZ`** and **`HidMapXDJAZSub`**, plus
  `ControllerJogDisplay*`, `…JogDisplayArtWorkComponent`, `…JogDisplayRingColorComponent` and
  `ImageOnJogDisplay`. So rekordbox runs the XDJ-AZ over **MIDI plus a vendor HID interface (two HID maps)**. The
  jog-wheel entries in the CSV are commented out (`#JogScratch …`), which suggests rekordbox reads the jogs over HID.
  In plain MIDI mode the same messages are still sent (VirtualDJ, Serato and djay all use MIDI).

### USB personality

- Port: rear USB-C. On the unit: **SOURCE → SOFTWARE CONTROL**, then press **LOAD 1, LOAD 2** (and LOAD 3, LOAD 4
  for four decks) to hand each deck to the computer (VirtualDJ manual). Serato needs firmware **1.10 or later**.
- **MIDI**: class-compliant, one port named `XDJ-AZ`, and it shows up in `midir` like the DJControl MIX. **No
  authentication handshake for MIDI**: VirtualDJ, Serato, djay and Traktor users all drive it. "Hardware unlock" is a
  licence check inside rekordbox and Serato, not a lock on the device.
- **HID**: present (rekordbox has HID maps), protocol undocumented. Only needed for jog-display and screen content.
- **Audio**: class-compliant USB audio, sample rate **44.1 kHz fixed** (spec sheets), 24-bit converters (32-bit DAC on
  master). The **mixer is hardware**: VirtualDJ says "all mixer and effects operations … are performed via the
  device hardware", and djay supports the AZ in "External Mixer Mode only". The computer sends one stereo pair per deck
  (4 pairs for 4 decks, so most likely 8 output channels). The unit returns a **record loopback** of the master mix,
  mics included. The exact channel count must be read from Audio MIDI Setup once the unit is plugged in.

### Message map (from rekordbox's `XDJ-AZ.midi.csv`, local)

CSV columns: `name, function, type, input, deck1..deck4, output, deck1..deck4, option, comment`. The `input` field is
`status byte + data1` in hex. The deck columns are the **MIDI channel (0-based) ORed into the status low nibble**;
`ActivePartMuteSolo` confirms this with explicit `9546…9846`. An empty deck column means the value is literal.

| Control | Message (deck 1; decks 2–4 = channels 1–3) | Notes |
|---|---|---|
| Play/Pause, Cue | `90 00`, `90 01` | LED out on the same note |
| Sync, Master, Key Sync, Master Tempo, Tempo Reset | `90 1F`, `90 1E`, `90 14`, `90 11`, `90 13` | `Sync` blinks (`Blink=600`) |
| Tempo slider | CC `B0 00` 14-bit (`KnobSliderHiRes`; LSB at CC+0x20 by Pioneer convention) | |
| Jog turn / touch / search | CC `B0 22` (scratch & bend), `B0 21` (wheel bend), `B0 29` (search); touch note `90 20`, shift-touch `90 48` | Relative; check the encoding and resolution with a monitor |
| Needle search | CC `B0 1C` (`Max=16383`, 14-bit), touch `90 36` | |
| Loop in/out/reloop, 4-beat loop | `90 06`, `90 07`, `90 08`, `90 45` | |
| Beat jump fwd/rev (+shift) | `90 16/17`, `90 18/19` | |
| Slip, Vinyl, Quantize, Load | `90 2C`, `90 12`, `90 1A`, `90 51` | |
| Track prev/next, search fwd/rev | `90 05/04`, `90 03/02` | |
| Shift | `90 3F` | |
| Pad mode buttons | `90 22` hot cue, `90 23` beat loop, `90 24` pad FX, `90 25` beat jump; +shift `26/27/28/29` (keyboard, stems, key shift, sampler) | |
| **Pads 1–4** | channel **5–8** (deck 1–4): pad *n* hot cue = `95 (0x13·(n-1))`, delete `+1`, sampler `+0x11` | e.g. pad 1 `95 00`, pad 2 `95 13`, pad 3 `95 26`, pad 4 `95 39` |
| **Pads 5–8** | channel **9–12**, same layout | pad 5 `99 00` … |
| Channel faders | CC `B4 11`, `B4 12`, `B4 13`, `B4 14` | Hardware mixer reports position, which Summit can use for on-air status and lighting |
| Crossfader, crossfader assign | CC `B4 0B`; assign `B4 41–44` (A `00` / thru `40` / B `7F`) | |
| Browse encoder, press, back | CC `B4 4F` (relative), shift `B4 60`; press `94 33`, back `94 32` | Global controls use channel 4 |
| **Jog ring: play position** | **out** CC `BD 00–03` (channel 14, one CC per deck), value **1–72** | 72 ring segments. rekordbox refreshes every 12 ms (`JogIndicatorInterval`) |
| **Jog ring: cue position** | **out** CC `BD 04–07`, value 1–72 | |
| Deck "loaded" indicator | **out** `9D 00–03` | |
| MIDI out pacing | `MidiOutInterval=2` (ms) | Throttle LED traffic |

EQ, trim, color FX and headphone controls are not in rekordbox's CSV, because the hardware does them. VirtualDJ shows
the mixer moving in its GUI, so the unit probably reports them too. Confirm with a MIDI monitor. AlphaTheta also
publishes `xdj-az_midi_message_list_e1.pdf`, but its old pioneerdj.com URL now redirects to a support site that
returned 403 to automated fetches. Download it in a browser to fill these gaps.

### What Summit needs (Rust)

1. **Controller map**: add an `XdjAz` map beside the DJControl MIX map in `perform/engine/src/midi.rs`. Detect it by
   port name `XDJ-AZ` (and `XDJ-AZ MIDI`). Handle 4 decks by channel, 14-bit pairs, and relative jogs. Better still:
   write one **rekordbox-CSV importer** (see §2) and generate this map from the CSV in the user's own rekordbox
   install. Keep a checked-in Summit map as the reviewed source of truth, and don't copy AlphaTheta's file into the repo.
2. **LED feedback**: reuse the existing `midi_out` queue. Send jog-ring position (`BD 0d v`, v = 1 + floor(71 ×
   phase-in-bar or track fraction)) at no more than 1 per 12 ms per deck. Also send pad LEDs, play/cue/sync LEDs and
   the loaded indicator. Do a full refresh when the device connects.
3. **External-mixer output mode** (the biggest change). Today `output.rs` opens `default_output_device()` and mixes
   master + cue internally. With the XDJ-AZ, Summit must:
   - open the device named `XDJ-AZ` by name, at 44.1 kHz, with all of its output channels;
   - write **deck *n* (post key-lock, pre-fader, no Summit EQ, filter or crossfader) to pair *n***, and skip Summit's
     master/cue mixer, since headphone cue is the hardware CUE buttons;
   - use the incoming hardware fader CCs only for state (on-air, lighting intensity, UI), not for gain.
   `cpal 0.18` handles an N-channel interleaved stream; the change is device selection and a per-deck routing table.
   The same mode works for DJMs and any 4-channel interface.
4. **Lighting**: when the AZ is Summit's controller, Summit *is* the player, so the lighting engine gets exact track
   identity, position and beat for all 4 decks. That is more than Pro DJ Link gives from the AZ in standalone mode (2
   of 4 decks). This is the main reason to use the AZ in Software Control mode with Summit.

### Jog displays and main screen (blocked for now)

Serato shows artwork and progress on the jog displays and a waveform UI on the 10.1" touchscreen. djay shows 4
waveforms on the screen (one user reported the screen stopping mid-set). Both drive the unit over a non-MIDI channel,
most likely the vendor HID interfaces that rekordbox calls `HidMapXDJAZ`/`HidMapXDJAZSub`, perhaps with a bulk image
endpoint. No public documentation exists, and no Mixxx mapping for the XDJ-AZ exists. Getting there needs:

- a USB descriptor dump once the unit is plugged in (interfaces, HID report descriptors, endpoint sizes);
- USB captures of rekordbox or Serato driving the screens. On Apple Silicon this needs a Windows machine with USBPcap
  or a hardware USB analyser, because macOS has no USB capture;
- the `hidapi` crate (2.6, macOS IOHIDManager backend) to send reports.

Leave this until last. The deck screens can show the AZ's own UI in the meantime.

---

## 2. Other Pioneer controllers (DDJ series)

- **Generic approach: a rekordbox CSV importer.** rekordbox ships **69** `*.midi.csv` maps (local:
  `…/Resources/MidiMappings/`). They cover DDJ-200/400/800/1000, FLX2/4/6/10, GRV6, REV5/7, RB/RR/RX/RZ/RZX/SZ,
  SB/SB2/SR/SX/SX2/SP1/WeGO*, XP1/2, XDJ-AERO/R1/RX/RX2/RX3/RR/XZ/AN/AZ, OPUS-QUAD, OMNIS-DUO and the DJM-S/V/A9/TOUR1
  mixers. All use the same columns (function name, type `Button`/`Pad`/`KnobSlider`/`KnobSliderHiRes`/`JogRotate`/
  `JogTouch`/`Rotary`/`Indicator`/`JogIndicator`, input, per-deck channel, output, options such as `Fast`, `Min/Max`,
  `Blink`). One parser plus a table from rekordbox function names (`PlayPause`, `Cue`, `PAD1.HotCue.Call`,
  `TempoSlider`, `EQHigh`, …) to Summit `Command`s gives a first-pass map for every Pioneer controller. Read the
  CSVs from the user's own rekordbox install at runtime (or check in hand-reviewed maps). Don't redistribute
  AlphaTheta's files.
- Pioneer conventions seen across the CSVs: deck *n* on MIDI channel *n−1*; global and mixer controls on a high
  channel (`B6`, `B4`); 14-bit controls with LSB at CC+0x20; jogs as relative CCs (`B0 21/22/23/29`) with a touch note;
  pads on separate channels per deck. Shift sends a different note rather than a modifier, so no shift state is
  needed in the parser.
- **Drivers:** controllers with a `_M_` dmg in `rekordbox 7/drivers` (DDJ-1000, 800, FLX10, REV5, REV7, RB, RR, RZ,
  RZX, SZ, XDJ-RX/RX2/RX3/XZ) need AlphaTheta's Mac audio driver for their sound card; their MIDI is usually
  class-compliant. Newer ones (FLX4, FLX2, 400, 200, GRV6, the XDJ-AZ) are fully class-compliant.
- **HID-only features**: jog displays on DDJ-1000, FLX10 and REV7 (rekordbox `HidMap…Sub` classes) are blocked for
  the same reason as the AZ screens.
- **Mixxx** has GPL mappings for several DDJs (400, FLX4, SB2/3, SX, SR …). They are useful for checking the LED
  sysex and keep-alive quirks some units need.

---

## 3. Pro DJ Link: following CDJs/XDJs

### Protocol (Deep Symmetry "DJ Link Ecosystem Analysis")

- Every packet starts with the magic `51 73 70 74 31 57 6d 4a 4f 4c` ("Qspt1WmJOL"). Byte `0x0a` is the type, and
  its meaning depends on the port.
- **UDP 50000**: device-number claim (types `00/02/04`) and **keep-alive `06`** (54 bytes: name before `0x20`, device
  number at `0x24`, then MAC and IP; peer count at `0x31`). CDJs send about every 2.0 s, mixers about every 1.5 s.
- **UDP 50001 (broadcast)**: **beat `28`**: device `0x21`; ms to next beat/2nd beat/next bar at `0x24/0x28/0x2c`;
  pitch `0x54–57` (`0x00100000` = 0 %); BPM×100 at `0x5a–5b`; **beat-in-bar** at `0x5c`. Also on-air `03`,
  master handoff `26/27`, sync `2a`, and on CDJ-3000 **absolute position `0b`** (track length, playhead ms, pitch,
  effective BPM×10, about every 30 ms).
- **UDP 50002 (unicast to announced peers)**: **CDJ status `0a`**: device `0x21`; track source player `0x28`; slot
  `0x29` (`03` USB, `02` SD, `04` rekordbox, `07` USB 2 on the XDJ-AZ); track type `0x2a`; **rekordbox id
  `0x2c–2f`**; play mode `0x7b`; **flags `0x89`** (bit 6 play, 5 master, 4 sync, 3 on-air); pitch `0x8c`; BPM×100
  `0x92`; **beat counter `0xa0–a3`**; beat-in-bar `0xa6`. Packet length varies by model (0x200 on CDJ-3000). Mixer
  status `29` carries the master BPM and beat.
- **Metadata**: dbserver (TCP 12523 → query port; needs a device number 1–4) or **NFSv2** to download the player's
  `export.pdb` and ANLZ files (works from any device number).

### What Summit can do

| Level | What it gives Summit | What Summit has to do |
|---|---|---|
| Passive | Tempo, beat and bar phase, pitch from every player | Listen on 50001 only and transmit nothing. Safe beside a live rig. |
| Announce as a virtual CDJ (device 7+) | Loaded track (player, slot, rekordbox id), play/on-air/master flags, beat counter | Send a keep-alive on 50000 every ~1.5 s with the real MAC/IP, and listen on 50002 |
| Metadata | Title/artist, beat grid, phrase analysis (PSSI) for lighting | NFS-fetch `export.pdb` + ANLZ (`.DAT/.EXT/.2EX`) from the player and parse them (`rekordbox-pdb`, `rekordcrate`, `rbox`) |
| Track matching | Summit's own lighting show for the track the CDJ plays | Match the CDJ track to the Summit library by path, size, duration and title; then Summit's analysis and generated show drive the lights, with the CDJ beat as the clock |

### Device notes and risks

- **XDJ-AZ standalone**: "full Pro DJ Link implementation, although only 2 of its 4 decks are exposed to the network"
  (Deep Symmetry). It does not broadcast media-slot packets. beat-link has not finished XDJ-AZ support; its README says
  it "may investigate" it in the version 8 series.
- **XDJ-XZ** shows its internal Pro DJ Link on a USB virtual Ethernet interface, so passive monitoring works over the
  USB cable alone. Whether the **XDJ-AZ** does the same is unknown. Check `networksetup -listallhardwareports` with the
  unit plugged in.
- **Opus Quad** is not a standard link: device ids 9–12 / 1, 2, 33; status streams after a `0x11` request; it uses
  rekordbox-lighting style requests (`0x55` phrase, `0x56` binary).
- **Encryption (largest risk).** On 2026-08-08 AlphaTheta disclosed a Pro DJ Link vulnerability: someone on the
  network could read the data on the players' USB/SD media. The fix **encrypts Pro DJ Link communications**. Firmware
  is out for **CDJ-3000 (3.64, 2026-12-10), CDJ-3000X and RMX-IGNITE**, with more models "coming soon". **It cannot
  be downgraded.** CDJ-2000NXS2, CDJ-900NXS, XDJ-1000MK2 and XDJ-700 will not be updated. Updated players show an
  "Unencrypted connection" prompt when an un-updated device joins. Nobody has published what still works for
  third-party software, beat-link included. Status and beat packets may still be plaintext and only the file server
  (NFS/dbserver) encrypted, but that is unconfirmed. **Design for it**: passive beat sync first, metadata as a bonus,
  and track matching against Summit's own library rather than reading the player's database.
- beat-link (Java, EPL-2.0) and rekordbox compete for ports on the same machine. Summit must not run its listener
  while rekordbox's link is active on the same interface (or must use `SO_REUSEADDR`/`SO_REUSEPORT` for passive
  broadcast reception).
- SoundSwitch 2.11 does this through AlphaTheta's **PRO DJ LINK Bridge** app and the rekordbox Lighting extension (see
  `SOUNDSWITCH.md`). That is the same data, delivered through rekordbox.

### Can Summit appear on the link?

Yes, technically: the `prolink` crate (Rust, GPL-3.0, 2026-10) can **serve** a local rekordbox USB or a folder of
files to CDJs as if it were another player, which needs `sudo` for portmapper UDP/111. It is tested only against
CDJ-2000NXS on firmware 1.44 and will almost certainly break on encrypted firmware. It doesn't fit Summit's
"rekordbox is an export target only" scope, so **don't build it**. The useful outbound role is a keep-alive so that
players send status.

---

## 4. Exporting to CDJ USBs

### Formats

| Format | Files on the stick | Read by | Notes |
|---|---|---|---|
| Device Library | `PIONEER/rekordbox/export.pdb` (+ `exportExt.pdb` for My Tags), `PIONEER/USBANLZ/Pxxx/xxxxxxxx/ANLZ0000.DAT/.EXT/.2EX`, `PIONEER/Artwork/…` | CDJ-2000NXS2, CDJ-3000, XDJ-XZ/RX3, older | DeviceSQL pages, reverse-engineered (Deep Symmetry, Henry Betts) |
| **OneLibrary** (Device Library Plus) | `PIONEER/rekordbox/exportLibrary.db` (**SQLCipher-encrypted SQLite**) + the same ANLZ files | **XDJ-AZ (OneLibrary only)**, CDJ-3000X, OPUS-QUAD, OMNIS-DUO, XDJ-AN, CDJ-1500X | AlphaTheta publishes no spec. rekordbox ≥ 7.2.11 writes both formats; djay, VirtualDJ and (soon) Traktor write OneLibrary |

The XDJ-AZ needs the OneLibrary format. CDJ-3000s at a club need `export.pdb`. **Write both**, as rekordbox does.

### Libraries

| Crate | Licence | Does | Fit |
|---|---|---|---|
| **`rbox` 0.3.2** (dylanljones, 2026-11) | GPL-3.0 | Read, update and **create** OneLibrary, Device Library `.pdb` (`rbox-devlib`), ANLZ, MySetting, XML; SQLCipher via vendored OpenSSL | The only Rust OneLibrary writer. It handles the export key itself. Early-stage; it cannot generate analysis from audio. |
| **`rekordbox-pdb` 0.1.0** (fragmede, 2026-07) | MIT | Read and **write** `export.pdb`/`exportExt.pdb`, no dependencies, byte-identical with its Python twin | Good for the Device Library side. Its editor works on an existing pdb, so check that it can start from an empty template |
| `rekordcrate` 0.3.0 + unreleased main | MPL-2.0 | Parses pdb, ANLZ, settings and XML; main branch adds pdb page/row writing, `DeviceExport`, ANLZ path hashing | A useful reader to verify Summit's output; writing is not released |
| `prolink-rekordbox` 0.5 | GPL-3.0 | Readers for pdb, ANLZ, settings | Reader only |
| crate-digger (Java/Kaitai), pyrekordbox (Python) | EPL / MIT | Format references | Specs, not dependencies |
| `kimtore/rex` | — | Experimental pdb writer ("don't use on a live gig") | Reference only |

GPL note: Summit is a personal app that is not distributed, so linking GPL crates (`rbox`, `prolink`) is fine. If
Summit is ever distributed, its source would have to be released under GPL, or the OneLibrary writer rewritten from
the format notes.

### What Summit writes

- From the Summit database: tracks (path relative to the stick root, title, artist, album, genre, key, BPM×100,
  duration, bitrate, sample rate, file size), playlists and folders, and My Tags from Summit's tag taxonomy (never star
  rating or colour; see memory).
- ANLZ, generated from Summit's own analysis: `PQTZ` beat grid (beat number, tempo×100, ms per beat), `PCOB`/`PCO2`
  hot and memory cues, `PWAV`/`PWV2` preview waveforms, `PWV3`/`PWV5` (colour) detail waveforms, `PWV6/PWV7` 3-band
  (CDJ-3000), `PSSI` phrase structure (which also feeds lighting on CDJ rigs). The path is
  `USBANLZ/P{hash}/…`, where the hash is the rekordbox path hash (implemented in rekordcrate and rbox).
- Copy the audio files as well, and keep an export manifest so re-exports only add what changed.
- Verify by reading the stick back with rekordcrate or rbox. Then the user tests it on the XDJ-AZ, and on a CDJ-3000
  if one is available.

---

## 5. This Mac, read-only (2026-12-17)

- USB now: Live Port, SoundSwitch Control One, User Port. **No Pioneer or AlphaTheta device is connected.**
- CoreMIDI cache: `XDJ-AZ` (AlphaTheta, Apple USB MIDI driver, VID:PID 2B73:004B, offline), `SoundSwitch Control One`
  (offline), Ableton Push 2, IAC, Network.
- Installed apps: rekordbox 7, Serato DJ Pro, SoundSwitch. Mixxx, Traktor and VirtualDJ are not installed.
- No third-party MIDI or audio drivers or kexts. rekordbox's driver dmgs sit unopened in `/Applications/rekordbox
  7/drivers` (none for the XDJ-AZ). There is also `CDJXDJ_Aggregator_110.zip`, AlphaTheta's helper that combines
  several CDJ/XDJ USB sound cards into one aggregate device.

---

## Build order

1. **XDJ-AZ MIDI map + monitor pass.** Plug in the unit and capture every control with the existing `midi.recent`
   view. Then write the `XdjAz` map (4 decks, pads on channels 5–12, 14-bit tempo and needle, relative jogs) and LED
   feedback (play/cue/sync/pads, jog ring `BD 00–07`, loaded `9D 0n`). Unit-test the mapping with recorded bytes, as
   the DJControl MIX map is tested.
2. **External-mixer audio mode.** Pick the output device by name, at 44.1 kHz, with deck *n* → pair *n*, and turn off
   the internal mix and cue. Hardware fader CCs feed on-air state. Render-to-WAV tests for the routing.
3. **Lighting from Summit's own decks through the AZ.** This needs no new protocol; it is the main payoff.
4. **USB export.** OneLibrary via `rbox`, plus `export.pdb` via `rekordbox-pdb` or `rbox-devlib`, plus ANLZ from
   Summit's analysis. Test on the XDJ-AZ in standalone mode.
5. **rekordbox CSV importer** for other DDJ/XDJ units (a first-pass map from the user's rekordbox install, refined
   with MIDI learn).
6. **Pro DJ Link listener.** Passive beat/phase first (UDP 50001), then keep-alive and status (50002) with track
   matching to the Summit library. Test on whatever CDJs are available, and recheck the encryption status first.
7. **Research spike (optional): XDJ-AZ HID.** Descriptor dump, then captures of Serato or rekordbox, then jog-display
   artwork and the main screen via `hidapi`. Only if the AZ's own screens turn out to be a real limitation.

Not planned: Summit serving media on the link; HID jog-display support for DDJs.

Rule check (`CLAUDE.md`): none of this touches rekordbox's library. The CSV maps live in the read-only app bundle
under `/Applications`, not in `master.db`, `~/Library/Pioneer` or `~/Library/Application Support/Pioneer`. USB export
writes only to the stick, from Summit's own database. Summit never reads or writes rekordbox's library
(rbguard went with the Python helper on 2026-12-18).

## Recommended crates

`midir` 0.11 (already used), `cpal` 0.18 (already used; add device selection and multichannel routing), `hidapi` 2.6
(only for step 7), `std::net::UdpSocket`/`socket2` for Pro DJ Link (the protocol is small; keep `prolink-proto` and
`prodjlink-rs` (MIT) as references), `rbox` (OneLibrary + ANLZ), `rekordbox-pdb` (MIT pdb writer), and `rekordcrate`
(verification reader).

## What the user must do

1. Plug the XDJ-AZ into the Mac's USB-C directly, not through a hub (djay users found hubs made faders unreliable).
   Power it on, then **SOURCE → SOFTWARE CONTROL** and **LOAD 1–4**. Make sure the firmware is ≥ 1.10.
2. Leave rekordbox and Serato closed while Summit owns the unit.
3. Then read-only checks: `system_profiler SPUSBDataType` (interfaces), `ioreg -p IOUSB -l` (HID interfaces), Audio
   MIDI Setup (output and input channel count, 44.1 kHz), `networksetup -listallhardwareports` (does a USB Ethernet
   interface appear?).
4. Download `xdj-az_midi_message_list_e1.pdf` and `xdj-az_hardwarediagram_rekordbox_e1.pdf` in a browser (they
   block automated fetches) and put them in `perform/` or a scratch folder for the mapping pass.
5. Before updating any CDJ or XDJ firmware, remember that the 2026 Pro DJ Link encryption update cannot be rolled
   back, and nobody yet knows whether third-party link listeners survive it. This does not affect USB MIDI or audio
   control of the AZ.

## Sources

- Local: `/Applications/rekordbox 7/rekordbox.app/Contents/Resources/MidiMappings/XDJ-AZ.midi.csv` (and 68 others);
  `strings` of `rekordbox.app/Contents/MacOS/rekordbox`; `/Applications/rekordbox 7/drivers/`;
  `~/Library/Preferences/ByHost/com.apple.MIDI.*.plist`.
- AlphaTheta XDJ-AZ MIDI message list (URL blocks automated fetch):
  https://www.pioneerdj.com/-/media/pioneerdj/software-info/system/xdj-az/xdj-az_midi_message_list_e1.pdf
- Serato, XDJ-AZ support (class-compliant on macOS, firmware 1.10, Serato DJ Pro 3.2.4+):
  https://support.serato.com/hc/en-us/articles/11432163206415 and https://serato.com/dj/hardware/alphatheta-xdj-az
- VirtualDJ XDJ-AZ manual: installation (no Mac driver, Software Control + LOAD steps), mixer (hardware), master
  (record loopback): https://virtualdj.com/manuals/hardware/alphatheta/xdjaz/installation.html,
  https://virtualdj.com/manuals/hardware/alphatheta/xdjaz/layout/mixer.html,
  https://virtualdj.com/manuals/hardware/alphatheta/xdjaz/layout/master.html
- djay XDJ-AZ thread (screens driven, External Mixer Mode only, hub issue):
  https://community.algoriddim.com/t/alphatheta-xdj-az-official-support/31344?page=5
- XDJ-AZ specs (44.1 kHz, converters, 4 decks of software control): https://www.bhphotovideo.com/c/product/1852923-REG/alphatheta_xdj_az_professional_4_channel_all_in_one.html,
  https://alphatheta.com/en/product/all-in-one-dj-system/xdj-az/
- Deep Symmetry DJ Link analysis (packets, beats, status, startup, XDJ-AZ 2-of-4 decks, XDJ-XZ USB network):
  https://djl-analysis.deepsymmetry.org/djl-analysis/packets.html, …/beats.html, …/vcdj.html, …/startup.html
- beat-link (supported hardware, VirtualCdj, Opus Quad): https://github.com/Deep-Symmetry/beat-link and
  https://github.com/Deep-Symmetry/beat-link/releases
- Opus Quad protocol notes: https://github.com/kyleawayan/opus-quad-pro-dj-link-analysis
- Pro DJ Link vulnerability notices: https://alphatheta.com/en/information/important-notice-security-vulnerability-in-pro-dj-link/,
  https://alphatheta.com/en/information/important-notice-update-security-vulnerability-in-pro-dj-link/,
  https://alphatheta.com/en/information/important-notice-second-update-on-our-response-to-the-pro-dj-link-vulnerability/
- Third-party impact discussion (unverified, single source): https://github.com/nonspacial/beat-link-trigger-Nonspaced/issues/17
- OneLibrary: https://alphatheta.com/en/onelibrary/,
  https://alphatheta.com/en/information/important-notice-for-customers-using-usb-devices-with-our-dj-equipment/,
  https://www.digitaldjtips.com/onelibrary/
- Crates: https://github.com/dylanljones/rbox, https://github.com/fragmede/rekordbox-pdb-rs,
  https://github.com/Holzhaus/rekordcrate (CHANGELOG), https://github.com/usr-ein/prolink,
  https://crates.io/crates/prodjlink-rs, https://crates.io/crates/hidapi, https://github.com/kimtore/rex,
  https://github.com/henrybetts/Rekordbox-Decoding
