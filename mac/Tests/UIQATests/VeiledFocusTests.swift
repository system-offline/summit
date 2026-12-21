import AppKit
import Foundation
import Testing
@testable import Summit

/// [int] Soft hide keeps screens in the window at alpha 0 ("veiled"). Nothing in a veiled screen may take keyboard focus
/// (Tab / Shift-Tab through the key-view loop, or a first responder left over after a switch) or show up in the
/// accessibility tree (VoiceOver, UI lint).
extension UIQA {
@MainActor @Suite(.serialized) struct VeiledFocusTests {
    @Test func focusAndAccessibilityStayOutOfVeiledScreens() async throws {
        guard KeptScreensHost.Container.softHide else { return }
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = AppModel(route: Route(.perform), snapshot: true)
            app.library.apply(try UIQALibrary.payload())
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
            defer { h.close() }
            h.pump(0.5)
            func container() -> KeptScreensHost.Container? {
                var stack: [NSView] = h.window.contentView.map { [$0] } ?? []
                while let v = stack.popLast() {
                    if let c = v as? KeptScreensHost.Container { return c }
                    stack.append(contentsOf: v.subviews)
                }
                return nil
            }
            var problems: [String] = []
            let screens: [Screen] = [.library, .playlists, .lighting, .search, .controllers, .perform, .library, .lighting]
            for s in screens {
                app.router.go(s); h.pump(0.5)
                guard let c = container() else { problems.append("no kept-screens container"); break }
                let veiled = c.subviews.filter { NSView.isVeiled($0) }
                // A responder left in a screen that was just veiled.
                if let fr = h.window.firstResponder as? NSView, c.inVeiledScreen(fr) {
                    problems.append("\(s.rawValue): first responder \(type(of: fr)) in a veiled screen after the switch")
                }
                // Tab x30, then Shift-Tab x30 (as the window does for the keys).
                for i in 0..<60 {
                    if i < 30 { h.window.selectNextKeyView(nil) } else { h.window.selectPreviousKeyView(nil) }
                    h.pump(0)
                    if let fr = h.window.firstResponder as? NSView, c.inVeiledScreen(fr) {
                        problems.append("\(s.rawValue): \(i < 30 ? "Tab" : "Shift-Tab") \(i % 30 + 1) focused \(type(of: fr)) in a veiled screen")
                        break
                    }
                }
                // The accessibility tree: no element inside a veiled screen (walked from the window's content view).
                var stack: [(Any, Int)] = [(h.window.contentView as Any, 0)]
                var leaked = 0, sample = ""
                while let (e, d) = stack.popLast() {
                    guard d < 60, let o = e as? NSObject else { continue }
                    if let v = o as? NSView, veiled.contains(where: { v.isDescendant(of: $0) }) {
                        leaked += 1; if sample.isEmpty { sample = "\(type(of: v))" }
                        continue
                    }
                    let sel = NSSelectorFromString("accessibilityChildren")
                    let kids = (o.responds(to: sel) ? o.value(forKey: "accessibilityChildren") as? [Any] : nil) ?? []
                    for k in kids { stack.append((k, d + 1)) }
                }
                if leaked > 0 { problems.append("\(s.rawValue): \(leaked) accessibility elements inside veiled screens (first \(sample))") }
            }
            print("veiled focus: \(screens.count) switches, \(problems.count) problems" + problems.map { "\n  " + $0 }.joined())
            #expect(problems.isEmpty, Comment(rawValue: problems.joined(separator: "\n")))
        }
    }
}
}
