import AppKit
import SwiftUI
import SummitUI
import Testing
@testable import Summit

/// [swshell] What the shell audit (2026-12-22) fixed: polling behind other screens, keys taken from text fields, a
/// standard-defaults write per screen switch, a stale sync tooltip, snapshot size.
extension UIQA {
@MainActor @Suite(.serialized) struct ShellAuditTests {
    /// Draws itself (a view with only a layer colour isn't in cacheDisplay's picture when a parent's layer is hidden).
    private final class Paint: NSView {
        override func draw(_ r: NSRect) { NSColor.systemPink.setFill(); bounds.fill() }
    }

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

    /// [r33] A click the shown screen doesn't take is offered by AppKit to the screens behind it, past the container's own
    /// check: every hidden one refuses it (a click in Library had opened a playlist).
    @Test func hiddenScreensTakeNoClicks() async throws {
        try await SharedStateGate.run {
            let (app, h) = try host(.library)
            defer { h.close() }
            await wait(1, h)
            for s in KeepAlive.screens { app.router.go(s); await wait(0.8, h) }
            app.router.go(.library); await wait(1.5, h)
            func container(_ v: NSView) -> NSView? { v is KeptScreensHost.Container ? v : v.subviews.lazy.compactMap { container($0) }.first }
            let c = try #require(container(h.host))
            let hidden = c.subviews.filter { NSView.isVeiled($0) }
            #expect(hidden.count >= 5, "only \(hidden.count) hidden screens: nothing checked")
            for v in hidden {
                for x in [0.1, 0.3, 0.6, 0.9] { for y in [0.15, 0.4, 0.8] {
                    let hit = v.hitTest(CGPoint(x: v.frame.minX + v.frame.width * x, y: v.frame.minY + v.frame.height * y))
                    #expect(hit == nil, "\(type(of: v)) is hidden and took a click: \(hit.map { "\(type(of: $0))" } ?? "")")
                } }
            }
            let shown = try #require(c.subviews.first { !$0.isHidden && !NSView.isVeiled($0) })
            #expect(shown.hitTest(CGPoint(x: shown.frame.midX, y: shown.frame.midY)) != nil, "the shown screen takes no clicks")
        }
    }

