import SwiftUI

/// Names a SwiftUI element for the UI-test driver: `.uiAnchor("pl.new")`. Only while UI tests run does it record the
/// element's frame (window coordinates, top-left origin); otherwise it adds nothing to the view.
extension View {
    @ViewBuilder func uiAnchor(_ id: String) -> some View {
        if UIAnchors.enabled, UIAnchors.inSwiftUI { modifier(UIAnchorModifier(id: id)) } else { self }
    }

    /// [fixperf] Like `uiAnchor`, and also records the size the element wants (`UIAnchors.ideals[id]`, its ideal size
    /// measured on a hidden copy), so a layout test can tell a label was truncated (frame narrower than its ideal).
    /// Use on leaf views (a `Text`): the hidden copy must not carry anchors of its own.
    @ViewBuilder func uiFitAnchor(_ id: String) -> some View {
        if UIAnchors.enabled, UIAnchors.inSwiftUI {
            modifier(UIAnchorModifier(id: id))
                .background(alignment: .topLeading) {
                    self.fixedSize().hidden().allowsHitTesting(false).accessibilityHidden(true)
                        .onGeometryChange(for: CGSize.self, of: { $0.size }) { UIAnchors.ideals[id] = $0 }
                }
        } else { self }
    }

    /// [fixperf] Records only this view's size in `UIAnchors.ideals[id]` (e.g. a hidden, fixed-size copy of a
    /// placeholder: the width it needs).
    @ViewBuilder func uiIdeal(_ id: String) -> some View {
        if UIAnchors.enabled { onGeometryChange(for: CGSize.self, of: { $0.size }) { UIAnchors.ideals[id] = $0 } } else { self }
    }
}

@MainActor
enum UIAnchors {
    /// [uifix] Settable so `swift test` layout tests (Tests/UIQATests) can turn anchors on before hosting a view.
    static var enabled = ProcessInfo.processInfo.environment["SUMMIT_UITEST"] != nil
    /// [r34] false in the lag test: SwiftUI's anchors insert a view each when their screen wakes, which the app never
    /// does; AppKit's cost nothing until a test reads them.
    static var inSwiftUI = true
    static var frames: [String: CGRect] = [:]
    /// [fixperf] Ideal sizes recorded by `uiFitAnchor`.
    static var ideals: [String: CGSize] = [:]
    /// [uifuzz] Which copy of each anchored view wrote its frame (see UIAnchorProbe).
    static var owners: [String: UUID] = [:]
}

private struct UIAnchorModifier: ViewModifier {
    let id: String
    @Environment(\.uiAnchorsOff) private var offStored
    @Environment(\.keptScreen) private var kept   // [aksearch] off while its kept screen is away (read here: only anchors update)
    func body(content: Content) -> some View {
        let off = offStored || !(kept?.active ?? true)
        // Same structure either way (an if / else around `content` would rebuild the anchored subtree on a toggle).
        content.background { if !off { GeometryReader { g in UIAnchorProbe(id: id, f: g.frame(in: .global)) } } }
    }
}

extension EnvironmentValues {
    /// [perfui] true inside hidden measuring copies (`CachedFit`): their anchors must not report frames.
    var uiAnchorsOff: Bool {
        get { self[UIAnchorsOffKey.self] }
        set { self[UIAnchorsOffKey.self] = newValue }
    }
}

private struct UIAnchorsOffKey: EnvironmentKey { static let defaultValue = false }

/// [uifuzz] The reader's child, owning its anchor: when SwiftUI rebuilds it (a screen switch), the new copy appears
/// before the old one disappears, often at the same frame. The old check (remove on disappear if the frame is
/// unchanged) dropped the live copy's anchor (`shell.main` vanished after every screen switch); now only the copy that
/// wrote the frame last may update or remove it.
private struct UIAnchorProbe: View {
    let id: String
    let f: CGRect
    @State private var token = UUID()
    var body: some View {
        Color.clear
            .onAppear { UIAnchors.frames[id] = f; UIAnchors.owners[id] = token }
            .onChange(of: f) { _, n in
                if UIAnchors.owners[id] == nil || UIAnchors.owners[id] == token { UIAnchors.frames[id] = n; UIAnchors.owners[id] = token }
            }
            .onDisappear { if UIAnchors.owners[id] == token { UIAnchors.frames[id] = nil; UIAnchors.owners[id] = nil } }
    }
}

