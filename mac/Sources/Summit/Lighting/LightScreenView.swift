import AppKit
import SummitObjC
import SummitUI
import SwiftUI

/// [aklight] The main window's Lighting screen: AppKit at its root. Each region (control bar, decks, stage, timeline,
/// status line, side panel) is a hosting view of its own, placed by frames from one fixed layout per size class, so a
/// change in one region lays out only that region, and resizing the side panel moves frames (no SwiftUI stack
/// sizing the whole screen). The divider is AppKit; its live width is local and written to the defaults once, on
/// mouse-up (a `UserDefaults.standard` write re-evaluates every `@AppStorage` view in the window).
///
/// The first visit builds the stage, control bar and the screen's behaviour first and the other regions on the
/// passes after it, so no single main-thread pass lays out the whole screen.
///
/// `LightScreen` (SwiftUI) is the same regions composed by SwiftUI, for UI QA probes, snapshots and a screen in its
/// own window.
@MainActor final class LightViewController: NSViewController, ShellScreenController {
    private let app: AppModel
    private let router: Router
    init(app: AppModel, router: Router) {
        self.app = app
        self.router = router
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { fatalError() }
    override func loadView() {
        let t0 = CACurrentMediaTime()
        view = LightScreenView(model: app, router: router)
        LightScreenView.buildMs.append(("init", (CACurrentMediaTime() - t0) * 1000))
    }
    private var screen: LightScreenView? { view as? LightScreenView }
    func shellScreenDidShow() { screen?.setScreenActive(true) }
    func shellScreenDidHide() { screen?.setScreenActive(false) }
}

@MainActor final class LightScreenView: NSView {
    /// [r33] Hidden (veiled): no clicks. AppKit offers one the shown screen didn't take to the views behind it, one by one.
    override func hitTest(_ point: NSPoint) -> NSView? { NSView.isVeiled(self) ? nil : super.hitTest(point) }
    private let model: AppModel
    private let router: Router
    private let state = KeptScreenState()
    private var m: LightModel { LightModel.shared }
    private var perf: PerformModel { PerformModel.shared }

    /// [aklight2] AppKit: the control bar, the live show strip, and the deck row (no SwiftUI).
    private var bar: LightControlBarView?
    private lazy var ctx = LightRegionContext(app: model, router: router)
    private let barLine = ShellLine()
    private var showStrip: LightShowStripView?
    private let showStripLine = ShellLine()
    private var editHost: KeptHostingView?
    private var videos: KeptHostingView?
    private var videosNext = false
    private let error = KeptHostingView(rootView: AnyView(EmptyView()))
    private let errorLine = ShellLine()
    private var decks: LightDeckRowView?
    private let deckLine = ShellLine()
    /// Stage, timeline and status line (anchor `light.stageColumn`).
    private let column = LFlippedView()
    /// The stage: AppKit (Metal view placed directly, strip and overlays as SwiftUI leaves at their own size).
    private var stage: LightStageView!
    private let stageLine = ShellLine()
    private var timeline: KeptHostingView?
    private var timelineStaged = false, timelineFrameOnly = false
    /// [aklight] The timeline's empty state in AppKit, over the SwiftUI timeline below its 30 pt header.
    private var timelineEmpty: LTimelineEmptyView?
    private var timelineEmptyShown: LightTimelineEmpty?
    private func buildTimelineEmpty() {
        guard let h = timeline, timelineEmpty == nil else { return }
        let v = LTimelineEmptyView()
        v.isHidden = true
        h.addSubview(v)
        timelineEmpty = v
        placeTimelineEmpty()
        // The launch state (no track picked), laid out now: showing it later costs nothing.
        let e = LightTimelineEmpty(pick: m.selectedID == nil, message: m.selectedID.map { _ in "" })
        if e.pick { v.set(e); timelineEmptyShown = e; v.layoutSubtreeIfNeeded() }
    }
    private func showTimelineEmpty(_ e: LightTimelineEmpty?) {
        if timelineEmpty == nil { buildTimelineEmpty() }
        guard let v = timelineEmpty else { return }
        if let e, e != timelineEmptyShown { v.set(e); timelineEmptyShown = e }
        v.isHidden = e == nil
        placeTimelineEmpty()
    }
    private func placeTimelineEmpty() {
        guard let h = timeline, let v = timelineEmpty else { return }
        let r = CGRect(x: 0, y: 30, width: h.bounds.width, height: max(0, h.bounds.height - 30))
        if v.frame != r { v.frame = r }
    }
    private let timelineLine = ShellLine()
    private var status: LightStatusView?   // AppKit
    private var statusMade: LightStatusView?
    private var panel: LightPanelView?
    private let divider = LightPanelDividerView()
    private let logic = KeptHostingView(rootView: AnyView(EmptyView()))
    private var behaviour: LightScreenBehaviour?
    private var linkHost: LightDisplayLinkHost.HostView?
    private let overlay = KeptHostingView(rootView: AnyView(EmptyView()))

