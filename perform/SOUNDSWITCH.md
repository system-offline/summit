# SoundSwitch lighting in Perform: research notes

Status: research only (2026-12-17). Nothing in `~/summit` changed apart from this file. Every decode ran on copies in the
session scratchpad. SoundSwitch's own files were read and never written. Scratch tools and evidence are in
`/private/tmp/claude-501/s/597899920548/scratchpad/soundswitch/`, which gets cleared on reboot. Copy the `tools/`
folder out if you want to keep it.

## TL;DR

- **The native route works.** SoundSwitch per-track scripts (`.ssfile`) are an unencrypted little-endian binary format.
  Each fixture gets its own timeline, and those timelines are already baked to **absolute track time in milliseconds**:
  intensity keyframes plus colour clips that fade from one colour to another. This held for both tracks decoded.
- **Proof of concept:** a 150-line Python player decoded "Good Time" (Owl City and Carly Rae Jepsen) and sent it as
  Art-Net to LightViz on localhost at about 38 Hz. It followed a fake playhead through a play, a seek and a 6% tempo change.
  1325 of the 1389 frames LightViz received were byte-identical to a frame the player sent.
- **Recommendation:** Perform reads the SoundSwitch project read-only and renders DMX in Rust. It finds a track's script
  by the `SOUNDSWITCH_ID` that SoundSwitch already writes into the audio file's tags, and sends Art-Net. SoundSwitch
  stays the authoring tool. Fallback: drive SoundSwitch over OS2L as if Perform were VirtualDJ. OS2L does carry track
  identity, but SoundSwitch has to be switched to VirtualDJ mode in its GUI, and that could not be done from here.
- **Not yet verified:** whether the native render is pixel-exact against SoundSwitch's own output. That needs SoundSwitch
  playing the same track while its Art-Net is captured, which takes one GUI action from you (see Questions).

## What's installed and where the data is

| Item | Location / value |
|---|---|
| App | `/Applications/SoundSwitch.app` 2.10.3 (Qt, by ArKaos/inMusic). 2.11 (Sept 2026) adds rekordbox and PRO DJ LINK Bridge |
| Prefs | `~/Library/Preferences/com.soundswitch.SoundSwitch.plist`: `SoundSwitchPath` = active project, `EnableArtNet=1`, `EnableLocalArtNet=1`, `AutomateAllVenues=1`, Serato library path set |
| Log | `~/Library/Application Support/Onesixone/Soundswitch/Logs/AppLog.txt` |
| Projects | `~/Music/SoundSwitch/*.ssproj/` (folders). Active: `grant-sarah-2027 export.ssproj` (784 `.ssfile`, 656 `.ssa`). Others: `home export` (523), `MAIN export` (404), `default` (136), `MAIN [IMPORTED…]` (32) |
| LightViz | Your own previz app: `~/Documents/lightviz` (Node bridge `server/index.js`: Art-Net in on UDP 6454, WebSocket out on 7777) plus a browser client. Its `SOUNDSWITCH.md` documents the SoundSwitch to LightViz setup |

Files in a project folder:

| File | Format | Content |
|---|---|---|
| `.ssproj` | JSON | project GUID + version 2.10.3 |
| `{GUID}.ssfile` | binary, magic `AA AA 09 55`, v3, plain | **per-track script**: one file per scripted track, GUID = the track's SoundSwitch ID |
| `{GUID}.ssa` | binary, entropy 7.97 bits/byte (encrypted or compressed) | track analysis (beatgrid, waveform). Not needed for playback, see below |
| `SoundSwitchTrackMap.bin` | same container | GUID → title, artist, absolute file path (UTF-16 strings) |
| `SoundSwitchVenues.bin` (+ `.backup`) | same container | venues (`MAIN`, `home`), embedded fixture profiles, patch (universe/address), fixture instances (id → name), positions, static looks |
| `SoundSwitchAutoLoops.bin`, `…Ex.bin` | same container | autoloop banks: `Bank 1: Dynamic`, `2: Upbeat`, `3: Smooth`, `4: Random`, entries "Dynamic Autoloop N"… |
| `SSAutoLoopN.ssfile` | same as track scripts | user-edited autoloops (2 in this project). Stock autoloops ship inside the app |
| `recordable/*.dat`, `automation_presets/` | binary | live-recorded / automation data |

