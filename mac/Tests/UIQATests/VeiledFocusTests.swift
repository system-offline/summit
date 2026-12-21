import AppKit
import Foundation
import Testing
import SummitUI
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
            let screens: [Screen] = [.library, .playlists, .discover, .lighting, .search, .map, .controllers, .settings, .perform, .discover, .search, .library, .lighting]   // AppKit + SwiftUI (veiled KeptHostingView) screens
            for s in screens {
                app.router.go(s); h.pump(0.5)
                guard let c = container() else { problems.append("no kept-screens container"); break }
                let veiled = NSView.veiledViews.filter { $0.isDescendant(of: c) }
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
                    // A field's cell stands for it in the tree (NSSearchFieldCell, NSTextFieldCell): check its control.
                    if let v = (o as? NSView) ?? (o as? NSCell)?.controlView, veiled.contains(where: { v.isDescendant(of: $0) }) {
                        leaked += 1; if sample.isEmpty { sample = "\(type(of: v))" }
                        continue
                    }
                    let sel = NSSelectorFromString("accessibilityChildren")
                    let kids = (o.responds(to: sel) ? o.value(forKey: "accessibilityChildren") as? [Any] : nil) ?? []
                    for k in kids { stack.append((k, d + 1)) }
                }
                if leaked > 0 { problems.append("\(s.rawValue): \(leaked) accessibility elements inside veiled screens (first \(sample))") }
            }
            print("veiled focus: beeps (silenced) \(Beep.count)" + Beep.log.prefix(8).map { "\n  " + $0 }.joined())
            print("veiled focus: \(screens.count) switches, \(problems.count) problems" + problems.map { "\n  " + $0 }.joined())
            #expect(problems.isEmpty, Comment(rawValue: problems.joined(separator: "\n")))
        }
    }
    /// [int] The guard catches a leak: focus forced into a veiled screen (`makeFirstResponder` on a field there) is moved
    /// out at once, and an explicit key-view loop that crosses a veiled screen is skipped by Tab.
    @Test func guardMovesFocusOutOfVeiledScreens() async throws {
        guard KeptScreensHost.Container.softHide else { return }
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = AppModel(route: Route(.perform), snapshot: true)
            app.library.apply(try UIQALibrary.payload())
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
            defer { h.close() }
            h.pump(0.5)
            app.router.go(.library); h.pump(0.5)
            app.router.go(.perform); h.pump(0.5)
            var stack: [NSView] = h.window.contentView.map { [$0] } ?? []
            var found: KeptScreensHost.Container?
            while let v = stack.popLast() {
                if let c = v as? KeptScreensHost.Container { found = c; break }
                stack.append(contentsOf: v.subviews)
            }
            let c = try #require(found, "no kept-screens container")
            let veiledRoot = try #require(c.subviews.first { NSView.isVeiled($0) }, "no veiled screen after Library → Perform")
            let shownRoot = try #require(c.subviews.first { !$0.isHidden && !NSView.isVeiled($0) }, "no shown screen")
            func owner(_ r: NSResponder?) -> NSView? {
                if let t = r as? NSText, let d = t.delegate as? NSView { return d }   // a field's field editor
                return r as? NSView
            }

            // 1. Forced focus: an editable field inside the veiled screen (its own, or one added for the test).
            var fields: [NSTextField] = []
            var s2: [NSView] = [veiledRoot]
            while let v = s2.popLast() {
                if let f = v as? NSTextField, f.isEditable, !f.isHidden { fields.append(f) }
                s2.append(contentsOf: v.subviews)
            }
            let added = NSTextField(frame: NSRect(x: 10, y: 10, width: 120, height: 22))
            if fields.isEmpty { veiledRoot.addSubview(added); fields.append(added) }
            defer { added.removeFromSuperview() }
            let target = fields[0]
            h.window.makeFirstResponder(target)
            h.pump(0)
            let after = owner(h.window.firstResponder)
            #expect(after.map { !c.inVeiledScreen($0) } ?? true,
                    "makeFirstResponder(\(type(of: target)) in a veiled screen): focus stayed there (\(String(describing: after.map { type(of: $0) })))")

            // 2. An explicit key-view loop a → v (veiled) → b → a: Tab from a must land on b.
            let a = NSTextField(frame: NSRect(x: 10, y: 10, width: 80, height: 22))
            let b = NSTextField(frame: NSRect(x: 100, y: 10, width: 80, height: 22))
            let v = NSTextField(frame: NSRect(x: 10, y: 40, width: 80, height: 22))
            shownRoot.addSubview(a); shownRoot.addSubview(b); veiledRoot.addSubview(v)
            defer { a.removeFromSuperview(); b.removeFromSuperview(); v.removeFromSuperview() }
            a.nextKeyView = v; v.nextKeyView = b; b.nextKeyView = a
            #expect(v.canBecomeKeyView, "the veiled field can't become key view: the loop case proves nothing")
            h.window.makeFirstResponder(a); h.pump(0)
            #expect(owner(h.window.firstResponder) === a, "could not focus the shown field")
            // Tab in a text field ends editing with NSTabTextMovement: the field asks its window for the key view after it.
            h.window.selectKeyView(following: a); h.pump(0)
            let tabbed = owner(h.window.firstResponder)
            #expect(tabbed === b, "Tab from a: \(tabbed === v ? "focus stayed on the veiled field" : tabbed === a ? "stayed on a" : "went to another view, \(String(describing: tabbed.map { type(of: $0) }))")")
            print("veiled focus guard: forced → \(String(describing: after.map { type(of: $0) })), Tab a → \(tabbed === b ? "b (skipped the veiled field)" : String(describing: tabbed.map { type(of: $0) }))")
        }
    }
}
}
