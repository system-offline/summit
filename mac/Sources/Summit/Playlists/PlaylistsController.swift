import AppKit
import SummitKit
import SummitUI
import SwiftUI

// [akplaylists] The Playlists screen in AppKit, registered with the shell (`ShellScreens.register(.playlists)`): no
// SwiftUI above the tree list or the track table, so a scroll step, a hover or a selection never becomes a window-wide
// SwiftUI transaction. Model reads go through `ShellObservation` (Observation → AppKit); the frames are computed by
// hand in `layout()` (no Auto Layout, no GeometryReader / ViewThatFits). Same look as the SwiftUI screen it replaces
// (PlaylistsScreen / PlaylistTree / PlaylistDetail, kept for snapshots): tree pane (resizable 240–560) | detail.
// Low-frequency editors stay SwiftUI in hosting views of their own beside the hot views (never above them): the smart
// rule editor, the "Songs that fit" drawer and the tag panel.

@MainActor final class PlaylistsViewController: NSViewController, ShellScreenController {
    private let app: AppModel
    private let router: Router
    init(app: AppModel, router: Router) {
        self.app = app
        self.router = router
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { fatalError() }
    override func loadView() { view = PlaylistsRootView(app: app, router: router, owner: self) }
    private var root: PlaylistsRootView? { view as? PlaylistsRootView }
    func shellScreenDidShow() { root?.setActive(true) }
    func shellScreenDidHide() { root?.setActive(false) }
}

/// Remembered UI prefs of the screen: in `FastPrefs` (a write to `.standard` re-evaluates every @AppStorage view).
/// The old `.standard` values are adopted once.
@MainActor enum PLPrefs {
    static let treeKey = "summit.pl.tree"
    static var treeWidth: Double {
        get {
            if let v = FastPrefs.store.object(forKey: treeKey) as? Double { return v }
            return UserDefaults.standard.object(forKey: treeKey) as? Double ?? 280
        }
        set { FastPrefs.store.set(newValue, forKey: treeKey) }
    }
    static func shownTree(_ w: Double) -> CGFloat { CGFloat(min(max(w, 240), 560)) }
}

// MARK: - prewarm

/// Grows a `PlaylistsRootView`'s lists a step at a time: on the display link of a view on screen (right after a vsync,
/// skipped when the frame is due within 4 ms), with a timer fallback for windows without a display link (UI QA).
@MainActor final class PLGrower: NSObject {
    static let step: CGFloat = 28
    /// UI QA: steps run and the slowest (ms).
    static var steps = 0
    static var worstStepMs = 0.0
    static var decksPlaying: Bool {
        let m = PerformModel.shared
        return (0..<PerformModel.maxDecks).contains { m.decks[$0].playing }
    }
    weak var root: PlaylistsRootView?
    var offscreen: Bool
    private var link: CADisplayLink?
    private var timer: Timer?
    private var lastLink = 0.0

    private var stopped = false
    init(root: PlaylistsRootView, clock: NSView, offscreen: Bool) {
        self.root = root
        self.offscreen = offscreen
        super.init()
        // [int] The one scheduler paces the steps (one per run-loop turn, none when a frame is due within 4 ms). Where it's
        // off (UI QA without prewarm), a visit that grows on screen still finishes: own display link + timer.
        // [swlib] Only while off screen. On screen its steps waited behind every queued warm-up and for 0.5 s after each
        // input, the click that opened the screen included: the lists stayed empty. There it runs on every frame.
        if offscreen, Prewarm.enabled {
            Prewarm.idle(offscreen ? "playlists grow (off screen)" : "playlists grow") { [weak self] in
                guard let self, !self.stopped else { return false }
                self.step()
                return !self.stopped
            }
            return
        }
        if clock.window != nil {
            let l = clock.displayLink(target: self, selector: #selector(tick(_:)))
            l.add(to: .main, forMode: .common)
            link = l
            RuntimeWatchdog.shared.noteDisplayLinkActive("playlists", active: true, id: UInt(bitPattern: ObjectIdentifier(self)))
        }
        let t = Timer(timeInterval: 1.0 / 120, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.fallback() } }
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }
    func stop() {
        stopped = true
        link?.invalidate(); link = nil
        timer?.invalidate(); timer = nil
        RuntimeWatchdog.shared.noteDisplayLinkActive("playlists", active: false, id: UInt(bitPattern: ObjectIdentifier(self)))
    }

    @objc private func tick(_ l: CADisplayLink) {
        lastLink = CACurrentMediaTime()
        RuntimeWatchdog.shared.noteDisplayLinkFrame("playlists", id: UInt(bitPattern: ObjectIdentifier(self)), now: lastLink)
        guard l.targetTimestamp - lastLink > 0.004 else { return }   // a frame is nearly due: yield
        step()
    }
    /// No display link tick for a while (hidden / invisible windows): step on the timer.
    private func fallback() { if CACurrentMediaTime() - lastLink > 0.03 { step() } }

    private func step() {
        guard let root else { stop(); return }
        let t0 = CACurrentMediaTime()
        // Several steps while they are cheap (rows reused / already made), stopping after 2 ms.
        var done = root.growStep()
        // [margins] Another only when it fits too: one more like the slowest so far still under 2 ms (it was "while
        // under 2 ms", 3.5 ms steps).
        var one = CACurrentMediaTime() - t0
        while !done {
            let t = CACurrentMediaTime()
            guard t - t0 + one < (offscreen ? 0.002 : 0.004) else { break }
            done = root.growStep()
            one = max(one, CACurrentMediaTime() - t)
        }
        let ms = (CACurrentMediaTime() - t0) * 1000
        Self.steps += 1; Self.worstStepMs = max(Self.worstStepMs, ms)
        if PlaylistsRootView.trace { print(String(format: "[pl] grow step %d %.1f ms%@", Self.steps, ms, offscreen ? " (off screen)" : "")) }
        if done {
            stop(); root.grower = nil
        }
    }
}


// MARK: - root

@MainActor final class PlaylistsRootView: NSView {
    /// [r33] Hidden (veiled): no clicks. AppKit offers one the shown screen didn't take to the views behind it, one by one.
    override func hitTest(_ point: NSPoint) -> NSView? { NSView.isVeiled(self) ? nil : super.hitTest(point) }
    let app: AppModel
    let router: Router
    weak var owner: NSViewController?
    var store: PlaylistStore { app.playlists }
    var library: LibraryStore { app.library }
    var ui: PlaylistsUI { PlaylistsUI.shared }
    var smart: SmartEditorModel { SmartEditorModel.shared }

    // Tree pane
    let treePane = PLFlippedView()
    let treeTitle = PLText.label(L("playlists"), 10.5, color: NSTokens.muted, tracking: 1.8)
    let newButton = PLButton(icon: "plus", size: 13)
    let smartButton = PLButton(icon: "line.3.horizontal.decrease.circle", size: 13)
    let folderButton = PLButton(title: PLS.folderButton, icon: "folder.badge.plus", kind: .ghost)
    let treeTopLine = ShellLine()
    let treeBottomLine = ShellLine()
    let exportButton = PLButton(title: L("exp.open", en: "CDJ / rekordbox"), icon: "externaldrive.badge.plus", kind: .ghost, label: false)
    /// [onebar] Beat grids from rekordbox's collection export (GridEditor/RekordboxGrids.swift).
    let gridsButton = PLButton(title: RBGridS.openShort, icon: "square.and.arrow.down", kind: .ghost, label: false)
    let treeCoordinator = PLTreeCoordinator()
    var treeScroll: NSScrollView!
    let divider = PLDividerView()
    var liveTree: Double?

    // Detail
    /// The right pane, made on first use: a screen built ahead (`ShellScreens.ahead`) makes it in an idle step of its
    /// own after the build step, which then only holds the tree pane.
    private(set) var detailView: PLDetailView?
    var detail: PLDetailView {
        if let d = detailView { return d }
        let t0 = CACurrentMediaTime()
        let d = PLDetailView(app: app, router: router)
        d.root = self
        detailView = d
        addSubview(d)
        needsLayout = true
        if Self.trace { print(String(format: "[pl] detail view made %.1f ms", (CACurrentMediaTime() - t0) * 1000)) }
        return d
    }
    /// Bumped by each model change while hidden: an idle fill that saw one leaves `dirty` set (the show refreshes).
    private var hiddenChanges = 0
    /// Set while the first fill runs in idle steps: the detail's layout leaves the tag panel and drawer to their steps.
    private(set) var filling = false
    /// Built ahead: the tree pane's layout waits for the first idle step (the build step only makes the views).
    private var holdTree = false