    private var observation: ShellObservation?
    private var defaultsToken: NSObjectProtocol?
    private var built = false

    // Layout inputs.
    private struct Key: Equatable {
        var size: CGSize
        var videos: Bool
        var mode: LightingMode
        var editTab: LightingEditTab
        var decks: Int
        var error: String?
        var panel: Double
    }
    private var key: Key?
    private var sizeClass: (narrow: Bool, short: Bool, width: CGFloat)?
    private var errorHeight: CGFloat = 0
    /// The panel width while the divider is dragged (nil = the stored one).
    private var livePanel: Double?
    private var overlayShown = false
    /// The column width the timeline and status line were given (see `relayout`).
    private var colApplied: CGFloat?
    private var colSettle = 0
    /// The control bar gets its root on the pass after the stage's (first visit).
    private var barBuilt = false
    /// UI QA: each region's build + first layout on the first visit (ms).
    static var buildMs: [(String, Double)] = []
    /// The last screen built was built hidden ahead of its first visit (`ShellScreens.prewarm`).
    static var prewarmed = false
    /// LIGHT_DIAG: the build passes' parts in `buildMs` too.
    static let diag = ProcessInfo.processInfo.environment["LIGHT_DIAG"] != nil
    /// [aklight2] This build pass runs with the screen hidden (prewarm).
    private var buildingHidden = false
    /// UI QA diagnostics: when set, each relayout lays the regions out at once and records the slowest (ms).
    static var trace = false
    static var regionMs: [String: Double] = [:]

    override var isFlipped: Bool { true }

    init(model: AppModel, router: Router) {
        self.model = model
        self.router = router
        super.init(frame: .zero)
        wantsLayer = true
        layer?.backgroundColor = NSTokens.bg.cgColor
        for h in [error, logic, overlay] { prepare(h) }
        addSubview(barLine)
        addSubview(showStripLine)
        addSubview(error); addSubview(errorLine)
        addSubview(deckLine)
        addSubview(column)
        let ts = CACurrentMediaTime()
        stage = LightStageView(wrap: { [weak self] v in self?.wrap(v) ?? v })
        if Self.diag { Self.buildMs.append(("init: stage", (CACurrentMediaTime() - ts) * 1000)) }
        column.addSubview(stage); column.addSubview(stageLine); column.addSubview(timelineLine)
        column.uiAnchor("light.stageColumn")
        column.wantsLayer = true
        column.layer?.masksToBounds = true   // the timeline / status keep their width while the divider moves
        addSubview(divider)
        addSubview(logic)
        addSubview(overlay)
        error.isHidden = true; errorLine.isHidden = true
        overlay.isHidden = true
        logic.frame = CGRect(x: 0, y: 0, width: 1, height: 1)

        divider.shown = { [weak self] in self?.panelWidth ?? 420 }
        divider.maxWidth = { [weak self] in LightScreen.panelMax(Double(self?.bounds.width ?? 1512)) }
        divider.setLive = { [weak self] w in self?.livePanel = w; self?.relayout() }
        divider.commit = { [weak self] w in
            self?.livePanel = nil
            self?.colApplied = nil
            UserDefaults.standard.set(w, forKey: "light.panelWidth")   // once, at the end of the drag (or 0 = reset)
            self?.relayout()
        }

        // Everything else is built one part per main-thread pass (`buildRest`).

        observation = ShellObservation(read: { [weak self] in
            guard let self else { return }
            _ = self.perf.deckCount
            _ = self.m.lastError
            _ = self.m.mode
            _ = self.m.editTab
            _ = SVPQueue.shared.snapshotView
            _ = LightScreenOverlays.shown
        }, apply: { [weak self] in self?.follow() })
        defaultsToken = MainDefaults.observe { [weak self] in self?.follow() }   // [int] any thread may write defaults
    }
    required init?(coder: NSCoder) { fatalError() }
    deinit { if let defaultsToken { NotificationCenter.default.removeObserver(defaultsToken) } }

