import AppKit
import SummitObjC
import SummitKit
import SummitUI
import SwiftUI

/// [aklight] The Lighting screen's side panel in AppKit: the Tracks / Light shows / Pixel bars tabs and the jobs badge
/// as SwiftUI leaves at their own size, the Light shows table placed directly (no SwiftUI above it), the browser's
/// playlist menu as a leaf, and the rest (the shows panel's header and filter, the browser pane, the pixel-bar panel)
/// in hosting views of their own.
///
/// Dragging the divider resizes the panel live: the table and the leaves move; the hosting views whose layout
/// depends on the width keep theirs while the drag moves and take the new one when it pauses (0.12 s) or ends, so a
/// drag step runs no SwiftUI layout.
@MainActor final class LightPanelView: NSView {
    private let wrap: (AnyView) -> AnyView
    private var m: LightModel { LightModel.shared }
    // Made with the tab that uses them (each costs a pass of its own: the screen's prebuild keeps passes short).
    private lazy var browserState = PerformBrowserState()
    private lazy var shows = LightShowsTableController()

    private var tabs: LSegmented?
    private var pixelStage: LightPanelStage?
    private var showsStage: LightPanelStage?
    private var badge: KeptHostingView?
    private let badgeLine = ShellLine(color: NSTokens.lineSoft)
    /// Built one part per main-thread pass (`buildSteps`, run by LightScreenView): the shown tab waits until the last.
    private var staging = true
    private let tabsLine = ShellLine(color: NSTokens.lineSoft)
    private let content = LFlippedView()
    private let showsBg = NSView()

    // Tracks
    private var browserHeader: LBrowserHeaderView?
    private let browserLine = ShellLine(color: NSTokens.lineSoft)
    private var browserPane: PerformBrowserPaneView?
    // Light shows
    private var showsTop: LLeafHost?
    private var showsEmpty: KeptHostingView?
    private var showsBottom: LLeafHost?
    // Pixel bars
    private var pixels: KeptHostingView?
    // Rig
    private var rig: KeptHostingView?

    var narrow = false { didSet { if narrow != oldValue { applied = nil; needsLayout = true } } }
    /// The divider is being dragged: width-dependent hosts wait (see the type's comment).
    var live = false {
        didSet {
            guard live != oldValue else { return }
            needsLayout = true
            // The browser table saves its column widths to the standard defaults on every resize, and any write there
            // re-evaluates every @AppStorage view in the window (~170 bodies a step): not while the divider moves.
        }
    }
    /// The width the width-dependent hosts were given (nil = give it now).
    private var applied: CGFloat?
    private var settle = 0

    private var observation: ShellObservation?
    private var bannerObservation: ShellObservation?
    private var bannerShown = false
    private var defaultsToken: NSObjectProtocol?
    private var shownSide: String?

    override var isFlipped: Bool { true }

    private weak var app: AppModel?

    init(app: AppModel, wrap: @escaping (AnyView) -> AnyView) {
        self.app = app
        self.wrap = wrap
        super.init(frame: .zero)
        wantsLayer = true
        layer?.backgroundColor = NSTokens.bg.cgColor
        content.wantsLayer = true
        content.layer?.masksToBounds = true
        showsBg.wantsLayer = true
        showsBg.layer?.backgroundColor = NSColor(Tokens.panel.opacity(0.35)).cgColor
        addSubview(content)
        content.addSubview(showsBg)
        addSubview(tabsLine)
        badgeLine.isHidden = true
        addSubview(badgeLine)
        uiAnchor("light.panel")
        observation = ShellObservation(read: { [weak self] in
            _ = self?.m.snapshotSide
            _ = LightShowsListState.shared.sorting; _ = LightShowsListState.shared.isEmpty
        }, apply: { [weak self] in self?.shownSide = nil; self?.sideChanged() })
        bannerObservation = ShellObservation(read: { [weak self] in
            _ = self?.m.generateBanner
        }, apply: { [weak self] in
            guard let self else { return }
            let shown = self.m.generateBanner != nil
            if shown != self.bannerShown { self.bannerShown = shown; self.needsLayout = true }
        })
        defaultsToken = MainDefaults.observe { [weak self] in self?.sideChanged() }   // [int] any thread may write defaults
    }
    required init?(coder: NSCoder) { fatalError() }
    deinit { if let defaultsToken { NotificationCenter.default.removeObserver(defaultsToken) } }

