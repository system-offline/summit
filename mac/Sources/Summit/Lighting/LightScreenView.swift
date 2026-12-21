import AppKit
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
@MainActor final class LightScreenView: KeptAppKitScreen, LDetachHost {
    private let model: AppModel
    private let router: Router
    private let state = LightRegionState()
    private var m: LightModel { LightModel.shared }
    private var perf: PerformModel { PerformModel.shared }

    private let bar = KeptHostingView(rootView: AnyView(EmptyView()))
    private let barLine = ShellLine()
    private var videos: KeptHostingView?
    private let error = KeptHostingView(rootView: AnyView(EmptyView()))
    private let errorLine = ShellLine()
    private var decks: KeptHostingView?
    private let deckLine = ShellLine()
    /// Stage, timeline and status line (anchor `light.stageColumn`).
    private let column = LFlippedView()
    private let stage = KeptHostingView(rootView: AnyView(EmptyView()))
    private let stageLine = ShellLine()
    private var timeline: KeptHostingView?
    private let timelineLine = ShellLine()
    private var status: KeptHostingView?
    private var panel: KeptHostingView?
    private let divider = LightPanelDividerView()
    private let logic = KeptHostingView(rootView: AnyView(EmptyView()))
    private let overlay = KeptHostingView(rootView: AnyView(EmptyView()))
    /// Detached AppKit content (the Light shows table): above the regions, under the overlay.
    private let detached = LFlippedView()

    private var observation: ShellObservation?
    private var defaultsToken: NSObjectProtocol?
    private var built = false

    // Layout inputs.
    private struct Key: Equatable {
        var size: CGSize
        var videos: Bool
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

    override var isFlipped: Bool { true }

    init(model: AppModel, router: Router) {
        self.model = model
        self.router = router
        super.init(frame: .zero)
        wantsLayer = true
        layer?.backgroundColor = NSTokens.bg.cgColor
        for h in [bar, error, stage, logic, overlay] { prepare(h) }
        detached.wantsLayer = false
        addSubview(bar); addSubview(barLine)
        addSubview(error); addSubview(errorLine)
        addSubview(deckLine)
        addSubview(column)
        column.addSubview(stage); column.addSubview(stageLine); column.addSubview(timelineLine)
        column.uiAnchor("light.stageColumn")
        addSubview(divider)
        addSubview(logic)
        addSubview(detached)
        addSubview(overlay)
        error.isHidden = true; errorLine.isHidden = true
        overlay.isHidden = true
        logic.frame = CGRect(x: 0, y: 0, width: 1, height: 1)

        divider.shown = { [weak self] in self?.panelWidth ?? 420 }
        divider.maxWidth = { [weak self] in LightScreen.panelMax(Double(self?.bounds.width ?? 1512)) }
        divider.setLive = { [weak self] w in self?.livePanel = w; self?.relayout() }
        divider.commit = { [weak self] w in
            self?.livePanel = nil
            UserDefaults.standard.set(w, forKey: "light.panelWidth")   // once, at the end of the drag (or 0 = reset)
            self?.relayout()
        }

        // The stage and the screen's behaviour first; the other regions on the next passes (`buildRest`).
        stage.rootView = wrap(LightStageArea())
        logic.rootView = wrap(Color.clear.frame(width: 1, height: 1)
            .background(LightDisplayLinkHost().frame(width: 1, height: 1))
            .modifier(LightScreenLogic()))

        observation = ShellObservation(read: { [weak self] in
            guard let self else { return }
            _ = self.perf.deckCount
            _ = self.m.lastError
            _ = SVPQueue.shared.snapshotView
            _ = LightScreenOverlays.shown
        }, apply: { [weak self] in self?.relayout() })
        defaultsToken = NotificationCenter.default.addObserver(forName: UserDefaults.didChangeNotification, object: nil, queue: nil) { [weak self] _ in
            MainActor.assumeIsolated { self?.relayout() }
        }
    }
    required init?(coder: NSCoder) { fatalError() }
    deinit { if let defaultsToken { NotificationCenter.default.removeObserver(defaultsToken) } }

    override func screenActiveChanged(_ on: Bool) { state.active = on }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard window != nil, !built else { return }
        built = true
        buildRest()
    }

