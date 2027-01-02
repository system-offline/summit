import AppKit
import SummitObjC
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
        /// [aklight] Kept AppKit screens hide by alpha 0 ("veiled": out of hit testing, focus and accessibility) instead
        /// of `isHidden`, so their layers and backing stores survive and a switch doesn't redraw every view of the screen
        /// it shows (Lighting switch 29 → 10.5 ms). Code that pauses work for a hidden screen checks
        /// `isHiddenOrVeiled` / `screenIsAway`. Rollback: `SUMMIT_SOFT_HIDE=0`.
        static let softHide = ProcessInfo.processInfo.environment["SUMMIT_SOFT_HIDE"] != "0"
        /// [aksearch] Kept SwiftUI hosts veil too (their SwiftUI already stops on `screenActive = false`): unveiling skips
        /// the unhide-time tooltip / tracking-area recompute over the whole screen and the backing-store redraws.
        /// Rollback: `SUMMIT_SOFT_HIDE_SWIFTUI=0` (or `SUMMIT_SOFT_HIDE=0` for both).
        static let softHideSwiftUI = softHide && ProcessInfo.processInfo.environment["SUMMIT_SOFT_HIDE_SWIFTUI"] != "0"
        private func setVeiled(_ v: NSView, _ on: Bool) {
            NSView.veiled(v, on)
            if on, let w = window, let fr = w.firstResponder as? NSView, fr.isDescendant(of: v) { w.makeFirstResponder(nil) }
        }

        /// [int] Keyboard focus never rests in a veiled screen: views there are not hidden, so the key-view loop (Tab /
        /// Shift-Tab) and `makeFirstResponder` would happily land in one. Watching the window's first responder, a landing
        /// inside a veiled screen moves on along the loop (backwards for Shift-Tab) to the first view outside, or to none.
        private var focusWatch: NSKeyValueObservation?
        private var refocusing = false
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            focusWatch = nil
            guard Self.softHide, let w = window else { return }
            focusWatch = w.observe(\.firstResponder, options: [.new]) { [weak self] w, _ in
                MainActor.assumeIsolated { self?.focusChanged(w) }
            }
        }
        func inVeiledScreen(_ v: NSView) -> Bool {
            NSView.veiledViews.contains { $0.isDescendant(of: self) && v.isDescendant(of: $0) }   // [int] screens + kept panes (aklight)
        }
        private func focusChanged(_ w: NSWindow) {
            // A text field's focus is its field editor (an NSTextView inside it): walk the loop from the field itself.
            let r = w.firstResponder
            let field = (r as? NSText).flatMap { $0.isFieldEditor ? $0.delegate as? NSView : nil }
            guard !refocusing, let fr = field ?? (r as? NSView), inVeiledScreen(fr) else { return }
            let e = NSApp.currentEvent
            let back = e?.type == .keyDown && e?.keyCode == 48 && e?.modifierFlags.contains(.shift) == true
            var v: NSView? = fr
            for _ in 0..<5_000 {
                guard let x = v, inVeiledScreen(x) else { break }
                let n = back ? x.previousValidKeyView : x.nextValidKeyView
                v = (n === fr) ? nil : n
            }
            refocusing = true
            defer { refocusing = false }
            w.makeFirstResponder(v.flatMap { inVeiledScreen($0) ? nil : $0 })
        }
        /// [sw-bugs] Key equivalents reach the shown screen only (AppKit offers them to every subview, veiled ones too:
        /// ⌘↩ on another screen saved and closed the smart playlist editor left open in Playlists).
        override func performKeyEquivalent(with event: NSEvent) -> Bool {
            for v in subviews where !v.isHidden && !NSView.isVeiled(v) { if v.performKeyEquivalent(with: event) { return true } }
            return false
        }
        override func hitTest(_ point: NSPoint) -> NSView? {
            guard Self.softHide else { return super.hitTest(point) }
            guard !isHidden, frame.contains(point) else { return nil }
            let p = convert(point, from: superview)
            for v in subviews.reversed() where !v.isHidden && !NSView.isVeiled(v) && !leaving(v) {
                if let h = v.hitTest(convert(p, to: v.superview)) { return h }
            }
            return self
        }
        /// [int] A veiled screen's root is not an accessibility element (a plain NSView is ignored), so AppKit flattens its
        /// descendants into ours and its `accessibilityHidden` never applies: VoiceOver and the UI lint saw every kept
        /// screen's controls on top of the shown one. Drop anything inside a veiled screen here.
        /// [int] An element of its own (a group): a plain NSView is ignored, and AppKit then builds the window's tree by
        /// flattening straight through it (ShellView's children included every veiled screen's field cells), never
        /// asking `accessibilityChildren` below.
        override func isAccessibilityElement() -> Bool { Self.softHide }
        override func accessibilityRole() -> NSAccessibility.Role? { Self.softHide ? .group : super.accessibilityRole() }
        override func accessibilityChildren() -> [Any]? {
            guard Self.softHide, let all = super.accessibilityChildren() else { return super.accessibilityChildren() }
            // Veiled screens, and veiled parts inside shown ones ([aklight] Library's kept panes).
            let veiled = NSView.veiledViews.filter { $0.isDescendant(of: self) }
            guard !veiled.isEmpty else { return all }
            func inside(_ e: Any) -> Bool {
                var o: Any? = e
                for _ in 0..<64 {
                    if let v = o as? NSView { return veiled.contains { v.isDescendant(of: $0) } }
                    if let cell = o as? NSCell { o = cell.controlView; continue }   // a field's cell (NSSearchFieldCell…)
                    // SwiftUI's accessibility nodes (a veiled KeptHostingView's) are private NSObjects, not
                    // NSAccessibilityElementProtocol: ask any object for its parent.
                    if let el = o as? NSAccessibilityElementProtocol { o = el.accessibilityParent(); continue }
                    guard let obj = o as? NSObject, obj.responds(to: NSSelectorFromString("accessibilityParent")) else { return false }
                    o = obj.value(forKey: "accessibilityParent")
                }
                return false
            }
            return all.filter { !inside($0) }
        }
        override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
        override func invalidateIntrinsicContentSize() {}

        /// [akshell] Space at the bottom a screen leaves free (the main shell's taller player bar on all screens but
        /// Perform / Lighting): the container keeps one size across switches, each screen keeps its own.
        var bottomInset: ((Screen) -> CGFloat)?
        func rect(_ s: Screen) -> CGRect {
            var r = bounds
            r.size.height = max(0, r.height - (bottomInset?(s) ?? 0))
            return r
        }

        /// [warmups] Screens part-way through a sliced build (`buildSlice`), and those laid out after it.
        private var slicing: [Screen: NSViewController] = [:]
        private var slicedLaidOut: Set<Screen> = []
        func isBuilt(_ s: Screen) -> Bool { hosts[s] != nil }
        /// [sw-bugs] UI QA: no screen but the shown one is unhidden (one built at idle stays so, covered, for 0.3 s).
        var onlyShownIsVisible: Bool { hosts.allSatisfy { $0.key == current || $0.value.view.isHidden || NSView.isVeiled($0.value.view) } }
        /// `s` is built in slices (ShellScreens.sliced) and isn't finished: `buildSlice(s)` until it returns false.
        func canSlice(_ s: Screen) -> Bool {
            guard ShellScreens.sliced.contains(s), s != current, window != nil else { return false }
            return hosts[s] == nil || !slicedLaidOut.contains(s)
        }
        /// One slice of `s`'s first build: the controller's parts (`ShellSlicedScreen.buildSlice`), then the view put
        /// in the container hidden under the shown screen, then its first layout at its size. False when done.
        func buildSlice(_ s: Screen) -> Bool {
            guard canSlice(s) else { return false }
            if hosts[s] == nil {
                if slicing[s] == nil { guard let vc = makeAppKit?(s) else { return false }; slicing[s] = vc; Self.sliceLabel = "controller"; return true }
                if let sl = slicing[s] as? ShellSlicedScreen, sl.buildSlice() { Self.sliceLabel = "part \(sl.sliceName)"; return true }
                // [margins] Into the window without its children, then they go back one per slice (in their order):
                // each child's first move into a window is its own slice (all together: 4.3 ms).
                if let v = slicing[s]?.view { let c = v.subviews; c.forEach { $0.removeFromSuperview() }; reinsert[s] = c.map { (v, [$0]) } }
                build(s, under: true)
                Self.sliceLabel = "insert"
                return true
            }
            if var q = reinsert[s], let v = hosts[s]?.view {
                if q.isEmpty { reinsert[s] = nil } else {
                    let (parent, some) = q.removeFirst()
                    let c = some[0]
                    if parent !== v {   // a piece of a child that went in before
                        some.forEach { parent.addSubview($0) }
                        reinsert[s] = q
                        Self.sliceLabel = "insert part of \(type(of: parent))"
                        return true
                    }
                    // [r31] The first of the big children (a deck, 4-4.7 ms cold) goes in empty, its own children in thirds.
                    if c is ShellSlicedInsert, insertedKinds.insert(ObjectIdentifier(type(of: c))).inserted {
                        let k = c.subviews, n = max(1, (k.count + 2) / 3)
                        k.forEach { $0.removeFromSuperview() }
                        q.insert(contentsOf: stride(from: 0, to: k.count, by: n).map { (c, Array(k[$0..<min($0 + n, k.count)])) }, at: 0)
                    }
                    reinsert[s] = q
                    v.addSubview(c)
                    c.updateConstraintsForSubtreeIfNeeded()   // its part of the first layout's constraints pass (else 4-5 ms at once)
                    Self.sliceLabel = "insert \(type(of: c))"
                    return true
                }
            }
            // Its first layout (35 ms in one pass for Perform): the screen's own frames, then each shown child's
            // subtree, one per slice, then whatever is left.
            guard let v = hosts[s]?.view else { return false }
            if layoutQueue[s] == nil {
                sizeInLayout(v, s)
                v.layout()   // frames of its children only
                layoutQueue[s] = v.subviews.filter { !$0.isHidden }
                Self.sliceLabel = "layout frames"
                return true
            }
            if var q = layoutQueue[s], !q.isEmpty {
                let c = q.first!
                // [margins] A child that lays itself out in slices of its own (a table's rows a few at a time).
                if let sl = c as? ShellSlicedLayout {
                    if sl.layoutSlice() { Self.sliceLabel = "layout \(type(of: c)) part"; return true }
                    q.removeFirst(); layoutQueue[s] = q
                    Self.sliceLabel = "layout \(type(of: c)) end"
                    return true
                }
                q.removeFirst()
                layoutQueue[s] = q
                c.layoutSubtreeIfNeeded()
                Self.sliceLabel = "layout \(type(of: c))"
                return true
            }
            Self.sliceLabel = "layout rest"
            v.layoutSubtreeIfNeeded()
            layoutQueue[s] = nil
            slicedLaidOut.insert(s)
            return false
        }
        private var layoutQueue: [Screen: [NSView]] = [:]
        private var reinsert: [Screen: [(parent: NSView, views: [NSView])]] = [:]
        private var insertedKinds: Set<ObjectIdentifier> = []
        /// What the last `buildSlice` did (launch log names).
        static var sliceLabel = ""

        /// Builds a kept screen's view (not shown yet: `active` false). `under`: below every other screen.
        @discardableResult private func build(_ s: Screen, under: Bool = false) -> Bool {
            let state = KeptScreenState()
            state.active = false
            state.screen = s.rawValue
            if let vc = slicing.removeValue(forKey: s) ?? makeAppKit?(s) {   // [warmups] a sliced build's controller
                // AppKit screen: its view straight in the container (no SwiftUI ancestor), shown / hidden by isHidden.
                let v = vc.view
                v.frame = rect(s)
                v.autoresizingMask = []
                if under {
                    if Self.softHide { setVeiled(v, true) } else { v.isHidden = true }
                    addSubview(v, positioned: .below, relativeTo: nil)
                } else { addSubview(v) }
                hosts[s] = (v, state, vc)   // the show loop announces the first show
                return true
            } else if let make {
                let h = KeptHostingView(rootView: root(s, make(s), state: state))
                h.sizingOptions = []   // the container sizes it; it never asks the window for min / max sizes
                h.frame = rect(s)
                h.autoresizingMask = []
                if under { addSubview(h, positioned: .below, relativeTo: nil) } else { addSubview(h) }
                hosts[s] = (h, state, nil)
                return true
            }
            return false
        }

        /// [int] Builds a kept screen ahead of its first visit, hidden under the one shown (one `Prewarm` idle step per
        /// screen; the shell queues them): the first visit then costs what a revisit does. An AppKit screen is laid
        /// out at the container's size (its controller may queue its own `Prewarm` steps for its parts: Lighting);
        /// a SwiftUI one renders once there (covered, `screenActive` false), then hides. False: already built / shown.
        /// `layout` false: an AppKit screen's first layout is left to `layoutAhead` (a step of its own).
        @discardableResult func buildAhead(_ s: Screen, layout: Bool = true) -> Bool {
            guard window != nil, hosts[s] == nil, s != current, build(s, under: true), let e = hosts[s] else { return false }
            if e.controller != nil {
                if layout { e.view.layoutSubtreeIfNeeded() } else { return true }
            } else {
                ShellRunLoop.after(0.3) { [weak self] in self?.wentInactive(s) }
            }
            return true
        }

        func layoutAhead(_ s: Screen) {
            guard s != current, let e = hosts[s], e.controller != nil else { return }
            e.view.layoutSubtreeIfNeeded()
        }

        func show(_ s: Screen?) {
            if let s, hosts[s] == nil { build(s) }
            if let s, let q = reinsert.removeValue(forKey: s) { for (p, c) in q { c.forEach { p.addSubview($0) } } }   // [margins] a sliced build cut short
            if let s, let q = layoutQueue.removeValue(forKey: s) { for c in q { if let sl = c as? ShellSlicedLayout { while sl.layoutSlice() {} } } }
            // [sw-bugs] Visited before its idle slices were done: laid out by this show. Without this the slices went on
            // after leaving and laid the used screen out again from the start (its table cut down to the first rows).
            if let s, ShellScreens.sliced.contains(s), hosts[s] != nil { slicedLaidOut.insert(s) }
            current = s
            // [r33] The screens leaving first, so nothing shown is above the new one and it needn't be added again on top:
            // that had AppKit build the layer tree of the whole window, hidden screens too, in every switch's frame (~10 ms).
            for (k, e) in hosts.sorted(by: { ($0.key == s ? 1 : 0) < ($1.key == s ? 1 : 0) }) {
                let on = k == s
                if let vc = e.controller {   // AppKit: synchronous, no SwiftUI round trip
                    if on {
                        sizeInLayout(e.view, k)
                        // [aklight] Moved to the top only when a shown view is above it: re-adding a subview rebuilds
                        // its whole layer tree (Lighting: ~20 ms of _buildLayerTree in the switch's frame).
                        bringUp(e.view)
                        if e.view.isHidden { e.view.isHidden = false }
                        if NSView.isVeiled(e.view) { setVeiled(e.view, false) }
                        if !e.state.active { e.state.active = true; (vc as? ShellScreenController)?.shellScreenDidShow() }
                    } else if e.state.active {
                        e.state.active = false
                        if Self.softHide { setVeiled(e.view, true) } else { e.view.isHidden = true }
                        (vc as? ShellScreenController)?.shellScreenDidHide()
                    } else if NSView.isVeiled(e.view), !NSView.veilByAlpha, e.view.layer?.isHidden == false {
                        NSView.veilLost += 1; if NSView.veilLostLog.count < 20 { NSView.veilLostLog.append("\(k.rawValue) (\(type(of: e.view)))") }; NSView.veiled(e.view, true)   // AppKit gave the layer back its isHidden: veil again
                    }
                    continue
                }
                if on {
                    sizeInLayout(e.view, k)   // hidden ones keep their last size
                    if e.view.isHidden { e.view.isHidden = false }
                    if NSView.isVeiled(e.view) { setVeiled(e.view, false) }
                    bringUp(e.view)   // over the one leaving
                    if !e.state.active { e.state.active = true }
                } else if e.state.active {
                    // [akshell] Leaving: the screen sees `screenActive = false` first (its frame drivers, timers and
                    // tasks stop), then it is hidden. A hidden top-level hosting view doesn't run SwiftUI updates, so
                    // hiding it at once left it believing it was shown. Covered by the new screen meanwhile.
                    e.state.active = false
                    if let l = e.view.layer { l.zPosition = -1 }   // under the new screen until it is veiled; takes no clicks (hitTest)
                    ShellRunLoop.after(0.3) { [weak self] in self?.wentInactive(k) }
                }
            }
            // [aklists] Hot tables detached from their screen's hosting view go back above it (DetachedHostView).
            NotificationCenter.default.post(name: DetachedHostView.containerReordered, object: self)
        }

        /// Shown at its place in the stack; on top only if something shown (and not leaving) lies above it.
        private func bringUp(_ v: NSView) {
            if let l = v.layer, l.zPosition != 0 { l.zPosition = 0 }
            if let i = subviews.firstIndex(where: { $0 === v }),
               subviews[(i + 1)...].contains(where: { !$0.isHidden && !NSView.isVeiled($0) && !leaving($0) && !($0 is DetachedContentMarker) }) {
                addSubview(v, positioned: .above, relativeTo: nil)
            }
        }
        private func leaving(_ v: NSView) -> Bool { (v.layer?.zPosition ?? 0) < 0 }

        /// [akshell] The shown screen gets the container's size in the layout pass, not here: a switch to or from
        /// Perform / Lighting changes the player strip, so the container's size changes in that same pass. Sizing the
        /// screen now (to the size the container is leaving) resized it twice, there and back: a whole-screen relayout,
        /// tracking areas and redraws for nothing (Perform: ~1.6 ms layout + ~3 ms commit per switch).
        private func sizeInLayout(_ v: NSView, _ s: Screen) {
            let r = rect(s)
            guard v.frame != r else { return }
            if v.frame == .zero || window == nil { v.frame = r } else { needsLayout = true }
        }

        private func root(_ s: Screen, _ content: AnyView, state: KeptScreenState) -> AnyView {
            AnyView(KeptRoot(state: state, content: content) { [weak self] in self?.wentInactive(s) })
        }

        /// The screen's SwiftUI saw `screenActive = false` (or the fallback fired): hide it unless it is shown again.
        func wentInactive(_ k: Screen) {
            guard k != current, let e = hosts[k], e.controller == nil, !e.state.active, !e.view.isHidden, !NSView.isVeiled(e.view) else { return }
            if Self.softHideSwiftUI { setVeiled(e.view, true) } else { e.view.isHidden = true }
        }

        override func layout() {
            super.layout()
            if let current, let h = hosts[current]?.view, h.frame != rect(current) { h.frame = rect(current) }
        }
    }
}

