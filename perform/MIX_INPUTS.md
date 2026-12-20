# Mix inputs for lighting: what each setup can tell us

The lighting mix (which deck leads the look, how two tracks blend, what layer decks add) needs to know, per deck:
is it playing and where, and how much of it reaches the room (channel fader, EQ low/mid/high, filter, stem gains,
crossfader). This note says where those signals come from in each setup the user might play on, and what to support.
The yardstick they feed is `lighting/tests/mixeval` (`cargo run --release -p perform_lighting --example mix_eval`).

Short version: **when Summit is the mixer, it knows everything, exactly, for all four decks, whatever controller is
plugged in.** That is the case to build for. Pro DJ Link gives a binary on-air flag and nothing finer. An external
mixer gives nothing unless its master comes back into the Mac.

## (a) Summit is the mixer, driven by any MIDI controller

DDJ-FLX10, DDJ-FLX4, Xone:K3, a generic controller: all of them only send MIDI to Summit; the faders, EQs, filter and
stems are applied by Summit's engine. So the engine's snapshot is the mix, and it does not matter which controller
moved a knob (or whether it was the mouse).

What the snapshot has, for each of the 4 decks (`engine/src/state.rs:7-67`, `DECKS = 4` in `engine/src/command.rs:77`):

| signal | field | law (`engine/src/dsp.rs`) |
|---|---|---|
| transport | `playing`, `position`, `beat`, `beat_in_bar`, `rate`, `speed` (signed: brake, spinback), `scratch`, `reverse` | |
| channel fader | `volume` 0..1 | gain = v² (`dsp.rs:169`) |
| EQ low / mid / high | `eq[3]` 0..1 | 0 = true kill (gain 0), 0.5 flat, 1 = +6 dB (`dsp.rs:157`) |
| filter | `filter` 0..1 | 0.5 off (±0.02 dead zone); below: low-pass 18 kHz → 60 Hz; above: high-pass 20 Hz → 9 kHz (`dsp.rs:211`) |
| stems | `stems.on[4]`, `stems.level[4]` (vocals, drums, bass, inst) | linear, ramped (`engine/src/stems.rs`) |
| crossfader | `Snapshot.crossfader` + per-deck `xf_assign` (A / THRU / B) | both sides full in the middle, cosine fade over the far half; THRU = unaffected (`dsp.rs:174`, `core.rs:875`) |
| headphone cue | `pfl` | no effect on the master |
| loop / roll | `loop_start`, `loop_end`, `loop_beats`, `slip` | |
| effects | `fx_path`, `Snapshot.fx`, `Snapshot.colour` | an echo's tail outlives the fader |

Not there:

- **No trim/gain knob.** The engine has no per-deck trim (no such command; the rekordbox map importer lists "gain" as
  unmapped, `CONTROLLERS.md:84`). The yardstick's frame carries `trim` (0.5 = unity) so it is ready if one is added.
- **No per-deck post-fader level.** Instantaneous peaks exist for the master and cue buses only; per deck there is
  only a pre-fader true-peak window (`engine/src/meter.rs`). Not needed: gain × the track's known content is better
  than a meter, and it is available before the sound is.

What lighting uses of it today (`ffi/src/lighting.rs:99-126`, `lighting/src/render.rs`): decks 1 and 2 only;
`volume`, transport and loop; the crossfader with deck 1 hard-wired to side A and deck 2 to side B (`xf_assign` is
ignored). EQ, filter, stems, pfl, decks 3–4 are dropped. Everything the new policy needs is already in the snapshot;
the work is to pass it through (`EngineSource`), not to add engine features.

Controllers: one built-in map ships (Hercules DJControl MIX), plus MIDI learn and an importer for rekordbox's
`*.midi.csv` maps (FLX4 converts with 145 controls, `CONTROLLERS.md:78-88`). There is no FLX10 or Xone:K3 map in the
tree; whether the FLX10 map imports cleanly is unverified. None of that changes what the lighting sees: a mapped
control ends up as the same engine value.

Hardware notes: the FLX10 is a 4-channel controller, the FLX4 a 2-channel one (decks 3/4 would be driven from the
screen or a second controller), the Xone:K3 is a MIDI-only box with 4 faders (no audio, no mixer).