    /// Deck row, timeline, status line, side panel: one per main-thread pass after the first.
    private func buildRest() {
        let steps: [@MainActor (LightScreenView) -> Void] = [
            { s in s.decks = s.region(below: s.deckLine) },
            { s in s.status = s.region(in: s.column) },
            { s in s.timeline = s.region(in: s.column) },
            { s in s.panel = s.region(below: s.divider) },
        ]
        func run(_ i: Int) {
            guard i < steps.count else { return }
            ShellRunLoop.next { [weak self] in
                guard let self else { return }
                steps[i](self)
                self.sizeClass = nil   // give the new region its root
                self.relayout()
                run(i + 1)
            }
        }
        run(0)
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

    /// Frames from the size class and the few observed inputs; new region roots only when the size class changes.
    private func relayout() {
        let size = bounds.size
        guard size.width > 0, size.height > 0 else { return }
        let isVideos = (SVPQueue.shared.snapshotView ?? UserDefaults.standard.string(forKey: "light.view") ?? "stage") == "videos"
        let k = Key(size: size, videos: isVideos, decks: perf.deckCount, error: m.lastError, panel: panelWidth)
        syncOverlay()
        guard k != key else { return }
        let old = key
        key = k

        let narrow = size.width < 1000, short = size.height < 640
        if sizeClass == nil || sizeClass! != (narrow, short, size.width) {
            sizeClass = (narrow, short, size.width)
            bar.rootView = wrap(LightControlBar(narrow: narrow, width: size.width))
            decks?.rootView = wrap(LightDeckRow(compact: short).uiAnchor("light.deckRow"))
            timeline?.rootView = wrap(LightTimeline(compact: short)
                .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)
                .uiAnchor("light.timeline"))
            status?.rootView = wrap(LightStatusLine(narrow: narrow)
                .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading).clipped()
                .uiAnchor("light.status"))
            panel?.rootView = wrap(LightSidePanel(narrow: narrow).uiAnchor("light.panel"))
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
        let hb = LightScreenLayout.controlBarHeight(width: W, videos: isVideos)
        set(bar, CGRect(x: 0, y: 0, width: W, height: hb)); y = hb
        set(barLine, CGRect(x: 0, y: y, width: W, height: 1)); y += 1

        let rest: [NSView?] = [error, errorLine, decks, deckLine, column, divider, panel, detached]
        if isVideos {
            if videos == nil {
                let h = KeptHostingView(rootView: wrap(SVPVideosView()))
                prepare(h)
                addSubview(h, positioned: .below, relativeTo: logic)
                videos = h
            }
            set(videos, CGRect(x: 0, y: y, width: W, height: max(0, H - y)))
            videos?.isHidden = false
            for v in rest { v?.isHidden = true }
            return
        }
        videos?.isHidden = true
        for v in [decks, deckLine, column, divider, panel, detached] as [NSView?] { v?.isHidden = false }

        let hasError = k.error != nil
        error.isHidden = !hasError; errorLine.isHidden = !hasError
        if hasError {
            set(error, CGRect(x: 0, y: y, width: W, height: errorHeight)); y += errorHeight
            set(errorLine, CGRect(x: 0, y: y, width: W, height: 1)); y += 1
        }
        let hd = LightScreenLayout.deckRowHeight(decks: k.decks, short: short)
        set(decks, CGRect(x: 0, y: y, width: W, height: hd)); y += hd
        set(deckLine, CGRect(x: 0, y: y, width: W, height: 1)); y += 1

        let pw = CGFloat(k.panel.rounded())
        let colW = max(0, W - pw - 1), colH = max(0, H - y)
        set(column, CGRect(x: 0, y: y, width: colW, height: colH))
        set(divider, CGRect(x: colW - 3, y: y, width: 7, height: colH))
        set(panel, CGRect(x: colW + 1, y: y, width: pw, height: colH))
        set(detached, bounds)

        let ht = LightScreenLayout.timelineHeight(short: short), hs = LightScreenLayout.statusHeight
        let hStage = max(0, colH - 1 - ht - 1 - hs)
        set(stage, CGRect(x: 0, y: 0, width: colW, height: hStage))
        set(stageLine, CGRect(x: 0, y: hStage, width: colW, height: 1))
        set(timeline, CGRect(x: 0, y: hStage + 1, width: colW, height: ht))
        set(timelineLine, CGRect(x: 0, y: hStage + 1 + ht, width: colW, height: 1))
        set(status, CGRect(x: 0, y: hStage + 2 + ht, width: colW, height: hs))
    }

    private func syncOverlay() {
        let on = LightScreenOverlays.shown
        if overlay.frame != bounds { overlay.frame = bounds }
        guard on != overlayShown else { return }
        overlayShown = on
        overlay.rootView = on ? wrap(LightScreenOverlays()) : AnyView(EmptyView())
        overlay.isHidden = !on
    }

    // MARK: LDetachHost
    var detachedView: NSView { detached }
}

/// A flipped plain container (regions are placed top-down). Passes clicks through where it has no subview.
final class LFlippedView: NSView {
    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? {
        let v = super.hitTest(point)
        return v === self ? nil : v
    }
}

/// [aklight] Where `LDetachedPlaceholder` puts its content (an AppKit screen; else the kept screens' container).
@MainActor protocol LDetachHost: NSView {
    var detachedView: NSView { get }
}

/// [aklight] Shown / hidden for every region of an AppKit screen.
@MainActor @Observable final class LightRegionState {
    var active = true
}

private struct LightRegionRoot: View {
    let state: LightRegionState
    let content: AnyView
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        content
            .environment(\.screenActive, state.active)
            .environment(\.uiAnchorsOff, !state.active)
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
        let w = min(max(s.w - Double(e.locationInWindow.x - s.x), 280), max(280, maxWidth())).rounded()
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