/// Per kept screen: shown or hidden. (Anchors need no offset: `.global` in a nested hosting view is the window's.)
@MainActor @Observable final class KeptScreenState {
    var active = true
    /// [aksearch] The screen's name (lifecycle probes).
    @ObservationIgnored var screen = ""
}

/// A kept screen's hosting view. Counts its own layout passes, i.e. those not inside a pass of the window's hosting
/// view (UI QA adds them to the window's; `inWindowLayout` is set by the test host around its pass).
class KeptHostingView: NSHostingView<AnyView> {
    /// [r33] Hidden (veiled): no clicks. AppKit offers one the shown screen didn't take to the views behind it, one by one.
    override func hitTest(_ point: NSPoint) -> NSView? { NSView.isVeiled(self) ? nil : super.hitTest(point) }
    /// [aksearch] Veiled (kept, not shown): AppKit still offers key equivalents to alpha-0 views; a veiled screen takes none.
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        NSView.isVeiled(self) ? false : super.performKeyEquivalent(with: event)
    }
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
    static let envFlip = ProcessInfo.processInfo.environment["SUMMIT_KEPT_ENV_FLIP"] == "1"
    let state: KeptScreenState
    let content: AnyView
    var onInactive: () -> Void = {}
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let probed = content.background { if KeepAliveProbe.on { KeptLifecycleProbe(screen: state.screen) } }
        Group {
            if Self.envFlip {   // rollback: the old per-switch environment flip
                probed.environment(\.screenActive, state.active).environment(\.uiAnchorsOff, !state.active)
            } else {
                probed.environment(\.keptScreen, state)   // [aksearch] one constant object; readers observe it
            }
        }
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

