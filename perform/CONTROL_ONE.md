# SoundSwitch Control One: can Summit drive it directly?

Research date: 2026-12-17. Read-only: nothing was sent to any device. The device was **not connected** during this
research, so the protocol below comes from the SoundSwitch 2.10.3 binary and its log, and still needs one live check.

> Implemented 2026-12-17 (mock-tested, not yet run on the device): `perform/lighting/src/output/control_one.rs`.
> See LIGHTING.md, "SoundSwitch Control One output".

## Verdict

**Probably yes, and simply.** Summit can drive the Control One's two DMX outputs over plain USB (libusb-style
vendor bulk transfers), with SoundSwitch not running. Nothing in the DMX path authenticates: no handshake, no key,
no crypto. The protocol is a fixed 522-byte frame per universe. The remaining unknowns are small: the exact
universe-byte values, what the "jack mode" values mean, and the first open on a live unit. One supervised session
with the device plugged in settles them.

The controls (buttons, OLED, LEDs, onboard storage) are a separate class-compliant **MIDI** port with SysEx. Summit
can ignore that port for DMX output and use it later as a controller.

## The device

- Retail specs ([Sweetwater], [B&H], [Guitar Center], [Musician's Friend]): 2 × USB-B (two computers, for back-to-back
  changeovers), **2 × DMX out (2 universes, 1024 ch)**, 2 × DMX in (merging venue lighting), USB-powered, ~37 Hz refresh.
- Standalone: it stores Autoloops exported from SoundSwitch ("Export to Control One", max 8 per bank, per the binary's
  strings) and runs with Engine DJ hardware (Engine DJ ≥ 2.0) without a computer ([B&H], [Crossfader]).
- On-device menu (strings in the binary): `DMX SETTINGS` → `DMX OUTPUT MODE` = `USB` / `THRU` / `MIXED`, per universe;
  `DMX MIRROR`; `SwitchToUSB1` / `SwitchToUSB2` select the host port.
- Firmware updates go through DFU (`libdfu.dylib`, `JLC1FirmwareUpdater`). Summit should **never** touch DFU.
- The internal codename is **JLC1**. The Micro DMX is **JLS1**.

## Evidence from this Mac

### USB / MIDI state now
`system_profiler SPUSBDataType` and `ioreg -p IOUSB` show no USB devices at all, and no inMusic VID `0x15E4`.
`SPAudioDataType` shows no Control One. **Not connected.**

### SoundSwitch's own log proves it worked on this Mac
`~/Library/Application Support/Onesixone/Soundswitch/Logs/AppLog.txt`, 2026-08-29 to 08-30:
```
[UsbDevice.cpp:131] Unable to set configuration: LIBUSB_ERROR_NO_DEVICE     (harmless; continues)
[JLS1.cpp:86] setConfig error.
[InterfaceManager.cpp:286] added interface: { manufacturer: SoundSwitch, model: CONTROL ONE, protocol: Default,
    supportUniverse: 2, assign: Universe One & Two }, typeid: N8hardware9interface4JLC1E
[MIDIManager.cpp:383] Got in device: SoundSwitch Control One
[UsbDevice.cpp:195] Unable to write usb device: LIBUSB_ERROR_PIPE / _IO / _NO_DEVICE   (4×, around unplug/switch)
```
So DMX runs over libusb on a separate USB interface, and MIDI runs through CoreMIDI. Both live side by side on
macOS, with no kext or driver install (`systemextensionsctl` shows only Tailscale).

### App bundle (`/Applications/SoundSwitch.app`, 2.10.3, read-only)
- `Frameworks/`: `libftd2xx` 1.4.24 (FTDI D2XX, which also bundles and exports **libusb**: SoundSwitch's
  `libusb_bulk_transfer` imports resolve to it), `librtmidi` (MIDI), `libdfu` (firmware), `libcrypto`/`libssl`
  (licence and network). No kext, no system extension. Entitlements: audio-input and unsigned-exec-memory only. Not sandboxed.
- The binary is not stripped (C++ symbols present). USB device registry `getRegisteredInterfaces()`, disassembled
  from the arm64 slice:

| VID:PID | Class | Device |
|---|---|---|
| `15E4:0053` | `JLS1` | SoundSwitch Micro DMX |
| `15E4:005A` | `JLS1` | Micro DMX variant / newer revision |
| **`15E4:0054`** | **`JLC1 : JLS1`** | **Control One** (model = 1, 2 universes) |
| `16D0:0BCF` | `SSV1DMX` | original SoundSwitch V1 DMX interface |
| `0403:6001` | `EnttecCompatible` | FTDI: Enttec Pro / DMXking ultraDMX / Open DMX / Eurolite |

### Protocol (from `JLS1::*`, `JLC1::*`, `UsbDevice::*`)
Open sequence (`JLS1::configure`, `JLC1::configure`):
1. `set_configuration(1)`. SoundSwitch logs an error here on macOS and carries on, so treat failure as non-fatal.
2. `claim_interface(0)`.
3. Control One only: send control packet `{(0, 1), (1, 1)}` = `setJackMode(jack 0, mode 1)` and `setJackMode(jack 1,
   mode 1)`. Mode 1 is the default SoundSwitch sets on connect, and again from the device's own menu callback
   (`OverridesManager::initJLC1Callbacks`). It most likely means "USB output", but the enum names are not in the binary.
   (The Micro DMX, model 0, instead sends `(0, 1)` and LED brightness `(1, 0xFFFF)`.)

All packets are a **bulk OUT on endpoint 0x01** (`UsbDevice::write(ep=1, …)` → `libusb_bulk_transfer`), and the
header is little-endian:

```
DMX frame (522 bytes), one per universe:
  73 54 52 74      magic "sTRt"
  01 00            type = 1 (DMX)
  02 02            payload length = 514
  UU               universe index (0 or 1 presumably: arg to toDMX512Packet)
  00               reserved
  [512 bytes]      slots 1..512

Control packet:
  73 54 52 74  02 00  LL LL (= 4·n, max 0x210)  then n × { u16 id, u16 value }
     id 0/1 on Control One = jack (DMX port) mode; id 1 on Micro = LED brightness
```
Timing: `InterfaceManager::getSafeDMXOutputPeriodInUs` returns **24 000 µs (~41.7 Hz)**, or 40 000 µs (25 Hz) when a
flag is set. `UsbDevice::getMinWriteIntervalMs` = 5 ms. `JLS1::getLatency` = 10 ms. Retail spec says 37 Hz. Summit
should send both universes every ~25 ms (40 Hz), each as its own transfer.

### Authentication
- **None in the USB DMX path.** The functions above write the frame straight out. Nothing is read back and no key is
  exchanged.
- The crypto in the binary is elsewhere: `inmusic::software_unlock` (the SoundSwitch account licence, Crypto++), and a
  **Serato** "Authorization Request with Challenge Token" in `SeratoServer` (Serato's DJ-software link, unrelated).
- `EnttecCompatible` has an "Unable to send API key" path. That is the standard, published Enttec Pro Mk2 / DMXking
  key that unlocks the second universe, not inMusic locking.
- Retailer Q&A says the Micro DMX "is designed specifically for use with SoundSwitch software" and is "not compatible
  with Lightkey" ([B&H Micro DMX]). That is a *support* statement: no third-party app implements this vendor protocol.
  The binary shows no lock.

## What Summit needs (Rust)

- **Crate:** `nusb` (pure Rust, IOKit backend on macOS, no C dependency) or `rusb` with `vendored` libusb. `hidapi`
  and `serialport` don't apply: it isn't HID or serial.
- **Driver sketch** (`ControlOneOutput: DmxOutput`):
  - Find `15E4:0054`. Open it, set configuration 1 (ignore errors), claim interface 0.
  - Send the jack-mode control packet once, then one 522-byte bulk OUT per universe every 25 ms, from a dedicated
    thread, with a ~100 ms timeout (SoundSwitch uses 0 = infinite; don't copy that).
  - On `PIPE` / `IO` / `NO_DEVICE`: mark disconnected, release, retry on hot-plug (SoundSwitch saw these on unplug
    and USB-switch).
  - Release the interface when Lighting is off, so zero resources are used and nothing is held.
- **Coexistence:** SoundSwitch must be quit, because only one process can claim the interface. The MIDI port is
  separate, so Summit can open it as a controller later (SysEx: `DeviceInquiry`, `QueryActiveUSBPort`, `DrawText`,
  `FillOLEDDisplay`, LED colours, storage read/write: all strings in `MIDIManager.cpp`). Leave storage and SysEx
  writes alone until a separate review.
- **Device-side settings the user must check:** the active USB port (1 or 2) must be the Mac's, and each universe's
  `DMX OUTPUT MODE` must be `USB` or `MIXED`, not `THRU`.
- macOS: not sandboxed, so no entitlement is needed. If the Summit Mac app is ever sandboxed, it needs
  `com.apple.security.device.usb`.

## MIDI control surface (live-lighting agent, as built 2026-12-18): input only, nothing sent

The protocol comes from the SoundSwitch app bundle, read only. The full research report is
`scratchpad/c1midi/REPORT.md`; this section summarises it.

- **Port:** "SoundSwitch Control One". `perform/ffi/src/lighting_control.rs` opens it with midir, **input only**, when
  lighting is enabled and the port exists; otherwise a mock. Everything runs in the render thread
  (`SurfaceHandler`); MIDI comes in through `MidiInlet`.

**Inputs** (channel 1):

| input | what |
|---|---|
| notes 0x00–0x1F | the 32 pads; SoundSwitch slot = (n % 4)·8 + n / 4 |
| 0x20–0x23 | bank buttons |
| 0x24–0x2C | colour pads |
| 0x2D | Full White |
| 0x2E | Blackout |
| 0x2F | UV |
| 0x30 | encoder push |
| 0x33 | Play |
| 0x34 | Shift |
| 0x35 | Back |
| 0x36 | Tap |
| 0x37 | Override scripted |
| 0x38–0x3B | Movement / Strobe / Hue / Smoke |
| 0x3C–0x3F | strip target |
| CC 0x16 | encoder (relative) |
| CC 0x19 | USB switch |
| CC 0x47 / 0x48 | knobs A / B |
| pitch bend | touch strip (14-bit) |

**Default map** (`control::control_one_default_map`, 59 bindings; MIDI learn re-binds any input; saved as
`data/lighting/controls/control-one.json`):

| input | action |
|---|---|
| pads | scene slots 1–32 |
| 0x20 | release overrides |
| 0x21 | release scene |
| 0x22 | Show mode |
| 0x23 | Mix mode |
| colour pads | latched colour override |
| Full White | hold white hit |
| Blackout | blackout |
| UV | UV |
| Play | cue-stack GO |
| Back | stack back |
| **Tap** | **Build**: tap = to the next phrase line; hold = manual, release = the drop |
| Override scripted | release scene |
| Movement | freeze (latched) |
| Strobe | strobe while held |
| Hue | drop flash |
| Smoke | fog while held (fog must be armed) |
| knob A | strobe rate |
| knob B | chase speed |
| touch strip | master |

**Feedback:**
- LEDs would be `90 <note> <RGB222 velocity 0..63>`, and the strip `E0 (mask & 0x7F) (((mask >> 7) & 7) | (b << 3))`.
- Today they go to a `NullSink` and are only logged (`control.status` `led_log`, as hex). **Nothing is sent to the
  device.**
- SysEx frame: `F0 00 01 3F 00 54 cmd lenHi lenLo payload F7`.
  - Builders in `control::sysex` (never called): inquiry 0x01, QueryActiveUSBPort 0x05, DrawText 0x08, Fill 0x0A.
  - **Never send** 0x6A / 0x6B / 0x6C (storage) or 0x79 (WriteSerialNumber).

**Supervised first test** (only after the user's OK, relayed by the coordinator; SoundSwitch quit):
1. Inputs only: connect, press every control, check `control.status` `input_log` against the table above.
2. Read-only SysEx: device inquiry (0x01), then QueryActiveUSBPort (0x05). Check the replies.
3. One visible write each, stopping at the first surprise:
   - clear the screen (0x0A);
   - one DrawText line;
   - one LED `90 24 30`;
   - one touch-strip frame.
4. Only then switch the sink from `NullSink` to the real port.

## Risks
- **Unverified details:** the universe byte values (0/1 assumed) and the meaning of jack mode 1. A live test on the
  user's rig settles both. Start with all-zero frames, then one channel at low level.
- **Firmware:** a future Control One firmware could change the protocol. Summit must never run DFU. Pin the tested
  firmware version, readable from the MIDI device-inquiry reply or the USB `bcdDevice`.
- **Terms:** the protocol was read from SoundSwitch's binary for interoperability, for personal use. The EULA likely
  forbids reverse engineering. Keep it personal and don't redistribute SoundSwitch code or binaries. Summit only
  needs the frame format above.
- **Bad frames** could flicker fixtures. They can't damage the device. No DFU or storage commands are involved.

## Fallback hardware (if the live test fails)
All plug into the same `DmxOutput` trait:

| Option | Price (approx.) | How Summit talks to it |
|---|---|---|
| **DMXking ultraDMX Micro** | ~$70–90 (not confirmed) | FTDI USB-serial, Enttec Pro protocol `0x7E 6 len… 0xE7` via `serialport` on `/dev/cu.usbserial-*`. 1 universe |
| **Enttec DMX USB Pro** | $162–190 ([Enttec], [Sweetwater Pro]) | Same Enttec Pro framing. Mk2 ($250+) adds a 2nd universe with the API key |
| **Art-Net node, e.g. Enttec ODE Mk3** | $319–342 ([Sweetwater ODE]) | ArtDMX over UDP 6454, already prototyped (`tools/play_artnet.py`). 2 universes, Ethernet, no driver |

## What the user needs to do
1. **Plug the Control One into the Mac** (either USB port, then select that port on the unit), with SoundSwitch quit.
2. Then, with the user's OK: a read-only descriptor check (`ioreg` / `system_profiler`) to confirm `15E4:0054`, the
   interface layout and endpoint 0x01, then a supervised first output test. Nothing will be sent before that OK.
3. No purchase needed unless that test fails.

## Sources
- SoundSwitch 2.10.3 binary (`/Applications/SoundSwitch.app/Contents/MacOS/SoundSwitch`, arm64 slice; `nm`, `objdump`,
  `strings`) and `~/Library/Application Support/Onesixone/Soundswitch/Logs/AppLog.txt`.
- [Sweetwater]: https://www.sweetwater.com/store/detail/ControlOneS--soundswitch-control-one-lighting-controller-interface
- [B&H]: https://www.bhphotovideo.com/c/product/1679898-REG/numark_controlone_soundswitch_control_one_professional.html
- [Guitar Center]: https://www.guitarcenter.com/SoundSwitch/Control-One-Professional-Lighting-Interface.gc
- [Musician's Friend]: https://www.musiciansfriend.com/pro-audio/soundswitch-control-one-professional-lighting-interface
- [Crossfader]: https://wearecrossfader.co.uk/blog/soundswitch-control-one/
- Control One quickstart: https://cdn.inmusicbrands.com/soundswitch/files/User%20Guide%20Control%20One.pdf (USB 1/2, DMX 1/2 OUT, DMX IN)
- [B&H Micro DMX]: https://www.bhphotovideo.com/c/product/1484135-REG/soundswitch_micro_dmx_interface.html
- [Enttec]: https://www.enttec.com/products/controls/dmx-usb-interfaces/2-universe-usb-computer-interface-dmx/
- [Sweetwater Pro]: https://www.sweetwater.com/store/detail/DMXUSBPro--enttec-dmx-usb-pro-512-ch-usb-dmx-interface
- [Sweetwater ODE]: https://www.sweetwater.com/store/detail/ODEmk3--enttec-ode-mk3-two-universe-bidirectional-dmx-ethernet-gateway
- OLA wiki, ultraDMX Micro (Enttec Pro compatible): https://wiki.openlighting.org/index.php/UltraDMX_Micro
- No public reverse-engineering, OLA or QLC+ support for the Control One or Micro DMX was found.
