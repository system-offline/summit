import AppKit
import Foundation
import Testing
@testable import Summit

/// [int] Diagnostic (SUMMIT_AXDIAG=1): which text fields the accessibility tree exposes after Library → Search, with
/// each one's view ancestry (veiled / hidden), to find what still leaks out of a veiled screen.
extension UIQA {
@MainActor @Suite(.serialized) struct VeiledAXDiagTests {
    @Test func dumpTextFieldsInAccessibility() async throws {
        guard ProcessInfo.processInfo.environment["SUMMIT_AXDIAG"] != nil else { return }
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = AppModel(route: Route(.perform), snapshot: true)
            app.library.apply(try UIQALibrary.payload())
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
            defer { h.close() }
            h.pump(0.5)
            for s in [Screen.library, .playlists, .liked, .search] { app.router.go(s); h.pump(0.5) }
            var stack: [(Any, [String])] = [(h.window.contentView as Any, [])]
            while let (e, path) = stack.popLast() {
                guard path.count < 60, let o = e as? NSObject else { continue }
                let role = o.responds(to: NSSelectorFromString("accessibilityRole")) ? (o.value(forKey: "accessibilityRole") as? String ?? "") : ""
                let name = "\(type(of: o))"
                if role == "AXTextField" || role == "AXSearchField" || role == "AXButton" && path.count > 0 && name.contains("Header") {
                    var chain: [String] = []
                    var v = o as? NSView
                    while let x = v {
                        chain.append("\(type(of: x))\(NSView.isVeiled(x) ? "[VEILED]" : "")\(x.isHidden ? "[hidden]" : "")\(x.layer?.isHidden == true ? "[layerHidden]" : "")")
                        v = x.superview
                    }
                    let f = o.responds(to: NSSelectorFromString("accessibilityFrame")) ? (o.value(forKey: "accessibilityFrame") as? NSValue)?.rectValue ?? .zero : .zero
                    print("axdiag \(role) \(name) frame \(f) via \(path.suffix(4).joined(separator: " > "))\n   views: \(chain.joined(separator: " < "))")
                }
                let kids = o.responds(to: NSSelectorFromString("accessibilityChildren")) ? (o.value(forKey: "accessibilityChildren") as? [Any] ?? []) : []
                for k in kids { stack.append((k, path + [name])) }
            }
        }
    }
}
}
