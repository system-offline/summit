<h1 align="center">Summit</h1>

<p align="center">
  <b>Music library, DJ decks and stage lighting in one Mac app.</b><br>
  Find tracks by how they sound, mix them, and run a light show generated from the music.
</p>

<p align="center">
  <img src="docs/images/stage.gif" width="720" alt="A generated light show: a build, the blackout and the drop, in Summit's stage view">
</p>

---

Summit has three parts that share one library:

- **Library.** Every track is analyzed for tempo, key, structure and sound, and placed on a map of the whole collection.
- **Perform.** Two or four decks with stems, effects and a sampler, played by mouse or with a DJ controller.
- **Lighting.** A scripted DMX show for any track, generated from its analysis and played in time with the decks.

Everything runs locally, in one native app (AppKit, SwiftUI and Metal, with a Rust engine in `perform/`). Files
already in the music library are never changed.

## Library

<p align="center"><img src="docs/images/map.png" width="820" alt="The sound map in 3D"></p>

- **Sound map.** Tracks that sound alike sit together, in 2D or 3D. Dense regions are named as genres and sub-genres from
  Discogs styles. Arrange it by sound (CLAP), style (EffNet) or both.
- **Search by description.** "Warm filtered disco" finds tracks that sound like that, next to ordinary title and artist
  matches.
- **Similar tracks.** Every track lists its closest matches, with tempo and key. Mix Tree builds a playlist by following them.
- **Organizing.** Tags you set yourself, smart playlists, and pairs of tracks that mix well.

| Search by description | Similar tracks |
|---|---|
| ![Search results for "warm filtered disco"](docs/images/search.png) | ![Tracks similar to Crescendolls, on the map and as a list](docs/images/similar.png) |

## Perform

<p align="center"><img src="docs/images/perform.png" width="820" alt="Two decks, the mixer, stems and the effects strip"></p>

- **Decks.** Beat grids, tempo sync, key lock, key shift, hot cues, loops, slip, and waveforms colored by frequency.
- **Stems.** Vocals, drums, bass and instruments are separated on the Mac (HTDemucs on Metal) and can be muted, soloed or
  sent to an effect on their own.
- **Effects.** Two beat-effect units, a color effect and a build knob per channel, and a 16-pad sampler.
- **Controllers.** The DDJ-FLX10, XDJ-AZ and DDJ-FLX4 connect by themselves. Controller view shows only what the connected
  controller can reach; Full view shows everything. Other MIDI controllers can be mapped with MIDI learn.
- **Recording.** Record the mix with a tracklist and cue sheet.

## Lighting

<p align="center"><img src="docs/images/lighting.png" width="820" alt="The Lighting screen with the stage view and a show's timeline"></p>

Right-click a track and choose **Generate Light Show**. Summit analyzes the audio, writes a pattern for each section of
the song, stacks the layers into one show, and sends it out as DMX.

<p align="center"><img src="docs/images/lighting-pipeline.png" width="820" alt="From audio to DMX: analysis, layers, the combined show, and DMX channels"></p>

1. **Analysis.** Beat grid, energy in the lows, mids and highs, drum hits, and sections (intro, build, drop, break…), each
   with the reason it was chosen.
2. **Layers.** Each group of fixtures gets a motion pattern per section. Drum fills, builds, blackouts and drop hits are
   layers of their own.
3. **Show.** Later layers sit on top of earlier ones. A limiter keeps whole-rig flashes to 3 a second by default.
4. **DMX.** The renderer follows the decks (position, tempo, loops, faders, EQ and stems) and writes 44 frames a second.

- **Output.** Art-Net, Enttec DMX USB Pro, or SoundSwitch Control One. The Control One driver is tested against a
  simulated device only; its first run on real hardware is still open.
- **No show yet?** Tracks without one get loops that follow the beat and the energy.
- **Stage view.** A 3D preview of your rig, and show videos rendered to a file (Lighting › Videos).
- **Editing.** Color sets, effect choices, and a timeline where every section says why it looks the way it does.
- **Off means off.** With Lighting off it uses no thread, timer or device.

## Export and sync

- **CDJs and rekordbox.** Write a USB stick the players read directly, or a rekordbox XML.
- **Garmin watch and FiiO player.** Send playlists to the watch and mirror the library to the player over cable or Wi-Fi.

## How it works

Everything runs in the Mac app's process. There is no server to start and no Python.