    private var observation: ShellObservation?
    private var playingObservation: ShellObservation?
    private var routeObservation: ShellObservation?
    /// [swlib] Tags and likes a smart playlist's rules may read: the one shown follows them (it used to wait until it
    /// was selected again).
    private var rulesObservation: ShellObservation?
    private var rulesTask: Task<Void, Never>?
    private func rulesInputsChanged() {
        if active, detailView?.tagFilter.isActive == true { detailView?.applyTagFilter() }
        guard active, detailView?.isSmart == true else { return }
        rulesTask?.cancel()
        rulesTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .milliseconds(300))   // a burst of tags: once
            guard let self, !Task.isCancelled else { return }
            await self.app.tags.settle()   // the core has them
            guard !Task.isCancelled else { return }
            await self.store.refreshSmart()
        }
    }
    private var defaultsToken: NSObjectProtocol?
    private let practiceNotes = NoteObservers()
    private(set) var active = false
    /// [r31] Changed on another screen (Library's tag panel): follows at idle, not in the frame that opened that panel.
    private var prefsStale = false
    private func prefsChanged() {
        guard Prewarm.enabled, !active else { detailView?.defaultsChanged(); return }
        guard !prefsStale, detailView?.prefsDiffer == true else { return }
        prefsStale = true
        Prewarm.idle("playlists tag panel follows") { [weak self] in self?.followPrefs(); return false }
    }
    private func followPrefs() {
        guard prefsStale else { return }
        prefsStale = false
        detailView?.defaultsChanged()
        if !active { layoutSubtreeIfNeeded() }
    }
    /// While set, the lists (tree, track table) are shown down to this y only: they grow a step at a time (`PLGrower`)
    /// instead of making every visible row on one frame. Nil = full.
    var growLimit: CGFloat?
    /// The list's frame at full height (from the last layout).
    private var treeListFrame: NSRect?
    var grower: PLGrower?
    func startGrowing(clock: NSView, offscreen: Bool) {
        grower?.stop()
        grower = PLGrower(root: self, clock: clock, offscreen: offscreen)
    }
    /// One step down; true when the lists are full height.
    func growStep() -> Bool {
        guard let g = growLimit else { return true }
        let n = g + PLGrower.step
        growLimit = n >= bounds.height ? nil : n
        if !needsLayout, let d = detailView, !d.needsLayout, let tree = treeListFrame {
            // [swlib] Only the two lists' heights: laying the whole screen out again for every row cost more than the row.
            func grow(_ s: NSScrollView, _ full: NSRect) {
                let h = min(full.height, max(0, n - full.minY))
                guard h > s.frame.height else { return }
                s.setFrameSize(NSSize(width: s.frame.width, height: growLimit == nil ? full.height : h))
                s.layoutSubtreeIfNeeded()
            }
            grow(treeScroll, tree)
            if d.mode == .playlist, let s = d.tableBox?.view as? NSScrollView, let f = d.tableFrame { grow(s, f) }
            return growLimit == nil
        }
        needsLayout = true
        detail.needsLayout = true   // its frame doesn't change, so it wouldn't lay out (the table's height is capped)
        layoutSubtreeIfNeeded()
        return growLimit == nil
    }
    private var moveT0 = 0.0
    private var treeShownOnce = false
    override func viewWillMove(toWindow newWindow: NSWindow?) {
        super.viewWillMove(toWindow: newWindow)
        if Self.trace { moveT0 = CACurrentMediaTime(); print("[pl] will move to window, scale \(window?.backingScaleFactor ?? 0) -> \(newWindow?.backingScaleFactor ?? 0), appearance \(window?.effectiveAppearance.name.rawValue ?? "-") -> \(newWindow?.effectiveAppearance.name.rawValue ?? "-")") }
    }
    override func viewDidMoveToWindow() {
        if Self.trace { print(String(format: "[pl] moved to window %.1f ms", (CACurrentMediaTime() - moveT0) * 1000)) }
        super.viewDidMoveToWindow()
        // Moved on screen (taken from the prewarm, or built on a first visit) while still growing: grow per frame here.
        // Built ahead, hidden under the shown screen (`ShellScreens.ahead`): its content is filled now and the lists grow
        // in idle steps, so the first visit only shows it.
        if window != nil, treeShownOnce == false {
            treeShownOnce = true
            if Prewarm.enabled, isHiddenOrVeiled || !active {
                // Built ahead: filled in short idle steps (the tree, then the detail), not in the build step. A visit
                // before they ran refreshes on show (`dirty` is still set).
                // Each step at most ~4 ms, laid out in the step (not in the next frame's layout pass): the tree, the
                // detail view, its header, the tag panel, the track table, the rest of the body, the Build drawer (made,
                // then shown). A visit before they all ran refreshes on show (`dirty` is still set).
                let changes = hiddenChanges
                holdTree = true
                let steps: [(String, (PlaylistsRootView) -> Void)] = [
                    ("playlists tree", { r in r.holdTree = false; r.needsLayout = true; r.refreshTree() }),
                    ("playlists tree layout", { _ in }),   // [r31] filled, then laid out (4-5.7 ms in one)
                    ("playlists detail view", { _ = $0.detail }),
                    ("playlists detail layout", { _ in }),   // [swshell] made, then laid out: 4 ms and more in one
                    ("playlists header", { r in r.filling = true; r.detail.showHeader(r.lastSel.flatMap(r.shown), noPlaylists: r.noPlaylists) }),
                    ("playlists header layout", { _ in }),
                    ("playlists tag panel", { $0.detail.makeTagPanel(); $0.detail.needsLayout = true }),
                    ("playlists table", { $0.detail.configureTable() }),
                    ("playlists rest", { $0.detail.configureRest() }),
                    ("playlists selection bar", { let b = $0.detail.selectionBar; for x in [b.add, b.remove, b.clear] { x.warm() } }),
                    ("playlists drawer view", { r in
                        if let s = r.detail.shown, s.editable, r.detail.ui.buildOpen, s.summit != nil { r.detail.makeDrawer() }
                    }),
                    ("playlists drawer", { r in
                        r.filling = false
                        r.detail.configureBuild()
                        r.detail.needsLayout = true
                        if r.hiddenChanges == changes { r.dirty = false }   // else the show refreshes
                    }),
                ]
                func run(_ i: Int) {
                    guard i < steps.count else { return }
                    Prewarm.next(steps[i].0) { [weak self] in
                        guard let self, self.dirty, !self.active else { return }
                        let t0 = CACurrentMediaTime()
                        steps[i].1(self)
                        if !(i + 1 < steps.count && steps[i + 1].0.hasSuffix(" layout")) { self.layoutSubtreeIfNeeded() }
                        if Self.trace { print(String(format: "[pl] step %@ %.1f ms", steps[i].0, (CACurrentMediaTime() - t0) * 1000)) }
                        run(i + 1)
                    }
                }
                run(0)
            } else {
                refresh()
            }
        }
        if growLimit != nil, window != nil { startGrowing(clock: self, offscreen: !active || isHiddenOrVeiled) }
    }
    private var dirty = true
    private var lastParam: String??
    private var lastSel: String?
    private var treeShown = false

    init(app: AppModel, router: Router, owner: NSViewController) {
        self.app = app
        self.router = router
        self.owner = owner
        let tInit = CACurrentMediaTime()
        super.init(frame: NSRect(x: 0, y: 0, width: 1200, height: 800))
        defer { if Self.trace { print(String(format: "[pl] init %.1f ms", (CACurrentMediaTime() - tInit) * 1000)) } }
        wantsLayer = true
        layer?.backgroundColor = NSTokens.bg.cgColor
        growLimit = PLGrower.step   // the lists grow in (see `growLimit`), on screen or in the prewarm

        treePane.wantsLayer = true
        treePane.layer?.backgroundColor = NSTokens.panel.cgColor
        addSubview(treePane)
        for v in [treeTitle, newButton, smartButton, folderButton, treeTopLine, treeBottomLine, exportButton, gridsButton] as [NSView] { treePane.addSubview(v) }
        newButton.toolTip = PLS.newPlaylistTip
        newButton.setAccessibilityLabel(PLS.newPlaylistTip)
        newButton.handler = { [weak self] in guard let self else { return }; Task { await PlaylistActions.newPlaylist(self.app) } }
        smartButton.toolTip = SmartS.smartTip
        smartButton.setAccessibilityLabel(SmartS.smartTip)
        smartButton.handler = { [weak self] in guard let self else { return }; Task { await PlaylistActions.newSmart(self.app) } }
        smartButton.uiAnchor("pl.newSmart")
        folderButton.toolTip = PLS.newFolderTip
        folderButton.handler = { [weak self] in guard let self else { return }; Task { await PlaylistActions.newFolder(self.app) } }
        exportButton.toolTip = L("exp.openTip", en: "Put playlists on a USB stick for CDJ / XDJ players, or save a rekordbox XML")
        exportButton.handler = { [weak self] in self?.openExport() }
        gridsButton.toolTip = RBGridS.openHelp
        gridsButton.handler = { [weak self] in self?.openGrids() }

        // Empty until the first refresh (which loads it once, centred on the selection).
        treeScroll = PlaylistTreeList.makeScroll(treeCoordinator, PlaylistTreeList(rows: [], rbRows: [], selected: nil, select: { _ in }, model: app,
                                                                                    renaming: nil, dragging: nil, stamp: 0, showFolderHint: false))
        treePane.addSubview(treeScroll)

        divider.width = { [weak self] in self?.liveTree ?? PLPrefs.treeWidth }
        divider.range = 240...560
        divider.defaultWidth = 280
        divider.setLive = { [weak self] w in self?.liveTree = w; self?.needsLayout = true }
        divider.commit = { [weak self] w in self?.liveTree = nil; PLPrefs.treeWidth = w; self?.needsLayout = true }
        divider.setAccessibilityLabel(L("playlists"))
        addSubview(divider)

        observation = ShellObservation(read: { [weak self] in self?.readModel() }, apply: { [weak self] in self?.modelChanged() })
        // The route apart: a switch to another screen and back doesn't make this screen refresh (only a new param does).
        routeObservation = ShellObservation(read: { [weak self] in _ = self?.router.screen; _ = self?.router.route },
                                            apply: { [weak self] in self?.routeChanged() })
        rulesObservation = ShellObservation(read: { [weak self] in _ = self?.app.tags.revision; _ = self?.library.liked },
                                            apply: { [weak self] in self?.rulesInputsChanged() })
        playingObservation = ShellObservation(read: { [weak self] in _ = self?.app.player.currentID },
                                              apply: { [weak self] in self?.detailView?.playingChanged() })
        // The tag panel's open / width (@AppStorage elsewhere: ⌥⌘T, the Library) and the table's Tags column.
        defaultsToken = NotificationCenter.default.addObserver(forName: UserDefaults.didChangeNotification, object: nil, queue: nil) { [weak self] _ in
            // A store saving off the main thread posts there: hop (aklower's FX strip trapped on that).
            if Thread.isMainThread { MainActor.assumeIsolated { self?.prefsChanged() } }
            else { ShellRunLoop.next { self?.prefsChanged() } }
        }
        practiceNotes.on(PracticeMode.changedNotification, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                if self.active { self.detailView?.practiceModeChanged() }
                else { self.dirty = true }
            }
        }
    }
    required init?(coder: NSCoder) { fatalError() }
    deinit { if let defaultsToken { NotificationCenter.default.removeObserver(defaultsToken) } }
    override var isFlipped: Bool { true }

    // MARK: model → view

    /// Everything the screen shows (registers the observation; no AppKit work here).
    private func readModel() {
        _ = store.playlists; _ = store.folders; _ = store.rbPlaylists
        _ = ui.closed; _ = ui.closedRB; _ = ui.renaming; _ = ui.headerRename; _ = ui.dragging; _ = ui.rekordbox; _ = ui.buildOpen
        _ = library.tracks; _ = library.rekordbox
        _ = smart.playlistID; _ = smart.preview
        _ = app.syncAvailable
    }

    private func modelChanged() {
        guard active else { dirty = true; hiddenChanges += 1; return }
        refresh()
    }

    /// The route moved: on this screen, a new param refreshes; elsewhere nothing (the param is checked on show).
    private func routeChanged() {
        guard active, router.screen == .playlists else { return }
        if lastParam == nil || lastParam! != router.route.param { refresh() }
    }

    func setActive(_ on: Bool) {
        active = on
        if on { followPrefs() }
        if on { filling = false; if holdTree { holdTree = false; needsLayout = true } }
        if on, Self.trace { print("[pl] views at show " + Self.viewCount(self)) }
        // A revisit with nothing changed while hidden (same model, same param) does no work: no refresh, no layout.
        guard on else { return }
        let p = router.screen == .playlists ? router.route.param : PlaylistsScreen.lastParam
        if dirty || lastParam == nil || lastParam! != p { refresh() }
        // Shown before the idle steps had filled the lists: the rest on screen, frame by frame.
        if growLimit != nil, window != nil, grower?.offscreen != false { startGrowing(clock: self, offscreen: false) }
    }

    /// UI QA / trace: views in the screen, total and by area (what a show lays out).
    static func viewCount(_ root: NSView) -> String {
        func n(_ v: NSView) -> Int { 1 + v.subviews.reduce(0) { $0 + n($1) } }
        var parts: [String] = []
        if let r = root as? PlaylistsRootView {
            parts.append("tree \(n(r.treePane))")
            guard let d = r.detailView else { return "\(n(root)): " + parts.joined(separator: ", ") }
            parts.append("header \(n(d.header))")
            if let t = d.tableBox?.view { parts.append("table \(n(t))") }
            for (name, v) in [("smart", d.smartHost as NSView?), ("drawer", d.buildHost), ("tag", d.tagHost), ("empty", d.emptyView), ("drop", d.dropView), ("selbar", d.selectionBar)] {
                if let v { parts.append("\(name) \(n(v))") }
            }
        }
        return "\(n(root)): " + parts.joined(separator: ", ")
    }

    /// The route's playlist param, remembered while another screen shows.
    var param: String? {
        let p = router.screen == .playlists ? router.route.param : PlaylistsScreen.lastParam
        PlaylistsScreen.lastParam = p
        return p
    }

    /// UI QA / diagnostics (`SUMMIT_PL_TRACE=1`): ms per refresh step.
    static let trace = ProcessInfo.processInfo.environment["SUMMIT_PL_TRACE"] != nil
    static func ms(_ t0: CFAbsoluteTime) -> String { String(format: "%.1f", (CFAbsoluteTimeGetCurrent() - t0) * 1000) }

    /// The tree part of `refresh` alone (the first fill of a screen built ahead, one idle step).
    func refreshTree() {
        let p = param
        if lastParam == nil || lastParam! != p { lastParam = .some(p); consumeParam(p) }
        let sel = resolvedSelection(p)
        if sel != lastSel { lastSel = sel; if let sel { PlaylistsUI.savedSelection = sel } }
        let firstTree = !treeShown
        treeShown = true
        treeCoordinator.update(treeValue(selected: sel), first: firstTree)
    }

    private var noPlaylists: Bool { store.playlists.isEmpty && store.rbPlaylists.isEmpty }

    func refresh() {
        dirty = false
        let t0 = CFAbsoluteTimeGetCurrent()
        defer { if Self.trace { print("[pl] refresh \(Self.ms(t0)) ms") } }
        let p = param
        if lastParam == nil || lastParam! != p { lastParam = .some(p); consumeParam(p) }
        let sel = resolvedSelection(p)
        if sel != lastSel { lastSel = sel; if let sel { PlaylistsUI.savedSelection = sel } }
        let firstTree = !treeShown
        treeShown = true
        treeCoordinator.update(treeValue(selected: sel), first: firstTree)
        if Self.trace { print("[pl]  tree \(Self.ms(t0)) ms") }
        detail.show(sel.flatMap(shown), noPlaylists: noPlaylists)
        if Self.trace { print("[pl]  detail \(Self.ms(t0)) ms") }
        needsLayout = true
    }

    func treeValue(selected: String?) -> PlaylistTreeList {
        let mirroring = ui.rekordbox?.mirrorState != nil
        let rows = PlaylistLogic.outline(playlists: store.playlists, folders: store.folders, closed: ui.closed)
        let rbRows = mirroring ? [] : PlaylistLogic.rbOutline(store.rbPlaylists, closed: ui.closedRB)
        return PlaylistTreeList(rows: rows, rbRows: rbRows, selected: selected, select: { [weak self] in self?.select($0) }, model: app,
                                renaming: ui.renaming, dragging: ui.dragging, stamp: stamp, showFolderHint: !store.folders.isEmpty)
    }

    /// What the rows show besides the outline (names, counts, first tracks, mirror marks): a change redraws them.
    var stamp: Int {
        var h = Hasher()
        for p in store.playlists { h.combine(p.id); h.combine(p.name); h.combine(p.ids.count); h.combine(p.ids.first); h.combine(p.kind); h.combine(p.folder) }
        for f in store.folders { h.combine(f) }
        for r in store.rbPlaylists { h.combine(r.id); h.combine(r.ids.count); h.combine(r.total) }
        h.combine(ui.mirrorState(library)?.root)
        return h.finalize()
    }

    /// The route's id if it names something that exists, else the last one shown, else the first playlist.
    func resolvedSelection(_ param: String?) -> String? {
        func valid(_ s: String?) -> String? {
            guard let s else { return nil }
            if let id = Int(s) { let l = store.live(id); return store.playlist(l) != nil ? String(l) : nil }   // [swlib] deleted, then undone
            if s.hasPrefix("rb:") { return store.rbPlaylists.contains { $0.id == s } ? s : nil }
            return nil
        }
        if let s = valid(param) { return s }
        if let s = valid(PlaylistsUI.savedSelection) { return s }
        let first = PlaylistLogic.outline(playlists: store.playlists, folders: store.folders, closed: [])
            .first { if case .playlist = $0 { return true } else { return false } }
        if case .playlist(let id, _)? = first { return String(id) }
        return nil
    }

    func shown(_ key: String) -> ShownPlaylist? {
        if let id = Int(key), let p = store.playlist(id) {
            return ShownPlaylist(key: key, name: p.name, ids: p.ids, summit: p, rb: nil,
                                 mirror: PlaylistLogic.mirror(of: p, rb: store.rbPlaylists))
        }
        if let rb = store.rbPlaylists.first(where: { $0.id == key }) {
            return ShownPlaylist(key: key, name: rb.name, ids: rb.ids, summit: nil, rb: rb, mirror: nil)
        }
        return nil
    }

    /// Selecting another playlist is a navigation step (Back returns to the previous one).
    func select(_ key: String) {
        guard key != resolvedSelection(param) || router.route.param != key else { return }
        if router.route.param == nil { router.replaceParam(key) } else { router.go(.playlists, key) }
    }

    /// Open a playlist's folders when it's shown from elsewhere; "folder:<id>" starts renaming a new folder.
    func consumeParam(_ param: String?) {
        guard router.screen == .playlists, let p = param else { return }
        if p.hasPrefix("folder:"), let id = Int(p.dropFirst(7)) {
            ui.open(PlaylistLogic.ancestors(of: store.folder(id)?.parent, folders: store.folders))
            ui.renaming = .folder(id)
            router.replaceParam(PlaylistsUI.savedSelection)
        } else if let id = Int(p), let pl = store.playlist(id) {
            ui.open(PlaylistLogic.ancestors(of: pl.folder, folders: store.folders))
        } else if p.hasPrefix("rb:"), let rb = store.rbPlaylists.first(where: { $0.id == p }) {
            var key = "rb", keys = ["rb"]
            for f in rb.folders { key += "/" + f; keys.append(key) }
            ui.closedRB.subtract(keys)
        }
    }

    func openExport() {
        guard let owner else { return }
        var hc: NSViewController?
        let sheet = ExpSheet(core: app.core.core) { [weak owner] in if let owner, let hc { owner.dismiss(hc) } }
            .modifier(ShellEnvironment(model: app, router: router))
        let c = NSHostingController(rootView: AnyView(sheet))
        hc = c
        owner.presentAsSheet(c)
    }

    /// [onebar] "Beat grids": the preview of what rekordbox's collection export would change.
    func openGrids() {
        guard let owner, let core = app.core.core else { return }
        var hc: NSViewController?
        let sheet = RBGridSheet(model: RBGridModel(core: core), checks: { Beat1Window.shared.open(core: core) }) { [weak owner] _ in
            if let owner, let hc { owner.dismiss(hc) }
        }
        let c = NSHostingController(rootView: AnyView(sheet))
        hc = c
        owner.presentAsSheet(c)
    }

    // MARK: layout

    override func layout() {
        let t0 = CFAbsoluteTimeGetCurrent()
        defer { if Self.trace { print("[pl] layout \(Self.ms(t0)) ms") } }
        super.layout()
        let b = bounds
        let tw = PLPrefs.shownTree(liveTree ?? PLPrefs.treeWidth)
        treePane.frame = NSRect(x: 0, y: 0, width: tw, height: b.height)
        divider.frame = NSRect(x: tw - 3, y: 0, width: 7, height: b.height)
        detailView?.frame = NSRect(x: tw + 1, y: 0, width: max(0, b.width - tw - 1), height: b.height)
        if !holdTree { layoutTree(tw, b.height) }
    }

    private func layoutTree(_ w: CGFloat, _ h: CGFloat) {
        let s3 = Tokens.s3, s2 = Tokens.s2
        // Header: 40 pt, "PLAYLISTS" … ＋ ⧩ [FOLDER]
        let fb = folderButton.intrinsicContentSize
        folderButton.frame = NSRect(x: w - s3 - fb.width, y: (40 - fb.height) / 2, width: fb.width, height: fb.height)
        let ib = smartButton.intrinsicContentSize
        smartButton.frame = NSRect(x: folderButton.frame.minX - s2 - ib.width, y: (40 - ib.height) / 2, width: ib.width, height: ib.height)
        newButton.frame = NSRect(x: smartButton.frame.minX - s2 - ib.width, y: (40 - ib.height) / 2, width: ib.width, height: ib.height)
        let th = PLText.fit(treeTitle)
        treeTitle.frame = NSRect(x: s3 - 2, y: (40 - th.height) / 2, width: min(th.width, max(0, newButton.frame.minX - s2 - s3)), height: th.height)
        let line = 1 / (window?.backingScaleFactor ?? 2)
        treeTopLine.frame = NSRect(x: 0, y: 40, width: w, height: line)
        // Footer: the export button, s2 above and below.
        let eb = exportButton.intrinsicContentSize
        let footH = eb.height + 2 * s2
        exportButton.frame = NSRect(x: s3, y: h - footH + s2, width: eb.width, height: eb.height)
        // beside it; its symbol alone when the column is narrow
        gridsButton.showsLabel = true
        let left = exportButton.frame.maxX + s2
        if left + gridsButton.intrinsicContentSize.width > w - s2 { gridsButton.showsLabel = false }
        let gb = gridsButton.intrinsicContentSize
        gridsButton.frame = NSRect(x: left, y: exportButton.frame.minY, width: gb.width, height: gb.height)
        treeBottomLine.frame = NSRect(x: 0, y: h - footH - line, width: w, height: line)
        let listTop = 40 + line
        var lh = max(0, h - footH - line - listTop)
        treeListFrame = NSRect(x: 0, y: listTop, width: w, height: lh)
        if let g = growLimit { lh = min(lh, max(0, g - listTop)) }
        treeScroll.frame = NSRect(x: 0, y: listTop, width: w, height: lh)
    }
}

