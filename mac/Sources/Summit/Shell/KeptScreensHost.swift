import AppKit
import SummitUI
import SwiftUI

/// [fixedlayout] Kept-alive screens, each in its own NSHostingView inside a plain AppKit container owned by the shell.
/// A route change only toggles `isHidden` on two hosting views and flips one observable (`KeptScreenState.active`,
/// which drives `screenActive`): no other screen's SwiftUI tree is re-evaluated, re-measured or placed, and a hidden
/// screen gets no layout, no drawing, no hit testing and no accessibility (AppKit skips hidden views).
///
/// The SwiftUI-stacked version before (KeepAliveStack) placed every kept screen in one tree: a revisit re-ran the stack and
/// the window's hosting view probed the whole forest (Perform revisit 650-750 ms optimized with all screens kept).
struct KeptScreensHost: NSViewRepresentable {
    /// The kept screen to show; nil while a screen that isn't kept is shown (every host hidden).
    let current: Screen?
    /// Builds a screen's root view (with the shell's environment) the first time it is shown.
    let make: @MainActor (Screen) -> AnyView

    func makeNSView(context: Context) -> Container { Container() }
    /// Fills what it is offered without asking AppKit: the default asks the container's fittingSize, i.e. an Auto
    /// Layout pass over the kept screens' hosting views (a full SwiftUI layout of the shown screen, every route switch).
    func sizeThatFits(_ proposal: ProposedViewSize, nsView: Container, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? 10, height: proposal.height ?? 10)
    }
    func updateNSView(_ v: Container, context: Context) {
        v.make = make
        v.show(current)
    }

    @MainActor final class Container: NSView {
        var make: (@MainActor (Screen) -> AnyView)?
        /// [akshell] Builds a registered AppKit screen (`ShellScreens`); nil for SwiftUI screens.
        var makeAppKit: (@MainActor (Screen) -> NSViewController?)?
        private var hosts: [Screen: (view: NSView, state: KeptScreenState, controller: NSViewController?)] = [:]
        private var current: Screen?
        override var isFlipped: Bool { true }
        override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
        override func invalidateIntrinsicContentSize() {}

        /// Builds a kept screen's view (not shown yet: `active` false). `under`: below every other screen.
        @discardableResult private func build(_ s: Screen, under: Bool = false) -> Bool {
            let state = KeptScreenState()
            state.active = false
            if let vc = makeAppKit?(s) {
                // AppKit screen: its view straight in the container (no SwiftUI ancestor), shown / hidden by isHidden.
                let v = vc.view
                v.frame = bounds
                v.autoresizingMask = []
                if under { v.isHidden = true; addSubview(v, positioned: .below, relativeTo: nil) } else { addSubview(v) }
                hosts[s] = (v, state, vc)   // the show loop announces the first show
                return true
            } else if let make {
                let h = KeptHostingView(rootView: root(s, make(s), state: state))
                h.sizingOptions = []   // the container sizes it; it never asks the window for min / max sizes
                h.frame = bounds
                h.autoresizingMask = []
                if under { addSubview(h, positioned: .below, relativeTo: nil) } else { addSubview(h) }
                hosts[s] = (h, state, nil)
                return true
            }
            return false
        }

        /// [akshell] Builds the kept screens not visited yet, one per quiet moment (no input for 0.4 s, no button
        /// held), under the screen shown: a first visit then costs what a revisit does (a cold SwiftUI screen took
        /// 50-500 ms to build on its first switch). A SwiftUI one renders once there (covered by the shown screen,
        /// `screenActive` false), then hides. `prebuildOn`.
        func prebuild(_ screens: [Screen]) {
            guard Self.prebuildOn else { return }
            // SwiftUI screens only: an AppKit screen's controller may start work when its view loads (it prewarms
            // its own parts: Lighting's shaders, Perform's browser).
            pendingBuilds = screens.filter { !ShellScreens.has($0) }
            schedulePrebuild(after: 0.5)
        }
        private var pendingBuilds: [Screen] = []
        /// Off: `SUMMIT_NO_PREBUILD=1`, and in UI QA but for the zero-lag proof (idle and first-visit measurements).
        nonisolated(unsafe) static var prebuildOn = ProcessInfo.processInfo.environment["SUMMIT_NO_PREBUILD"] == nil
        private func schedulePrebuild(after t: Double) {
            ShellRunLoop.after(t) { [weak self] in self?.prebuildNext() }
        }
        private func prebuildNext() {
            pendingBuilds.removeAll { hosts[$0] != nil }
            guard let s = pendingBuilds.first, window != nil else { return }
            let quietFor = ProcessInfo.processInfo.systemUptime - (NSApp.currentEvent?.timestamp ?? 0)
            guard NSEvent.pressedMouseButtons == 0, quietFor > 0.4 else { schedulePrebuild(after: 0.25); return }
            pendingBuilds.removeFirst()
            if build(s, under: true), hosts[s]?.controller == nil {
                ShellRunLoop.after(0.3) { [weak self] in self?.wentInactive(s) }
            }
            if !pendingBuilds.isEmpty { schedulePrebuild(after: 0.15) }
        }

        /// [aklight] Builds a registered AppKit screen hidden, ahead of its first visit (`ShellScreens.prewarm`): the
        /// screen builds its parts on the next idle passes, and the first visit then only shows it (like a revisit).
        func prewarm(_ s: Screen) {
            guard hosts[s] == nil, s != current, ShellScreens.has(s) else { return }
            build(s, under: true)
        }

        /// [aksearch] Builds a registered AppKit screen ahead of its first visit (hidden, laid out), so the first visit is a
        /// show, not a build (first use of its classes cost 30-50 ms in ZeroLag "switch"). No-op if built or not AppKit.
        func prebuild(_ s: Screen) {
            guard hosts[s] == nil, current != s, ShellScreens.has(s) else { return }
            if build(s, under: true) { hosts[s]?.view.layoutSubtreeIfNeeded() }
        }

        func show(_ s: Screen?) {
            if let s, hosts[s] == nil { build(s) }
            current = s
            for (k, e) in hosts {
                let on = k == s
                if let vc = e.controller {   // AppKit: synchronous, no SwiftUI round trip
                    if on {
                        if e.view.frame != bounds { e.view.frame = bounds }
                        if subviews.last !== e.view { addSubview(e.view, positioned: .above, relativeTo: nil) }
                        if e.view.isHidden { e.view.isHidden = false }
                        if !e.state.active { e.state.active = true; (vc as? ShellScreenController)?.shellScreenDidShow() }
                    } else if e.state.active {
                        e.state.active = false
                        e.view.isHidden = true
                        (vc as? ShellScreenController)?.shellScreenDidHide()
                    }
                    continue
                }
                if on {
                    if e.view.frame != bounds { e.view.frame = bounds }   // hidden ones keep their last size
                    if e.view.isHidden { e.view.isHidden = false }
                    if subviews.last !== e.view { addSubview(e.view, positioned: .above, relativeTo: nil) }   // over the one leaving
                    if !e.state.active { e.state.active = true }
                } else if e.state.active {
                    // [akshell] Leaving: the screen sees `screenActive = false` first (its frame drivers, timers and
                    // tasks stop), then it is hidden. A hidden top-level hosting view doesn't run SwiftUI updates, so
                    // hiding it at once left it believing it was shown. Covered by the new screen meanwhile.
                    e.state.active = false
                    ShellRunLoop.after(0.3) { [weak self] in self?.wentInactive(k) }
                }
            }
            // [aklists] Hot tables detached from their screen's hosting view go back above it (DetachedHostView).
            NotificationCenter.default.post(name: DetachedHostView.containerReordered, object: self)
            if !prebuildScheduled, makeAppKit != nil {
                prebuildScheduled = true
                ShellRunLoop.after(1.0) { [weak self] in self?.prebuildNextAppKit() }
            }
        }

        /// [aklib] AppKit screens in `ShellScreens.prebuild` are made at idle (hidden, laid out at the container's
        /// size), one per idle turn, so their first visit only shows them.
        private var prebuildScheduled = false
        private func prebuildNextAppKit() {
            guard window != nil, let make = makeAppKit else { return }
            guard let s = ShellScreens.prebuild.first(where: { hosts[$0] == nil && ShellScreens.has($0) }) else { return }
            guard let vc = make(s) else { return }
            let v = vc.view
            v.frame = bounds
            v.autoresizingMask = []
            v.isHidden = true
            addSubview(v, positioned: .below, relativeTo: nil)
            v.layoutSubtreeIfNeeded()
            let state = KeptScreenState()
            state.active = false
            hosts[s] = (v, state, vc)
            ShellRunLoop.after(0.3) { [weak self] in self?.prebuildNextAppKit() }
        }

        private func root(_ s: Screen, _ content: AnyView, state: KeptScreenState) -> AnyView {
            AnyView(KeptRoot(state: state, content: content) { [weak self] in self?.wentInactive(s) })
        }

        /// The screen's SwiftUI saw `screenActive = false` (or the fallback fired): hide it unless it is shown again.
        func wentInactive(_ k: Screen) {
            guard k != current, let e = hosts[k], e.controller == nil, !e.state.active, !e.view.isHidden else { return }
            e.view.isHidden = true
        }

        override func layout() {
            super.layout()
            if let current, let h = hosts[current]?.view, h.frame != bounds { h.frame = bounds }
        }
    }
}

