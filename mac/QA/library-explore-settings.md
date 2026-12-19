# QA: Map, Loudness, Tree, Search, Discover, Library, Playlists, Liked, Settings, Sync, shell (release 20 code, agent/qa-library)

Method: `snap.sh` snapshots at 1100x700 / 1440x900 / 1500x800 / 760x480 / 900x600 / 2560x1440, EN and JA, `-sidebar.width`, `-sidebar.collapsed`, settings `--param <section>`. Read the SwiftUI to check intent. All evidence in `~/Documents/Summit QA/library/` (file names below). Static snapshots cannot exercise live drag, click-to-seek, Esc, column resize or undo, so those are NOT covered by this pass (see "Not covered"); the in-process `mac/UITests/run.sh` flows (library, playlists, map, tree, tabs) were not run.
Excluded as already assigned: idle CPU redraws, Lighting sidebar layout.

## Bugs

1. **P1 (unconfirmed in the live app): Settings > Library & Devices section can show only "Can't reach summit.invalid." with no retry.**
   Steps: `snap.sh settings out.png --size 1100x700 --param library`. Expected: Music library folder, rekordbox XML, FiiO card, bitrate, path prefix fields. Actual: heading "LIBRARY" followed by a red "Can't reach summit.invalid." (`set-library.png`, `set-sound.png`). Cause: `DevicesSection.load()` (SettingsScreen.swift ~L103) runs once on `.task`; `syncSettings()` goes through `syncCall`, which answers in-process only when `local` is installed, otherwise it falls to the retired network layer (`http://summit.invalid/`). If Settings is the first screen at launch (it is restored from the last route) the load can run before `local` exists and is never retried. Even if the race is snapshot-only, a raw host name in an error with no Retry button is wrong.
   Test: UITest "settings": open Settings as the first route, assert the `Music library folder` field appears within 3 s; unit test that `SummitError.from` never surfaces `summit.invalid`, and that DevicesSection retries on failure.

2. **P1: the Analysis state contradicts itself (Settings vs top bar vs Sound features).**
   `settings-1100x700.png`: "20,308 of 20,308 done · 4 failed" (grey dot) with a **RESUME** button, while the top bar says "1 TO ANALYZE" (every screen) and Sound features (`set-sound.png`) says "Analysed 0 of 0 tracks · 0 queued" with ANALYSE... enabled and PAUSE enabled when nothing runs. Three counters (20,308 items, 4,044 tracks, 0/0) are shown with no unit explanation. Also "scanning 0/0" stays on the Watched folder row with the Rescan button disabled.
   Test: invariant "all analysis counters derive from one store": when pending == 0 the top-bar counter is hidden, Resume is hidden and Pause is disabled; when `done == total` the row never says "scanning".

3. **P2: collapsing the sidebar has no on-screen way back.** `-sidebar.collapsed YES` (`pl-collapsed-1100.png`): the sidebar vanishes; the only toggle is the View menu item "Toggle Sidebar" (Cmd-Ctrl-S, MainMenu.swift L63). No button in the top bar or at the left edge, and nothing says the sidebar is hidden. UI-first rule: a hidden thing needs a visible handle. (How it gets collapsed from the UI at all: no control found; only the menu or the AppStorage key.)
   Test: UITest "sidebar": collapse via the menu, assert an on-screen control with an anchor id (`sidebar.expand`) exists and restores it; collapsed layout snapshot has that control inside the window.

4. **P2: dragging the sidebar wider than ~220 pt at 1100 px turns it into the 60 pt icon rail** (`pl-sbwide-1100.png`, `-sidebar.width 360`). `RootView.compact = width < 1100 || width - sidebarWidth < 880`. The result is the opposite of what the drag asked for (wider became narrower) and the divider disappears so it cannot be dragged back. Also no upper cap: at 1500 wide, `sidebar.width 500` gives a 500 pt sidebar that leaves the playlist table 1/3 of the window (`pl-sbwide-1500.png`).
   Test: property test over (window width, sidebar width): the sidebar's rendered width is monotonic in the dragged width and never exceeds ~35% of the window; the divider stays hit-testable.

5. **P2: the last table column (TIME) is flush against / clipped by the window edge in every track table.** `playlists-1100x700.png`, `pl-sbwide-1500.png`, `lib-760.png` (the header separator after TIME sits at the very edge; values have 0 right padding). In Japanese the header "時間" is cut by the edge (`pl-ja-1100.png`). In Library the A-Z index strip takes that margin instead, so the same table is laid out differently on Library vs Playlists.
   Test: for each TrackTable, assert the right edge of the last column's text is at least 12 pt inside the scroll view; snapshot compare.