    private func leaf(_ v: some View, in parent: NSView) -> LLeafHost {
        let h = LLeafHost(rootView: wrap(AnyView(v)))
        h.sizingOptions = [.intrinsicContentSize]
        h.safeAreaRegions = []
        h.autoresizingMask = []
        h.onSize = { [weak self] in self?.needsLayout = true }
        parent.addSubview(h)
        return h
    }
    /// [r33] The host in this frame (AppKit builds the window's layer tree again), its contents in the next.
    private func hostSoon<V: View>(_ v: @escaping @MainActor () -> V) -> KeptHostingView {
        guard RowStage.live, window != nil else { return host(v()) }
        let h = host(Color.clear)
        SummitVeilActing(0.1)
        ShellRunLoop.after(0.012) { [weak self, weak h] in // ADR-0010
            guard let self, let h else { return }
            h.rootView = self.wrap(AnyView(v()))
        }
        return h
    }
    private func host(_ v: some View) -> KeptHostingView {
        let h = KeptHostingView(rootView: wrap(AnyView(v)))
        h.sizingOptions = []
        h.safeAreaRegions = []
        h.autoresizingMask = []
        content.addSubview(h)
        return h
    }

    private var side: String { m.snapshotSide ?? UserDefaults.standard.string(forKey: "light.side") ?? "tracks" }

    /// The panel's parts, one per main-thread pass (each a few ms: no pass the user can feel while decks play).
    typealias Step = (String, @MainActor (LightPanelView) -> Void)
    private func step(_ n: String, _ f: @escaping @MainActor (LightPanelView) -> Void) -> Step { (n, f) }
    var buildSteps: [Step] {
        var a: [Step] = [
            step("panel tabs", { p in p.buildTabs() }),
            step("panel badge", { p in
                let h = KeptHostingView(rootView: p.wrap(AnyView(LightJobsBanner { LightModel.shared.snapshotSide = nil; UserDefaults.standard.set("shows", forKey: "light.side") })))
                h.sizingOptions = []
                h.safeAreaRegions = []
                h.autoresizingMask = []
                h.isHidden = p.m.generateBanner == nil
                p.addSubview(h)
                p.badge = h
                p.needsLayout = true
            }),
            step("panel state", { p in if p.isTracks(p.side) { _ = p.browserState } }),
            step("panel header", { p in if p.isTracks(p.side) { p.buildHeader() } }),
            // [aklower] the pane in parts (PerformBrowserPaneView.buildSteps): added unplaced, then its model, menus,
            // field, and last its frame and first rows
            // [trims] made in one pass (its init: ~2 ms), added to the window (its first refresh) in the next: the two
            // together were the worst lighting part (3.1-4.7 ms).
            step("panel pane make", { p in if p.isTracks(p.side) { p.makePane(); p.noLayoutOnce = true } }),
            step("panel pane", { p in if p.isTracks(p.side) { p.buildPane(); p.noLayoutOnce = true } }),
        ]
        for k in 0..<PerformBrowserPaneView.buildStepCount {
            let f: @MainActor (LightPanelView) -> Void = { p in p.paneStep(k) }
            a.append(("panel pane \(k + 1)", f))
        }
        a.append(("panel tab", { p in p.staging = false; p.shownSide = nil; p.sideChanged() }))
        return a
    }

