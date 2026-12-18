# Native services: Summit with no Python process

**Done 2026-12-18 (retirepy):** the user said "switch over now" and "delete it now". `src/summit`, the web UI, the
Windows client, `perform/py` and the Python tests are deleted (git history keeps them). The helper's LaunchAgent plist
is in `data/retired/`. The Mac app no longer probes 127.0.0.1:8766; the paths below marked (a)/(b) are answered
in-process (NSRoutes, CoreBackend, CoreBackend+Tools: version, pending/update, loudness). Paths marked (d) now fail with
"not part of Summit any more". Built-in phone sync turns itself on (Wi-Fi + the Tailscale port 8766) for anyone whose
`data/lan.json` says the helper's phone sync was on. The tables below are the inventory as it was at the switch.

Decided 2026-12-18 (user): "having a separate python helper is no longer acceptable, everything needs to be baked
into the app." This file is the inventory of what the Python service (`src/summit`, FastAPI on 127.0.0.1:8766 plus
the Wi-Fi listener on 0.0.0.0:8767) does, who ports each piece, and the state of the native replacement.

Owners:
- **Cut-over:** the Mac screens onto `summit_core`.
- **Native ML:** models, embeddings, map layout, stems.
- **Native services:** this file, `perform/server`.

Classes:
- **(a)** already in `summit_core` / the app;
- **(b)** Native services (port to Rust, in-process);
- **(c)** ML (the Native ML agent);
- **(d)** obsolete under VISION.md (user to confirm);
- **(?)** needs a user decision.

## Who calls what

- **Android:** `android/.../data/Api.kt`, `Lan.kt`, `CardSync.kt`, `Updater.kt`, `playback/Streaming.kt`. It reaches
  the Mac three ways:
  - Tailscale (`tailscale serve --bg 8766` proxies to 127.0.0.1:8766, no token);
  - `adb reverse`;
  - the Wi-Fi listener on :8767 (paired token in `X-Summit-Token` or `?t=`, allowlist in `lan.py`).
- **Mac app:** `mac/Sources/SummitKit/API+*.swift`. `CoreBackend` already answers the (a) paths in-process.

## HTTP endpoints

