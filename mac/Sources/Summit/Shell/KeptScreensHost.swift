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
        /// [aklight] A screen that is AppKit at its root (nil = a SwiftUI screen, built by `make`).
        var makeView: (@MainActor (Screen) -> KeptAppKitScreen?)?
        private var views: [Screen: KeptAppKitScreen] = [:]
        private var hosts: [Screen: (view: KeptHostingView, state: KeptScreenState, content: AnyView)] = [:]
        private var current: Screen?
        override var isFlipped: Bool { true }
        override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
        override func invalidateIntrinsicContentSize() {}

        func show(_ s: Screen?) {
            if let s, hosts[s] == nil, views[s] == nil, let v = makeView?(s) {
                v.frame = bounds
                v.autoresizingMask = []
                addSubview(v)
                views[s] = v
            }
            if let s, hosts[s] == nil, views[s] == nil, let make {
                let state = KeptScreenState()
                let content = make(s)
                let h = KeptHostingView(rootView: root(s, content, active: true))
                h.sizingOptions = []   // the container sizes it; it never asks the window for min / max sizes
                h.frame = bounds
                h.autoresizingMask = []
                addSubview(h)
                hosts[s] = (h, state, content)
            }
            current = s
            for (k, e) in hosts {
                let on = k == s
                if on {
                    if e.view.frame != bounds { e.view.frame = bounds }   // hidden ones keep their last size
                    if e.view.isHidden { e.view.isHidden = false }
                    if subviews.last !== e.view { addSubview(e.view, positioned: .above, relativeTo: nil) }   // over the one leaving
                    if !e.state.active { e.state.active = true; e.view.rootView = root(k, e.content, active: true) }
                } else if e.state.active {
                    // [akshell] Leaving: the screen sees `screenActive = false` first (its frame drivers, timers and
                    // tasks stop), then it is hidden. A hidden top-level hosting view doesn't run SwiftUI updates, so
                    // hiding it at once left it believing it was shown. Covered by the new screen meanwhile.
                    e.state.active = false
                    // A new root value, not only the observable: the hosting view re-runs its root at once.
                    e.view.rootView = root(k, e.content, active: false)
                    ShellRunLoop.after(0.3) { [weak self] in self?.wentInactive(k) }
                }
            }
            for (k, v) in views {
                if k == s {
                    if v.frame != bounds { v.frame = bounds }
                    if v.isHidden { v.isHidden = false }
                    if subviews.last !== v { addSubview(v, positioned: .above, relativeTo: nil) }
                    if !v.screenActive { v.setScreenActive(true) }
                } else if v.screenActive {
                    // Same order as a SwiftUI screen: it sees "inactive" first (its hosting views update while
                    // visible), then it is hidden, covered by the new screen meanwhile.
                    v.setScreenActive(false)
                    ShellRunLoop.after(0.3) { [weak self] in self?.wentInactive(k) }
                }
            }
        }

        private func root(_ s: Screen, _ content: AnyView, active: Bool) -> AnyView {
            AnyView(KeptRoot(active: active, content: content) { [weak self] in self?.wentInactive(s) })
        }

        /// The screen's SwiftUI saw `screenActive = false` (or the fallback fired): hide it unless it is shown again.
        func wentInactive(_ k: Screen) {
            if let v = views[k] {
                if k != current, !v.screenActive, !v.isHidden { v.isHidden = true }
                return
            }
            guard k != current, let e = hosts[k], !e.state.active, !e.view.isHidden else { return }
            e.view.isHidden = true
        }

        override func layout() {
            super.layout()
            if let current, let h = hosts[current]?.view, h.frame != bounds { h.frame = bounds }
            if let current, let v = views[current], v.frame != bounds { v.frame = bounds }
        }
    }
}

/// [aklight] A kept screen that is an AppKit view at its root (its regions host their own SwiftUI): told when it is
/// shown or hidden, hidden by the container after it saw "inactive".
@MainActor class KeptAppKitScreen: NSView {
    private(set) var screenActive = true
    func setScreenActive(_ on: Bool) { screenActive = on; screenActiveChanged(on) }
    func screenActiveChanged(_ on: Bool) {}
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
    let active: Bool
    let content: AnyView
    var onInactive: () -> Void = {}
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        content
            .environment(\.screenActive, active)
            .environment(\.uiAnchorsOff, !active)
            .onChange(of: active) { _, on in if !on { ShellRunLoop.next(onInactive) } }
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
