# Hardware to-do: work waiting for devices (started 2026-12-18)

The XDJ-AZ was disconnected on 2026-12-18 and will be away for a couple of weeks. Everything below needs the real hardware.
Until then, agents test against the virtual controller harness (see `perform/DESIGN.md`). Tick items off here, or move
them to GitHub issues once `gh` is logged in.

## XDJ-AZ (plug in to the Mac's USB-C, no hub; SOURCE → SOFTWARE CONTROL → LOAD; rekordbox/Serato closed)

### Quick checks (about 5 min, with the user at the unit)
- [ ] **Final control check, not yet confirmed** (Summit drives the AZ itself, with 2 tracks loaded):
  1. The jog screens and the 10.1" show the right title, artwork, waveform, BPM and key per deck.
  2. Which channel fader controls deck 1 / deck 2 (checks the external-mixer audio routing).
  3. Deck 2 BEAT SYNC lines up the beats, and the SYNC light comes on.
  4. Jog-top scratch works, and side-turn pitch bend works.
  5. LOOP IN / LOOP OUT / RELOOP-EXIT.
- [ ] **10.1" waveform smoothness:** the user reported it "laggy and slow, not smooth" on 2026-12-18. A fix that matches rekordbox's update cadence is being built against the simulator; verify on the unit.
- [ ] **Jog calibration:** resolution and scratch scaling come from rekordbox's constants, not the user's turns. Verify it feels 1:1 like vinyl, both touch and side.
- [ ] **Controller check view:** press every control and confirm the mapping. Fix any that came from the CSV or logs but were never observed: browse, back, track search, search, PLAY after DECK 3/4 layer, and pad modes.
- [ ] **Decks 3/4:** layer buttons, display and audio.
- [ ] **Stems pad mode** on the AZ → Summit's stem toggles.

### Specifics from the XDJ-AZ integration agent (2026-12-18)
- [ ] **Audio pairs:** deck 1 → AZ outputs 1–2, deck 2 → 3–4 (`AZ_PAIRS` in `perform/engine/src/xdjaz.rs`). If channel
  fader 1 doesn't control deck 1, swap the pairs there. Summit's EQ/filter is bypassed in this mode (the AZ mixer does it).
- [ ] **Waveform smoothness fix to verify:** 0x21 now goes out every 8 ms like rekordbox (measured on the unit before
  unplug: 125.0 Hz, p99 jitter 1.7 ms). `State.xdjaz.state_hz` / `state_jitter_ms` show it live in the Controller check.
- [ ] **0x21 play-state flags:** rekordbox's deck block bytes 4–12 while playing (`04 00 14 00 01 b2 00 b4 80` seen
  in rbshim2.log) aren't decoded. If the unit could interpolate playback itself with a "playing" flag, capture
  rekordbox playing vs paused (`rbshim` session) and diff those bytes.
- [ ] **Pad LED colours:** pads light with 0x7F on the pad note (hot cue set). rekordbox sends colours via
  velocity; check what the unit shows, and capture rekordbox's pad LED values per mode.
- [ ] **Browse encoder, its push and BACK sent nothing** in session mode (MIDI and HID). rekordbox fills the unit's
  browser (0x2a/0x3a/0x2b data); try it while that's populated. Until then LOAD loads the app's browser selection.
- [ ] **Deck 3/4 layer:** with DECK 3 pressed, deck 3 PLAY sent nothing in the capture. Check whether the unit
  needs the 0x21 block for decks 3/4 marked loaded before it sends layer 3/4 controls on channels 2/3.