// MARK: - detail

/// The right pane: header (cover, kicker, renamable title, stats, actions), hints or the smart rule editor, the track
/// table with its selection bar and footer (or an empty state / drop zone), the Build drawer, and the tag panel.
@MainActor final class PLDetailView: NSView, NSTextFieldDelegate {
    let app: AppModel
    let router: Router
    weak var root: PlaylistsRootView?
    var store: PlaylistStore { app.playlists }
    var library: LibraryStore { app.library }
    var player: PlayerStore { app.player }
    var ui: PlaylistsUI { PlaylistsUI.shared }
    var smart: SmartEditorModel { SmartEditorModel.shared }

    private(set) var shown: ShownPlaylist?
    private var noPlaylists = false
    var selection = Set<String>() { didSet { if selection != oldValue { tagHost?.set(ids: Array(selection)) } } }   // the tag panel's leaf reads it
    var sort: TrackSort?
    private let filterBox = PLTagFilterBox()
    var tagFilter: TrackFilter {
        get { filterBox.filter }
        set { setTagFilter(newValue) }
    }
    private var rawTracks: [Track] = []
    var tracks: [Track] = []
    private var offMap = 0
    private var lastKey: String?
    private var lastIDs: [String]?
    private var lastTracksRef: [Track]?

    // Header
    let header = PLFlippedView()
    let cover = PLCoverView()
    let kicker = PLText.label("", 10, color: NSTokens.faint, tracking: 1.6)
    let title = PLTitleLabel()
    let renameField = PLRenameField()
    let pencil = PLButton(icon: "pencil", size: 11)
    let lock = NSImageView()
    let stats = [PLText.mono(), PLText.mono(), PLText.mono()]
    var actionButtons: [PLButton] = []
    let tagFilterButton = PLButton(title: TagFilterS.button, icon: "line.3.horizontal.decrease", kind: .outline)
    private let filterPopover = FramedPopover()
    let tagButton = PLButton(icon: "tag.square", size: 12)
    let moreButton = PLButton(icon: "ellipsis", size: 13)
    // Hints & active tag filter chips
    let hints = PLHintsView()
    private var chipsHost: NSHostingView<AnyView>?
    private let chipsLine = ShellLine(color: NSTokens.lineSoft)
    // Table
    let line1 = ShellLine()
    var tableBox: TrackTableController?
    /// The table's frame at full height (from the last layout).
    private(set) var tableFrame: NSRect?
    let selectionBar = PLSelectionBar()
    let footerLine = ShellLine(color: NSTokens.lineSoft)
    let footer = PLText.body("", 10.5, color: NSTokens.faint)
    /// The empty state and the drop zone: made the first time a playlist needs one (most never do).
    private(set) var emptyView: PLEmptyView?
    private(set) var dropView: PLDropZone?
    var empty: PLEmptyView {
        if let v = emptyView { return v }
        let v = PLEmptyView()
        emptyView = v
        addSubview(v, positioned: .below, relativeTo: buildLine)
        needsLayout = true
        return v
    }
    var drop: PLDropZone {
        if let v = dropView { return v }
        let v = PLDropZone()
        dropView = v
        addSubview(v, positioned: .below, relativeTo: buildLine)   // above the empty state, as before
        v.accepts = { [weak self] in self?.shown?.editable == true }
        v.perform = { [weak self] ids in
            guard let self, let pid = self.shown?.summit?.id else { return }
            PlaylistActions.add(ids, to: pid, store: self.store, toasts: self.app.toasts)
        }
        v.libraryButton.handler = { [weak self] in self?.router.go(.library) }
        v.treeButton.handler = { [weak self] in self?.router.go(.tree) }
        needsLayout = true
        return v
    }
    // Hosted SwiftUI (low frequency)
    var smartHost: PLSmartEditorView?   // [akplaylists] AppKit rule editor
    var buildHost: PLBuildDrawerView?
    var setCheckPopover: NSPopover?
    let buildLine = ShellLine()
    var tagHost: TagPanelView?
    let tagDivider = PLDividerView()
    private var tagOpen = TagPanelPrefs.state.open   // [aklib] tag panel prefs live in FastPrefs (TagPanelPrefs.state)
    private var tagWidth = TagPanelPrefs.state.width
    private var liveTag: Double?
    private var showTags = BrowseModel.shared.showTags

    enum Mode: Equatable { case none, playlist, smartEmpty, emptyDrop, noPlaylists, pick }
    private(set) var mode: Mode = .none

    init(app: AppModel, router: Router) {
        self.app = app
        self.router = router
        super.init(frame: .zero)
        wantsLayer = true
        layer?.backgroundColor = NSTokens.bg.cgColor
        addSubview(header)
        for v in [cover, kicker, title, renameField, pencil, lock, tagFilterButton, tagButton, moreButton] as [NSView] { header.addSubview(v) }
        for s in stats { header.addSubview(s) }
        renameField.isHidden = true
        renameField.delegate = self
        title.onDoubleClick = { [weak self] in self?.beginRename() }
        pencil.toolTip = PLS.rename
        pencil.setAccessibilityLabel(PLS.rename)
        pencil.handler = { [weak self] in self?.beginRename() }
        lock.image = NSImage(systemSymbolName: "lock", accessibilityDescription: PLS.readOnly)?
            .withSymbolConfiguration(.init(pointSize: 10, weight: .regular))
        lock.contentTintColor = NSTokens.faint
        lock.toolTip = PLS.readOnly
        tagFilterButton.toolTip = TagFilterS.help
        tagFilterButton.setAccessibilityLabel(TagFilterS.button)
        tagFilterButton.handler = { [weak self] in self?.openTagFilter() }
        tagFilterButton.uiAnchor("pl.tagFilter")
        tagButton.toolTip = TagPanelS.toggleHelp + "  (⌥⌘T)"
        tagButton.setAccessibilityLabel(TagPanelS.toggleHelp)
        tagButton.handler = { TagPanelPrefs.toggle() }
        tagButton.uiAnchor("tagpanel.toggle")
        moreButton.toolTip = PLS.moreTip
        moreButton.setAccessibilityLabel(PLS.moreTip)
        moreButton.handler = { [weak self] in self?.showMore() }
        addSubview(hints)
        addSubview(line1)
        chipsLine.isHidden = true
        addSubview(chipsLine)
        addSubview(selectionBar)
        addSubview(footerLine)
        addSubview(footer)
        addSubview(buildLine)
        tagDivider.leftPane = false
        tagDivider.range = TagPanelPrefs.widthRange
        tagDivider.defaultWidth = TagPanelPrefs.defaultWidth
        tagDivider.width = { [weak self] in Double(self?.tagPanelWidth ?? 280) }
        tagDivider.setLive = { [weak self] w in self?.liveTag = w; self?.needsLayout = true }
        tagDivider.commit = { [weak self] w in self?.liveTag = nil; TagPanelPrefs.state.width = w }
        tagDivider.setAccessibilityLabel(TagPanelS.toggleHelp)
        tagDivider.uiAnchor("tagpanel.divider")
        addSubview(tagDivider)
        selectionBar.isHidden = true
        selectionBar.clear.handler = { [weak self] in self?.setSelection([]) }
        selectionBar.remove.handler = { [weak self] in
            guard let self, let pid = self.shown?.summit?.id, self.shown?.editable == true else { return }
            self.store.remove(trackIDs: self.selection, from: pid); self.setSelection([])
        }
        selectionBar.add.handler = { [weak self] in
            guard let self else { return }
            let ids = self.tracks.map(\.id).filter(self.selection.contains)
            guard case let .submenu(_, _, items) = PlaylistMenus.addTo(ids, model: self.app, exclude: self.shown?.summit?.id) else { return }
            SummitMenu.popUp(items, in: self.selectionBar.add)
        }
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }

    /// [library] While its rules are being edited, a smart playlist shows what the draft matches.
    var editingSmart: Bool { smart.isEditing(shown?.summit?.id) }
    var shownIDs: [String] { guard let shown else { return [] }; return editingSmart ? (smart.preview?.ids ?? shown.ids) : shown.ids }
    var isSmart: Bool { shown?.summit?.isSmart == true }

    // MARK: state

    func show(_ s: ShownPlaylist?, noPlaylists: Bool) {
        let t0 = CFAbsoluteTimeGetCurrent()
        showHeader(s, noPlaylists: noPlaylists)
        configureBody()
        if PlaylistsRootView.trace { print("[pl]   body \(PlaylistsRootView.ms(t0)) ms") }
    }

    /// The state and the header (`show` without the body): the first step of a fill in idle steps.
    func showHeader(_ s: ShownPlaylist?, noPlaylists: Bool) {
        let keyChanged = s?.key != lastKey
        shown = s
        self.noPlaylists = noPlaylists
        if keyChanged {
            lastKey = s?.key
            selection = []; sort = nil
            setCheckPopover?.close()
            filterPopover.close()
            if smart.playlistID != nil && !smart.isEditing(s?.summit?.id) { smart.close() }   // [library]
            if let s, s.summit?.isSmart == true { refreshSmart(s) }
        }
        // Tracks: only when the ids or the library changed (a 5k playlist is a dictionary walk).
        let ids = shownIDs
        let all = library.tracks
        if ids != lastIDs || lastTracksRef.map({ !$0.isIdentical(to: all) }) ?? true {
            lastIDs = ids
            lastTracksRef = all
            rawTracks = library.tracks(ids: ids)
        }
        tracks = tagFilter.isActive ? app.tags.filter(rawTracks, tagFilter) : rawTracks
        offMap = ids.count - rawTracks.count
        let m: Mode
        if let s {
            if isSmart && rawTracks.isEmpty { m = .smartEmpty }
            else if s.ids.isEmpty || rawTracks.isEmpty && offMap == 0 { m = .emptyDrop }
            else { m = .playlist }
        } else { m = noPlaylists ? .noPlaylists : .pick }
        mode = m
        let t0 = CFAbsoluteTimeGetCurrent()
        configureHeader()
        updateChips()
        if PlaylistsRootView.trace { print("[pl]   header \(PlaylistsRootView.ms(t0)) ms (\(tracks.count) tracks)") }
        needsLayout = true
    }

    func setTagFilter(_ f: TrackFilter) {
        guard f != filterBox.filter else { return }
        filterBox.filter = f
        applyTagFilter()
    }

    func applyTagFilter() {
        tracks = tagFilter.isActive ? app.tags.filter(rawTracks, tagFilter) : rawTracks
        let keep = Set(tracks.map(\.id))
        if !selection.isSubset(of: keep) { selection.formIntersection(keep) }
        configureHeader()
        updateChips()
        configureBody()
        needsLayout = true
    }

    private func openTagFilter() {
        if filterPopover.isShown { filterPopover.close(); return }
        if filterPopover.justClosed { return }
        let box = filterBox
        let binding = Binding<TrackFilter>(
            get: { box.filter },
            set: { [weak self] in self?.setTagFilter($0) }
        )
        filterPopover.show(AnyView(TrackFilterPopover(filter: binding).modifier(env)), from: tagFilterButton)
    }

    private func updateChips() {
        let on = shown != nil && tagFilter.isActive
        chipsLine.isHidden = !on
        if on {
            if let h = chipsHost {
                h.isHidden = false
            } else {
                let box = filterBox
                let binding = Binding<TrackFilter>(
                    get: { box.filter },
                    set: { [weak self] in self?.setTagFilter($0) }
                )
                let h = NSHostingView(rootView: AnyView(TrackFilterChips(filter: binding).modifier(env)))
                h.sizingOptions = []
                addSubview(h)
                chipsHost = h
            }
        } else {
            chipsHost?.isHidden = true
        }
    }

    private func refreshSmart(_ s: ShownPlaylist) {
        Task { @MainActor [weak self] in
            guard let self else { return }
            await self.store.refreshSmart()
            // Snapshots: SUMMIT_SNAPSHOT_SMART=edit opens the rule editor, =why also selects the first match.
            if let mode = ProcessInfo.processInfo.environment["SUMMIT_SNAPSHOT_SMART"], let p = s.summit, self.shown?.key == s.key {
                self.smart.open(p, app: self.app)
                if mode == "why" {
                    try? await Task.sleep(for: .milliseconds(400))
                    if let first = self.smart.preview?.ids.dropFirst(2).first { self.setSelection([first]) }
                }
            }
        }
    }

    func setSelection(_ s: Set<String>) {
        guard s != selection else { return }
        selection = s
        selectionChanged()
        updateTable()
    }

    /// The table (or a button) changed the selection: the bar, the tag panel, the smart editor's "why".
    func selectionChanged() {
        if editingSmart { smart.explain(selection.count == 1 ? selection.first : nil) }
        let wasHidden = selectionBar.isHidden
        configureSelectionBar()
        if wasHidden != selectionBar.isHidden { needsLayout = true }
    }

    func playingChanged() { if mode == .playlist { updateTable() } }

    func practiceModeChanged() {
        configureHeader()
        configureRest()
        needsLayout = true
    }

    var prefsDiffer: Bool { TagPanelPrefs.state.open != tagOpen || TagPanelPrefs.state.width != tagWidth || BrowseModel.shared.showTags != showTags }
    func defaultsChanged() {
        let open = TagPanelPrefs.state.open
        let w = TagPanelPrefs.state.width
        if open != tagOpen || w != tagWidth {
            tagOpen = open; tagWidth = w
            tagButton.active = open
            needsLayout = true
        }
        if BrowseModel.shared.showTags != showTags {   // [tagui] the Tags column on / off: a new table
            showTags = BrowseModel.shared.showTags
            tableBox?.view.removeFromSuperview(); tableBox = nil
            if mode == .playlist { configureBody(); needsLayout = true }
        }
    }

    var env: ShellEnvironment { ShellEnvironment(model: app, router: router) }

    // MARK: header

    var kickerText: String {
        guard let shown else { return "" }
        if let rb = shown.rb { return ([PLS.kickerRB] + rb.folders).joined(separator: " › ") }
        var path = store.path(of: shown.summit?.folder)
        if let m = PlaylistsUI.shared.mirrorState(library), let root = m.root, let f = store.folder(root),
           PlaylistLogic.ancestors(of: shown.summit?.folder, folders: store.folders).last == root, !path.isEmpty, path[0] == f.name {
            path[0] = Strings.mirrorFolderName
        }
        let k = path.isEmpty ? L("topLevelShort") : path.joined(separator: " › ")
        if isSmart { return SmartS.kicker + " · " + k }   // [library]
        return shown.isFlow ? k + " · flow" : k
    }

    private func configureHeader() {
        header.isHidden = shown == nil
        tagButton.active = tagOpen
        let filterCount = tagFilter.count
        tagFilterButton.title = filterCount > 0 ? "\(TagFilterS.button) \(filterCount)" : TagFilterS.button
        tagFilterButton.active = filterCount > 0
        tagFilterButton.invalidateIntrinsicContentSize()
        tagFilterButton.needsDisplay = true
        guard let shown else { return }
        cover.set(ids: shown.ids, art: app.art)
        PLText.set(kicker, kickerText, uppercase: true)
        title.set(shown.name)
        title.toolTip = shown.name
        pencil.isHidden = shown.summit == nil
        lock.isHidden = shown.summit != nil
        moreButton.isHidden = shown.summit == nil
        let st = PlaylistLogic.stats(tracks)
        var parts = [PLS.nTracks(st.count)]
        if st.seconds > 0 { parts.append(PlaylistLogic.duration(st.seconds)) }
        if let b = st.bpm { parts.append(PracticeMode.shared.enabled ? "\(PracticeMode.placeholder) BPM" : (b.lowerBound == b.upperBound ? "\(b.lowerBound) BPM" : "\(b.lowerBound)–\(b.upperBound) BPM")) }
        for (i, l) in stats.enumerated() {
            l.isHidden = i >= parts.count
            if i < parts.count { l.stringValue = parts[i] }
        }
        // Renaming (store-driven: ＋ New playlist, the pencil, the tree's menu)
        if let p = shown.summit, ui.headerRename == p.id {
            if !renameField.isHidden, renameID != p.id { endRename(save: true, notify: false) }
            if renameField.isHidden { startRename(p) }
        } else if !renameField.isHidden { endRename(save: true, notify: false) }   // another rename, or another playlist
        buildActions()
    }

    private func buildActions() {
        guard let shown else { return }
        var specs: [(String, String, FlatKind, Bool, String?, Bool, String?, () -> Void)] = []   // title, icon, kind, active, tip, enabled, anchor, run
        let ids = tracks.map(\.id)
        let playIDs = tagFilter.isActive ? ids : shown.ids
        specs.append((PLS.play, "play.fill", .primary, false, nil, !playIDs.isEmpty, nil, { [weak self] in
            guard let self, let s = self.shown else { return }
            let list = self.tagFilter.isActive ? self.tracks.map(\.id) : s.ids
            self.player.play(ids: list, startAt: 0, label: s.name)
        }))
        specs.append((PLS.shuffle, "shuffle", .ghost, false, nil, playIDs.count >= 2, nil, { [weak self] in
            guard let self, let s = self.shown else { return }
            let list = self.tagFilter.isActive ? self.tracks.map(\.id) : s.ids
            self.player.play(ids: list.shuffled(), startAt: 0, label: PLS.shuffled(s.name))
        }))
        specs.append((PLS.mixInPerform, "headphones", .ghost, false, PLS.mixInPerformTip, !shown.ids.isEmpty, "pl.mixInPerform", { [weak self] in
            guard let self, let s = self.shown else { return }
            PlaylistActions.mixInPerform(s, router: self.router)
        }))
        specs.append((PLS.showOnMap, "circle.hexagongrid", .ghost, false, nil, !ids.isEmpty, nil, { [weak self] in
            guard let self, let s = self.shown else { return }
            let param = self.tagFilter.isActive ? "ids:" + self.tracks.map(\.id).joined(separator: ",")
                : (s.summit.map { "playlist:\($0.id)" } ?? "ids:" + self.tracks.map(\.id).joined(separator: ","))
            self.router.go(.map, param)
        }))
        specs.append((PLS.addAll, "text.badge.plus", .ghost, false, PLS.addAll, !playIDs.isEmpty, nil, { [weak self] in
            guard let self, let s = self.shown else { return }
            let list = self.tagFilter.isActive ? self.tracks.map(\.id) : s.ids
            guard case let .submenu(_, _, items) = PlaylistMenus.addTo(list, model: self.app, exclude: s.summit?.id) else { return }
            if let b = self.actionButtons.first(where: { $0.title == PLS.addAll }) { SummitMenu.popUp(items, in: b) } else { SummitMenu.popUpAtMouse(items) }
        }))
        if let p = shown.summit {
            if app.syncAvailable {
                specs.append((PLS.sendToDevice, "arrow.triangle.2.circlepath", .ghost, false, L("sendToDeviceTip"), true, nil, { [weak self] in
                    self?.router.go(.sync, "playlist:\(p.id)")
                }))
            }
            if p.isSmart {   // [library]
                let editing = editingSmart
                specs.append((SmartS.editRules, "line.3.horizontal.decrease.circle", .outline, editing, SmartS.editRulesTip, true, "smart.edit", { [weak self] in
                    guard let self, let p = self.shown?.summit else { return }
                    if self.editingSmart { self.smart.close() } else { self.smart.open(p, app: self.app) }
                }))
                specs.append((SmartS.convert, "square.on.square", .ghost, false, SmartS.convertTip, !p.ids.isEmpty, nil, { [weak self] in
                    guard let self else { return }
                    Task { if let n = await self.store.snapshot(p.id) { self.router.go(.playlists, String(n)) } }
                }))
            }
        }
        specs.append((SetCheckS.button, "checklist", .ghost, false, SetCheckS.tip, tracks.count >= 2, "pl.setCheckButton", { [weak self] in self?.openSetCheck() }))
        if let p = shown.summit {
            if p.kind == "playlist" {
                specs.append((PLS.build, "sparkles", .ghost, ui.buildOpen, ui.buildOpen ? PLS.buildHide : PLS.buildTip, true, nil, { [weak self] in
                    self?.ui.buildOpen.toggle()
                }))
            }
        }
        // Reuse the buttons (same count and titles: only state changes).
        if actionButtons.count != specs.count || zip(actionButtons, specs).contains(where: { $0.title != $1.0 }) {
            actionButtons.forEach { $0.removeFromSuperview() }
            actionButtons = specs.map { PLButton(title: $0.0, icon: $0.1, kind: $0.2) }
            actionButtons.forEach { header.addSubview($0) }
        }
        for (b, s) in zip(actionButtons, specs) {
            b.active = s.3
            b.toolTip = s.4 ?? s.0
            b.isEnabled = s.5
            if let a = s.6 { b.uiAnchor(a) }
            b.handler = s.7
        }
    }