/// Per kept screen: shown or hidden. (Anchors need no offset: `.global` in a nested hosting view is the window's.)
@MainActor @Observable final class KeptScreenState {
    var active = true
}

/// A kept screen's hosting view. Counts its own layout passes, i.e. those not inside a pass of the window's hosting
/// view (UI QA adds them to the window's; `inWindowLayout` is set by the test host around its pass).
class KeptHostingView: NSHostingView<AnyView> {
    nonisolated(unsafe) static var layouts = 0
    nonisolated(unsafe) static var inWindowLayout = false
    override func layout() {
        if !Self.inWindowLayout { Self.layouts += 1 }
        super.layout()
    }
    /// Its size is the container's, never its content's: a content change must not ask the window to lay out.
    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
    override func invalidateIntrinsicContentSize() {}
}

private struct KeptRoot: View {
    let state: KeptScreenState
    let content: AnyView
    var onInactive: () -> Void = {}
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        content
            .environment(\.screenActive, state.active)
            .environment(\.uiAnchorsOff, !state.active)
            .onChange(of: state.active) { _, on in if !on { ShellRunLoop.next(onInactive) } }
    }
}

/// [fixedlayout] A ZStack that fills what it is offered and reports no alignment guides: the shell's stacks asked the
/// screen host for explicit alignments on every update, and for an AppKit-backed view that is a layout of it (and of
/// the shown screen's hosting view) just to read a baseline nobody aligns to.
struct ScreenFillLayout: Layout {
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        CGSize(width: proposal.width ?? 10, height: proposal.height ?? 10)
    }
    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for v in subviews { v.place(at: bounds.origin, anchor: .topLeading, proposal: ProposedViewSize(bounds.size)) }
    }
    func explicitAlignment(of guide: HorizontalAlignment, in bounds: CGRect, proposal: ProposedViewSize,
                           subviews: Subviews, cache: inout ()) -> CGFloat? { nil }
    func explicitAlignment(of guide: VerticalAlignment, in bounds: CGRect, proposal: ProposedViewSize,
                           subviews: Subviews, cache: inout ()) -> CGFloat? { nil }
}

