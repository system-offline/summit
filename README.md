<h1 align="center">Summit</h1>

<p align="center">
  <b>A map of your music library, arranged by how the tracks actually sound.</b><br>
  Explore it, search it by vibe, build playlists and DJ sets, and take it with you on your phone.
</p>

<p align="center">
  <img src="docs/images/map-3d.gif" width="300" alt="The sound map in 3D, orbiting">
</p>

---

Summit listens to every track in your Music library with two audio models (CLAP and Discogs-EffNet) and lays the
library out as a map: tracks that sound alike sit together, and dense regions become named genre families and
sub-genres. Everything runs locally on your Mac, inside one native app (SwiftUI + Metal, with the Rust engine in
`perform/`). An Android app plays the same library from the Mac, and playlists export to CDJs and rekordbox.

## Highlights

- **A map of your sound.** 2D or 3D, with families and sub-clusters named automatically from Discogs styles, and
  three embedding spaces to switch between (CLAP, EffNet, combined).
- **Search by vibe.** Type "dreamy late night synths" and get tracks that sound like that, alongside ordinary
  title and artist matches.
- **"Sounds like" everywhere.** From any track, jump to its nearest neighbours on the map, or grow a whole playlist
  by following them (Tree mode).
- **DJ tools.** Beat grids, BPM and key for every track, Perform (decks, stems, the XDJ-AZ), Lighting (DMX shows
  generated from the music), and export to a CDJ USB stick or a rekordbox XML that keeps your original, lossless
  files.
- **On your phone.** The full library, map, search, playlists and player on Android, streamed from your Mac over
  Tailscale. Playlists sync both ways.
- **To your watch and MP3 player.** Send playlists to a Garmin watch and mirror your library onto a FiiO MicroSD card
  from the Mac app (MusicSync, built in).

## The phone app

<table>
  <tr>
    <td align="center"><img src="docs/images/map.png" width="220"><br><sub>The map, with named genre families</sub></td>
    <td align="center"><img src="docs/images/search.png" width="220"><br><sub>Search by vibe</sub></td>
    <td align="center"><img src="docs/images/now-playing.png" width="220"><br><sub>Now playing: BPM, key, genre</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/images/similar.png" width="220"><br><sub>Tracks that sound similar</sub></td>
    <td align="center"><img src="docs/images/playlists.png" width="220"><br><sub>Playlists, synced with the Mac</sub></td>
    <td align="center"><img src="docs/images/library.png" width="220"><br><sub>The whole library, A to Z</sub></td>
  </tr>
</table>

## How it works

Everything runs in the Mac app's process. There is no server to start and no Python.

```mermaid
flowchart TB
    subgraph mac["💻 Summit.app on your Mac"]
        direction LR
        lib[("🎵 Music library<br/><i>read only</i>")]
        core["<b>perform/core</b><br/>summit-core.db · scan · watch<br/>analysis: grid · key · loudness · waveform"]
        ml["<b>perform/ml</b><br/>CLAP + EffNet (ONNX)<br/>vibe search · similar · map"]
        ui["<b>SwiftUI + Metal</b><br/>Map · Library · Playlists · Perform · Lighting · Sync"]
        server["<b>perform/server</b><br/>phone sync · Wi-Fi :8767 · Bonjour"]
        exp["<b>perform/export</b><br/>CDJ USB · rekordbox XML"]
        lib --> core
        core <--> ml
        ui <--> core
        core <--> server
        core --> exp
    end

    phone["📱 <b>Android app</b><br/>library · search · player"]
    cdj["🎛️ <b>CDJ / XDJ · rekordbox</b>"]

    server <-- "Wi-Fi, or Tailscale (127.0.0.1:8766)" --> phone
    exp --> cdj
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

## Phone (Android)

The app in `android/` plays from your Mac. Turn on **Settings › Phone sync** in the Mac app (it is on already if you
used the old helper's phone sync), then pair the phone with the code in **Settings › Wi-Fi sync**. Away from home:
turn on the Tailscale option and run `tailscale serve --bg 8766` on the Mac once. Lossless tracks are converted to AAC
for the phone in the background (Tools › Phone streaming).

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
android/         Android app (Kotlin, Jetpack Compose, Media3, OpenGL map)
scripts/         App icon renderer (make_icon.py, `uv run --with pillow`)
docs/images/     Screenshots for this README
mockups/         Throwaway UI mockups from the design phase
data/            Your library database, caches and exports (gitignored)
models/          ML models (gitignored)
```

The Python helper (FastAPI service), its web UI and the Windows client were retired on 2026-12-18; they are in git
history. Design notes live in `DESIGN.md`, `mac/ARCHITECTURE.md` and `perform/*.md`.
