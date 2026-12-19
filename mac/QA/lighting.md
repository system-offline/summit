# Lighting / Controllers / What's New: UI QA (release 20 code, agent/qa-light)

Method: headless snapshots (`mac/scripts/snap.sh`, params `on`, `sel:`, `sheet:`, `mix:`, `pixels`, `videos`, `vsheet:`, `-light.panelWidth N`,
`SUMMIT_CONTROLLERS_DEMO=midi|link`, `SUMMIT_SNAPSHOT_CHANGELOG=window`) at 1100x700, 1440x900, 2560x1440, en and ja, plus reading the SwiftUI.
Snapshots cannot click, drag, press Esc or open popovers/menus, so interaction items below are marked "by code" or "NOT VERIFIED".
Evidence: ~/Documents/Summit QA/lighting/*.png. The two known bugs (idle CPU, sidebar drag shifting the deck strip) are not re-reported.

## Bugs

1. **P2 (windowed only; see full-screen update). 4-deck layout at 1100x700 clips deck controls.** `--size 1100x700 --param "on,mix:<id>+<id>+<id>+<id>"` (short-4deck-1100.png).
   Expected: every deck's title and transport visible. Actual: toolbar wraps to 3 rows and the deck strip (fixed 150 pt when `short`) is
   squeezed: deck A/B title row touches the toolbar, deck C/D CUE/PLAY/SYNC buttons are cut off at the bottom edge, stage is ~350 px.
   Same wrap happens at 1440 with 4 decks (mix4-1440.png). Test: at each supported window size and deck count, every control's frame lies inside
   its container and containers do not overlap (no clipped child: `child.maxY <= parent.maxY`).
2. **P1. Toolbar height changes with deck count / language, so the whole page jumps.** The deck chips A-D are part of the toolbar row; with C and D
   (4 decks) or in Japanese the `ViewThatFits` falls to the 2-row variant at 1440 (mix4-1440.png, ja-1440.png vs on-1440.png), and the 4-deck
   case even 3 rows. Switching 2<->4 decks moves the stage, tracks and divider by ~30-60 px. Related to the known deck-strip shift: no layout
   anchor is stable. Test: toolbar height is constant (or panel y-origin unchanged) when deck count toggles, and the page's top-of-content
   y does not change when only data changes.
3. **P1. Deck strip re-lays out between Off and On.** on-1440.png vs off-1440.png: with lighting off the Crossfader column shows an extra line
   "Audio off: loading a track starts it" and everything (deck B width, tempo/vol sliders, CROSSFADER x) shifts ~20 px; when on the crossfader's
   "B" end sits at 2445/2464 px, flush to the window edge (no right margin). Test: deck strip child frames are identical for equal window width
   regardless of `lighting.isOn`; right margin >= padding.
4. **P2. Track browser header collapses to "A..." / "..." and the search field to a magnifier at 280-420 px.** At the default 420 px
   the search placeholder reads "Search t"; at 1100 wide or min width the "All tracks" title is truncated to "A..." / "..." (small-1100.png,
   panelmin.png). The title is what says which list you are in. Test: header title is never truncated below 1 full word; search field min
   width >= its placeholder or placeholder shorter.
5. **P2. Track table columns cut off at the right edge with no scroll cue.** At 420 px the TIME column is half visible ("TIM", "3:5"),
   at 1440 4 decks GENRE shows "GEN..." (on-1440.png, mix4-1440.png). Test: last column right edge <= panel width, or horizontal scroller
   present and visible.
6. **P2. Light shows panel: Perception test block squeezes the list.** sel-on.png: the PERCEPTION TEST section is pinned under the list so
   the last visible show row ("Locked Out Of Heaven / Bruno Mars") is sliced mid-text and the list gets ~6 rows at 900 pt. It is also
   a test tool that "takes over from the show until Stop" shown to every DJ with no collapse. Test: list min height >= N rows; the
   section is collapsible (CLAUDE.md: floating/pinned things hideable and remembered).
7. **P2. Stage toolbar Haze control collapses to a static-looking "HAZE · MEDIUM" label** at <=1100 px or when the right panel is
   wide (small-1100.png, panelmax.png). It looks like a title, not a menu. Test: collapsed state keeps the control affordance (chevron/border).
8. **P2. Status line truncates meaning at wide panel:** `Venue...MX 1, 2` (panelmax.png, 60 % panel). Middle truncation drops "MAIN" and
   the wedge/bar counts. Test: status line items have layout priorities, or hide fps/us before the venue name.
9. **P2. Stage with the 60 % panel is cropped:** truss cut at both edges, mostly black (panelmax.png): the stage view does not re-fit
   to the narrower canvas. Test: stage canvas aspect-fit keeps the full truss in frame at any width >= 480.
10. **P2. Videos view still shows deck/lighting controls that don't apply** (A/B chips, Hold, "Without a show", Follow) above the list,
    and it hides the deck strip, so Hold/chips act on nothing visible (videos.png). Also the failed job offers **CANCEL** (should be
    "Dismiss"/"Remove") and shows raw error "Failed: Mux: chunk 40 unreadable". Test: view-specific toolbar contents; failed-job
    action labels.
11. **P2. Pixel bars tab: snapshot shows TRACKS highlighted while the pixels panel is displayed** (pixels.png). Probably snapshot-only
    (`snapshotSide` overrides `side`), but it means the snapshot path can't prove the Segmented selection matches the content. Test: assert
    selected segment == shown panel.
12. **P2. Timeline hint "Drag here to add a build · right-click › Add Build Here" runs under the playhead and is clipped by it**
    (sel-on, small-1100) and is permanent text inside an empty lane; at ja width it overlaps ("ここ|に"). Test: lane hint hidden when
    the playhead intersects, or placed left with truncation.
13. **P2. Japanese gaps.** ja-1440.png / sheet-ja.png: deck buttons "SYNC", venue name "MAIN" and stage label "MAIN 15 台", "Control One なし"
    mix English proper noun with ja (acceptable for brand), but "SYNC" button and lane/sheet text "BPM" are untranslated while "STATIC" is
    "固定". Also Generate sheet in ja titles "再生成" while the same track in en (before show load) says "Light show for" with no
    New variation button, i.e. the sheet state depends on a load race in the snapshot path. Test: string-table check that every `L(...)`
    has `ja`, plus a ja snapshot diff for English-only words.
14. **P2. Controllers: tab switch (MIDI CONTROLLERS | PRO DJ LINK) is indented ~85 px from the content's left edge** and doesn't align with
    the left rail or Pro DJ Link body (ctrl.png, ctrl-link.png). Test: left edge of the segmented control == content padding.
15. **P2. Controllers (MIDI): "Press a control to see what it does" monitor clips its last row** ("D1 01 01..." half cut) and the hint line
    "Click a cell, then move a control to assign it. Esc cancels. x removes a control. Changes are saved as you..." is truncated exactly where
    it says what happens, next to the learn prompt (ctrl-midi.png). Raw action id `toggle_play` is shown to users ("Play A · toggle_play").
    Test: monitor height fits N whole rows; instruction text not truncated at 1440.
16. **P2. Controllers empty state repeats the same sentence in the Detected list and in the detail pane** (ctrl.png). Also the left list shows
    "Yours / Built in" captions as low-contrast body text, not headings.
17. **P2. Controllers: policy check.** "From rekordbox" lists maps read from `/Applications/rekordbox 7/rekordbox.app/.../MidiMappings`
    (`perform/engine/src/controller/rekordbox.rs`). That is the app bundle, not its library/database, but CLAUDE.md says no code may open
    "rekordbox's own files"; needs the owner's call.
18. **P2. Divider: double-click resets to 420 but at narrow widths the effective default is 300** (`LightScreen.swift`: `narrow && panelWidth == 420 ? 300`),
    so a narrow user can never keep 420, and "reset" appears to do nothing. Also `onHover` pushes/pops `NSCursor` unbalanced when the view
    re-lays out mid-drag (cursor can stick). By code. Test: reset == the displayed default; hover enter/leave counts balanced.
19. **P2. Generate sheet, Esc/default buttons exist (`.cancelAction`/`.defaultAction`) but could not be exercised here; the sheet is ~1350 px
    tall at 1440x900 (fills the window) so footer relies on inner scroll** (sheet.png, sheet-1100.png where it works). NOT VERIFIED: Esc, click-outside.

## Full-screen update (primary targets: 1512x945 / 1512x982 14" MBP, 1352x878, 1800x1169, 1920x1080, 2560x1440)

IMPORTANT LIMIT: the snapshot window is clamped to the host display's visible area (here 1512x869 pt). Every "--size" larger than that
rendered at 1512x869 (check the PNG pixel size: 3024x1738). So the earlier 1440x900, 1800x1169, 1920x1080 and 2560x1440 shots are NOT those sizes.
Truly rendered full-screen-class sizes: 1512x869 (a worst case: 76-113 pt shorter than the real 945/982) and 1352x869. Larger external sizes
are UNTESTED; remove "2560x1440 renders without overlap" from the list below. Evidence: ~/Documents/Summit QA/lighting/fs/.
Bug 0 (test infra, P2): snapshot/UITest windows can't exceed the display; add an offscreen host that ignores `constrainFrameRect` so layout
tests can run at 1920x1080 / 2560x1440 / 1512x982.

Results at the clamped full-screen sizes:
- 1512 (2 and 4 decks, on and off, en): toolbar fits in ONE row even with 4 deck chips; no clipping or overlap; deck strip, stage, timeline, panel and status line all fit. 4-deck stage is ~485 pt tall at 869 (fine at 982).
- 1352 (the "more space"-less scaling): with 4 decks the toolbar wraps to 2 rows (en and ja), everything below moves ~32 pt; nothing clipped. So bug 2 is real at 1352 only; at 1512 the layout does not jump with deck count (toolbar row stays at one line), but the Master slider/Follow/chips positions shift horizontally between 2 and 4 decks and between Off and On (slider ends x=1545 vs 1475 at 1512).
- Bug 1 (4-deck clipping) happens only at 1100x700 windowed: now SECONDARY (P2).
- Bug 3 (crossfader column re-layout Off<->On, "B" 5 px from window edge): reproduced at 1512, still P1 for full screen since lighting Off<->On is the main toggle.
- Bugs 4 and 5 (search placeholder "Search t", header "All tracks" ok but table cut off at "TIM"/"GEN...") are DEFAULT-STATE issues at 1512 full screen: with the stock 420 pt panel the TIME column is half visible in 2-deck view and GENRE in 4-deck view. Promote to P1 for full screen. Test: at 1512 default panel width, last column fully visible.
- Bug 6, 7, 8, 12 reproduce unchanged at 1512 (see above); haze label collapse (7) does NOT occur at 1512 (full Off/Light/Medium/Thick control shown).
- Japanese at 1352 4 decks: layout intact, but "SYNC" button label and "MAIN" stay Latin (bug 13).
- Notch / menu bar: NOT VERIFIED (snapshots have no full-screen/safe-area). In full screen the top bar (back/forward, title, "1 to analyze", search, filter icon) sits at y=0..75 inside the title-bar band; if the window is full screen on a notched display and uses `fullSizeContentView`, check that the title row is below the notch/menu-bar safe area (the top 32 pt). Test: assert `window.contentLayoutRect.minY` is respected by the top bar in a full-screen UITest, and that the traffic-light region (top-left 80x30) is empty or hidden in full screen (in snapshots the left sidebar logo row sits right under the traffic lights).
- Controllers at 1512 and 1352 (ctrl-1512.png, ctrl-midi-1352.png): same findings as 14-16.

## Works as expected (checked in snapshots)
- Off/Low/High switch renders, status text ("Off - costs nothing", "High - the full show"), Stage/Videos switch.
- Off state: demo preview with clear "Turn lighting on" call to action and empty-state teaching text; Scheme control visibly disabled.
- Blackout/Build/House/Freeze/Set clock/Scheme/Master/Follow/deck chips/Hold present and aligned in the 1-row variant at 1440x900 (2 decks).
- 4-deck strip: role tags LEAD/BLEND/LAYER/off, deck colors, chips A-D with role dots, crossfader; long titles truncated with ellipsis, no overlap.
- Stage views Front/Top/DJ/Side/Plan and Haze Off/Light/Medium/Thick present; Show panel lanes (Sections/Builds/Wedges/Bars), Why line, Regenerate...
- Right browser: Tracks (columns, A/B(/C/D) load buttons, shows icon), Light shows (counts, import, realign banner, filters), Pixel bars (bars mode, fire-on-rig, within-a-bar list, preview labelled "not sent to the lights").
- Generate sheet content, Motion row (Auto/Off, Sweeps/Waves/Bounce, single moves), Pixel effects, Reset/Cancel/New variation/Generate; ja translation complete in the sheet.
- Show video sheet and Videos list (thumbnails, sizes, failed job with Try again).
- Controllers: MIDI tab with learn table, Pro DJ Link simulated devices/players (passive text states it never sends); What's New window (Release 20 notes, filter, newest first).

## Automated-test gaps (suggested invariants)
Snapshot-based layout test over {1100x700, 1440x900, 2560x1440} x {2,4 decks} x {on,off} x {en,ja} x {panel 280, 420, 60 %}:
no child frame outside parent, no sibling overlap, page header/toolbar/deck-strip origins invariant to unrelated state, and the
same-origin check for the deck strip when the right panel width changes (the user-reported sidebar bug). Needs a hook that dumps
frames (UITest/UIAnchor already exists) rather than pixels.
