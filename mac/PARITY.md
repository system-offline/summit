# Summit for Mac — feature parity checklist

> **Historical.** The web UI, the Python service it describes (`SUMMIT_SERVER`, port 8766, `src/summit`) and the
> Windows client were deleted on 2026-12-18; the app now runs everything in-process (ARCHITECTURE.md). Paths and
> commands below refer to that retired code (git history).

Source of truth: the **working tree** of `~/summit` on 2026-12-17 (uncommitted work included; HEAD = `499af4f`
"MusicBrainz lookups, and originals for remixes and edits"). Every user-visible feature of the retired web UI
(`src/summit/web/`) is listed here as a checkbox; a native screen is done when every box in its area is ticked or
explicitly marked *dropped with the user's OK*. Read `ARCHITECTURE.md` first.

**Markers**
- **[WT new]** — exists only in the working tree (not in HEAD). Build it.
- **[WT changed: …]** — differs from HEAD; build the working-tree behaviour.
- **[HEAD only, removed in WT]** — existed at HEAD, removed by the in-progress work. Do **not** build; listed so nobody
  "restores" it by copying old code or old docs (NEXT.txt still describes some of it).
- `[web-only: retire]` (API inventory) — a route that only serves the web UI/pywebview; the Mac app does not need it.
- Endpoints are relative to the service (`SUMMIT_SERVER`, default `http://127.0.0.1:8766/`).

Areas follow the agent split: 1 Shell · 2 Map · 3 Library/Search/Discover/Liked · 4 Playlists + Tree ·
5 Tagging/rekordbox/loudness/health · 6 Sync/Devices + Settings · 7 Perform. Then: API inventory, i18n, Windows app.
The working tree vs HEAD summary is directly below; per-item markers are in each area.

## Working tree vs HEAD — the big picture

The in-progress (uncommitted) work changes the product, not just the UI. Builders must follow the working tree:

- [ ] **Summit's own tagging is gone.** `tags.py`, `taxonomy.py`, `known.py` (Discogs / Last.fm lookups + resolve),
  `musicbrainz.py`, `label.py` (auto cluster names), `rbsync.py` and `web/tag.html` are deleted. `db.py` drops the
  tables `tags`, `track_tags`, `tag_evidence`, `ext_meta`, `mb_cache` on connect (`drop_tagging`), no longer stores
  EffNet `styles` embeddings, and `families`/`clusters` lose their `styles`/`vibes` columns. **[WT changed]**
- [ ] Tagging now means **rekordbox My Tags status, read-only**: new `web/tagging.html` + `rbtagging.py`, served by
  `GET /api/rekordbox/tagging`. The sidebar item is relabelled "Tagging" (`mode.tagging`) and no longer a map mode. **[WT new]**
- [ ] Removed routes: `/api/search/tags`, `POST /api/tags`, `/api/tags/info`, `/api/tags/keys`, `/api/tags/run`
  (POST/DELETE), `/api/tags/resolve`, `/api/tags/versions`, `/api/tags/why`, `/api/tags/source`, `POST /api/vibes`,
  `/api/rekordbox/tags`, `/api/rekordbox/tags/sync`, `/api/rekordbox/tags/restore`. **[HEAD only, removed in WT]**
- [ ] Added routes: `GET /api/track/info` (replaces `/api/tags/why` for Track info), `POST /api/rekordbox/restore`,
  `GET /api/rekordbox/tagging`, `POST`/`DELETE /api/rekordbox/mirror` (rekordbox playlists mirrored as Summit
  playlists in a "rekordbox" folder). **[WT new]**
- [ ] `/api/library` no longer sends per-track tags. **[WT changed]**
- [ ] Map regions/subregions ("families"/"sub-clusters") have **no automatic names** any more: a label is either the
  name the user gave (`label_source='user'`) or NULL. `summit label` CLI is gone. **[WT changed]**
- [ ] `summit update` = scan → analyze → layout (→ loudness); no tag lookups. CLI `summit tags …` removed;
  `summit rekordbox lock` added. **[WT changed]**
- [ ] **Perform** (decks/mixer, `web/perform.html`, `perform.js`, `perform.py`, `perform_fake.py`, Rust `perform/`) is
  entirely new and untracked, with a sidebar item. **[WT new]**
- [ ] Wi-Fi card sync (`sync/wifi.py`) is new; FiiO card sync, `sync.html`, `playlists.html`, `lan.py`, `export.py`
  changed. Android `CardSync.kt` etc. changed alongside. **[WT new / WT changed]**
- [ ] The look is Ice Wire only (look switcher removed back in 2026-11-24; `shared.css` changed again in WT).
- [ ] **The working-tree web UI is half-migrated: do not use it as a live reference for removed features.** `core.js`,
  `index.html`, `map.html` and `search.html` still call ~14 removed routes (`/api/tags/*`, `/api/vibes`,
  `/api/search/tags`, `/api/rekordbox/tags*`) and the colour menu reads `d.tags` that `/api/library` no longer sends
  (likely throws at startup). The replacements `/api/track/info` and `/api/rekordbox/restore` exist server-side but no
  page calls them yet. Read the code; port only items not marked HEAD-only.

## Decisions (coordinator, 2026-12-17) — builders follow these

1. **Port the working tree, not HEAD.** Skip everything marked [HEAD only, removed in WT]. Map tag panels and tag colour
   modes are dropped for now (no backend); colouring by rekordbox My Tags can come later from `/api/rekordbox/tagging`.