    private func showMore() {
        guard let p = shown?.summit else { return }
        let items: [TrackMenuItem] = [
            .action(PLS.rename, symbol: "pencil") { [weak self] in self?.beginRename() },
        ] + (p.isSmart ? [   // [library]
            .action(SmartS.editRules, symbol: "line.3.horizontal.decrease.circle") { [weak self] in
                guard let self else { return }; self.smart.open(p, app: self.app)
            },
            .action(SmartS.convert, symbol: "square.on.square") { [weak self] in
                guard let self else { return }
                Task { if let n = await self.store.snapshot(p.id) { self.router.go(.playlists, String(n)) } }
            },
        ] : []) + [
            .divider,
            .action(PLS.deletePlaylist, symbol: "trash") { [weak self] in self?.store.delete(p.id) },
        ]
        SummitMenu.popUp(items, in: moreButton)
    }

    // MARK: rename (native field, Return / click away commits, Esc cancels)

    func beginRename() {
        guard let p = shown?.summit else { return }
        ui.renameInHeader(p.id)
        if renameField.isHidden { startRename(p) }
    }
    /// The playlist the open field belongs to (the one shown may already be another).
    private var renameID: Int?

    private func startRename(_ p: Playlist) {
        renameID = p.id
        renameField.stringValue = p.name
        renameField.initial = p.name
        renameField.isHidden = false
        title.isHidden = true; pencil.isHidden = true
        needsLayout = true
        layoutSubtreeIfNeeded()
        window?.makeFirstResponder(renameField)
        renameField.currentEditor()?.selectAll(nil)
    }

    private func endRename(save: Bool, notify: Bool = true) {
        guard !renameField.isHidden, let id = renameID else { return }
        renameID = nil
        let t = renameField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        renameField.isHidden = true
        title.isHidden = false
        pencil.isHidden = shown?.summit == nil
        if save, !t.isEmpty, t != renameField.initial { store.rename(id, to: t) }
        if notify, ui.headerRename == id { ui.renaming = nil }
        needsLayout = true
    }

    func controlTextDidEndEditing(_ obj: Notification) {
        guard (obj.object as? NSTextField) === renameField else { return }
        let cancelled = (obj.userInfo?["NSTextMovement"] as? Int) == NSTextMovement.cancel.rawValue
        endRename(save: !cancelled)
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy sel: Selector) -> Bool {
        guard control === renameField else { return false }
        if sel == #selector(NSResponder.cancelOperation(_:)) {
            renameField.stringValue = renameField.initial
            endRename(save: false)
            window?.makeFirstResponder(tableBox?.tableView)
            return true
        }
        if sel == #selector(NSResponder.insertNewline(_:)) {
            endRename(save: true)
            window?.makeFirstResponder(tableBox?.tableView)
            return true
        }
        return false
    }

    // MARK: body

    private func configureBody() {
        configureTable()
        configureRest()
    }

    /// The track table (made on the first playlist shown).
    func configureTable() {
        if mode == .playlist {
            if tableBox == nil {
                let box = TrackTableController(makeTable())
                tableBox = box
                addSubview(box.view, positioned: .below, relativeTo: selectionBar)
            } else { updateTable() }
            tableBox?.view.isHidden = false
        } else {
            tableBox?.view.isHidden = true
        }
    }

    /// The tag panel, made once, ahead of its first opening. Open or not, as the prefs say.
    func makeTagPanel() {
        guard shown != nil, tagHost == nil else { return }
        let h = TagPanelView(app: app)   // [r31] Library's native panel (the SwiftUI one took 13-50 ms to open)
        tagHost = h
        h.isHidden = !tagOpen
        h.set(ids: Array(selection))
        h.uiAnchor("tagpanel", fit: false)
        addSubview(h)
    }

    /// The body around the table: hints or the smart editor, the selection bar, footer, empty states, the Build drawer.
    func configureRest() {
        let isList = mode == .playlist
        // Hints or the smart editor
        if editingSmart {
            hints.isHidden = true
            if smartHost == nil { let h = PLSmartEditorView(app: app, model: smart); h.onSize = { [weak self] in self?.needsLayout = true }; smartHost = h; addSubview(h) }
            smartHost?.isHidden = false
        } else {
            smartHost?.isHidden = true
            hints.set(hintLines)
            hints.isHidden = hints.lines.isEmpty || shown == nil
        }
        line1.isHidden = shown == nil
        configureSelectionBar()
        footer.isHidden = !isList; footerLine.isHidden = !isList
        if let s = shown {
            let hint = s.editable ? PLS.footerHint : PLS.footerHintRO
            footer.stringValue = tagFilter.isActive ? "\(tracks.count.formatted()) / \(rawTracks.count.formatted()) · \(hint)" : hint
        }
        // Empty states
        switch mode {
        case .smartEmpty:
            empty.set(SmartS.emptyTitle, symbol: "line.3.horizontal.decrease.circle", message: SmartS.emptyHow,
                      action: editingSmart ? nil : SmartS.editRules) { [weak self] in
                guard let self, let p = self.shown?.summit else { return }; self.smart.open(p, app: self.app)
            }
        case .noPlaylists:
            empty.set(PLS.noPlaylistsTitle, symbol: "music.note.list", message: PLS.noPlaylistsHow,
                      action: L("newPlaylist")) { [weak self] in guard let self else { return }; Task { await PlaylistActions.newPlaylist(self.app) } }
        case .pick:
            empty.set(L("plPick"), symbol: "sidebar.left", message: PLS.newPlaylistDropTip, action: nil, run: nil)
        default: break
        }
        emptyView?.isHidden = ![.smartEmpty, .noPlaylists, .pick].contains(mode)
        if mode == .emptyDrop, let s = shown { drop.configure(editable: s.editable) }
        dropView?.isHidden = mode != .emptyDrop
        // Build drawer (its own idle step in a fill ahead)
        if root?.filling != true { configureBuild() }
    }

    private var hintLines: [String] {
        guard let shown else { return [] }
        var out: [String] = []
        if let rb = shown.rb { out.append(L("rbPlHint", ["n": rb.ids.count.formatted(), "t": rb.total.formatted()])) }
        if let m = shown.mirror {
            if m.following { out.append(L("rbMirrorHint", ["n": shown.ids.count.formatted(), "t": (m.total ?? shown.ids.count).formatted()])) }
            else { out.append(L("rbMirrorChanged", ["x": m.path.joined(separator: " › ")]) + (m.rbID == nil ? L("rbMirrorGone") : "")) }
        }
        if offMap > 0 { out.append(L("plOffMap", ["n": offMap.formatted()])) }
        if let p = shown.summit, p.isSmart {   // [library] the rules as a sentence, and what smart means
            let sentence = p.smartRules.sentence(title: { [library] in library.track(id: $0)?.title })
            out.insert(PracticeMode.shared.enabled ? PlaylistDetail.maskBPM(in: sentence) : sentence, at: 0)
            out.append(SmartS.hint)
        }
        return out
    }

    private var short: Bool { bounds.height < 620 }

    /// The Build drawer, made hidden (a fill ahead makes it in an idle step of its own, then shows it in the next).
    func makeDrawer() {
        guard buildHost == nil else { return }
        let h = PLBuildDrawerView(app: app)   // [akplaylists] AppKit drawer
        h.isHidden = true
        buildHost = h
        addSubview(h)
    }

    func configureBuild() {
        guard let s = shown, s.editable, ui.buildOpen, let p = s.summit else {
            buildHost?.isHidden = true; buildLine.isHidden = true; return
        }
        makeDrawer()   // [akplaylists] AppKit drawer
        buildHost?.compact = short
        buildHost?.show(p)
        buildHost?.isHidden = false; buildLine.isHidden = false
    }

    private func configureSelectionBar() {
        let on = mode == .playlist && selection.count > 1
        selectionBar.isHidden = !on
        guard on else { return }
        selectionBar.configure(count: selection.count, editable: shown?.editable == true)
    }

    func makeTable() -> TrackTableSpec {
        let pid = shown?.summit?.id
        let editable = shown?.editable == true
        let canReorder = editable && !tagFilter.isActive
        let library = self.library
        let visible: (String) -> Bool = { library.index(of: $0) != nil }
        let cols: [TrackColumn] = [.index, .liked, .title, .artist, .bpm, .key, .time]   // no Tags column in playlists (user: adds no information)
        return TrackTableSpec(
            tracks: tracks, columns: cols, selection: selection, sort: sort,
            playingID: player.currentID, autosaveName: "playlist",
            onSelect: { [weak self] s in guard let self, s != self.selection else { return }; self.selection = s; self.selectionChanged() },
            onSort: { [weak self] s in self?.sort = s },
            onActivate: { [weak self] t, list in
                guard let self else { return }
                self.player.play(ids: list.map(\.id), startAt: list.firstIndex(where: { $0.id == t.id }) ?? 0, label: self.shown?.name ?? "")
            },
            onToggleLike: { [weak self] in self?.library.toggleLike($0.id) },
            onDelete: editable ? { [weak self] ids in if let self, let pid { self.store.remove(trackIDs: ids, from: pid); self.setSelection([]) } } : nil,
            menu: { [weak self] ids in
                guard let self else { return [] }
                var extra: [TrackMenuItem] = [
                    .action(PLS.playFromHere, symbol: "play") { [weak self] in
                        guard let self else { return }
                        let all = (self.tableBox?.displayedTracks ?? self.tracks).map(\.id)   // [swlib] the order on screen (a sorted column)
                        self.player.play(ids: all, startAt: all.firstIndex(of: ids[0]) ?? 0, label: self.shown?.name ?? "")
                    },
                ]
                if ids.count == 1, let k = self.tracks.firstIndex(where: { $0.id == ids[0] }), k + 1 < self.tracks.count {
                    extra.append(.action(SetCheckS.bridgeMenu, symbol: "arrow.left.and.right") { [weak self] in self?.openSetCheck(bridge: k + 1) })
                }
                if editable, let pid {
                    extra.append(.action(PLS.removeFromPlaylist, symbol: "minus.circle", key: "\u{8}") { [weak self] in
                        guard let self else { return }; self.store.remove(trackIDs: Set(ids), from: pid); self.setSelection([])
                    })
                }
                return self.app.trackMenu(ids, extra: extra)
            },
            onReorder: canReorder ? { [weak self] from, to in
                guard let self, let pid, let p = self.store.playlist(pid) else { return }
                self.store.setTracks(pid, PlaylistLogic.reorder(p.ids, visible: visible, positions: from, to: to), action: "Reorder Playlist")
            } : nil,
            onDropIDs: canReorder ? { [weak self] ids, row in
                guard let self, let pid, let p = self.store.playlist(pid) else { return }
                if let new = PlaylistLogic.insert(ids, into: p.ids, visible: visible, at: row) {
                    let n = new.count - p.ids.count
                    self.store.setTracks(pid, new, action: "Add to Playlist", toast: L("addedTo", ["n": n.formatted(), "x": p.name]))
                } else {
                    self.app.toasts.show(L("alreadyIn", ["x": p.name]))
                }
            } : nil)
    }

    func updateTable() { tableBox?.update(makeTable()) }

    override func cancelOperation(_ sender: Any?) {
        if !selection.isEmpty { setSelection([]) } else { super.cancelOperation(sender) }
    }

    // MARK: layout

    var tagPanelWidth: CGFloat {
        TagPanelPrefs.width(stored: liveTag ?? tagWidth, available: bounds.width)
    }

    override func layout() {
        let t0 = CFAbsoluteTimeGetCurrent()
        defer { if PlaylistsRootView.trace { print("[pl] detail layout \(PlaylistsRootView.ms(t0)) ms") } }
        super.layout()
        let b = bounds
        let line = 1 / (window?.backingScaleFactor ?? 2)
        // Tag panel on the right
        var w = b.width
        let filling = root?.filling == true   // made in steps of their own: the tag panel, the Build drawer
        if tagOpen && shown != nil && !(filling && tagHost == nil) {
            let tw = tagPanelWidth
            w = b.width - tw - 1
            makeTagPanel()
            tagHost?.isHidden = false
            tagHost?.frame = NSRect(x: w + 1, y: 0, width: tw, height: b.height)
            tagDivider.isHidden = false
            tagDivider.frame = NSRect(x: w - 3, y: 0, width: 7, height: b.height)
        } else {
            tagHost?.isHidden = true; tagDivider.isHidden = true
        }
        var y: CGFloat = 0
        if shown != nil {
            let hh = layoutHeader(width: w)
            header.frame = NSRect(x: 0, y: 0, width: w, height: hh)
            y = hh
            if let sh = smartHost, !sh.isHidden {
                line1.frame = NSRect(x: 0, y: y, width: w, height: line)   // the hairline above the editor
                sh.short = short
                let h = min(sh.fit(width: w), b.height / 2)
                sh.frame = NSRect(x: 0, y: y + line, width: w, height: h)
                y += line + h
            } else if !hints.isHidden {
                let h = hints.layout(width: w, short: short)
                hints.frame = NSRect(x: 0, y: y, width: w, height: h)
                y += h
            }
            if smartHost?.isHidden ?? true { line1.frame = NSRect(x: 0, y: y, width: w, height: line) }
            y += line
            if let ch = chipsHost, !ch.isHidden {
                ch.frame = NSRect(x: 0, y: y, width: w, height: 30)
                y += 30
                chipsLine.frame = NSRect(x: 0, y: y, width: w, height: line)
                y += line
            }
        }
        // Build drawer at the bottom (compact cards in short windows)
        if shown != nil && !filling { configureBuild() }
        var bottom = b.height
        if let bh = buildHost, !bh.isHidden {
            let h = short ? 150 : min(214, b.height / 3)
            bh.frame = NSRect(x: 0, y: bottom - h, width: w, height: h)
            bottom -= h
            buildLine.frame = NSRect(x: 0, y: bottom - line, width: w, height: line)
            bottom -= line
        }
        let body = NSRect(x: 0, y: y, width: w, height: max(0, bottom - y))
        emptyView?.frame = body
        dropView?.frame = body
        if mode == .playlist, let s = tableBox?.view {
            var tb = bottom
            tb -= 24
            footer.frame = FastLabel.centered(in: NSRect(x: 0, y: tb, width: w, height: 24), inset: Tokens.s4, font: footer.font)
            footerLine.frame = NSRect(x: 0, y: tb - line, width: w, height: line)
            tb -= line
            if !selectionBar.isHidden {
                selectionBar.frame = NSRect(x: 0, y: tb - 36 - line, width: w, height: 36 + line)
                tb -= 36 + line
            }
            var th = max(0, tb - y)
            tableFrame = NSRect(x: 0, y: y, width: w, height: th)
            if let g = root?.growLimit { th = min(th, max(0, g - y)) }
            s.frame = NSRect(x: 0, y: y, width: w, height: th)
        }
    }

    /// Lays out the header's parts for this width; returns its height.
    private func layoutHeader(width w: CGFloat) -> CGFloat {
        let s4 = Tokens.s4, s3 = Tokens.s3, s2 = Tokens.s2
        cover.frame = NSRect(x: s4, y: s3, width: 92, height: 92)
        // Right: [tag] [more], top aligned (more 2 pt lower).
        let mb = moreButton.intrinsicContentSize, tb = tagButton.intrinsicContentSize
        var right = w - s4
        if !moreButton.isHidden {
            moreButton.frame = NSRect(x: right - mb.width, y: s3 + 2, width: mb.width, height: mb.height)
            right = moreButton.frame.minX - s4
        }
        tagButton.frame = NSRect(x: right - tb.width, y: s3, width: tb.width, height: tb.height)
        let fb = tagFilterButton.intrinsicContentSize
        tagFilterButton.frame = NSRect(x: tagButton.frame.minX - s2 - fb.width, y: s3 + ((tb.height - fb.height) / 2).rounded(), width: fb.width, height: fb.height)
        let x0 = cover.frame.maxX + s4
        let colW = max(0, tagFilterButton.frame.minX - Tokens.s6 - x0)
        var y = s3
        let kh = FastLabel.lineHeight(kicker.font!)
        kicker.frame = NSRect(x: x0 - 2, y: y, width: min(colW, PLText.fit(kicker).width), height: kh)
        y += kh + 6
        // Title row
        // Measured from the string itself (intrinsicContentSize can lag a title change and truncate it).
        let th = NSSize(width: PLText.fit(title).width - 1, height: title.intrinsicContentSize.height)   // = text + the field's 2 × 2 pt
        if !renameField.isHidden {
            renameField.frame = NSRect(x: x0, y: y + (th.height - 20) / 2, width: min(420, colW), height: 20)
        } else {
            let side: CGFloat = shown?.summit != nil ? pencil.intrinsicContentSize.width : 12
            let tw = min(th.width, max(0, colW - s2 - side))
            title.frame = NSRect(x: x0 - 2, y: y, width: tw, height: th.height)
            if shown?.summit != nil {
                let pb = pencil.intrinsicContentSize
                pencil.frame = NSRect(x: title.frame.maxX + s2, y: y + (th.height - pb.height) / 2, width: pb.width, height: pb.height)
            } else {
                lock.frame = NSRect(x: title.frame.maxX + s2, y: y + (th.height - 12) / 2, width: 12, height: 12)
            }
        }
        y += th.height + 6
        // Stats
        var sx = x0
        let sh = FastLabel.lineHeight(stats[0].font!)
        for l in stats where !l.isHidden {
            let lw = PLText.fit(l).width
            l.frame = NSRect(x: sx - 2, y: y, width: lw, height: sh)
            sx += lw - 5 + s3
        }
        y += sh + 6 + 2
        // Actions: labels when they all fit, icons otherwise.
        var labels = true
        func total() -> CGFloat { actionButtons.reduce(0) { $0 + $1.intrinsicContentSize.width } + CGFloat(max(0, actionButtons.count - 1)) * s2 }
        for b in actionButtons { b.showsLabel = true }
        if total() > colW { labels = false; for b in actionButtons { b.showsLabel = false } }
        _ = labels
        var ax = x0
        for b in actionButtons {
            let s = b.intrinsicContentSize
            b.frame = NSRect(x: ax, y: y, width: s.width, height: s.height)
            ax += s.width + s2
        }
        y += 22
        return max(s3 + 92, y) + s3
    }
}