SoundSwitch also writes the track GUID into the audio file: an ID3 `TXXX:SOUNDSWITCH_ID` tag, or the MP4 atom
`----:com.soundswitch.soundswitch:soundswitch_id`. Its OS2L client asks VirtualDJ for `get_text '%SOUNDSWITCH_ID'`.

**Side effect to know about:** just launching SoundSwitch makes it rewrite `SoundSwitchTrackMap.bin` and two `recordable/*.dat`
files. That's the app's own housekeeping, and it happened at 22:39 and 22:45 when it was launched for this research. No tool here
wrote to SoundSwitch files.

## Scripted tracks and how they map to Summit

The scripts were matched against a read-only copy of `summit.db`, using `match.py` and `tagcheck.py` in the scratchpad:

- TrackMap has **673** distinct tracks. **672** map to a Summit track: 659 by exact path, 13 by filename. 1 did not match.
- **525** of them have a `.ssfile` in the active project. The other entries are analysed but unscripted, so they get autoloops.
- In **516** files, the file's own `SOUNDSWITCH_ID` tag equals the TrackMap GUID. 9 more have a script but no matching tag.
  For those, the TrackMap path is the fallback key.
- Examples: `DC471288-…` = "Good Time (Original Mix)", Summit `0524ab2ce9404baa`, 126 BPM, 207 s.
  `55A1E20F-…` = "Hello (Quick Hit Clean)", Summit `55d4e5e24a074a22`.

So Perform can find a track's script without any new tagging: read the file's `SOUNDSWITCH_ID` tag (or path through the
TrackMap), then open `{GUID}.ssfile`.

## Native route: the format

### Container
Every `.bin` and `.ssfile` starts with `AA AA 09 55`, then u32 version = 3, then two u32 lengths. After that comes a
Qt-style serialisation: little-endian u32 counts, strings as `u32 char-count (including NUL)` followed by UTF-16LE, GUIDs as 16
raw bytes (`uuid bytes_le`). Nothing is compressed or encrypted except `.ssa`.

### Venue and patch (`SoundSwitchVenues.bin`), partly decoded (`tools/venue.py` → `venue.json`)

> Update (2026-12-17): decoded further in Rust, `lighting/src/soundswitch/venues.rs`. All 15 MAIN patches are
> found, the bars' profile is **8 ch** (not 53), and 268 is a real address. See LIGHTING.md, "Lighting engine (as built)".
- Fixture **instances** have stable ids. `MAIN`: Rockwedge LED 54W RGBWA+UV 1–10 = ids **1246–1255**, 224LED bars =
  **1400–1404**. `home`: Rockwedge 1–5 = **3–7**, bars = **14–17**, plus a Rockville "Gobo & Derby".
- **Patch** records sit after "Fixture N", each holding a profile GUID, a flag, the universe and a 0-based address:
  - Rockwedges (profile `7d92622c…`, 10 ch): universe 1, addresses 1, 11, 21, 31, 41, …
  - Bars (profile `0cceb7c0…`, 53 ch: dimmer + 16×RGB + effects): universe 0, addresses 101, 154, 207, 260.
  These line up with LightViz's `rockwedge_10ch` and `oppskbar_53ch` profiles.
  The heuristic still misses two `MAIN` records and gives one odd address (268), and the instance-to-patch link is inferred
  from order. Profiles (channel lists such as Intensity, Red, Green, Blue, White, Amber, UV, Strobe, Function, Function
  Speed, plus cells and modes) are embedded and readable as strings, but their binary layout isn't decoded yet.
- **Positions** (pan/tilt presets: Stage Left/Right/Center, DJ Booth, Disco Ball, Up, Down, Crossed Over, Dance Floor
  Centre…) have GUIDs that scripts reference.

### Per-track script (`.ssfile`), core decoded (`tools/ssfile.py`)
The header holds a table of 12 (position GUID → local index) pairs. Then comes **one block per fixture instance, for
every venue** (because `AutomateAllVenues=1`, SoundSwitch bakes the show for each venue):

```
u32 fixture_id, 4, 1, 1, 0
u32 n; n × {u32 type(=2), u32 t_ms, u32 t2_ms, u32 value (0..0xFFFFFFFF → 0..1), u8 flag}   ← intensity keyframes
… u32 m; m × {u32 1, u32 1, u32 start_ms, u32 end_ms}                                        ← intensity clip ranges
… u32 k; k × {u32 1, u32 2, u32 1, u32 start_ms, u32 end_ms, u8[8] colourA, u8[8] colourB}    ← colour clips
     colour = R,G,B,A?,W,Amber,UV,pad, faded A→B across the clip
… position-GUID table again, then movement/other clips {…, start, end, f64, f64} (e.g. 65.0, 65.0), not decoded
```

