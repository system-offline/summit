# Summit for Mac: first-time-user QA

Reviewed 2026-12-17 against a fresh build (`.build-qa`, rebuilt mid-review to pick up concurrent fixes) and test server :8827 (DB copy).
Screenshots: `/private/tmp/claude-501/s/597899920548/scratchpad/qa/shots/` (written `shots/` below). Sizes: 1440×900, 900×600, 760×480 (min), plus Japanese (`ja-*`) and demo modes (`perform-demo-*`, `map-open/lasso/3d-*`).

Bar: someone who has never seen the app should be able to use it with no manual. Style rules: no cards, hairlines, flat controls, smooth.

Already fixed during the review (the rebuilt shots confirm it): the sidebar no longer wraps mid-word ("SUMM/IT", "LIBRAR/Y", "PLAYLIST/S"). Compare the older `shots/ja-*-1440.png` with `shots/playlists-1440.png`. The Japanese sidebar shots taken before the rebuild still show "ライブ/ラリ" and "プレイ/リスト"; re-check that Japanese now behaves too.

---

## P1: blocks or confuses a first-time user

1. **Two players with no link between them (Perform + player bar).** With both decks playing, the bottom player bar still says "Nothing playing / Click any track to play it" and shows its own play button (`shots/perform-demo-1440.png`). A new user won't know which transport is live, and pressing the bottom ▶ starts a second audio path over the mix. **Fix:** on Perform, hide the player bar, or swap it for a slim "Decks are live: the normal player is paused" strip. Pause the normal player when Perform starts audio, and the other way round.

2. **"Family 1 / Family 2 › Group 5" means nothing (Map, Discover, Map panel).** The map labels, the Discover header ("Based on 21 plays… mostly Family 1, Family 2 › Group 2…") and every Discover row use numbered cluster names (`shots/map-1440.png`, `shots/discover-1440.png`). A first-time user can't tell what Family 7 sounds like. **Fix:** name clusters after their top genre or mood tag ("Deep house", "Indie rock") with the number only as a fallback, or show the top 2 genres in a tooltip. In Discover, drop the cluster column or replace it with that name.

3. **Map toolbar is jargon (Map).** "CLAP · EFFNET · COMBINED", "SUB-CLUSTER", "GENRES / SUBGENRES" (`shots/map-1440.png`). CLAP and EffNet are model names. It's also unclear whether GENRES and SUBGENRES are toggles and whether they're on: both have the same boxed "active" look. **Fix:** rename the space picker to "Arrange by: Sound · Style · Both" with tooltips naming the models. Make the overlay toggles read clearly ("Labels: Genres ☑ Subgenres ☐"). Rename "Sub-cluster" to "Colour by".

4. **"Tagging" isn't a place to tag (Tagging).** The screen is a rekordbox coverage report. Its own copy says "Tag them in rekordbox". Tab "MY TAGS 1,870" reads as "you have 1,870 tags", but 1,870 is the number of untagged played tracks (`shots/tagging-1440.png`). Top right, "REKORDBOX OPEN · LOCKED" is cryptic. **Fix:** rename the screen "Tag coverage" (or make tagging possible in it). Label the tab badge "1,870 to tag". Spell out the status: "rekordbox is open, so Summit is read-only (Locked)", with a link to Lock & Backups.

5. **The library tabs wrap mid-word at the minimum window size (Library/Liked).** At 760×480 the tabs read "ART/ISTS 1,8/69", "SON/GS 4,0/34", "LIKE/D" (`shots/library-760.png`). The TIME column and the artist name ("Daft Pu…") are clipped too. **Fix:** give the tab labels `lineLimit(1).fixedSize()` and drop the counts (or move them into a tooltip) below about 900 pt. Let the table hide ALBUM before it clips TIME.