/// [warmups] A screen whose first build can be done in slices (each a few ms) before it is shown: `buildSlice()`
/// makes the next part and returns true while more is to do. The shell then puts the view in (hidden) and shows it.
/// [r31] A big child of a sliced screen: the first of its kind goes into the window empty, its children after it.
@MainActor protocol ShellSlicedInsert: NSView {}
/// [margins] A view whose first layout in a sliced screen build goes in slices of its own: `layoutSlice()` until false.
@MainActor protocol ShellSlicedLayout: AnyObject {
    func layoutSlice() -> Bool
}

@MainActor protocol ShellSlicedScreen: AnyObject {
    func buildSlice() -> Bool
    /// The part the last `buildSlice()` made (launch log).
    var sliceName: String { get }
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
    static func has(_ screen: Screen) -> Bool { factories[KeepAlive.slot(screen)] != nil }
    /// [int] AppKit screens built hidden ahead of their first visit, in this order (one `Prewarm` idle step each), before
    /// the SwiftUI kept screens. Owners add theirs in `registerDefaults`. A screen that warms itself (Playlists) isn't
    /// listed: it queues its own steps from `prewarmers`.
    static var ahead: [Screen] = []
    /// [warmups] Screens whose first build is sliced (`ShellSlicedScreen`).
    static var sliced: Set<Screen> = []
    /// [akplaylists] Ahead-of-time work that needs the shell's app / router / container: the shell queues each as one
    /// `Prewarm` idle step when it first shows a screen.
    static var prewarmers: [@MainActor (AppModel, Router, NSView) -> Void] = []

