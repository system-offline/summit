import SwiftUI

/// Names a SwiftUI element for the UI-test driver: `.uiAnchor("pl.new")`. Only while UI tests run does it record the
/// element's frame (window coordinates, top-left origin); otherwise it adds nothing to the view.
extension View {
    @ViewBuilder func uiAnchor(_ id: String) -> some View {
        if UIAnchors.enabled { modifier(UIAnchorModifier(id: id)) } else { self }
    }

    /// [fixperf] Like `uiAnchor`, and also records the size the element wants (`UIAnchors.ideals[id]`, its ideal size
    /// measured on a hidden copy), so a layout test can tell a label was truncated (frame narrower than its ideal).
    /// Use on leaf views (a `Text`): the hidden copy must not carry anchors of its own.
    @ViewBuilder func uiFitAnchor(_ id: String) -> some View {
        if UIAnchors.enabled {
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
    static var frames: [String: CGRect] = [:]
    /// [fixperf] Ideal sizes recorded by `uiFitAnchor`.
    static var ideals: [String: CGSize] = [:]
    /// [uifuzz] How many copies of each anchored view are on screen (see UIAnchorModifier).
    static var live: [String: Int] = [:]
    /// [uifuzz] A frame measured before its view appeared (set on appear).
    static var pending: [String: CGRect] = [:]
}

private struct UIAnchorModifier: ViewModifier {
    let id: String
    func body(content: Content) -> some View {
        // [uifuzz] The frame comes from the view itself (onGeometryChange), and leaves only when no copy of the view is
        // on screen. It used to come from a GeometryReader's child, which SwiftUI rebuilds on a screen switch (the new
        // child appears before the old one disappears, at the same frame): the old "remove if the frame is unchanged"
        // dropped live anchors (`shell.main` vanished after every screen switch), and a late update from the old child
        // could leave a stale frame.
        content
            .onGeometryChange(for: CGRect.self, of: { $0.frame(in: .global) }) { f in
                if UIAnchors.live[id, default: 0] > 0 { UIAnchors.frames[id] = f } else { UIAnchors.pending[id] = f }
            }
            .onAppear {
                UIAnchors.live[id, default: 0] += 1
                if let f = UIAnchors.pending.removeValue(forKey: id) { UIAnchors.frames[id] = f }
            }
            .onDisappear {
                let n = (UIAnchors.live[id] ?? 1) - 1
                UIAnchors.live[id] = n > 0 ? n : nil
                if n <= 0 { UIAnchors.frames[id] = nil }
            }
    }
}