2. **rekordbox lock, backups and blocked writes** move to the Tagging screen (read via the existing rbguard endpoints;
   never unlock on your own — the lock toggle is the user's).
3. **Perform cues:** the Perform agent adds `PUT /api/perform/cues/{track_id}` in `src/summit/perform.py` (new route in
   that file is fine) and saves from the Mac app.
4. **Remote server:** show a clear "only on the Mac that runs Summit" state for local-only features when
   `SUMMIT_SERVER` isn't local.
5. **Add:** drag and drop (tracks → playlists, decks, new playlist; reorder) everywhere it's natural; "Install/Start
   Summit service" from the app. **Skip:** QR pairing (keep the 6-digit code).
6. **Japanese stays.** Native strings come from `i18n.js` (live keys only) into a Swift string table with the same
   key names; language set in Settings (`summit.lang` equivalent in UserDefaults), default English. Perform gets
   Japanese too.

7. **Cluster names (QA P1-2, 2026-12-17):** clusters are named automatically from their most common genre (rekordbox
   genre, else the file's genre tag): "Family"-level names for top-level families (e.g. "Deep House"), "Genre · Genre"
   for sub-clusters. The user's own renames always win. "Region n" only when there is no genre data.
8. **Map toolbar (QA P1-3):** plain names with tooltips: CLAP → "Sound", EffNet → "Style", Combined → "Both"; the label
   toggles show a visible on/off state.
9. **Tagging → "rekordbox" (QA P1-4):** the screen is renamed "rekordbox" (sidebar and title, English and Japanese); its
   tab reads "Untagged n"; the status chip reads "rekordbox is open · writes locked", with tooltips.
10. **Perform and the player bar (QA P1-1):** on Perform the player bar becomes a slim strip for both decks; never a second
    audio path while Perform is active. **Double-click plays** in lists (Mac convention); single click on map stars.

## Open decisions for the coordinator / user (resolved above)

- [ ] Map: Track panel Tags/Suggested/Styles, Selection "Common tags / Tag all / Teach a vibe", "tagged" and per-tag colour
  modes have no backend in WT — drop, or source from rekordbox My Tags (`/api/rekordbox/tagging`)? (area 2, 5)
- [ ] rekordbox lock row, backups list and blocked-writes list lived in the removed Tools › My Tags section — needs a new
  home (Tagging screen suggested). (area 5)
- [ ] Perform cues: `/api/perform/cues/{track_id}` is GET-only; saving currently happens inside `perform.py` state polling.
  A write route (PUT) is needed once the engine runs in-process; `perform/ffi` does not exist yet. (area 7)
- [ ] All `/api/sync/*`, `/api/lan/*` admin and `/api/perform/*` refuse non-local callers: the app needs a clear
  "desktop only" state if `SUMMIT_SERVER` is remote. (area 6)
- [ ] Not in the web UI but expected by ARCHITECTURE.md: drag tracks onto playlists/decks, QR pairing (today a 6-digit
  code), `summit service install` from the app. Decide which to add. (areas 3, 4, 6)
- [ ] Perform page and some shell strings have no Japanese; i18n table still holds strings for removed features (incl.
  unused `rh.*` "Rhythm fingerprints" keys sharing a prefix with library health). (i18n)

## 1. Shell

Sources: `src/summit/web/index.html` (host page), `core.js` (`window.Summit` = `H`: data, player, nav, menus, dialogs, keys), `i18n.js`, `map.js` (`window.S`, the per-frame bridge every mode page loads), `shared.css` (Ice Wire tokens), `settings.html` (Appearance section).

> **WT warning for builders:** the working tree removed the tag system server-side (`/api/tags/*`, `POST /api/tags`, `/api/vibes`, `/api/rekordbox/tags*`, `/api/search/tags`; `/api/library` no longer sends `tags`, `scores`, `styles`, per-track `confirmed`/`rejected`/`auto`), but `core.js` / `index.html` still call or read them (colour menu reads `d.tags`, Track info calls `/api/tags/why`, Tools popup has Tags + rekordbox My Tags sections, `H.setTag`, `H.newVibe`, `H.suggested`). Those shell pieces are dead in the WT. They're listed below as **[HEAD only, removed in WT]** so builders know not to port them. The WT replacement for Track info is `GET /api/track/info?i=` (file fields + loudness only).

### 1.1 Page hosting / app frame
- [ ] One window: header (top bar) · left sidebar · main area · player bar at the bottom (CSS grid `head / side main / player`).
- [ ] Each mode is a separate page loaded lazily in an iframe on first visit and kept alive (state kept when switching): map, tag→`tagging.html`, tree, search, discover, library, playlists, sync, settings, perform. **[WT changed: `tag` now loads `tagging.html` (was `tag.html`); `perform` page added]**
- [ ] Boot state: "Loading library" with blinking cursor until `GET /api/library` resolves.
- [ ] Empty state: no tracks → main area shows `noTracks` text and nothing else loads.
- [ ] Last mode remembered and restored on launch (`localStorage summit.mode`, default `map`; falls back to map if it was `sync` and sync is unavailable).
- [ ] Narrow window (≤1180 px): icon-only sidebar (labels, headings, counts hidden; LED moves to icon corner); map controls lose their text labels.
- [ ] Phone width (≤760 px): search and map controls wrap to their own rows; map controls row scrolls horizontally. (Web-only concern; native Mac can drop, but keep a sane minimum window size.)
- [ ] Remote client mode (page opened from a non-localhost host, e.g. Windows app / Tailscale browser): plays `/stream/{id}` instead of `/audio/{id}`, prefetches next 3 via `POST /api/prefetch {ids}`, logs plays as client `web` (local = `desktop`). Native Mac app = local, so `/audio/` + client `desktop`.
- [ ] Live reload of UI code: polls `GET /api/ui/rev?have=&win=<random id>` every 2 s, reloads when `rev` changes. **Web-only; drop.**
- [ ] Shared data loaded once at start: `GET /api/library` → `tracks[] {id, artist, title, album, dur, ext, bpm (rekordbox BPM preferred), key, audition (s), liked, added, no}`, `spaces{key:{x[],y[],c[],f[],xyz?[[x],[y],[z]]}}`, `clusters{space:[{id,label|null,family}]}`, `families{space:[{id,label|null}]}`, `spaceList[{key,label}]`, `defaultSpace`, `playlists[]`, `folders[]`, `liked[ids newest first]`, `rbPlaylists[]`, `rekordbox{…status}`. Client builds `byId` (id→index). `?lite=1` (phone) omits rekordbox mirrors. **[WT changed: no `tags`, `scores`, `styles`, per-track `confirmed`/`rejected`/`auto`]**
- [ ] Track `cluster`/`family` are per current embedding space (getter reads `spaces[H.space].c/f`).
- [ ] Event bus between host and pages (`H.on/off/emit`): `mode, space, color, 3d, labels, search, query, nav, player, playstate, likes, playlists, tags, clusters, look, lang, libtab, syncdevices, syncconfig, mousedown`. Native equivalent: observable stores.
- [ ] Any popup closes when you click in another frame (each document emits `mousedown`). Native: popovers close on outside click.

### 1.2 Sidebar
- [ ] Sections: **Explore** (Map, Tagging, Tree) · **Library** (Search, Discover, Library, Playlists, Liked, Perform) · **Devices** (Sync) · footer: Settings. Each with icon + label. **[WT changed: "Tag" renamed "Tagging"; Perform entry added (label hard-coded English, no i18n key)]**
- [ ] Active entry highlighted; Library and Liked are the same page told apart by its tab (`libtab` event) — clicking Liked opens library page on the `liked` tab, Library opens `artists` tab.
- [ ] Count badges: Playlists = number of playlists, Liked = number of liked tracks; update live on `playlists` / `likes` changes.
- [ ] Sync device LED: green when a device is connected, yellow/blinking while a sync is busy; tooltip lists connected device names. Polls `GET /api/sync/devices` every 8 s (skipped while window hidden) → `{devices:[{name, connected, busy, …}]}`; broadcasts `syncdevices` to pages.
- [ ] If `/api/sync/devices` returns 403 (not on this Mac) → hide the Devices heading + Sync entry (and Settings' device sections) and stop polling.
- [ ] Clicking an entry pushes a Back history entry before switching.

### 1.3 Top bar: brand, Back/Forward, search
- [ ] Brand: Summit mountain logo + "SUMMIT" wordmark (Ice Wire adds kana "氷" after it).
- [ ] Back ‹ / Forward › buttons, disabled when history empty; tooltips "Back (⌘[ or ⌥←)" / "Forward (⌘] or ⌥→)".
- [ ] History model: up to 100 entries of `{mode, query text, page view state}`; each page registers `{save(), load(state)}` (`H.registerView`); Back/Forward restores mode, search text and page state (open track, selection, zoom, etc.). Duplicate consecutive entries skipped; new navigation clears Forward.
- [ ] Navigation helpers used by all pages: `goTo(i)` (map, centre + open track), `explore(i)` (Tree, plant from track), `open(mode, method, …args)`, `openPlaylist(id)`, `openArtist(name)`, `showPlaylistOnMap(id)`, `sendToDevice(id)` (Sync preselect), Settings `focus(section)` (scroll to `sec-<name>`). All push history.
- [ ] Search box (placeholder: "Search a vibe or a name: “rainy late night”, “acid”, “Daphni”…").
  - [ ] Enter on Map: filters/highlights map in place via `H.search` → `GET /api/search?q=&n=&mode=` → `[{i, score, …}]`; result indices broadcast as `search` event; error → toast.
  - [ ] Enter elsewhere (incl. Tree): opens Search page and runs query (`open('search','run',q)`).
  - [ ] Esc: clears text and search, blurs box (pushes history if text was non-empty).
  - [ ] Box text follows Back/Forward (`query` event).
  - [ ] Stale responses ignored (sequence counter).
- [ ] Search options ⚙ popover: Results count presets 25 / 60 / 150 / 500 + numeric field (1–2000, invalid reverts); Match mode: Names + sound (`both`) / Sound only (`vibe`, CLAP) / Names only (`name`); explanatory hint. Changing re-runs current search. Persisted `localStorage summit.search` = `{n, mode}` (default `{n:60, mode:'both'}`). Closes on Esc / outside click / click in a frame.
- [ ] Map controls in top bar, shown only in map modes (Map: all; Tree: space only):
  - [ ] Embedding space segmented control from `spaceList` (persist `summit.space`; falls back to `defaultSpace`).
  - [ ] 3D toggle (persist `summit.3d` = `'1'`/`''`).
  - [ ] Color select: Sub-cluster / Family / BPM / Tagged vs untagged + optgroups per tag category listing every tag (`tag:<name>`). **[WT: `tagged` and `tag:` options depend on removed tag data — HEAD only]**. Colour not persisted.
  - [ ] Labels toggles: Genres (families) and Subgenres (sub-clusters), independent; both on = follow zoom. Persist `summit.labels` = `{fam, sub}`.
  - (Details belong to Map area 2.)

### 1.4 Tools popup (top-bar "Analysis tools" button) + new-files indicator
- [ ] Button: bars icon + status text; yellow (`todo`) when work pending/running/just finished; icon blinks while a job runs.
- [ ] Status text priority: running library stage "Scanning 12/340" → running tags stage → running loudness stage → "Library updated: reload" after a run this window watched → "{n} to analyze" (unanalyzed/unplaced) or "{n} new files" → nothing (icon only). This is the **new-files indicator**.
- [ ] On launch: `GET /api/pending` → `{new, unanalyzed, unplaced, failed, job:{running, stage, progress:[done,total], log[], code, stopped}}` (counts omitted while a job runs).
- [ ] Polling: every 1.5 s while any job runs, 5 s while popup open or a section is mounted elsewhere; otherwise idle.
- [ ] "Done" / "Failed" messages only shown for runs this window saw running (server keeps finished state).
- [ ] Popup (440 px, scrollable, closes on Esc / outside / frame click) titled "Tools", sections each with a status badge (✓ done · count to do · … running · ! needs you · 🔒/🔓) + title + subtitle. Sections are also mountable inside pages (`H.toolsMount(el, parts)`).
- [ ] **Library** section (`lib`): rows New or changed files / Scanned, not analyzed / Analyzed, not on map yet / Couldn't be read (if any); buttons **Update library ({n})** → `POST /api/update` (stages scan → analyze → layout → label → done, progress bar, Stop → `DELETE /api/update`, state `GET /api/update`), **Check again** (re-`/api/pending`), **Reload** after done; done/failed/stopped messages; log tail (`job.log`) shown while running or on failure.
- [ ] **Phone streaming** section (`stream`): `GET /api/stream/info` → `coverage{low{ready,total}, high{ready,total}}`, `job`, `awake{keep_awake, active}`, `offline{tracks, bytes, budget_mb, oldest_added}`, `tailscale{installed, peers[{name, online, direct, relay}]}`. Shows low/high copy coverage with %, **Make copies ({n})** → `POST /api/stream/run` / Stop `DELETE /api/stream/run`; offline set summary (tracks, GB of budget, oldest added date); collapsible "path" block: keep-Mac-awake row with On/Off → `POST /api/stream/awake {on}`, Tailscale peers (offline / direct / relay via X) with relay warning, "no Tailscale"/"no phone" hints.
- [ ] **Tags / Known tags** section (`tags`): MusicBrainz / Discogs / Last.fm lookup coverage, per-source look-up buttons, Remixes & edits list, resolve, API keys form. Calls `GET /api/tags/info`, `POST/DELETE /api/tags/run[?source=]`, `POST /api/tags/resolve`, `POST /api/tags/keys {musicbrainz, discogs, lastfm}` → `{src:{ok, error}}`. **[HEAD only, removed in WT — endpoints gone; shell still renders the section, which will 404]**
- [ ] **Remixes & edits** dialog (`H.versionsList`, `GET /api/tags/versions`): filters All / Have original / Found / Missing / Not looked up, play buttons, open MusicBrainz. **[HEAD only, removed in WT]**
- [ ] **Loudness** section (`loud`): `GET /api/loudness` → `{total, measured, pending, failed, median, hist[[lufs,n]], outlier_db, quiet[], loud[], n_quiet, n_loud, job}`. Measured count, median LUFS, histogram (median bar yellow, tooltips per bucket, axis labels), collapsible Quiet / Loud outlier lists (track rows: title · artist, trim ±dB, red if clips; tooltip LUFS + dBTP), "Make a playlist of all {n}" → `GET /api/loudness/outliers?which=quiet|loud` → `{name, ids}` then creates playlist + success message; **Measure ({n})** → `POST /api/loudness/run`, Stop `DELETE`. Clicking a track row opens Track info. (Details: area 5.)
- [ ] **rekordbox My Tags** section (`rb`): plan per category, send to rekordbox, backups/restore, blocked attempts list. `GET /api/rekordbox/tags`, `POST /api/rekordbox/tags/sync`, `POST /api/rekordbox/tags/restore {stamp}`. **[HEAD only, removed in WT]** — but the **lock row** and **restore** survive in WT: lock row also appears in the health section, restore is `POST /api/rekordbox/restore {stamp}` **[WT new]** (health response now carries `backups`).
- [ ] rekordbox **lock row** (shared): state Locked / Unlocked once / Open; buttons **Unlock for one sync** (`once`), **Unlock** (confirm dialog), **Lock** → `POST /api/rekordbox/lock {locked, once}` → lock status. Native app must keep: never unlock on its own; default locked.
- [ ] **rekordbox library health** section (`rbh`): `GET /api/rekordbox/health[?refresh=1]` → `{missing[{path,title,artist,cues,playlists,plays,action?,new?,reason,other?}], duplicates[{path,keep,extra[{in_dup_playlist,added,…}],warn?}], not_in_rb, not_in_rb_list[{id,i}], total, streaming, at, dup_playlist, error?, running, lock, backups}`. Count rows, collapsible lists, **Fix {n}** (confirm; disabled while rekordbox runs or locked) → `POST /api/rekordbox/health/fix {}` → `{relocated, merged, duplicates_collected, playlist_entries_moved, backup, noop?, unchanged?}`; 423 → "rekordbox is running" message; **Check again**. Polls `GET /api/rekordbox/running` → `{running, lock}`. (Details: area 5.)
- [ ] Errors from any tool action → toast + inline red message; buttons re-enabled.

### 1.5 Player bar
- [ ] Idle state: disabled ⏮ ▶ ⏭ + hint "Click a track to play".
- [ ] Transport: Previous (restart if >3 s in or first), Play/Pause (▶ / ❚❚), Next (disabled at end of queue).
- [ ] Animated EQ bars while playing (`is-playing`).
- [ ] Heart (like toggle) and ＋ Add to playlist menu for current track.
- [ ] Cover art `/art/{id}?s=96` tinted with the track's cluster colour.
- [ ] Title / artist (tooltip "go to"): double-click → go to track on map.
- [ ] Facts: BPM, key, file format (uppercase ext).
- [ ] Waveform/progress strip: click to seek (fraction of width); progress fill + "m:ss / m:ss" time (h:mm:ss for long).
- [ ] Queue label (list it was started from, "Shuffled · X", "Audition") + "pos / total".
- [ ] Queue model: playing from a list sets queue = that list; track not in queue → single-track queue; auto-advance on end; `playList(idxs, label, shuffle)` plays from top or shuffled copy.
- [ ] Audition: play from the track's `audition` offset (s) as a one-track queue.
- [ ] Audio source: `GET /audio/{id}` (local) or `/stream/{id}` (remote).
- [ ] Play logging: after 30 s heard (or half a shorter track), excluding seeks → `POST /api/plays {id, client, secs}` once per play.
- [ ] Media keys / Now Playing (mediaSession: play, pause, next, previous). Native: MPRemoteCommandCenter + MPNowPlayingInfoCenter.
- [ ] Player redraws on language / look change.

### 1.6 Likes
- [ ] Heart button anywhere (`data-like`) toggles optimistically; `POST /api/likes {id, liked}`; on error revert + toast. Liked list ordered most recent first; every visible heart updates.

### 1.7 Right-click track menu
- [ ] Right-click (or ctrl-click) any track anywhere (list rows, cards, player; on the map only ctrl-click on the hovered star, since right-drag rotates 3D).
- [ ] Header: title · artist. Items: **Track info** · **Similar songs** (opens Search page `similar(i)`) · **Add to playlist…** (acts on the whole multi-selection if the clicked row is in it) · **Play** · **Show on map** · **Explore in Tree**.
- [ ] Closes on Esc / outside click / click in another frame; positioned to stay on screen.

### 1.8 Add-to-playlist menu & playlist chooser
- [ ] Menu "Add {n} to…": every playlist of kind `playlist` (not old `flow`s), labelled with folder path "Gig › Warmup", track count, ✓ when all already in it; "New playlist…" prompts for a name → `POST /api/playlists {name, ids, kind, data, folder}` → `{id, version}`, toast "Saved X".
- [ ] Adding: only missing ids appended; toast "Added {n} to X" or "Already in X".
- [ ] Playlist edits are version-checked: `PUT /api/playlists/{id} {ids|name|folder, base: version}`; 409 → adopt server copy, re-apply add/remove edit; whole reorders dropped with toast "changed elsewhere".
- [ ] Playlist chooser (`H.choosePlaylist`, used by Tree) — same list, resolves to id / new id / null.
- [ ] Phone-edit pickup: on window focus / visibility and every 20 s, `GET /api/playlists` + `GET /api/folders`; if changed, replace and (if rekordbox mirror on) refresh `GET /api/rekordbox`. **[WT changed: mirror refresh added]**

### 1.9 Multi-select in track tables (shared helper `H.rowSelect`)
- [ ] ⌘-click toggles, ⇧-click range from anchor (⌘⇧ extends), ⌘A selects all (incl. not-yet-drawn rows), Esc clears; plain click still plays and drops selection.
- [ ] Selection bar: "{n} selected" · Add to playlist · page-specific actions (e.g. Remove, danger-styled) · Clear (Esc). Used by Library and Playlists.

### 1.10 Track info / sources panel (modal dialog)
- [ ] Opens from track menu, Tools track rows, version rows; Esc / backdrop click / × closes.
- [ ] Header title + artist; meta line album · year · FORMAT.
- [ ] **[WT]**: data from `GET /api/track/info?i=` → `{track:{album, year, format, file}, loudness}`. **[WT new endpoint]** — WT core.js still calls the removed `/api/tags/why`; builder should use `/api/track/info`.
- [ ] Loudness block: Integrated LUFS, True peak dBTP, Loudness range LU, trim line "Trim ±x dB to match your library's typical m LUFS" (red if |trim| ≥ 3), clip warning; "not measured" or error text.
- [ ] HEAD-only blocks **[HEAD only, removed in WT]**: tags by axis with who decided (user/file/MusicBrainz/Discogs/Last.fm/audio/rules, rejected); versions (in library + on MusicBrainz) with play buttons; per-source panels MusicBrainz (recording, original/songs, credits, ISRC, artist genres, links), Discogs (releases w/ thumbs, label/catno/format/country, styles, links), Last.fm (tag chips, artist-only note), File tags (genre tag mapping), Audio model (tie-break scores); "Wrong match" reject/unreject per source (`POST /api/tags/source {i, source, rejected}` → re-render + toast "Retagged"); "How the evidence adds up" table; "What goes to rekordbox" chips.

### 1.11 Toasts
- [ ] Single bottom toast, replaces previous, auto-hides after 2.6 s. Used for errors, confirmations, help on/off. (No undo toasts exist in the web UI; ARCHITECTURE asks the native app to add undo instead of confirm.)
- [ ] Browser `confirm()` dialogs exist for: rekordbox sync (HEAD), restore, unlock, health fix, source reject. `prompt()` for new playlist name.

### 1.12 Help layer
- [ ] Global toggle (persist `localStorage summit.help` = `'1'`/`''`, default off): shows `.help` hint elements on every page (top-bar hint lists map gestures and shortcuts).
- [ ] Each hint gets a × that turns the whole layer off (toast "Help hidden…").
- [ ] Toggle: Settings › Appearance › Help layer, or **ctrl+alt+⇧+D** anywhere (toast on/off).

### 1.13 Global keyboard / mouse
- [ ] ⌘[ / ⌘] Back / Forward (work even in text fields).
- [ ] ⌥← / ⌥→ Back / Forward (not in text fields).
- [ ] Space play/pause (not in text fields/selects).
- [ ] ⇧→ next track, ⇧← previous track.
- [ ] ctrl+alt+⇧+D help layer.
- [ ] Mouse side buttons (3/4) Back / Forward.
- [ ] All frames forward their keydown/mouseup to the host.
- [ ] Esc closes any popup/menu/dialog (and clears search when in the box).

### 1.14 Language switching & look settings (Settings › Appearance)
- [ ] Language segmented EN / 日本語 → `H.setLang` (persist `summit.lang`), re-applies text to host + all frames live, emits `lang` (colour menu, player, tools re-render; pages re-render).
- [ ] Help layer Off / On (see 1.12).
- [ ] Look: only **Ice Wire** remains (`LOOKS.icewire`, `data-look` on every document, cluster palette of 16 blues/cyans). No look picker in UI any more; `look` event still exists. Tokens: `shared.css` `:root` block at line ~442 (bg `#03060f`, accent `#2f7bff`/`#7cc8ff`/`#d8f6ff`, line `rgba(47,123,255,.26)`, danger `#ff5d7a`, display font Michroma, body Exo 2 + Noto Sans JP, radius 4/3). UI colours: focus `#fff`, selected `#ffd84d`, confirmed `#3dffb0`, suggested `#8b8fa4`, untagged `#2a3344`, danger `#ff4d8d`. **[WT changed: "no cards" restyle — flat buttons, no glow/clip, hairline areas]**
- [ ] About block (Settings): server version `GET /api/version` → `{version}`, Windows-app version (pywebview only), library size, rekordbox import status, shortcut hint. (Rest of Settings: area 6.)

### 1.15 Resizable panes (shared splitter)
- [ ] Drag handles set pane widths, remembered: `summit.map.panel` (map side panel 300–900), `summit.lib.artists` (200–520), `summit.pl.tree` (240–560), `summit.tree.outline` (180–520), `summit.tree.pl` (260–640). Native: NSSplitView autosave.

### 1.16 localStorage keys (all, for state restoration)
- [ ] Shell: `summit.mode`, `summit.space`, `summit.3d`, `summit.labels`, `summit.search`, `summit.similarN` (Track panel "sounds like" count, default 10), `summit.help`, `summit.lang`.
- [ ] Pages (owned by other areas, listed for completeness): `summit.map.nopanel`, `summit.map.panel`, `summit.lib` `{tab, browseTab, artist, sort}`, `summit.lib.artists`, `summit.pl.sel`, `summit.closedFolders`, `summit.pl.tree`, `summit.simN` (Search similar count, default 25), `summit.sync.device`, tree state key (`nodes, roots, seq, focus, branch, plId, cam`), `summit.tree.outline`, `summit.tree.pl`, `summit.perform.audioOff`, `summit.perform.ctl`, `summit.perform.side`, `summit.perform.src`, `summit.perform.closed`, `summit.perform.browser`.

### 1.17 Shared client-side logic other screens rely on (port into SummitKit)
- [ ] Artist index: splits credits on ft./feat./featuring/vs/x/with/,/&/and (capitalised) so artists are people; accent/case-insensitive; "The " ignored for sorting; letter buckets A–Z + #.
- [ ] Sorts: by title, by date added (newest first), by BPM (missing last).
- [ ] Local song search: every word must appear in title/artist/album; rank: title starts with → title contains → artist starts with → all words in title → artist contains → rest; limit 200. Artist search limit 8.
- [ ] Neighbours cache: `GET /api/neighbors?i=&k=&space=` keyed by space/i/k; cleared after retrain.
- [ ] Cluster naming: family name or "Family N"; leaf "Group N"; split families shown "Family › Leaf". Colours: each sub-cluster unique palette hue, family = colour of its largest sub-cluster; Family colour mode = palette[f].
- [ ] Rename cluster/family → `POST /api/clusters {space, cluster, label, level:'cluster'|'family'}`.
- [ ] Folders: `POST /api/folders {name, parent}`, `PUT /api/folders/{id} {name|parent}`, `DELETE /api/folders/{id}` (contents move up; reload playlists+folders), sorted by name.
- [ ] `DELETE /api/playlists/{id}`.
- [ ] rekordbox: `POST /api/rekordbox/import {path}` then reload `/api/library` for BPMs; `POST /api/rekordbox/mirror {force}` / `DELETE /api/rekordbox/mirror` → `{playlists, folders, rekordbox, rbPlaylists, result}`; `rbMirrorOf(p)` = `{following: data.v === version, path, total, rb}`. **[WT new: mirror]**
- [ ] `POST /api/export` (export all to rekordbox XML).
- [ ] Duration formatting m:ss / h:mm:ss; HTML escaping (n/a natively).
- [ ] HEAD-only helpers: `H.setTag` (`POST /api/tags {ids, tag, status}`), `H.newVibe` (`POST /api/vibes {name, ids}`), `H.suggested` (scores > 0.6). **[HEAD only, removed in WT]**

## 2. Map

Sources: `src/summit/web/map.html` (page + side panel), `map.js` (map helpers, colour modes, labels, lasso, splitter), `galaxy.js` (three.js renderer, shared design with Android `GalaxyRenderer`), map parts of `core.js` / `index.html` (header controls, shared state). `map.html`, `map.js`, `galaxy.js`, `tree.html` are **unchanged vs HEAD**; but the server/core underneath changed (see "WT breakage" at the end) — several Track/Selection panel features now call routes that no longer exist.

### 2.1 Data load and shared state
- [ ] On launch fetch `GET /api/library` → `{tracks[], spaces, clusters, families, spaceList, defaultSpace, playlists, folders, liked, rbPlaylists, rekordbox}`
- [ ] `tracks[i]`: `id, artist, title, album, dur, ext, bpm (rekordbox BPM when present), key, audition (s offset), liked, added, no` — index `i` in this array is the map index every other call uses
- [ ] `spaces[space]` = `{x[], y[], c[] (sub-cluster per track), f[] (family per track), xyz?: [[x…],[y…],[z…]]}` (3D only if `layouts3d` complete); a space is absent unless every track has a layout
- [ ] `clusters[space]` = `[{id, label|null, family}]` ordered by id (ids largest-first); `families[space]` = `[{id, label|null}]` **[WT changed: label is null unless user-named; HEAD also sent `src`, `styles`, `vibes` and auto-generated labels from label.py]**
- [ ] Three embedding spaces from `config.SPACES`: `clap` "CLAP", `effnet` "EffNet", `combined` "Combined" (CLAP+EffNet, each L2-normalised, equal weight); default `combined`; picker built from `spaceList`
- [ ] `t.cluster` / `t.family` resolve against the currently selected space (getter), so everything recolours on space change
- [ ] Fallback names when unnamed: family → `Family N`, sub-cluster → `Group N` (1-based); `clusterName(c)` = `Family › Group` when the family is split, else family name
- [ ] A family is "split" when it has >1 sub-cluster (`isSplit`); unsplit families are their own subgenre
- [ ] Empty library: shell shows `noTracks` boot message instead of the map
- [ ] Boot/loading placeholder (`.boot` blinking cursor) until `/api/library` resolves

### 2.2 Header map controls (shell toolbar, only in map modes)
- [ ] Space segmented control (one button per `spaceList` entry; Tree mode shows only this control) → `H.setSpace`, persisted `localStorage['summit.space']` (validated against available spaces on load, else `defaultSpace`)
- [ ] Space change: points morph to the new layout (900 ms ease-out cubic), glints/labels recomputed, camera re-fits, neighbours re-fetched for the open track, rings re-drawn, colours re-derived
- [ ] `3D` toggle button (tooltip `v3dTip`: "drag to move, right-drag or shift+drag to rotate, scroll to zoom"), highlighted when on, persisted `localStorage['summit.3d']` (`'1'`/`''`); applies to every non-flat map
- [ ] Colour select: `Sub-cluster` (default `cluster`), `Family`, `BPM`, `Tagged vs untagged`, then one optgroup per tag category with `tag:<name>` options **[WT broken: built from `data.tags`, which /api/library no longer sends; colorMenu() throws]**
- [ ] Colour mode is NOT persisted (resets to `cluster` each launch); modes can change it and the select follows (`color` event)
- [ ] Labels toggle: two independent buttons `Genres` (families) / `Subgenres` (sub-clusters), persisted `localStorage['summit.labels']` = JSON `{fam, sub}` (default both on)
- [ ] Top search box in Map mode: Enter runs `/api/search` and shows results as the map Selection (not the Search page); Esc clears search + selection (pushes history if non-empty)
- [ ] Search options popover (⚙): result count 25/60/150/500, match mode both/vibe/name, persisted `localStorage['summit.search']` `{n, mode}`; changing re-runs the current query

### 2.3 Colour modes (exact maths)
- [ ] `cluster`: each sub-cluster its own hue from the 16-colour Ice Wire palette, assigned in (family, id) order so siblings never share a hue; family label colour = its largest sub-cluster's colour
- [ ] `family`: one distinct palette colour per family (`PALETTE[f % 16]`); family labels then use this hue too
- [ ] `bpm`: scale over (bpm−100)/40 clamped 0..1: `#5aa9ff`→`#3ee6ff`(0.45)→`#ffd84d`(0.75)→`#ff4d8d`; missing BPM = 120
- [ ] `tagged`: confirmed-tag tracks `#3dffb0`, others `#2a3344` **[WT broken: `t.confirmed` no longer sent]**
- [ ] `tag:<name>`: scale `#1c2433`→`#14806a`(0.55)→`#3dffb0` over the tag score; confirmed = 1 **[WT broken: `scores` no longer sent]**
- [ ] Palette: `#2f7bff #7cc8ff #6fffe0 #a48bff #d8f6ff #38b6ff #5ce1e6 #6e8bff #9fe8ff #4f6dff #3dffc0 #c6d8ff #00d2ff #8ef0ff #7a7dff #b8f2ff`; UI colours focus `#fff`, selected `#ffd84d`, confirmed `#3dffb0`, suggested `#8b8fa4`, untagged `#2a3344`, danger `#ff4d8d`

### 2.4 Renderer (galaxy.js → Metal in the Mac app)
- [ ] Each track = glowing point: additive halo pass (gaussian, glow 0.22, 3.2× size) + core pass (soft disc with hot white centre); base dot size 5 px × device pixel ratio (capped at 2)
- [ ] Point size scales with zoom: `clamp((fitD/d)^0.33, 0.85, 2.4)`; in 3D also perspective-scaled `clamp(ref/-z, 0.35, 2.6)`
- [ ] Per-point attributes: colour, alpha (focus dimming), size
- [ ] Pixel style path (square stars on a pixel grid, stepped glow, animated sky shaders Ice/Arcade/Moss/Quest, glints by farthest-point sampling) exists but the only look (`icewire`) has `pixel:false` → not user-reachable now; port optional
- [ ] Background: `.mapbg` gradient from shared.css (map canvas is transparent)
- [ ] Render loop runs only while something moves (camera easing, morphs, momentum) — idle = no frames
- [ ] Camera eases toward a goal (time constant ~70 ms) for every move: pan, zoom, fit, centre, view restore
- [ ] Transitions: space change morph 900 ms; 2D↔3D morph 1100 ms with camera tilt to ph 0.95 / azimuth 0.5 (back to 0/0), distance ≥ 0.9× fit
- [ ] 3D toggle silently ignored when the space has no `xyz`
- [ ] Fit to whole map on first show (padding 1.12) and whenever the map gets a size (hidden-tab safe)
- [ ] Projection cache of every point's screen position, recomputed only when dirty (used for picking, rings, labels, lasso)
- [ ] Performance target: ~3,900+ points (whole library) with no hitches; picking is O(n) over the cache

### 2.5 Camera and gestures
- [ ] Drag (mouse or one finger) pans; flick → momentum with exponential decay (260 ms) on the flat map
- [ ] Scroll wheel zooms anchored at the pointer (flat) / at centre (3D); trackpad pinch (ctrl+wheel) zooms faster (0.012 vs 0.0035 per delta unit); line-mode deltas ×16
- [ ] Zoom limits: 0.02× … 3× the fit distance
- [ ] Two-finger touch: pinch zoom + pan (flat); in 3D each gesture locks to twist (rotate azimuth), vertical two-finger drag (tilt 0…1.45 rad) or pinch (zoom)
- [ ] 3D: right-drag or shift-drag orbits (azimuth + tilt); plain drag pans along the ground plane (speed corrected for tilt)
- [ ] Right-click context menu suppressed in 3D (right-drag rotates); on the flat map only ctrl-click opens the track menu
- [ ] Double-click/tap on empty space → fit whole map (animated); double-click a dot → go to that track (`H.goTo`: centre + open, pushes Back history)
- [ ] Drag threshold: 4 px mouse / 8 px touch before a press becomes a pan; double-tap window 320 ms within 24 px
- [ ] Cursor: grab / grabbing / pointer over a dot

### 2.6 Hover, click, selection marks
- [ ] Hover (mouse) picks nearest visible point within 14 px (24 px touch); dimmed points (alpha < 0.05) are not pickable; ties prefer the nearer point in 3D
- [ ] Hover tooltip: **title** / artist · BPM · key, offset 14 px from cursor, kept on-screen
- [ ] ⌥ + hover auditions the hovered track (plays from its `audition` offset, queue = just it, label "Audition")
- [ ] Click a dot: push history, open it in the Track tab, fetch its neighbours, ring it and its neighbours, and play it with queue = [it, …neighbours], queue label "Similar to <title>"
- [ ] Rings: open track white ring r 9 width 2; neighbours white rings r 7 width 1.2
- [ ] Now-playing mark: white double ring (22 px) that pulses (`ping` 1.6 s) while playing; follows the player across all maps
- [ ] `g-selected` yellow ring mark exists in renderer (unused by map.html; available)
- [ ] Focus dimming: when a selection exists, non-selected points alpha 0.13, selected 1
- [ ] Long-press handler supported by renderer (480 ms) — not used on desktop map

### 2.7 Lasso
- [ ] Ctrl + left-drag draws a free lasso polygon (yellow dashed marching-ants stroke, faint yellow fill) on an overlay; works in 3D (tests screen positions)
- [ ] Release with >3 points selects tracks inside → Selection tab, kind "Lasso", map dims the rest, pushes history
- [ ] Shift on release adds to an existing lasso selection (union)
- [ ] Esc clears the selection (pushes history) — window-wide key
- [ ] Ctrl-click (no drag) on the map is reserved for the track menu (macOS ctrl-click = context menu)

### 2.8 Labels (families and sub-clusters)
- [ ] Labels drawn as HTML pills at the mean screen position of their members, coloured with the family/leaf colour (`--c`), font 12 px family / 10.5 px leaf
- [ ] Zoom-dependent: both levels on → family labels for split families visible until zoom 2×, sub-cluster labels from zoom 2× in; unsplit families always show their family label
- [ ] Only Genres on → family labels at all zooms; only Subgenres on → leaf labels at all zooms (unsplit families shown with their family name at leaf size); both off → no labels
- [ ] Collision culling: labels sorted family-first then by member count; a label overlapping an already placed one hides
- [ ] Off-screen culling (100 px horizontal / 40 px vertical margin, behind camera in 3D)
- [ ] Labels relabel on rename, colour-mode change, look change, labels toggle, space change
- [ ] Renaming: in the Track panel kicker, the family name and (if split) sub-cluster name are inline-editable (`contenteditable`); Enter or blur saves; empty name ignored
- [ ] Rename → `POST /api/clusters {space, cluster, label, level: 'family'|'cluster'}` → `{ok}`; names stick across re-layouts (server matches by membership); toast "Family renamed" / "Group renamed"
- [ ] WT: nothing auto-names groups any more ("keep only the names you gave them") — unnamed show `Family N` / `Group N` **[WT changed: label.py removed]**

### 2.9 Side panel: layout
- [ ] Right-hand panel with tabs `Track` and `Selection <count>`; tab switch pushes Back history
- [ ] Resizable by a 3 px splitter (300–900 px), width persisted `localStorage['summit.map.panel']` (px)
- [ ] Collapse/expand chevron (‹ / ›, tooltip `panelTip`), persisted `localStorage['summit.map.nopanel']` (`'1'`/`'0'`); collapsed leaves a 36 px strip
- [ ] Narrow window (<760 px): panel moves under the map (42 % height)
- [ ] Help note (bottom-left, shown only with the help layer on, dismissible): `mapHelp` text listing click/double-click/⌥-hover/ctrl-drag/⇧/esc/rename

### 2.10 Track tab
- [ ] Empty state: "Click a dot on the map" (`clickDot`)
- [ ] Kicker: family name › sub-cluster name (editable, see 2.8)
- [ ] Title (h2), artist · album
- [ ] Facts: BPM, key, duration (m:ss / h:mm:ss), format (uppercase ext)
- [ ] Actions: Play/Pause (toggles if this track is current, else plays with neighbours queue; label follows play state), `Add to playlist…` (playlist menu popover), `⑂ Explore similar` (tooltip: start a tree from this track in Tree mode → `H.explore`), heart (like)
- [ ] Tags section: confirmed tags as removable chips (× → clear) or "untagged" **[WT broken: `/api/tags` removed, `t.confirmed` missing — decide: drop or re-source from new tagging model]**
- [ ] Suggested section: top 6 tags with score > 0.6 not confirmed/rejected, chip with score % and ✓ confirm / ✕ reject; empty "Nothing above threshold" **[WT broken: scores not sent]**
- [ ] Styles section: top-3 Discogs style meters (bar = score) **[WT broken: `styles` no longer in /api/library]**
- [ ] Tag mutations → `POST /api/tags {ids, tag, status: confirmed|rejected|clear}` → `{tag, trained, scores[]}`; updates scores + recolours tag colour mode **[HEAD only, removed in WT]**
- [ ] "Sounds like" list with count picker 10/25/50/100/250 (tooltip `similarNTip`), persisted `localStorage['summit.similarN']`
- [ ] Neighbours → `GET /api/neighbors?i=&k=&space=` → `[int map index]` (cosine in the full embedding of that space, not 2D distance); client caches by `space:i:k`, cache cleared after retrain
- [ ] Neighbour rows: colour dot (leaf colour), title · artist, BPM, heart; playing row highlighted; tooltip "Click to play · double-click to go to it"
- [ ] Row click plays that row with queue = the whole list (label "Similar to …"); second click of a double-click doesn't restart; double-click goes to the track on the map
- [ ] Panel re-renders on language change, tag change, player change (play button label + playing row)

### 2.11 Selection tab
- [ ] Empty state: "Lasso a region or search" (`lassoOrSearch`)
- [ ] Kicker = selection label: "Lasso" / "Search: <query>" / playlist name
- [ ] Stats: track count, untagged count (warn colour), BPM range p10–p90 **[WT: untagged count relies on `t.confirmed`]**
- [ ] Actions: `Save as playlist` (prompt for name, default = query for search, else "New playlist" → `POST /api/playlists {name, ids, kind, data, folder:0}`, toast "Saved <name>"), `Add to playlist…`, `Teach a vibe…`, `Clear`
- [ ] Teach a vibe: prompt name → `POST /api/vibes {name, ids}` → new Vibe tag trained on these; toast **[HEAD only, removed in WT]**
- [ ] Common tags: top 6 tags by average score over the selection, with score % and `all` button → tag all selected (toast "Tagged N … (retrained)") **[WT broken: no tags/scores]**
- [ ] Clusters: meter per sub-cluster share of the selection (`Family › Group` names, leaf colours), sorted by count
- [ ] Track list: first 60 rows + "and N more"; rows play with queue = selection
- [ ] Playlist shown on map (from Playlists page "Show on map", `showPlaylist(id)`): editable list of all rows, drag to reorder (drop-before/after markers), × removes (`H.removeFromPlaylist`), header "drag to reorder"; reorder → `PUT /api/playlists/{id} {ids, base: version}` (409 conflict → re-apply on server copy); tracks not on the map kept at the end
- [ ] rekordbox playlists (`rb:*`) can be shown on the map read-only (`findPlaylist` searches `rbPlaylists`)
- [ ] Playlist selection refreshes live when playlists change (other device, poll on visibility change)
- [ ] Search results from the top bar become the selection (kind search) — map dims everything else = search highlighting
- [ ] Search → `GET /api/search?q=&n=&mode=both|vibe|name` → `[{i, score}]`; name substring matches first (mode both), then CLAP text-embedding similarity; name-only when CLAP text model unavailable **[WT changed: HEAD also matched tag phrases in the query and returned `tags` per result; `/api/search/tags` removed]**

### 2.12 History / navigation integration
- [ ] Map registers a view for Back/Forward: saves `{tab, cur, sel, selKind, selName, selId, space, range(camera view incl. morph)}`; restore re-fetches neighbours, re-applies focus, restores camera only if same space
- [ ] `show(i)` (from anywhere, `H.goTo`): switch to Map, open track, centre on it zooming to ≤ 1/3.3 of the full view
- [ ] `showPlaylist(id)` entry point (Playlists page)
- [ ] Last mode persisted `localStorage['summit.mode']` (shell)
- [ ] ⌘[ / ⌘] and ⌥← / ⌥→ and mouse buttons 4/5 = Back / Forward; Space = play/pause; ⇧← / ⇧→ = prev/next (shell, also work while focus is in the map)

### 2.13 Context menu on the map
- [ ] Ctrl-click a dot (hovered track) opens the shared track menu: Info, Similar songs (Search page), Add to playlist, Play, Show on map, Explore in Tree
- [ ] Right-click on panel rows opens the same menu

### 2.14 Tree / Flow relationship
- [ ] Tree is a separate page (node graph, not the galaxy; see area 4); map's "Explore similar" and the track menu "tree" action plant a tree from the track (`H.explore` → tree view `plant(i)`)
- [ ] Tree mode shows only the space selector in the header (its similar songs use the selected space; nodes recolour on space change)
- [ ] Flow: no Flow mode exists any more; legacy playlists with `kind: 'flow'` are still listed (Playlists shows a "flow" suffix) and are excluded from Add-to-playlist; `drawPath` (path overlay with glow/dash/arrows) remains in the renderer but is unused

### 2.15 WT breakage / decisions for builders
- [ ] WT `/api/library` dropped `tags`, `scores`, per-track `confirmed/rejected/auto/styles`; WT removed `POST /api/tags`, `POST /api/vibes`, `GET /api/tags/why`, `/api/search/tags` — the map page still references all of them (map.html unchanged since HEAD). Native Map should omit Tags/Suggested/Styles/Common tags/Teach vibe and the `tagged`/`tag:` colour modes unless the new tagging model (tagging.html / rbtagging.py) provides a replacement — confirm with coordinator
- [ ] WT core.js `colorMenu()` iterates `data.tags` → throws on the live WT web UI (so map header colour/labels may not initialise there); don't treat the WT web UI as a working reference for these bits
- [ ] Persisted keys to migrate into Mac app defaults: `summit.space`, `summit.3d`, `summit.labels`, `summit.similarN`, `summit.search`, `summit.map.panel`, `summit.map.nopanel`, `summit.mode`

## 3. Library, Search, Discover, Liked

Sources: `src/summit/web/library.html`, `search.html`, `discover.html`; shared helpers in `core.js` (`H.browse`, `H.rowSelect`, `H.playlistMenu`, `H.toggleLike`, `H.heart`, `H.playList`, `H.neighbors`, `H.dblGoTo`, `H.trackMenu`) and `map.js` (`S.splitter`). library/search/discover HTML have only CSS changes in WT (hairline column dividers instead of gaps/cards); behaviour is unchanged except where marked.

### 3.0 Data the pages run on
- [ ] Everything comes from one `GET /api/library` (no params; `lite=true` is the phone/FiiO variant) loaded once at start; all browsing, filtering, sorting and name search is client-side
- [ ] Track fields used: `id, artist, title, album, dur (s), ext, bpm (rekordbox's AverageBpm when present, else Summit's; rounded, may be null), key, audition, liked, added (unix s), no (track number)`; track index `i` = position in `tracks[]` (all `i`-based endpoints use this index)
- [ ] Other payload keys used here: `liked` (track ids, most recently liked first), `spaces[space].c/.f` (sub-cluster / family per track for the colour dot and region name), `clusters`, `families`, `playlists`, `folders`
- [ ] `/api/library` no longer sends per-track `styles`, `confirmed`, `rejected`, `auto` tags, nor top-level `tags` / `scores`; cluster/family objects are now `{id, label}` with `label` only when user-named (was `label, src, styles, vibes`) **[WT changed: tags/scores/styles removed]**
- [ ] Cover art: `GET /art/{track_id}?s=<px>` (JPEG, cached 7 days; 404 if none) — used at s=144 (artist hero) and s=96 (tiles)
- [ ] Row colour dot / region names follow the map's current embedding space (`summit.space`); changing space re-renders Discover and re-runs Similar

### 3.1 Library page (sidebar "Library")
- [ ] Page header: title "Library", tabs Artists / Songs / Liked each with a live count (artists count, total tracks, liked count)
- [ ] Sidebar has two entries into this page: "Library" (returns to whichever of Artists/Songs was last open = `browseTab`) and "Liked" (with liked count badge); the active sidebar item tracks the tab
- [ ] Filter box (placeholder "Filter"), 120 ms debounce; every word must appear in title+artist+album; case- and accent-insensitive (NFD, strips combining marks); Esc clears filter and blurs
- [ ] In Artists tab the filter filters the artist list (by artist name) instead
- [ ] Sort segmented control (Songs tab only): A–Z (title, ignoring leading "The"), Recently added (newest first), BPM (ascending, unknown BPM last, ties by title)
- [ ] Toolbar ▶ Play: plays the list on show from the top, queue label = tab/artist name; disabled when list empty
- [ ] Toolbar Shuffle: plays a shuffled copy of the list (queue label "Shuffled · <label>"); disabled when list empty
- [ ] Switching tabs pushes a back/forward history entry; Back/Forward restores tab, artist, sort, filter (`registerView('library')` save/load)
- [ ] External entry points: `tab(t)` (sidebar) and `artist(name)` (from artist links, Search artist tiles, track menu) — clears filter, selects the artist, scrolls it into view centred

#### Artists tab
- [ ] Two-pane split: A–Z artist list | open artist's detail; draggable splitter (200–520 px, default 300) persisted in `localStorage['summit.lib.artists']`
- [ ] Artist list built from credits split on ` ft / ft. / feat / feat. / featuring / vs / vs. / x / with `, `,`, `&`, and ` and ` before a capital — each person is a separate artist; grouped by normalized name (case/accent-insensitive)
- [ ] Artists sorted A–Z ignoring leading "The", non A–Z initials grouped under "#" at the end; letter section headers in the list
- [ ] Each artist row shows name + track count; selected row highlighted with accent bar
- [ ] If no artist selected (or it vanished) the first visible artist opens automatically
- [ ] Artist detail hero: cover (first track's art), kicker "Artist", name, "N tracks · M albums · total duration"
- [ ] Artist's tracks sorted by album then title; table without Artist column
- [ ] Empty states: "Nothing matches" (filter hides all artists), "Pick an artist"
- [ ] Clicking an artist pushes history

#### Songs tab
- [ ] Track table columns: # (position), ♥ + "＋" (add to playlist), Title, Artist (clickable link → that artist), Album, BPM, Key, Length, plus "Added" date column only when sorted by Recently added
- [ ] A–Z sort without filter shows letter separator rows (A, B, …, #) inside the table
- [ ] Summary line above the table: "N tracks · total duration"
- [ ] Long lists render 250 rows at a time, more loaded on scroll (native: just a virtualized table at 4,000+ rows)

#### Liked tab
- [ ] Lists liked songs, most recently liked first; same table as Songs (with Album, no Added, no letters)
- [ ] "Save as playlist" link in the summary line: prompts for name (default "Liked"), creates playlist with all liked songs, toast "Saved <name>" (error → toast message)
- [ ] Empty state "No liked songs yet: tap ♥ on any song" (when no filter), else "Nothing matches"
- [ ] Re-renders live when a like changes anywhere (event `likes`); tab count and sidebar count update

#### Track table behaviour (all three tabs)
- [ ] Single click on a row plays that track with the visible list as the queue (label = tab/artist); not on buttons; ignored on the 2nd click of a double-click
- [ ] Double-click a row → go to the track on the Map (centre + open it; Back returns) (`H.goTo`); clears text selection
- [ ] Row tooltip "Click to play · double-click to go to it"
- [ ] Currently playing row highlighted, updates live with the player
- [ ] ♥ heart toggles like (see 3.4)
- [ ] "＋" opens Add-to-playlist menu for that track (see 3.5)
- [ ] Artist link click → Artists tab with that artist (falls back to the first credited name if the full credit isn't an artist), pushes history
- [ ] Multi-select (`H.rowSelect`): ⌘/Ctrl-click toggles a row, Shift-click selects range from anchor (⌘+Shift adds the range), ⌘/Ctrl-A selects all rows of the list (incl. not-yet-drawn), Esc clears; plain click clears selection and plays
- [ ] Selection bar (floating at bottom): "N selected", "Add to playlist" (primary), "Clear" (tooltip Esc); selection dropped for tracks that leave the list
- [ ] Right-click a row → shell track menu: Track info, Similar songs, Add to playlist… (acts on whole selection if right-clicked row is selected), Play, Show on map, Tree (see area 1)
- [ ] Re-renders on language change

### 3.2 Search page
- [ ] Header: title "Search" (or "Similar songs" in similar mode), big query field (placeholder "Search a vibe or a name: “rainy late night”, “acid”, “Daphni”…"), ▶ Play, Show on map, Save as playlist (all disabled until there are results)
- [ ] Enter runs the search (pushes history); Esc clears the field and results
- [ ] Shell's top search box routes here: `H.open('search', 'run', q)`; query is shared app-wide (`H.query`, event `query`)
- [ ] Empty query state: explanatory text "Search your library by name (songs, artists, albums) or by sound: describe a vibe…"
- [ ] Stale responses discarded (sequence counter) — typing fast never shows an older result
- [ ] Back/Forward restores query or similar-seed (`registerView('search')`)

#### Query mode (name + vibe)
- [ ] Artists section: up to 8 artist tiles (client-side; all words must match; names starting with the first word first, then by track count); tile = cover (s=96) + name + "N tracks"; click → Library artist
- [ ] Songs column (client-side name match, up to 500): every word in title/artist/album; ranked title-starts-with > title-contains > artist-starts-with > all words in title > artist-contains > rest; header shows count
- [ ] Shows first 25 songs, "Show all N" button reveals the rest; empty → "No titles or artists match"
- [ ] "Sounds like “<q>”" column: `GET /api/search?q=<q>&n=<searchOpts.n + min(nameHits,200)>&mode=vibe` → `[{i, score}]` (score 0–1 normalized within result set); name hits removed; truncated to `searchOpts.n` (default 60)
- [ ] Vibe rows show a match bar (width = score %, tooltip "Match"), BPM, heart, ＋ (on hover)
- [ ] Indeterminate progress bar while the vibe search runs; "—" when empty; errors → toast
- [ ] `/api/search` modes: `both` (name matches +1.0, first) / `vibe` / `name`; falls back to name-only when CLAP text model isn't ready; n clamped 1–2000; empty q → `[]`
- [ ] "Tags in your search" chip line + "{c} confirmed · {l} likely: those come first" via `GET /api/search/tags?q=` → `{tags, rest, confirmed, likely}` **[HEAD only, removed in WT]** — WT server has no `/api/search/tags` and no tag boosting in `/api/search` (results lost `tags` field), but WT search.html still calls `/api/search/tags` in the same `Promise.all`, so in WT the vibe column fails with a toast: do not port the tag line; call only `/api/search`
- [ ] Row click plays with that column as queue (Songs list or Vibe list); label "Search: <q>"
- [ ] ▶ Play = all name hits + vibe hits in order; Save as playlist prompts name (default = query) and saves the same list; toast "Saved <name>"
- [ ] Show on map: opens Map and runs the same query with the map's own search options (`H.search` uses `summit.search` `{n, mode}`)
- [ ] Two-column layout collapses to one column under 1100 px wide

#### Similar mode ("Similar songs", from track menu `H.open('search','similar', i)`)
- [ ] Seed tile: cover, title, "artist · BPM · key", heart, colour of its cluster; kicker "Songs that sound like"
- [ ] "Sounds like" list: `GET /api/neighbors?i=<i>&k=<n>&space=<space>` → `[trackIndex]` (cosine in full embedding of the current space; seed excluded); cached per space:i:k (`H.neighbors`, cleared after retrain)
- [ ] Count picker select 10 / 25 / 50 / 100 / 250 (tooltip "How many similar tracks to list"), persisted `localStorage['summit.simN']` (default 25); change re-fetches
- [ ] Hint "Ctrl-click any song for its own similar songs, or to add it to a playlist."
- [ ] Changing the map space re-runs similar for the same seed
- [ ] ▶ Play = seed + similar; Save as playlist (default name "Similar to <title>"); Show on map → goes to the seed on the map
- [ ] Row click plays with whole list as queue; double-click → map; heart, ＋, right-click menu as everywhere
- [ ] (separate from the Track panel's own "Sounds like" N: `localStorage['summit.similarN']`, default 10 — Map area)

### 3.3 Discover page
- [ ] Header: "Discover", basis line, primary "↻ New picks" button (spinner while loading)
- [ ] Loads on first visit to the page, and again when the map space changed since last load; space change while elsewhere marks it stale
- [ ] `POST /api/discover {space, n:20, exclude:[trackIndex]}` → `{far:[i], near:[i], basis:{kind:'plays'|'liked', tracks:[i up to 200, heaviest first], plays, days:30} | null}`
- [ ] Server logic (for the "why"): last 30 days of plays (≤500), weighted by 7-day half-life; with no plays, Liked songs stand in; far = least like recent listening, spread across clusters; near = closest but never played or liked; each a random weighted sampling, one per cluster in turn
- [ ] ↻ New picks re-requests with `exclude` = everything currently shown (never repeats on-screen picks)
- [ ] Basis text: "Based on {n} plays in the last {d} days" or "No plays yet: based on your {n} liked songs", plus ", mostly <top 3 region names>" (weighted by rank)
- [ ] Two columns: "Further afield" (sub: "Furthest from what you've been playing, from all over the map") and "Close to home, unplayed" (sub: "In the regions you've been playing, but never played (or liked)"), each with count, Play and Save as playlist buttons (disabled when empty)
- [ ] Rows: colour dot, title · artist, region name ("Family › Sub" when split), BPM, heart, ＋ on hover; row click plays with that list as queue; double-click → map; right-click menu
- [ ] Loading state: indeterminate progress bar; empty-basis state: "Play some songs (30 seconds counts as a listen) or like a few, and Discover will find what's near and far from them."; per-list empty "Nothing matches"; errors → toast
- [ ] Footer hint: "Measured in the map's current space. Each list is a new random sampling: ↻ New picks draws again without repeating what's on screen."
- [ ] Re-renders on language change and cluster rename (event `clusters`)
- [ ] Plays that feed Discover: player logs `POST /api/plays {id, client:'desktop'|'web', secs}` after 30 s heard or half a short track (player = area 1, but Mac app must keep logging with client name)

### 3.4 Liked (hearts everywhere)
- [ ] ♥ button on every track row/tile/player; tooltip "Like"; filled when liked
- [ ] Toggle is optimistic: updates `liked` flag + moves to top of liked list immediately, emits `likes` so every visible heart and count updates; on failure reverts and toasts error
- [ ] `POST /api/likes {id, liked:bool}` → `{id, liked}` (insert-or-ignore / delete; `created_at` gives "most recent first")
- [ ] Liked count in sidebar and Library tab update live
- [ ] Liked also used as Discover's basis when there are no plays, and excluded from "Close to home"

### 3.5 Shared: Add to playlist / Save as playlist
- [ ] "＋" menu (`H.playlistMenu`): header "Add {n} to", list of all playlists of kind `playlist` (folder path "A › B › name", track count), ✓ on those already containing all the tracks, "New playlist…" at bottom; Esc / click outside closes; clicking the same ＋ again toggles it closed
- [ ] Adding: toast "Added {n} to {x}" or "Already in {x}"; new playlist prompts name, toast "Saved {x}"
- [ ] Create: `POST /api/playlists {name, ids:[track id], kind:'playlist', data:null, folder:0}`; add uses `PUT /api/playlists/{id} {ids, base:version}` with conflict retry (details in area 4)
- [ ] Old "flow" playlists (kind `flow`) are not offered in the menu

### 3.6 localStorage keys (this area)
- [ ] `summit.lib` — JSON `{tab, browseTab, artist, sort}` (Library tab, last browse tab, open artist, song sort)
- [ ] `summit.lib.artists` — artist-list pane width (px)
- [ ] `summit.simN` — Similar songs count (Search similar mode), default 25
- [ ] `summit.search` — JSON `{n (default 60), mode ('both'|'vibe'|'name')}` search options; Search page uses `n` for vibe column size (set from the map's ⚙ search options)
- [ ] `summit.space` — current embedding space (affects Similar, Discover, colours)
- [ ] (filter text is not persisted across launches, only in back/forward history)

### 3.7 Keyboard / gestures summary
- [ ] Enter (search field) run · Esc (search field) clear · Esc (Library filter) clear+blur
- [ ] ⌘/Ctrl-click, Shift-click, ⌘/Ctrl-A, Esc for row multi-select (not while typing in an input)
- [ ] Click = play, double-click = show on map, right-click = track menu, Ctrl-click (map dots) = track menu
- [ ] Draggable artist-list splitter
- [ ] Note: web UI has no drag-and-drop of rows to playlists here; ARCHITECTURE.md asks the native app to add it (tracks → playlists/new playlist/decks)

### 3.8 i18n strings used (all exist in EN + JA in i18n.js)
- [ ] `nav.browse, artists, songs, tab.liked, filterPh, playAllShort, shuffleBtn, shuffled, sort.az/added/bpm, nTracks, nAlbums, artist, title, album, key, length, added, rowTip, addToPl, savePlaylist, playlistName, saved, liked, noLiked, noMatches, pickArtist`
- [ ] `nav.search, searchPh, searchEmpty, showOnMap, noNameMatches, showAllN, soundsLikeQ, match, ctx.similar, similarHead, soundsLike, similarNTip, similarHint, similarTo, search`; `tagsInQuery, tagsInQueryN` **[HEAD only — drop]**
- [ ] `nav.discover, disc.fresh, disc.far, disc.farSub, disc.near, disc.nearSub, disc.basisPlays, disc.basisLiked, disc.mostly, disc.none, disc.hint, play`
- [ ] `addToN, newPlaylistDots, newPlaylist, addedTo, alreadyIn, nSelected, clearSel, like`

## 4. Playlists and Tree

Sources: `src/summit/web/playlists.html`, `src/summit/web/tree.html`, playlist helpers in `core.js` (`H.createPlaylist` … `H.rbMirrorOf`, `H.playlistMenu`, `H.choosePlaylist`, `H.rowSelect`), server routes in `server.py`, `rekordbox.py` (import / mirror / for_devices), `export.py`.
WT = working tree (uncommitted, the future). The whole rekordbox **mirror** feature is WT-only (new in `rekordbox.py`, `server.py`, `core.js`, `playlists.html`, `i18n.js`).

### 4.1 Data model (what the app must load and keep)
- [ ] Playlist object from `GET /api/playlists` / `GET /api/library`: `{id, name, kind ('playlist' | legacy 'flow'), data (JSON or null), ids [track_id, ordered], version, updated, folder (folder id or null)}`
- [ ] Folder object from `GET /api/folders`: `{id, name, parent (id or null)}`, sorted by name case-insensitive (client re-sorts after create/rename with `localeCompare(..., {sensitivity:'base'})`)
- [ ] `GET /api/library` also returns `playlists`, `folders`, `liked`, `rbPlaylists`, `rekordbox` (status); `?lite=1` (phone/FiiO) strips unchanged rekordbox mirrors and their empty folders **[WT new: lite/for_devices]**
- [ ] rekordbox read-only playlists `rbPlaylists`: `{id: "rb:<n>", key, name, folders [path of names], total (rekordbox's count), kind: 'rekordbox', ids (Summit matches only)}` **[WT changed: `key` field added for mirror linkage]**
- [ ] rekordbox status (`GET /api/rekordbox`): `{path, exists, exported (mtime), imported (ts), stale, matched, playlists, mirror}`; `mirror` = `{root (folder id), folders [ids it made], at (ts), last {playlists, added, updated, same, kept, removed, unmatched}, error?, error_at?}` **[WT new: `mirror`]**
- [ ] Track ids, not map indexes, are the playlist contents: tracks not on the map (not analyzed / missing) must survive every edit and reorder (kept at the end on reorder)
- [ ] A dangling folder id (folder deleted elsewhere) counts as top level, in tree rendering and in export
- [ ] Mirrored playlist detection (`H.rbMirrorOf`): `data.rekordbox` present → `{following: data.v === version, path: data.rekordbox, total: data.total, rb: matching rbPlaylists entry by data.key or null}` **[WT new]**
- [ ] `H.findPlaylist(id)` resolves numeric Summit ids and `"rb:<n>"` rekordbox ids
- [ ] `H.folderPath(fid)` → "Gig › Warmup"; `H.playlistLabel(p)` → "path › name" (used in every playlist picker)

### 4.2 Optimistic concurrency and live refresh
- [ ] Every playlist write sends `base: <version>`; on `409 {conflict: true, playlist}` the client adopts the server copy, re-applies add/remove edits to it and retries; a whole-order write (reorder) is dropped instead with toast `plChangedElsewhere` ("This playlist changed on another device: showing the latest version")
- [ ] Background re-sync of playlists + folders: on window focus, on visibility change, and every 20 s (`GET /api/playlists` + `GET /api/folders`), compares `id:version` signature and folder JSON; re-renders on change
- [ ] When mirroring is on, the re-sync also re-reads `GET /api/rekordbox` (a new export updated the mirror) **[WT new]**
- [ ] All pages listen to a `playlists` event and re-render (Playlists, Tree, Map, Sync, add-to menus)

### 4.3 Playlists page layout
- [ ] Two panes: left playlist tree sidebar, right detail; resizable splitter (240–560 px), width persisted in localStorage `summit.pl.tree`
- [ ] Sidebar header: title "Playlists", `＋` (new playlist, tooltip `newPlaylist`), `＋ Folder` button
- [ ] Selected playlist id persisted in localStorage `summit.pl.sel` (JSON; number or `"rb:<n>"`); default = first playlist if none/invalid
- [ ] Back/Forward integration: view state `{sel}` saved/restored; `open(id)` entry point (from elsewhere, e.g. "Add to"/track info) opens parent folders and selects; selecting a different playlist pushes a nav entry
- [ ] Re-render on language change (`lang` event)

### 4.4 Playlist tree (sidebar)
- [ ] Nested folders: each folder's subfolders first, then its playlists (same order as the rekordbox export); indent 16 px per depth
- [ ] Folder row: ▾/▸ disclosure, bold name, "· N playlists" (recursive count, `nPlaylists`); click toggles open/closed
- [ ] Folders are open by default; closed folder ids persisted in localStorage `summit.closedFolders` (JSON array; also holds rekordbox folder keys `"rb/<path>"`)
- [ ] Folder hover tools: `＋` new playlist inside (`plInFolder`), `⊞` new subfolder (`subfolder`), `✎` rename (`renameTip`), `×` delete (`deleteFolderTip` "Delete folder (keeps its playlists)")
- [ ] Playlist row: name (ellipsized), track count; ` · flow` suffix for legacy `kind:'flow'`; selected row highlighted with left accent bar
- [ ] Mirrored playlist that follows rekordbox but has fewer matched tracks than rekordbox's total shows "n/total" with tooltip `rbPlTip` ("{n} of {t} tracks in Summit") **[WT new]**
- [ ] Empty state: `noPlaylists` ("No playlists yet: lasso a region and save it, or use ＋ on any track")
- [ ] Creating a playlist/subfolder inside a folder opens that folder; selecting a new playlist selects it
- [ ] Opening a playlist from elsewhere opens all its ancestor folders

### 4.5 Drag and drop in the tree (filing)
- [ ] Drag a playlist row onto a folder → move it (`PUT /api/playlists/{id}` `{folder, base}`), only if folder differs
- [ ] Drag a folder onto another folder → move it (`PUT /api/folders/{id}` `{parent}`); client refuses dropping into itself or its own descendants (no drop highlight); server also returns 400 "a folder can't go inside itself"
- [ ] While dragging, a dashed "Drop here for the top level" strip (`topLevel`) appears at the end of the tree; dropping there moves to top level (folder/parent `0`)
- [ ] Drop target highlight (outline) on hovered folder; dragged row dims to 40 %; target folder opens after drop
- [ ] Hint under tree: `dragToFolder` (only when folders exist) + `exportHint`

### 4.6 rekordbox read-only playlists section (sidebar)
- [ ] Separate section under Summit playlists (hairline above): root folder "rekordbox · N playlists", then rekordbox's folder hierarchy rebuilt from each playlist's `folders` path
- [ ] Folders collapsible; state keyed `"rb/<a>/<b>"` in `summit.closedFolders`
- [ ] Row: name, "n" or "n/total" when not all tracks matched; tooltip `rbPlTip`
- [ ] Not draggable, not editable, not renamable, not deletable
- [ ] Hidden entirely while mirroring is on (the Summit "rekordbox" folder stands in) **[WT new]**

### 4.7 Sidebar footer: export, import, mirror
- [ ] **Export to rekordbox** (primary; disabled when no playlists and no likes) → `POST /api/export` → `{xml, m3u8, playlists, folders, tracks, rekordbox}`; then re-reads `GET /api/rekordbox`; toast `exported` ("Exported {p} playlists · {n} tracks → summit.xml")
- [ ] Export writes `data/exports/summit.xml` (a `summit/` folder in rekordbox XML, Summit folders nested; Liked as first top-level playlist when any likes) plus one `.m3u8` per playlist under `data/exports/m3u8/<folder dirs>/` (whole m3u8 dir rewritten each time)
- [ ] Export re-imports a stale rekordbox collection export first, uses rekordbox's own track attrs where known (no cue marks); tracks match by file path
- [ ] Export skips mirrored rekordbox playlists that still follow rekordbox, and folders that end up empty **[WT changed: mirror-aware, empty folders dropped]**
- [ ] **Import rekordbox export** → prompt `rbPathPrompt` prefilled with last path → `POST /api/rekordbox/import` `{path}` → `{path, tracks, matched, playlists, mirror?}`; 404 if file not found ("… not found: in rekordbox, File → Export Collection in xml format"); then reloads `GET /api/library` (rekordbox status, rbPlaylists, and BPMs updated in place); toast `rbImported` ("Read {m} of {n} rekordbox tracks and {p} playlists")
- [ ] Import skips rekordbox root folders in `SKIP_FOLDERS`; supports KeyType 0 (TrackID) and 1 (Location) playlists; matches paths case-insensitively, NFC
- [ ] Server also auto-imports when the export file changed (`load_rekordbox` on library load / stale check) — no UI action needed, but status must reflect it
- [ ] Status line: imported → `rbStatus` ("rekordbox: {n} tracks matched · {p} playlists · exported {ago}") + `rbStale` (" · newer export on disk"); not imported → `rbNone` with the expected path; "ago" formatting: `N min` / `N h` (<48 h) / `N d`
- [ ] **Mirror rekordbox playlists** button (disabled with tooltip `rbMirrorNeed` when no rekordbox playlists read; tooltip `rbMirrorTip` with count) → `POST /api/rekordbox/mirror` `{force: null}` → `{result {playlists, added, updated, same, kept, removed, unmatched}, playlists, folders, rekordbox, rbPlaylists}` (re-imports a stale export first; 400 if no rekordbox playlists) **[WT new]**
- [ ] After mirror: toast `rbMirrored` (+ `rbMirroredKept`), mirror root folder opened, and if a read-only rekordbox playlist was shown, its new Summit copy is selected **[WT new]**
- [ ] Mirror status appended to status line: `rbMirrorOn` (' · mirrored into "{f}", updated {a} ago') + `rbMirrorKept` (count of mirrored playlists you changed) + `rbMirrorErr` (last auto-update failure) **[WT new]**
- [ ] **Stop mirroring** (ghost) with confirm `rbMirrorStopAsk` → `DELETE /api/rekordbox/mirror` → same reply shape, `result {removed, kept}`; toast `rbUnmirrored` **[WT new]**
- [ ] Mirror semantics: top-level "rekordbox" folder (reuses an existing one), rekordbox folders inside; each new collection export auto-updates following copies (add / rewrite / remove); a mirrored playlist you change (tracks, name, folder → version bump) stops following and becomes yours; empty mirror-made folders are deleted **[WT new]**
- [ ] Devices (LAN requests) cannot edit/delete following mirrored playlists (403 "rekordbox playlists are read-only on devices…") or rename/move/delete mirror folders (403); devices can't set `data.rekordbox` **[WT new]**

### 4.8 Playlist detail (right pane)
- [ ] Empty states: no playlist selected → `plPick` ("Pick a playlist on the left") or `noPlaylists`; empty playlist → `plEmpty` ("Empty: add songs with ＋ anywhere (Library, Search, the map, the player)")
- [ ] Kicker: folder path ("A › B"), "rekordbox › …" for rekordbox ones, or "Playlist" (`topLevelShort`) at top level; ` · flow` for legacy flows
- [ ] Title with `✎` rename button (not for rekordbox ones) → prompt → `PUT /api/playlists/{id}` `{name, base}`
- [ ] Stats: track count, total length (`fmtDur`, h:mm:ss), BPM range as 10th–90th percentile (only if any BPM)
- [ ] Buttons: **Play** (from top), **Shuffle** (shuffled copy as queue, label "Shuffled · name"), **Show on map** (`H.open('map','showPlaylist',id)`), **Add all to playlist…** (playlist menu with all tracks), **Send to device** (not for rekordbox ones, hidden when sync unavailable; opens Sync with this playlist preselected `H.open('sync','preselect',id)`), **Delete** (danger, confirm `deletePl`, not for rekordbox ones) → `DELETE /api/playlists/{id}`, then selects first playlist; disabled when list empty
- [ ] **Follow rekordbox again** button for a mirrored playlist you changed whose rekordbox original still exists, while mirroring → confirm `rbMirrorFollowAsk` → `POST /api/rekordbox/mirror` `{force: [id]}` **[WT new]**
- [ ] Hints: rekordbox read-only → `rbPlHint` (how it updates; n of total in Summit; "Add all to playlist…" makes an editable copy); mirrored following → `rbMirrorHint`; mirrored changed → `rbMirrorChanged` (+ `rbMirrorGone` if rekordbox no longer has it) **[WT new: mirror hints]**; tracks off the map → `plOffMap` ("{n} more tracks … aren't on the map …; they stay in it and go to exports and devices")
- [ ] Track table columns: #, heart (like toggle), Title, Artist, BPM, Key, Length, remove `×` (hover-only, editable playlists only) → `PUT /api/playlists/{id}` with id removed
- [ ] Currently playing row highlighted (`player` event)
- [ ] Row click plays the playlist from that track (queue = playlist, label = name); double-click goes to the song on the map (`H.goTo`), clearing text selection; row tooltip `rowTip`
- [ ] Footer hint: `dragToReorderLong` (editable only) + `selectTip`
- [ ] Reorder by dragging rows (editable playlists only): insertion line above/below by pointer half; writes full order `PUT /api/playlists/{id}` `{ids, base}` with off-map ids appended
- [ ] Read-only (rekordbox `kind:'rekordbox'`) playlists: no reorder, no remove, no rename/delete

### 4.9 Multi-select in the playlist table (`H.rowSelect`, shared)
- [ ] ⌘/Ctrl-click toggles a row; Shift-click extends range from anchor (⌘+Shift adds range); ⌘/Ctrl-A selects all rows (incl. not-yet-drawn); Esc clears; plain click clears selection and plays
- [ ] Floating selection bar: "N selected", **Add to playlist** (playlist menu), page action **Remove N** (danger, editable playlists only; one `PUT` removing all), **Clear** (Esc)
- [ ] Selection cleared when switching playlists; right-click "Add to playlist" acts on the whole selection when right-clicking a selected row

### 4.10 Shared playlist pickers (used by every page)
- [ ] "Add to playlist" menu (`H.playlistMenu`): header "Add N to", every `kind:'playlist'` playlist labelled with folder path and count, ✓ when all given tracks already in it, "New playlist…" (prompt → `POST /api/playlists` with tracks; toast `saved`); picking adds only missing ids (toast `addedTo` "{n} added to x" or `alreadyIn`); closes on Esc / click outside / click in another frame; clicking the same anchor toggles it closed; legacy flows not offered
- [ ] "Choose playlist" picker (`H.choosePlaylist`, Tree's ＋ before a playlist is chosen): title, list, "New playlist…"; resolves to id or null on dismiss
- [ ] Right-click track menu entries relevant here: Add to playlist, Tree ("Explore similar" → `H.explore(i)` plants a tree in Tree mode)

### 4.11 Playlist/folder API (endpoints used)
- [ ] `GET /api/playlists?lite=` → playlist array (lite/device: without following mirrors)
- [ ] `POST /api/playlists` `{name, ids, kind='playlist', data=null, folder=0}` → `{id, version: 1}` (device requests drop `data.rekordbox`)
- [ ] `PUT /api/playlists/{pid}` `{name?, ids?, data?, folder? (0 = top), base?}` → full playlist; `409 {conflict: true, playlist}` on version mismatch; 404 "no such playlist" / "no such folder"; 403 for devices on following mirrors; every write bumps `version`, sets `updated`
- [ ] `DELETE /api/playlists/{pid}` → `{ok: true}`
- [ ] `GET /api/folders?lite=` → folder array
- [ ] `POST /api/folders` `{name, parent=0}` → `{id, name, parent}` (name trimmed)
- [ ] `PUT /api/folders/{fid}` `{name?, parent? (0 = top)}` → folder; 400 cycle
- [ ] `DELETE /api/folders/{fid}` → `{ok: true}`; contents (playlists and subfolders) move up to the parent (playlist versions bumped); client then re-reads playlists + folders; confirm text `deleteFolder`
- [ ] `GET /api/rekordbox`, `POST /api/rekordbox/import`, `POST|DELETE /api/rekordbox/mirror` **[WT new: mirror]**, `POST /api/export` (see 4.7)
- [ ] `GET /api/extplaylists` → `{playlists, folders}`: rekordbox + Music.app playlists in app format (read-only) for Wi-Fi sync to phone/JM21 — no desktop UI here, used by devices (see area 6)
- [ ] Device sync source (`sync_api.source`): every playlist with `folder_path`, liked, files; following mirrors excluded **[WT changed]** (area 6)
- [ ] Note: `rbsync.py` (deleted in WT) was My Tags sync, not playlists — belongs to area 5 **[HEAD only, removed in WT]**

### 4.12 Tree page — what it is
- [ ] "Grow a playlist by walking sounds-like": each node is a track; opening it lays out its most similar tracks (minus its ancestors and existing children) as the next level to the right; any number of nodes per level can be opened/added
- [ ] Is a "map mode" in the shell (sidebar item "Tree"; the embedding-space selector stays visible; top search does not drive it)
- [ ] Three panes: left outline (resizable 180–520 px, localStorage `summit.tree.outline`), centre stage (pan/zoom canvas), right playlist (resizable 260–640 px, localStorage `summit.tree.pl`)
- [ ] Entire tree state persisted in localStorage `summit.tree`: `{nodes {id: {id, i, tid, parent, kids, open, depth}}, roots, seq, focus, branch, plId, cam {x, y, s}}`; on restore, drops nodes whose track index no longer matches its track id (library re-laid out), prunes kids/roots/focus/plId
- [ ] Back/Forward: view state `{nodes, roots, focus, cam}`; `plant(i)` entry point used by `H.explore` (right-click "Tree" / "Explore similar" from any page); nav entries pushed on plant, remove node, clear, outline jump

### 4.13 Tree — seeds and outline (left)
- [ ] "Start from a song" search box: 220 ms debounce, `H.find(q)` (shared search, `/api/search`), top 15 results (colour dot, title · artist, BPM) in a dropdown; Enter picks first; Esc clears and blurs; click outside closes; stale responses ignored
- [ ] **＋ Now playing**: plants the current track; toast `treeNothingPlaying` if nothing plays
- [ ] **Clear tree**: confirm `treeClearConfirm` ("Clear the whole tree? (The playlist stays.)")
- [ ] Planting adds a new root below existing trees, focuses it, expands it, camera centres on it
- [ ] Outline: depth-first list of visible nodes, indented 14 px/level, ▾/▸/· marker, cluster colour dot, title · artist, ✓ and greyed when in playlist, focus row highlighted; click jumps (centres + flashes node); double-click goes to the map; tooltip `treeJumpTip`; empty `treeOutlineEmpty`

### 4.14 Tree — stage (centre)
- [ ] Node card 240×58 (root 64 high): title, artist, "BPM · key · length", left border in cluster colour (follows current embedding space; recoloured on `space` change)
- [ ] Card states: focus (yellow), playing (▶ prefix), added to playlist (dimmed 42 %), root accent
- [ ] Card buttons: `＋`/`✓` add/remove from playlist (`treeAdd` / `removeFromPl`), `›`/`‹` expand/collapse (`treeExpand`/`treeCollapse`), hover `×` remove node and its subtree (`treeRemove`)
- [ ] "More like this" dashed button under an open node's last child (`treeMore`) → fetches `branch` more neighbours
- [ ] Bezier edges parent→child in child's cluster colour; edges on the focus path drawn "hot" (thicker, glow)
- [ ] Layout: levels left→right (300 px columns), each leaf one row, parents centred on children, 40 px between trees; new cards animate out of their parent (0.28 s ease)
- [ ] Neighbours via `GET /api/neighbors?i=&k=&space=` → `[track index…]` (cosine in full embedding of current space; client cache, cleared after retrain); requests `want + ancestors` then filters
- [ ] Branch control (segmented 5 / 8 / 12, tooltip `treeBranchTip`): how many similar tracks each open adds; persisted in `summit.tree`
- [ ] Click card: focus + play it with queue = its sibling level (label "Similar to <parent>" or "Tree"); double-click: go to map; drag card onto playlist pane; tooltip `treeCardTip`
- [ ] Camera: drag background to pan (grab cursor), wheel/trackpad scroll pans (Shift = horizontal), pinch or ⌘/Ctrl+scroll zooms at cursor (0.2–2.5×); zoom buttons − / Fit / + (Fit: bounds of visible nodes, max 1.2×, animated); camera persisted
- [ ] After expanding, camera moves minimally to keep node + children in view (`reveal`); jumps centre at ≥0.8× and flash the node twice
- [ ] Empty stage hint `treeEmpty`; floating help note `treeHelp` (shown with help layer)
- [ ] Keyboard (when focus set, not typing, no modifiers): ↑/↓ previous/next sibling, → expand or go to first child, ← collapse or go to parent, Enter or `a` toggle add, `p` play focused with level queue

### 4.15 Tree — playlist pane (right)
- [ ] Header "Playlist" + `<select>`: "Choose a playlist…" (`treePickPl`), every `kind:'playlist'` playlist as "path › name (count)", "New playlist…" (prompt → create, becomes target); chosen id persisted as `plId`
- [ ] With a playlist: stats (tracks, length, BPM min–max), **Play all**
- [ ] Rows: #, colour dot, title · artist, BPM, heart, `×` remove; " ⌖" marker when the track is in the tree; playing row highlighted; tooltip `treePlRowTip`
- [ ] Row click plays playlist from there and, if that track is in the tree, focuses and centres its node; double-click goes to map
- [ ] Empty states: no playlist → `treeNoPl`; empty → `treePlEmpty`
- [ ] Pressing ＋ (or dropping) without a chosen playlist opens the choose-playlist picker anchored at the button
- [ ] Drop a tree card onto the pane at an insertion point (line indicator, pane outline while dragging) → inserts or moves it there (`PUT /api/playlists/{id}` `{ids, base}`)
- [ ] Drag pane rows to reorder (off-map ids kept at end)
- [ ] Add via ＋ / Enter appends (or inserts at a position) and removes duplicates; toggling an added track removes it

### 4.16 Things the web code relies on that the native app must provide itself
- [ ] `prompt()`/`confirm()` dialogs for names and deletes → native sheets/inline editing (design rules prefer undo over confirm)
- [ ] Toasts for every error (`err.message` from server `detail`)
- [ ] All strings bilingual (keys above live in `i18n.js`; Japanese must be kept)

## 5. Tagging, Known tags, rekordbox, loudness, health

**Big picture for builders.** The working tree (WT) **removes Summit's own tagging system entirely**: Summit tags and
their classifiers (`tags.py`), the taxonomy (`taxonomy.py`), Known-tags lookups (`known.py`: Discogs, Last.fm, file
genres; `musicbrainz.py`: MusicBrainz + remix/version finder), Discogs-style auto-naming of map regions (`label.py`),
the Summit→rekordbox My Tags sync (`rbsync.py`), vibes, tag search, and the old Tag page (`tag.html`). `db.drop_tagging()`
drops tables `tags, track_tags, tag_evidence, ext_meta, mb_cache` (+ `clusters.styles/vibes`, `tracks.isrc`) once, after
backing the DB up to `data/backups/summit-…-before-tagging-removed.db`. `/api/library` no longer sends tags/scores.
Tagging now happens **in rekordbox by hand**; Summit's new Tagging page (`tagging.html`, untracked) only **reads**
rekordbox's My Tags and reports coverage. What survives: rekordbox lock (rbguard), backups/restore, library health,
loudness. The native app should build the WT feature set; the **[HEAD only]** list below is for the record (do not port
unless the user asks).

User constraints (binding): tag vocabulary is rekordbox My Tag columns Genre / Beat / Sound (mood, texture, era, edit) /
Components (vocals, lead), energy dropped; **never write rekordbox star rating or colour**; rekordbox only through
`summit.rbguard`; **never unlock the lock programmatically** (unlocking is a user action in the UI only).

**WT leftovers that are broken (call removed routes) — do not copy, decide/replace:**
- [ ] Tools popup "Known tags" part (`tags`) calls `/api/tags/info`, `/api/tags/run`, `/api/tags/resolve`, `/api/tags/keys` → 404 in WT **[WT changed: UI not yet updated; drop]**
- [ ] Tools popup "rekordbox My Tags" part (`rb`) calls `/api/rekordbox/tags` and `/api/rekordbox/tags/sync` → 404; its Restore calls `/api/rekordbox/tags/restore` which WT renamed to `/api/rekordbox/restore` **[WT changed: keep lock + backups/restore + blocked log, drop sync]**
- [ ] Track info dialog (`H.trackInfo`, core.js) still calls `/api/tags/why`; WT replacement is `GET /api/track/info?i=` (track + loudness only) **[WT changed]**
- [ ] Track info "Wrong match" button calls `/api/tags/source` **[HEAD only, removed in WT]**
- [ ] Remixes & edits dialog (`H.versionsList`) calls `/api/tags/versions` **[HEAD only, removed in WT]**
- [ ] Search page still calls `/api/search/tags` (removed) (area 3) **[WT changed]**
- [ ] Map page tag tab / colour-by-tag / accept-reject chips / "Name as vibe" call `/api/tags`, `/api/vibes` and read `data.scores` (area 2) **[HEAD only, removed in WT]**
- [ ] i18n has orphan "Rhythm fingerprints" strings (`rh.title`, `rh.sec`, `rh.run`, …) with no UI, and they share the `rh.` prefix with library-health keys — rename on port

### 5a. Tagging page (WT `tagging.html`, sidebar "Tagging", view id `tag`) **[WT new]**
- [ ] Sidebar item "Tagging" (tag icon) opens the page; nav label key `mode.tagging` (was `mode.tag` "Tag") **[WT changed]**
- [ ] Page is no longer a map mode (MAPMODES no longer includes `tag`): no map, no space/colour controls in header **[WT changed]**
- [ ] Header: title "Tagging", "read at" line `From rekordbox, read at {time}` (or "Reading rekordbox…" while busy), button "↻ Check again" **[WT new]**
- [ ] Check again → `GET /api/rekordbox/tagging?refresh=1`; button disabled + blinking "◌" spinner while busy **[WT new]**
- [ ] First open → `GET /api/rekordbox/tagging` (server cache); if result `at` older than 60 s, auto re-reads with `refresh=1` **[WT new]**
- [ ] Auto-refresh when returning to the page (mode switch) or when the app window regains focus (back from rekordbox), if data >60 s old **[WT new]**
- [ ] Response: `{total, played, played_tagged, tagged, sources:[{key:local|streaming,total,played,played_tagged}], columns:[{name,tags,played_tagged,top:[[tag,n]…]}], untagged_n, untagged:[{id,title,artist,plays,path,streaming,i}], at, error}` (`untagged` ≤500, most played first; `i` = Summit index matched by normalised path, null for streaming / not in Summit) **[WT new]**
- [ ] Definitions: played = rekordbox DJ Play Count ≥1; tagged = ≥1 My Tag in any column; streaming (SoundCloud/Spotify) entries counted; rekordbox sampler sounds excluded; read from a temp copy via `rbguard.snapshot()` (read-only) **[WT new]**
- [ ] Big bar 1 "Played tracks with My Tags": % (34 px figure) + "{n} of {t} tracks with at least one DJ play have a My Tag" + green progress bar **[WT new]**
- [ ] Big bar 2 "Tracks with a DJ play": % + "{n} of {t} tracks in rekordbox have been played at least once" + bar **[WT new]**
- [ ] "Breakdown" (the why view) › "Played tracks tagged, by source": meter per source (Files / Streaming) `n / of · %`, plus line "Files: n of t played · Streaming: …" **[WT new]**
- [ ] Breakdown › "Played tracks with a tag in each My Tag column": meter per rekordbox My Tag column (in rekordbox's Seq order), tooltip "{n} tags in this column", below it the top 6 tags with counts "Deep House 41 · …" (+ " …" if more); "none on a played track yet" / "no tags in this column yet"; "No My Tags in rekordbox yet." when no columns **[WT new]**
- [ ] Breakdown footnote: "{n} of the {t} tracks with a My Tag have no DJ play yet, so they aren't counted above." **[WT new]**
- [ ] "Played, not tagged yet" list (count in header; sub "Most played first. Tag them in rekordbox; this page reads it again when you come back.") **[WT new]**
- [ ] List row: title · artist, "{n} plays"/"1 play"; rows in Summit are clickable, playing row highlighted (follows player) **[WT new]**
- [ ] Row not in Summit: static, tooltip = file path, pill "streaming" or "not in Summit" **[WT new]**
- [ ] Click row → play it with queue = all playable untagged rows, queue label "Played, not tagged" **[WT new]**
- [ ] Double-click row → `H.dblGoTo` (go to the track on the map / its place) **[WT new]**
- [ ] Right-click row → standard track context menu (shell) **[WT new]**
- [ ] "Play" button (primary) → plays all playable untagged as queue "Played, not tagged"; disabled if none in Summit **[WT new]**
- [ ] "Save as playlist" → name prompt (default "Played, not tagged") → `POST /api/playlists {name, ids}`; toast "Saved {x}" or error toast **[WT new]**
- [ ] "Showing the {n} most played of {t}." when list is capped at 500 **[WT new]**
- [ ] Empty states: "No DJ plays in rekordbox yet." (played=0); "Every track you've played has a My Tag." (green, nothing to do) **[WT new]**
- [ ] Loading state: indeterminate progress bar centred **[WT new]**
- [ ] Error: network error message; server `error` → "{error}" + hint "Summit couldn't read rekordbox's library. Is rekordbox installed on this Mac?" **[WT new]**
- [ ] Footer hint explaining read-only, what counts as played/tagged, sampler exclusion **[WT new]**
- [ ] Language switch re-renders all text **[WT new]**
- [ ] Responsive: two-column bars and breakdown/list split; stack under 1100/760 px **[WT new]**
- [ ] localStorage: none **[WT new]**

### 5b. Old Tag page (HEAD `tag.html`) **[HEAD only, removed in WT]**
- [ ] Sidebar of every Summit tag grouped by category, each with confirmed count and "n?" suggested count (score >0.6); click filters table + colours map by that tag **[HEAD only, removed in WT]**
- [ ] Sidebar Playlists list as scopes **[HEAD only, removed in WT]**
- [ ] Map (galaxy) above a table with resizable splitters (localStorage `summit.tag.side`, `summit.tag.map`) **[HEAD only, removed in WT]**
- [ ] Ctrl-lasso on map → scope (shift adds); scope pill (All / Lasso / Search "x" / playlist); search sets scope **[HEAD only, removed in WT]**
- [ ] "Untagged only" checkbox; table cols: cluster colour bar, tick, ▶, ♥, Title, Artist, BPM, Key, Cluster, Tags (removable chips), Suggested (chips with score, accept/reject) — first 300 rows **[HEAD only, removed in WT]**
- [ ] Bulk bar for ticked rows: "Confirm top suggestion", "Add tag…" select, "Save as playlist", "＋ Add to playlist" **[HEAD only, removed in WT]**
- [ ] `POST /api/tags {ids, tag, status: confirmed|rejected|clear}` → `{tag, trained, scores[]}`; `POST /api/vibes {name, ids}` (new Vibe tag) **[HEAD only, removed in WT]**
- [ ] Row hover highlights the dot on the map; dblclick go-to; back/forward restore scope/tag/untagged **[HEAD only, removed in WT]**

### 5c. Known tags (Tools › Known tags; Discogs, Last.fm, MusicBrainz) **[HEAD only, removed in WT]**
- [ ] Coverage per source: "looked up d of t (m matched)", breakdown by match kind (exact/remix/artist/none…), "n to go", "no key" error **[HEAD only, removed in WT]**
- [ ] Per-source "Look up {x}" button → `POST /api/tags/run?source=musicbrainz|discogs|lastfm`; all → `POST /api/tags/run`; Stop → `DELETE /api/tags/run`; job progress meter + log **[HEAD only, removed in WT]**
- [ ] "Re-resolve" → `POST /api/tags/resolve` → `{genre_confirmed, beat_confirmed}` **[HEAD only, removed in WT]**
- [ ] Confirmed tags per axis by source (file/musicbrainz/discogs/lastfm/audio/rule) from `GET /api/tags/info` → `{total, lookups:{musicbrainz|discogs|lastfm:{key,done,pending,matches,rejected,details_pending}}, axes, job}` **[HEAD only, removed in WT]**
- [ ] API keys form (MusicBrainz contact, Discogs token, Last.fm key; password fields, never echoed) → `POST /api/tags/keys {discogs?, lastfm?, musicbrainz?}` → per key `{ok, error}` **[HEAD only, removed in WT]**
- [ ] "Remixes & edits…" dialog → `GET /api/tags/versions` → `{rows:[{id,looked,original,have}], total, looked, found, in_library}`; filters All / Have original / Found / Not found / Not looked up; ▶ play, MusicBrainz ↗ links **[HEAD only, removed in WT]**
- [ ] Track info sources panel: tags by axis with who decided; MusicBrainz (recording, original, credits, ISRC pill, artist genres, links), Discogs (top 3 releases w/ thumb, label, catno, styles, link), Last.fm tag chips, file genre mapping, audio-model tiebreak, "How it adds up" evidence table, "What goes to rekordbox", versions in library; "Wrong match" → `POST /api/tags/source {i, source, rejected}` (confirm first) — data from `GET /api/tags/why?i=` **[HEAD only, removed in WT]**
- [ ] Map region names auto-derived from Discogs styles (`label.py`, `summit label`); WT keeps only user-given names (area 2) **[HEAD only, removed in WT]**
- [ ] Tag phrases in search (“4x4 garage”) lift tagged tracks; `GET /api/search/tags?q=` → `{tags, rest, confirmed, likely}` (area 3) **[HEAD only, removed in WT]**
- [ ] CLI `summit tags update|fetch|resolve|status`, `summit label` **[HEAD only, removed in WT]**

### 5d. rekordbox My Tags sync (Tools › rekordbox My Tags) — sync part **[HEAD only, removed in WT]**
- [ ] Plan view from `GET /api/rekordbox/tags` → `{running, lock, plan:{tracks, in_rekordbox, cats:{Genre|Beat|Sound|Components:{confirmed,likely,tags:[[tag,n]]}}}, current:{cats:[{name,tags}],links,tracks}, error, backups, last, likely, min_train}`: per-category tracks (confirmed · likely), tags list, "rekordbox now", last sync time **[HEAD only, removed in WT]**
- [ ] "Send to rekordbox" (confirm dialog) → `POST /api/rekordbox/tags/sync` → `{links_added, links_removed, tracks}` / `{unchanged}` / `{noop, locked}`; 423 when rekordbox is open **[HEAD only, removed in WT]**
- [ ] Track info "What goes to rekordbox" per category (confirmed / likely chips) **[HEAD only, removed in WT]**

### 5e. rekordbox lock, backups, restore, blocked log (surviving; was inside the My Tags + Health tool parts)
- [ ] Lock row (shown atop both rekordbox tool parts): "🔒 Locked: Summit can't change rekordbox" / "🔓 Unlocked until you lock it" / "🔓 Unlocked for the next sync only" **[WT: keep]**
- [ ] Buttons when locked: "Unlock for one sync" (once) and "Unlock" (ghost, confirm "Unlock until you lock it again? … always with a backup first"); when unlocked: "Lock" (primary) → `POST /api/rekordbox/lock {locked, once}` → `{locked, once, at}` **[WT: keep; user-initiated only, never automatic]**
- [ ] Lock hint: "Every change Summit makes to rekordbox goes through this lock. While locked, any attempt does nothing and is listed below." **[WT: keep]**
- [ ] Lock state + running polled: `GET /api/rekordbox/running` → `{running, lock:{locked, once, at, blocked:[{at, action, caller}]}}` (every 5 s while Tools open, 1.5 s while a job runs) **[WT: keep]**
- [ ] "Blocked while locked ({n})" expandable: time · action (caller) for the last 10 no-op'd writes **[WT: keep; was in My Tags part, needs a new home]**
- [ ] "Backups (n)" expandable: stamp + note ("before: fix missing files…"), Restore button (disabled if rekordbox running or locked); confirm "Put rekordbox's library back to backup {s}? (The current state is backed up first.)" → `POST /api/rekordbox/restore {stamp}` → `{restored, backup}` / `{noop, locked}`; 404 unknown, 423 rekordbox open; message "Restored {s}. Open rekordbox to check." **[WT changed: route renamed from /api/rekordbox/tags/restore]**
- [ ] Backups list source in WT: `GET /api/rekordbox/health` `backups:[{stamp, note, …counts}]` (kept 10) **[WT changed]**
- [ ] No-op message "rekordbox is locked: nothing was written."; "Unlock to sync or restore." hint when locked **[WT: keep]**
- [ ] Running warning "rekordbox is open. Quit it to send (it would overwrite the change when it closes)." and 423 errors mapped to it **[WT: keep]**
- [ ] Tool header status icon for the rb part: 🔒 / 🔓 **[WT: keep]**
- [ ] CLI `summit rekordbox lock` exists (lock only) **[WT new]**

### 5f. rekordbox library health (Tools › rekordbox library health, part `rbh`)
- [ ] Load `GET /api/rekordbox/health[?refresh=1]` → `{total, streaming, missing:[{id,title,artist,path,cues,playlists,plays,added,in_dup_playlist,candidates[≤4],action:relocate|merge|null,new,other,reason}], duplicates:[{path,keep,extra[],warn}], dup_playlist, not_in_rb, not_in_rb_list[≤300 {id,artist,title,i}], fixable, at, error, running, lock, backups}` (cached server-side until refresh) **[WT: keep]**
- [ ] Lock row on top (5e) **[WT: keep]**
- [ ] Counts: "Files rekordbox can't find" (red if >0), "… found again (moved or renamed)", "… not on this Mac" (red), "Files with two rekordbox entries" (red), "Summit tracks not in rekordbox (no My Tags)"; line "{n} entries in rekordbox ({s} streaming, not checked) · checked {time}" **[WT: keep; "no My Tags" wording refers to removed sync]**
- [ ] "Missing files (n)" list (open by default when fixable): title · artist, "{c} cues · {p} playlists · {n} plays", old path, "→ new path" (green), action label ("Point it at the file" / "…and join the other entry into it"), reason ("moved or renamed · 3 possible files, closest picked"), other entry's work; unfixable rows show reason in red ("not found in the Music library", "another missing entry matches the same file") **[WT: keep]**
- [ ] "Duplicates (n)" list: path, Keep: who + work, each extra "Collect for removal" / "Already in “Duplicates – remove”" + work · added date; warn line in red **[WT: keep]**
- [ ] "Not in rekordbox (n)" list of Summit tracks (click → Track info) + hint to import them in rekordbox **[WT: keep]**
- [ ] "Fix {n} (backs up rekordbox first)" primary, disabled if nothing fixable or rekordbox running or locked; hint "Unlock above (one sync is enough) to fix." **[WT: keep]**
- [ ] Fix confirm text (nothing deleted, backup first) → `POST /api/rekordbox/health/fix {ids?}` → `{relocated, merged, duplicates_collected, playlist_entries_moved, backup}` / `{unchanged}` / `{noop, locked}`; 423 when rekordbox open; then re-check **[WT: keep]**
- [ ] Result messages: "Done: {r} relocated, {m} merged, {d} duplicates collected, {p} playlist entries moved. Backup {b}." / "Nothing to fix." / no-op locked **[WT: keep]**
- [ ] "Check again" button → refresh=1 **[WT: keep]**
- [ ] Hint "In rekordbox: open the playlist “Duplicates – remove” ({n}), select all, right-click › Remove from Collection." when dup playlist non-empty; general how-it-works hint **[WT: keep]**
- [ ] Header status: "!" if fixable or duplicates or error, "✓" otherwise **[WT: keep]**
- [ ] Server-side `ids` param exists (fix only chosen entries) but UI always fixes all — native could add per-row selection **[WT: keep]**
- [ ] Fix never deletes entries, never touches rating/colour; goes through `rbguard.write` (backup, lock, rekordbox-closed check) **[WT: keep]**

### 5g. Loudness (Tools › Loudness, part `loud`; Track info section)
- [ ] `GET /api/loudness` → `{total, measured, failed, pending, median, outlier_db(3.0), hist:[[lufsBucket,n]], n_quiet, n_loud, quiet[≤40], loud[≤40] (each {id,lufs,peak,lra,artist,title,trim,clips}), job}` **[WT: keep]**
- [ ] Row "Measured  m / t · {n} unreadable" **[WT: keep]**
- [ ] "Your library's typical level (median)  X LUFS" **[WT: keep]**
- [ ] Histogram (1-LUFS buckets, −30…0, median bucket in yellow, per-bar tooltip "b…b+1 LUFS: n", axis labels) **[WT: keep]**
- [ ] Expandable "Quiet: {n} tracks {d} dB or more under" and "Loud: …over": rows title · artist with trim "+4.2 dB" (red if boosting would clip), tooltip "LUFS · dBTP · clip note"; click row → Track info; "The {n} furthest shown; the playlist has them all." **[WT: keep]**
- [ ] "Make a playlist of all {n}" → `GET /api/loudness/outliers?which=quiet|loud` → `{ids, name:"Quiet: −3 dB or more from X LUFS"}` → `POST /api/playlists`; message "Playlist “{name}” made ({n} tracks). It goes to rekordbox with the next export." **[WT: keep]**
- [ ] "Measure ({n} to go)" → `POST /api/loudness/run`; Stop → `DELETE /api/loudness/run`; progress meter with stage label + n/total, stop hint, log on failure **[WT: keep]**
- [ ] Header status: "…" running, pending count, or "✓" **[WT: keep]**
- [ ] Explanation hint (ffmpeg EBU R128, files never changed, Auto Gain vs USB export, Update library measures new tracks) **[WT: keep]**
- [ ] Track info › Loudness: Integrated LUFS, True peak dBTP, Loudness range LU, "Trim {±t} dB to match your library's typical {m} LUFS." (red if |trim|≥3), clip note; "not measured" hint or error text — from `GET /api/track/info?i=` → `{track:{album,year,format,file}, loudness:{lufs,peak,lra,error,median,trim}}` **[WT changed: was inside /api/tags/why]**

### 5h. Tools popup mechanics relevant to this area
- [ ] Tools part order (WT index.html): lib, stream, tags, loud, rb, rbh — native: lib, stream, loud, rekordbox (lock/backups/blocked), rbh **[WT changed: tags + rb-sync parts are dead]**
- [ ] Section header with status glyph (✓ done / count to do / … busy / ! needs you / 🔒🔓) and subtitle **[WT: keep]**
- [ ] Polling: 1.5 s while any job runs, 5 s while Tools open; open `<details>` stay open across re-renders **[WT: keep]**
- [ ] Errors: toast on any failed action, plus inline red message in the part **[WT: keep]**
- [ ] localStorage: none for these parts **[WT: keep]**

## 6. Sync, Devices, Settings

Sources: `web/sync.html`, `web/settings.html`, shell bits in `web/index.html` (sidebar LED, Tools › Phone streaming) and `web/core.js` (`H.sendToDevice`), `sync/api.py`, `sync/wifi.py` (WT new), `sync/fiio.py`, `sync/garmin.py`, `sync/mtp.py`, `sync/library.py`, `sync/itunes.py`, `sync/common.py`, `sync/rekordbox_sd.py`, `lan.py`, `streaming.py`, `media.py`, `service.py`, `bundle.py`, `app.py`, `server.py`.
Tags: **[WT new]** = only in the working tree; **[WT changed]** = differs from HEAD; **[HEAD only, removed in WT]**.

### 6.1 Access rules (backend behaviour the app must respect)
- [ ] All `/api/sync/*`, `/api/lan/info|settings|devices`, `/api/sync/wifi` are **local-only** (`sync/api.py local_only`): 403 "Device sync is only available in the Summit app on this Mac." for non-127.0.0.1 or relayed (x-forwarded-*, tailscale-*) requests; non-GET with a foreign `Origin` → 403 "forbidden". Native app on 127.0.0.1 passes.
- [ ] If `/api/sync/devices` or `/api/sync/config` returns 403, the UI hides every `.synconly` element (Sync sidebar entry, Settings › Devices, Settings › Wi-Fi sync, "Send to device…" button) and Sync page shows `sy.desktopOnly` ("Device sync works in the Summit app on the Mac the devices are plugged into."). Native app: keep a graceful state for a remote server URL (`SUMMIT_SERVER`).
- [ ] One device job at a time (`common.start_job`): a second start → 409 `Busy: <title>`; the UI swallows "Busy" silently when re-reading contents, otherwise toasts the error.
- [ ] Garmin jobs run in an isolated child process (`start_isolated_job`): Cancel = "Stopping — closing the connection cleanly…" message, up to 15 s then SIGTERM/kill; 120 s with no progress → error "The watch stopped responding. Unplug it, plug it back in, and try again."; worker crash → "The device worker exited unexpectedly (code N)."
- [ ] Sync config file is shared with the standalone MusicSync app: `~/Library/Application Support/MusicSync/config.json` (Garmin track index per watch also lives there; caches in `~/Library/Caches/MusicSync`).

### 6.2 Sidebar / shell integration
- [ ] Sidebar "Sync" entry with an LED: green = a device connected, yellow/busy = a sync job running, off otherwise; tooltip = names of connected devices (`index.html syncPoll`).
- [ ] Shell polls `GET /api/sync/devices` every 8 s (skipped when the window is hidden); 403 → hide sync UI and stop polling.
- [ ] Restoring last mode: if last mode was `sync` but sync is unavailable, open Map instead (`summit.mode` localStorage).
- [ ] `H.sendToDevice(pid)` → opens Sync and **preselects** a Summit playlist: ticks it for the device on screen (FiiO if FiiO is open, else Garmin), sets source filter to Summit, clears text filter, saves FiiO picks if FiiO, switches device if needed, toast `sy.preselected` ("“{x}” is ticked for {d}: preview, then sync"); unknown/unsyncable → toast `sy.notSyncable`. Triggered by Playlists › "Send to device…" (tooltip: "Pick it for the Garmin in Sync (the FiiO card gets every playlist)"; hidden for rekordbox playlists and when sync unavailable). **[WT changed: FiiO preselect now saves picks immediately]**
- [ ] Back/forward history: Sync view state saved = `{device}`; restoring opens that device.
- [ ] Sync events: page listens to `playlists` (Summit playlist change → reload library summary quietly after 800 ms, or mark stale if Sync not on screen), `mode` (entering Sync → reload devices + stale library), `syncconfig` (Settings saved → reload config, force-reload library, devices), `lang` (re-render).

### 6.3 Sync page — header
- [ ] Title "Sync"; library line: `Summit: {n} playlists · rekordbox: {path ~-abbreviated}, exported {ago} ago, {n} playlists · Music app: {n} playlists · {n} tracks can go to devices`; rekordbox missing → "rekordbox: no collection export (optional)"; iTunes error text shown inline; tooltip lists errors. Error state: line in magenta with the error message.
- [ ] "Reload playlists" button → `POST /api/sync/library/reload` (force re-read of music-folder index, rekordbox XML, Music app) — shows "Reading playlists…" meanwhile.
- [ ] "Settings" button → opens Settings scrolled to the Devices section (`H.open('settings','focus','devices')`).
- [ ] `GET /api/sync/library` → `{library_root, rekordbox:{path, mtime, playlists, error?}, itunes:{playlists, tracks, error?}, tracks, mirror, mirror_bytes, streaming, missing, outside, playlists:[{name, source: summit|rekordbox|itunes, id, label, count, syncable, bytes}]}`. Summit playlists include "Liked" (id `liked`) and folder-path labels ("A › B"); duplicates renamed "<name> (rekordbox)" / "(iTunes)". Unchanged rekordbox mirror playlists in Summit are excluded (rekordbox's own offered instead). **[WT changed: mirror exclusion via `rekordbox.following`]**

### 6.4 Sync page — device list (left column)
- [ ] Two device tiles: Garmin (watch icon) and FiiO MicroSD (card icon); kind line `sy.kind.garmin` "Watch · the playlists you pick" / `sy.kind.fiio` "JM21 card · library + playlists"; LED + state Connected / Not connected / Syncing; detail line (MTP device name when connected over MTP, else `detail`); warning line (e.g. "libmtp missing — run: brew install libmtp"); storage bar "{free} free of {cap}".
- [ ] Click or Enter on a tile selects it; selection persisted in localStorage `summit.sync.device`; default = first connected device, else first.
- [ ] Hot-plug: while Sync is on screen and visible, re-poll `/api/sync/devices` every 3 s; on connect/disconnect change re-render contents and auto-read contents of a connected selected device.
- [ ] `GET /api/sync/devices` → `{devices:[{id: garmin|fiio, name, kind, connected, busy, detail, mode?: volume|mtp, free?, capacity?, warning?, mount? (fiio), writable? (fiio)}]}`. Garmin detected via USB vendor 0x091E (MTP) or a mounted volume with GARMIN/ (mode `volume`); FiiO = configured mount point is a mount.
- [ ] Empty state when no device selected: "Pick a device".

### 6.5 Sync page — selected device: "On device" panel
- [ ] Device head: name, LED + detail (or "Connected"/"Not connected"); FiiO connected → **Eject** button → `POST /api/sync/eject/fiio` (runs `diskutil eject`) → toast "Card ejected: safe to remove."; error → toast stderr.
- [ ] "Refresh" button → re-read contents; disabled when disconnected or a job is running.
- [ ] Reading contents: `GET /api/sync/contents/{dev}` returns cached `{contents}` instantly (shown at once), then `POST /api/sync/contents/{dev}` starts a `contents` job; while running shows the job message ("Opening the watch…", "Reading the watch… N files", "Scanning card…") with an indeterminate bar inside the panel (not the job box); error shown inline in magenta.
- [ ] Contents result: model line (Garmin), stats "N tracks · size", "N playlists", storage bar, Garmin `unmanaged` hint "{n} tracks on the watch weren't sent from here; sync leaves them alone.", playlist list with per-playlist track counts ("No playlists" when empty).
  - Garmin contents: `{model, tracks, track_bytes, managed, unmanaged, playlists:[{name, tracks, library_name}], free, capacity}`; FiiO: `{tracks, track_bytes, playlists:[{name, tracks}], free, capacity}` (counts .m3u/.m3u8 in Documents/).
- [ ] Disconnected Garmin: "Connect the device to see what's on it."
- [ ] Disconnected FiiO → **Wi-Fi card status** instead **[WT new]**: `GET /api/sync/wifi` → `{last: {device, at, status, note, added, added_bytes, deleted, playlists, errors, tracks, free, capacity, pending_delete} | null, paired: [names]}`; text `sy.wifiCard` (card is in the player, syncs selection over Wi-Fi itself), "Last Wi-Fi sync from {d}: {a} ago." + result (`sy.wifiDid` copied/removed/playlists, `sy.wifiSame` already up to date, or status note on failure), "never synced" hint `sy.wifiNever` with instructions, storage bar from the report, and `sy.wifiPair` hint when no device is paired. Re-polled every 15 s while FiiO is selected and disconnected.
- [ ] "Delete all music…" (danger) → modal "Delete all music?" with device-specific text (`sy.wipeGarmin`: whole Music folder incl. music not sent from here; `sy.wipeFiio`: Music/ audio + Documents/ playlists + Summit/library.json, PIONEER/ etc. left alone); requires typing `DELETE` to enable "Delete everything" → `POST /api/sync/wipe/{dev}` `{confirm:"DELETE"}` (400 "confirmation missing" otherwise). Disabled when disconnected or busy. (Irreversible; keep typed confirmation even under the "undo instead of confirm" rule.)

### 6.6 Sync page — "what to sync" panel
- [ ] Title: Garmin "Playlists for the watch"; FiiO "On the card".
- [ ] FiiO only: scope segmented control **Whole library / Only these playlists** (`fiio_scope`); explanation line (`sy.cardLib` "{n} tracks · {b}, plus the songs in the playlists picked below" from `mirror`/`mirror_bytes`, or `sy.cardPl` "…anything else on the card is removed"); notes: `sy.cardNote` (m3u8 in Documents/ + Summit/library.json so the JM21 Summit app plays from the card) and "Skipped: N streaming tracks (no file), N missing on disk, N outside the music folder."; subheading "Playlists for the card".
- [ ] Source segmented filter: All / Summit / rekordbox / Music app; text filter "Filter playlists" (live, keeps focus/caret).
- [ ] "Select all" (or "Select shown" when filtered) — ticks syncable rows shown; "Deselect all" — clears all (or only shown rows when filtered); disabled when nothing picked.
- [ ] Picker grouped by source with headings (Summit, rekordbox, Music app); each row: checkbox, label (folder path), count "syncable / total · size"; rows with 0 syncable disabled; Garmin rows already on the watch get an "on the watch" marker (from contents `library_name`) + tooltip.
- [ ] Music app group empty → hint `sy.itNone` ("The Music app has no playlists of your own yet…"); no matches → "No matches".
- [ ] Selection summary footer: "{p} playlists · up to {n} tracks · {b}" or "Pick at least one playlist" (blank for FiiO whole-library scope).
- [ ] Picks state: Garmin picks from config `garmin_playlists`; FiiO: `fiio_playlists` null = "all playlists" (auto-ticks every syncable one, stays "all" until a box is unticked; re-ticking all returns to null).
- [ ] FiiO picks/scope **auto-saved** 400 ms after each change → `POST /api/sync/config {fiio_playlists, fiio_scope}` (the player reads them over Wi-Fi) **[WT new]**; error → toast.
- [ ] Playlist names are sent in library order regardless of tick order.
- [ ] "Preview sync ›" primary button; disabled when disconnected, busy, library not loaded, or (Garmin / FiiO playlists-scope) nothing picked.

### 6.7 Preview (plan) → Sync
- [ ] Preview → `POST /api/sync/plan/{dev}` body Garmin `{playlists:[names]}` (400 "No longer a playlist: …" for unknown names), FiiO `{playlists:[names]|null, scope}` (also saves FiiO picks) → `plan` job (job box hidden on completion) → modal "Sync preview: {device}".
- [ ] Garmin plan table: Playlists, Tracks in those playlists, Already on the watch, To send (n · ~size), …of which need converting to MP3 (if any), To remove (no longer picked), To replace (changed on the Mac), Playlists to remove from the watch, Other music on the watch (left alone), Free space now, Net change (±).
  - Response `{model, playlists_selected, tracks_selected, unchanged, add, add_bytes, transcode, delete, replace, delete_bytes, playlists_delete, unmanaged, free, capacity, net, fits, add_sample[15]}`.
- [ ] FiiO plan table: Tracks on the card after sync, Unchanged, To copy (n · size), To delete (no longer picked or in the library) (n · size), To rename (FiiO-safe names), Kept (Mac copy missing), Playlists to write, Old playlists to remove, ._ / .DS_Store files to remove (n · size), Free space now, Net change.
  - Response `{unchanged, add, add_bytes, delete, delete_bytes, rename, kept_orphans, tracks, playlists_write, playlists_delete, sidecars, sidecar_bytes, free, net, fits, add_sample[15], delete_sample[15], skipped_streaming, skipped_missing, skipped_outside}`.
- [ ] Expandable samples "Tracks to add" / "Tracks to delete" (first 15 + "and N more").
- [ ] `fits=false` → error "Not enough free space on the device." and Sync now disabled; nothing to add/delete/rename → "Tracks are up to date; syncing just refreshes playlists."
- [ ] Plan errors surface as job errors, e.g. FiiO "Two tracks map to the same card path … Rename one of them in Music.app.", "N paths contain characters exFAT cannot store, e.g. … Rename them in Music.app."
- [ ] "Sync now" → `POST /api/sync/sync/{dev}` with the same args as the preview (Garmin also saves `garmin_playlists`); Cancel closes.
- [ ] After a sync/wipe finishes: reload devices, re-read contents 300 ms later.

### 6.8 Job box (progress)
- [ ] Shown below the device for plan/sync/wipe jobs (not for contents reads): title (e.g. "Syncing Garmin", "Previewing FiiO card sync", "Deleting all music on Garmin"), progress bar (determinate `done/total`, indeterminate when total=0), message + "(done / total)" (e.g. "Converting …", "Sending …", "Copying …", "Renaming …", "Deleting …", "Writing playlist …", "Cleaning up sidecar files…", "Writing the Summit app's library…").
- [ ] Cancel (while running) → `POST /api/sync/job/cancel`; Dismiss (after) hides box.
- [ ] Result lines: error (magenta), cancelled "Cancelled. What was already transferred stays; the next sync picks up where this left off.", Garmin done "Sent {n} tracks ({b}), removed {d}, wrote {p} playlists. {f} free." (+ " · {n} errors (see the log)"), FiiO done "Copied {n} tracks ({b}), deleted {d}, wrote {p} playlists. {f} free." + " Renamed {n}." + " The Summit app can play {n} of them.", wipe "Deleted {n} files. {f} free."
- [ ] Collapsible "Log" with the job log (`+ file`, `- file`, `FAIL …`, `♪ playlist (N tracks)`), auto-scroll if at bottom.
- [ ] Polling: `GET /api/sync/job` every 600 ms while running (1.5 s retry on error); on page load picks up a job already running.
- [ ] `GET /api/sync/job` → `{job: {id, kind: contents|plan|sync|wipe, device, title, status: running|done|error|cancelled, done, total, message, log[-300], result, error, started, finished} | null}`.
- [ ] Results: Garmin sync `{sent, sent_bytes, deleted, playlists, errors, free}`; FiiO sync `{copied, copied_bytes, deleted, renamed, playlists, errors, app_tracks, free}`; wipe `{deleted, free}`.

### 6.9 Device behaviours (backend, keep visible in UI)
- [ ] Garmin: never-reused numbered filenames (Music/A0001.mp3…), titles from ID3; non-MP3 transcoded with ffmpeg at `garmin_bitrate`; verifies each batch ("the watch accepted it but it is not there" → FAIL); per-watch index; playlists written as .m3u8 in chosen line format; unmanaged music left alone.
- [ ] FiiO cable sync: copies originals (lossless) to Music/ with exFAT-safe names, renames to FiiO-safe names, deletes unpicked, writes each picked playlist as Documents/<name>.m3u8 with `fiio_android_root` prefix, removes stale playlists and ._/.DS_Store sidecars, prunes empty dirs, writes Summit/library.json + Summit/art/<id>.jpg for the JM21 Summit app (with `card` section: files, rekordbox/iTunes playlists in folders -1 "rekordbox" / -2 "iTunes"). **[WT changed: `fiio.wanted()`/`app_payload()` split out for Wi-Fi; payload no longer strips scores/tags]**
- [ ] Every card write goes through `rekordbox_sd.Card.guard()` (writes only inside the card root). `rekordbox_sd.py` also has a standalone CLI `main()` (rekordbox → SD export) — CLI only, no UI.
- [ ] Music app (iTunes) playlists read via iTunesLibrary framework, read-only, 120 s cache; user-made regular + smart playlists with folder paths only.

### 6.10 FiiO card over Wi-Fi (player pulls) **[WT new]** — used by Android `CardSync.kt`, not by the Mac UI
- [ ] `GET /api/card/manifest?music=` → `{version:1, files:[{card, size}], keep:[card paths], playlists:[{file, text}], art:[ids], bytes, scope}` (409 on path collisions / exFAT-unsafe names).
- [ ] `GET /api/card/file?k=<card path>` → original file bytes (404 "not in the card's selection any more: sync again").
- [ ] `GET /api/card/library` → Summit/library.json payload (503 if library not loaded).
- [ ] `POST /api/card/report` body `{status, note, added, added_bytes, deleted, playlists, errors, tracks, free, capacity, pending_delete, device?}` → stored in `MusicSync/fiio_wifi.json`, shown in Sync › FiiO (6.5).
- [ ] Reached over the LAN listener (paired token) or from this Mac; LAN allowlist gained `GET /api/card/` and `POST /api/card/report`. **[WT changed: lan.py ALLOW]**

### 6.11 Settings page — Appearance
- [ ] Language segmented control EN / 日本語 → `H.setLang` (localStorage `summit.lang`, default `en`; emits `lang`, all pages re-render). Subtitle "Interface text; library data stays as it is".
- [ ] Help layer Off/On → `H.setHelp` (localStorage `summit.help` = '1' / ''); shortcut ctrl+alt+⇧+D toggles it anywhere (toast); each hint has a × that turns the layer off.
- [ ] (Look / fonts strings `set.look*`, `set.font*` exist in i18n but no control in settings.html in either HEAD or WT — look switching is owned by the shell, area 1.)

### 6.12 Settings page — Devices (hidden if `/api/sync/config` not OK)
- [ ] `GET /api/sync/config` → `{xml_path, library_root, fiio_mount, fiio_android_root, fiio_playlists, fiio_scope, garmin_playlists, garmin_bitrate, garmin_playlist_line, xml_resolved, volumes:[{path, name, fs, size}], libmtp: bool, ffmpeg: bool}`.
- [ ] rekordbox collection export (XML) — text, default null = auto (placeholder "Automatic: ~/Desktop/rekordbox.xml, then ~/Documents/rekordbox.xml"); shows "Using {resolved path}".
- [ ] Music library folder — text, default `~/Music/Music/Media.localized/Music`.
- [ ] FiiO card volume — text, default `/Volumes/Untitled`, plus a "Pick a mounted volume…" dropdown of external/removable mounted volumes ("name — fs") that fills the field.
- [ ] Playlist path prefix (what the player sees) — text, default `/storage/external_sd/Music`.
- [ ] Garmin MP3 bitrate — select 320k (default) / 256k / 192k / 128k.
- [ ] Garmin playlist line format — select `garmin` (default, "0:/MUSIC/A0001.MP3 (Garmin Express)") / `Music\{file}` / `Music/{file}` / `{file}`; hint "If playlists show up empty on the watch, try another format and sync again."
- [ ] Dependency status: libmtp (Garmin over MTP) ✓ or "✗ brew install libmtp"; ffmpeg (MP3 conversion) ✓ or "✗ brew install ffmpeg".
- [ ] Save → `POST /api/sync/config` with all six fields (only DEFAULTS keys accepted; returns merged config) → "Saved" for 2.5 s, emits `syncconfig`, reloads; error → toast `detail`.

### 6.13 Settings page — Wi-Fi sync (LAN pairing, phone + JM21)
- [ ] `GET /api/lan/info` → `{enabled, code, port: 8767, running, name (Mac ComputerName), addresses:[ip], bonjour, devices:[{id (token[:8]), name, paired, seen}], apk: {versionCode, versionName, bytes, built, profile?}|null}`; polled every 10 s while Settings is visible.
- [ ] Toggle "Let devices on this Wi-Fi sync" Off/On → `POST /api/lan/settings {enabled}` (also starts/stops Bonjour `_summit._tcp` "Summit on <Mac>"); subtitle "{name} · {ip, …}:{port}" when on.
- [ ] Pairing code: 6-digit code in large mono (— when off); "Enter it in the app: Settings › Wi-Fi sync › Pair"; "New code" → `POST /api/lan/settings {new_code:true}`. (No QR code exists today.)
- [ ] Paired devices list: name, "last synced {datetime}", **Forget** → `DELETE /api/lan/devices/{id}`; empty "No devices paired yet".
- [ ] APK line: "App update offered to devices: {versionName} (built {date}). They install it from Settings › Updates."
- [ ] Device-side (not Mac UI, keep working): `POST /api/lan/pair {code, name}` → `{token, name}` (403 "Wrong code…"; 8 misses → 5 min lockout); `GET /api/lan/hello` → `{summit, name, version}`; token via `X-Summit-Token` header or `?t=`; 401 "pair this device in Settings › Wi-Fi sync on the Mac", 403 "Wi-Fi sync is off on the Mac" / "not available over Wi-Fi". State in `data/lan.json`.
- [ ] LAN allowlist (what devices may call): `GET /api/version`, `GET /api/library`, `GET /stream/`, `GET /art/`, `* /api/playlists[/…]`, `* /api/folders[/…]`, `POST /api/likes`, `POST /api/prefetch`, `GET /api/offline`, `GET /api/neighbors`, `POST /api/suggest`, `GET /api/search`, `GET /api/extplaylists`, `GET /api/lan/hello`, `GET /api/app/version|apk|profile`, `GET /api/card/…`, `POST /api/card/report`.

### 6.14 APK / app updates (served to Android)
- [ ] `GET /api/app/version` → newest of android/app/build/outputs/apk/{release,debug}: `{versionCode, versionName, bytes, built, profile: bool}` or `{versionCode:0}`.
- [ ] `GET /api/app/apk` → summit.apk (404 "no Android build on this Mac"); `GET /api/app/profile` → summit.dm baseline profile (404 "no compile profile").
- [ ] Mac UI only displays the offered version (6.13); no Mac-side build/install button exists.

### 6.15 Phone streaming (Tools popup › "Phone streaming", rendered by index.html; listed here because it is device-facing)
- [ ] Section header status: `…` running, count of copies still to make, `!` if an online Tailscale phone is relayed, `✓` otherwise.
- [ ] `GET /api/stream/info` → `{coverage:{low:{ready,total}, high:{ready,total}}, job:{running, stage, progress:[n,total], code, stopped, log[-8]}, awake:{keep_awake, active}, offline:{tracks, bytes, budget_mb, oldest_added}, tailscale:{installed, running?, error?, peers:[{name, os, online, direct, relay, last_seen}]}}`.
- [ ] Coverage rows: "Data saver (128k)" and "High quality (256k / original)" ready/total + %.
- [ ] "Make the rest ({n})" → `POST /api/stream/run` (job state); while running shows job progress + Stop → `DELETE /api/stream/run`; hint "Runs by itself after each library update, at low priority. Stopping is safe."; log tail. Server auto-starts it at startup when coverage is incomplete.
- [ ] "Kept on the phone": "{n} tracks · {g} of {b} GB" + hint "The newest tracks (added since {date}) in data-saver quality; the phone syncs them on Wi-Fi." (`GET /api/offline?budget_mb=` used by phone; default 6144 MB, clamped 256–65536).
- [ ] "Connection to the phone" (expanded): keep-awake row ("Mac kept awake while Summit runs" / "Keep awake is on but not active" / "The Mac may sleep mid-song") with On/Off → `POST /api/stream/awake {on}` → `{keep_awake, active}` (caffeinate -i -s; stored in `data/streaming.json`, default on); hint "On battery, closing the lid still sleeps the Mac."
- [ ] Tailscale phone peers: name + "direct ✓" / "via relay ({r}): slower" / "offline"; relayed → hint to enable UPnP/NAT-PMP or a peer relay; "Tailscale isn't installed on this Mac." / "No phone on your tailnet."
- [ ] Phone audio endpoints (Android): `GET /stream/{id}?q=high|low` (AAC copies, on-demand transcode), `POST /api/prefetch {ids[≤20], q}`, `GET /art/{id}?s=256`, `GET /api/extplaylists` → `{playlists, folders}` (rekordbox + Music app playlists, read-only).

### 6.16 Settings page — About
- [ ] Windows app version (only inside the Windows pywebview client, `pywebview.api.app()`) — retired with the web UI.
- [ ] "Summit server: {version}" from `GET /api/version` → `{version}`.
- [ ] "{n} tracks on the map · {p} playlists"; rekordbox status `rbStatus` ("rekordbox: {n} tracks matched · {p} playlists · exported {a}") or `rbNone` (how to export) from the library payload's `rekordbox`.
- [ ] Shortcut note "Back / forward: ⌘[ and ⌘], or the mouse side buttons".
- [ ] Settings deep-link `focus(section)` scrolls to `sec-look|devices|wifi|about`.

### 6.17 Server lifecycle / packaging (no UI today; decide in native app)
- [ ] `summit service install|uninstall|restart` (service.py): LaunchAgent `com.willlauer.summit.server` running `summit serve` (KeepAlive, log `~/Library/Logs/Summit-server.log`) so the phone can reach the Mac — CLI only; the native app should show server status and ideally offer install/restart (UI-first rule).
- [ ] `bundle.py` builds `~/Applications/Summit.app` launcher for the pywebview window (`app.py`, 1500×950, bg #08080d, starts an in-process server if none) — **retired** by the native app.
- [ ] `ui.py` `summit reload` uses `/api/ui/windows`, `/api/ui/reload`, `/api/ui/rev` — web-UI only, retired.
- [ ] Wi-Fi listener (`lan.start`, 0.0.0.0:8767) and keep-awake start with the server, not the UI — unchanged.

### 6.18 localStorage (this area)
- [ ] `summit.sync.device` — selected device id (garmin|fiio).
- [ ] `summit.lang` — en|ja (default en).
- [ ] `summit.help` — '1' or ''.
- [ ] `summit.mode` — last mode (may be `sync` / `settings`).
- [ ] Everything else (picks, scope, bitrate…) is server-side in the MusicSync config, not localStorage.

### 6.19 i18n keys in this area
- [ ] ~200 keys under `sy.*`, `set.*`, `st.*` (plus `part.stream*`, `sendToDevice*`, `rbStatus`, `rbNone`) — all EN + JA; keep Japanese. Note `sy.mirrorTitle`, `sy.mirrorNote1/2`, `sy.totalSize`, `sy.m3u` are defined but unused by sync.html.

## 7. Perform

> **Everything in this area is WT-new** (not in HEAD): `web/perform.html`, `web/perform.js`, `src/summit/perform.py`, `src/summit/perform_fake.py`, the `perform/` Rust workspace, the sidebar nav item (`index.html` `data-v="perform"`, `PAGES.perform`) and `app.include_router(perform.router)` in server.py.
> **Engine source of truth:** in the web UI every control goes page → HTTP `/api/perform/*` → `perform.py` → PyO3 `summit_perform.Engine` (or the Python stand-in). In the Mac app (ARCHITECTURE.md) the Rust engine runs in-process via `perform/ffi` (C ABI, **not built yet** — only `perform/engine`, `perform/py`, `perform/android` exist). Tags below: **[engine]** = the Mac app calls the FFI directly (command JSON / state snapshot per DESIGN.md "Interface contract"); **[py]** = still needs the Python service (library data, cue storage, genres, playlists); **[ui]** = pure client behaviour.
> **Not localised:** perform.html/perform.js are English-only (no `H.t`/i18n keys); the native screen must add Japanese strings.

### Engine lifecycle and header
- [ ] [engine] Engine auto-starts on first visit (page calls `POST /api/perform/engine` when state shows `engine.running=false`), unless the user turned audio off (localStorage `summit.perform.audioOff`=`1`)
- [ ] [engine] "Stop audio" / "Start audio" button (`#audioBtn`): Stop = `DELETE /api/perform/engine` (drops engine, frees the sound card, empties both decks); Start = `POST /api/perform/engine`; both return the full state; primary style when off
- [ ] [ui] Stop audio while a deck plays asks for confirmation ("A deck is playing. Stop audio? (Both decks are emptied.)") — native: prefer undo-style per design rules, but keep the guard
- [ ] [ui] Loading a track while audio is off clears `audioOff` (starts audio)
- [ ] [engine] Engine status line (`#eng`): off → "Audio off: press Start audio"; fake → yellow "Stand-in engine: no sound"; real → `output.device` (or "No sound card (silent)" when `device=="null"`) · sample rate kHz · `buffer_frames` fr · load %; LED on/busy (busy when `output.error`)
- [ ] [engine] Status tooltip: device, buffer frames, audio thread busy `output.load` (worst lately `output.load_max`)
- [ ] [engine] Engine follows the system default output (AirPods/headphones switch); `output.switches`, `output.last_event`, `output.resampling`, `output.device_sample_rate` available in state (not shown in web UI; good "why" detail)
- [ ] [py] Stand-in engine (`perform_fake.py`, `SUMMIT_PERFORM_FAKE=1` or module missing) — fake clock, synthetic waveform, no sound, no MIDI; Mac app with in-process FFI doesn't need it but tests/snapshots may want a null output (`output="null"`)
- [ ] [engine] Env `SUMMIT_PERFORM_OUTPUT=null` → no sound card (tests/test servers); Mac app needs an equivalent switch (ARCHITECTURE: perform audio ≤0.05 volume or null output while testing)
- [ ] [ui] Controller button in header (`#ctlBtn`): LED on when `midi.connected`, text = `midi.port` or "No controller"; toggles the controller panel

### Alerts, toasts, errors
- [ ] [ui] Top alert bar (`#alert`, role=alert) with × dismiss; priority server-lost > engine error > last user error; dismissing hides that engine error until it changes
- [ ] [ui] Server lost: "Summit's server isn't answering; retrying… If this stays, quit and reopen Summit." (poll failure; clears on next success)
- [ ] [engine] Engine error (`engine.error`) and no-output error (`output.error` → "No sound card: … Decks play silently. Check System Settings › Sound, then Stop audio and Start audio.")
- [ ] [ui] Plain-language error mapping (`plain()`): file not found → "isn't where Summit last saw it… Reconnect the drive, or rescan the library from Tools"; no track → "isn't in Summit's library any more"; audio engine failed/output → "No sound output … Check System Settings › Sound … then press Start audio"; library not loaded → "still loading the library"; 5xx/fetch fail → "Summit's server didn't answer…"; otherwise "<command type>: <message>"
- [ ] [ui] Toast (`#pfToast`, role=status) bottom, optional action button (Undo), × close; 3.2 s plain / 7 s with action
- [ ] [ui] Refusal feedback: the targeted control shakes and a toast says why (e.g. load onto a playing deck, disabled buttons, Matches with no deck)
- [ ] [ui] Disabled controls stay hoverable with the reason as tooltip (`dis()`): "Audio is off: press Start audio first", "Load a track onto this deck first", "Still loading…", "This track didn't load"
- [ ] [ui] Page hint line at top: "Drag tracks from the list onto a deck to load them, onto a playlist on the left to add them, or onto "New playlist" to start one. Hover over anything to see what it does."

### Polling / state / timing
- [ ] [engine] Web UI polls `GET /api/perform/state` every 33 ms while visible (1 s when hidden/other page); returns DESIGN.md state + `engine {running, kind real|fake, error, started}` + `tracks [id|null ×2]` (Summit track ids per deck). Never starts the engine. Native: read FFI snapshot every frame instead
- [ ] [ui] Position interpolation between snapshots from engine clock `time` + deck `rate`, with loop wrap; display smoothing (snap if error > 0.15 s, else ease 12%); clock offset = best of last 30 polls; offsets reset if engine restarted (jump > 1 s)
- [ ] [py] Mac app must still tell the service which Summit track id is on each deck (for cue persistence and `tracks[]`) — today `perform.py` holds `_tracks`; with in-process engine the app owns this mapping and must save cues itself (see Cues)

### Decks (A = 0, B = 1; colours A `#7cc8ff`, B `#6fffe0`)
- [ ] [ui] Deck header: letter, cover art (`/art/{id}?s=96`), title (or file basename, or "Empty deck"), artist
- [ ] [engine] BPM display: `effective_bpm` (with tempo) large, "orig <bpm>" small; "—" when none
- [ ] [engine] Key (Camelot from Summit track `key`); when key lock off and |semitones| ≥ 0.5 shows "→ <shifted key>" with tooltip "Key lock is off: the tempo change moves the key ±N semitones"
- [ ] [ui] Elapsed `m:ss.t` and remaining at current tempo `-m:ss.t`; remaining turns warning colour when playing and < 30 s
- [ ] [engine] Status text: "Loading…", "Looping N beats", "Synced"
- [ ] [ui] Deck message overlay on the zoomed waveform: audio off → "Audio is off. Press Start audio (top right)."; error → "This file wouldn't play: <error>. Try another copy of the track." (red); loading; empty → "Drag a track here, or double-click one in the browser"
- [ ] [engine] Eject button (⏏, hidden when empty) → `{"type":"eject",deck}`; toast "Ejected "<title>" from deck X" with **Undo** (reloads, waits for ready, seeks back to old position, resumes play if it was playing)
- [ ] [ui] Deck header is a drag source (track id) → drop on a playlist or the other deck
- [ ] [ui] Whole deck is a drop target: drop a track → load (first id of drag); highlight while dragging
- [ ] [py+engine] Load: web = `POST /api/perform/load {deck, id}` → `{ok, deck, id, bpm, key, path}`; BPM = rekordbox's BPM if present else Summit's; 404 "no track" / "file not found: <path>" (missing flag or not a file), 400 bad deck, 503 library not loaded, 500 load failed. Native: resolve path+BPM from library (needs rekordbox BPM per track from the service), then `engine.load(deck, path, bpm)`
- [ ] [ui] Never replace a playing deck: refusal "Deck X is playing. Pause it first, or load onto deck Y."
- [ ] [ui] Failed load alert: "Couldn't load "<title>" onto deck X. <plain error>"
- [ ] [ui] Playing a deck (or a deck starting from the controller) pauses the app's own player bar (`H.player`); hot-cue trigger on a set pad also pauses it
- [ ] [ui] Space bar is swallowed on the Perform page (must not start the app player over the mix) — native: Space must not toggle the main player while Perform is frontmost
- [ ] [engine] Cue button (CDJ): pointer down `{"type":"cue",deck,down:true}`, up/cancel `down:false`; lit when stopped at cue point (±0.02 s). Tooltip explains stopped/held/playing behaviour; "Controller: CUE"
- [ ] [engine] Play/pause `{"type":"toggle_play",deck}`; lit while playing; "Controller: ▶‖"
- [ ] [engine] Sync toggle `{"type":"sync",deck}`; lit when `synced`; disabled reasons: no BPM / other deck not loaded / other deck has no BPM; "Moving the tempo fader leaves sync"; "Controller: SYNC"
- [ ] [engine] Headphone cue (🎧, PFL) `{"type":"pfl",deck,on}`; lit when `pfl`; "Controller: the headphone button"
- [ ] [ui] "More ▾ / Less ▴" per deck reveals hot cues, loops and tempo row
- [ ] [engine] Tempo fader (vertical, inverted CDJ style: down = faster), bipolar with centre detent, sens 0.6 → `{"type":"pitch",deck,value:-1..1}`; value read from `pitch` (or derived from `rate`); bubble "±x.xx% · NNN.N BPM"
- [ ] [engine] Tempo % readout (`(rate-1)*100`, 2 decimals)
- [ ] [engine] Tempo range segmented ±8 / ±16 / ±50 → `{"type":"pitch_range",deck,percent}`; highlights `pitch_range`
- [ ] [engine] Key lock toggle `{"type":"keylock",deck,on}`; "Controller: SHIFT + SYNC". (Note: fake engine defaults keylock **on**, real engine **off**)
- [ ] [engine] Loop buttons 1/2/4/8 beats → `{"type":"loop",deck,beats}`; clicking the active one sends `beats:0`; "Exit" sends 0; active one lit (`loop.beats`, else computed from start/end and BPM); disabled without BPM ("Loops are counted in beats: this track has no BPM"); "Controller: pads in Loop mode"
- [ ] [engine] 8 hot-cue pads (colours `#2f7bff #6fffe0 #7cc8ff #a48bff #d8f6ff #38b6ff #3dffc0 #7a7dff`), label = number + time `m:ss` or "—"; click → `{"type":"hotcue",deck,index,action:"trigger"}` (empty slot = set, set slot = jump & play)
- [ ] [engine] Clear hot cue: Shift/Alt-click a set pad or its × → `action:"clear"`; toast "Hot cue N cleared" with **Undo** (`action:"set", seconds`)
- [ ] [ui] Pad tooltips: "Hot cue N at m:ss.t: jump there and play. Shift-click or × to clear. Controller: pad k in Hot Cue mode" / "click to save this spot"

### Waveforms
- [ ] [engine] Waveform data: web `GET /api/perform/waveform/{deck}` (binary: u32 LE bins/s, then u8 low,mid,high per bin; empty until decoded → retry after 1.5 s); native: `engine.waveform(deck)`
- [ ] [ui] Zoomed waveform: 3 coloured bands (low `#2f7bff`, mid `#7cc8ff`, high `#f2fbff`), playhead centred with glow, played half dimmed, scrolling at display frame rate (Metal per ARCHITECTURE)
- [ ] [ui] Beat grid on zoomed view from `bpm` + `beat_offset`: every 4th beat full-height bright, others short ticks top/bottom; hidden above 200 beats in view
- [ ] [ui] Loop region shading (zoomed + overview); hot-cue markers with numbered flags (coloured); cue point = yellow `#ffd84d` triangle
- [ ] [ui] Zoom: −/+ buttons (×1.5, range 2–64 s, default 8 s) and scroll wheel on the zoomed waveform (×1.15)
- [ ] [ui+engine] Click zoomed waveform → jump to that time; on a playing deck with a grid it lands on the beat keeping phase; drag (>4 px) → scrub (`seek` commands, one in flight, newest wins). "Controller: jog wheel"
- [ ] [ui+engine] Overview (whole track): cached image per size, played part dimmed, hot cues, cue point, loop, playhead; click → seek, drag → scrub

### Mixer (centre column, 268 px)
- [ ] [engine] Per deck EQ knobs Hi / Mid / Low → `{"type":"eq",deck,band,value}` (0 kill, 0.5 flat, 1 +6 dB); bipolar, centre detent; kill state styling at < 0.02; bubble shows dB ("kill", "−n dB", "+n.n dB"); tooltips describe band content; Low knob notes "Controller: LOW knob"
- [ ] [engine] Per deck Filter knob → `{"type":"filter",deck,value}` (0.5 off, < low-pass, > high-pass); bubble "Filter off"/"Low-pass n%"/"High-pass n%"
- [ ] [engine] Per deck volume fader (vertical, default 0.8) → `{"type":"volume",deck,value}`
- [ ] [engine] Meters: master L/R and cue L/R from `levels.master`/`levels.cue`, dB scale −48..0, colour gradient blue→ice→white→red
- [ ] [engine] Master knob → `master_volume`; Phones knob → `headphone_volume` (both default 0.8)
- [ ] [engine] Cue mix knob → `cue_mix` (0 cue only … 1 mix only); bubble "n% cue · n% mix"
- [ ] [engine] Headphone mode segmented Blend / Split → `{"type":"headphone_mode",mode}`; "Controller: SHIFT + headphone button"
- [ ] [engine] Crossfader (horizontal, centre detent) → `crossfader`; bubble "A + B" / "A n%" / "B n%"
- [ ] [ui] "Show all ▾ / Less ▴" toggles the extended mixer (EQ, filters, master/cue/phones, headphone mode)
- [ ] [ui] Shared knob/fader behaviour: drag (vertical for knobs/v-faders, sideways for h), Shift = fine (×0.2), scroll wheel steps 1/50, arrow keys when focused, double-click resets to default, value bubble while moving (0.9 s), tooltip = action + gesture + controller control
- [ ] [ui] UI holds its own value 400–500 ms after a user move before accepting engine state (no jitter); one request in flight per control, newest value wins (native: direct FFI, but keep soft-takeover semantics with the controller)

### Browser (bottom: playlists sidebar + track list)
- [ ] [ui] Sources sidebar: "All tracks" (count), "♥ Liked" (count, drop to like), "＋ Drop here: new playlist" target (visible while dragging), Summit playlists tree with folders (collapsible, "Empty folder"), playlists sorted by name (natural, case-insensitive), counts
- [ ] [py] rekordbox read-only section "rekordbox (read-only)" from `H.data.rbPlaylists` (shown only when the rekordbox mirror is **off**; tooltip shows folder path); mirrored Summit playlists show an "rb" badge and are read-only (`H.rbMirrorOf`)
- [ ] [py] Rename playlist: double-click → inline field (Enter commits, Esc cancels, blur commits) → `PUT /api/playlists/{id} {name, base: version}` (409 conflict → adopt server copy)
- [ ] [py] Delete playlist (× on row) → `DELETE /api/playlists/{id}`; toast with **Undo** (recreates via `POST /api/playlists {name, ids, kind, data, folder}`)
- [ ] [py] "＋ New" button: new playlist (auto-named "New playlist", "New playlist 2"…) with the selection → `POST /api/playlists {name, ids, kind:'playlist', data:null, folder:0}` → `{id, version}`; starts inline rename; toast "New playlist with N tracks: type its name"
- [ ] [ui] Hide/show sidebar (‹ / "☰ Playlists"); persisted `summit.perform.side`; auto-hidden on phone width
- [ ] [ui] Folder open/closed persisted `summit.perform.closed` (JSON array of folder ids); current source persisted `summit.perform.src` (`all` | `liked` | `pl:<id>` | `rb:<id>`; falls back to all if gone)
- [ ] [ui] Browser header: source name, search field ("Search title, artist, genre"; 120 ms debounce, accent-insensitive, all words must match title/artist/album/genre; Esc clears), "Matches" toggle, reference line
- [ ] [py] Genre column: `GET /api/perform/genres` → `{track_id: genre}` (rekordbox Genre from `rb_tracks.attrs` overrides the file's genre tag)
- [ ] [ui] Columns: # (playlist order, only in playlists), cover (`/art/{id}?s=48`), Title (shows deck letter badge if on a deck), Artist, BPM, Key (Camelot), Genre, row actions; click headers to sort (again = reverse, ▲/▼); key sort by Camelot number then A/B; sort/dir/Matches persisted `summit.perform.browser` (`{sort, dir, only}`); playlists default to order
- [ ] [ui] "Matches" mixing reference: the deck you're hearing (playing and loudest by volume × crossfader, else last loaded); reference line "Green = fits deck X (BPM ±6%, key K or a neighbour)"; key adjusted for tempo shift when key lock off
- [ ] [ui] Per-row green highlights: BPM within 6% and/or Camelot compatible (same number, or same letter ±1); whole row "match" when both; tooltip "fits the deck you're hearing (BPM, key)"
- [ ] [ui] Matches toggle filters list to rows fitting both; disabled with reason when no deck loaded
- [ ] [ui] Row actions: A / B load buttons, ＋ add-to-playlist menu, × remove (only in an editable playlist, Undo)
- [ ] [ui] Add-to menu: "＋ New playlist", every editable Summit playlist (✓ when all already in, count), "♥ Liked"; Esc/outside click closes; same menu from the selection bar
- [ ] [ui] Selection: click = one, ⌘/Ctrl-click toggle, Shift-click range, ⌘A selects all shown, Esc clears; selection bar (≥2): "N selected — drag them together, or ＋ Add to playlist… / New playlist from these / Clear"
- [ ] [ui] Double-click a row → load to the deck that isn't playing (empty one first); both playing → refusal "Both decks are playing. Pause one, then load onto it."
- [ ] [ui] Drag rows (multi in list order, custom drag ghost "N tracks / title and N more"; text/plain "Artist - Title" lines) to decks, playlists, Liked, new-playlist target, or within the list
- [ ] [py] Drop on a playlist (sidebar) → add (skip duplicates), row flash, toast "Added N to "X" (M already there)" / "Already in "X"" with **Undo** (`PUT` ids back)
- [ ] [py] Drop on Liked → like each not-yet-liked via `POST /api/likes {id, liked:true}`; toast "Liked N tracks" with **Undo** / "Already liked"
- [ ] [py] Drop into an open editable playlist list: from elsewhere adds at the insertion line; from the list itself reorders (only when sorted by #, no search, no Matches) with insertion line; toast "Moved …" with **Undo**
- [ ] [ui] Footer: "N tracks · drag rows to reorder | sort by # to reorder | read-only" + hint "Click to pick · ⌘/Shift-click for several · double-click to load"
- [ ] [ui] Empty states: no search match ("No tracks match "q" in X." + **Search all tracks** button); Matches shows nothing ("Turn off Matches to see everything"); empty playlist (drag instructions); no liked tracks ("Drag tracks onto ♥ Liked"); "Nothing here."
- [ ] [ui] Virtualised list (30 px rows desktop, 44 px phone width); live updates on `playlists` and `likes` events (playlist deleted elsewhere → back to All tracks)

### Cue points / hot cues persistence
- [ ] [py] Saved per track in Summit DB table `perform_cues (track_id PK, cue_point REAL, hotcues TEXT json[8], updated_at)` — Summit's DB, never rekordbox
- [ ] [py] `GET /api/perform/cues/{track_id}` → `{cue_point, hotcues[8]}` (exists; **no PUT/POST yet** — ARCHITECTURE says add one for the in-process engine)
- [ ] [py] Auto-save: whenever deck state's `cue_point`/`hotcues` change (from UI or controller) for a ready deck, rounded to ms; runs ~1 Hz in a background thread even with no page open, plus on every state poll. Native: the app must diff the FFI snapshot and PUT changes
- [ ] [py] Restore on load: after decode completes (up to 60 s), if not playing: `hotcue set` for each saved slot, set cue point (seek + cue down/up), park at cue point (or 0); skipped if deck is already playing; cancelled if another load/eject happens
- [ ] [py] Eject clears the deck's track id mapping (`_tracks`) so no stale saves

### Controller panel (right column, Hercules DJControl MIX)
- [ ] [ui] Panel toggled by header button or ×; persisted `summit.perform.ctl` (default open)
- [ ] [engine] Status: LED + "Connected: <port>" / "Audio is off" / "Not available with the stand-in engine" / "Not connected"
- [ ] [engine] When connected: "Shift held/up · Vinyl (scratch) mode on/off" from `midi.shift`, `midi.vinyl`
- [ ] [ui] When not connected: pairing instructions (USB auto; Bluetooth: Audio MIDI Setup › Window › Show MIDI Studio › Bluetooth › Connect; reconnects automatically)
- [ ] [engine] MIDI port list: web `GET /api/perform/midi` → `{running, ports[], connected, port, error?}` (refreshed every 3 s while not connected); "Connect" per port → `POST /api/perform/midi/connect {name|null}` (null = first DJControl) → same + `ok`; failure toast "Couldn't open X: is it on and paired?"; "No MIDI devices found yet." / error text. Native: `midi_ports()` / `connect_midi(name)` over FFI (CoreMIDI in Rust)
- [ ] [engine] "Why" view: last 40 of `midi.recent` (newest first): hex bytes → resulting command JSON or "no command" + `note` (e.g. "shift layer", "soft takeover: waiting (control 0.940, engine 0.300)", "unmapped: FX pad"); empty-state text for connected / not connected
- [ ] [engine] Mapping is fixed in the engine (DESIGN.md table): play/cue/sync/PFL, shift layer (shift+play, shift+cue = to start, shift+sync = keylock, shift+PFL = blend/split, shift+jog = beat seek), jog scratch/nudge/touch, vinyl toggle, 14-bit pitch, volumes/EQ low/filter/crossfader/master/phones with soft takeover, pads (hot cue 1–4 + shift clear, loop 1/2/4/8), LEDs. **No MIDI learn / remap UI exists** — nothing to port
- [ ] [engine] Tooltips on every control name the controller equivalent (keep in native tooltips)

### Keyboard shortcuts (Perform page)
- [ ] [ui] Space swallowed (no app player toggle) outside text fields
- [ ] [ui] ⌘/Ctrl+A select all rows; Esc clears selection; Esc in search clears it; Enter/Esc in rename field
- [ ] [ui] Arrow keys adjust a focused knob/fader (1/50 step)
- [ ] [ui] No deck transport keyboard shortcuts exist (play/cue/etc. only by click or controller)

### Layout / responsive
- [ ] [ui] Desktop: deck A | mixer | deck B row on top; bottom row playlists sidebar | browser | controller panel; hairline dividers, no cards
- [ ] [ui] ≤1100 px and ≤760 px (phone) breakpoints: sidebar folds, taller rows, narrower source name — native Mac window resizing should keep decks + browser usable at small widths

### Not present (confirm nothing to port)
- [ ] No recording of the mix, no FX/sampler (FX and sampler pads are "unmapped"), no beat-jump buttons in the UI (only shift+jog on controller = 1 beat/tick seek), no jog/nudge in UI (controller only), no MIDI learn, no second (speaker) output yet (master/cue buses kept separate for it)
- [ ] localStorage keys used: `summit.perform.audioOff`, `summit.perform.ctl`, `summit.perform.side`, `summit.perform.src`, `summit.perform.closed`, `summit.perform.browser`

### Endpoints (router `perform.router`, prefix `/api/perform`, local-only: 403 "Perform is only available in the Summit app on this Mac." for non-loopback or relayed requests; non-GET with foreign Origin → 403)
- [ ] `GET /api/perform/state` — state + `engine{running,kind,error,started}` + `tracks[2]` (UI: Perform poll) — **replaced by FFI snapshot in Mac app**
- [ ] `POST /api/perform/engine` / `DELETE /api/perform/engine` — start / stop engine, returns state — **FFI in Mac app**
- [ ] `POST /api/perform/command` — any command JSON (`type` required; 400 with message on bad values); eject also clears track mapping — **FFI**
- [ ] `POST /api/perform/load {deck, id}` → `{ok, deck, id, bpm, key, path}` — **Mac app needs path + rb/Summit BPM from the service, then FFI load**
- [ ] `GET /api/perform/waveform/{deck}` — binary waveform — **FFI**
- [ ] `GET /api/perform/cues/{track_id}` → `{cue_point, hotcues}` — **keep (py)**; add write endpoint
- [ ] `GET /api/perform/midi`, `POST /api/perform/midi/connect {name}` — **FFI**
- [ ] `GET /api/perform/genres` → `{id: genre}` — **keep (py)**
- [ ] Shared: `POST/PUT/DELETE /api/playlists…`, `POST /api/likes`, `/art/{id}?s=` (see Playlists/Library areas)

## API inventory

Source of truth: the **working tree** (`src/summit/server.py` + routers `sync/api.py`, `sync/wifi.py`, `perform.py`). No other module under `src/summit/*.py` or `src/summit/sync/*.py` defines routes.

Listeners and gates:
- [ ] Main server `127.0.0.1:8766` (FastAPI `app`, uvicorn). JSON under `/api/` is gzipped (≥2 KB; `GzipApi`); audio/art never.
- [ ] Wi-Fi listener `0.0.0.0:8767` (`lan.py` `LanGate`): only the `lan.ALLOW` allowlist, token in `X-Summit-Token` header (or `?t=`), refused while Wi-Fi sync is disabled; requests get `scope.summit_lan=True` ("device"). Open without token: `/api/lan/pair`, `/api/lan/hello`. Bonjour advertising. This is what Android/JM21 talk to — must keep working unchanged.
- [ ] `local_only` (sync/api.py) — 127.0.0.1/::1 only, no relay headers (tailscale/x-forwarded), non-GET with foreign `Origin` refused → 403 "Device sync is only available in the Summit app on this Mac." Applies to `/api/sync/*`, `/api/lan/info|settings|devices`. Perform has its own identical `_local` (403 "Perform is only available…"). `/api/card/*` = device (LAN) or local.
- [ ] Device rules on playlists/folders: requests via the LAN listener get rekordbox-mirror-filtered lists (`rekordbox.for_devices`), cannot modify a mirrored playlist that still follows rekordbox (403), cannot set `data.rekordbox`, cannot edit mirror folders (403).
- [ ] Native app note: the Mac app talks to 8766 from 127.0.0.1 (no `Origin` header from URLSession → passes `local_only`). Don't send relay headers.

Legend: **Web** = web UI files that call it (WT); **And** = Android (`android/app/src/main/java`); `[web-only: retire]` = exists only to serve the web UI; `[WT+]` added since HEAD; `[CLI]` used by command-line tooling.

### Shell / app / misc

| Method | Path | Params | Returns (key fields) | Web | And |
|---|---|---|---|---|---|
| GET | `/` | – | `web/index.html` | the shell `[web-only: retire]` | – |
| mount | `/web/*` (StaticFiles) | – | all web pages/JS/CSS; `revalidate` middleware sets `Cache-Control: no-cache` on `/` and `/web/` | `[web-only: retire]` | – |
| GET | `/api/ui/rev` | `have`, `win` (window id) | `{rev:"start:n"}`; records window→rev | index.html polls every 2 s, reloads on change `[web-only: retire]` | – |
| GET | `/api/ui/windows` | – | `{rev, windows:{win:rev}}` (polled in last 10 s) | `summit reload` (ui.py) `[web-only: retire]` | – |
| POST | `/api/ui/reload` | – | `{rev}` (bumps) | `summit reload` (ui.py) `[web-only: retire]` | – |
| GET | `/api/version` | – | `{version:"0.1.<n> (<hash>[-dirty])"}` | settings.html (About); windows app `check()` | Api.kt |
| POST | `/api/reload` | – | `{ok}` — re-reads library | none `[CLI]` (pipeline.notify_server after terminal runs) | – |
| GET | `/api/update` | – | job state `{running, stage, progress, code, stopped, log[≤8]}` | core.js (Tools › Update library / new-files) | – |
| POST | `/api/update` | – | job state (starts scan→analyze→layout pipeline; on done reloads library + starts stream job) | core.js | – |
| DELETE | `/api/update` | – | job state (stop) | core.js | – |
| GET | `/api/pending` | – | `{new, …scan.counts}` (files not on the map yet; omitted while running) + `job` | core.js (new-files indicator, Tools) | – |
| POST | `/api/export` | – | `{xml, m3u8, playlists, folders, tracks, rekordbox}` (writes summit.xml + m3u8 tree; Liked first) | core.js (Export) | – |

### Library / audio / art / map

| Method | Path | Params | Returns | Web | And |
|---|---|---|---|---|---|
| GET | `/api/library` | `lite` bool | `{tracks:[{id,artist,title,album,dur,ext,bpm(rekordbox's if any),key,audition,liked,added,no}], spaces:{space:{x[],y[],c[],f[],xyz?[[x],[y],[z]]}}, clusters:{space:[{id,label|null,family}]}, families:{space:[{id,label|null}]}, spaceList:[{key,label}], defaultSpace, playlists, folders, liked:[ids], rbPlaylists:[{id:"rb:k",key,name,folders,total,kind:"rekordbox",ids}], rekordbox:status}`; lite: mirrors filtered (for_devices). **WT: no `tags`, `scores`, `styles`, per-track confirmed/rejected/auto; cluster/family labels only if user-named (`src`,`styles`,`vibes` gone).** | core.js (boot) | Api.kt (`?lite=1`) |
| GET | `/audio/{track_id}` | – | original file, Range-capable | core.js player (local) | – (not in LAN allowlist) |
| GET | `/stream/{track_id}` | `q` high\|low | AAC copy (256k / 128k), transcodes on demand | core.js when `H.remote` (Windows app), index.html | Streaming.kt, PlaybackService.kt, Api.kt |
| POST | `/api/prefetch` | body `{ids[≤20], q}` | `{ok}` (background transcode) | core.js | Api.kt |
| GET | `/art/{track_id}` | `s` (px, default 256) | JPEG, 7-day cache | core.js, library.html, search.html, perform.js | Api.kt, Card.kt, CardSync.kt |
| GET | `/api/neighbors` | `i` (index), `k`=10, `space`=combined | `[index…]` cosine neighbours in full embedding | core.js (similar tracks) | Api.kt |
| POST | `/api/clusters` | body `{space, cluster, label, level: cluster\|family}` | `{ok}` (label_source=user, survives re-layout) | core.js (map rename) | – |
| GET | `/api/track/info` `[WT+]` | `i` (index) | `{track:{album,year,format,file}, loudness:{…}\|null}` | **none yet** (core.js track info still calls removed `/api/tags/why`) | – |

### Search / discover / likes / plays

| Method | Path | Params | Returns | Web | And |
|---|---|---|---|---|---|
| GET | `/api/search` | `q`, `n`=60 (≤2000), `mode` both\|vibe\|name | `[{i, score 0–1}]` (name hits first unless vibe; CLAP text). **WT: no `tags` in results, no tag boost.** | search.html, core.js (top search) | Api.kt |
| POST | `/api/discover` | body `{space, n=20, exclude:[idx]}` | `{far:[idx], near:[idx], basis:{kind: plays\|liked, tracks[≤200], plays, days:30}\|null}` | discover.html | – |
| POST | `/api/suggest` | body `{ids, k=20, space=combined}` | `[idx]` near the set's mean | – (web unused) | Api.kt (playlist suggestions) |
| POST | `/api/likes` | body `{id, liked}` | `{id, liked}` | core.js | Api.kt |
| POST | `/api/plays` | body `{id, client=desktop, secs}` | `{ok}` (30 s heard / half a short track) | core.js | – |
| GET | `/api/offline` | `budget_mb` (256–65536, default 6144) | `{budget_mb, bytes, tracks:[{id,bytes}], oldest_added}` | – | Streaming.kt, Api.kt |

### Playlists / folders / ext playlists

| Method | Path | Params | Returns | Web | And |
|---|---|---|---|---|---|
| GET | `/api/playlists` | `lite` | `[{id,name,kind,data,ids,version,updated,folder}]` (devices: mirror-filtered) | core.js, perform.js | Api.kt, Lan.kt |
| POST | `/api/playlists` | body `{name, ids, kind="playlist", data?, folder=0}` | `{id, version:1}` | core.js | Api.kt |
| PUT | `/api/playlists/{pid}` | body `{name?, ids?, data?, folder?, base?}` | playlist; **409 `{conflict:true, playlist}` if `base` ≠ version**; 403 on device for followed mirror | core.js | Api.kt |
| DELETE | `/api/playlists/{pid}` | – | `{ok}` | core.js | Api.kt |
| GET | `/api/folders` | `lite` | `[{id,name,parent}]` | core.js | Api.kt |
| POST | `/api/folders` | body `{name, parent=0}` | `{id,name,parent}` | core.js | Api.kt |
| PUT | `/api/folders/{fid}` | body `{name?, parent?}` | folder; 400 "a folder can't go inside itself" | core.js | Api.kt |
| DELETE | `/api/folders/{fid}` | – | `{ok}` (children move up to parent) | core.js | Api.kt |
| GET | `/api/extplaylists` | – | `{playlists, folders}` rekordbox + Music.app playlists, read-only (fiio.other_playlists) | – | Api.kt, Lan.kt |

### rekordbox / tagging / loudness / health

| Method | Path | Params | Returns | Web | And |
|---|---|---|---|---|---|
| GET | `/api/rekordbox` | – | status `{path, exists, exported, imported, stale, matched, playlists, mirror}` | index.html, playlists.html, tagging.html, core.js | – |
| GET | `/api/rekordbox/running` | – | `{running, lock:{locked, once, at, blocked}}` | index.html (Tools, polled) | – |
| POST | `/api/rekordbox/lock` | body `{locked, once=false}` | `{locked, once, at}` (once: re-lock after next write) | index.html | – |
| POST | `/api/rekordbox/restore` `[WT+]` | body `{stamp}` | `{restored, backup}` \| `{noop, locked, action}`; 404 / 423 | **none — index.html still calls removed `/api/rekordbox/tags/restore`** | – |
| GET | `/api/rekordbox/health` | `refresh` | `{total, streaming, missing:[{id,title,artist,path,cues,playlists,plays,added,candidates,action relocate\|merge,new,reason}], duplicates:[{path,keep,extra,warn}], dup_playlist, not_in_rb, not_in_rb_list:[{id,artist,title,i}], fixable, at, error, running, lock, backups:[{stamp,…}]}` | index.html (Tools › rekordbox health) | – |
| POST | `/api/rekordbox/health/fix` | body `{ids?}` | `{relocated, merged, duplicates_collected, playlist_entries_moved, unchanged?}` \| noop; 423 if rekordbox open | index.html | – |
| GET | `/api/rekordbox/tagging` `[WT+]` | `refresh` | `{total, played, played_tagged, tagged, sources:[{key local\|streaming,total,played,played_tagged}], columns:[{name,tags,played_tagged,top:[[tag,n]]}], untagged_n, untagged:[{id,title,artist,plays,path,streaming,i}], at, error}` | tagging.html | – |
| POST | `/api/rekordbox/import` | body `{path?}` | `{path, tracks, matched, playlists}`; 404 | core.js | – |
| POST | `/api/rekordbox/mirror` `[WT+]` | body `{force?:[pid]}` ("Follow rekordbox again") | `{result:{playlists,added,updated,same,kept,removed,unmatched}, playlists, folders, rekordbox, rbPlaylists}`; 400 | core.js (Playlists) | – |
| DELETE | `/api/rekordbox/mirror` `[WT+]` | – | same envelope (unchanged mirrors removed, changed ones kept) | core.js | – |
| GET | `/api/loudness` | – | `{total, measured, failed, pending, median, outlier_db, hist, n_quiet, n_loud, quiet[], loud[], job}` | index.html (Tools › Loudness) | – |
| POST/DELETE | `/api/loudness/run` | – | job state | index.html | – |
| GET | `/api/loudness/outliers` | `which` quiet\|loud | `{ids, name:"Quiet: −N dB or more from X LUFS"}` (→ make playlist) | index.html | – |

### Phone streaming / LAN pairing / app updates

| Method | Path | Params | Returns | Web | And |
|---|---|---|---|---|---|
| GET | `/api/stream/info` | – | `{coverage:{high/low:{ready,total}}, job, awake:{keep_awake,active}, offline:{tracks,bytes,budget_mb,oldest_added}, tailscale:{installed,running,error?,peers:[{name,os,online,direct,relay,last_seen}]}}` | index.html (Tools › Phone streaming) | – |
| POST/DELETE | `/api/stream/run` | – | job state (transcode phone copies) | index.html | – |
| POST | `/api/stream/awake` | body `{on}` | `{keep_awake, active}` (caffeinate) | index.html | – |
| GET | `/api/lan/info` | – (local) | `{enabled, code, port, running, name, addresses, bonjour, devices:[{id,name,paired,seen}], apk:{versionCode,versionName,bytes,built,profile}\|null}` | settings.html (Wi-Fi sync) | – |
| POST | `/api/lan/settings` | body `{enabled?, new_code?}` | lan info | settings.html | – |
| DELETE | `/api/lan/devices/{device_id}` | – | lan info (forget device) | settings.html | – |
| GET | `/api/lan/hello` | – (open) | `{summit:true, name, version}` | – | – (no direct call found; open probe for discovery) |
| POST | `/api/lan/pair` | body `{code, name}` (open) | `{token, name}`; 403 "Wrong code…" | – | Lan.kt |
| GET | `/api/app/version` | – | `{versionCode, versionName, bytes, built, profile}` \| `{versionCode:0}` | – | Updater.kt |
| GET | `/api/app/apk` | – | newest APK (release or debug, by versionCode); 404 | – | Updater.kt |
| GET | `/api/app/profile` | – | baseline profile `.dm`; 404 | – | Updater.kt |

### Device sync (`/api/sync/*`, local only) — sync.html uses helper `api(path)` = `fetch('/api/sync'+path)`

| Method | Path | Params | Returns | Web | And |
|---|---|---|---|---|---|
| GET | `/api/sync/devices` | – | `{devices:[garmin {id,name,kind,connected,…}, fiio {id,name,kind,connected,mount,detail}] + busy}` | index.html (device indicator), sync.html | – |
| GET | `/api/sync/library` | – | summary `{library_root, rekordbox, itunes, tracks, mirror, mirror_bytes, playlists:[{name,source,id,label,count,syncable,bytes}]}` | sync.html | – |
| POST | `/api/sync/library/reload` | – | summary (force rebuild) | sync.html | – |
| GET | `/api/sync/config` | – | `{xml_path, library_root, fiio_mount, fiio_android_root, fiio_playlists, fiio_scope, garmin_playlists, garmin_bitrate, garmin_playlist_line, xml_resolved, volumes:[{path,name,fs,size}], libmtp, ffmpeg}` | sync.html, settings.html | – |
| POST | `/api/sync/config` | body: any DEFAULTS keys | saved config | sync.html, settings.html | – |
| GET | `/api/sync/job` | – | `{job:{id,kind,device,title,status,done,total,message,log[≤300],result,error,started,finished}\|null}` | sync.html (poll) | – |
| POST | `/api/sync/job/cancel` | – | `{ok}` | sync.html | – |
| GET | `/api/sync/contents/{dev}` | – | `{contents}` (last read, cached) | sync.html | – |
| POST | `/api/sync/{action}/{dev}` | action contents\|plan\|sync\|wipe\|eject(fiio); dev garmin\|fiio; body `{playlists?:[names]\|null, scope?: library\|playlists, confirm:"DELETE" for wipe}` | `{job}` (eject: `{ok}`); 409 "Busy…", 400 "No longer a playlist: …" / "confirmation missing" | sync.html | – |
| GET | `/api/sync/wifi` `[WT+]` | – | `{last:{device,at,status,note,added,added_bytes,deleted,playlists,errors,tracks,free,capacity,pending_delete}\|null, paired:[names]}` | sync.html (FiiO over Wi-Fi) | – |

### FiiO card over Wi-Fi (`/api/card/*`, LAN device or local) `[WT+]`

| Method | Path | Params | Returns | Web | And |
|---|---|---|---|---|---|
| GET | `/api/card/manifest` | `music` (card music root override) | `{version:1, files:[{card,size}], keep:[rel], playlists:[{file,text(m3u8)}], art:[sid], bytes, scope}`; 409 on path clash | – | Api.kt / CardSync.kt |
| GET | `/api/card/file` | `k` (card path) | original file bytes; 404 "sync again" | – | Api.kt |
| GET | `/api/card/library` | – | Summit/library.json payload; 503 | – | Api.kt |
| POST | `/api/card/report` | body `{status,note,added,…}`; token header names device | `{ok}` (shown in Sync › FiiO) | – | Api.kt |

### Perform (`/api/perform/*`, local only) `[WT+]` — the Mac app replaces these with the in-process Rust FFI, except cues

| Method | Path | Params | Returns | Web | And |
|---|---|---|---|---|---|
| GET | `/api/perform/state` | – | engine snapshot + `engine:{running, kind real\|fake, error}`, `tracks:[id\|null ×2]` (polled ~25×/s; also persists cue changes) | perform.js | – |
| POST/DELETE | `/api/perform/engine` | – | state (start / stop engine) | perform.js | – |
| POST | `/api/perform/command` | body `{type, …}` (controller-map JSON) | `{ok}`; 400 | perform.js | – |
| POST | `/api/perform/load` | body `{deck:0\|1, id}` | `{ok, deck, id, bpm (rekordbox first), key, path}`; restores saved cue + hot cues after decode | perform.js | – |
| GET | `/api/perform/waveform/{deck}` | – | binary: u32 LE bins/sec then (low,mid,high) u8 per bin | perform.js | – |
| GET | `/api/perform/cues/{track_id}` | – | `{cue_point, hotcues}` (no PUT yet — ARCHITECTURE says add one) | – | – |
| GET | `/api/perform/midi` | – | `{running, ports, connected, port, error?}` | perform.js | – |
| POST | `/api/perform/midi/connect` | body `{name\|null}` (null = first DJControl) | midi + `{ok}` | perform.js | – |
| GET | `/api/perform/genres` | – | `{track_id: genre}` (rekordbox Genre else file tag) | perform.js | – |

### Routes vs HEAD

- [ ] **Removed in WT** (14 + search/library payload changes): `GET /api/search/tags`, `POST /api/tags`, `GET /api/tags/info`, `POST /api/tags/keys` (Discogs/Last.fm/MusicBrainz keys), `POST|DELETE /api/tags/run` (`?source=`), `POST /api/tags/resolve`, `GET /api/tags/versions` (MusicBrainz originals/versions), `GET /api/tags/why`, `POST /api/tags/source`, `POST /api/vibes`, `GET /api/rekordbox/tags`, `POST /api/rekordbox/tags/sync` (My Tags sync), `POST /api/rekordbox/tags/restore`. Modules deleted: known.py, musicbrainz.py, rbsync.py, label.py, tags.py, taxonomy.py. `/api/search` lost its tag boost/`tags` field; `/api/library` lost `tags`, `scores`, `styles`, per-track tag lists, group `src/styles/vibes`.
- [ ] **Added in WT** (21): `GET /api/track/info`, `POST /api/rekordbox/restore` (replaces tags/restore), `GET /api/rekordbox/tagging`, `POST|DELETE /api/rekordbox/mirror`, `GET /api/sync/wifi`, `GET /api/card/manifest|file|library`, `POST /api/card/report`, 10× `/api/perform/*` (state, engine POST/DELETE, command, load, waveform, cues, midi, midi/connect, genres).
- [ ] **Stale web calls in WT (404 today)** — the web UI wasn't fully updated; the native app should NOT copy these, but builders must decide what replaces them:
  - index.html Tools › Known tags: `/api/tags/info`, `/api/tags/run`, `/api/tags/resolve`, `/api/tags/keys`; "Versions…" (`/api/tags/versions`, core.js).
  - index.html Tools › rekordbox My Tags: `/api/rekordbox/tags`, `/api/rekordbox/tags/sync`, `/api/rekordbox/tags/restore` (→ now `/api/rekordbox/restore`; backups list now comes from `/api/rekordbox/health`).
  - core.js: `/api/tags` (tag/untag selection), `/api/vibes` (new vibe), `/api/tags/why` (track info / sources panel → now `/api/track/info`), `/api/tags/source`.
  - search.html: `/api/search/tags`.
- [ ] Defined but no WT web caller: `/api/track/info`, `/api/rekordbox/restore`, `/api/perform/cues/{id}`, `/api/suggest` (Android only), `/api/lan/hello`, `/api/reload` (CLI).

### Launcher / window (retired with the web UI)

- [ ] `summit app` (`app.py run()`): if nothing answers on 8766 (`up()` probes `/api/playlists`), starts uvicorn in a thread; then opens a pywebview (WebKit) window "Summit" 1500×950, bg `#08080d`, on `http://127.0.0.1:8766/`; `dock()` sets Dock name/icon via PyObjC. `--browser` mode: server only, no window. WebKit chosen so AIFF/ALAC play natively.
- [ ] `summit serve` (`app.py serve()`): server only, foreground — what the login service runs. **Keep.**
- [ ] `summit service install|uninstall|restart` (`service.py`): LaunchAgent `com.willlauer.summit.server` (`python -m summit serve`, KeepAlive, log `~/Library/Logs/Summit-server.log`). **Keep** (the native app is a client of this).
- [ ] `summit bundle` (`bundle.py`): builds `~/Applications/Summit.app` — shell launcher running `python -m summit app` from the checkout venv, icns from `assets/icon.png`, bundle id `com.willlauer.summit`, log `~/Library/Logs/Summit.log`. Retired (replaced by `mac/scripts/bundle.sh`; note the bundle id collision if reused).
- [ ] `summit reload [--server]` (`ui.py`): bumps `/api/ui/reload`, waits on `/api/ui/windows`, opens `~/Applications/Summit.app` if no window. Retired with the web UI (CLAUDE.md references it).
- [ ] Startup hooks in server `_startup` that stay: `rbguard.install()`, Library load, CLAP warm, keep-awake (`streaming.apply`), LAN listener `lan.start`, background stream transcode if coverage incomplete.

## i18n

- [ ] **Mechanism:** one table `STR` in `src/summit/web/i18n.js`: `key: [English, Japanese]`. Lookup `H.t(key, {vars})` with `{name}` placeholders (164 strings have placeholders); missing key → the key itself. Static markup uses attributes `data-i18n` (text), `data-i18n-html` (HTML incl. `<kbd>`; 12 strings contain markup), `data-i18n-ph` (placeholder), `data-i18n-title` (tooltip), applied by `H.applyLang(doc)` to host + every frame. Pages call `t_ = H.t`.
- [ ] **Choosing the language:** only explicit user choice — Settings › Appearance EN / 日本語 → `localStorage summit.lang` (`'en'` default; no `navigator.language` detection). Switch is live, no reload. Only UI chrome is translated; library data (titles, artists, cluster names, tag names) stays as-is.
- [ ] **Counts (WT):** 859 keys, all 859 have both English and Japanese (8 intentionally identical: `color.bpm`, `sort.az`, `sort.bpm`, `set.keyBad`, `set.wifiWhere`, `sy.garmin`, `sy.src.summit`, `sy.src.rekordbox`). HEAD had 806; **WT adds 53** (`mode.tagging`, 17 `rbMirror*`/`rbUnmirrored`/`rbMirrored*`, 7 `sy.wifi*`, 28 `tgs.*` for the new Tagging page); none removed or changed — so the table still holds now-dead keys for the removed tag system (`ask*`, `odd*`, `teach*`, `set.key*`, `set.lookup`, `ver.*`, `mb.*`, `ti.*` source strings, `rbt.*`, `rh.title`/rhythm, etc.). Builders can skip keys whose feature is gone.
- [ ] **Untranslated UI (English-only) to fix in native:** Perform page (`perform.html`/`perform.js` — zero `t()` calls) and its sidebar label "Perform"; Track info source names `SRC_NAME` (File tags, Audio model, Rules); tag-chip button titles Confirm/Reject/Remove (`map.js`); fallback names "Family N"/"Group N"; Settings Garmin playlist-line option labels and "brew install …" hints; `alert`/`confirm` button text is system.
- [ ] **Native app must keep Japanese.** Suggested carry-over: script-extract `STR` (eval i18n.js in node, as done for this count) into `en.lproj/Localizable.strings` + `ja.lproj/Localizable.strings` (or one `.xcstrings`/JSON loaded by SummitKit since there's no Xcode/actool — a JSON `{key:{en,ja}}` bundled as a SwiftPM resource is simplest), keeping the same keys and converting `{name}` placeholders to a small named-substitution helper (not positional `%@`, because sentence order differs in Japanese). Strings with `<kbd>`/`<br>` → AttributedString/markdown. Language: in-app EN/日本語 picker persisted in UserDefaults (default English, matching today), switchable live without relaunch; optionally offer "follow system". Bundle Noto Sans JP (already referenced by fonts) for Japanese glyphs. Android already has its own string set (`android/…`), check key alignment there.

## Windows app (retired)

- [ ] What: `windows/summit_win.py` (128 lines) — "Summit for Windows": a pywebview/WebView2 thin-client window on the **Mac's** Summit server reached over **Tailscale** (`tailscale serve` HTTPS URL, e.g. `https://<mac>.<tailnet>.ts.net/`). No local backend; renders the same web UI.
- [ ] First run / unreachable server: built-in connect page (URL field) → `check()` hits `GET /api/version`; server URL saved in `%APPDATA%\Summit\config.json`; WebView storage in `%APPDATA%\Summit\webview`. Menu: change server, reload. Exposes `window.pywebview.api.connect(url)` and `.app()` (version), which settings.html shows in About.
- [ ] Web UI adapts when remote (`core.js H.remote`): plays `/stream/{id}` AAC instead of `/audio/{id}` (WebView2 can't play AIFF/ALAC); `H.client='web'`; device sync / Perform / LAN admin refused server-side (local_only).
- [ ] Build: `windows/build.ps1` → PyInstaller one-file `windows\dist\Summit.exe`, version `0.1.<commits> (<describe>)` written to `_version.py`. Deps: `pywebview>=6.2.1` (Python 3.11–3.13, pythonnet), build group `pyinstaller`, `pillow`.
- [ ] Retirement: nothing server-side exists only for it (it uses `/`, `/web`, `/stream`, `/api/version`); goes away with the web UI. No Windows equivalent is planned (scope is Mac + Android).