// MARK: - [appkit] Anchors for AppKit views (the hybrid move: hot screens are AppKit + Metal/CALayer)

/// Names an AppKit view for the UI-test driver, like SwiftUI's `.uiAnchor`: `view.uiAnchor("perf.deck.0")`.
/// Costs nothing unless UI tests run. Frames are read when a test asks (`UIAnchors.collectAppKit()`), in window
/// coordinates with a top-left origin, so tests see SwiftUI and AppKit anchors the same way. `ideal` (optional) is the
/// size the view wants (a label's intrinsic size) so layout tests can tell it was truncated.
extension NSView {
    /// `fit: false` for big containers (the shell's regions): no fitting size (a whole Auto Layout solve of the subtree).
    func uiAnchor(_ id: String, fit: Bool = true) {
        guard UIAnchors.enabled else { return }
        // [aklib] Several screens' views may carry one id (Library's and Playlists' tag panel toggle, both kept
        // alive): all are kept, the visible one reports.
        var list = (UIAnchors.appKit[id] ?? []).filter { $0.view != nil && $0.view !== self }
        list.append(UIAnchors.Weak(view: self, fit: fit))
        UIAnchors.appKit[id] = list
    }
}

extension NSView {
    /// [aklower] Names a part of an AppKit view that isn't a view of its own (a drawn button): `rect` in the view's
    /// coordinates, read when a test asks.
    func uiAnchor(_ id: String, rect: @escaping @MainActor () -> CGRect) {
        guard UIAnchors.enabled else { return }
        var list = (UIAnchors.appKit[id] ?? []).filter { $0.view != nil && $0.view !== self }   // [int] several per id (aklib)
        list.append(UIAnchors.Weak(view: self, fit: false, rect: rect))
        UIAnchors.appKit[id] = list
    }
}

extension UIAnchors {
    struct Weak { weak var view: NSView?; var fit = true; var rect: (@MainActor () -> CGRect)? = nil }   // [int] aklib's list + aklower's rect
    static var appKit: [String: [Weak]] = [:]

    /// Copies every live, visible AppKit anchor's frame into `frames` (and its fitting size into `ideals`); drops dead
    /// or hidden ones. The harness calls this before reading frames. [r38] `fits: false`: the frames only (a fitting size
    /// is an Auto Layout solve per anchor; asking for one frame during a timed run must not cost the app's main thread that).
    static func collectAppKit(fits: Bool = true) {
        for (id, all) in appKit {
            let live = all.filter { $0.view != nil }
            if live.count != all.count { appKit[id] = live.isEmpty ? nil : live }
            // The shown one in the newest window (a closed test host's window can outlive it), latest registered first.
            let shown = live.enumerated().filter { $0.element.view.map { $0.window != nil && !$0.isHiddenOrVeiled } ?? false }
            let w = shown.max { a, b in
                let wa = a.element.view?.window?.windowNumber ?? 0, wb = b.element.view?.window?.windowNumber ?? 0
                return wa != wb ? wa < wb : a.offset < b.offset
            }?.element ?? live.last ?? Weak(view: nil)
            guard !shown.isEmpty, let v = w.view, let win = v.window else {   // (a shown one, checked above)
                if frames[id] != nil, owners[id] == nil { frames[id] = nil }
                continue
            }
            let r = v.convert(w.rect?() ?? v.bounds, to: nil)   // window coordinates, bottom-left origin
            let h = win.contentView?.bounds.height ?? win.frame.height
            frames[id] = CGRect(x: r.minX, y: h - r.maxY, width: r.width, height: r.height)
            owners[id] = nil
            guard fits, w.fit else { continue }
            let fit = v.fittingSize
            if fit.width > 0 { ideals[id] = fit }
        }
    }
}
