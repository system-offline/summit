import AppKit
import SwiftUI

private struct DetachedParkedKey: EnvironmentKey { static let defaultValue = false }
public extension EnvironmentValues {
    /// [aklists] The view is kept alive but parked out of sight: detached AppKit content (DetachedHostView) hides.
    var detachedParked: Bool {
        get { self[DetachedParkedKey.self] }
        set { self[DetachedParkedKey.self] = newValue }
    }
}

/// [aklists] An AppKit container that AppKit content placed by SwiftUI can live in instead (the shell's screen container:
/// KeptScreensHost.Container today, akshell's ShellView screen container next). It must not be inside a SwiftUI hosting
/// view's own layout path for the content's layout changes (the screen's root NSView that hosts kept screens).
public protocol DetachedContentContainer: NSView {}

/// [aklists] Keeps a hot AppKit subtree (a track table that tiles rows at frame rate while it scrolls) OUT of SwiftUI's
/// view hierarchy: SwiftUI places this empty placeholder; the content lives in the nearest `DetachedContentContainer`
/// above it, at the placeholder's frame, shown while the placeholder is. Inside a hosting view every scroll step's
/// tiling became a whole-window SwiftUI transaction (aklight: 28–57 late frames scrolling at speed; 0 outside).
/// Without a container (a view hosted on its own, e.g. in a test) the content is embedded in the placeholder as usual.
/// Same mechanism as aklight's LDetachedPlaceholder (Lighting), generalised by a marker protocol.
public final class DetachedHostView: NSView {
    /// Posted by a container (object: the container) after it reordered its subviews: detached content goes back above
    /// the screen it belongs to.
    public static let containerReordered = Notification.Name("summit.detachedHost.containerReordered")
    /// What the caller made (the scroll view); lives in `box`, which is what moves between the placeholder and the container.
    public let inner: NSView
    private let content: NSView = DetachedBox()
    private weak var container: NSView?
    /// The container's child that holds this placeholder (the screen's hosting view): the content stays just above it.
    private weak var screenHost: NSView?
    private var tokens: [NSObjectProtocol] = []
    private var kvo: [NSKeyValueObservation] = []

    public init(_ content: NSView) {
        inner = content
        super.init(frame: .zero)
        content.frame = self.content.bounds
        content.autoresizingMask = [.width, .height]
        self.content.addSubview(content)
    }
    required init?(coder: NSCoder) { fatalError() }
    public override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
    public override func hitTest(_ point: NSPoint) -> NSView? { container == nil ? super.hitTest(point) : nil }
    /// The detached content: what callers (and tests) mean by "the table".
    public var isDetached: Bool { container != nil }
    /// Kept alive but not shown (a kept tab parked aside by SwiftUI, e.g. with an offset: SwiftUI may move it by layer
    /// geometry the placeholder can't observe). Set from `EnvironmentValues.detachedParked`.
    public var parked = false { didSet { if parked != oldValue { sync() } } }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        attach()
    }
    public override func removeFromSuperview() { detach(); content.removeFromSuperview(); super.removeFromSuperview() }
    deinit {
        let c = content
        MainActor.assumeIsolated { c.removeFromSuperview() }
    }

    private func detach() {
        tokens.forEach(NotificationCenter.default.removeObserver); tokens = []
        kvo = []
    }

    private func attach() {
        detach()
        guard window != nil else {
            // Out of the window (screen torn down / moved): take the content along, embedded.
            if content.superview !== self { content.removeFromSuperview() }
            container = nil
            return
        }
        var c: NSView? = superview
        while let x = c, !(x is DetachedContentContainer) { c = x.superview }
        container = c
        guard let c else {
            if content.superview !== self { content.frame = bounds; content.autoresizingMask = [.width, .height]; addSubview(content) }
            return
        }
        content.autoresizingMask = []
        var top: NSView = self
        while let p = top.superview, p !== c { top = p }
        screenHost = top
        raise()
        tokens.append(NotificationCenter.default.addObserver(forName: Self.containerReordered, object: c, queue: nil) { [weak self] _ in
            MainActor.assumeIsolated { self?.raise() }
        })
        var v: NSView? = self
        while let x = v, x !== c {
            x.postsFrameChangedNotifications = true
            tokens.append(NotificationCenter.default.addObserver(forName: NSView.frameDidChangeNotification, object: x, queue: nil) { [weak self] _ in
                MainActor.assumeIsolated { self?.sync() }
            })
            kvo.append(x.observe(\.isHidden) { [weak self] _, _ in MainActor.assumeIsolated { self?.sync() } })
            v = x.superview
        }
        sync()
    }

    /// Just above the screen's hosting view in the container (other screens' content and hosts keep their order).
    private func raise() {
        guard let c = container, let h = screenHost, h.superview === c else { return }
        let sv = c.subviews
        guard let hi = sv.firstIndex(where: { $0 === h }) else { return }
        if content.superview === c, let ci = sv.firstIndex(where: { $0 === content }), ci > hi {
            // Above its screen; is any other screen's host between? Then move right above ours.
            if !sv[(hi + 1)..<ci].contains(where: { !($0 is DetachedContentMarker) }) { sync(); return }
        }
        c.addSubview(content, positioned: .above, relativeTo: h)
        sync()
    }

    private func sync() {
        guard let c = container, content.superview === c else { return }
        let f = convert(bounds, to: c)
        if content.frame != f { content.frame = f }
        // A placeholder parked out of its clipping ancestors (a kept tab moved 20,000 pt aside, a zero-size slot; views don't clip, so by frame) or
        // faded out by SwiftUI shows nothing; nor does its content.
        let hide = parked || window == nil || isHiddenOrHasHiddenAncestor || !f.intersects(c.bounds) || f.isEmpty || effectiveAlpha < 0.01
        if content.isHidden != hide { content.isHidden = hide }
    }
    private var effectiveAlpha: CGFloat {
        var a: CGFloat = 1, v: NSView? = self
        while let x = v, x !== container { a *= x.alphaValue; v = x.superview }
        return a
    }
    public override func setFrameSize(_ s: NSSize) { super.setFrameSize(s); sync() }
    public override func setFrameOrigin(_ p: NSPoint) { super.setFrameOrigin(p); sync() }
}

/// [aklists] Detached contents in a container (so `raise()` can tell them from screens' hosting views).
public protocol DetachedContentMarker: NSView {}
final class DetachedBox: NSView, DetachedContentMarker {
    override var isFlipped: Bool { true }
}