// MARK: - [akshell] AppKit screens

/// Optional for a registered screen's controller: told when the shell shows / hides its view (an `isHidden` toggle:
/// AppKit sends no viewWillAppear / viewDidDisappear for that). Stop frame sinks, timers and polling while hidden.
/// The first show is announced too.
@MainActor protocol ShellScreenController: AnyObject {
    func shellScreenDidShow()
    func shellScreenDidHide()
}

/// [akshell] Screens written in AppKit register here; the shell then hosts the controller's view directly in its main
/// area (no NSHostingView anywhere above it: an AppKit table under a SwiftUI parent made every scroll step a SwiftUI
/// transaction). Built on the first visit, kept alive, switched by `isHidden` (`ShellScreenController` gets the
/// show / hide calls). Register before the window is made, e.g. from the screen's own file:
///
///     ShellScreens.register(.lighting) { app, router in LightViewController(app: app, router: router) }
///
/// `ShellScreens.registerDefaults()` (AppDelegate, UI QA) is the one place that calls every screen's registration.
/// Library and Liked share a slot (`KeepAlive.slot`): register `.library`.
@MainActor enum ShellScreens {
    typealias Make = @MainActor (AppModel, Router) -> NSViewController
    private(set) static var factories: [Screen: Make] = [:]

    static func register(_ screen: Screen, _ make: @escaping Make) {
        factories[KeepAlive.slot(screen)] = make
    }
    static func unregister(_ screen: Screen) { factories[KeepAlive.slot(screen)] = nil }
    /// [aklib] Registered screens the shell makes at idle after launch (their first visit is then only a show).
    static var prebuild: [Screen] = []
    static func has(_ screen: Screen) -> Bool { factories[KeepAlive.slot(screen)] != nil }
    /// [aklight] Screens built hidden once the app has been idle a moment after launch (no input for `prewarmIdle` s),
    /// one per idle moment, so their first visit costs a revisit. `SUMMIT_NO_PREWARM=1` turns it off.
    static var prewarm: [Screen] = []
    static let prewarmIdle: TimeInterval = 1.0
    static var prewarmInTests = false
    static var prewarmWanted: Bool {
        let env = ProcessInfo.processInfo.environment
        return env["SUMMIT_NO_PREWARM"] == nil && (env["SUMMIT_UIQA"] == nil || prewarmInTests)
    }

