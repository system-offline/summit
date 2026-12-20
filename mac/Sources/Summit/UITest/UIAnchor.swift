import SwiftUI

/// Names a SwiftUI element for the UI-test driver: `.uiAnchor("pl.new")`. Only while UI tests run does it record the
/// element's frame (window coordinates, top-left origin); otherwise it adds nothing to the view.
extension View {
    @ViewBuilder func uiAnchor(_ id: String) -> some View {
        if UIAnchors.enabled { modifier(UIAnchorModifier(id: id)) } else { self }
    }
}

@MainActor
enum UIAnchors {
    /// [uifix] Settable so `swift test` layout tests (Tests/UIQATests) can turn anchors on before hosting a view.
    static var enabled = ProcessInfo.processInfo.environment["SUMMIT_UITEST"] != nil
    static var frames: [String: CGRect] = [:]
}

private struct UIAnchorModifier: ViewModifier {
    let id: String
    func body(content: Content) -> some View {
        content.background(GeometryReader { g in
            let f = g.frame(in: .global)
            Color.clear
                .onAppear { UIAnchors.frames[id] = f }
                .onChange(of: f) { _, n in UIAnchors.frames[id] = n }
                .onDisappear { if UIAnchors.frames[id] == f { UIAnchors.frames[id] = nil } }
        })
    }
}