| endpoint | used by | class | notes |
|---|---|---|---|
| `GET /api/version` | phone, Mac | b | `{"version"}`: the Python one is git `0.1.<commits> (<hash>)`. Native: the app's version. |
| `GET /api/library[?lite=1]` | phone (lite), Mac | a (Mac) / b (phone) | `compat::library`. Phone `lite`: no rekordbox mirrors, `rbPlaylists`/`rekordbox` empty (see d). Ids are mapped for the phone (below). |
| `GET/POST /api/playlists`, `PUT/DELETE /api/playlists/{id}` | phone, Mac | a / b | Core `app.playlist.*`. Phone server adds: version conflict 409 `{conflict, playlist}`, device rules, phone id mapping. |
| `GET/POST /api/folders`, `PUT/DELETE /api/folders/{id}` | phone, Mac | a / b | as above |
| `POST /api/likes` | phone, Mac | a / b | `app.like` |
| `POST /api/plays` | Mac (phone not today) | a / b | `app.play` |
| `GET /stream/{id}?q=high\|low` | phone | b | Phone-friendly audio. Lossless → 256k AAC, everything → 128k AAC for `low`; cached in `data/cache/stream{,128}/<id>.m4a` (same cache, reused). Range. Native: AudioToolbox (ExtAudioFile) in-process, no ffmpeg. |
| `GET /audio/{id}` | Mac (old player) | b | original file, Range |
| `GET /art/{id}?s=` | phone, Mac | a (Mac) / b (phone) | Square JPEG from the embedded art. Cache `data/cache/art/<id>_<s>.jpg` reused. |
| `POST /api/prefetch` | phone | b | transcode next tracks in background |
| `GET /api/offline?budget_mb=` | phone, Mac | b | newest tracks whose 128k copy fits; "added" = rekordbox DateAdded when known (see d) else first seen |
| `GET /api/search?q&n&mode` | phone, Mac | b (name) / c (vibe) | name half native; vibe needs the CLAP text tower |
| `GET /api/neighbors?i&k&space` | phone, Mac | b | cosine over stored embeddings (`embeddings` table), no model |
| `POST /api/suggest` | phone, Mac | b | mean of a set's vectors, cosine |
| `POST /api/discover` | Mac | c (or b) | stored embeddings + play history only, no model; whoever ports neighbors can do it |
| `GET /api/extplaylists` | phone, Mac | b / d | rekordbox (d) and Music app playlists (ITLibrary, read-only) for the phone |
| `GET /api/track/info` | Mac | a | |
| `GET /api/loudness`, `POST/DELETE /api/loudness/run`, `GET /api/loudness/outliers` | Mac | a | core loudness analyzer replaces the ffmpeg job; outliers = a query |
| `POST /api/clusters` | Mac | a | `app.rename_region` |
| `GET /api/lan/hello`, `POST /api/lan/pair` | phone | b | pairing code + tokens (`data/lan.json`, same file reused so paired phones stay paired) |
| `GET /api/lan/info`, `POST /api/lan/settings`, `DELETE /api/lan/devices/{id}` | Mac | b | becomes Settings › Phone sync (in-process, not HTTP) |
| `GET /api/app/version`, `/api/app/apk`, `/api/app/profile` | phone (Updater) | b | newest APK under `android/app/build/outputs/apk` |
| `GET /api/card/manifest`, `/api/card/file`, `/api/card/library`, `POST /api/card/report` | JM21 (CardSync) | b | the FiiO card over Wi-Fi |
| `GET /api/sync/wifi` | Mac | b | last card report + paired names |
| `GET /api/sync/devices`, `/library`, `POST /library/reload`, `GET/POST /config`, `GET /job`, `POST /job/cancel`, `GET /contents/{dev}`, `POST /{contents,plan,sync,wipe}/{fiio,garmin}`, `POST /eject/fiio` | Mac | b (FiiO) / ? (Garmin) | Device sync. Config shared with MusicSync (`~/Library/Application Support/MusicSync/config.json`). |
| `GET /api/stream/info`, `POST/DELETE /api/stream/run`, `POST /api/stream/awake` | Mac | b | Phone copies coverage + transcode-all job; keep-awake (IOPMAssertion instead of `caffeinate`); Tailscale peer status (`tailscale status --json`). |
| `GET /api/pending`, `GET/POST/DELETE /api/update`, `POST /api/reload` | Mac | a (scan) / c (analyze, layout) | `summit update` = scan → CLAP/EffNet → UMAP; the core scans |
| `GET /api/rekordbox`, `/running`, `POST /lock`, `/restore`, `GET /health`, `POST /health/fix`, `GET /tagging`, `POST /import`, `POST/DELETE /mirror` | Mac | d | rekordbox is export-only now |
| `POST /api/export` | Mac | a | rekordbox XML export → `perform/export` |
| `GET /api/perform/state`, `POST/DELETE /engine`, `POST /command`, `/load`, `GET /waveform/{deck}`, `/midi`, `POST /midi/connect` | (old web Perform) | d | the engine runs in-process |
| `GET /api/perform/cues/{id}`, `PUT …`, `/track/{id}`, `/genres` | Mac | a | `app.cues.*`, `app.perform_track`, `app.genres` |
| `/`, `/web/*`, `GET /api/ui/rev`, `/api/ui/windows`, `POST /api/ui/reload` | web UI | d | web UI retired |

## Background jobs and processes