    /// Every AppKit screen's registration (the screen owners add their line here).
    static func registerDefaults() {
        if ProcessInfo.processInfo.environment["SUMMIT_LIGHTING_SWIFTUI"] == nil {   // [aklight] the SwiftUI screen for comparisons
            ShellScreens.register(.lighting) { LightViewController(app: $0, router: $1) }
        }
        if ProcessInfo.processInfo.environment["SUMMIT_PERFORM_SWIFTUI"] == nil {   // [akdecks] the SwiftUI shell for comparisons
            ShellScreens.register(.perform) { PerformViewController(app: $0, router: $1) }
        }
        registerLibrary()   // [aklib] Library + Liked
        registerSearch()   // [aksearch] Search
        registerControllers()   // [akdecks] Controllers
        // [akplaylists] Built ahead in the real window, hidden under the shown screen (`ahead`): the first visit is a
        // visibility toggle. (An off-screen prewarm window cost more to move the screen out of than a cold build.)
        VeiledDrops.install()   // before any screen is built
        ShellScreens.register(.playlists) { PlaylistsViewController(app: $0, router: $1) }
        // [int] Built ahead, in this order: Lighting (aklight: its parts then come one `Prewarm.next` pass each), Library
        // (aklib), Search (aksearch), Playlists (akplaylists: its lists then grow in, `Prewarm` steps), Perform (when
        // launch shows another screen), Controllers (akdecks).
        ahead = [.lighting, .library, .search, .playlists, .perform, .controllers].filter { has($0) }
        // [warmups] Built in slices (≤ 4 ms each) ahead, and behind the loading screen when it is the launch screen.
        sliced = Set([.perform].filter { has($0) })
    }
}