**One exception: external-mixer output.** `Route::External` puts each deck on its own stereo pair with Summit's EQ,
filter, fader and crossfader bypassed (`engine/src/output.rs:42-47`, `core.rs:1019`). Then the hardware mixer mixes
and Summit does not know the mix; that is case (c). With the XDJ-AZ in this mode its hardware fader and crossfader CCs
arrive but are thrown away (`engine/src/xdjaz_map.rs:443`, "the AZ mixes; state only"). Keeping those CCs as
lighting-only state would give fader + crossfader (not EQ; `PIONEER.md:88` says the AZ's EQ and trim are not in
rekordbox's map, and whether the unit sends them is unverified).

## (b) XDJ-AZ / CDJs over Pro DJ Link

What Link carries per player (Deep Symmetry's analysis: `vcdj.html`, `beats.html`, `mixer_integration.html`,
`startup.html` under https://djl-analysis.deepsymmetry.org/djl-analysis/):

- status packets (~5 a second): play, tempo master, sync, **on-air** bit, BPM, pitch, beat number, beat in bar,
  which track (source, slot, rekordbox id);
- beat packets on every beat; CDJ-3000s also send the absolute playhead every 30 ms;
- **on-air is one bit per channel, worked out by the mixer**: a DJM broadcasts "channels on air" (4 or 6 flags), off
  meaning silenced by channel fader, crossfader, trim, filter or input switch.

No fader position, no EQ, no filter, no level: none is documented, and nothing we have captured has one. So over Link
a deck is either in or out. That is enough for cuts and to ignore a cued deck; it cannot see a bass swap (both decks
are on air throughout), so the handover would have to be guessed (for example from the tracks' sections, or when the
outgoing deck goes off air).

The 2-deck limit the user hit is **the XDJ-AZ's, not the protocol's and not a lighting need**:

- The AZ's manual says of PRO DJ LINK mode: "When set to [On], you can't use Deck 3 and Deck 4 on the unit" (p. 133,
  read from a local text extract of the manual, not re-fetched), and Deep Symmetry notes "only 2 of its 4 decks are
  exposed to the network" (`startup.html`). Later firmware may have changed this (a "four-deck mode" is mentioned);
  unverified.
- The protocol itself has room: player numbers 1–4, 5–6 with CDJ-3000s. A listener needs no player number to hear
  beats, positions and the mixer's on-air broadcast.
- What exactly SoundSwitch did ("reserved the others for the lighting") is unverified; whatever it was, it came from
  that pairing of app and hardware.

Summit's Link code (`prodjlink/`) is strictly passive: it sends nothing and claims no player number
(`prodjlink/src/lib.rs`, `listener.rs`), tracks any number of players, and today lights two of them (chosen, or the
two lowest), each at 1 or 0 by on-air (`prodjlink/src/source.rs:34`), crossfader fixed in the middle. Being passive
it only gets the unicast status packets when something else on the Mac has announced itself; without them it still
has beats, CDJ-3000 positions and the DJM's on-air broadcast. Whether the XDJ-AZ (or XDJ-RX3, Opus Quad) sends
on-air at all is unverified.

When the AZ is used as Summit's *controller* (Summit plays the audio), none of this applies: that is case (a) with
all four decks, unless the audio is routed to the AZ's own mixer (the external-mixer exception above).

## (c) An external mixer that tells us nothing

An analogue mixer or a DJM not on Link, fed from Summit's per-deck outputs: Summit knows what each deck plays and
nothing about faders or EQ.

- Fallback with no data: every playing deck counts as in. Lead goes to the deck that started most recently into a
  full section, or to a deck the user taps; decks flagged as layers stay layers. That is honest and predictable.
- Estimating from audio is possible in principle and not built: the engine can hand out each deck's own signal
  (`Core::render_with_stems`, `core.rs:777`) and can capture an input pair (`record::Source::Input`,
  `engine/src/record.rs`, used only for recording). If the mixer's master is wired back into the Mac, correlating it
  band by band against each deck's known signal would give fader and EQ per deck, a few hundred ms late. There is no
  code for the alignment or the estimate. For CDJs whose audio never passes through Summit there is no reference
  signal at all.

## Recommendation

1. **Build the policy on the engine snapshot, all four decks** (case a). Pass `volume`, `eq`, `filter`, `stems`,
   `xf_assign`, `pfl`, `speed`, `loop_beats`, `fx_path` to lighting alongside what goes today. No controller-specific
   code, no hardware requirement: FLX10, FLX4, K3 or the trackpad give the same result. The crossfader is used only
   through what it does to the audio (per `xf_assign`), never as a lighting control.
2. **One small UI control per deck: Lights = Auto / Layer / Off.** Auto works it out; Layer says "drums, loop,
   samples, acapella: accents only"; Off keeps a deck out. The yardstick scores a policy with and without the Layer
   hint (`ScoreOpts::hints`), so its value can be measured before it is built. Plus a "why" readout of the lead deck
   and each deck's weight.
3. **Pro DJ Link: keep it passive, on-air in/out only, any number of players** instead of two. Lead = the on-air
   deck; when two are on air, hand over on the incoming track's drop or when the other goes off air. Do not claim a
   player number or announce on the network for this.
4. **External mixer: the plain fallback**, and (cheap, optional) keep the AZ's hardware fader/crossfader CCs as
   lighting state when it is the mixer. Do not build audio-based estimation now: it needs an extra cable back from
   the mixer, calibration, and would still lag the DJ's hands.
5. Not worth supporting: reading fader/EQ over Link (not in the protocol), per-controller lighting integrations,
   HID side channels to specific mixers.