    /// [aklight] The Tracks / Light shows / Pixel bars tabs (`LightSideTabs` in AppKit: the compact segmented control).
    static let sides = ["tracks", "shows", "pixels", "rig"]   // [pixels]
    private func buildTabs() {
        let t = LSegmented([L("light.side.tracks", en: "Tracks"), L("light.side.shows", en: "Shows"), L("light.side.pixels", en: "Pixel bars"), L("light.side.rig", en: "Rig")])
        t.selected = Self.sides.firstIndex(of: side) ?? 0
        t.onPick = { [turn] k in turn.next { LightModel.shared.snapshotSide = nil; UserDefaults.standard.set(Self.sides[k], forKey: "light.side") } }
        t.trailing = -0.25   // as the stage strip's (same compact Segmented)
        addSubview(t); tabs = t; needsLayout = true
    }

    private func paneStep(_ k: Int) {
        guard browserPane != nil, let steps = paneSteps, k < steps.count else { return }
        // The panel's layout (the pane's frame) with the pane's own (its rows), then the rows drawn alone.
        if k == PerformBrowserPaneView.buildLayoutStep { layoutSubtreeIfNeeded() } else { noLayoutOnce = true }
        steps[k]()
    }

    private func isTracks(_ s: String) -> Bool { s != "shows" && s != "pixels" && s != "rig" }
    private func buildHeader() {
        guard browserHeader == nil else { return }
        let hv = LBrowserHeaderView(state: browserState, playlists: app?.playlists)
        hv.onSize = { [weak self] in self?.needsLayout = true }
        content.addSubview(hv)
        browserHeader = hv
        content.addSubview(browserLine)
        needsLayout = true
    }
    /// The pane's own build parts while staged; the build pass that ran one asks no panel layout (`noLayoutOnce`).
    fileprivate var paneSteps: [() -> Void]?
    var noLayoutOnce = false

    /// Made, not yet in the window (`buildPane` adds it).
    private var madePane: PerformBrowserPaneView?
    private func makePane() {
        guard browserPane == nil, madePane == nil else { return }
        // [aklower] Perform's AppKit browser pane (no playlists list here: the menu above picks the list)
        let pane = PerformBrowserPaneView(model: PerformModel.shared, state: browserState, registerAsCurrent: false)
        pane.launchLabel = "lighting panel pane"
        pane.sidebarShown = false
        pane.showsTitle = false   // as before (showTitle: false): the playlist menu above names the list
        pane.playOnActivate = true
        pane.app = app; pane.library = app?.library; pane.playlists = app?.playlists
        madePane = pane
    }
    private func buildPane() {
        guard browserPane == nil else { return }
        makePane()
        guard let pane = madePane else { return }
        madePane = nil
        if staging { paneSteps = pane.buildSteps() }   // placed by its last build step (no full first layout in the add pass)
        content.addSubview(pane)
        browserPane = pane
        needsLayout = true
    }

    /// [r36] The tabs not opened yet are made at idle, away with their picture: the first click on them drew everything.
    /// One page per call (true while more are left); the first call loads their data.
    private var loadedAhead = false
    func prebuild() -> Bool {
        guard RowStage.live, window != nil, !staging, shownSide != nil, content.bounds.width > 0 else { return false }
        func put(_ h: KeptHostingView) {
            h.frame = CGRect(x: 0, y: 0, width: applied ?? bounds.width, height: content.bounds.height)
            h.away(true)
            // A hidden page saves its updates up for the next click, which then paid for all of them (35 ms): each part
            // is laid out as it comes in.
            for k in 1...12 { ShellRunLoop.after(0.014 * Double(k)) { [weak h] in if let h, NSView.isVeiled(h) { h.layoutSubtreeIfNeeded() } } } // ADR-0010
        }
        if !loadedAhead {   // their data first: parts without data are empty, and the page then fills in one go
            loadedAhead = true
            LightRigModel.shared.loadSoon(); LightPixelModel.shared.loadSoon()
            return true
        }
        if rig == nil, building != "rig" {
            let h = hostSoon { LightRigPanel(stage: LightPanelStage(last: 5)) }; rig = h; put(h)
            return true
        }
        if pixels == nil, building != "pixels" {
            let st = LightPanelStage(last: 7); st.shown = false; pixelStage = st
            let h = hostSoon { LightPixelPanel(stage: st) }; pixels = h; put(h)
            return true
        }
        return false
    }