extension NSView {
    /// [akshell] Weak: a set of ObjectIdentifiers outlived its views, and a new view at a freed one's address (a closed
    /// window's screen) read as veiled (UI QA "no nav.settings": the new sidebar's row inside a "veiled" view).
    private static let veils = NSHashTable<NSView>.weakObjects()
    /// [aklight] The views veiled now (screens, and kept panes inside screens).
    static var veiledViews: [NSView] { veils.allObjects }
    /// [aklight] A kept screen hidden by alpha (SUMMIT_SOFT_HIDE): not drawn by the render server (opacity 0), out of
    /// hit testing (the container), out of accessibility.
    static func veiled(_ v: NSView, _ on: Bool) {
        if on {
            veils.add(v)
            SummitVeilWalkInstall()
            SummitVeilWalkSet(v, true)
            if veilByAlpha { v.alphaValue = 0 } else {
                // [aklight] By the CALayer: the NSView stays unhidden (its table rows and backing stores stay), and Core
                // Animation leaves the subtree out of rendering (alpha 0 was still committed and composited each frame).
                v.wantsLayer = true
                CATransaction.begin(); CATransaction.setDisableActions(true)
                v.layer?.isHidden = true
                CATransaction.commit()
                hold(v, true)
            }
            v.setAccessibilityElement(false)
            v.setAccessibilityHidden(true)
            if NSEvent.pressedMouseButtons & 1 != 0 { VeiledDrops.sweep() }   // a drag switched screens on its way: the one left takes no drop
        } else {
            veils.remove(v)
            if veilByAlpha { v.alphaValue = 1 } else {
                v.wantsLayer = true
                hold(v, false)
                CATransaction.begin(); CATransaction.setDisableActions(true)
                v.layer?.isHidden = false
                CATransaction.commit()
            }
            SummitVeilWalkInstall()
            SummitVeilWalkSet(v, false)
            PKView.flushDirtyKept(in: v)
            v.setAccessibilityElement(false)
            v.setAccessibilityHidden(false)
            VeiledDrops.shown(v)
        }
    }
    nonisolated(unsafe) private static var holdKey = 0
    /// [sw-bugs] Keeps a veiled view's layer hidden. AppKit writes its own idea of isHidden into the layer whenever the
    /// view enters a window or a view around it is unhidden (every screen built at idle does both): the screen was then
    /// drawn under the shown one, all of it, on every frame until the next switch.
    private static func hold(_ v: NSView, _ on: Bool) {
        var o: NSKeyValueObservation?
        if on, let l = v.layer {
            o = l.observe(\.isHidden, options: [.new]) { [weak v] l, _ in
                guard !l.isHidden else { return }
                MainActor.assumeIsolated {
                    guard let v, isVeiled(v), v.layer === l else { return }
                    CATransaction.begin(); CATransaction.setDisableActions(true)
                    l.isHidden = true
                    CATransaction.commit()
                }
            }
        }
        objc_setAssociatedObject(v, &holdKey, o, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    }
    /// SUMMIT_VEIL=alpha: the first form (alpha 0), for A/B.
    static let veilByAlpha = ProcessInfo.processInfo.environment["SUMMIT_VEIL"] == "alpha"
    /// Veiled screens whose layer AppKit had unhidden (UI QA: should stay 0).
    static var veilLost = 0
    /// [int] Which kept screens lost their veil (UI QA reports it).
    static var veilLostLog: [String] = []
    static func isVeiled(_ v: NSView) -> Bool { veils.count > 0 && veils.contains(v) }
    /// Hidden, or inside a veiled (kept, not shown) screen: use this where a hidden screen should do nothing (key
    /// monitors, display links, timers, Metal views).
    var screenIsAway: Bool { isHiddenOrVeiled }
    /// [r36] A kept pane goes away or comes back with its picture (isHidden drops it, and coming back drew all its text
    /// again in one frame). Not live: isHidden, as before.
    func away(_ on: Bool) {
        if RowStage.live && KeptScreensHost.Container.softHide {
            if !on, NSView.isVeiled(self) { NSView.veiled(self, false) }
            if isHidden { isHidden = false }
            if on, !NSView.isVeiled(self) { NSView.veiled(self, true) }
        } else {
            if NSView.isVeiled(self) { NSView.veiled(self, false) }
            if isHidden != on { isHidden = on }
        }
    }
    /// Hidden, or inside a veiled screen.
    var isHiddenOrVeiled: Bool {
        if isHiddenOrHasHiddenAncestor { return true }
        var v: NSView? = self
        while let x = v { if NSView.isVeiled(x) { return true }; v = x.superview }
        return false
    }
}

/// [aksearch] UI QA only (`KeepAliveProbe.on`): one of each lifecycle helper at a kept screen's root, so the test can
/// count that every kept screen's hooks fire on show and on hide.
private struct KeptLifecycleProbe: View {
    let screen: String
    var body: some View {
        ZStack {
            ScreenActiveHook { on in KeepAliveProbe.hit(screen, on ? "root.on" : "root.off") }
            WhenScreenActive { Color.clear.frame(width: 0, height: 0) }
            Color.clear.frame(width: 0, height: 0)
                .onScreenShown { KeepAliveProbe.hit(screen, "root.shown") }
                .onScreenHidden { KeepAliveProbe.hit(screen, "root.hidden") }
        }
        .frame(width: 0, height: 0)
    }
}
