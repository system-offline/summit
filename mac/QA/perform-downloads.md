# QA: Perform + Downloads (release 20 code, branch agent/qa-perform)

Method: `snap.sh` snapshots (debug build), Perform with `--param demo,paused[,decks4,ctl,fx,fxopen]`, `SUMMIT_STEMS_DEMO`, `SUMMIT_SHIFT_DEMO=apply`; Downloads with `SUMMIT_DL_MOCK=1 SUMMIT_DL_SHOT=<state>`; the in-process `UITests/run.sh perform` flow. Sizes: full-screen first (1512x945, 1352x878, 1800x1169, 1920x1080), then 1440x900, 1100x700, 900x600, 2560x1440; English and Japanese.
Evidence: `~/Documents/Summit QA/perform-downloads/` (files named below). Snapshots cannot drive menus, drags, Esc or cmd-click, so those are covered by code reading only; items not exercised are listed at the end.
Tags: [FS] = reproduces at a full-screen size, [WIN] = only in small windows.

## Bugs

1. **P1 [WIN, 2 decks] At height < 640 or width < 900 the deck panels drop HOT CUES, LOOP, STEMS and the feature row.** Compact 2-deck rows are fixed at 178 pt but content is cut, so pads, loops, beat jump and stems are unreachable and the mixer's HI/MID knobs and master meter overlap the waveform strip and FX strip.
   Repro: `snap.sh perform out.png --size 1100x700 --wait 5 --param demo,paused` (`p2-1100.png`, `p2-900x600.png`).
   Expected: nothing reachable is removed (4 decks at the same size keeps pads and loops, `p4-1100.png`); or the window has a minimum size that fits. Actual: pads and loops vanish and mixer labels collide.
   Test: layout invariant "every anchor `perf.pad.*`, `perf.loop.*`, `perf.stems.*` has a frame inside its deck and no mixer anchor frames intersect the zoom strip or FX strip", run at 900x600 / 1100x700 / 1512x945.

2. **P1 [FS, 4 decks, short screens] Browser squeezed to nearly nothing and footer overlaps header at 1100x700** (`p4-1100.png`: "4,044 tracks / Click to pick" text is drawn over the LOAD/TIME header, zero rows). At 1352x878 (`fs4-1352x878.png`) only ~5 rows remain and the Matches / Shift match / Pairs / Pair buttons collapse to unlabeled icons and the "Green = fits deck" legend disappears. Deck stack is a fixed 2x184 pt plus FX strip, so the browser gets whatever is left.
   Expected: browser keeps a minimum height (about 6 rows) or the FX strip / decks give way; footer never overlaps the header.
   Test: invariant "browser table frame height >= 6 rows at 1352x878 with 4 decks" and "no two text anchors' frames intersect".

3. **P1 [FS] Controller panel is open by default and eats 270 pt of the browser even with no controller.** `@AppStorage("perform.ctl")` defaults to true; at 1512x945 (`fs2-1512x945.png`) the track search field truncates to "Search title, artist, ge", at 1440 with `ctl` (`p2-1440-ctl.png`, `p2-fx.png`) it shows "Search title, ar". It shows "Not connected" text the DJ cannot act on. Shift-match banner legend truncates to "Lilac = fits deck A w..." (`p2-shift.png`).
   Expected: panel closed until a controller is present (or first-run closed), and the toolbar never truncates its own search placeholder / legends.
   Test: "no text anchor in the browser toolbar is truncated at 1512x945 with the panel in its default state" (compare `Text` ideal vs actual width).

4. **P1 [FS, Japanese] KEY LOCK and the RANGE picker (+/-8/16/50) are missing from both decks at 1440x900** (`p2-ja.png`; English shows them in `p2-1440.png`). Longer labels push them out of `ViewThatFits`, so key lock and tempo range cannot be reached with a mouse. Likewise the stems hint is cut ("...インストに…") and the A/B EQ labels wrap tight.
   Test: run the same anchor-presence check ("`perf.keylock.N` and `perf.range.N` exist") for `--lang ja` at 1512x945 and 1352x878.

5. **P2 [FS, 4 decks] Mixer channel header row is clipped at the top.** In every 4-deck shot the "HI MID" labels and A/B channel letters sit on the zoom-strip hairline with no gap (`fs4-1352x878.png`, `p4-1440.png`); the deck title row on the right drops the second line for long titles ("Hold Me Closer (Purple Disco M..."). Also the C/D mixer in a 4-deck layout lacks the PHONES / CUE MIX controls row that A/B has (by design?) but shows no hint of where they are.
   Test: "mixer panel's first child frame minY >= its panel minY + 4".

6. **P1 (unverified, flaky?) UITest `perform` flow fails: "⌘Z clears it" after setting hot cue 4** while the following redo and "Clear then ⌘Z" steps pass. Either the undo group for pad-set is not registered when the pad is clicked while playing, or the test is racy. Repro: `SUMMIT_UITEST_NOBUILD=1 SUMMIT_BUILD_DIR=.build-qa-perform UITests/run.sh perform`. Needs an owner to re-run; if reproducible it is a real undo bug (the DJ would lose undo of a mis-set cue).