// MARK: - pieces

@MainActor @Observable final class PLTagFilterBox {
    var filter = TrackFilter()
}

final class PLFlippedView: NSView {
    override var isFlipped: Bool { true }
}

/// A SwiftUI region in the AppKit screen (low-frequency editors). Sized by frames; `onSize` when its content's
/// ideal size changes (the smart editor grows with its rules).
@MainActor final class PLHostingView: NSHostingView<AnyView?> {
    var onSize: (() -> Void)?
    convenience init() {
        self.init(rootView: nil)
        sizingOptions = []
        safeAreaRegions = []
        autoresizingMask = []
    }
    func fit(width: CGFloat) -> CGFloat {
        guard let v = rootView else { return 0 }
        let m = NSHostingController(rootView: v)   // low frequency (the smart editor): a throwaway measurer
        return ceil(m.sizeThatFits(in: CGSize(width: width, height: 10_000)).height)
    }
    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
    override func invalidateIntrinsicContentSize() { onSize?() }
}

@MainActor enum PLText {
    static func attributed(_ s: String, font: NSFont, color: NSColor, tracking: CGFloat = 0, uppercase: Bool = false) -> NSAttributedString {
        NSAttributedString(string: uppercase ? s.uppercased() : s, attributes: [.font: font, .foregroundColor: color, .kern: tracking])
    }
    static func label(_ s: String, _ size: CGFloat, color: NSColor, tracking: CGFloat) -> NSTextField {
        let l = NSTextField(labelWithString: "")
        l.font = Typo.nsLabel(size)
        l.textColor = color
        l.lineBreakMode = .byTruncatingTail
        l.maximumNumberOfLines = 1
        l.cell?.truncatesLastVisibleLine = true
        objc_setAssociatedObject(l, &trackingKey, tracking as NSNumber, .OBJC_ASSOCIATION_RETAIN)
        set(l, s, uppercase: true)
        return l
    }
    static func set(_ l: NSTextField, _ s: String, uppercase: Bool) {
        let t = (objc_getAssociatedObject(l, &trackingKey) as? NSNumber).map { CGFloat($0.doubleValue) } ?? 0
        let a = NSMutableAttributedString(attributedString: attributed(s, font: l.font ?? Typo.nsLabel(10), color: l.textColor ?? NSTokens.muted,
                                                                         tracking: t, uppercase: uppercase))
        let p = NSMutableParagraphStyle(); p.lineBreakMode = .byTruncatingTail
        a.addAttribute(.paragraphStyle, value: p, range: NSRange(location: 0, length: a.length))
        if l.attributedStringValue != a { l.attributedStringValue = a }
    }
    nonisolated(unsafe) static var trackingKey = 0
    /// A one-line label's size from its attributed string (kerning included), plus the field's 2 pt insets.
    static func fit(_ l: NSTextField) -> NSSize {
        let s = l.attributedStringValue.length > 0 ? l.attributedStringValue.size() : NSAttributedString(string: l.stringValue, attributes: [.font: l.font as Any]).size()
        return NSSize(width: ceil(s.width) + 5, height: FastLabel.lineHeight(l.font ?? Typo.nsBody(12)))
    }
    static func body(_ s: String, _ size: CGFloat, color: NSColor, weight: NSFont.Weight = .regular) -> NSTextField {
        let l = NSTextField(labelWithString: s)
        l.font = Typo.nsBody(size, weight: weight)
        l.textColor = color
        l.lineBreakMode = .byTruncatingTail
        l.maximumNumberOfLines = 1
        return l
    }
    static func mono() -> NSTextField {
        let l = NSTextField(labelWithString: "")
        l.font = Typo.nsMono(11)
        l.textColor = NSTokens.muted
        return l
    }
}

/// The playlist's name: Michroma, uppercase, bright, with the sign-blue glow. Double-click renames.
final class PLTitleLabel: NSTextField {
    var onDoubleClick: (() -> Void)?
    private var raw = ""
    convenience init() {
        self.init(labelWithString: "")
        font = Typo.nsDisplay(19)
        textColor = NSTokens.hi
        lineBreakMode = .byTruncatingTail
        maximumNumberOfLines = 1
        wantsLayer = true
        let sh = NSShadow()
        sh.shadowColor = NSTokens.sign.withAlphaComponent(0.55)
        sh.shadowBlurRadius = 8
        sh.shadowOffset = .zero
        shadow = sh
    }
    func set(_ s: String) {
        guard s != raw else { return }
        raw = s
        let p = NSMutableParagraphStyle(); p.lineBreakMode = .byTruncatingTail
        attributedStringValue = NSAttributedString(string: s.uppercased(), attributes: [
            .font: font!, .foregroundColor: NSTokens.hi, .kern: 1.2, .paragraphStyle: p])
        setAccessibilityLabel(s)
    }
    override func mouseDown(with e: NSEvent) {
        if e.clickCount == 2 { onDoubleClick?(); return }
        super.mouseDown(with: e)
    }
}

final class PLRenameField: NSTextField {
    var initial = ""
    convenience init() {
        self.init(frame: .zero)
        isEditable = true; isSelectable = true; isBordered = false
        drawsBackground = true
        backgroundColor = NSColor(Tokens.ink)
        textColor = NSTokens.hi
        font = Typo.nsBody(12.5, weight: .medium)
        focusRingType = .none
        wantsLayer = true
        layer?.borderColor = NSTokens.sign.cgColor
        layer?.borderWidth = 1
        layer?.cornerRadius = Tokens.radius
        usesSingleLineMode = true
        lineBreakMode = .byClipping
        setAccessibilityLabel(PLS.rename)
    }
}

/// A flat button drawn like SwiftUI's FlatButtonStyle (title + symbol, uppercase Exo 2) or IconButton (symbol only).
@MainActor final class PLButton: NSButton {
    enum Look { case flat(FlatKind), icon(CGFloat) }
    let look: Look
    let symbol: String?
    var handler: (() -> Void)?
    var active = false { didSet { if active != oldValue { needsDisplay = true } } }
    /// Flat buttons: false shows the symbol only (narrow windows), with the title as tooltip / accessibility label.
    var showsLabel = true { didSet { if showsLabel != oldValue { invalidateIntrinsicContentSize(); needsDisplay = true } } }
    private var hover = false { didSet { if hover != oldValue { needsDisplay = true } } }
    private var tracking: NSTrackingArea?
    private var titleText: NSAttributedString?
    private var cachedImage: (NSColor, NSImage)?

    /// `label: false` draws SwiftUI's `FlatButton` (9 pt symbol, 6 pt gap) instead of a `Label` in FlatButtonStyle.
    private var gap: CGFloat = 8
    private var flatIconSize: CGFloat = 10
    init(title: String, icon: String?, kind: FlatKind, label: Bool = true) {
        look = .flat(kind); symbol = icon
        if !label { gap = 6; flatIconSize = 9 }
        super.init(frame: .zero)
        setup(title)
    }
    init(icon: String, size: CGFloat) {
        look = .icon(size); symbol = icon
        super.init(frame: .zero)
        setup("")
    }
    required init?(coder: NSCoder) { fatalError() }
    private func setup(_ t: String) {
        title = t
        isBordered = false
        bezelStyle = .regularSquare
        setButtonType(.momentaryChange)
        target = self
        action = #selector(fire)
        focusRingType = .none
        if !t.isEmpty { setAccessibilityLabel(t) }
    }
    @objc private func fire() { handler?() }
    override var isEnabled: Bool { didSet { if isEnabled != oldValue { needsDisplay = true } } }