    /// [r34] The deck switch in steps, and the stage's one canvas with lighting on and off (pictures: SUMMIT_R34_SHOTS).
    @Test func deckSwitchAndStageEndComplete() async throws {
        try await SharedStateGate.run {
            UIHost.onScreen = true   // on a screen, unseen: the stage only renders there
            defer { UIHost.onScreen = false }
            let (app, h) = try host(.perform)
            defer { LightModel.shared.turnOff(); PerformModel.shared.setDeckCount(2); h.close() }
            let dir = ProcessInfo.processInfo.environment["SUMMIT_R34_SHOTS"]
            @MainActor func shot(_ n: String) { if let dir { h.savePNG("\(dir)/\(n).png") } }
            @MainActor func all<V: NSView>(_ t: V.Type, _ v: NSView) -> [V] { (v.isHiddenOrVeiled ? [] : [v as? V].compactMap { $0 }) + v.subviews.flatMap { all(t, $0) } }
            await wait(1.5, h)
            for n in [4, 2, 4, 2] {
                PerformModel.shared.setDeckCount(n); await wait(0.8, h)
                #expect(all(PKDeckView.self, h.host).count == n)
                #expect(all(PKMixerView.self, h.host).count == n / 2)
                let r = all(PKDeckView.self, h.host).map { $0.convert($0.bounds, to: nil) }
                for i in r.indices { for j in r.indices where j > i { #expect(r[i].intersection(r[j]).isEmpty, "decks \(i) and \(j) overlap at \(n)") } }
                shot("perform-\(n)")
            }
            app.router.go(.lighting); await wait(1.5, h)
            let v = try #require(all(VizStageView.self, h.host).first)
            shot("lighting")
            // The canvas on the screen, read back on its own render thread (a window's picture has no Metal in it).
            struct Read: @unchecked Sendable { var image: CGImage?, venue: String?, fixtures = 0 }
            @MainActor func stage(_ name: String) async throws -> Read {
                let v = try #require(all(VizStageView.self, h.host).first), r = try #require(v.renderer, "\(name): the canvas has no renderer")
                let got = await withCheckedContinuation { (c: CheckedContinuation<Read, Never>) in
                    VizRenderThread.shared.perform {
                        let i = r.renderImage(width: 1000, height: 480), sc = r.currentScene
                        c.resume(returning: Read(image: i, venue: sc?.0.name, fixtures: sc?.0.fixtures.count ?? 0))
                    }
                }
                #expect(got.venue == v.source?.venue.name && got.fixtures > 0, "\(name): the renderer shows \(got.venue ?? "nothing")")
                let i = try #require(got.image), rep = NSBitmapImageRep(cgImage: i)
                var lit = 0
                for x in stride(from: 5, to: 1000, by: 10) { for y in stride(from: 5, to: 480, by: 10) {
                    if let c = rep.colorAt(x: x, y: y), max(c.redComponent, c.greenComponent, c.blueComponent) > 0.12 { lit += 1 }
                } }
                print("stage \(name): \(lit) of 4800 points lit, venue \(got.venue ?? "-"), \(got.fixtures) fixtures")
                if let dir { try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: "\(dir)/stage-\(name).png")) }
                #expect(lit > 20, "\(name): the stage is dark")
                return got
            }
            #expect(all(VizStageView.self, h.host).count == 1 && v.source != nil)
            let demo = v.source
            _ = try await stage("demo")
            LightModel.shared.turnOn(); await wait(2, h)
            #expect(all(VizStageView.self, h.host).first === v, "a new canvas"); #expect(v.source !== demo, "still the demo")
            _ = try await stage("live")
            LightModel.shared.turnOff(); await wait(1, h)
            _ = try await stage("demo-again")
        }
    }

