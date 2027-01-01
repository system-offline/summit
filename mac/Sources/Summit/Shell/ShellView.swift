import AppKit
import SummitObjC
import Observation
import SummitCoreKit
import SummitKit
import SummitUI
import SwiftUI

/// [akshell] The window shell in AppKit (hybrid AppKit decision, 2026-12-20): sidebar | (top bar / screen), the
/// player bar / deck strip along the bottom, toasts over the content. No SwiftUI root view: every region is its own
/// view placed by frame (no Auto Layout, no whole-window SwiftUI layout), screens are switched with `isHidden`
/// (kept screens: `KeptScreensHost.Container`), and a change in one region lays out only that region.
///
/// Regions still written in SwiftUI (sidebar items, top bar, player bar, toasts) each live in a hosting view of their
/// own (`KeptHostingView`, counted by the UI QA layout gates), so a sidebar highlight or a title change re-renders a
/// 200 × 700 pt view, not the window.
@MainActor final class ShellView: NSView {
    let model: AppModel
    /// What the SwiftUI regions read from the shell (traffic lights, compact sidebar, collapsed).
    let state = ShellState()

    private let sidebarHost: ShellSidebar
    private let sidebarLine = ShellLine()
    private let divider = SidebarDividerView()
    private let topBarHost: ShellTopBar
    private let topLine = ShellLine()
    private let main = ShellMainView()
    /// [swshell] Solid: the screens' area runs on under the taller player bar (see `frames`), and a see-through line let
    /// that one row of whatever is behind it show.
    private let bottomLine = ShellLine(color: NSTokens.solidLine)
    private let playerHost: ShellPlayerArea
    private let toastHost: ShellToastView
    private var loops: [ShellObservation] = []
    private var defaultsObserver: NSObjectProtocol?
    private var chromeObservers: [NSObjectProtocol] = []
    /// The track-info sheet (SwiftUI `.sheet` on a zero-size host: same presentation, Esc, dismiss as before).
    private let sheetHost: KeptHostingView
    private var collapsedShown: Bool

    override var isFlipped: Bool { true }

    private let enginePin = NSView(frame: .zero)
    /// [akshell] The screen's area (`shell.main` for UI QA): the main view minus the screen's bottom inset. Draws nothing.
    private let mainArea = ShellPassThroughView()
    init(model: AppModel) {
        self.model = model
        ShellScreens.registerDefaults()
        PopoverClamp.install()
        let st = state
        sidebarHost = ShellSidebar(model: model, state: st)   // [akshell] AppKit
        topBarHost = ShellTopBar(model: model, state: st)   // [akshell] AppKit
        playerHost = ShellPlayerArea(model: model)   // [akshell] AppKit
        toastHost = ShellToastView(center: model.toasts, active: { ShellWindows.shared?.activeID == nil })
        sheetHost = KeptHostingView(rootView: AnyView(ShellSheet(model: model)))
        ShellPrefs.onPerform = model.router.screen == .perform
        collapsedShown = ShellPrefs.effectiveCollapsed
        super.init(frame: NSRect(x: 0, y: 0, width: 1512, height: 982))
        wantsLayer = true
        layer?.backgroundColor = NSTokens.bg.cgColor
        for h in [sheetHost] as [NSHostingView<AnyView>] {
            h.sizingOptions = []
            h.autoresizingMask = []
            h.safeAreaRegions = []   // the shell places regions itself (full screen: below the safe area)
        }
        main.model = model
        main.router = model.router
        main.bottomInset = { Self.playerHeight($0) - Self.minPlayerHeight }
        addSubview(sheetHost)
        sheetHost.frame = .zero
        addSubview(mainArea)
        // [akshell] A permanent Auto Layout engine for the window. With every cell laid out by frames the window had no
        // constraint left, so no engine of its own, and each `layoutSubtreeIfNeeded` took AppKit's temporary-engine
        // path: `_findAnySubviewNeedingAutoLayoutEngine` walks the whole window (hidden kept screens too, ~2,200 views,
        // an associated-object lookup per view) and builds a throwaway engine whenever a view asks for one. One inert
        // constraint keeps a permanent engine. UI QA (optimized, all screens kept): a leaf layout 0.137 → 0.016 ms,
        // switches / idle / list scrolls the same or a little faster; snapshots of 8 screens pixel-identical. With an
        // engine AppKit and SwiftUI add their own encapsulation / content-size constraints (~390 in the window, no
        // anchors of ours). SHELL_NO_PIN=1 turns it off for an A/B in the real app.
        enginePin.isHidden = true
        enginePin.translatesAutoresizingMaskIntoConstraints = false
        addSubview(enginePin)
        if ProcessInfo.processInfo.environment["SHELL_NO_PIN"] == nil { NSLayoutConstraint.activate([
            enginePin.widthAnchor.constraint(equalToConstant: 0), enginePin.heightAnchor.constraint(equalToConstant: 0),
            enginePin.leadingAnchor.constraint(equalTo: leadingAnchor), enginePin.topAnchor.constraint(equalTo: topAnchor),
        ]) }
        // The screen first: the sidebar slides over it while the divider is dragged (`ShellMainView.frozen`).
        for v in [main, sidebarHost, sidebarLine, topBarHost, topLine, bottomLine, playerHost, toastHost, divider] as [NSView] {
            addSubview(v)
        }
        divider.width = { [weak self] in self?.storedSidebarWidth ?? Double(Tokens.sidebarWidth) }
        // While dragging, the width lives here (one frame-only layout per step); the preference is written on release:
        // a defaults write per mouse event made every @AppStorage in the app re-check.
        divider.setWidth = { [weak self] w in self?.setSidebarWidth(w, live: false) }
        divider.setLiveWidth = { [weak self] w in self?.setSidebarWidth(w, live: true) }
        divider.cap = { [weak self] in Double(RootView.sidebarCap(self?.bounds.width ?? 1512)) }
        state.collapsed = collapsedShown
        sidebarHost.uiAnchor("sidebar", fit: false)
        divider.line.uiAnchor("sidebar.divider")
        topBarHost.uiAnchor("shell.topbar", fit: false)
        mainArea.uiAnchor("shell.main", fit: false)   // the shown screen's area (the main view runs under the player bar)
        playerHost.uiAnchor("shell.player", fit: false)
        observe()
    }
    required init?(coder: NSCoder) { fatalError() }