    private var building: String?
    private let turn = RowStage.Turn()
    private func sideChanged() {
        let s = side
        if !turn.pending { tabs?.selected = Self.sides.firstIndex(of: s) ?? 0 }
        guard !staging, s != shownSide else { return }
        // [r33] A tab's first visit builds its panel: the tab answers in this frame, the panel starts in the next.
        let new = (s == "shows" && showsTop == nil) || (s == "pixels" && pixels == nil) || (s == "rig" && rig == nil)
        if new, RowStage.live, window != nil, shownSide != nil, building != s {
            building = s
            SummitVeilActing(0.1)
            ShellRunLoop.after(0.012) { [weak self] in self?.sideChanged() } // ADR-0010
            return
        }
        building = nil
        shownSide = s
        // Built on the first visit of the tab, kept (hidden) after.
        if s == "shows", showsTop == nil {
            showsTop = leaf(EmptyView(), in: content)
            applied = nil
            if RowStage.live {   // [r33] its table and foot in the next frames
                SummitVeilActing(0.3)
                showsStage = LightPanelStage(last: 3)
                ShellRunLoop.after(0.057) { [weak self] in // ADR-0010
                    self?.addShowsList()
                    ShellRunLoop.after(0.012) { [weak self] in self?.addShowsFoot() } // ADR-0010
                }
            } else { addShowsList(); addShowsFoot() }
        } else if s == "pixels", pixels == nil {
            let st = LightPanelStage(last: 7)
            pixelStage = st
            pixels = hostSoon { LightPixelPanel(stage: st) }
        } else if s == "rig", rig == nil {
            rig = hostSoon { LightRigPanel(stage: LightPanelStage(last: 5)) }
        } else if isTracks(s) {
            buildHeader(); buildPane()
        }
        let isShows = s == "shows", isPixels = s == "pixels", isRig = s == "rig", isTracks = self.isTracks(s)
        if !isRig { LightRigModel.shared.stopCheck() }   // [rig] the check ends with its tab
        for v in [showsTop, showsBottom, showsBg] as [NSView?] { v?.isHidden = !isShows }
        // The list or its empty state (the empty state's button must take clicks: the table is not over it).
        let list = LightShowsListState.shared
        let noRows = list.sorting || list.isEmpty
        if showsEmpty != nil { shows.scroll.isHidden = !isShows || noRows }
        showsEmpty?.isHidden = !isShows || !noRows
        pixels?.away(!isPixels)
        if let st = pixelStage, st.shown != isPixels { st.shown = isPixels }
        rig?.away(!isRig)
        for v in [browserHeader, browserLine, browserPane] as [NSView?] { v?.isHidden = !isTracks }
        if isTracks {
            shows.releaseController()
            browserPane?.takeController()   // [sw-bugs] nothing while the tab or the screen is hidden
        } else if isShows {
            shows.takeController()
        } else {
            shows.releaseController()
        }
        needsLayout = true
    }
    /// [sw-bugs] Lighting was shown: the controller browses the active list tab.
    func screenShown() {
        let current = shownSide ?? side
        if current == "shows" {
            shows.takeController()
        } else if isTracks(current) {
            browserPane?.takeController()
        }
    }