    /// [r32] Something the layout reads changed. Hidden, it waits for an idle moment (or the visit): Perform's 2 ⇄ 4
    /// switch laid this whole screen out in the same frame.
    private var stale = false
    private func follow() {
        guard !screenActive, Prewarm.enabled else { relayout(); return }
        guard !stale else { return }
        stale = true
        Prewarm.idleLater("lighting follows") { [weak self] in self?.catchUp(); return false }
    }
    private func catchUp() { if stale { stale = false; relayout() } }
    private(set) var screenActive = false
    /// Shown / hidden by the shell (an `isHidden` toggle). Leaving, the regions see "inactive" (their frame sinks,
    /// display-link claim and timers stop) before the screen is hidden: a hidden hosting view runs no SwiftUI updates,
    /// so the update is run here, in this pass, while the view is still in the hierarchy unhidden (not drawn: the
    /// pass ends hidden).
    func setScreenActive(_ on: Bool) {
        var t = CACurrentMediaTime()
        var parts: [String] = []
        func mark(_ n: String) {
            guard Self.diag else { return }
            let now = CACurrentMediaTime(); parts.append(String(format: "%@ %.1f", n, (now - t) * 1000)); t = now
        }
        screenActive = on
        if on { catchUp() }
        // [r34] The SwiftUI regions (the timeline) catch up a few frames after the switch, not in its frame.
        if on, RowStage.live, window != nil {
            SummitVeilActing(0.1)
            ShellRunLoop.after(0.03) { [weak self] in if let self, self.screenActive { self.state.active = true } } // ADR-0010
        } else { state.active = on }
        mark("state")
        behaviour?.setActive(on)
        mark("behaviour")
        linkHost?.setActive(on)
        mark("link")
        bar?.setActive(on)   // [aklight2] polls and frame sinks
        mark("bar")
        showStrip?.setActive(on)
        let isVideos = (SVPQueue.shared.snapshotView ?? UserDefaults.standard.string(forKey: "light.view") ?? "stage") == "videos"
        if !on {
            editHost?.away(true)
            editHost?.isHidden = true
        } else if m.mode == .edit && !isVideos {
            editHost?.away(false)
        }
        status?.setActive(on)
        mark("status")
        decks?.setActive(on)
        stage?.setActive(on)
        if on { panel?.screenShown() }   // [sw-bugs]
        if on { prebuildSoon() }
        // [swlib] Visited part-built: the next part waits in the idle queue, which stops for 0.5 s after each input. Go on
        // at once, one part per run-loop turn (the queued one finds itself outdated).
        if on, !pending.isEmpty { runNextStep() }
        mark("decks")
        if Self.diag { FileHandle.standardError.write(Data(("[light] active \(on): " + parts.joined(separator: ", ") + "\n").utf8)) }
        guard !on else { return }
        let was = isHidden
        isHidden = false
        for h in [stage, timeline, status, panel, logic, videos, editHost] as [NSView?] {
            guard let h, !h.isHidden else { continue }
            h.layoutSubtreeIfNeeded()
        }
        isHidden = was
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard window != nil, !built else { return }
        built = true
        buildRest()
    }