    deinit {
        if let defaultsObserver { NotificationCenter.default.removeObserver(defaultsObserver) }
        chromeObservers.forEach(NotificationCenter.default.removeObserver)
    }

    // MARK: observation (no SwiftUI: Observation callbacks → AppKit updates in the same run-loop turn)

    private func observe() {
        let model = model, router = model.router
        // The route and what decides the main area: one AppKit update per change.
        loops.append(ShellObservation(read: {
            _ = router.screen
            _ = model.library.state.isLoaded
            _ = model.coreFailed
            _ = ShellWindows.shared?.entry(slot: router.screen)
        }, apply: { [weak self] in self?.routeChanged() }))
        // Lighting badges + track menu, stem glyphs: (re)attach per library revision (was ScreenHost's `.task(id:)`).
        loops.append(ShellObservation(read: {
            _ = model.library.revision
            _ = model.library.state.isLoaded
        }, apply: { [model] in
            ShellRunLoop.next {   // after the first render, as the `.task` did
                LightModel.shared.attach(model)
                if model.library.state.isLoaded { StemsQueue.shared.attach(model) }
            }
        }))
        // Only the shell's own prefs suite: a write to the standard defaults (any key, any screen) is not ours.
        defaultsObserver = NotificationCenter.default.addObserver(forName: UserDefaults.didChangeNotification, object: ShellPrefs.store, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.defaultsChanged() }
        }
    }

    private var liveWidth: Double?
    var storedSidebarWidth: Double {
        liveWidth ?? ShellPrefs.width
    }
    /// The sidebar width from the divider: `live` while dragging (frames only), else saved.
    func setSidebarWidth(_ w: Double, live: Bool) {
        if live {
            // The screen stays put until release (`ShellMainView.frozen`).
            main.frozen = true
            liveWidth = w; needsLayout = true; return
        }
        liveWidth = nil
        main.frozen = false
        main.frame = frames(collapsed: collapsedShown).main
        ShellPrefs.width = w
        needsLayout = true
    }
    private var lastWidth: Double = -1
    private func defaultsChanged() {
        let c = ShellPrefs.effectiveCollapsed
        let w = ShellPrefs.width
        if c != collapsedShown {
            collapsedShown = c
            state.collapsed = c
            animateCollapse()
        } else if w != lastWidth {
            lastWidth = w
            needsLayout = true
        }
    }

    private var playerPerform: Bool?
    private var topBarHidden: Bool?
    /// Perform owns a single integrated top bar (with sidebar toggle and traffic-light padding), so hide `ShellTopBar`
    /// when Perform is active in the main window (and not detached into its own window).
    private var hideTopBar: Bool {
        model.router.screen == .perform && ShellWindows.shared?.entry(slot: .perform) == nil
    }
    private func routeChanged() {
        main.update()
        // [mixfocus] Mix focus hides the sidebar on Perform only.
        let onPerform = model.router.screen == .perform
        if onPerform != ShellPrefs.onPerform { ShellPrefs.onPerform = onPerform; defaultsChanged() }
        let perf = model.router.screen == .perform || model.router.screen == .lighting
        let hideTop = hideTopBar
        if perf != playerPerform || hideTop != topBarHidden {
            playerPerform = perf
            topBarHidden = hideTop
            needsLayout = true
        }
    }

    // MARK: window chrome (traffic lights, full screen)

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        chromeObservers.forEach(NotificationCenter.default.removeObserver)
        chromeObservers = []
        guard let w = window else { return }
        for n in [NSWindow.didEnterFullScreenNotification, NSWindow.didExitFullScreenNotification,
                  NSWindow.willEnterFullScreenNotification, NSWindow.willExitFullScreenNotification] {
            chromeObservers.append(NotificationCenter.default.addObserver(forName: n, object: w, queue: .main) { [weak self] note in
                MainActor.assumeIsolated {
                    self?.readChrome(entering: note.name == NSWindow.willEnterFullScreenNotification ? true
                                     : note.name == NSWindow.willExitFullScreenNotification ? false : nil)
                }
            })
        }
        readChrome(entering: nil)
        routeChanged()
    }

    private func readChrome(entering: Bool?) {
        guard let w = window else { return }
        let full = entering ?? w.styleMask.contains(.fullScreen)
        let lights = !full && w.styleMask.contains(.titled) && w.standardWindowButton(.closeButton).map { !$0.isHidden } == true
        if state.fullScreen != full { state.fullScreen = full; needsLayout = true }
        if state.trafficLights != lights { state.trafficLights = lights }
    }

    // MARK: layout (frames only; computed from the window size, the sidebar width and the screen class)

    private struct Frames {
        var sidebar = CGRect.zero, sidebarLine = CGRect.zero, divider = CGRect.zero
        var topBar = CGRect.zero, topLine = CGRect.zero, main = CGRect.zero, mainArea = CGRect.zero
        var bottomLine = CGRect.zero, player = CGRect.zero, toasts = CGRect.zero
    }

    static func playerHeight(_ s: Screen) -> CGFloat {
        s == .perform || s == .lighting ? ShellPerformStripView.height : Tokens.playerBarHeight
    }
    static let minPlayerHeight = min(ShellPerformStripView.height, Tokens.playerBarHeight)

    private func frames(collapsed: Bool) -> Frames {
        var f = Frames()
        let W = bounds.width, H = bounds.height
        let hair = 1 / max(1, window?.backingScaleFactor ?? 2)
        // Windowed: the content runs under the hidden title bar. Full screen: inside the safe area.
        let top = state.fullScreen ? safeAreaInsets.top : 0
        let playerH = Self.playerHeight(model.router.screen)
        f.player = CGRect(x: 0, y: H - playerH, width: W, height: playerH)
        f.bottomLine = CGRect(x: 0, y: f.player.minY - hair, width: W, height: hair)
        let rowH = max(0, f.bottomLine.minY - top)
        // [akshell] The main area always runs down to the shorter player (Perform's strip); the other screens leave
        // the difference free at their bottom (`ShellMainView.bottomInset`), under the taller player bar. A switch to or
        // from Perform then resizes no ancestor of the screens: resizing the main area walked all ~2,200 views of the
        // kept screens (tracking areas, visible rects, focus), ~1 ms of every such switch.
        let mainBottom = H - Self.minPlayerHeight - hair
        let compact = W < 1100
        if state.compact != compact { state.compact = compact }
        let stored = storedSidebarWidth
        let sw: CGFloat = compact ? 60 : min(max(176, CGFloat(stored)), RootView.sidebarCap(W))
        var x: CGFloat = 0
        if collapsed {
            f.sidebar = CGRect(x: -sw - 1, y: top, width: sw, height: rowH)
            f.sidebarLine = CGRect(x: -1, y: top, width: 1, height: rowH)
        } else {
            f.sidebar = CGRect(x: 0, y: top, width: sw, height: rowH)
            // The divider is 1 pt in the row (the vertical hairline when compact), its grab area 7 pt.
            f.sidebarLine = CGRect(x: sw, y: top, width: compact ? hair : 1, height: rowH)
            f.divider = CGRect(x: sw - 3, y: top, width: 7, height: rowH)
            x = sw + (compact ? hair : 1)
        }
        if hideTopBar {
            f.topBar = CGRect(x: x, y: top, width: W - x, height: 0)
            f.topLine = CGRect(x: x, y: top, width: W - x, height: 0)
        } else {
            f.topBar = CGRect(x: x, y: top, width: W - x, height: Tokens.topBarHeight)
            f.topLine = CGRect(x: x, y: f.topBar.maxY, width: W - x, height: hair)
        }
        f.main = CGRect(x: x, y: f.topLine.maxY, width: W - x, height: max(0, mainBottom - f.topLine.maxY))
        f.mainArea = CGRect(x: x, y: f.topLine.maxY, width: W - x, height: max(0, f.bottomLine.minY - f.topLine.maxY))
        f.toasts = CGRect(x: 0, y: top, width: W, height: rowH)
        return f
    }

    /// `animated`: the closing sidebar is still on its way out (its line stays).
    private func apply(_ f: Frames, animated: Bool) {
        func set(_ v: NSView, _ r: CGRect) {
            if v.frame != r { v.frame = r }
        }
        let hideTop = hideTopBar
        topBarHost.isHidden = hideTop
        topLine.isHidden = hideTop
        set(sidebarHost, f.sidebar); set(sidebarLine, f.sidebarLine); set(topBarHost, f.topBar); set(topLine, f.topLine)
        if !main.frozen { set(main, f.main); set(mainArea, f.mainArea) }
        set(bottomLine, f.bottomLine); set(playerHost, f.player); set(toastHost, f.toasts)
        set(divider, f.divider)
        divider.isHidden = collapsedShown || state.compact
        sidebarLine.isHidden = (collapsedShown && !animated) || !(divider.isHidden)   // the divider draws the line itself
    }

    override func layout() {
        super.layout()
        guard !animating else { return }
        let sliding = isSliding
        sidebarHost.isHidden = collapsedShown && !sliding
        apply(frames(collapsed: collapsedShown), animated: sliding)
    }

    /// The sidebar is sliding in: its frames follow at the end.
    private var animating = false
    private var slide = 0
    /// Tests: slide in the transparent UI QA window too.
    static var slideAlways = false
    /// Of the main area only the shown screen: sliding their common parent made every hidden screen draw itself again
    /// when it was next shown.
    private var slidingViews: [NSView] { [sidebarHost, sidebarLine] + (hideTopBar ? [] : [topBarHost, topLine]) + main.shownViews }
    /// [r33] One resize, then the layers move (Core Animation, no main-thread work per frame): the old animation gave
    /// the screen a new width on every frame. Closing: the new frames at once, sliding in from where things were.
    /// Opening: everything slides first, the narrower screen is laid out when it has arrived.
    private func animateCollapse() {
        slide += 1
        for v in slidingViews { v.layer?.removeAnimation(forKey: "slide") }
        animating = false
        // No animation off screen (UI QA windows are transparent) or with Reduce Motion: the new frames at once.
        guard let w = window, w.isVisible, w.alphaValue > 0 || Self.slideAlways, !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion else {
            needsLayout = true; return
        }
        let closing = collapsedShown, n = slide, dx = frames(collapsed: false).main.minX
        if closing {
            apply(frames(collapsed: true), animated: false)
        } else {
            apply(frames(collapsed: true), animated: false)   // a slide cut short: from its end
            animating = true
        }
        sidebarHost.isHidden = false
        sidebarLine.isHidden = false
        SummitVeilActing(0.4)   // the layout at its end has no click of its own
        CATransaction.begin()
        CATransaction.setCompletionBlock { [weak self] in
            MainActor.assumeIsolated {
                guard let self, self.slide == n else { return }
                self.animating = false
                for v in self.slidingViews { v.layer?.removeAnimation(forKey: "slide") }
                self.needsLayout = true
            }
        }
        for v in slidingViews {
            let a = CABasicAnimation(keyPath: "position.x")   // not a transform: AppKit then checks (and redraws) every view below for its scale
            a.isAdditive = true
            a.fromValue = closing ? dx : 0
            a.toValue = closing ? 0 : dx
            a.duration = 0.22
            a.timingFunction = CAMediaTimingFunction(controlPoints: 0.2, 0.9, 0.25, 1)
            a.fillMode = .both
            a.isRemovedOnCompletion = false
            v.layer?.add(a, forKey: "slide")
        }
        CATransaction.commit()
    }
    private var isSliding: Bool { sidebarHost.layer?.animation(forKey: "slide") != nil }
}

