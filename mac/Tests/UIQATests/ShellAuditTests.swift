import AppKit
import SwiftUI
import SummitUI
import Testing
@testable import Summit

/// [swshell] What the shell audit (2026-12-22) fixed: polling behind other screens, keys taken from text fields, a
/// standard-defaults write per screen switch, a stale sync tooltip, snapshot size.
extension UIQA {
@MainActor @Suite(.serialized) struct ShellAuditTests {
    private func host(_ s: Screen) throws -> (AppModel, UIHost) {
        UIQAEnv.setUp()
        KeepAlive.screens = KeepAlive.defaultScreens
        let app = AppModel(route: Route(s), snapshot: true)
        app.library.apply(try UIQALibrary.payload())
        return (app, UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) })
    }
    private func wait(_ s: Double, _ h: UIHost) async {
        let end = Date().addingTimeInterval(s)
        repeat { try? await Task.sleep(for: .milliseconds(20)); h.pump(0.01) } while Date() < end
    }

    /// Settings is kept alive: its sections' polls (2-5 s, some of them database calls on main) went on for ever.
    @Test func settingsPollsStopBehindOtherScreens() async throws {
        try await SharedStateGate.run {
            let (app, h) = try host(.settings)
            defer { h.close(); SettingsPolls.on = false; SettingsPolls.counts = [:] }
            SettingsPolls.on = true; SettingsPolls.counts = [:]
            await wait(1.5, h)
            app.router.go(.search); await wait(1, h)
            app.router.go(.settings); await wait(3, h)
            #expect(!SettingsPolls.counts.isEmpty, "Settings shown: nothing polled (this check would pass vacuously)")
            app.router.go(.search); await wait(0.5, h)
            SettingsPolls.counts = [:]
            await wait(6.5, h)
            #expect(SettingsPolls.counts.isEmpty, "Settings hidden, still polling: \(SettingsPolls.counts)")
        }
    }

    /// ⌘→ in a text field moves the insertion point; the menu's Next Track doesn't get it.
    @Test func commandArrowsStayInTheTextField() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let t = NSTextView(frame: NSRect(x: 0, y: 0, width: 300, height: 30))
            t.string = "warm dub techno"
            t.setSelectedRange(NSRange(location: 0, length: 0))
            func key(_ code: UInt16, _ c: Int, _ m: NSEvent.ModifierFlags) -> NSEvent {
                let s = String(UnicodeScalar(c)!)
                return NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: m.union([.function, .numericPad]), timestamp: 0, windowNumber: 0, context: nil,
                                        characters: s, charactersIgnoringModifiers: s, isARepeat: false, keyCode: code)!
            }
            #expect(AppDelegate.textKey(key(124, NSRightArrowFunctionKey, .command), .command, t), "⌘→ went on to the menu")
            #expect(t.selectedRange().location == 15, "⌘→ goes to the end of the line")
            #expect(AppDelegate.textKey(key(123, NSLeftArrowFunctionKey, .command), .command, t))
            #expect(t.selectedRange().location == 0)
            #expect(!AppDelegate.textKey(key(124, NSRightArrowFunctionKey, .option), .option, t), "only ⌘ arrows are menu keys")
        }
    }

    /// The route is saved outside UserDefaults.standard (a write there re-evaluates every @AppStorage view).
    @Test func switchingScreensWritesNoStandardDefaults() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let before = LibPrefs.object("route")
            defer { if let before { LibPrefs.set(before, "route") } else { FastPrefs.store.removeObject(forKey: "route") } }
            let r = Router(initial: Route(.library), persist: true)
            r.go(.map)   // (moves an old standard value over, once)
            let old = UserDefaults.standard.data(forKey: "route")
            r.go(.search); r.go(.settings, "audio")
            #expect(old == nil && UserDefaults.standard.data(forKey: "route") == nil, "the route is still written to .standard")
            #expect(Router(persist: true).route == Route(.settings, "audio"), "the route isn't restored at launch")
        }
    }

    /// A device's name leaves the Sync tooltip when it is unplugged; Settings names its key.
    @Test func sidebarTooltips() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = AppModel(route: Route(.library), snapshot: true)
            let row = ShellNavRow(screen: .sync, model: app), base = row.toolTip
            row.led = .init(busy: false, help: "Garmin")
            #expect(row.toolTip?.contains("Garmin") == true)
            row.led = nil
            #expect(row.toolTip == base, "still names the unplugged device: \(row.toolTip ?? "")")
            #expect(ShellNavRow(screen: .settings, model: app).toolTip?.contains("⌘,") == true)
        }
    }

    /// Every command of the real menu bar, the ⌘K list's rows, and how long opening it takes.
    @Test func paletteHasEveryCommandAndOpensFast() async throws {
        try await SharedStateGate.run {
            let (app, h) = try host(.library)
            defer { ShellPalette.shared.host.close(); h.close() }
            h.pump(0.5)
            let menu = MainMenu.build(model: app, delegate: AppDelegate())
            let all = ShellCommands.all(menu: menu, model: app)
            for s in Screen.sidebarOrder { #expect(all.contains { $0.title == s.title }, "\(s) isn't in the list") }
            #expect(all.contains { $0.title == "New Playlist" && $0.keys == "⌘N" })
            #expect(Set(all.map(\.id)).count == all.count, "ids must be unique")
            var ms: [Double] = []
            for _ in 0..<5 {
                let t = CACurrentMediaTime()
                ShellPalette.shared.open(app, over: h.window)
                ShellPalette.shared.host.panel?.contentView?.layoutSubtreeIfNeeded()
                ms.append((CACurrentMediaTime() - t) * 1000)
                h.pump(0.1)
                #expect(ShellPalette.shared.host.isOpen)
                #expect(ShellPalette.shared.host.handle(53) && !ShellPalette.shared.host.isOpen, "Esc closes")
            }
            let m = ShellPalette.makeModel(app); m.all = all
            var worst = 0.0
            for q in ["l", "li", "lig", "a", "playlist new", "zz"] { let t = CACurrentMediaTime(); m.query = q; worst = max(worst, (CACurrentMediaTime() - t) * 1000) }
            print(String(format: "palette: open first %.1f ms, then %.1f ms; worst keystroke %.2f ms (%d commands)", ms[0], ms[1...].max()!, worst, all.count))
            #expect(worst < 8, "filtering must fit a frame")
            #expect(ms[1...].min()! < 50, "opening \(ms)")
        }
    }

    /// ⇧/⌘ arrows are the player's keys; on the mix screens they do nothing (Space was guarded, these weren't).
    /// Handled = nil; `mixing` must swallow ⌘→, which elsewhere goes on to the menu.
    @Test func arrowsDoNothingOnTheMixScreens() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let d = AppDelegate()
            d.model = AppModel(route: Route(.perform), snapshot: true)
            d.window = SummitWindow(contentRect: NSRect(x: 0, y: 0, width: 200, height: 200), styleMask: [.titled], backing: .buffered, defer: true)
            d.window.isReleasedWhenClosed = false
            let s = String(UnicodeScalar(NSRightArrowFunctionKey)!)
            let e = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [.command, .function, .numericPad], timestamp: 0, windowNumber: 0, context: nil,
                                     characters: s, charactersIgnoringModifiers: s, isARepeat: false, keyCode: 124)!
            for screen in [Screen.perform, .lighting] {
                d.model.router.go(screen)
                #expect(d.handleKey(e) == nil, "\(screen): ⌘→ went on to Next Track")
            }
            d.model.router.go(.library)
            #expect(d.handleKey(e) != nil, "in the library ⌘→ is the menu's")
        }
    }

    /// The hidden lasso outline had an endless animation: Core Animation work on a Map nobody touches.
    @Test func mapAtRestAnimatesNoLasso() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let v = MapCanvasView(engine: try #require(MapEngine()), snapshot: false)   // (the snapshot canvas has no lasso layer)
            let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400), styleMask: [.borderless], backing: .buffered, defer: false)
            w.isReleasedWhenClosed = false
            w.contentView = v
            defer { w.contentView = nil; w.close() }
            func keys(_ l: CALayer) -> [String] { (l.animationKeys() ?? []) + (l.sublayers ?? []).flatMap(keys) }
            #expect(v.layer?.sublayers?.isEmpty == false)
            #expect(v.layer.map(keys)?.contains("ants") == false)
        }
    }

    @Test func snapshotWindowKeepsItsSize() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let screen = try #require(NSScreen.main)
            let w = SummitWindow(contentRect: NSRect(x: 0, y: 0, width: 1512, height: 982), styleMask: [.titled, .closable, .resizable, .fullSizeContentView], backing: .buffered, defer: false)
            w.isReleasedWhenClosed = false
            let big = NSRect(x: 0, y: 0, width: 1512, height: screen.frame.height + 500)
            #expect(w.constrainFrameRect(big, to: screen) != big, "AppKit no longer limits the window: exactSize isn't needed")
            w.exactSize = true
            #expect(w.constrainFrameRect(big, to: screen) == big)
        }
    }
}
}