- [ ] **Jog:** 3240 MIDI ticks per revolution (rekordbox's 9720 HID counts ÷ 3), `JOG_TICKS_PER_REV` and
  `SIDE_BEND_SCALE` in `perform/engine/src/xdjaz_map.rs` if it doesn't feel 1:1.
- [ ] **Instant double (hold BEAT SYNC), slip, memory cues, needle search:** built and tested on the virtual unit
  only.
- [ ] **STEMS pads** (SHIFT + BEAT LOOP): pad 1 VOCAL, 2 INST, 3 DRUMS (rekordbox's CSV order), pad 4 MUTE/SOLO switch
  (CSV), SHIFT + pad = solo, pad 5 = all back, pad 6 = BASS (not in the CSV). LEDs stay dark until the deck's stems are
  ready. Check the pad order printed on the unit; if it differs, change `PAD_STEMS` in `perform/engine/src/xdjaz_map.rs`.
- [ ] **Decks 3/4 audio:** AZ outputs 5–6 / 7–8 for decks 3/4 (`AZ_PAIRS = [0, 2, 4, 6]`), unverified.
- [ ] **Memory cues / CALL / DELETE** (`9n 0A`/`0B`/`0C`/`0D` per the CSV) and **needle search** (`Bn 1C`+`3C`, only while
  paused) were never pressed on the unit.

### Display protocol fields still unconfirmed (see `perform/XDJAZ_DISPLAY.md`)
- [ ] Displayed BPM encoding (bytes 24/42 of 0x21) and the key-byte formula. Only F minor (0x12) has been observed; check several keys.
- [ ] Overview waveform colour roles (front vs back colour).
- [ ] Hot-cue and memory-cue entry formats with real cues (only empty slots were captured).
- [ ] 10.1" touch input (DECK INFO and waveform seek) and jog touch over HID in session mode.
- [ ] Idle-screen label still says "rekordbox". It's probably the keep-alive's `02` byte. Trying other values needs the user's OK (unknown commands). Cosmetic.

### Sound fidelity captures (see `perform/FIDELITY.md` §4, steps C1–C10 and M1–M6)
- [ ] Put the test-signal WAVs on a USB stick, change the Utility settings as listed, and record the AZ master at 44.1 kHz.
- [ ] Highest value: brake and start times at VINYL SPEED ADJ 1–5 (replaces the placeholder `AZ_VINYL_TIME_S`), backspin release, WIDE tempo resampling, loop/jump seams and the pitch-bend curve.

### USB export
- [ ] Write a test export to a **dedicated spare USB stick** (the user picks which one). Load it on the AZ in standalone (USB source): tracks, playlists, waveforms, grids, cues and MP3 grid alignment.

### Don't
- Don't update the XDJ-AZ/CDJ firmware until Pro DJ Link support has been checked against it (AlphaTheta started encrypting the link in 2026 firmware).

## SoundSwitch Control One (see `perform/CONTROL_ONE.md`)
- [ ] Supervised first DMX output. Quit SoundSwitch, plug in the Control One, select the Mac's USB port, and set both DMX OUTPUT MODEs to USB/MIXED. The first frame is wedge 1 at 10% red on DMX 2, then blackout. Confirms which universe byte is which and what jack mode means.
- [ ] Its pads, faders, LEDs and screen over MIDI as a lighting control surface (a mock is being built now).

## LED bars → pixel mode (Pixel Bars agent, 2026-12-18; see `perform/LIGHTING_PIXELS.md`)
The five OPPSK 224-LED bars can run 16 RGB cells each (53CH mode) instead of one colour (8CH, SoundSwitch's mode).
Do these on the units themselves. Summit never changes fixture settings or sends DMX for this.
- [ ] On each bar: **MENU → Addr → 53CH**, then set the start address and press **ENTER**:
  View Left **101** · View Center Left **154** · Right **207** · View Center Right **260** · Center **313** (was 268).
  The first four keep their address; only the Center bar moves. Wedges stay as they are.
- [ ] **MENU → Set → dir**: the same direction on all five bars. Note which end is cell 1.
- [ ] In Summit: Lighting › Pixel bars tab › Bars: **Pixel bars (53-ch)**. Switch back to *One colour (8-ch)* any time
  (then set the bars back to 8CH at 101/154/207/260/268 for SoundSwitch).
- [ ] Supervised check, only with the user's OK: fire *Waterfall* from the Pixel bars tab. Drops should fall from the
  top to the floor on every bar. If they rise, flip `dir` on the bars (or tell an agent to flip the cell order in the
  venue). Then check *Shockwave* (the ring starts at the Center bar) and that nothing outside the bars changed.
- [ ] Note for SoundSwitch: in 53CH its 8CH profile no longer matches. Use Summit, or set the bars back first.

## Hercules DJControl MIX / Pioneer DDJ controllers
- [ ] Verify the ported DJControl MIX map and any imported DDJ maps on real hardware once the mapping layer lands (tested on the virtual harness until then).

## Recording (added 2026-12-18)
- [ ] With the XDJ-AZ connected and the user's OK: inspect its 6 input channels, record "XDJ-AZ in 1–2" for a few minutes, and check the level and the tracklist (external-mixer mode counts any playing deck as heard).
- [ ] Physical unplug/replug of the USB/headphone output during playback: measure recovery time (simulated: about 21–23 ms).
- [ ] Check whether input recording triggers the microphone permission (Info.plist NSMicrophoneUsageDescription).