/// The shell's window state, read by its AppKit regions.
@MainActor @Observable final class ShellState {
    var fullScreen = false
    var trafficLights = false
    var compact = false
    var collapsed = false
}


/// The main window's track-info sheet.
private struct ShellSheet: View {
    let model: AppModel
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        Color.clear.frame(width: 0, height: 0)
            .sheet(isPresented: Binding(get: { model.trackInfoIndex != nil && ShellWindows.shared?.activeID == nil }, set: { if !$0 { model.trackInfoIndex = nil } })) {
                if let i = model.trackInfoIndex { TrackInfoSheet(index: i).environment(model).environment(\.artCache, model.art) }
            }
    }
}

/// A hairline as a layer-backed view.
final class ShellLine: NSView {
    init(color: NSColor = NSTokens.line) {
        super.init(frame: .zero)
        wantsLayer = true
        layer?.backgroundColor = color.cgColor
    }
    required init?(coder: NSCoder) { fatalError() }
}

/// Drag to resize the sidebar (176 pt … the cap, at most 360); double-click resets. A 1 pt line in a 7 pt grab area.
final class SidebarDividerView: NSView {
    let line = ShellLine()
    var width: () -> Double = { 200 }
    var setWidth: (Double) -> Void = { _ in }
    var setLiveWidth: (Double) -> Void = { _ in }
    var cap: () -> Double = { 360 }
    private var start: (x: CGFloat, w: Double)?
    private var hover = false { didSet { tint() } }
    private var tracking: NSTrackingArea?