6. **Tree squashes at 900 wide (Tree).** The playlist column takes ~40% of the width, so the child cards are cut off at the right edge, and the BRANCH/zoom bar sits on top of a card ("+" over "And So It Goes") (`shots/tree-900.png`, `shots/tree-760.png`). The tree is the point of the screen. **Fix:** collapse the playlist column to a toggle (like Perform's Playlists button) below ~1100 pt. Keep the zoom bar out of the canvas's hit area or give it a solid background strip. Auto-fit after a resize.

7. **Sync puts "Delete all music…" above the main task (Sync).** In the device pane, the first control under "On device" is a red "DELETE ALL MUSIC…" button, shown even while the watch is disconnected (`shots/sync-1440.png`, and at 900 wide it sits above the playlist picker: `shots/sync-900.png`). It's the most prominent action on a screen whose job is "put playlists on my watch". **Fix:** move it into a "…" menu or the bottom of the on-device list, and hide it while the device is disconnected.

## P2: friction

8. **Click vs double-click to play is inconsistent (all lists).** The player bar says "Click any track to play it". Map and Tree play on single click, but every track table (Library, Playlists, Liked, Search) plays on double-click ("double-click or Return plays" in the Playlists footer), and Perform loads on double-click. **Fix:** pick one rule (double-click in tables, single click on the map) and change the empty-player hint to "Double-click a track to play it".

9. **Two search boxes on the Search screen (Search).** The top-bar field and the in-page field show the same placeholder side by side (`shots/search-1440.png`). Which one should I type in? **Fix:** on the Search screen, hide the top-bar field or make it the in-page one: focus moves there and the page field goes away.

10. **Search's action buttons look broken before any search (Search).** PLAY / SHOW ON MAP / SAVE AS PLAYLIST are greyed out with no hint (`shots/search-1440.png`). **Fix:** hide them until results exist, or add a tooltip: "Search first".

11. **Playlist header buttons are styled four different ways (Playlists).** PLAY is filled, SHUFFLE and ADD ALL TO… are outlined, SHOW ON MAP / SEND TO DEVICE / SONGS THAT FIT are plain text, and DELETE is a red outline, all in one row (`shots/playlists-1440.png`). Plain-text items don't read as buttons. **Fix:** Play primary, everything else ghost with a consistent hover, Delete into a "…" menu or a ghost-danger at the far right after a gap.

12. **"Save as playlist" is placed and styled differently on every screen.** It's a top-right outline button with an icon (Search), an outline button with no icon in each column (Discover), a small text link in a strip under the tabs (Liked: `shots/liked-1440.png`), a filled primary button (Map lasso: `shots/map-lasso-1440.png`) and an outline button with an icon (Tagging). **Fix:** one component: `FlatButton(.outline, icon: "text.badge.plus")`, always beside Play in the list's header row.

13. **The rekordbox block takes a quarter of the playlist sidebar (Playlists).** Export / Import / Stop mirroring plus a 3-line status ("exported 19 d · mirrored into "rekordbox", updated 11 d ago (1 you changed no longer foll…") is cut off mid-sentence and leaves room for only ~7 playlists at 900 wide (`shots/playlists-900.png`). "Mirroring" isn't explained. **Fix:** collapse it to one line ("rekordbox · synced 11 days ago ⌄") that expands on click. Write "days", not "d". Put the full status in a tooltip.

14. **Two folders called "BRR Oct" (Playlists, Perform, Sync).** The user's own folder and rekordbox's mirrored copy look identical in the tree. Only a tiny ↻ icon (Playlists) or an "rb" badge (Perform) marks the mirror (`shots/playlists-1440.png`, `shots/perform-1440.png`). Sync lists "rekordbox › BRR Nov (2)" under the SUMMIT group. **Fix:** give the mirrored folder a distinct icon and the label "rekordbox (mirror)", use the same marker on all three screens, and add a tooltip on the ↻ ("Mirrored from rekordbox; edits here are overwritten").

15. **Perform's status line leaks internals (Perform).** "null · 48.0 kHz · 256 fr · load 1%" (`shots/perform-1440.png`, also "Device null" in the Controller panel, `shots/ja-perform-1440.png`). "fr" and "load" are engine terms, and "null" means the engine sent the literal string. **Fix:** treat an empty or "null" device as "No sound output", show just the device name, and put rate, buffer and load in the tooltip.

16. **Deck controls are cryptic for a newcomer (Perform).** "±8 ±16 ±50", "M C A+B", the unlabeled waveform zoom icons, "Matches", "Blend/Split", and eight empty "1 —" pads with no hint that they're hot cues (`shots/perform-1440.png`). **Fix:** add a small "HOT CUES" label like the existing "LOOP" label, a "Range" label before ±8, and spell out "Cue: Mix / Cue" (tooltips exist; the on-screen labels are what's missing).