    /// Deck row, timeline, status line, side panel: one per main-thread pass after the first.
    private func buildRest() {
        // [aklight2] A step returning `more` runs again on the next pass. Built hidden (prewarm), the bar and the deck
        // row come in small pieces: LightPrewarm's first-touch atoms, then one control group / deck per pass.
        let steps: [(String, @MainActor (LightScreenView) -> (NSView?, Bool))] = [
            ("logic", { s in   // the screen's behaviour (AppKit observations) and the display-link claim
                let b = LightScreenBehaviour(app: s.model)
                s.behaviour = b
                let link = LightDisplayLinkHost.HostView(frame: CGRect(x: 0, y: 0, width: 1, height: 1))
                link.setActive(s.screenActive)   // before it reaches the window: no claim while built hidden
                s.addSubview(link, positioned: .below, relativeTo: s.logic)
                s.linkHost = link
                b.setActive(s.screenActive)
                return (nil, false)
            }),
            ("sheet", { s in   // the Generate sheet's 1 pt SwiftUI host
                s.logic.rootView = s.wrap(LightGenerateSheetHost())
                return (s.logic, false)
            }),
            ("bar", { s in   // [aklight2] AppKit
                if s.buildingHidden { LightPrewarm.running = true; if LightPrewarm.step() { return (nil, true) } }
                if let b = s.bar {
                    let more = b.buildStep()
                    return (more ? nil : b, more)
                }
                let b = LightControlBarView(ctx: s.ctx, staged: s.buildingHidden)
                s.addSubview(b, positioned: .below, relativeTo: s.barLine)
                s.bar = b; s.barBuilt = true
                if !s.screenActive { b.setActive(false) }
                return (b.complete ? b : nil, !b.complete)
            }),
            ("showStrip", { s in
                let st = LightShowStripView()
                s.addSubview(st, positioned: .below, relativeTo: s.showStripLine)
                s.showStrip = st
                if !s.screenActive { st.setActive(false) }
                return (st, false)
            }),
            ("decks", { s in
                if let d = s.decks {
                    let more = d.buildStep()
                    return (more ? nil : d, more)
                }
                let d = LightDeckRowView(ctx: s.ctx, staged: s.buildingHidden)
                s.addSubview(d, positioned: .below, relativeTo: s.deckLine)
                s.decks = d
                if !s.screenActive { d.setActive(false) }
                return (d.complete ? d : nil, !d.complete)
            }),
            ("status", { s in
                guard let v = s.statusMade else { s.statusMade = LightStatusView(); return (nil, true) }   // [r38] made, then put in
                s.statusMade = nil
                s.column.addSubview(v)
                s.status = v
                if let c = s.sizeClass { v.narrow = c.narrow }
                if !s.screenActive { v.setActive(false) }
                return (v, false)
            }),
            // The timeline in two passes: its header, then the rest (one first layout was 5–7 ms).
            ("timeline host", { s in s.timelineStaged = true; s.timelineFrameOnly = true; s.timeline = s.region(in: s.column); return (nil, false) }),
            ("timeline root", { s in s.setRoot(s.timeline); return (nil, false) }),
            ("timeline", { s in (s.timeline, false) }),
            ("timeline header", { s in s.timelineFrameOnly = false; s.setRoot(s.timeline); return (s.timeline, false) }),
            ("timeline empty", { s in s.buildTimelineEmpty(); return (nil, false) }),
            ("timeline rest", { s in s.timelineStaged = false; s.setRoot(s.timeline); return (s.timeline, false) }),
            ("panel", { s in
                let p = LightPanelView(app: s.model, wrap: { [weak s] v in s?.wrap(v) ?? v })
                s.addSubview(p, positioned: .below, relativeTo: s.divider)
                s.panel = p
                if let c = s.sizeClass { p.narrow = c.narrow }
                return (nil, false)
            }),
        ]
        // The stage first (its parts one per pass), then the rest.
        pending = stage.buildSteps.map { n, f in (n, { s in f(s.stage); return (s.stage, false) }) } + steps
        runNextStep()
    }

