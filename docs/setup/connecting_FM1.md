# Connecting an M-VAVE FM-1 (SLOOP Firmware) to Summit & Your Mixer

This guide covers wiring an **M-VAVE FM-1** running the open-source **SLOOP** groovebox firmware so it is:
1. **Controllable on your hardware mixer** (Trim, 3-band EQ, Color FX/Filter, Channel Fader, Crossfader, Headphone Cue, and Beat FX), and
2. **Tempo- and beat-synced** to the active track in Summit.

---

## 1. Audio Routing (Mixer Control)

### Option A: Direct Analog to a Hardware Mixer Channel *(Recommended — ~0 ms latency, works today)*

1. Connect a **3.5 mm TRS stereo → dual RCA** cable from the **FM-1 headphone/line out** to **CH 3 or CH 4 `LINE IN`** on the back of your **DDJ-FLX10** or **XDJ-AZ**.
2. Flip that channel's top input selector switch from `USB/PC` to **`LINE`**.
3. Set the FM-1 output volume to roughly **75–85%** and gain-stage with the mixer channel's **Trim** knob so peaks sit cleanly around `0 dB` (green/amber, no red clip).
4. **Ground-loop hum prevention:** If you hear a faint high-pitched whine when the FM-1 is connected to *both* your Mac (via USB-C) and the mixer (via RCA), put an inexpensive inline **3.5 mm ground-loop noise isolator** (~$10) between the FM-1 output and the RCA cable.

### Option B: USB Audio Over One Cable *(Future Summit Feature)*

SLOOP exposes class-compliant **USB Audio + USB MIDI** over a single USB-C cable (note: after flashing SLOOP, unplug and reconnect USB once so macOS registers the audio interface).
- **Current Summit status:** Summit's audio engine currently uses external audio inputs only for recording (`record::Source::Input`), not as a live deck/aux input channel. Until a live-input channel is added to Summit, use **Option A** above.

---

## 2. Tempo & Beat Sync (USB MIDI Clock)

### Step 1: Cable & SLOOP Settings on the FM-1

1. Connect the **FM-1 to your Mac** with a USB-C data cable.
2. On the FM-1, configure SLOOP to follow external USB MIDI Clock only:
   - **`GLO` → `SYSTEM` → `SYNC` → `USB`** *(syncs tempo and Start/Stop/Continue transport to incoming 24 PPQN USB MIDI Clock)*
   - **`GLO` → `MIDI 2` → `IN` → `CLOCK`** *(clock and transport only — ignores stray MIDI notes/CCs so nothing accidentally triggers synth voices)*

### Step 2: Sending MIDI Clock from Summit *(Implementation Spec)*

> **Current status:** Summit's engine (`perform/engine/src/midi.rs`) does not yet transmit MIDI Clock Out (`0xF8`) or Ableton Link.

To lock SLOOP tightly to Summit's **Master Deck**, Summit needs a small **MIDI Clock Out** module:

1. **Clock generation (Rust `perform/engine`):**
   - Emit standard **24 PPQN MIDI Clock (`0xF8`)** ticks derived from the current Master Deck's effective BPM (`bpm * rate`) to a user-selected CoreMIDI output destination (e.g., `SLOOP` / `FM-1`).
   - Emit **`0xFA` (Start)** and **`0xFC` (Stop)** transport messages on demand.
   - Support a **Start on Next Beat 1 (Downbeat)** trigger that waits for the Master Deck's next bar boundary (`beat_in_bar == 0`) before firing `0xFA` so loops land in phase.
   - Support a **±ms clock offset** (e.g., `-50 ms` to `+50 ms`) to compensate for USB/hardware latency so the FM-1's kick aligns dead-on with the playing track.
2. **UI controls (Mac `Settings › Controllers` + compact Perform popover):**
   - MIDI Clock destination picker (`Off` or any connected CoreMIDI output port)
   - `Start on Beat 1` / `Stop` trigger button + live BPM readout
   - `Offset (ms)` nudge slider (`-50` to `+50 ms`)

### Temporary Workaround Before MIDI Clock Out Is Built

- Match the FM-1's internal BPM manually (or tap-tempo) to Summit's Master Deck readout, preview it in your headphones using **CH 3/4 CUE** on your hardware mixer, and drop it in on the downbeat by hand.