17. **Perform's hint and Matches legend are truncated.** "…or onto "New playlist" to start on…" and "Green = fits deck A (BPM 124.0 ±6%, ke…" (`shots/perform-demo-1440.png`, `shots/perform-demo-900.png`). **Fix:** shorten them: "Drag tracks onto a deck or a playlist" and "Green = fits deck A". Put the details in the tooltip.

18. **Perform's browser looks like another app (Perform).** The table header is mixed-case "Load Title Artist" in a grey filled bar, while every other table uses the uppercase tracked labels with hairlines (`shots/perform-1440.png`). **Fix:** use the shared TrackTable header style.

19. **Device status is said three times (Sync).** "Plug the watch in with its USB cable" appears in the device list, the header and the footer beside Preview sync (`shots/sync-1440.png`). The top summary line is a dense run of paths and counts ("rekordbox: ~/Documents/rekordbox.xml, exported 19 d ago, 72 playlists · Music app: 0 playlists…"). **Fix:** keep the status once, in the header. Cut the summary to "4,048 tracks can go to devices" and put the rest in a tooltip. Also fix "1 playlists" → "1 playlist".

20. **Sync's selection count points below the fold (Sync).** The footer says "1 playlists · up to 38 tracks", but the ticked playlist ("For the boys", under REKORDBOX) can't be seen without scrolling. **Fix:** list ticked playlists first, or add a "Selected (1)" filter segment next to ALL / SUMMIT / REKORDBOX / MUSIC APP.

21. **The map's track panel crowds the map at 900 wide (Map).** The right panel takes ~40% and the "Sounds like" table truncates every title (`shots/map-900.png`, `shots/map-open-1440.png`). Nothing marks which dot is the selected track: neighbours get rings, but the selected dot looks the same. **Fix:** cap the panel at ~320 pt or collapse it by default below 1100. Draw the selected dot with a distinct halo or crosshair.

22. **The same feature has three names: "Explore" vs "Tree".** The Map track panel's "EXPLORE" button opens the Tree screen, the sidebar calls it Tree, and the sidebar group above it is also called "Explore" (`shots/map-open-1440.png`). **Fix:** label the button "Open in Tree" (or rename the screen).

23. **Settings: the button doesn't match its row, and a caption is misplaced (Settings).** The "Start at login" row's only button is "RESTART…" (`shots/settings-1440.png`). Under "LIBRARY & DEVICES" a floating caption ("Garmin watch and FiiO MicroSD card, for Sync") sits above "Music library folder", which isn't device-related. "Playlist path prefix (what the player sees)" is expert-only. **Fix:** give the row a Start-at-login toggle and put Restart service on the Running row. Split into "Library" and "Devices" sections. Move the path prefix under an "Advanced" disclosure.

24. **Japanese: untranslated strings.**
    - Track-table headers TITLE / ALBUM / ARTIST / BPM / KEY / TIME stay English in Library, Playlists and Liked, though Perform translates them (タイトル, アーティスト…) (`shots/ja-library-900.png`, `shots/ja-playlists-900.png`).
    - Map: COMBINED, FAMILY n labels (`shots/ja-map-1440.png`).
    - Discover: "Family 3 › Group 4" (`shots/ja-discover-1440.png`).
    - Perform: "off" under the filter knobs, "null" (`shots/ja-perform-1440.png`).
    - Sync: "Liked" in the Summit list (`shots/ja-sync-1440.png`).
    - The Map's "Track" tab is just "曲", which looks like an icon (`shots/ja-map-1440.png`).

    **Fix:** route the shared TrackTable column titles through `L()`, and localise the rest.

25. **Japanese: bad line breaks.** Sync device row: "USB ケーブルでウォッチをつないでく / ださい" breaks inside a word (`shots/ja-sync-1440.png`). **Fix:** shorten it to "USB でつなぐ", or allow two lines with `.lineBreakStrategy(.standard)`.

## P3: polish

26. **Leftover card-like boxes.** Tree nodes are bordered, filled boxes with a glow (`shots/tree-1440.png`). There's a dashed "+ more like this" box (Tree) and a dashed "New playlist" box (Playlists). The Search "TRY" chips are boxed uppercase pills with quotes (`shots/search-1440.png`). **Fix:** keep the tree nodes but drop the fill and use a left accent bar plus a hairline. Turn the dashed boxes into ghost rows with a "+" icon. Make the chips ghost text buttons.

