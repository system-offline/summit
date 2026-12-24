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
    var justClosed: Bool { CACurrentMediaTime() - closedAt < 0.25 }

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

    /// Shows `p` with `content` in it, a part per frame. `alive` false: given up meanwhile; `lost`: its place went away.
    static func stage(_ p: NSPopover, _ content: AnyView, from v: NSView, edge: NSRectEdge, alive: @escaping () -> Bool, lost: @escaping () -> Void) {
        func host() -> FramedPopoverContent {
            let vc = FramedPopoverContent(rootView: content)
            vc.sizingOptions = [.preferredContentSize]
            return vc
        }
        guard RowStage.live else {
            p.contentViewController = host()
            p.show(relativeTo: v.bounds, of: v, preferredEdge: edge)
            return
        }
        // One step per frame, after the frame that answers the click: made, measured, laid out, its window.
        var vc: FramedPopoverContent!, box: FramedPopoverBox!, size = CGSize.zero
        let steps: [@MainActor () -> Void] = [
            { vc = host(); _ = vc.view },
            { size = vc.view.fittingSize },
            { vc.view.setFrameSize(size); vc.view.layoutSubtreeIfNeeded() },
            // [r35] The window at its size, and the content a frame later: both at once was 8-12 ms.
            { [weak v] in
                guard let v else { return }
                box = FramedPopoverBox(size: size)
                p.contentViewController = box
                p.contentSize = size
                p.show(relativeTo: v.bounds, of: v, preferredEdge: edge)
            },
            {
                box.fill(vc)
                // AppKit focuses the first field as the window comes; there was none yet.
                if let w = box.view.window, w.firstResponder === w || w.firstResponder == nil || w.firstResponder === box.view, let f = Self.firstField(vc.view) { w.makeFirstResponder(f) }
            },
        ]
        run(steps[...], v, alive, lost)
    }
    private static func firstField(_ v: NSView) -> NSTextField? {
        for s in v.subviews where !s.isHidden {
            if let f = s as? NSTextField, f.isEditable, f.isEnabled { return f }
            if let f = firstField(s) { return f }
        }
        return nil
    }
    private static func run(_ steps: ArraySlice<@MainActor () -> Void>, _ v: NSView, _ alive: @escaping () -> Bool, _ lost: @escaping () -> Void) {
        guard let step = steps.first else { return }
        SummitVeilActing(0.1)
        ShellRunLoop.after(0.009) { [weak v] in
            guard alive() else { return }
            guard let v, v.window != nil else { lost(); return }
            step()
            run(steps.dropFirst(), v, alive, lost)
        }
    }
    func close() {
        guard let p = popover else { return }
        if p.isShown { p.close() } else { popoverDidClose(Notification(name: NSPopover.didCloseNotification)) }
    }
    func popoverWillClose(_ n: Notification) { closedAt = CACurrentMediaTime() }
    func popoverDidClose(_ n: Notification) {
        guard popover != nil else { return }
        popover = nil
        closedAt = max(closedAt, CACurrentMediaTime() - 0.2)
        let c = closed
        closed = {}
        c()
    }
}

/// The popover's own controller: a plain view of the content's size, then the content in it. (Giving the popover the
/// content's controller a frame later instead rebuilt its window: 12-17 ms.)
private final class FramedPopoverBox: NSViewController {
    init(size: CGSize) {
        super.init(nibName: nil, bundle: nil)
        view = NSView(frame: NSRect(origin: .zero, size: size))
        preferredContentSize = size
    }
    required init?(coder: NSCoder) { fatalError() }
    func fill(_ vc: FramedPopoverContent) {
        addChild(vc)
        vc.view.frame = view.bounds
        vc.view.autoresizingMask = [.width, .height]
        view.addSubview(vc.view)
        vc.laidOut = { [weak self, weak vc] in
            guard let self, let vc else { return }
            let s = vc.preferredContentSize
            guard s.width > 0, s.height > 0, s != self.preferredContentSize else { return }
            ShellRunLoop.next { [weak self] in self?.preferredContentSize = s }   // not inside the layout that found it
        }
    }
}
/// SwiftUI keeps `preferredContentSize` up to date, but tells no parent controller: look after each layout.
private final class FramedPopoverContent: NSHostingController<AnyView> {
    var laidOut: () -> Void = {}
    override func viewDidLayout() {
        super.viewDidLayout()
        laidOut()
    }
}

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