Classes named in the binary say what else can appear: `SSAttrClipData`, `SSClrTrackClipData`, `SSEffectTrackClipData`,
`SSStrobeTrackClipData`, `SSPositionTrackClipData`, `SSAttributesCueTrackClipData`, `AutoLoopTrack`. The first two are
decoded. Strobe, position/movement, gobo, effect and attribute-cue clips are not yet.

### Decoded examples
**Good Time (Original Mix)**, `{DC471288-4CE4-49F9-8BB2-DA8092BCA68A}.ssfile`, 246 KB, 24 fixture blocks:
- Rockwedges: 170 intensity keys from 30.6 s to 183.0 s, at levels 0 / 0.15 / 0.31 / 0.9 / 1.0.
  Steps are encoded as pairs of keys 1 ms apart. Colour: 129–205 clips per fixture.
- Colour clips: median length **464 ms**, about one beat at 126 BPM (476 ms). They alternate orange `(255,52,0)` and green
  `(0,255,52)`, with lavender `(214,204,255)` sections and per-fixture offsets that make a chase.
- Bars: 71–114 intensity keys from 53.5 s, about 200 colour clips each.
- One extra 670-key curve (fixture id 2, the gobo/derby in `home`) covers the whole track.

**Hello (Quick Hit Clean)**, `{55A1E20F-…}.ssfile`: same structure. Rockwedges have 59–77 keys and 27–54 colour clips over
15–90 s. Bars have 129–147 keys over 30–90 s.

**Autoloop** `SSAutoLoop1.ssfile`: same format, but only a few `home` fixtures over a window of about 6 s (31.2–37.8 s),
with 18 keys each. Autoloops are short timelines that the player loops and time-stretches to the deck tempo.

### What this means for the effect engine
SoundSwitch **bakes** beat-relative patterns into absolute milliseconds when you author or analyse a track. Even its
"pattern" output, like a colour chase on each beat, sits in the file as explicit per-fixture clips. A native player
**does not need** the beatgrid (`.ssa`) or SoundSwitch's generators for scripted tracks:

| Piece | Needed? | Effort |
|---|---|---|
| Intensity curves (linear between keys) | yes | trivial, done in the PoC |
| Colour clips (A→B fade, RGBWAUV) and mapping to each profile's channels | yes | small. Needs the profile decoder, or hand-mapped profiles for your 3 fixture types |
| Strobe clips → strobe channel value/rate | yes | small, layout still to decode |
| Position/movement clips (presets + shapes, the f64 params) | only for movers (your gobo/derby) | medium |
| Gobo/effect/attribute-cue clips | per fixture, raw DMX values | small to medium |
| Autoloops for unscripted tracks | yes | medium: same decoder plus loop and time-stretch to BPM and beat phase. Stock autoloops live inside the app, so ship your own (export the ones you like as `SSAutoLoopN.ssfile`) |
| Static looks, master intensity, fader mixing between two decks (HTP/crossfade of two rendered frames) | yes | small; Perform decides the mix policy |
| SoundSwitch's generators (auto-scripting, colour sequences such as `ColourSeq_Prime`) | **no**, the output is already baked into the files | none |

Rendering budget: 2 universes × 512 bytes at 44 Hz is trivial. Binary-search the keys at the deck's latency-compensated
position (`position` already matches what you hear). Then mix the two decks and send one UDP packet per universe.

## DMX output hardware

- `system_profiler SPUSBDataType`: **no USB devices at all** (only bus entries). No SoundSwitch Micro DMX, no Enttec, no
  `/dev/cu.usbserial*`.
- Network: the only Art-Net node seen was LightViz itself, in the bridge log. No ArtPoll was broadcast on the LAN
  (local-only rule), so nodes that stay silent until polled would not have shown.
- **SoundSwitch Micro DMX Interface:** retailers and inMusic describe it as for SoundSwitch software only, and there are
  reports that it doesn't work with Lightkey. It looks locked, so don't plan on it for Perform.
