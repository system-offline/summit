import AppKit
import SummitObjC
import SummitUI
import SwiftUI

/// [r33] A popover over a few frames: its content is made, measured and laid out, then its window comes. All in one
/// frame (NSPopover's and SwiftUI's own way) was 15-25 ms per opening, first or not.
@MainActor final class FramedPopover: NSObject, NSPopoverDelegate {
    private(set) var popover: NSPopover?
    private var closed: () -> Void = {}
    private var closedAt = -1.0
    /// Coming or there.
    var isShown: Bool { popover != nil }
    /// A click on its own button: the popover closes on the press, so the release must not open it again.
    var justClosed: Bool { CACurrentMediaTime() - closedAt < 0.10 }

    func show(_ content: AnyView, from v: NSView, below: Bool = true, closed: @escaping () -> Void = {}) {
        guard popover == nil, v.window != nil else { closed(); return }
        self.closed = closed
        let p = NSPopover()
        p.behavior = .transient
        p.appearance = NSAppearance(named: .darkAqua)
        p.delegate = self
        popover = p
        Self.stage(p, content, from: v, edge: below == v.isFlipped ? .maxY : .minY, alive: { [weak self, weak p] in p != nil && self?.popover === p },
                   lost: { [weak self] in self?.popoverDidClose(Notification(name: NSPopover.didCloseNotification)) })
    }

    /// Shows `p` with `content` directly without multi-frame staging timers (ADR-0005).
    static func stage(_ p: NSPopover, _ content: AnyView, from v: NSView, edge: NSRectEdge, alive: @escaping () -> Bool, lost: @escaping () -> Void) {
        let vc = FramedPopoverContent(rootView: content)
        vc.sizingOptions = [.preferredContentSize]
        guard alive(), v.window != nil else { lost(); return }
        p.contentViewController = vc
        p.show(relativeTo: v.bounds, of: v, preferredEdge: edge)
        if let w = vc.view.window, w.firstResponder === w || w.firstResponder == nil || w.firstResponder === vc.view, let f = Self.firstField(vc.view) {
            w.makeFirstResponder(f)
        }
    }
    private static func firstField(_ v: NSView) -> NSTextField? {
        for s in v.subviews where !s.isHidden {
            if let f = s as? NSTextField, f.isEditable, f.isEnabled { return f }
            if let f = firstField(s) { return f }
        }
        return nil
    }
    func close() {
        guard let p = popover else { return }
        if p.isShown { p.close() } else { popoverDidClose(Notification(name: NSPopover.didCloseNotification)) }
    }
    func popoverWillClose(_ n: Notification) { closedAt = CACurrentMediaTime() }
    func popoverDidClose(_ n: Notification) {
        guard popover != nil else { return }
        popover = nil
        closedAt = max(closedAt, CACurrentMediaTime() - 0.05)
        let c = closed
        closed = {}
        c()
    }
}

/// Hosts SwiftUI popover content directly so `preferredContentSize` tracks layout natively.
private final class FramedPopoverContent: NSHostingController<AnyView> {}

/// `.popover(isPresented:)` over two frames.
private struct FramedPopoverAnchor<P: View>: NSViewRepresentable {
    @Binding var open: Bool
    let name: String
    let content: () -> P
    @Environment(\.self) private var env

    func makeCoordinator() -> FramedPopover { FramedPopover() }
    func makeNSView(context: Context) -> FramedPopoverSpot { let v = FramedPopoverSpot(); v.name = name; return v }
    func updateNSView(_ v: FramedPopoverSpot, context: Context) {
        let c = context.coordinator
        guard open != c.isShown else { return }
        let env = env, content = content, open = $open
        ShellRunLoop.next {   // not inside SwiftUI's own update
            if open.wrappedValue, !c.isShown {
                if c.justClosed { open.wrappedValue = false; return }
                c.show(AnyView(content().environment(\.self, env)), from: v) { if open.wrappedValue { open.wrappedValue = false } }
            } else if !open.wrappedValue { c.close() }
        }
    }
    static func dismantleNSView(_ v: FramedPopoverSpot, coordinator: FramedPopover) { coordinator.close() }
}
/// Where a popover hangs from (it lies behind its button and takes no clicks).
final class FramedPopoverSpot: NSView {
    var name = ""
    override var isFlipped: Bool { true }
    override func hitTest(_ p: NSPoint) -> NSView? { nil }
}
extension View {
    func framedPopover(_ name: String, isPresented: Binding<Bool>, @ViewBuilder content: @escaping () -> some View) -> some View {
        background { FramedPopoverAnchor(open: isPresented, name: name, content: content) }
    }
}