    /// The build steps still to run (the panel adds its own after the "panel" step). [aklight2] A step returning
    /// `more` runs again on the next pass.
    private var pending: [(String, @MainActor (LightScreenView) -> (NSView?, Bool))] = []
    private var stepTurn = 0
    private func runNextStep() {
        guard !pending.isEmpty else { return }
        stepTurn += 1
        let turn = stepTurn
        // [int] Built hidden ahead of the first visit: each pass is a Prewarm step (frame-paced, one per run-loop turn).
        // On a visit: the next run-loop turn, as before.
        let schedule: (@escaping @MainActor () -> Void) -> Void = (isHidden || NSView.isVeiled(self)) && Prewarm.enabled ? { [weak self] f in Prewarm.next("lighting part \(self?.pending.first?.0 ?? "")", f) } : { ShellRunLoop.next($0) }
        schedule { [weak self] in
            guard let self, turn == self.stepTurn, !self.pending.isEmpty else { return }
            let (name, step) = self.pending.removeFirst()
            let t0 = CACurrentMediaTime()
            // Built ahead of the first visit (prewarm), the screen is hidden: a hidden hosting view doesn't lay out,
            // so each part gets its first layout here with the screen unhidden for the pass (it ends hidden: never
            // drawn), and the first visit only shows it.
            // Veiled (SUMMIT_SOFT_HIDE): built where it is (alpha 0), nothing to unhide.
            let veiled = NSView.isVeiled(self)
            let hidden = self.isHidden || veiled
            self.buildingHidden = hidden
            if hidden && !veiled { self.isHidden = false }
            let (h, more) = step(self)
            if more {   // a piece of a staged region: nothing to place yet
                if hidden && !veiled { self.isHidden = true }
                Self.buildMs.append(((hidden ? "prewarm " : "") + name + " ·", (CACurrentMediaTime() - t0) * 1000))
                self.pending.insert((name, step), at: 0)
                self.runNextStep()
                return
            }
            let t1 = CACurrentMediaTime()
            if name == "panel", let p = self.panel {
                self.pending.insert(contentsOf: p.buildSteps.map { n, f in (n, { s in f(p); let skip = p.noLayoutOnce; p.noLayoutOnce = false; return (skip ? nil : p, false) }) }, at: 0)
            }
            self.key = nil   // place the new region
            self.relayout()
            let t2 = CACurrentMediaTime()
            h?.layoutSubtreeIfNeeded()   // its first layout in this pass (it would be at this pass' commit anyway)
            if Self.diag {
                Self.buildMs.append((name + ": make", (t1 - t0) * 1000))
                Self.buildMs.append((name + ": relayout", (t2 - t1) * 1000))
                Self.buildMs.append((name + ": layout", (CACurrentMediaTime() - t2) * 1000))
            }
            let last = self.pending.isEmpty
            if hidden && last { self.layoutSubtreeIfNeeded() }   // the stage and the rest, once
            if hidden && !veiled { self.isHidden = true }
            Self.buildMs.append(((hidden ? "prewarm " : "") + name, (CACurrentMediaTime() - t0) * 1000))
            if last { Self.prewarmed = hidden; LightPrewarm.running = false }
            if last, Self.diag {
                func count(_ v: NSView) -> Int { 1 + v.subviews.reduce(0) { $0 + count($1) } }
                let parts = [("bar", self.bar), ("decks", self.decks), ("stage", self.stage), ("timeline", self.timeline),
                             ("status", self.status), ("panel", self.panel), ("videos", self.videos)] as [(String, NSView?)]
                FileHandle.standardError.write(Data(("[light] views: total \(count(self)), " + parts.map { "\($0.0) \($0.1.map(count) ?? 0)" }.joined(separator: ", ") + "\n").utf8))
            }
            if last, ProcessInfo.processInfo.environment["SUMMIT_LAUNCH_LOG"] != nil {   // [aklight2]
                let long = Self.buildMs.filter { $0.1 > 4 }.map { String(format: "%@ %.1f", $0.0, $0.1) }
                FileHandle.standardError.write(Data(String(format: "[launch] lighting built%@: %d passes, worst %.1f ms; over 4 ms: %@; atoms over 2 ms: %@\n",
                    hidden ? " hidden" : "", Self.buildMs.count, Self.buildMs.map(\.1).max() ?? 0, long.joined(separator: ", "),
                    LightPrewarm.log.filter { $0.1 > 2 }.map { String(format: "%@ %.1f", $0.0, $0.1) }.joined(separator: ", ")).utf8))
            }
            self.runNextStep()
        }
    }