| job | class | notes |
|---|---|---|
| Library reload + rekordbox collection re-import when the XML changes | a / d | core watches folders; the rekordbox XML import is d |
| `stream_job` (transcode every track, both qualities, after each update and at start) | b | native transcoder pool, low priority |
| `Prefetch` thread | b | |
| `loud_job` (ffmpeg ebur128) | a | core loudness analyzer |
| `job` (`summit update` subprocess: scan, CLAP + EffNet, UMAP, label) | a / c | |
| `clap_text.warm()` | c | |
| Wi-Fi listener (uvicorn :8767) + Bonjour (`dns-sd -R`) | b | native: `DNSServiceRegister` (libSystem), no subprocess |
| `caffeinate -i -s -w <pid>` keep-awake | b | `IOPMAssertionCreateWithName` |
| Device sync jobs (one at a time; Garmin in an isolated child process) | b / ? | |
| `rbguard.install()` (blocks writes into rekordbox's folders) | d | nothing native writes there |
| LaunchAgent `com.willlauer.summit.server`, `summit service install` | d | retired after cut-over (user step) |
| pywebview window (`app.py`), `bundle.py` (~/Applications launcher), `ui.py` reload | d | |
| Windows thin client (`windows/`) | d | |

## Sync modules (`src/summit/sync`)

| module | class | notes |
|---|---|---|
| `fiio.py`, `rekordbox_sd.py` (card naming, exFAT checks, guarded writes, m3u8) | b | FiiO MicroSD over cable; the card guard (writes only inside the card root's Music/, Documents/, Summit/) kept |
| `wifi.py` | b | the card over Wi-Fi |
| `library.py` | b + d | Sources: Summit (b), Music app playlists via ITLibrary (b, read-only), rekordbox XML (d?) |
| `itunes.py` | b | ITLibrary is an ObjC framework; native = the app (Swift) or objc2 from Rust |
| `garmin.py`, `mtp.py` | ? | Garmin watch over MTP: needs libmtp (Homebrew dylib) + ffmpeg (MP3 transcode). Not ported without the user's OK. |
| `api.py`, `common.py` | b | job runner + config |

## Phone ids

The phone stores playlist and folder ids, including in queued offline edits (`Lan.Pending`). The Python service
uses its own (legacy) ids; the core has its own. The native server keeps the phone's ids stable across the switch:
- `phone id = legacy id`, from the core's `origin.legacy_playlist` / `legacy_folder`, or the helper bridge's map;
- otherwise `phone id = 1_000_000 + core id`, so a new id never lands on an old one.

Track ids are already the same (core `uid` = legacy id). Track indices (`i` in search/neighbors/suggest) index the
served library's `tracks` list. They are consistent within the native server, but not the same numbers as Python's,
because it lists in a different order.

## User decisions (binding)

1. rekordbox reading/writing is dropped (lock/health/restore, My Tags, XML import, the mirror). Summit's tags live in
   the core DB; rekordbox is export-only (perform/export). Playlists once mirrored from rekordbox are ordinary Summit
   playlists now: the phone sees all of them, and the FiiO card keeps their old file names.
2. FiiO card sources: Summit's library and playlists, plus the Music app's playlists (ITLibrary, read-only).
3. Garmin is ported: libmtp bundled in the app, AAC if the watch accepts it, otherwise MP3 through a bundled LAME.
4. Dropped: web UI, pywebview, bundle.py, `summit reload`, the Windows client, Python Perform, the service installer
   (after the cut-over), the ffmpeg loudness job.
5. `/api/discover` is ported (same math).

## Status

| Piece | State | Evidence |
|---|---|---|
| Phone API (library, playlists/folders CRUD + 409, likes, plays, search, neighbors, suggest, discover, extplaylists, app/apk, prefetch, offline) | ported | parity scripts against Python on copies: same codes and payloads. Track keys differ on 1329 tracks because core data differs, which is expected. |
| LAN gate + pairing (lan.json shared, lockout, tokens) | ported | `writes.py`: 401/403 texts identical, pairing works, LAN writes blocked like Python |
| Bonjour `_summit._tcp`, keep-awake, computer name | ported (FFI, no subprocess) | runs in `examples/serve` |
| `/stream` AAC (AudioToolbox, faststart), Range, `/art` (incl. embedded art when the core has none) | ported | AIFF/WAV/24-bit ALAC → AAC 256k/128k, moov first, 206 ranges, 40/40 art codes match Python |
| Phone copies job, offline set | ported | offline sets agree (4 tracks) |
| FiiO card plan/sync/wipe/eject, Wi-Fi card manifest/library/file | ported | manifest: same art and playlists; card .m3u8 text identical for 84/87 |
| Garmin (MTP via bundled libmtp, mass-storage, MP3 via bundled LAME + ID3v2.3; `garmin_format: "aac"` option) | ported | volume mode end to end on a disk image: sync, re-sync, deselect, wipe, contents; numbered files continue from the shared index; reuses the helper's MP3 cache. MTP is not tested: no watch was connected. |
| Decoding through summit_codec (phone AAC and Garmin MP3; AudioToolbox only encodes AAC) | done | AIFF / WAV / ALAC → AAC through `/stream`, durations exact; MP3 for the Garmin 320k with the right duration |
| Bundling (`mac/scripts/bundle-libs.sh`): libmtp, libusb, LAME, mpg123 → Contents/Frameworks, @loader_path | done | references rewritten and signed; `bundled_libraries_load` test loads both from the bundled folder |
| Mac: Settings › Phone sync, in-process routing (`NativeServices.swift`), Music app playlists via ITLibrary | written, `swift build` green | Settings snapshot renders (off state). The on state is not yet exercised in the app (the same `Server::start` is covered by `examples/serve`). |
| Android | verified | 29/29 unit tests; PerformJM21 emulator on the native server (adb reverse to test port 8842): library, art, playback (/stream), adding to a playlist (PUT, version 1→2) |