    override init(frame: NSRect) {
        super.init(frame: frame)
        addSubview(line)
        setAccessibilityElement(true)
        setAccessibilityRole(.splitter)
        setAccessibilityLabel(L("shell.sidebarDivider", en: "Sidebar width"))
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
        if e.clickCount == 2 { setWidth(Double(Tokens.sidebarWidth)); return }
        // Start from what is shown (a stored width over the cap is shown at the cap).
        start = (e.locationInWindow.x, min(width(), cap()))
        tint()
    }
    override func mouseDragged(with e: NSEvent) {
        guard let s = start else { return }
        let w = min(max(s.w + Double(e.locationInWindow.x - s.x), 176), cap())
        if w != width() { setLiveWidth(w) }
    }
    override func mouseUp(with e: NSEvent) {
        if start != nil { setWidth(width()) }
        start = nil; tint()
    }
    private func tint() {
        line.layer?.backgroundColor = (hover || start != nil ? NSTokens.sign.withAlphaComponent(0.6) : NSTokens.line).cgColor
    }
}

/// The screen area: kept screens (one hosting view each, `KeptScreensHost.Container`) and one hosting view for the
/// screen that isn't kept, the library's loading / failure state, or "this screen is in its own window".
@MainActor final class ShellMainView: NSView {
    weak var model: AppModel?
    weak var router: Router?
    /// In a detached window: its own screen is never "in its own window".
    var detached = false
    private let kept = KeptScreensHost.Container()
    private var prebuilt = false
    private let other = KeptHostingView(rootView: AnyView(EmptyView()))
    private enum Other: Equatable { case none, screen(Screen), gate, elsewhere(UUID) }
    private var shown: Other = .none
    override var isFlipped: Bool { true }

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        // [akshell] No background of its own: it runs under the player bar (see `bottomInset`); the shell's is the same colour.
        other.sizingOptions = []
        other.safeAreaRegions = []
        other.isHidden = true
        clipsToBounds = true
        addSubview(kept)
        addSubview(other)
    }
    required init?(coder: NSCoder) { fatalError() }

    /// [akshell] While the sidebar divider is dragged the screen neither moves nor resizes (the sidebar slides over
    /// it, or the background shows between them) and it is laid out once, at its new size, on release. A SwiftUI screen
    /// re-evaluates on any move of its window position (the hidden kept ones with it), and a whole-screen layout per
    /// mouse event doesn't fit a 120 Hz frame (SwiftUI screens 35-45 ms; AppKit Perform 24 ms optimized, Dec 2026).
    /// Live content (waveforms, meters) keeps running meanwhile.
    var frozen = false { didSet { if !frozen, oldValue { needsLayout = true } } }
    /// [int] Once, when the main shell first shows a screen: every screen not visited yet is built ahead, one
    /// `Prewarm` idle step each (AppKit screens in `ShellScreens.ahead` order, then the kept SwiftUI ones in sidebar
    /// order), plus the owners' `ShellScreens.prewarmers`.
    private func queueAhead() {
        guard !prebuilt, !detached, Prewarm.enabled, !LiveActivityGate.shared.isActive, let model, let router, window != nil else { return }
        prebuilt = true
        WarmTypes.run()
        Prewarm.attach(self)
        for p in ShellScreens.prewarmers { Prewarm.idle("prewarmer") { [weak self] in if let self { p(model, router, self.kept) }; return false } }
        var order = ShellScreens.ahead.map(KeepAlive.slot)
        for s in Screen.sidebarOrder.map(KeepAlive.slot) where KeepAlive.screens.contains(s) && !ShellScreens.has(s) && !order.contains(s) { order.append(s) }
        for s in order {
            if ShellScreens.sliced.contains(s) {   // [warmups] one slice per idle step
                Prewarm.idle("screen \(s.rawValue)") { [weak self] in self?.kept.buildSlice(s) ?? false }
            } else {
                // [margins] Made and put in, then its first layout in a step of its own (together 3-4.3 ms: Library).
                var built = false
                Prewarm.idle("screen \(s.rawValue)") { [weak self] in
                    guard let self else { return false }
                    if !built { built = true; return self.kept.buildAhead(s, layout: false) }
                    self.kept.layoutAhead(s)
                    return false
                }
            }
        }
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard window != nil else { return }
        RowStage.live = Prewarm.enabled
        if prebuilt { Prewarm.attach(self) } else if kept.make != nil { queueAhead() }
    }

    /// The views of the screen shown (one; two for a moment while a SwiftUI screen leaves).
    var shownViews: [NSView] { (kept.isHidden ? [] : kept.subviews.filter { !$0.isHidden && !NSView.isVeiled($0) }) + (other.isHidden ? [] : [other]) }

    /// [akshell] See `KeptScreensHost.Container.bottomInset`.
    var bottomInset: ((Screen) -> CGFloat)? { get { kept.bottomInset } set { kept.bottomInset = newValue } }
    private var otherRect: CGRect {
        var r = bounds
        if let s = router?.screen { r.size.height = max(0, r.height - (bottomInset?(s) ?? 0)) }
        return r
    }

    override func layout() {
        super.layout()
        if kept.frame != bounds { kept.frame = bounds }
        if !other.isHidden, other.frame != otherRect { other.frame = otherRect }
    }

    /// [warmups] The first build of a sliced screen (Perform as the launch screen: 24 ms + 7 ms in one block) goes on
    /// behind the loading screen, one slice per run-loop turn; it shows when built. Only while the loading screen is
    /// (or nothing is) up: a visit from another screen builds what is left at once, as before.
    private func sliceBehindGate(_ k: Screen) -> Bool {
        guard Prewarm.enabled, !detached, shown == .gate || shown == nil, kept.window != nil, kept.canSlice(k) else { return false }
        if slicingShown != k { slicingShown = k; sliceThenShow(k) }
        return true
    }
    private var slicingShown: Screen?
    private func sliceThenShow(_ s: Screen, _ n: Int = 0) {
        ShellRunLoop.next { [weak self] in
            guard let self else { return }
            if Prewarm.timedValue("screen \(s.rawValue) slice \(n) \(KeptScreensHost.Container.sliceLabel)", { self.kept.buildSlice(s) }) { self.sliceThenShow(s, n + 1) } else { self.slicingShown = nil; self.update() }
        }
    }

    func update() {
        guard let model, let router else { return }
        if kept.make == nil {
            kept.make = { [model, router] s in AnyView(ScreenHost.screenView(s).modifier(ShellEnvironment(model: model, router: router))) }
            kept.makeAppKit = { [model, router] s in ShellScreens.factories[s].map { $0(model, router) } }
        }
        let s = router.screen
        let next: Other
        var keptSlot: Screen?
        if !detached, let e = ShellWindows.shared?.entry(slot: s) {
            next = .elsewhere(e.id)
        } else if model.library.state.isLoaded || s == .controllers || s == .settings || (model.coreFailed && (s == .perform || s == .lighting)),
                  !sliceBehindGate(KeepAlive.slot(s)) {
            let slot = KeepAlive.slot(s)
            // AppKit screens (ShellScreens) are always kept; SwiftUI ones per KeepAlive.
            if KeepAlive.screens.contains(slot) || ShellScreens.has(slot) { keptSlot = slot; next = .none } else { next = .screen(s) }
        } else {
            next = .gate
        }
        if kept.frame != bounds { kept.frame = bounds }
        Prewarm.content("screen \(keptSlot?.rawValue ?? "none") shown") { kept.show(keptSlot) }   // [warmups] timed under SUMMIT_LAUNCH_LOG
        if keptSlot != nil || next == .screen(s) { queueAhead() }
        guard next != shown else { return }
        shown = next
        let env = ShellEnvironment(model: model, router: router)
        switch next {
        case .none: other.rootView = AnyView(EmptyView())
        case .screen(let s): other.rootView = AnyView(ScreenHost.screenView(s).modifier(env))
        case .gate: other.rootView = AnyView(ShellGate().modifier(env))
        case .elsewhere:
            if let e = ShellWindows.shared?.entry(slot: s) { other.rootView = AnyView(ShellElsewhere(entry: e).modifier(env)) }
        }
        if next == .none { other.isHidden = true } else {
            other.frame = otherRect
            other.isHidden = false
        }
    }
}