    private func region(below v: NSView) -> KeptHostingView {
        let h = KeptHostingView(rootView: AnyView(EmptyView()))
        prepare(h)
        addSubview(h, positioned: .below, relativeTo: v)
        return h
    }
    private func region(in c: NSView) -> KeptHostingView {
        let h = KeptHostingView(rootView: AnyView(EmptyView()))
        prepare(h)
        c.addSubview(h)
        return h
    }
    /// [r36] The pages not opened yet (Rig, Pixel bars, Videos) are made once the screen rests, away with their picture.
    private var prebuilt = false
    private func prebuildSoon() {
        guard RowStage.live, !prebuilt else { return }
        prebuilt = true
        Prewarm.idleLater("lighting pages", after: 1.2) { [weak self] in
            guard let self, self.window != nil else { return false }
            guard self.screenActive, self.pending.isEmpty else { self.prebuilt = false; return false }
            // One page at a time: each comes in over several frames, and two at once shared them (35 ms).
            if self.panel?.prebuild() == true { self.prebuilt = false; self.prebuildSoon(); return false }
            if self.videos == nil, !self.videosNext, let key = self.key {
                let h = KeptHostingView(rootView: self.wrap(SVPVideosView(stage: LightPanelStage(last: 2))))
                self.prepare(h)
                self.addSubview(h, positioned: .below, relativeTo: self.logic)
                self.videos = h
                let y = LightScreenLayout.controlBarHeight(width: key.size.width, videos: true) + 1
                h.frame = CGRect(x: 0, y: y, width: key.size.width, height: max(0, key.size.height - y))
                h.away(true)
            }
            return false
        }
    }
    private func prepare(_ h: KeptHostingView) {
        h.sizingOptions = []   // sized by frames; never asks the window for min / max sizes
        h.safeAreaRegions = []
        h.autoresizingMask = []
    }

    private func wrap(_ v: some View) -> AnyView {
        AnyView(LightRegionRoot(state: state, content: AnyView(v)).modifier(ShellEnvironment(model: model, router: router)))
    }

    private var panelWidth: Double {
        livePanel ?? LightScreen.panelShown(UserDefaults.standard.double(forKey: "light.panelWidth"), Double(bounds.width))
    }

    override func layout() {
        super.layout()
        relayout()
    }

    /// A region's root for the current size class.
    private func setRoot(_ h: KeptHostingView?) {
        guard let h, let c = sizeClass else { return }
        let narrow = c.narrow, short = c.short
        if h === timeline {
            h.rootView = wrap(LightTimeline(compact: short, headerOnly: timelineStaged, frameOnly: timelineFrameOnly, appKitEmpty: { [weak self] e in self?.showTimelineEmpty(e) })
                .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)
                .uiAnchor("light.timeline"))

        }
    }