6. **P2: Playlists at 1100x700 leaves only ~10 tracks visible.** The "Songs that fit" strip takes 30% of the height and the header block another 25% (`playlists-1100x700.png`); the sidebar footer "CDJ / REKORDBOX" row steals a line from the playlist list, and the last playlist row is cut mid-row with no fade. Strip is closable (x) so this is a default-density issue.
   Test: invariant "main table gets at least 50% of the content height at 700 px window height".

7. **P2: Settings buttons truncated at 1100 px:** Sound features row shows "ANALYSE...", "PLACE NE..." (`set-sound.png`). The meaning ("Place new tracks on the map") is lost, and the row hides a disabled action with no tooltip text visible. Test: no FlatButton label may truncate (`lineLimit(1)` + `fixedSize`), checked by walking the view tree for truncated Text at 1100 px.

8. **P2: spelling and terminology inconsistent:** top bar "1 TO ANALYZE" (US) vs Settings "Analysed", "ANALYSE..." (UK). Settings "Analysis" vs "Sound features" vs "Analyse" are three names for the two analyzers. Map's "Arrange by SOUND / STYLE / BOTH" and "Colour by" (UK) vs "Color" elsewhere (not found, but pick one). Test: lint over `L(...)` English strings for `analys(e|ed)` / `colour` vs the chosen spelling.

9. **P2: Japanese strings left in English** (`set-ja-1100.png`, `sync-ja-1100.png`, `set-ja` About): Settings Database row "4,044 tracks · 86 playlists · 18 liked", "scanning 0/0", "4 failed.", the whole Backups sentence ("One copy a day, the last 7 kept, in ... None yet."), the sections sentence tail, "FINDER で表示" mixes scripts, Sync summary uses "SUMMIT"/"REKORDBOX" tabs (brand, fine) but the track counts "18 · 475.2 MB" are fine. Playlists JA header "26 曲" is right. Test: for every key with `ja:` missing or equal to `en:`, fail the localisation test (allow-list for brand names); snapshot every screen with `--lang ja` and OCR-free check by scanning rendered Text for [A-Za-z]{4,} words outside an allow-list.

10. **P2: Sync "4,044 tracks can go to devices" carries an orange warning triangle with no explanation** (`sync-1100x700.png`, `sync-ja-1100.png`). Hover text unknown; the cause is not on screen. Test: every warning glyph has an adjacent visible label or `.help`.

11. **P2: Discover genre column truncates to meaningless stubs:** "Hip Hop ·...", "Alternati...", "Dance P...", "Electroni...", "Drum & Ba..." (`discover-1100x700.png`). Title truncates earlier than the genre does, so the shortest field loses the most. Test: genre column must never truncate below its first full word; layout test with min column widths.

12. **P2: Tree list duplicates look like a bug:** "Walk On . U2" appears twice and "Wild Honey" tree shows two identical sibling rows (`tree-1100x700.png`). If they are two files, show album/version; otherwise it is a duplicate branch. Test: tree children under one parent must have unique ids, and rows with identical title+artist show a disambiguator.

13. **P2: Tree bottom bar "siblings ·..." is truncated** and the first button label is unreadable at 1100 (`tree-1100x700.png`). The right "Playlist" pane is open by default with only an empty hint and takes 25% of the width. Test: toolbar labels never truncate at 1100.

14. **P2: Map hint overlay sits over the lower map and the zoom controls** (`map-1100x700.png`, `map-1440x900.png`). It does have a dismiss x and is remembered (CLAUDE.md rule met), but at 1100x700 its 3 lines run under map stars and nearly touch the +/-/fit controls. Test: overlay frame must not intersect the zoom-control frames (anchors) at 1100x700.

15. **P2: Settings visual rhythm:** the Language row has ~50 pt of dead space under it before the first hairline (`settings-1100x700.png`), section headers have uneven space above/below, and the content column (720 pt max, left aligned) leaves the right 40% of a 2560 window empty (`set-2560.png`). Not broken, but inconsistent. Test: snapshot diff only.

16. **P2: Sidebar scrolls with the indicator hidden** (`showsIndicators: false`, Sidebar.swift L31). At 760x480 only 9 of the 14 destinations are visible (Perform, Lighting, Controllers, Sync, Settings come after a scroll) and nothing hints there is more (`lib-760.png`). Test: at the minimum window size the sidebar either fits or shows a scroll affordance.

17. **P2: Settings "Hand new files to Apple Music through" shows a path resolved relative to the working directory** (`~/summit-wt/qa-library/mac/Automatically Add to Music.localized`) when the preference is unset (`set-library.png`). The default should be `~/Music/Music/Media.localized/Automatically Add to Music.localized` or "not set"; a cwd-relative default is wrong in the real app too if launched from a terminal. Test: unit test the resolved default path is absolute under the home folder and independent of cwd.