    private var labelFont: NSFont { Typo.nsLabel(10) }
    private var attributed: NSAttributedString {
        if let t = titleText, t.string == title.uppercased() { return t }
        let a = NSAttributedString(string: title.uppercased(), attributes: [.font: labelFont, .kern: 1.0])
        titleText = a
        return a
    }
    private func symbolImage(_ size: CGFloat, _ weight: NSFont.Weight) -> NSImage? {
        guard let symbol else { return nil }
        return PKFont.symbol(symbol, size, weight)   // one shared image per symbol, kept: what the tint cache needs
    }
    private lazy var flatSymbol: NSImage? = symbolImage(flatIconSize, .semibold)
    private lazy var iconSymbol: NSImage? = { if case .icon(let s) = look { return symbolImage(s, .medium) }; return nil }()

    override var intrinsicContentSize: NSSize {
        switch look {
        case .icon(let s): return NSSize(width: s + 16, height: s + 14)
        case .flat:
            var w: CGFloat = 16
            if let i = flatSymbol { w += i.size.width }
            if showsLabel && !title.isEmpty { w += ceil(attributed.size().width) + (flatSymbol != nil ? gap : 0) }
            return NSSize(width: ceil(w), height: 22)
        }
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let t = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(t); tracking = t
    }
    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false }

    /// [r31] Rasterized once per colour: tinting the symbol again on every draw was a fifth of a right-click in the list.
    private func tinted(_ img: NSImage, _ c: NSColor) -> NSImage { PKDraw.tinted(img, c) }
    /// The resting picture's symbol, ahead of the first draw.
    func warm() {
        guard case .flat(let kind) = look, let i = flatSymbol else { return }
        let c: NSColor
        switch kind {
        case .primary: c = .white
        case .danger: c = NSColor(Tokens.danger)
        case .ghost: c = NSTokens.muted
        case .outline: c = NSTokens.tube
        }
        _ = PKDraw.tinted(i, c.withAlphaComponent(isEnabled ? 1 : 0.4))
    }

    override func draw(_ dirtyRect: NSRect) {
        let pressed = isHighlighted
        let alpha: CGFloat
        switch look {
        case .icon:
            alpha = isEnabled ? 1 : 0.35
            if hover { NSColor(Tokens.tint(0.06)).withAlphaComponent(0.06 * alpha).setFill(); NSBezierPath(roundedRect: bounds, xRadius: Tokens.radius, yRadius: Tokens.radius).fill() }
            let fg = active ? NSTokens.sign : hover ? NSTokens.hi : NSTokens.muted
            if let i = iconSymbol {
                let img = tinted(i, fg.withAlphaComponent(alpha))
                img.draw(in: NSRect(x: (bounds.width - i.size.width) / 2, y: (bounds.height - i.size.height) / 2, width: i.size.width, height: i.size.height))
            }
        case .flat(let kind):
            alpha = isEnabled ? 1 : 0.4
            let fg: NSColor, fill: NSColor, border: NSColor
            switch kind {
            case .primary:
                fg = .white
                fill = pressed ? NSTokens.sign.withAlphaComponent(0.7) : hover ? NSTokens.sign.withAlphaComponent(0.85) : NSTokens.sign
                border = .clear
            case .danger:
                fg = NSColor(Tokens.danger)
                fill = hover || pressed ? NSColor(Tokens.danger).withAlphaComponent(0.2) : .clear
                border = NSColor(Tokens.danger).withAlphaComponent(0.6)
            case .ghost:
                fg = active || hover ? NSTokens.hi : NSTokens.muted
                fill = pressed ? NSColor(Tokens.tint(0.1)) : hover ? NSColor(Tokens.tint(0.06)) : .clear
                border = .clear
            case .outline:
                fg = active || hover ? NSTokens.hi : NSTokens.tube
                fill = active ? NSTokens.sign.withAlphaComponent(pressed ? 0.34 : 0.24)
                    : pressed ? NSTokens.tube.withAlphaComponent(0.16) : hover ? NSTokens.tube.withAlphaComponent(0.1) : .clear
                border = active ? NSTokens.sign : NSTokens.tube.withAlphaComponent(hover ? 0.6 : 0.32)
            }
            let r = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: Tokens.radius, yRadius: Tokens.radius)
            fill.withAlphaComponent(fill.alphaComponent * alpha).setFill(); r.fill()
            if border.alphaComponent > 0 { border.withAlphaComponent(border.alphaComponent * alpha).setStroke(); r.lineWidth = 1; r.stroke() }
            var x: CGFloat = 8
            let c = fg.withAlphaComponent(alpha)
            if let i = flatSymbol {
                let img = tinted(i, c)
                img.draw(in: NSRect(x: x, y: (bounds.height - i.size.height) / 2, width: i.size.width, height: i.size.height))
                x += i.size.width + gap
            }
            if showsLabel && !title.isEmpty {
                let a = NSMutableAttributedString(attributedString: attributed)
                a.addAttribute(.foregroundColor, value: c, range: NSRange(location: 0, length: a.length))
                let s = a.size()
                a.draw(at: NSPoint(x: x, y: (bounds.height - s.height) / 2))
            }
        }
    }
    override var isFlipped: Bool { true }
}

/// Drag to resize the pane on its left (or right: `leftPane = false`); double-click resets. 1 pt line, 7 pt grab.
@MainActor final class PLDividerView: NSView {
    let line = ShellLine()
    var width: () -> Double = { 280 }
    var setLive: (Double) -> Void = { _ in }
    var commit: (Double) -> Void = { _ in }
    var range: ClosedRange<Double> = 240...560
    var defaultWidth: Double = 280
    var leftPane = true
    private var start: (x: CGFloat, w: Double)?
    private var last: Double?
    private var hover = false { didSet { tint() } }
    private var tracking: NSTrackingArea?
    override init(frame: NSRect) {
        super.init(frame: frame)
        addSubview(line)
        setAccessibilityElement(true)
        setAccessibilityRole(.splitter)
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }
    override func layout() { super.layout(); line.frame = CGRect(x: 3, y: 0, width: 1, height: bounds.height) }
    override func resetCursorRects() { addCursorRect(bounds, cursor: .resizeLeftRight) }
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let t = NSTrackingArea(rect: bounds, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(t); tracking = t
    }
    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false }
    override func mouseDown(with e: NSEvent) {
        if e.clickCount == 2 { commit(defaultWidth); return }
        start = (e.locationInWindow.x, min(max(width(), range.lowerBound), range.upperBound)); last = nil
        tint()
    }
    override func mouseDragged(with e: NSEvent) {
        guard let s = start else { return }
        let d = Double(e.locationInWindow.x - s.x) * (leftPane ? 1 : -1)
        let w = min(max(s.w + d, range.lowerBound), range.upperBound)
        if w != last { last = w; setLive(w) }
    }
    override func mouseUp(with e: NSEvent) {
        if start != nil, let last { commit(last) }
        start = nil; last = nil; tint()
    }
    private func tint() {
        line.layer?.backgroundColor = (hover || start != nil ? NSTokens.sign.withAlphaComponent(0.6) : NSTokens.line).cgColor
    }
}

/// A 2×2 mosaic of the first four different covers (one cover when fewer); art decoded off main and cached.
@MainActor final class PLCoverView: NSView {
    private let tiles = (0..<4).map { _ in CALayer() }
    private let placeholder = NSImageView()
    private var ids: [String] = []
    private var tasks: [Task<Void, Never>] = []
    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.cornerRadius = Tokens.radius
        layer?.masksToBounds = true
        for t in tiles { t.contentsGravity = .resizeAspectFill; t.masksToBounds = true; t.backgroundColor = NSTokens.raised.cgColor; layer?.addSublayer(t) }
        placeholder.image = NSImage(systemSymbolName: "music.note.list", accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: 92 * 0.32, weight: .light))
        placeholder.contentTintColor = NSTokens.faint
        placeholder.imageAlignment = .alignCenter
        placeholder.wantsLayer = true
        placeholder.layer?.borderColor = NSTokens.line.cgColor
        placeholder.layer?.borderWidth = 1
        addSubview(placeholder)
        setAccessibilityElement(false)
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }
    func set(ids all: [String], art: ArtCache) {
        var seen = Set<String>(), d: [String] = []
        for i in all where !seen.contains(i) { seen.insert(i); d.append(i); if d.count == 4 { break } }
        guard d != ids else { return }
        ids = d
        tasks.forEach { $0.cancel() }; tasks = []
        placeholder.isHidden = !d.isEmpty
        let n = d.count >= 4 ? 4 : min(d.count, 1)
        let scale = window?.backingScaleFactor ?? 2
        let px = Int((n == 4 ? 46 : 92) * scale)
        for (k, t) in tiles.enumerated() {
            t.isHidden = k >= n
            t.contents = nil
            t.contentsScale = scale
            guard k < n else { continue }
            let id = d[k]
            if let hit = art.cached(id, pixels: px) { t.contents = hit; continue }
            let side: CGFloat = n == 4 ? 46 : 92
            t.contents = PLNoteArt.image(side, scale: scale)   // ArtView's placeholder until (unless) the art comes
            tasks.append(Task { @MainActor [weak self] in
                let img = await art.image(id, pixels: px)
                guard !Task.isCancelled, let self, self.ids.indices.contains(k), self.ids[k] == id else { return }
                t.contents = img ?? PLNoteArt.image(side, scale: scale)
            })
        }
        needsLayout = true
    }
    override func layout() {
        super.layout()
        CATransaction.begin(); CATransaction.setDisableActions(true)
        let n = ids.count >= 4 ? 4 : 1
        let h = bounds.width / 2
        for (k, t) in tiles.enumerated() {
            t.frame = n == 4 ? CGRect(x: CGFloat(k % 2) * h, y: CGFloat(k / 2) * h, width: h, height: h) : bounds
        }
        CATransaction.commit()
        placeholder.frame = bounds
    }
}

/// The info lines under the header (rekordbox / mirror / off-map / smart rules), each with an ⓘ.
@MainActor final class PLHintsView: NSView {
    private(set) var lines: [String] = []
    private var labels: [NSTextField] = []
    private var icons: [NSImageView] = []
    override var isFlipped: Bool { true }
    func set(_ l: [String]) {
        guard l != lines else { return }
        lines = l
        while labels.count < l.count {
            let t = NSTextField(wrappingLabelWithString: "")
            t.font = Typo.nsBody(11); t.textColor = NSTokens.muted
            t.isSelectable = false
            t.lineBreakMode = .byWordWrapping
            t.cell?.truncatesLastVisibleLine = true
            addSubview(t); labels.append(t)
            let i = NSImageView()
            i.image = NSImage(systemSymbolName: "info.circle", accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: 10, weight: .regular))
            i.contentTintColor = NSColor(Tokens.cyan)
            addSubview(i); icons.append(i)
        }
        for (k, t) in labels.enumerated() {
            t.isHidden = k >= l.count; icons[k].isHidden = k >= l.count
            if k < l.count { t.stringValue = l[k]; t.toolTip = l[k] }
        }
    }
    /// Places the lines for this width; returns the height (bottom padding s3).
    func layout(width: CGFloat, short: Bool) -> CGFloat {
        var y: CGFloat = 0
        let x = Tokens.s4 + 12 + 6
        let w = max(0, width - x - Tokens.s4)
        for (k, t) in labels.enumerated() where k < lines.count {
            t.maximumNumberOfLines = short ? 2 : 0
            let h = ceil(t.cell?.cellSize(forBounds: NSRect(x: 0, y: 0, width: w, height: short ? 30 : 10_000)).height ?? 14)
            t.preferredMaxLayoutWidth = w
            t.frame = NSRect(x: x - 2, y: y, width: w + 4, height: h)
            icons[k].frame = NSRect(x: Tokens.s4, y: y + 1, width: 12, height: 13)
            y += h + 4
        }
        return y - 4 + Tokens.s3
    }
}

/// "n selected · Add to playlist · Remove n · Clear" over the table's bottom (sign-blue wash).
@MainActor final class PLSelectionBar: NSView {
    let line = ShellLine()
    let label = PLText.body("", 12, color: NSTokens.tube, weight: .medium)
    let add = PLButton(title: PLS.addToPlaylist, icon: "text.badge.plus", kind: .outline)
    let remove = PLButton(title: PLS.removeN(1), icon: "minus.circle", kind: .danger, label: false)
    let clear = PLButton(title: PLS.clear, icon: nil, kind: .ghost, label: false)
    private var count = -1
    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.backgroundColor = NSTokens.sign.withAlphaComponent(0.08).cgColor
        for v in [line, label, add, remove, clear] as [NSView] { addSubview(v) }
        remove.toolTip = PLS.removeFromPlaylist + "  (⌫)"
        clear.toolTip = PLS.clear + "  (Esc)"
        add.toolTip = PLS.addToPlaylist
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }
    func configure(count n: Int, editable: Bool) {
        remove.isHidden = !editable
        guard n != count else { return }
        count = n
        label.stringValue = PLS.selected(n)
        remove.title = PLS.removeN(n)
        remove.setAccessibilityLabel(PLS.removeN(n))
        remove.invalidateIntrinsicContentSize()
        needsLayout = true
    }
    override func layout() {
        super.layout()
        let line = 1 / (window?.backingScaleFactor ?? 2)
        self.line.frame = NSRect(x: 0, y: 0, width: bounds.width, height: line)
        let mid = line + 18
        var x = bounds.width - Tokens.s4
        for b in [clear, remove, add] where !b.isHidden {
            let s = b.intrinsicContentSize
            b.frame = NSRect(x: x - s.width, y: mid - s.height / 2, width: s.width, height: s.height)
            x = b.frame.minX - Tokens.s2
        }
        let lh = FastLabel.lineHeight(label.font!)
        label.frame = NSRect(x: Tokens.s4, y: mid - lh / 2, width: max(0, x - Tokens.s4), height: lh)
    }
}