    /// Frames from the size class and the few observed inputs; new region roots only when the size class changes.
    private func relayout() {
        let size = bounds.size
        guard size.width > 0, size.height > 0 else { return }
        let isVideos = (SVPQueue.shared.snapshotView ?? UserDefaults.standard.string(forKey: "light.view") ?? "stage") == "videos"
        let mode = m.mode
        let k = Key(size: size, videos: isVideos, mode: mode, editTab: m.editTab, decks: perf.deckCount, error: m.lastError, panel: panelWidth)
        syncOverlay()
        guard k != key else { return }
        let old = key
        key = k

        let narrow = size.width < 1000, short = size.height < 640
        if sizeClass == nil || sizeClass! != (narrow, short, size.width) {
            // Its root depends on `short` alone: a width change (the sidebar) must not build the timeline again.
            let rebuild = sizeClass == nil || sizeClass!.1 != short
            sizeClass = (narrow, short, size.width)
            if rebuild { setRoot(timeline) }
            status?.narrow = narrow
            panel?.narrow = narrow
        }
        if k.error != old?.error || k.size.width != old?.size.width {
            if let e = k.error {
                error.rootView = wrap(LightErrorLine())
                let probe = NSHostingView(rootView: LightErrorLine().environment(\.colorScheme, .dark))
                probe.frame.size.width = size.width
                errorHeight = ceil(probe.fittingSize.height)
                _ = e
            } else {
                error.rootView = AnyView(EmptyView())
                errorHeight = 0
            }
        }

        let W = size.width, H = size.height
        func set(_ v: NSView?, _ r: CGRect) { if let v, v.frame != r { v.frame = r } }
        var y: CGFloat = 0
        let hb = LightScreenLayout.controlBarHeight(width: W, videos: isVideos, editing: mode == .edit)
        bar?.videos = isVideos
        set(bar, CGRect(x: 0, y: 0, width: W, height: hb)); y = hb
        set(barLine, CGRect(x: 0, y: y, width: W, height: 1)); y += 1

        let rest: [NSView?] = [showStrip, showStripLine, error, errorLine, decks, deckLine, column, divider, panel]
        if isVideos {
            editHost?.away(true)
            editHost?.isHidden = true
            if videos == nil, RowStage.live, !videosNext {   // [r33] the stage goes in this frame, Videos comes in the next
                videosNext = true
                SummitVeilActing(0.3)
                ShellRunLoop.after(0.012) { [weak self] in self?.key = nil; self?.relayout() } // ADR-0010
            } else if videos == nil {
                let h = KeptHostingView(rootView: wrap(SVPVideosView(stage: LightPanelStage(last: 2))))
                prepare(h)
                addSubview(h, positioned: .below, relativeTo: logic)
                videos = h
            }
            set(videos, CGRect(x: 0, y: y, width: W, height: max(0, H - y)))
            videos?.away(false)
            for v in rest { v?.isHidden = true }
            return
        }
        videos?.away(true)

        if mode == .edit {
            if editHost == nil {
                let h = KeptHostingView(rootView: wrap(LightEditWorkspace()))
                prepare(h)
                addSubview(h, positioned: .below, relativeTo: logic)
                editHost = h
            }
            set(editHost, CGRect(x: 0, y: y, width: W, height: max(0, H - y)))
            if screenActive {
                editHost?.away(false)
            } else {
                editHost?.away(true)
                editHost?.isHidden = true
            }
            for v in rest { v?.isHidden = true }
            return
        }

        editHost?.away(true)
        editHost?.isHidden = true
        showStrip?.isHidden = false; showStripLine.isHidden = false
        set(showStrip, CGRect(x: 0, y: y, width: W, height: LightShowStripView.height)); y += LightShowStripView.height
        set(showStripLine, CGRect(x: 0, y: y, width: W, height: 1)); y += 1

        for v in [decks, deckLine, column] as [NSView?] { v?.isHidden = false }
        // Perform mode is a calm full-width stage console: hide the single-track timeline editor and authoring sidebar.
        stageLine.isHidden = true
        timeline?.isHidden = true
        timelineLine.isHidden = true
        divider.isHidden = true
        panel?.isHidden = true

        let hasError = k.error != nil
        error.isHidden = !hasError; errorLine.isHidden = !hasError
        if hasError {
            set(error, CGRect(x: 0, y: y, width: W, height: errorHeight)); y += errorHeight
            set(errorLine, CGRect(x: 0, y: y, width: W, height: 1)); y += 1
        }
        let hd = LightScreenLayout.deckRowHeight(decks: k.decks, short: short)
        decks?.compact = short
        set(decks, CGRect(x: 0, y: y, width: W, height: hd)); y += hd
        set(deckLine, CGRect(x: 0, y: y, width: W, height: 1)); y += 1

        let colW = W, colH = max(0, H - y)
        set(column, CGRect(x: 0, y: y, width: colW, height: colH))
        let hs = LightScreenLayout.statusHeight
        let hStage = max(0, colH - 1 - hs)
        set(stage, CGRect(x: 0, y: 0, width: colW, height: hStage))
        set(timelineLine, CGRect(x: 0, y: hStage, width: colW, height: 1))
        timelineLine.isHidden = false
        set(status, CGRect(x: 0, y: hStage + 1, width: colW, height: hs))
        if Self.trace {
            for (n, v) in [("bar", bar), ("showStrip", showStrip), ("decks", decks), ("stage", stage), ("status", status)] as [(String, NSView?)] {
                guard let v else { continue }
                let t0 = CACurrentMediaTime()
                v.layoutSubtreeIfNeeded()
                Self.regionMs[n] = max(Self.regionMs[n] ?? 0, (CACurrentMediaTime() - t0) * 1000)
            }
        }
    }

    private func syncOverlay() {
        let on = LightScreenOverlays.shown
        if overlay.frame != bounds { overlay.frame = bounds }
        guard on != overlayShown else { return }
        overlayShown = on
        overlay.rootView = on ? wrap(LightScreenOverlays()) : AnyView(EmptyView())
        overlay.isHidden = !on
    }

}

/// A flipped plain container (regions are placed top-down). Passes clicks through where it has no subview.
final class LFlippedView: NSView {
    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? {
        let v = super.hitTest(point)
        return v === self ? nil : v
    }
}


private struct LightRegionRoot: View {
    let state: KeptScreenState
    let content: AnyView
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        content
            .environment(\.keptScreen, state)   // [r34] one constant object: a value flipped here made SwiftUI recheck every text below
    }
}