## Works as expected

- Sidebar: icon-only rail below 1100 pt, Japanese labels, counts, selected highlight; Settings / library status dot.
- Search empty state teaches (TRY chips); on Search the top-bar field is hidden so there is a single search field (earlier QA item fixed).
- Map: toolbar (Arrange by / 3D / Colour by / Labels / Lasso), teaching empty panel "Click a star on the map", hint dismissible; EN and JA at 1100 and 1440.
- Loudness: histogram, median marker, "Make a playlist of all 507" with honest "40 furthest shown" caption; readable at 1100.
- Discover: header sentence explaining the picks, Why these?, New picks, Play and Save as playlist per column.
- Playlists: tree with folders, rekordbox mirror badge, track table with reorder hint, 1100/1500 layouts, JA translation of every visible string.
- Sync: device tabs with plain status, filter segments incl. "Selected (1)", select/deselect all, JA translated.
- Settings: Language switch, section scroll by param, Phone sync / Wi-Fi sync / About reads clearly; Esc / dialogs use `.cancelAction` throughout the code that I read.
- Library at 760x480: tabs no longer wrap mid-word (earlier QA fixed), A-Z strip, sort segments.

## Not covered (needs the in-process UITest driver or manual)

Live drag and drop, click-to-seek, undo, context menus, keyboard shortcuts, Esc dismissing popups, column resize/reorder, the What's New window, smart-playlist editor and pairs sheet. Suggest adding `mac/UITests` flows: `settings` (first-route load, section scroll), `shell` (sidebar collapse/expand, drag divider across the compact threshold, window resize 760..2560 with an overlap/clip checker over `UIAnchors.frames`), and a generic "no truncated button label / no frame outside window / no two anchored controls intersecting" checker run on every screen at 1100x700 and 760x480 in EN and JA.

## Full-screen pass (primary sizes: 1512x945, 1352x878, 1800x1169, 1920x1080)

Added after the coordinator said Summit is only used in macOS full screen. Snapshots: `~/Documents/Summit QA/library/fs/<screen>-<size>.png` (playlists, map, tree, discover, sync, settings, tagging/Loudness, search, liked at all four sizes; library at 1512x945). I viewed playlists-1512x945, tree-1512x945 and map-1352x878 closely; the others were rendered but only skimmed in the earlier windowed pass, so treat them as unreviewed.

Re-ranking for full screen:
- **Bug 5 is now P1 (TIME column flush against the window edge)**: still present at 1512x945 (`fs/playlists-1512x945.png`): the TIME header and values touch the right edge, no right padding. At full screen there is no window frame, so the text sits right on the display edge.
- **New P2 (bug 18): Tree does not fit itself on open at full screen** (`fs/tree-1512x945.png`). The tree occupies the middle-left ~25% of the canvas, is clipped at the top edge (the "One / When I Look At The World / Peace On Earth" cards are cut at the toolbar), and the right "Playlist" pane takes 22% of the width to show one empty-state sentence. Expected: Fit on open and after resize so the whole tree is visible and centred. Test: after opening a tree and after any size change, the bounding box of all cards must lie inside the canvas frame (FIT invariant), at 1512x945 and 1920x1080.
- Bugs 3 and 4 (sidebar collapse has no way back; sidebar width) matter more in full screen, where the window cannot be resized to recover a layout; bug 4's width cap should be tested at 1512 (a 500 pt sidebar there leaves 1000 pt, still above the 880 rule, so the sidebar never goes compact and just eats the screen).
- Bugs 6, 16 (windowed-size density, sidebar scrolling at 760x480) are now secondary: at 1512x945 the full sidebar fits and Playlists shows 14 tracks.
- Notch / menu bar: in full screen the window is 1512x982 with the notch area excluded, so the top bar should sit below it. Snapshots cannot show that (they render a titled window with traffic lights, where the top bar reserves the traffic-light inset `Color.clear.frame(width: 64)` only when the sidebar is collapsed). Needs a check in the real full-screen window; the traffic-light inset logic (TopBar L14) should be conditional on `!isFullScreen`, otherwise a 64 pt dead gap is left on the left of the top bar when collapsed in full screen. Not verified.
- Map at 1352x878 (`fs/map-1352x878.png`): works; hint overlay still overlaps lower map stars and sits close to the zoom controls (bug 14).
- Settings content is a 720 pt left-aligned column, so at 1920 and 2560 more than half of the screen is empty (bug 15); consider centring.