/// The library database's loading / failure state (main window, before the library loaded).
private struct ShellGate: View {
    @Environment(AppModel.self) private var model
    @Environment(Router.self) private var router
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        Group {
            if case .failed(let m) = model.core.phase {
                VStack(spacing: 0) {
                    Spacer(minLength: 0)
                    EmptyState(L("core.failedTitle", en: "Summit's library database didn't open"),
                               symbol: "exclamationmark.triangle", message: m + "\n\n" + LibraryRecovery.hint(model.core))
                        .frame(maxHeight: 260).fixedSize(horizontal: false, vertical: true)
                    LibraryRecovery()
                    Text(L("core.performStill", en: "Perform and Lighting still open, without your library."))
                        .font(Typo.small).foregroundStyle(Tokens.muted).padding(.top, Tokens.s4)
                    Spacer(minLength: 0)
                }
            } else if let err = model.library.state.errorMessage {
                EmptyState(L("shell.libFailed", en: "Library didn't load"), symbol: "exclamationmark.triangle", message: err, actionTitle: L("set.retry", en: "Try again")) {
                    Task { await model.reload() }
                }
            } else {
                LoadingView(text: model.coreLoadingText ?? (L("loading") + "…"))
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Tokens.bg)
    }
}

/// Runs `apply` now and whenever an observable that `read` read changes (Observation → AppKit, no SwiftUI). Only
/// `read` runs inside the tracking scope: AppKit work in `apply` may build or lay out hosting views, and a SwiftUI body
/// evaluated inside someone else's `withObservationTracking` loses its own tracking (the view never updates again).
/// The re-run is on the main queue, in the same run-loop turn as the change, so the update makes the next frame.
@MainActor final class ShellObservation {
    private let read: @MainActor () -> Void
    private let apply: @MainActor () -> Void
    private let file: StaticString, line: UInt
    init(read: @escaping @MainActor () -> Void, apply: @escaping @MainActor () -> Void,
         file: StaticString = #fileID, line: UInt = #line) {
        self.read = read
        self.apply = apply
        self.file = file; self.line = line   // [warmups] SUMMIT_LAUNCH_LOG names a slow re-run by where it was made
        run()
    }
    private func run() {
        withObservationTracking { read() } onChange: { [weak self, file, line] in
            ShellRunLoop.next({ self?.run() }, file: file, line: line)
        }
        apply()
    }
}