```mermaid
flowchart TB
    subgraph mac["💻 Summit.app on your Mac"]
        direction LR
        lib[("🎵 Music library<br/><i>read only</i>")]
        core["<b>perform/core</b><br/>summit-core.db · scan · watch<br/>analysis: grid · key · loudness · waveform"]
        ml["<b>perform/ml</b><br/>CLAP + EffNet (ONNX)<br/>vibe search · similar · map"]
        perf["<b>perform/engine</b><br/>decks · mixer · stems · effects"]
        light["<b>perform/lighting</b><br/>show generator · DMX renderer"]
        ui["<b>AppKit + SwiftUI + Metal</b><br/>Map · Library · Playlists · Perform · Lighting · Sync"]
        server["<b>perform/server</b><br/>phone sync · Wi-Fi :8767 · Bonjour"]
        exp["<b>perform/export</b><br/>CDJ USB · rekordbox XML"]
        lib --> core
        core <--> ml
        ui <--> core
        core <--> server
        core --> exp
        core --> perf
        ui <--> perf
        perf -->|deck position, mix| light
        core -->|analysis| light
    end

    cdj["🎛️ <b>CDJ / XDJ · rekordbox</b>"]

    dmx["💡 <b>DMX fixtures</b><br/>Art-Net · USB"]

    exp --> cdj
    light --> dmx
```

1. **Scan** watches `~/Music/Music/Media.localized` (read only) and picks up new, changed and moved files by itself.
2. **Analyze** runs in the background: beat grid, BPM, key, loudness, waveform and structure (perform/analysis), and
   the CLAP and Discogs-EffNet fingerprints (perform/ml). It pauses in Live mode.
3. **Place** puts each new track on the map next to its closest matches; nothing already on the map moves. Families and
   sub-clusters were laid out once (UMAP + HDBSCAN, the Python era) and are kept; you can rename them in the app.

Progress, pause and "why isn't this analysed" are in Settings › Library database and Settings › Sound features; the
top bar's Tools button shows what's waiting and runs "Update library".

## Getting started

**Requirements:** macOS 14+ on Apple silicon, the Xcode Command Line Tools, Rust (`rustup`).

```sh
mac/scripts/build-engine.sh     # the Rust engine → mac/Engine/lib
mac/scripts/bundle.sh           # release build → mac/build/Summit.app (icon from mac/Resources/icon.png)
open mac/build/Summit.app
```

The first launch imports the old `data/summit.db` (a copy; it's never written) into `data/summit-core.db`, if there is
one; otherwise it starts with your music folder. The ML models live in `models/` (gitignored); export them once with
`uv run --project perform/ml/tools python perform/ml/tools/export_models.py` (see `perform/ml/ML.md`; build-time only).

### Sync: Garmin watch and FiiO card

Sync is MusicSync, built in (perform/server; libmtp and LAME are bundled in the app). Tick playlists for the watch or
the card, preview, then sync. Quit Garmin Express and Android File Transfer before syncing the watch, since they hold
its connection. Settings and the watch's track index are shared with the standalone MusicSync app
(`~/Library/Application Support/MusicSync/`).

## The FiiO's app (Android)

The app in `android/` runs on the FiiO JM21. It copies the library from the Mac onto the player's card over Wi-Fi and
plays it from there: turn on Wi-Fi sync on the Mac, then pair the player once with the code shown there.

## rekordbox and CDJs

Summit never reads or writes rekordbox's database. **Export** (Playlists sidebar, or Sync › CDJ / rekordbox) writes a
USB stick the players read directly, or a rekordbox XML; every track points to its **original file**, so lossless
stays lossless. To use the XML: rekordbox Preferences → Advanced → Database → **rekordbox xml**, then right-click a
playlist under **rekordbox xml → Playlists** and choose **Import Playlist**.

## Project layout

```
mac/             The Mac app (SwiftPM): SummitKit (models, stores), SummitCoreKit (the app on perform/core),
                 SummitUI (design system), Summit (screens), scripts/ (build-engine, bundle, snap), UITests/
perform/         Rust workspace: core (library DB), analysis, ml, engine (decks), ffi (C ABI for the app), server
                 (phone + device sync), export (CDJ/rekordbox), stems, lighting, xdjaz, prodjlink, codec, android
android/         The FiiO's app (Kotlin, Jetpack Compose, Media3, OpenGL map)
scripts/         App icon renderer (make_icon.py, `uv run --with pillow`)
docs/images/     Screenshots for this README
mockups/         Throwaway UI mockups from the design phase
data/            Your library database, caches and exports (gitignored)
models/          ML models (gitignored)
```

The Python helper (FastAPI service), its web UI and the Windows client were retired on 2026-12-18; they are in git
history. Design notes live in `DESIGN.md`, `mac/ARCHITECTURE.md` and `perform/*.md`.