    override func layout() {
        super.layout()
        if shownSide == nil { sideChanged() }
        let W = bounds.width, H = bounds.height
        func set(_ v: NSView?, _ r: CGRect) { if let v, v.frame != r { v.frame = r } }

        // Tabs row at top; jobs banner sits full-width below tabsLine whenever active.
        let th = LightScreenLayout.tabsHeight
        let ts = tabs.map { CGSize(width: $0.idealWidth, height: 22) } ?? .zero
        set(tabs, CGRect(x: Tokens.s3, y: ((th - ts.height) / 2).rounded(), width: ts.width, height: ts.height))
        set(tabsLine, CGRect(x: 0, y: th, width: W, height: 1))
        let showBanner = m.generateBanner != nil
        bannerShown = showBanner
        let bannerH: CGFloat = showBanner ? LightJobsBanner.height : 0
        badge?.isHidden = !showBanner
        badgeLine.isHidden = !showBanner
        set(badge, CGRect(x: 0, y: th + 1, width: W, height: bannerH))
        if showBanner { set(badgeLine, CGRect(x: 0, y: th + 1 + bannerH, width: W, height: 1)) }
        let contentY = th + 1 + (showBanner ? bannerH + 1 : 0)
        set(content, CGRect(x: 0, y: contentY, width: W, height: max(0, H - contentY)))

        // Width-dependent hosts: the new width now, or (dragging) when the drag pauses.
        if applied != W {
            if !live || applied == nil { apply(W) } else {
                settle += 1
                let n = settle
                ShellRunLoop.after(0.12) { [weak self] in // ADR-0010
                    guard let self, self.settle == n, self.applied != self.bounds.width else { return }
                    self.apply(self.bounds.width); self.needsLayout = true
                }
            }
        }
        let w = applied ?? W
        let ch = content.bounds.height

        // Tracks (a hidden tab keeps its frames: nothing in it lays out or saves while the divider moves)
        if let hh = browserHeader, !hh.isHidden {
            let s = hh.size
            set(hh, CGRect(x: 0, y: ((32 - s.height) / 2).rounded(), width: s.width, height: s.height))
            set(browserLine, CGRect(x: 0, y: 32, width: W, height: 1))
            set(browserPane, CGRect(x: 0, y: 33, width: W, height: max(0, ch - 33)))
        }
        // Light shows
        if let top = showsTop, !top.isHidden {
            set(showsBg, content.bounds)
            let tH = top.intrinsicContentSize.height, bH = showsBottom?.intrinsicContentSize.height ?? 0
            set(top, CGRect(x: 0, y: 0, width: w, height: tH))
            let listR = CGRect(x: 0, y: tH, width: W, height: max(0, ch - tH - bH))
            set(shows.scroll, listR)
            set(showsEmpty, CGRect(x: 0, y: tH, width: w, height: listR.height))
            set(showsBottom, CGRect(x: 0, y: ch - bH, width: w, height: bH))
        }
        if let p = rig, !p.isHidden { set(p, CGRect(x: 0, y: 0, width: w, height: ch)) }
        if let p = pixels, !p.isHidden { set(p, CGRect(x: 0, y: 0, width: w, height: ch)) }
    }

    private func addShowsList() {
        guard showsEmpty == nil else { return }
        showsEmpty = host(LightShowsPanel(narrow: narrow, part: .empty))
        content.addSubview(shows.scroll)
        shownSide = nil; sideChanged()
    }
    private func addShowsFoot() {
        guard showsBottom == nil else { return }
        showsBottom = leaf(EmptyView(), in: content)
        showsBottom?.isHidden = shownSide != "shows"
        foot(applied ?? bounds.width)
        needsLayout = true
    }
    private func foot(_ w: CGFloat) {
        showsBottom?.rootView = wrap(AnyView(LightShowsPanel(narrow: narrow, part: .bottom).frame(width: w)))
    }

    /// New roots at width `w` for the parts that size to it.
    private func apply(_ w: CGFloat) {
        applied = w
        showsTop?.rootView = wrap(AnyView(LightShowsPanel(narrow: narrow, part: .top(shows), stage: showsStage).frame(width: w)))
        foot(w)
    }
}

/// Tracks / Light shows / Pixel bars.
struct LightSideTabs: View {
    @AppStorage("light.side") private var side = "tracks"
    private var m: LightModel { LightModel.shared }
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        Segmented(selection: Binding(get: { m.snapshotSide ?? side }, set: { m.snapshotSide = nil; side = $0 }), options: [("tracks", L("light.side.tracks", en: "Tracks")),
                                              ("shows", L("light.side.shows", en: "Shows")),
                                              ("pixels", L("light.side.pixels", en: "Pixel bars")),
                                              ("rig", L("light.side.rig", en: "Rig"))],   // [pixels]
                  compact: true)
            .fixedSize()
    }
}