/// The AppKit shell in a SwiftUI host (UI QA: `UIHost { RootView() }`, which then makes the shell the window's
/// content like the app). The app's window uses `ShellView` directly. The shell is built on the next main-queue turn,
/// outside SwiftUI's update: hosting views made inside another graph's update become its children and stop updating
/// on their own once the shell leaves that graph.
struct ShellRepresentable: NSViewRepresentable {
    let model: AppModel
    func makeNSView(context: Context) -> NSView {
        let v = NSView()
        ShellRunLoop.next { [model, weak v] in
            guard let v else { return }
            let shell = ShellView(model: model)
            shell.frame = v.bounds
            shell.autoresizingMask = [.width, .height]
            v.addSubview(shell)
        }
        return v
    }
    func updateNSView(_ v: NSView, context: Context) {}
    func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSView, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? 1512, height: proposal.height ?? 982)
    }
}

/// [akshell] Main-thread work for the next run-loop pass, in every common mode (event tracking too: a divider drag or an
/// open menu doesn't hold it back). Unlike `DispatchQueue.main.async` it also runs in a run loop spun from inside a
/// main-queue job (UI QA tests, modal loops).
enum ShellRunLoop {
    static func next(_ body: @escaping @MainActor () -> Void, file: StaticString = #fileID, line: UInt = #line) {
        CFRunLoopPerformBlock(CFRunLoopGetMain(), CFRunLoopMode.commonModes.rawValue) {
            MainActor.assumeIsolated { Prewarm.timed("shell next \(file):\(line)") { body() } }   // [warmups] timed only under SUMMIT_LAUNCH_LOG
        }
        CFRunLoopWakeUp(CFRunLoopGetMain())
    }
    @discardableResult static func after(_ seconds: Double, _ body: @escaping @MainActor () -> Void,
                                         file: StaticString = #fileID, line: UInt = #line) -> Timer {
        let t = Timer(timeInterval: seconds, repeats: false) { _ in MainActor.assumeIsolated { Prewarm.timed("shell after \(file):\(line)") { body() } } }
        RunLoop.main.add(t, forMode: .common)
        return t
    }
}