- **Open options:**
  - **Art-Net** (UDP 6454): SoundSwitch's own choice, and LightViz takes it.
  - **sACN/E1.31** (UDP 5568 multicast): SoundSwitch does *not* support it, judging by the binary strings.
  - **Enttec DMX USB Pro**, or a compatible such as DMXking ultraDMX Micro (SoundSwitch's `EnttecCompatible` driver names it).
    Serial framing `0x7E 6 len… 0xE7`, documented and easy from Rust. Also usable from Android over USB-OTG.
  - **Enttec Open DMX** (raw FTDI, host does the timing): avoid on Android.
- **LightViz takes Art-Net** (any universe, replies to ArtPoll), so it was the test target. It does not take sACN.

## Proof of concept (native)

`tools/play_artnet.py native/goodtime.json home poc/native_sent.jsonl`:
- Inputs: the decoded "Good Time" script and the `home` venue patch (Rockwedges u1 @1/11/21/31/41, bars u0 @101/154/207/260).
- Output: rendered DMX, sent as ArtDMX to `127.0.0.1:6454`.
- Fake playhead: play from 60 s → seek to 120 s at +8 s → rate 1.06 at +14 s → stop at +20 s.
- Capture: `tools/capture.cjs` recorded what the LightViz bridge forwarded on `ws://localhost:7777` to `poc/native_capture.jsonl`.

Results:
- Send rate **38.3 Hz**. Python sleep jitter; aim for 44 Hz in Rust.
- **1325 / 1389 received frames byte-identical** to a sent frame. The rest are frames from the moment the playhead seeked.
- Visible behaviour: colour on wedge 1 at 60 s is a 464 ms beat chase, orange-green fade to lavender. Sample:
  `pos=60.14 RGB=(203,255,1)` → `60.16 RGB=(214,206,244)`. Bars fade green. After the seek, intensity drops to 0 at about 122 s,
  as the script says. Logs: `poc/native_play.log`, `poc/native_capture.log`.
- **No screen capture:** this agent had no computer-use or screen permission. Evidence is the DMX bytes LightViz received,
  not a picture. Open LightViz's client to see it.
- **No ground truth yet:** SoundSwitch only plays when driven by a DJ app or played in its editor, and both need its GUI.

## Route B: drive SoundSwitch (fallback)

From the 2.10.3 binary (`Controllers/` sources named in its strings) and inMusic's compatibility table:

| Route | In SoundSwitch 2.10.3? | Track identity (needed for scripts)? | Notes |
|---|---|---|---|
| **OS2L (VirtualDJ mode)** | yes (`VDJOS2LController`, `OS2LServer`, Bonjour `_os2l._tcp`) | **yes**: SoundSwitch subscribes to `deck N get_text '%SOUNDSWITCH_ID'`, `get_filepath`, `get_time elapsed absolute`, `get_beatpos`, `get_bpm`, `play`, `level`, crossfader | Simple JSON over TCP; Perform pretends to be VirtualDJ. Client written: `poc/os2l-deck.mjs`. **Tried:** SoundSwitch was listening on TCP 49904/41401 but sent no `subscribe`, because it was sitting on its mode-selection screen. Needs you to pick VirtualDJ once |
| StagelinQ / Engine (`EnginePrimeNet/air`: Directory, StateMap, BeatInfo services) | yes | yes (StateMap track path, FileTransfer) | Open-source decoders exist (chrisle/StageLinq, icedream/go-stagelinq), but *emulating a player* that SoundSwitch accepts is undocumented. Much more work than OS2L |
| Serato (`SeratoDJPacketReceiver`, OSC listener) | yes | yes | private protocol; emulating it is impractical |
| Pro DJ Link / rekordbox | **no in 2.10.3**; 2.11 adds it via the rekordbox Lighting extension and PRO DJ LINK Bridge | yes (through rekordbox) | Emulating CDJs plus dbserver well enough is heavy (see Deep-Symmetry beat-link) and needs a rekordbox Creative/Professional subscription |
| Ableton Link | yes | **no**, tempo and phase only | autoloops and static looks only; scripted tracks ✗ (per inMusic) |
| MIDI clock / BPM detection (mic) | yes | **no** | autoloops only |
| SDK | none public | n/a | |

Route B keeps two apps running and depends on SoundSwitch's licence and mode. Its one advantage is fidelity: every effect
type, profile and future SoundSwitch feature, for free.

## Recommended design for Perform

1. **`perform/lighting` crate** (pure Rust, no audio-thread work). It:
   - parses the SoundSwitch container, `SoundSwitchVenues.bin` (venues, profiles, patch) and `.ssfile` (per-fixture timelines);
   - finds a script by the file's `SOUNDSWITCH_ID` tag, falling back to the TrackMap path;
   - runs as read-only: it opens the project the prefs' `SoundSwitchPath` names, and never writes.
2. **Renderer thread at 44 Hz.** Each tick it:
   - takes a snapshot of both decks (position, rate, playing, fader levels, crossfader, beat phase) from the existing triple buffer;
   - renders each deck's frame: a scripted track at its position, otherwise an autoloop looped to BPM and beat phase;
   - mixes them (crossfade or HTP on intensity, colour from the louder deck, like SoundSwitch's "fader mixing");
   - applies a master dimmer and blackout, then outputs.
   All of this is out of the audio callback.
3. **Outputs:** Art-Net unicast or broadcast first (it covers LightViz and any Art-Net node). Then Enttec-USB-Pro-compatible
   serial: on the Mac through IOKit/serial, on Android through `UsbManager` + OTG bulk transfer.
4. **FFI/UI (UI-first rule):**
   - a Lighting panel in the Mac app and on Android: venue picker, output target (Art-Net IP / USB), status ("scripted",
     "autoloop", "no script"), live fixture preview, blackout and master;
   - a library badge for "has SoundSwitch script".
5. **JM21 / Android:** the parser and renderer are the same Rust, behind JNI. The script data has to travel with the
   library: export a compact pre-decoded bundle (per track: fixture timelines in ms plus the venue patch, a few KB to
   200 KB each) when you sync to the JM21. Output from the JM21 is Art-Net over Wi-Fi to a node, or a USB-Pro dongle on
   OTG (power and hub permitting).
6. **Validation:** a test harness that replays a track through SoundSwitch (OS2L or the editor) and through Perform, then
   compares LightViz captures frame by frame.

## Risks

- **Format changes:** the format is undocumented and reverse-engineered from 2.10.3. A SoundSwitch update (2.11+) could
  change field layouts. Mitigations: version check in the header (`v3`, `.ssproj` version), golden-file tests from your
  projects, and the pre-decoded bundle so playback doesn't depend on SoundSwitch's internal format at gig time.
  Decode gaps today: strobe, movement, gobo and effect clips; profile channel layouts; reliable patch decoding.
- **Venue duplication:** scripts hold every venue's fixtures. Perform must pick one venue, and a fixture added later
  only gets data after SoundSwitch re-automates the track.
- **Terms/licence:** reading your own project files for interoperability is low risk, but the SoundSwitch EULA likely
  forbids reverse engineering. Keep it personal use, and don't redistribute SoundSwitch's stock autoloops or profiles.
  Route B needs an active SoundSwitch licence. Route A needs SoundSwitch only for authoring.
- **Timing offsets:** scripts are in ms against SoundSwitch's decoder. MP3 encoder-delay differences (≈26–50 ms)
  between decoders could shift the show slightly. Check on a few MP3s versus AIFFs.
- **Unscripted tracks:** the stock autoloops are inside the app binary. Perform needs your own exported autoloops or its
  own simple generators.

## Questions for the user

1. **DMX interface:** none is connected. Do you own a SoundSwitch Micro DMX? It's probably locked to SoundSwitch.
   Would you buy an Enttec DMX USB Pro / DMXking ultraDMX Micro, or an Art-Net node? An Art-Net node works for Mac and JM21 alike.
2. **Fixtures/venue:** which venue is real, `MAIN` (10 Rockwedges + 5 bars) or `home` (5 + 4 + gobo/derby)? Can you
   confirm the DMX addresses (wedges u1 @1,11,21…; bars u0 @101,154,207,260)? Do the movers or gobo matter?
3. **Ground truth:** may I (or you) open SoundSwitch, choose **VirtualDJ** mode once and enable Art-Net localhost? Then
   the OS2L PoC can play "Good Time" through SoundSwitch while LightViz captures it, and we compare against the native renderer.
4. Are you planning to upgrade to SoundSwitch 2.11? Format drift is the main risk; staying on 2.10.3 avoids it.
5. Autoloops for unscripted tracks: export your favourites from SoundSwitch, or have Perform generate simple ones?