    @MainActor @Observable final class Grow { var rows = 3 }
    private struct Growing: View {
        let g: Grow
        @State var text = ""
        var body: some View {
            VStack(alignment: .leading) {
                TextField("Name", text: $text).frame(width: 180)
                ForEach(0..<g.rows, id: \.self) { Text("Row \($0)").frame(height: 20) }
            }.padding(12)
        }
    }
    /// [r35] A popover built over frames ends as AppKit's own: the content's size, following it, filled, focused alike.
    @Test func framedPopoverEndsLikeAppKits() async throws {
        try await SharedStateGate.run {
            UIHost.onScreen = true
            let (_, h) = try host(.library)
            let was = RowStage.live
            defer { UIHost.onScreen = false; RowStage.live = was; h.close() }
            await wait(0.5, h)
            var got: [(CGSize, CGSize, Bool)] = []
            for live in [false, true] {
                RowStage.live = live
                let g = Grow(), p = FramedPopover()
                let spot = NSView(frame: NSRect(x: 600, y: 400, width: 40, height: 20)); h.host.addSubview(spot)
                defer { spot.removeFromSuperview() }
                p.show(AnyView(Growing(g: g)), from: spot)
                await wait(0.6, h)
                let pop = try #require(p.popover), a = pop.contentSize
                #expect(pop.isShown)
                let field = pop.contentViewController?.view.window?.firstResponder is NSText
                g.rows = 9; await wait(0.6, h)
                got.append((a, pop.contentSize, field))
                g.rows = 1; await wait(0.6, h)
                #expect(pop.contentSize.height < a.height, "live \(live): it doesn't shrink with its content")
                g.rows = 9; await wait(0.6, h)
                let v = try #require(pop.contentViewController?.view), content = live ? v.subviews.first : v
                #expect((v.subviews.count == 1) == live, "live \(live) took the other path")
                #expect(v.bounds.size == pop.contentSize && content?.frame.size == v.bounds.size, "live \(live): the content doesn't fill it: \(v.subviews.map { "\(type(of: $0)) \($0.frame)" })")
                if let dir = ProcessInfo.processInfo.environment["SUMMIT_R34_SHOTS"], let r = v.bitmapImageRepForCachingDisplay(in: v.bounds) {
                    v.cacheDisplay(in: v.bounds, to: r)
                    try? r.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: "\(dir)/pop-\(live).png"))
                }
                p.close()
                for _ in 0..<30 where p.isShown { await wait(0.1, h) }
                #expect(!p.isShown, "live \(live): still there after 3 s")
            }
            print("popovers: \(got)")
            #expect(got[0].0 == got[1].0 && got[0].1 == got[1].1, "sizes differ")
            #expect(got[1].1.height > got[1].0.height + 100, "it doesn't follow its content")
            #expect(got[0].2 == got[1].2, "the focus differs")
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
            // The Edit menu is validated without waiting for Dictation: same answer as AppKit's.
            func states(_ m: NSMenu) -> [String] { m.items.compactMap { i in i.submenu != nil || i.action == nil || i.title.isEmpty || ShellCommands.systemAdded.contains(NSStringFromSelector(i.action!)) ? nil : "\(i.title) \(i.isEnabled)" } }
            for sub in menu.items.compactMap(\.submenu) {
                ShellCommands.validate(sub); let own = states(sub)
                sub.update(); let appKit = states(sub)
                let text = ["Cut", "Copy", "Paste", "Select All"]
                #expect(own.filter { s in !text.contains { s.hasPrefix($0) } } == appKit.filter { s in !text.contains { s.hasPrefix($0) } }, "\(sub.title)")
            }
            var ms: [Double] = []
            app.window = h.window   // as AppDelegate sets it (the build ahead orders the panel in behind it once)
            defer { app.window = nil }
            // What SwiftUI leaves for the next turns counts too.
            func turn() { for _ in 0..<3 { RunLoop.main.run(mode: .default, before: Date()) }; CATransaction.flush() }
            h.pump(0.3)
            var idle: [Double] = []
            for _ in 0..<5 { let t = CACurrentMediaTime(); turn(); idle.append((CACurrentMediaTime() - t) * 1000) }
            var warm: [Double] = []
            for (n, step) in ShellPalette.shared.warmSteps(app) {
                let t = CACurrentMediaTime(); step(); turn(); let d = (CACurrentMediaTime() - t) * 1000
                warm.append(d); if d > 1.5 { print(String(format: "palette built ahead: %@ %.1f ms", n, d)) }
                h.pump(0.02)
            }
            print(String(format: "palette: an empty turn %.1f ms", idle.max()!)); print("palette built ahead, ms a step: " + warm.map { String(format: "%.1f", $0) }.joined(separator: " "))
            for _ in 0..<5 {
                let t = CACurrentMediaTime()
                ShellPalette.shared.open(app, over: h.window)
                ShellPalette.shared.host.panel?.contentView?.layoutSubtreeIfNeeded()
                turn()
                ms.append((CACurrentMediaTime() - t) * 1000)
                h.pump(0.1)
                #expect(ShellPalette.shared.host.isOpen)
                #expect(ShellPalette.shared.host.handle(53) && !ShellPalette.shared.host.isOpen, "Esc closes")
            }
            // Kept between openings, but always fresh: yesterday's query is gone and typing goes to the field.
            ShellPalette.shared.model?.query = "old"
            ShellPalette.shared.open(app, over: h.window); h.pump(0.1)
            #expect(ShellPalette.shared.model?.query == "" && ShellPalette.shared.model?.cursor == 0)
            #expect(ShellPalette.shared.host.panel?.firstResponder is NSText, "typing doesn't reach the field")
            if let dir = ProcessInfo.processInfo.environment["SUMMIT_PALETTE_SHOTS"] {
                @MainActor func shot(_ v: NSView?, _ name: String) {
                    h.pump(0.3)
                    guard let v, let r = v.bitmapImageRepForCachingDisplay(in: v.bounds) else { return }
                    v.cacheDisplay(in: v.bounds, to: r)
                    try? r.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: dir + "/" + name + ".png"))
                }
                shot(ShellPalette.shared.host.panel?.contentView, "k-all")
                ShellPalette.shared.model?.query = "lig"; _ = ShellPalette.shared.host.handle(125)
                shot(ShellPalette.shared.host.panel?.contentView, "k-lig")
                TagPalette.shared.open(ids: app.library.tracks.prefix(3).map(\.id), in: h.window)
                shot(TagPalette.shared.panel?.contentView, "t-all")
                TagPalette.shared.model.query = "zzz"; shot(TagPalette.shared.panel?.contentView, "t-new")
                TagPalette.shared.close()
                ShellPalette.shared.open(app, over: h.window)
            }
            ShellPalette.shared.host.close()
            let m = ShellPalette.makeModel(app); m.all = all
            var worst = 0.0
            for q in ["l", "li", "lig", "a", "playlist new", "zz"] { let t = CACurrentMediaTime(); m.query = q; worst = max(worst, (CACurrentMediaTime() - t) * 1000) }
            print(String(format: "palette: open first %.1f ms, then %.1f ms; worst keystroke %.2f ms (%d commands)", ms[0], ms[1...].max()!, worst, all.count))
            #expect(worst < 8, "filtering must fit a frame")
            #if DEBUG
            #expect(ms[1...].min()! < 50, "opening \(ms)")
            #else
            #expect(ms[1...].sorted()[2] < 8.3, "opening must fit one 120 Hz frame: \(ms)")
            #expect(ms[0] < 8.3, "so must the first one: \(ms[0])")
            #endif
        }
    }

    /// A screen built ahead (never shown) stays out of the picture: its layer is hidden, also after AppKit put it in the window.
    @Test func screensBuiltAheadAreReallyHidden() async throws {
        try await SharedStateGate.run {
            let (_, h) = try host(.library)
            defer { h.close() }
            await wait(0.8, h)
            func find(_ v: NSView) -> KeptScreensHost.Container? { (v as? KeptScreensHost.Container) ?? v.subviews.lazy.compactMap(find).first }
            let c = try #require(h.window.contentView.flatMap(find))
            for s in [Screen.perform, .lighting, .playlists] {
                guard c.buildAhead(s) else { continue }
                await wait(0.8, h)
            }
            let v = NSView.veiledViews.filter { $0.superview === c }
            #expect(!v.isEmpty)
            for x in v { #expect(x.layer?.isHidden == true, "\(type(of: x)) is drawn under the shown screen") }
        }
    }

    /// What each kept screen holds on to once visited (this process, the test's small library).
    @Test func keptScreensMemory() async throws {
        try await SharedStateGate.run {
            func mb() -> Double {
                var i = task_vm_info_data_t(), n = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<integer_t>.size)
                let r = withUnsafeMutablePointer(to: &i) { $0.withMemoryRebound(to: integer_t.self, capacity: Int(n)) { task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &n) } }
                return r == KERN_SUCCESS ? Double(i.phys_footprint) / 1_048_576 : 0
            }
            let (app, h) = try host(.search)
            defer { h.close() }
            await wait(2, h)
            var last = mb(), total = 0.0, line = String(format: "kept screens: start %.0f MB", last)
            for s in [Screen.library, .playlists, .discover, .map, .tree, .tagging, .settings, .sync, .controllers, .perform, .lighting] {
                app.router.go(s); await wait(1.5, h)
                let now = mb(); line += String(format: " · %@ %+.0f", s.rawValue, now - last); total += now - last; last = now
            }
            print(line + String(format: " · all %+.0f MB", total))
            #expect(total < 700, "\(line)")
        }
    }

    /// Perform's area is taller (its strip is lower than the player bar): hidden behind Library, one row of it showed
    /// through the line above the player bar. The line's pixels must not depend on what is hidden.
    @Test func nothingShowsThroughTheLineAboveThePlayer() async throws {
        try await SharedStateGate.run {
            let (app, h) = try host(.library)
            defer { h.close() }
            await wait(0.8, h)
            func find(_ v: NSView) -> KeptScreensHost.Container? { (v as? KeptScreensHost.Container) ?? v.subviews.lazy.compactMap(find).first }
            _ = h.window.contentView.flatMap(find)?.buildAhead(.perform)
            await wait(0.8, h)
            for s in [Screen.library, .map, .settings, .search] {
                app.router.go(s); await wait(1.0, h)
                let v = try #require(h.window.contentView), H = v.bounds.height
                func row() throws -> [UInt32] {
                    let r = NSRect(x: 0, y: v.isFlipped ? H - Tokens.playerBarHeight - 1 : Tokens.playerBarHeight, width: v.bounds.width, height: 1)
                    let rep = try #require(v.bitmapImageRepForCachingDisplay(in: r))
                    v.cacheDisplay(in: r, to: rep)
                    let y = rep.pixelsHigh - 1   // the hairline: the last pixel row above the bar
                    return (0..<rep.pixelsWide).map { x in rep.colorAt(x: x, y: y).map { UInt32($0.redComponent * 255) << 16 | UInt32($0.greenComponent * 255) << 8 | UInt32($0.blueComponent * 255) } ?? 0 }
                }
                // Something bright all over the hidden screens: whatever shows through is seen, wherever it lies.
                let paint = NSView.veiledViews.filter { !$0.isHidden && $0.isDescendant(of: v) }.map { k -> NSView in
                    let p = Paint(); p.frame = k.bounds; k.addSubview(p); return p
                }
                defer { paint.forEach { $0.removeFromSuperview() } }
                let with = try row()
                let kept = NSView.veiledViews.filter { !$0.isHidden && $0.isDescendant(of: v) }
                #expect(!kept.isEmpty, "\(s): no kept screen behind it (nothing tested)")
                kept.forEach { $0.isHidden = true }
                let without = try row()
                kept.forEach { $0.isHidden = false }
                #expect(with == without, "\(s): \(zip(with, without).filter { $0 != $1 }.count) pixels of another screen show")
                #expect(Set(with).count < 40, "\(s): the line isn't a line (\(Set(with).count) colours)")
            }
        }
    }

    /// The look-out runs only while asked, says a lost controller once (not on a single blip), and never opens a window.
    @Test func gigWatchIsQuiet() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = AppModel(route: Route(.perform), snapshot: true), w = GigWatch.shared
            w.app = app
            defer { w.liveChanged(false); w.app = nil }
            w.controllerRead("X"); #expect(app.toasts.current == nil && !w.isRunning, "Live mode off: silent")
            w.liveChanged(true)
            #expect(w.isRunning)
            w.controllerRead("DDJ-FLX10"); #expect(app.toasts.current == nil, "there from the start: nothing to say")
            w.controllerRead(nil); #expect(app.toasts.current == nil, "one missed reading is a blip")
            w.controllerRead(nil); #expect(app.toasts.current?.message.contains("DDJ-FLX10 is disconnected") == true)
            #expect(app.toasts.current?.actionTitle != nil && !GigCheckPanel.shared.host.isOpen, "a message with a button, never a window")
            w.controllerRead("DDJ-FLX10"); #expect(app.toasts.current?.message.contains("connected again") == true)
            w.liveChanged(false); #expect(!w.isRunning)
        }
    }

    /// The index: there, in the free margin, and a click on a section or a row inside one goes to it.
    @Test func settingsIndexIsBesideTheColumn() async throws {
        try await SharedStateGate.run {
            let (_, h) = try host(.settings)
            defer { h.close() }
            await wait(1, h)
            let i = try #require(h.frame("settings.index")), c = try #require(h.frame("settings.column"))
            #expect(i.maxX <= c.minX + 1, "index \(i) over the column \(c)")
            #expect(i.width > 100)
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
