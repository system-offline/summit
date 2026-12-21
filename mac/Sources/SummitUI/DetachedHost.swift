import AppKit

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
    public let content: NSView
    private weak var container: NSView?
    private var tokens: [NSObjectProtocol] = []
    private var kvo: [NSKeyValueObservation] = []

    public init(_ content: NSView) {
        self.content = content
        super.init(frame: .zero)
    }
    required init?(coder: NSCoder) { fatalError() }
    public override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
    public override func hitTest(_ point: NSPoint) -> NSView? { container == nil ? super.hitTest(point) : nil }
    /// The detached content: what callers (and tests) mean by "the table".
    public var isDetached: Bool { container != nil }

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
        if content.superview !== c { c.addSubview(content, positioned: .above, relativeTo: nil) }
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

    private func sync() {
        guard let c = container, content.superview === c else { return }
        let f = convert(bounds, to: c)
        if content.frame != f { content.frame = f }
        let hide = window == nil || isHiddenOrHasHiddenAncestor
        if content.isHidden != hide { content.isHidden = hide }
    }
    public override func setFrameSize(_ s: NSSize) { super.setFrameSize(s); sync() }
    public override func setFrameOrigin(_ p: NSPoint) { super.setFrameOrigin(p); sync() }
}