/// [aklight] The side panel's left edge: a 1 pt line in a 7 pt grab area. Drag to resize (280 … the screen's
/// maximum), double-click to reset to the default.
final class LightPanelDividerView: NSView {
    private let line = ShellLine()
    var shown: () -> Double = { 420 }
    var maxWidth: () -> Double = { 900 }
    var setLive: (Double) -> Void = { _ in }
    var commit: (Double) -> Void = { _ in }
    private var start: (x: CGFloat, w: Double)?
    private var current: Double?
    private var hover = false { didSet { tint() } }
    private var tracking: NSTrackingArea?

    override init(frame: NSRect) {
        super.init(frame: frame)
        addSubview(line)
        toolTip = L("light.panel.resize", en: "Drag to resize · double-click to reset")
        setAccessibilityElement(true)
        setAccessibilityRole(.splitter)
        setAccessibilityLabel(L("light.panel.width", en: "Side panel width"))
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
        if e.clickCount == 2 { start = nil; current = nil; commit(0); tint(); return }
        start = (e.locationInWindow.x, shown())
        tint()
    }
    override func mouseDragged(with e: NSEvent) {
        guard let s = start else { return }
        let w = min(max(s.w - Double(e.locationInWindow.x - s.x), LightScreen.panelMin), max(LightScreen.panelMin, maxWidth())).rounded()
        if w != current { current = w; setLive(w) }
    }
    override func mouseUp(with e: NSEvent) {
        if start != nil, let w = current { commit(w) }
        start = nil; current = nil; tint()
    }
    private func tint() {
        line.layer?.backgroundColor = (hover || start != nil ? NSTokens.sign.withAlphaComponent(0.6) : NSTokens.line).cgColor
    }
}

/// [aklight] First-instance costs of the Lighting screen's parts, paid at launch before the window shows (a few tens
/// of ms once), so the screen's idle prebuild passes stay short: the first CAMetalLayer, the first SwiftUI hosting
/// view, the AppKit status line, and a throwaway browser pane laid out once (its table, header and cells' classes).
@MainActor enum LightLaunchWarm {
    private(set) static var done = false
    static var log: [(String, Double)] = []
    static func run() {
        guard !done else { return }
        done = true
        func t(_ n: String, _ f: () -> Void) { let t0 = CACurrentMediaTime(); f(); log.append((n, (CACurrentMediaTime() - t0) * 1000)) }
        t("metal layer") { let v = VizStageView(source: nil); v.frame = CGRect(x: 0, y: 0, width: 64, height: 64); _ = v.layer }
        t("hosting view") {
            let h = NSHostingView(rootView: Text("Venue").font(Typo.small).padding(4))
            h.frame = CGRect(x: 0, y: 0, width: 120, height: 30); h.layoutSubtreeIfNeeded(); _ = h.fittingSize
        }
        t("status") { let s = LightStatusView(); s.frame = CGRect(x: 0, y: 0, width: 900, height: 28); s.layoutSubtreeIfNeeded() }
        t("browser pane") {
            let p = PerformBrowserPaneView(model: PerformModel.shared, state: PerformBrowserState())
            p.launchLabel = "lighting warm-up pane"
            p.sidebarShown = false
            p.frame = CGRect(x: 0, y: 0, width: 420, height: 700)
            p.layoutSubtreeIfNeeded()
        }
        // The stage strip and the Off card (first instances).
        let c = LightStageControls()
        t("strip") { let v = LStageStripView(controls: c); v.frame = CGRect(x: 0, y: 0, width: 900, height: 38); v.layoutSubtreeIfNeeded()
            if let r = v.bitmapImageRepForCachingDisplay(in: v.bounds) { v.cacheDisplay(in: v.bounds, to: r) } }
        t("off card") { let v = LOffCardView(); v.frame = CGRect(x: 0, y: 0, width: 452, height: v.intrinsicContentSize.height)
            if let r = v.bitmapImageRepForCachingDisplay(in: v.bounds) { v.cacheDisplay(in: v.bounds, to: r) } }
        t("demo venue") { _ = VizDemoSource(venue: .active) }
        t("header") { let h = LBrowserHeaderView(state: PerformBrowserState(), playlists: nil); h.frame = CGRect(x: 0, y: 0, width: 200, height: 32); h.layoutSubtreeIfNeeded() }
    }
}
