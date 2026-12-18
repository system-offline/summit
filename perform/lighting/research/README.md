# SoundSwitch research tools

Scratch decoders from the 2026-12-17 SoundSwitch research (`perform/SOUNDSWITCH.md`), kept as the reference for
the Rust importers in `perform/lighting/src/soundswitch/`. They only read SoundSwitch files. Run them on copies.

| Tool | What it does |
|---|---|
| `venue.py SoundSwitchVenues.bin > venue.json` | Partial venue decoder: venues, patch records (profile GUID, universe, address), fixture instances (id → name). Heuristic; superseded by `soundswitch/venues.rs` |
| `ssfile.py X.ssfile venue.json [out.json]` | Per-track script decoder: per fixture, intensity keyframes (ms, 0..1) and colour clips (start/end ms, colour A → B, 8 bytes R,G,B,?,W,Amber,UV,pad) |
| `play_artnet.py decoded.json home log.jsonl` | Proof-of-concept player: renders the decoded script and sends ArtDMX to 127.0.0.1:6454 at ~40 Hz with a fake playhead |
| `u16.py file.bin` | Dumps every Qt-style UTF-16 string (u32 count incl. NUL + UTF-16LE) with its offset |
| `capture.cjs out.jsonl seconds` | Records the DMX frames LightViz's bridge forwards on ws://localhost:7777 (needs `~/Documents/lightviz/node_modules/ws`) |