7. **P2 Snapshot params leak persistent state between runs.** `ctl`, `noctl`, `fxopen`, `fxclosed` write `@AppStorage` / UserDefaults (`PerformScreen.appear`), so a snapshot taken after a `ctl` run silently shows the panel open (this happened in this QA: `p2-fx.png`, `p2-stems.png`, `p2-shift.png` have the panel open though not requested). Beyond mis-leading shots, in snapshot mode the app must not write defaults at all.
   Test: unit test "snapshot launch leaves the defaults domain unchanged" (snapshot twice with different params, same output).

8. **P2 Top-level inconsistency: "No sound output" LED is green** (`p2-1440.png`, header shows a green LED beside "No sound output"). A lit green LED for an absent device reads as OK. Expected neutral/amber when there is no device. (Null device in snapshots, but the same text path appears for a real missing device.)
   Test: status LED colour is non-green when `PerfS.deviceName(device) == nil`.

9. **P2 Downloads: ignored items are not visible.** In the delta state the IGNORED header shows an expanded chevron with count 1 but the row is not shown; the section sits flush against the keyboard-hint footer (`dl-delta-1512.png`, `dl-delta-ja.png`). The restore path ("Restore brings them back") is therefore not discoverable; the list doesn't scroll to it. Verify whether a scroll exists; if so add bottom padding and auto-scroll after ignoring.
   Test: after `ignore`, an anchor `dl.row.<id>` (ignored) is within the scroll view's visible rect or the section header shows a collapsed chevron.

10. **P2 Downloads: DIFFERENT VERSION is plain grey text** that reads as a status label rather than a button (`dl-delta-1512.png`); likewise the hide-eye icons are almost invisible (low contrast). Expected: flat button with hover state like OPEN.
    Test: contrast / "all interactive text has a hover affordance" lint.

11. **P2 Downloads: Find sheet and Options popover are large floating card-like panels** (`dl-find-1512.png`: 1270x870 bordered box that is 60% empty and hides the rows being decided; `dl-options-1512.png`). CLAUDE.md forbids card-like panels. The Find sheet has Esc via `.cancelAction` (DLSheets.swift:19, 140), the popover uses SwiftUI popover (closes on Esc/outside); the "How new tracks reach rekordbox" help (`dl-done-1512.png`) takes a third of the sources column as a text wall with only a small x. Expected: Find sheet sized to content (3 rows + footer), rekordbox help one paragraph behind "And rekordbox?" popover.
    Test: "sheet height <= content height + padding".

12. **P2 Downloads: header status area is verbose and "Demo lists" banner is permanent** (mock only). In the empty/not-checked state the sources panel counts (8, 2) are shown but "All lists" has no count (`dl-empty-1512.png`). Minor.

13. **P2 Japanese Downloads: mixed English key names in the hint** ("Return 行の操作 · I 無視 · ⌘A すべて") and untranslated "SOUNDCLOUD / BANDCAMP / BEATPORT" are fine; Perform ja leaves "LIVE", "ON", "MIX CUE A+B", "BPM" untranslated. Low impact.

## Works as expected (looked at screenshots)
- Perform 2 and 4 decks switch keeps loaded tracks; deck B/C/D colours consistent; hot cue pads, loops, beat jump, SLIP/Q/MASTER/STATIC, MEM at 1512, 1800, 1920 (2 decks) and 1440/1512 (4 decks).
- Stems states: "Prepare stems", "separating 42%", VOCAL/DRUM/BASS/INST/ALL buttons; FX unit strip with Echo/Roll, PREPARE STEMS inline with x; Shift match banner and list with "Deck B fits when sped up +5.3%".
- Matches highlighting (green BPM/key), LOAD A/B/C/D column adapts to deck count; player strip "Decks are live: the normal player is paused" (fixes earlier QA #1).
- Downloads mock: delta groups, Open all, Needs you with FIND/OPEN, To buy, Already have with match reasoning, clean-up rows (title/artist/mix name split, playlist chips, SEND SELECTED and SEND 5), done and sent states, Options popover, Find sheet with BEST MATCH and PROBABLY SOMETHING ELSE tags, SoundCloud paste field, Japanese strings fit at 1512x945 without clipping.
- UITest perform flow: drag to deck, drop refusal toast, overview click lands on beat, waveform scrub, HI knob drag/double-click reset, redo, Clear+undo, SYNC tempo match: all passed (16 of 17).

## Not exercised (needs a real or scripted window)
Role-tag LEAD/BLEND/LAYER menus, cmd-click stems, vocal-region toggle (snapshot logs "no vocal regions were produced" for the demo tracks), recording, crossfader/filter dragging, popup Esc behaviour in Perform, SoundCloud Set up and Bandcamp connect sheets, paste-a-link, restore from Ignored, keyboard actions in the clean-up list, notch / menu-bar area (snapshots render inside the window; nothing in Perform or Downloads draws into the top safe area, headers sit below the title bar).