/// [akshell] The shell's remembered state (sidebar width / collapsed) in the FastPrefs suite (PERF-BRIEF: a write to
/// `UserDefaults.standard` re-evaluates every @AppStorage view in the app). Same suite as aklower's `FastPrefs`; the
/// old standard values are taken over once.
@MainActor enum ShellPrefs {
    static let store: UserDefaults = UserDefaults(suiteName: (Bundle.main.bundleIdentifier ?? ProcessInfo.processInfo.processName) + ".fastprefs") ?? .standard
    static let widthKey = "sidebar.width", collapsedKey = "sidebar.collapsed"
    private static var migrated = false
    private static func migrate() {
        guard !migrated else { return }
        migrated = true
        guard store.object(forKey: "shell.migrated") == nil else { return }
        for k in [widthKey, collapsedKey] where store.object(forKey: k) == nil {
            if let v = UserDefaults.standard.object(forKey: k) { store.set(v, forKey: k) }
        }
        store.set(true, forKey: "shell.migrated")
    }
    /// [mixfocus] Mix focus hides the sidebar on Perform only, and never writes the user's own flag: what shows is
    /// derived. `peek`: "Show sidebar" pressed there while in focus (to get to another screen); gone on leaving Perform.
    static var onPerform = false { didSet { if onPerform != oldValue { peek = false } } }
    private(set) static var peek = false
    static var focusHides: Bool { onPerform && PerformFocus.shared.mixOn }
    static var effectiveCollapsed: Bool { focusHides ? !peek : collapsed }
    /// Mix focus went on or off: the shell follows (same path as a change of the stored flag).
    static func focusChanged() {
        peek = false
        NotificationCenter.default.post(name: UserDefaults.didChangeNotification, object: store)
    }
    static var collapsed: Bool {
        get { migrate(); return store.bool(forKey: collapsedKey) }
        set { migrate(); store.set(newValue, forKey: collapsedKey) }
    }
    static var width: Double {
        get { migrate(); return store.object(forKey: widthKey) as? Double ?? Double(Tokens.sidebarWidth) }
        set { migrate(); store.set(newValue, forKey: widthKey) }
    }
    /// The sidebar key, the menu and ⌃⌘S. In Mix focus on Perform: opens / closes it for now, the user's own state stays.
    static func toggleCollapsed() {
        if focusHides { peek.toggle(); NotificationCenter.default.post(name: UserDefaults.didChangeNotification, object: store) }
        else { collapsed.toggle() }
    }
    /// Tests: back to "never touched" (default width, sidebar shown).
    static func reset() {
        migrated = true
        store.removeObject(forKey: widthKey); store.removeObject(forKey: collapsedKey)
        store.set(true, forKey: "shell.migrated")
    }
    /// Tests: set / clear a stored width (nil = never touched).
    static func setStoredWidth(_ w: Double?) { if let w { store.set(w, forKey: widthKey) } else { store.removeObject(forKey: widthKey) } }
    static var storedWidth: Double? { store.object(forKey: widthKey) as? Double }
}

/// A view that is only a rectangle: draws nothing, never takes a click.
final class ShellPassThroughView: NSView {
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override var isOpaque: Bool { false }
}