27. **"17 NEW FILES" is the loudest control on every screen.** It's an outlined accent button in the top bar on all 11 screens, louder than the screen title. **Fix:** make it a small ghost badge, or show it only on Library and Tagging.

28. **The search placeholder is clipped in the top bar** at every size: "…"acid", "Da" (`shots/library-1440.png`). **Fix:** shorten it to "Search a vibe or a name".

29. **The Tree's left-column buttons look different at 900.** "+ NOW PLAYING" is outlined and "CLEAR TREE" is plain text, and at 900 they stack on two rows (`shots/tree-900.png`). **Fix:** use the same style for both and keep them on one row (icon-only below ~1000 with tooltips).

30. **Tree "BRANCH 5 8 12" is cryptic.** **Fix:** label it "Show 5 / 8 / 12 similar".

31. **Inconsistent number formats.** Map lasso shows "2250 tracks" in one place and "2,250" in another (`shots/map-lasso-1440.png`). Perform's footer says "4034 tracks". **Fix:** always use a grouped formatter.

32. **Tagging bars don't line up.** The Streaming bar ends further right than the Files bar because the right-hand numbers differ in width (`shots/tagging-1440.png`). **Fix:** give the number column a fixed width.

33. **Discover truncates artists while space sits unused.** "Elton John…", "Jennifer Lopez &…" are cut while the cluster column takes the width (`shots/discover-1440.png`). Raw file names show up as titles ("Adrian Lux - Teenage Crime (Duke & Jones Remix).wav 20-31-41-629", `shots/discover-900.png`). **Fix:** give artists priority over the cluster label, and strip extensions and timestamps from fallback titles.

34. **"Unknown Album" repeats down the Album column (Liked, Library).** **Fix:** show it as a faint dash.

35. **Map hint says "star" while the empty state says "dot".** "Click a star to play it" vs "CLICK A DOT ON THE MAP" (`shots/map-1440.png`). **Fix:** pick one word.

36. **Settings shows "0.1.22 (499af4f-dirty)".** "dirty" looks like an error to a user. **Fix:** show "0.1.22" and put the hash in a tooltip.

37. **FiiO is spelled "MicroSD" in English but "microSD" in Japanese, and "FiiO card volume" refers to the JM21.** **Fix:** use one product name.

38. **Possible smoothness risks (from reading the code, not measured):**
    - `TrackContextMenu` builds the "Add to playlist" submenu (sorting all playlists and building a `Set(p.ids)` per playlist) inside `.contextMenu {}`. That's fine if SwiftUI builds the menu only when it opens, but worth confirming on long tables with 86+ playlists.
    - `MapPanel.clusters` groups and sorts the whole selection inside `body`. That's up to 4k items on every panel re-render during lasso drags. Cache it per selection revision.
    - `Settings/ServiceSection` calls `FileManager.fileExists` from `body` (`.disabled(...)`, `installed`). It's tiny, but it's synchronous disk work during render.

---

## What's already great

- **Tooltips everywhere.** Every icon-only button I checked has `help:` (IconButton requires it), including Perform's collapsed strip, Tree zoom and Playlists' compact header.
- **Empty states teach.** The Map ("Click a dot… neighbours sound alike"), Search (explains name vs vibe search, with example chips), empty Perform decks ("Drag a track here or double-click one") and Sync ("Connect the device to see what's on it") all tell a newcomer what to do.
- **Keyboard and drag hints are right where they're needed.** For example, "Drag rows to reorder · double-click or Return plays · Delete removes · ⌘A selects all" under playlists, and the lasso hint on the Map.
- **Responsive collapse is mostly well done.** The sidebar goes to icons, the Playlists header to icon buttons and Perform hides pads, all cleanly at 900. The sidebar mid-word wrap is now fixed.
- **Japanese coverage is high.** Nearly every label, hint and help string is translated, with natural phrasing.
- **Visual identity is consistent.** Hairlines, flat controls, one accent colour and the uppercase tracked labels look cohesive across 11 screens. Perform at speed (`shots/perform-demo-1440.png`) looks pro.
- **Load speed.** The library (4,034 tracks) loads in ~0.5 s and every screen is ready about 2 s after launch.
- **Safe defaults are spelled out:** "Summit only reads this folder… never writes, moves or renames", "Read-only: Summit reads a copy of rekordbox's library".