    /// Every AppKit screen's registration (the screen owners add their line here).
    static func registerDefaults() {
        ShellScreens.register(.lighting) { LightViewController(app: $0, router: $1) }   // [aklight]
        // [aklight] UI QA builds a window per test with synthetic input: prewarm only where a test asks (`prewarmInTests`).
        prewarm = prewarmWanted ? [.lighting] : []
        if ProcessInfo.processInfo.environment["SUMMIT_PERFORM_SWIFTUI"] == nil {   // [akdecks] the SwiftUI shell for comparisons
            ShellScreens.register(.perform) { PerformViewController(app: $0, router: $1) }
        }
        registerLibrary()   // [aklib] Library + Liked
        registerSearch()   // [aksearch] Search
        if has(.library), !prebuild.contains(.library) { prebuild.append(.library) }
        ShellScreens.register(.playlists) { app, router in PlaylistsPrewarm.take(app) ?? PlaylistsViewController(app: app, router: router) }   // [akplaylists]
        prewarmers = [{ app, router, container in PlaylistsPrewarm.schedule(app: app, router: router, container: container) }]   // [akplaylists]
    }

    /// [akplaylists] Screens built at idle before their first visit (a few views per run-loop turn, off screen), so the
    /// first visit only moves the finished view in. Run once, when the shell first shows a screen.
    static var prewarmers: [@MainActor (AppModel, Router, NSView) -> Void] = []
    static func runPrewarmers(_ app: AppModel, _ router: Router, container: NSView) {
        for p in prewarmers { p(app, router, container) }
    }
}