/// EmptyState in AppKit: glowing symbol, uppercase title, message, optional primary action.
@MainActor final class PLEmptyView: NSView {
    let icon = NSImageView()
    let title = PLText.label("", 13, color: NSTokens.tube, tracking: 1.6)
    let message = NSTextField(wrappingLabelWithString: "")
    let action = PLButton(title: "", icon: nil, kind: .primary, label: false)
    private var run: (() -> Void)?
    override init(frame: NSRect) {
        super.init(frame: frame)
        icon.contentTintColor = NSTokens.sign
        icon.wantsLayer = true
        icon.shadow = { let s = NSShadow(); s.shadowColor = NSTokens.sign.withAlphaComponent(0.6); s.shadowBlurRadius = 10; s.shadowOffset = .zero; return s }()
        message.font = Typo.nsBody(12.5); message.textColor = NSTokens.muted; message.alignment = .center
        message.isSelectable = false
        for v in [icon, title, message, action] as [NSView] { addSubview(v) }
        action.handler = { [weak self] in self?.run?() }
        title.alignment = .center
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }
    private var key = ""
    func set(_ t: String, symbol: String, message m: String, action a: String?, run: (() -> Void)?) {
        self.run = run
        let k = t + symbol + m + (a ?? "")
        guard k != key else { return }
        key = k
        icon.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: 26, weight: .light))
        PLText.set(title, t, uppercase: true)
        message.stringValue = m
        message.isHidden = m.isEmpty
        action.isHidden = a == nil
        action.title = a ?? ""
        action.setAccessibilityLabel(a ?? "")
        action.invalidateIntrinsicContentSize()
        needsLayout = true
    }
    override func layout() {
        super.layout()
        let b = bounds.insetBy(dx: Tokens.s8, dy: Tokens.s8)
        let iz = icon.image?.size ?? .zero
        let th = title.intrinsicContentSize.height
        let mw = min(380, b.width)
        let mh = message.isHidden ? 0 : ceil(message.cell?.cellSize(forBounds: NSRect(x: 0, y: 0, width: mw, height: 10_000)).height ?? 0)
        let ab = action.isHidden ? .zero : action.intrinsicContentSize
        var total = iz.height + Tokens.s3 + th
        if !message.isHidden { total += Tokens.s3 + mh }
        if !action.isHidden { total += Tokens.s3 + Tokens.s1 + ab.height }
        var y = b.minY + max(0, (b.height - total) / 2)
        icon.frame = NSRect(x: b.midX - iz.width / 2, y: y, width: iz.width, height: iz.height); y += iz.height + Tokens.s3
        // [swlib] Centred by its own width: an attributed text ignores the field's alignment (the title sat far left).
        let tw = min(b.width, PLText.fit(title).width)
        title.frame = NSRect(x: (b.midX - tw / 2).rounded(), y: y, width: tw, height: th); y += th
        if !message.isHidden { y += Tokens.s3; message.frame = NSRect(x: b.midX - mw / 2, y: y, width: mw, height: mh); y += mh }
        if !action.isHidden { y += Tokens.s3 + Tokens.s1; action.frame = NSRect(x: b.midX - ab.width / 2, y: y, width: ab.width, height: ab.height) }
    }
}

/// An empty playlist: a big drop zone that says what to do (lights up for songs).
@MainActor final class PLDropZone: NSView {
    let icon = NSImageView()
    let title = NSTextField(labelWithString: "")
    let message = NSTextField(wrappingLabelWithString: "")
    let libraryButton = PLButton(title: L("library"), icon: "books.vertical", kind: .outline, label: false)
    let treeButton = PLButton(title: PLS.openTree, icon: "point.3.connected.trianglepath.dotted", kind: .outline, label: false)
    private let border = CAShapeLayer()
    var accepts: () -> Bool = { false }
    var perform: ([String]) -> Void = { _ in }
    private var editable = false
    private var targeted = false { didSet { if targeted != oldValue { restyle() } } }
    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        border.fillColor = nil
        border.lineWidth = 1
        border.lineDashPattern = [5, 4]
        layer?.addSublayer(border)
        title.font = Typo.nsDisplay(13)
        title.textColor = NSTokens.hi
        title.alignment = .center
        title.shadow = { let s = NSShadow(); s.shadowColor = NSTokens.sign.withAlphaComponent(0.55); s.shadowBlurRadius = 8; s.shadowOffset = .zero; return s }()
        message.font = Typo.nsBody(12); message.textColor = NSTokens.muted; message.alignment = .center; message.isSelectable = false
        icon.wantsLayer = true
        for v in [icon, title, message, libraryButton, treeButton] as [NSView] { addSubview(v) }
        registerForDraggedTypes([TrackDrag.pasteboardType])
        restyle()
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }
    func configure(editable e: Bool) {
        editable = e
        let t = NSMutableAttributedString(attributedString: PLText.attributed(e ? PLS.dragSongsHere : PLS.readOnly, font: title.font!, color: NSTokens.hi, tracking: 1.2, uppercase: true))
        let ps = NSMutableParagraphStyle(); ps.alignment = .center
        t.addAttribute(.paragraphStyle, value: ps, range: NSRange(location: 0, length: t.length))
        title.attributedStringValue = t   // centred in the string itself (an attributed value ignores the field's alignment)
        message.stringValue = e ? PLS.emptyHow : L("plEmpty")
        libraryButton.isHidden = !e; treeButton.isHidden = !e
        needsLayout = true
    }
    private func restyle() {
        icon.image = NSImage(systemSymbolName: targeted ? "arrow.down.circle.fill" : "arrow.down.circle", accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: 34, weight: .light))
        icon.contentTintColor = targeted ? NSTokens.sign : NSTokens.faint
        icon.shadow = targeted ? { let s = NSShadow(); s.shadowColor = NSTokens.sign; s.shadowBlurRadius = 8; s.shadowOffset = .zero; return s }() : nil
        layer?.backgroundColor = targeted ? NSTokens.sign.withAlphaComponent(0.08).cgColor : nil
        border.strokeColor = (targeted ? NSTokens.sign : NSTokens.line.withAlphaComponent(0.6)).cgColor
    }
    override func layout() {
        super.layout()
        let r = bounds.insetBy(dx: Tokens.s4 + 0.5, dy: Tokens.s4 + 0.5)
        border.frame = bounds
        border.path = CGPath(roundedRect: r, cornerWidth: Tokens.radius, cornerHeight: Tokens.radius, transform: nil)
        let iz = icon.image?.size ?? .zero
        let th = title.intrinsicContentSize.height
        let mw = min(420, bounds.width - 2 * Tokens.s8)
        let mh = ceil(message.cell?.cellSize(forBounds: NSRect(x: 0, y: 0, width: mw, height: 10_000)).height ?? 0)
        let lb = libraryButton.intrinsicContentSize, tb = treeButton.intrinsicContentSize
        // Short boxes drop the buttons, then the message, rather than spill past the dashed border.
        let room = bounds.height - 2 * Tokens.s4 - 2 * Tokens.s2
        var showButtons = editable, showMessage = true, showIcon = true
        func total() -> CGFloat {
            (showIcon ? iz.height + Tokens.s3 : 0) + th + (showMessage ? Tokens.s3 + mh : 0) + (showButtons ? Tokens.s3 + Tokens.s1 + lb.height : 0)
        }
        if total() > room { showButtons = false }
        if total() > room { showMessage = false }
        if total() > room { showIcon = false }
        libraryButton.isHidden = !showButtons; treeButton.isHidden = !showButtons; message.isHidden = !showMessage; icon.isHidden = !showIcon
        var y = max(0, (bounds.height - total()) / 2)
        icon.frame = NSRect(x: bounds.midX - iz.width / 2, y: y, width: iz.width, height: iz.height)
        if showIcon { y += iz.height + Tokens.s3 }
        title.frame = NSRect(x: 0, y: y, width: bounds.width, height: th); y += th + Tokens.s3
        message.frame = NSRect(x: bounds.midX - mw / 2, y: y, width: mw, height: mh); y += mh
        if showButtons {
            y += Tokens.s3 + Tokens.s1
            let w = lb.width + Tokens.s2 + tb.width
            libraryButton.frame = NSRect(x: bounds.midX - w / 2, y: y, width: lb.width, height: lb.height)
            treeButton.frame = NSRect(x: libraryButton.frame.maxX + Tokens.s2, y: y, width: tb.width, height: tb.height)
        }
    }
    private func ok(_ info: NSDraggingInfo) -> Bool { accepts() && !TrackDrag.ids(from: info.draggingPasteboard).isEmpty }
    override func draggingEntered(_ info: NSDraggingInfo) -> NSDragOperation { targeted = ok(info); return targeted ? .copy : [] }
    override func draggingUpdated(_ info: NSDraggingInfo) -> NSDragOperation { targeted ? .copy : [] }
    override func draggingExited(_ info: NSDraggingInfo?) { targeted = false }
    override func performDragOperation(_ info: NSDraggingInfo) -> Bool {
        targeted = false
        guard accepts() else { return false }
        let ids = TrackDrag.ids(from: info.draggingPasteboard)
        guard !ids.isEmpty else { return false }
        perform(ids)
        return true
    }
}

extension Array where Element == Track {
    /// Same storage (no element compare): the library's array wasn't replaced.
    func isIdentical(to other: [Track]) -> Bool {
        count == other.count && withUnsafeBufferPointer { a in other.withUnsafeBufferPointer { b in a.baseAddress == b.baseAddress } }
    }
}

/// [akplaylists] The first NSTableView / TrackTableController in the process costs ~90 ms (AppKit's table, header and
/// scroller machinery loading, first draw). Paid once at launch, before the first window is shown: one throwaway
/// track table made, laid out and drawn off screen, so even a visit before the Playlists prewarm is cheap.
@MainActor enum PLLaunchWarm {
    static var ms = 0.0
    static func run() {
        if PlaylistsRootView.trace { setvbuf(stdout, nil, _IONBF, 0) }   // traces survive a snapshot's exit
        let t0 = CACurrentMediaTime()
        let size = NSSize(width: 800, height: 200)
        let w = NSWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.borderless], backing: .buffered, defer: true)
        w.isReleasedWhenClosed = false
        w.alphaValue = 0
        w.ignoresMouseEvents = true
        let box = TrackTableController(TrackTableSpec(columns: [.index, .liked, .title, .artist, .bpm, .key, .time]))
        let root = PLFlippedView(frame: NSRect(origin: .zero, size: size))
        box.view.frame = root.bounds
        root.addSubview(box.view)
        w.contentView = root
        root.layoutSubtreeIfNeeded()
        if let rep = root.bitmapImageRepForCachingDisplay(in: root.bounds) { root.cacheDisplay(in: root.bounds, to: rep) }
        w.contentView = nil
        w.close()
        ms = (CACurrentMediaTime() - t0) * 1000
        if PlaylistsRootView.trace { FileHandle.standardError.write(Data(String(format: "[pl] launch warm %.1f ms\n", ms).utf8)) }
    }
}

/// [akplaylists] SwiftUI ArtView's placeholder as an image: the raised tile with a light music note (32 % of the side)
/// in the faint colour. Cached per size.
@MainActor enum PLNoteArt {
    private static var cache: [String: CGImage] = [:]
    static func image(_ side: CGFloat, scale: CGFloat) -> CGImage? {
        let key = "\(side)@\(scale)"
        if let c = cache[key] { return c }
        let px = Int(side * scale)
        guard px > 0, let ctx = CGContext(data: nil, width: px, height: px, bitsPerComponent: 8, bytesPerRow: 0,
                                          space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        ctx.scaleBy(x: scale, y: scale)
        ctx.setFillColor(NSTokens.raised.cgColor)
        ctx.fill(CGRect(x: 0, y: 0, width: side, height: side))
        let g = NSGraphicsContext(cgContext: ctx, flipped: false)
        NSGraphicsContext.saveGraphicsState(); NSGraphicsContext.current = g
        if let sym = NSImage(systemSymbolName: "music.note", accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: side * 0.32, weight: .light).applying(.init(paletteColors: [NSTokens.faint]))) {
            let sz = sym.size
            sym.draw(in: NSRect(x: (side - sz.width) / 2, y: (side - sz.height) / 2, width: sz.width, height: sz.height))
        }
        NSGraphicsContext.restoreGraphicsState()
        let img = ctx.makeImage()
        cache[key] = img
        return img
    }
}

