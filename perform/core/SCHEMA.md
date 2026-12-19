# Summit core database (`summit_core`, perform/core)

Summit's own library database: the source of truth for the Mac app (VISION.md). Watch folders feed it,
Summit owns every piece of metadata, the analyzers write into it, the lighting system keeps its venues and shows
in it, and rekordbox / CDJ USB is an export target. The Python app becomes an optional ML worker that writes
embeddings and map layouts into it.

- Schema: `migrations/0001_init.sql` (the SQL is the reference; this file is the reasoning).
- Code: `src/db.rs` (connections, migrations), `src/library.rs` (typed queries), `src/scan.rs` (watch folders,
  FSEvents), `src/media.rs` (read-only file access: tags, hash, decode), `src/jobs.rs` (analysis queue +
  `Analyzer` trait), `src/legacy.rs` (one-time import of the Python app's `summit.db`), `src/api.rs` (JSON methods).
- C ABI: `perform/ffi/src/core_db.rs` behind the `core` cargo feature, header `perform/ffi/include/summit_core.h`.
- Swift: `mac/Sources/PerformEngine/Core.swift` (`SummitCore`), compiled only with `SUMMIT_CORE` defined.

## Principles

1. **Music files are read-only.** The scanner and analyzers `stat` and `read`; nothing in a watch folder is ever
   written, renamed or created (tested: `tests/scanner.rs::music_files_are_never_written`). Edits to metadata live
   in the database; exporting tags into files is not a feature.
2. **Integer ids inside, `uid`s outside.** Every table joins on `INTEGER PRIMARY KEY` rowids (fast, small
   indexes). Things that leave the Mac (phone, URLs, exports, sync) use a stable 16-hex `uid`. Legacy track ids
   are kept as `uid`, so the phone's cached ids, playlists and URLs keep working after the switch.
3. **Units are fixed.** Wall-clock times: unix **milliseconds** (`*_at`, INTEGER). Positions inside a track:
   **milliseconds** (`*_ms`, REAL, sub-ms precision for grids). Vectors: little-endian f32 BLOBs. Structured
   values: JSON in TEXT. Enumerations: `CHECK`ed TEXT, so a bad value fails at the write, not in the UI.
4. **Keep what was computed, and say where values came from.** Analysis results, user overrides and imported
   values live side by side with a `source` (`analyzed | user | imported`); the effective value on `tracks` is a
   mirror of the active one. Nothing the user set is ever overwritten by a machine.
5. **One writer, many readers.** WAL mode; one in-process writer connection (writes are serialised, no
   `SQLITE_BUSY`), a pool of 4 read-only connections. `foreign_keys = ON`, `synchronous = NORMAL`, 256 MB mmap.
6. **Migrations are append-only.** `db::MIGRATIONS` lists `(version, name, sql)`; each runs once in its own
   transaction and is recorded in `schema_migrations` and `PRAGMA user_version`. A database newer than the build
   is refused rather than misread. Never edit a released migration: add `0002_…sql`.

## Tables

### Library sources and file identity

| table | what |
|---|---|
| `watch_folders` | folders the user chose (incl. the Music app's media folder); status `ok/offline/error`, last scan stats (JSON) for the UI |
| `files` | every audio file seen: path, `path_key` (NFC + case-folded), size, `mtime_ns`, `(dev, inode)`, `content_hash`, optional `fingerprint`, audio properties, the tags as read (`file_tags` JSON), `status ok/missing/skipped/unreadable`, `skip_reason`, first/last seen |
| `artwork` | cover art by sha1 of the image bytes (deduped across an album) + one file that embeds it |

**Identity.** A track is not a path. When a scan finds a path it doesn't know, it looks for a file row that is no
longer at its old path with the same `(dev, inode)` (renames and moves within a volume) or the same
`(content_hash, size)` (copies to another volume, Music.app re-organising), and takes that row over: the track,
its playlists, cues, grids, shows and history stay attached. `content_hash` is sha1 of the 256 KiB around the
middle of the file, first 20 hex — the same function as the Python scanner, so imported rows match immediately.
`fingerprint` is reserved for an acoustic fingerprint (survives re-encodes; optional, later).

**Missing files** stay (status `missing`, `missing_since`) with everything attached until they come back
(`returned`) or the user removes the track. The default listing hides them; `include_missing` shows them.

**Skipped files** (shorter than 60 s: samples/stingers; longer than 12 min: mixes) and **unreadable** ones are
remembered with `(size, mtime)` so a rescan doesn't re-read them.

**Artwork** is not copied out of the files: embedded art averages ~600 KB and extracting it for the real library
wrote 680 MB. `sc_artwork` reads the image from a file that embeds it on demand (~1 ms); the app may keep
thumbnails in its own cache (`thumb_path`).

### Tracks

`tracks` holds Summit's metadata: title, artist, album artist, album, remixer, composer, genre, label, year,
track/disc number, grouping, comment, artwork, duration; the effective musical values (`bpm`, `key` in
Camelot, `lufs`); `preview_ms` (the audition point); `hidden` (removed by the user; the file stays).

- The **file's tags are the initial import**: a new file fills every field. When a file's tags change later, the
  scanner updates only fields the user hasn't edited: `edited` is a JSON array of field names the user changed
  (`library::update_track` maintains it; setting a field to `null` clears it and forgets the edit). Tags missing
  in the file fall back to the folder layout (Artist/Album/Title), like the legacy scanner.
- Search: `tracks_fts` (FTS5, external content, unicode61 with diacritics removed, 2- and 3-char prefix indexes)
  over title, artist, album, remixer, genre, label, comment, kept in sync by triggers. Every typed word is a prefix
  match (`"dua lip"` finds Dua Lipa).

### Analysis

| table | what |
|---|---|
| `analysis_state` | one row per (track, kind): `status queued/running/done/failed`, analyzer `version` of the stored result, `priority`, `input_hash` (the `content_hash` analysed), attempts, error, timings. It is the job queue **and** the "why isn't this analysed?" view |
| `beatgrids` | up to one grid per (track, `source`): `bpm`, `first_beat_ms` (first downbeat), `beats_per_bar`, `markers` (dynamic tempo), `confidence`, `is_active` (exactly one active per track: partial unique index) |
| `track_keys` | up to one key per (track, `source`), Camelot, confidence, alternatives |
| `loudness` | integrated LUFS, true peak, LRA |
| `waveforms` | per (track, `resolution` overview/detail/hires): `format` (e.g. `rgb3band_u8`: low/mid/high byte per bin), `bins_per_second`, data |
| `segments` | phrases and sections (`level`), `kind` intro/verse/chorus/build/drop/break/bridge/outro/other, energy, confidence, `source` |
| `analysis_blobs` | anything else an analyzer keeps (onset envelopes, band energies for the auto-scripter …), by (track, kind) |

Downbeats are not stored separately: they follow from the active grid (`first_beat_ms`, markers' `beat_in_bar`).

**Dynamic grid markers** (`beatgrids.markers`, NULL = static grid) are packed 16 bytes each, little-endian:
`f64 position_ms`, `f32 bpm` (tempo from this marker to the next), `u8 beat_in_bar` (1-based), `u8 flags`
(bit 0 = placed or moved by the user, bit 1 = anchor pinned to a transient, bit 2 = low confidence from this
marker to the next: no clear hits, rubato, a bridged drumless span), `u16` reserved. Rust:
`library::{pack_markers, unpack_markers, TempoMarker, MARKER_UNSURE}`; per-beat grids of a 6-minute track are ~12 KB.

**Static and dynamic grids** (migration 2, `sync_grids`). The analyser stores both in its one `analyzed` row:
`markers` = the dynamic grid (tempo segments, or one marker per beat, each at the beat's time with the tempo to the
next), `bpm` = its representative tempo, `first_beat_ms` = its first downbeat; and `static_bpm`,
`static_first_beat_ms`, `static_confidence` = the constant grid (one tempo from that downbeat; `Beatgrid::static_grid`).
A constant track stores no markers and may leave the static columns NULL (the row itself is static). `put_grid`
rules are unchanged: user and imported grids win. `tracks.sync_grid` (`static` | `dynamic` | NULL = setting
`perform.sync_grid`) is the track's remembered Perform choice (`app.perform_sync_grid {id, mode}`).
`app.perform_track` returns `grids` for the engine's `set_grids`: dynamic = the active grid if it has markers, else
the analysed dynamic grid unless the active grid is the user's; static = the active grid if it has no markers, else
its static columns, else null (the engine fits a constant grid to the dynamic one).

#### Manual tempo, grid and key (rekordbox-style grid edit)

The analyzer can be wrong; the user must be able to fix BPM, grid and key by hand and never lose that fix.

- **Fields.** Every grid and key row has `source` = `analyzed | user | imported` (`imported_from` says where:
  `legacy`, `file_tags`, `rekordbox`, `soundswitch`). Markers additionally carry the per-marker *user* flag.
  `tracks.grid_locked` / `tracks.key_locked` protect the track; `tracks.bpm_source` / `key_source` say which row
  is showing.
- **Rules** (`library::put_grid` / `put_key`, used by the job queue for every analyzer result):
  - a `user` grid/key is always activated and locks the track;
  - an `analyzed` result is **stored** (replacing the previous analyzed row) but **activated only if** the track
    isn't locked and no user **or imported** row is active — so re-analysis never overwrites a user's grid nor the
    imported rekordbox BPM/key the user mixes with (decided 2026-12-18), and the newest analysis is always
    available alongside it (`reset_grid` / `reset_key` switch a track to it);
  - an `imported` value is activated only if nothing (or another imported value) is active.
- **Reset to analyzed**: `library::reset_grid(track, discard_user)` / `reset_key` — unlock, activate the
  analyzed row; the user's row is kept (switch back with `activate_grid(track, "user")`) unless discarded.
- **Lock** (`set_grid_locked(true)` / `set_key_locked(true)`) on an analyzed or imported value adopts it as the
  user's (copies it to a `user` row), so "this is right, keep it" survives later analyzer versions.
- **Edit operations** (shift grid, tap tempo, half/double, set downbeat, add/move a tempo marker) are the
  Analysis agent's: they compute a new `Beatgrid` and save it with `put_grid(track, "user", …)` (API
  `grid.set`). Shows record the grid they were timed against (`shows.grid_id`), so a grid edit can flag a show
  for regeneration.

### Cues and loops

`cues`: `kind` = `load` (the CUE point a deck parks on; at most one per track), `memory`, `hot` (`slot` 0–7 =
A–H, unique per track); `end_ms` set = a loop (hot loop / memory loop); name, colour (#rrggbb), `source`
(user / analyzed / imported). CHECK: a hot cue has a slot, nothing else does.

**Auto cues** are `source = 'analyzed'` (the UI says "Auto"; the `structure` analyzer, perform/analysis/src/cues.rs).
`library::put_auto_cues` replaces only the track's previous auto cues and never a user / imported one (a taken
hot-cue slot or load cue makes the auto one skip; INSERT OR IGNORE guards races). Accepting one makes it `user`
(`cues.accept {id, ids?}`); `cues.clear_auto {id, ids?}` removes them; `cues.auto {id}` regenerates now
(`Queue::run_now`, also `analysis.run_now {id, kinds}`). `app.cues.put` (the deck) keeps the source, name and
colour of a cue it sends back unchanged. `segments.list {id}` returns phrases and sections.

### Playlists, likes, history

- `playlists` is one tree: `kind` = `folder | playlist | smart`, `parent_id` (folder; NULL = root), `position`
  (REAL, so a move between two siblings needs no renumbering), `smart` rules (JSON), `origin` (where it came
  from: legacy ids, rekordbox path), `export` flag, `version` (optimistic concurrency for edits from the phone:
  `update_playlist(…, expect_version)` fails if someone else changed it). The tree has rekordbox's shape, so an
  export is a walk.
- `playlist_items (playlist_id, position, track_id, added_at)`; reordering rewrites the list in one transaction
  and keeps each track's `added_at`.
- `likes (track_id, created_at)`.
- `sets`: a DJ set / practice session / listening session (venue, start, end, notes). `plays`: every play
  (`context` listen/deck/preview, client, seconds heard, `set_id`, deck) — a set's tracklist is its plays.

### Smart playlists (migration 3, `src/smart.rs`)

A playlist with `kind = 'smart'` keeps its rules in `playlists.smart` as `{"v": 1, "root": node}`; its tracks are
whatever the rules match **now** (visible tracks whose file is present, newest first). A node is a group
`{"op": "and"|"or", "not"?: true, "rules": [...]}` or a rule `{"field": ..., "not"?: true, ...}`; fields: `tag`
("Category:Name", includes tags under it, confirmed only), `genre artist title album label comment` (contains / is),
`bpm year plays` (min / max), `key` / `file_type` (values), `added` (days), `last_played` (days or never),
`played_tonight` (hours, default 12; previews don't count), `liked`, `has_stems` (the stems cache: FNV key of
path|size|mtime_ns with a meta.json), `has_show`, `lossless` (aif/aiff/wav/flac, or m4a/ALAC ≥ 500 kbit/s),
`in_pair` (any pair, or with one track). There is no star rating: rekordbox's stars are off limits; `liked` is the
closest. Unfinished rules (no tag / key / type picked) don't narrow; an empty group matches everything; unknown
fields are refused at the write.

- The whole tree compiles to one `SELECT ... WHERE` (`smart::compile`); NOT wraps `COALESCE(expr, 0)` so a NULL
  (no BPM) is a definite "no". Indexes added for it: `tracks(bpm)`, `tracks(year)`, `tracks(key)`,
  `plays(track_id, at)`, partial `track_tags(tag_id, track_id) WHERE status = 'confirmed'`.
- Every reader sees the live result: `library::playlists` (count), `library::playlist_track_ids` (so the rekordbox
  XML and CDJ USB exports write a static snapshot), `library::list_tracks {playlist_id}`, `compat::playlists`
  (`kind: "smart"`, `data.rules`, `ids` = the matches; the phone gets them as a plain list to play). Sending `ids`
  for a smart playlist is refused; `data.rules` replaces the rules.
- "Why": `smart::explain` gives ✓/✗ per editor line for one track. API: `app.smart.preview {rules}` →
  `{count, ids, ms}`, `app.smart.explain {rules, id}`, `app.smart.fields` (taxonomy, keys, types, year / BPM span).
- Speed (release, `examples/smart_bench.rs` on a scratch copy of the real library, 4,046 tracks): nested
  "House AND (vocal OR acapella OR female vocal) AND NOT played tonight" 1.25 ms; "BPM 120–128 AND lossless AND NOT
  year ≤ 2000" 0.73 ms; a 3-way OR matching 4,044 rows 1.6 ms; "has stems OR light show OR pair" 3.1 ms (reads the
  stems cache directory); `app.playlists` with 86 playlists 2.3 ms. `tests/smart_pairs.rs::rule_query_is_fast` asserts
  < 20 ms on a synthetic 4,044-track library (3.2 ms there).

### Pairs: "Mixes well with" (migration 3, `src/pairs.rs`)

`pairs (from_track_id → to_track_id, status, source, note, exit_ms, entry_ms, exit_cue, entry_cue, evidence)`:
two tracks the DJ says blend well, directional (A playing, B coming in), unique per direction, gone with either
track. `source` = `user` (track menu, ⌥-drag one track onto another) | `perform` (one tap while two decks play:
records A's position when B came in and B's start) | `history`. Cue references are text (`hot:C`, `load`,
`memory:<name>`) because cue rows are rewritten on every save.

- **Only the DJ makes pairs.** `pairs::suggest_from_history` looks at recorded sets' deck plays and adds
  `suggested` rows for transitions where B started on another deck while A was still heard (evidence: set, times,
  overlap). A suggestion is never a pair (not in `confirmed`, not matched by `in_pair`) until confirmed;
  `dismissed` keeps it from coming back. No key or tempo guesses, ever.
- API: `app.pairs.all` → `{pairs, suggestions}`, `app.pairs.track {id}`, `app.pairs.put {from, to, note?, ...,
  created_at?}` (upsert; undo of a delete passes `created_at`), `app.pairs.update {pair, ...}` (null clears),
  `app.pairs.delete {pair}` (returns the row for undo), `app.pairs.status {pair, status}`, `app.pairs.scan`.
- Sync: `changes` gets `pair` entries (triggers), so a device can pull them; the phone is playback only and doesn't
  ask for them today. Export: rekordbox XML and the CDJ USB have no pair concept, so pairs stay in Summit.

### Tags (Genre / Beat / Sound / Components)

The taxonomy from the memory rules: rekordbox My Tag has 4 columns, and Summit's categories map onto them
(`tag_categories.rb_column`): Genre → Genre; Beat, Feel → Beat; Mood, Texture, Era, Edit → Sound; Vocals, Lead →
Components. `tags` (name, parent — e.g. Deep House under House —, CLAP prompt, colour, order), `track_tags`
(`status` confirmed/rejected/suggested, `source` user/known/rule/model/imported, weight). Energy is not a
category. Export never writes rekordbox's star rating or colour.

Note: the current (uncommitted) Python `db.py` drops the tagging tables on its next start, after a backup. The
copy imported here still had them, so they came across; deleting them from the new database is one statement
if the user confirms tagging is gone for good.

### Embeddings and the map (perform/ml, in-process; see perform/ml/ML.md)

`embeddings (track, kind, model, dim, vec)` (clap, effnet, rhythm, …), `embedding_windows` (per-window CLAP
vectors with offsets), `map_spaces` (clap/effnet/combined: which kinds, UMAP params), `map_points` (2D `x,y`
and 3D `x3,y3,z3`, cluster, family, per space), `map_regions` (cluster/family names; `label_source` user/auto),
`similarity_judgments` (odd-one-out answers), `external_meta` (cached Discogs / Last.fm / MusicBrainz lookups,
rhythm features, the rekordbox collection attributes, as JSON).

`summit_ml` (analyzer `embed` on the job queue) writes `embeddings` (clap, effnet), `embedding_windows` and
`map_points` for new tracks (placed next to their neighbours; existing points never move). No Python worker.

### Lighting

| table | what |
|---|---|
| `fixture_profiles` | manufacturer/model/mode, `kind` (par, bar, moving_head, strobe, fog …), channel layout (JSON, `perform_lighting::venue::Channel`), physical data for the 3D stage (beam angle, pan/tilt range, pixels, size) |
| `venues` | name, `source` (user / soundswitch import), default flag, `stage` geometry (JSON) for the 3D view |
| `fixtures` | per venue: profile, name, universe, DMX address, stage order, 3D position (m) and rotation (°), pan/tilt inversion |
| `fixture_groups` + `fixture_group_members` | named, ordered groups (`all`, `wedges`, `bars` …) — show tracks address groups by name; chase order = member order |
| `dmx_outputs` | per venue and universe: Art-Net / sACN / Enttec / Control One, target, **enabled = 0 by default** (real output only when the user turns it on) |
| `show_styles` | generator presets: style + parameters (energy, palette, strobe, movement, chase speed …), built-in and the user's |
| `shows` | per track, **versioned**: every generate / edit / import adds a row (`version` 1, 2, 3 …, `parent_id` = edited from), `source` generated/edited/imported, style + params + generator + version + seed (reproducible), `schema_version`, the beatgrid it was timed against, `data` = the Show JSON (perform/LIGHTING.md), `is_active` (one per track) |
| `scenes` | named looks (per group colour/intensity/effect, JSON) for manual firing |
| `cue_stacks` + `cue_stack_steps` | ordered scenes with fade and trigger (go, after ms/beats, next phrase); mode manual/loop/beat |

The venue editor and the lighting crate exchange a venue as one document (`library::VenueDoc`:
fixtures with profile + patch + placement, groups by fixture name); `put_venue` stores it normalised.

### Controllers

`controllers` (kind djcontrol_mix / control_one / xdj_az / prodj_link / midi / hid, how to recognise it:
port name, USB vid:pid, serial, player number; its mapping), `controller_mappings` (built-in or user, per
controller kind), `mapping_bindings` (input `midi:1:cc:33` / `hid:…` → action `deck.play`, `light.strobe`,
`light.scene` …, params, mode momentary/toggle/absolute/relative) — MIDI learn writes rows here.

### Devices and sync (phone / JM21)

`devices` (phone, DAP, USB; `sync_cursor`), `device_tracks` (wanted / present / removing, with the hash
copied), `device_playlists`. `changes` is an append-only change log filled by triggers on tracks, playlists and
likes; a device asks for `changes.since(cursor)` (latest op per entity) and acknowledges the new cursor. This is
what lets the phone API move from the Python server to the core incrementally.

### Export (rekordbox XML / CDJ USB)

`export_targets` (kind rekordbox_xml / device_usb, location, USB volume UUID, settings), `export_items` (per
target and track: remote id/path and a hash of what was written — re-export only what changed),
`export_runs` (history with stats and errors for the UI).

### Downloads (migration 4, `src/downloads/`)

The Downloads page: what is in the DJ's SoundCloud / Bandcamp lists that is not in the library, and the way in
(download → staging → clean up → hand-off to Apple Music → imported). The services themselves are perform/sources;
the app passes its `RemoteTrack`s to `downloads.ingest`.

- `dl_sources`: a followed list (`service`, `kind`, `ext_id` = the service layer's collection id), `playlist_name`
  (the Summit playlist new tracks from it go to; default "SC · <name>" / "BC · <name>"), `last_checked_at`,
  `last_error` (a failed check keeps the last good content).
- `dl_items`: one remote track (`UNIQUE(service, ext_id)`; an album is one item per track, `ext_id` =
  `"<album id>#<n>"`). `availability` (ready / needs_you / unavailable / to_buy), the user's decisions (`ignored`,
  `carted`), and the pipeline: `stage` (queued / downloading / staged / handed / imported / failed), `staged_path`
  + `staged_hash` + `staged_size`, `edit` (clean-up JSON: title, artist, mix, album, playlists, art_path),
  `handed_at` / `handed_path`, `imported_at`, `track_id`, `batch` (one hand-off).
- `dl_item_sources`: which lists an item is in (with its position).
- `dl_verdicts`: the DJ's corrections to matching: (item, library track uid) → `same` / `different`. They win over
  the matcher for good.

Why this shape: the delta is computed, never stored (`downloads.delta` matches every item against the library
each time, about 0.02 ms per item), so a track added to the library by any route shows as "already have" at once.
Only what cannot be recomputed is kept: decisions, corrections and where a download is in the pipeline.

Rules the code holds (tests in `tests/downloads.rs`):

- Tags and artwork are written only into files inside the staging folder (`guard_staged`: canonical path, regular
  file). The staging folder may not overlap a watch folder.
- Hand-off is one `rename` into the folder the caller names, never replacing a file. Nothing else is ever written
  outside the data folder; nothing already in the library is opened for writing.
- An imported file is recognised by content hash + size (the scanner's own), else by a strong metadata match among
  files first seen after the hand-off. Then: Summit playlists, analysis queued at priority 50 (ahead of the backlog).
- Music's "Not Added" folder is noticed and reported as a failure with the reason.

Methods: `downloads.sources|source.put|source.remove|ingest|delta|decide|stage|edit|carted|folders|staged_file|
discard|handoff|reconcile|batch|explain`.

## Rust API

- `Core::open(db_path)` → `core.db` (`Db::read(|conn| …)`, `Db::write(|tx| …)`), `core.scanner`
  (`scan_all`, `scan_folder(_with)(id, force)`, `progress`, `options`), `core.analysis` (`Queue`),
  `core.start_watching()` / `stop_watching()`.
- `library::*`: `list_tracks(ListQuery)`, `track`, `update_track`, `set_hidden`, `set_like`, `record_play`,
  grids/keys (`put_grid`, `activate_grid`, `reset_grid`, `set_grid_locked`, `put_key`, `activate_key`,
  `reset_key`, `set_key_locked`), `cues`/`set_cues`, playlists (`playlists`, `create_playlist`,
  `update_playlist`, `delete_playlist`, `set_playlist_tracks`, `add_to_playlist`), watch folders, shows
  (`put_show`, `activate_show`, `shows`, `show_data`), venues (`put_venue`, `venue`), `counts`,
  `changes_since`, `encode_rows`.
- `jobs::Analyzer`:

  ```rust
  pub trait Analyzer: Send + Sync {
      fn kind(&self) -> &str;            // "beatgrid", "key", "loudness", "waveform", "structure", …
      fn version(&self) -> u32;          // bump → older results are re-queued (enqueue_outdated)
      fn wants_pcm(&self) -> bool { true }   // false → Input::Path (read-only!)
      fn run(&self, input: Input<'_>, cx: &Context<'_>) -> Result<Output, String>;
  }
  ```

  `Input::Pcm(&Pcm)` (interleaved stereo f32 at the file's rate, decoded **once per track** for all queued
  analyzers) or `Input::Path`. `Context` has the track (id, uid, path, duration, current bpm hint) and a cancel
  flag. `Output`: `Beatgrid`, `Key`, `Loudness`, `Waveforms`, `Segments`, `Preview`, `Blob`, `Many`, `Nothing`;
  stored with the override rules above. Register analyzers before `Queue::start(workers)`; `enqueue(tracks,
  kinds, priority, force)` (empty = all), `run_until_empty()` for tests/CLI, `status()` for the UI.
  The queue survives restarts (rows left `running` by a crash go back to `queued`). A changed file (new size at
  the same path) re-queues its analysis.

## JSON methods (`api::call`, `sc_call`)

`status`, `methods`; `tracks.list|get|update|hide|like`; `grid.list|set|activate|reset|lock`;
`key.list|set|activate|reset|lock`; `cues.get|set`; `playlists.list|create|update|delete|tracks|set_tracks|add`;
`plays.record`; `folders.list|add|remove`, `scan.start|progress`, `watch.start|stop`;
`analysis.enqueue|status|start|stop`; `shows.list|get|put|activate`; `venues.get|put`; `changes.since`;
`legacy.import`; `app.smart.*`, `app.pairs.*` (above). Params are a JSON object (tracks by `id` or `uid`); replies are `{"ok": …}` or
`{"error": "…"}`. Adding a method never changes the C ABI.

## C ABI and Swift

`sc_abi_version`, `sc_open(path)`, `sc_close`, `sc_call(h, method, params_json)`, `sc_tracks(h, query_json,
&len)` (binary listing), `sc_artwork(h, id, &len)`, `sc_waveform(h, track_id, resolution, &bins_per_second,
&len)`; strings/bytes freed with `pe_string_free` / `pe_bytes_free`; `pe_last_error` for failures.

The library listing uses a compact binary row format instead of JSON because Swift's `JSONDecoder` needs ~50 ms
for 4k rows. **"SCT1"**: magic, `u32` row count, then per row `i64 id, i64 added_at, i64 duration_ms (-1 none),
i64 artwork_id (-1 none), f64 bpm (NaN none), f64 lufs (NaN none), i32 year (0 none), u8 flags (1 missing,
2 liked, 4 has_show)` and 8 strings (uid, title, artist, album, genre, label, key, path) as `u32` length
(`0xFFFFFFFF` = none) + UTF-8.

`SummitCore` (Swift) wraps it all with Codable models (`CoreTrackRow`, `CoreTrack`, `CoreBeatgrid`,
`CoreCue`, `CorePlaylistNode`, `CoreWatchFolder`, `CoreStatus`, …) and typed methods (`tracks(_:)`,
`track(id:)`, `updateTrack`, `setGrid`, `resetGrid`, `lockGrid`, `setKey`, `setCues`, `playlists()`,
`setPlaylistTracks`, `addWatchFolder`, `scan`, `startWatching`, `enqueueAnalysis`, `putShow`, `artwork(id:)`,
`waveform(trackID:)`, `importLegacy`, plus a generic `call(_:_:as:)`).

## Android

`perform_jni` depends on `perform_engine` only; the core lives behind the `core` feature of `perform_ffi`, which
Android doesn't link. The crate itself is portable (bundled SQLite, `notify` with FSEvents on macOS and inotify
elsewhere), so the phone could embed it later, but the phone is a player that syncs from the Mac
(`changes.since`), so it doesn't need to.

## Legacy import (`legacy::import`, API `legacy.import`)

Reads a **copy** of `~/summit/data/summit.db` (opened `immutable=1`, so nothing is written next to it) into an
empty core database. Mapping:

| legacy | core |
|---|---|
| `tracks` | `files` (path, hash, size, mtime → ns, format, duration, missing) + `tracks` (old id → `uid`, title, artist, album, genre, year, duration, audition → `preview_ms`); BPM → an `imported` grid (`imported_from = legacy`, first beat unknown), key → an `imported` Camelot key — they stay active; Summit's analysis is stored next to them |
| library root | a watch folder (`~/Music/Music/Media.localized`, read-only) |
| `skipped` | `files` with status `skipped` |
| `loudness` | `loudness` + `tracks.lufs` |
| `rb_tracks` (collection export attributes) | `external_meta('rekordbox')`; label, remixer and comment fill empty fields; rekordbox's `AverageBpm` / `Tonality` replace the legacy BPM / key as the imported values (`imported_from = rekordbox`), as the Python app showed them |
| `ext_meta` | `external_meta` (Discogs, Last.fm, MusicBrainz, rhythm) |
| `vectors` (clap, effnet, rhythm) / `clap_windows` | `embeddings` / `embedding_windows` (Discogs `styles` vectors left behind: the Python app removed them) |
| `layouts` + `layouts3d` | `map_points` (2D + 3D); `clusters`/`families` → `map_regions` (only user-given names kept, like the Python app) |
| `folders` + `playlists` + `playlist_tracks` | one `playlists` tree (folders nested, order kept, `version` kept, legacy ids in `origin`) + `playlist_items` |
| `likes`, `plays`, `triplets` | `likes`, `plays` (context listen), `similarity_judgments` |
| `tags`, `track_tags` | `tag_categories` (with the rekordbox column), `tags` (parents), `track_tags` |
| `perform_cues` (if present) | `cues` (load point + hot cues A–H) |
| `data/lighting/shows/*.json` (if given) | `shows` (version 1, active) |

Not brought across: `tag_evidence`, `mb_cache`, `label_snaps`, `ext_playlists`, `rb_meta`, `train_sources`
(classifier evidence and caches the Python app removed or rebuilds).

After the import, a forced scan (`scan.start {force: true}`) re-reads every file once (~2.5 s for the real
library) to fill album artist, remixer, label, track numbers and artwork from the files; user edits are kept.

### Result on a copy of today's data (2026-12-17)

| what | source | core |
|---|---:|---:|
| tracks | 4035 | 4035 |
| tracks with BPM / key | 4035 / 4035 | 4035 / 4035 |
| missing tracks | 1 | 1 |
| skipped files | 34 | 34 |
| loudness | 4034 | 4034 |
| rekordbox attributes | 3943 | 3943 |
| external lookups | 13421 | 13421 |
| embeddings (clap+effnet+rhythm) | 12104 | 12104 |
| embedding windows | 24196 | 24196 |
| map points | 12102 | 12102 |
| map regions (cluster / family) | 64 / 48 | 64 / 48 |
| playlist folders | 8 | 8 |
| playlists / entries | 86 / 3465 | 86 / 3465 |
| likes / plays / judgments | 18 / 29 / 19 | 18 / 29 / 19 |
| tags / track tags | 102 / 12488 | 102 / 12488 |
| cues | none in the source | — |

Import: ~1.7 s. A first scan of the real library afterwards: 4081 files seen, 4062 unchanged, 11 new (added since
the legacy scan), 3 moved/renamed (kept their tracks), 1 skipped, 1 unreadable; 0.1 s. Rescan with nothing
changed: ~45 ms. Forced re-read of all tags and artwork: ~2.4 s.

## Speed

Release build, M-series Mac:

| query | rows | time |
|---|---:|---:|
| Rust `list_tracks`, all, by date added | 10 000 (synthetic) | 6.4 ms (debug 9.6) |
| … sorted by artist | 10 000 | 9.3 ms |
| … FTS search "acid ware" | 1 667 | 2.1 ms |
| Swift `SummitCore.tracks()` end-to-end (Rust query + SCT1 + Swift structs) | 12 104 | 15 ms |
| Swift, search "house" | 2 851 | 4.8 ms |
| Swift, real library | 4 034 | 4.3 ms |
| playlist (437 tracks) | 437 | 0.6 ms |
| playlist tree | 94 nodes | 0.2 ms |
| track detail | 1 | 0.1 ms |

`tests/speed.rs` asserts the 10k listing, sorted listing and search each stay under 20 ms.

## The app on the core (switched 2026-12-18)

- `mac/scripts/build-engine.sh` builds `perform_ffi --features core` (which also links `summit_analysis` and
  registers its analyzers on the queue in `sc_open`); `CPerformEngine/module.modulemap` includes `summit_core.h`;
  `PerformEngine` is compiled with `SUMMIT_CORE`.
- `mac/Sources/SummitCoreKit`: `CoreModel` (paths, first-run import from a copy of `summit.db` through SQLite's
  backup API, forced scan, watching, `analysis.queue_missing` + 2 background-priority workers, daily backups in
  `data/backups/core/`, keep 7), `CoreBackend` (answers the stores' API paths in-process with the `app.*` methods
  of `src/compat.rs`, the Python service's JSON shapes; helper paths with track indices are translated between the
  helper's order and the core's), `HelperBridge` (phone: pull from the helper always, push Mac edits to it only
  when the user turns it on). UI: Settings › Library database.
- Database path: `~/summit/data/summit-core.db` for the real app only; tests and test servers must pass
  `SUMMIT_CORE_DB` (see `CorePaths.resolve`); snapshots run on a temp copy. (`SUMMIT_CORE=0` is gone with the helper.)
- Native now (perform/ml, `ml.*` methods, `NativeSoundServices`): CLAP text search, Discover / similar / suggest,
  embeddings of new tracks and their map placement. Device / phone sync is perform/server; loudness is core analysis. The Python helper was retired on 2026-12-18.
- `SoundServices` (SummitKit): vibe search, similar, suggest, Discover by uid; `NativeSoundServices` is the only
  implementation (`PythonSoundServices` and `HelperBridge` were deleted 2026-12-18).
- `app.*` methods: `app.library|playlists|playlist.create|update|delete|folders|folder.create|update|delete|like|
  play|track_info|perform_track|cues.get|cues.put|genres|rename_region|search|set_legacy`; plus `db.backup`,
  `db.report`, `settings.get|set`, `analysis.queue_missing|failures|track`.
