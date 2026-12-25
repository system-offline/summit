import AppKit
import PerformEngine
import SummitObjC
import SummitUI
import SwiftUI
import Testing
@testable import Summit

/// [aklower] Perform's lower half in AppKit: the FX strip (`PerformFXStripView`).
/// - `fxStripBudgets`: 4 decks playing + Beat FX / colour FX on, 1512×945: an FX1 / FX2 tab switch < 16 ms (optimized;
///   debug 3×) with 0 SwiftUI body evaluations and 0 window layouts; the type / colour pull-downs open (click → menu on
///   screen) < 50 ms; an ON toggle and an effect pick restyle the strip without a window layout.
/// - `lowerShots` (`AKLOWER_SHOTS=<dir>`): before (SwiftUI strip) / after (AppKit) at 1512×982 and 1512×945, 2 and 4
///   decks, full window + the lower half at 100 % (2× pixels).
extension UIQA {
@MainActor @Suite(.serialized) struct PerformLowerTests {
    #if DEBUG
    static let slack = 3.0
    #else
    static let slack = 1.0
    #endif

    static func fmt(_ a: [Double]) -> String {
        let s = a.sorted()
        return String(format: "median %.2f ms, max %.2f ms (n=%d)", s.isEmpty ? 0 : s[s.count / 2], s.last ?? 0, s.count)
    }

    static func fxSetup() {
        let fx = PerformFXModel.shared
        fx.select(0, "echo"); fx.channel(0, 0); fx.part(0, 1); if !fx.unit(0).on { fx.toggle(0) }
        fx.select(1, "reverb"); fx.channel(1, 1); if !fx.unit(1).on { fx.toggle(1) }
        fx.colourSelect("dub_echo")
        for d in 0..<4 { fx.colour(d, 0.3) }
    }

    /// [aklower] FastRowView: the browser scrolled at 4,800 pt/s (40 pt a frame), 4 decks playing, 100k tracks;
    /// each frame's main-thread work (move + draw the new rows) timed. AKLOWER_ROWBENCH=1 (also runs in ZeroLag).
    @Test func browserScrollFrames() async throws {
        guard ProcessInfo.processInfo.environment["AKLOWER_ROWBENCH"] != nil else { return }
        try await SharedStateGate.run {
        UIQAEnv.setUp()
        let m = PerformModel.shared
        m.deckCount = 4
        try await PerformLayoutTests.load(4)
        let app = AppModel(route: Route(.perform), snapshot: true)
        app.library.apply(try ZLRun.payload())
        ZLRun.tag(app)   // tags on every 3rd track, as in ZeroLag
        let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
        defer { h.close(); for d in 0..<4 where m.decks[d].playing { m.togglePlay(d) } }
        m.wake()
        h.pump(1.0)
        for d in 0..<4 where !m.decks[d].playing { m.togglePlay(d) }
        h.pump(1.5)
        guard let pane = PerformBrowserPaneView.onScreen, let sv = pane.scroll as NSScrollView?, let t = sv.documentView as? NSTableView else { Issue.record("no pane"); return }
        print("[aklower] rows \(t.numberOfRows)")
        let clip = sv.contentView
        for variant in ["all", "no load", "no tags"] {
            t.tableColumn(withIdentifier: .init("load"))?.isHidden = variant == "no load"
            (sv as? PerformFitScrollView)?.tagsWanted = variant != "no tags"
            h.pump(0.3)
            clip.scroll(to: .zero); sv.reflectScrolledClipView(clip); h.pump(0.3)
            var ms: [Double] = [], parts: [[Double]] = [[], [], [], []]
            for dir in [1.0, -1.0] {
                for _ in 0..<90 {
                    let t0 = CACurrentMediaTime()
                    var o = clip.bounds.origin
                    o.y = max(0, o.y + 40 * dir)
                    clip.scroll(to: o); sv.reflectScrolledClipView(clip)
                    let t1 = CACurrentMediaTime()
                    h.window.layoutIfNeeded()
                    let t2 = CACurrentMediaTime()
                    h.window.displayIfNeeded()
                    let t3 = CACurrentMediaTime()
                    CATransaction.flush()
                    let t4 = CACurrentMediaTime()
                    ms.append((t4 - t0) * 1000)
                    for (k, d) in [t1 - t0, t2 - t1, t3 - t2, t4 - t3].enumerated() { parts[k].append(d * 1000) }
                    h.pump(1.0 / 120)
                }
            }
            for (k, n) in ["scroll+tile", "layout", "display", "commit"].enumerated() { print("[aklower]   \(n): \(Self.fmt(parts[k]))") }
            let over = ms.filter { $0 > 8.3 }.count
            print("[aklower] scroll 40 pt/frame (\(variant)): \(Self.fmt(ms)), p95 \(String(format: "%.2f", ms.sorted()[ms.count * 95 / 100])) ms, frames > 8.3 ms: \(over)")
        }
        t.tableColumn(withIdentifier: .init("load"))?.isHidden = false
        }
    }

    /// [aklower] The browser scrolled at 4,800 pt/s for AKLOWER_LIVE_SECS (default 8) with 4 decks playing, FX on,
    /// the FX strip open: a common-mode 120 Hz timer moves the list while the screen runs as usual. Prints each
    /// tick's main-thread CPU since the previous tick (everything the frame did) and the PID (to `sample` it).
    @Test func browserScrollLive() async throws {
        guard ProcessInfo.processInfo.environment["AKLOWER_LIVE"] != nil else { return }
        try await SharedStateGate.run {
        UIQAEnv.setUp()
        let m = PerformModel.shared
        m.deckCount = 4
        try await PerformLayoutTests.load(4)
        UserDefaults.standard.set(true, forKey: "perform.fx.open")
        let app = AppModel(route: Route(.perform), snapshot: true)
        app.library.apply(try ZLRun.payload())
        ZLRun.tag(app)
        let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
        defer { h.close(); for d in 0..<4 where m.decks[d].playing { m.togglePlay(d) } }
        m.wake()
        h.pump(1.0)
        for d in 0..<4 where !m.decks[d].playing { m.togglePlay(d) }
        Self.fxSetup()
        h.pump(1.5)
        guard let pane = PerformBrowserPaneView.onScreen, let sv = pane.scroll as NSScrollView? else { Issue.record("no pane"); return }
        let clip = sv.contentView
        let secs = Double(ProcessInfo.processInfo.environment["AKLOWER_LIVE_SECS"] ?? "8") ?? 8
        let mode = ProcessInfo.processInfo.environment["AKLOWER_LIVE"] ?? "scroll"
        // ZeroLag's load: every core but two busy.
        let burner = ProcessInfo.processInfo.environment["AKLOWER_LIVE_BURN"] != nil
            ? UIQA.WaveFrameBudgetTests.Burner(threads: max(1, ProcessInfo.processInfo.activeProcessorCount - 2)) : nil
        defer { burner?.stop() }
        if burner != nil { h.pump(1.0) }
        print("[aklower] live \(mode) for \(secs) s, pid \(getpid())")
        fflush(stdout)
        var cpu: [Double] = [], gaps: [Double] = []
        var lastC = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID), lastT = CACurrentMediaTime()
        var dir = 1.0
        let t = Timer(timeInterval: 1.0 / 120, repeats: true) { _ in
            MainActor.assumeIsolated {
                let c = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID), now = CACurrentMediaTime()
                cpu.append(Double(c - lastC) / 1e6); gaps.append((now - lastT) * 1000)
                lastC = c; lastT = now
                if mode == "scroll" {
                    var o = clip.bounds.origin
                    o.y += 40 * dir
                    if o.y > 60_000 || o.y < 0 { dir = -dir; o.y = max(0, o.y) }
                    clip.scroll(to: o); sv.reflectScrolledClipView(clip)
                }
            }
        }
        RunLoop.main.add(t, forMode: .common)
        h.pump(secs)
        t.invalidate()
        let s = cpu.dropFirst(5).sorted(), g = gaps.dropFirst(5).sorted()
        func pct(_ a: [Double], _ p: Int) -> Double { a.isEmpty ? 0 : a[min(a.count - 1, a.count * p / 100)] }
        print(String(format: "[aklower] live %@: main CPU per tick median %.2f p95 %.2f p99 %.2f max %.2f ms; tick gap p99 %.1f max %.1f ms; ticks over 8.3 ms CPU: %d of %d",
                     mode, pct(s, 50), pct(s, 95), pct(s, 99), s.last ?? 0, pct(g, 99), g.last ?? 0, s.filter { $0 > 8.3 }.count, s.count))
        }
    }

    /// [aklower] Lighting prebuilds the browser pane in idle passes (≤ 4 ms each): the cost of each step of a new
    /// pane over a 100k library, built the way it does (init, into the window, first layout, rows, first draw).
    /// [aklower] Click-to-focus + first keys in a search field, timed per phase (AKLOWER_FOCUS=<screen> [AKLOWER_FOCUS_FIELD=
    /// shell|browser], AKLOWER_FOCUS_N, AKLOWER_FOCUS_LOOP=secs to sample): the typing scenarios' one long frame.
    @Test func searchFocusBench() async throws {
        guard let scr = ProcessInfo.processInfo.environment["AKLOWER_FOCUS"], let screen = Screen(rawValue: scr) else { return }
        try await SharedStateGate.run {
        UIQAEnv.setUp()
        let m = PerformModel.shared
        m.deckCount = 4
        try await PerformLayoutTests.load(4)
        let app = AppModel(route: Route(screen), snapshot: true)
        app.library.apply(try ZLRun.payload())
        ZLRun.tag(app)
        let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
        defer { h.close(); for d in 0..<4 where m.decks[d].playing { m.togglePlay(d) } }
        m.wake()
        h.pump(2.0)
        for d in 0..<4 where !m.decks[d].playing { m.togglePlay(d) }
        h.pump(1.0)
        let which = ProcessInfo.processInfo.environment["AKLOWER_FOCUS_FIELD"] ?? "shell"
        func fields(_ v: NSView) -> [NSTextField] { (v as? NSTextField).map { $0.isEditable ? [$0] : [] } ?? v.subviews.flatMap(fields) }
        let all = fields(h.window.contentView!)
        let w = h.window
        let f: NSTextField? = which == "shell" ? all.first { $0.convert($0.bounds, to: nil).minY > w.contentView!.bounds.height - 60 }
            : all.first { $0.placeholderString?.lowercased().contains("search title") == true || $0.placeholderAttributedString?.string.lowercased().contains("search title") == true }
        guard let f else { Issue.record("no field among \(all.map { String(describing: type(of: $0)) })"); return }
        let c = f.convert(CGPoint(x: f.bounds.midX, y: f.bounds.midY), to: nil)
        var n = 0
        func mouse(_ t: NSEvent.EventType) -> NSEvent {
            n += 1
            return NSEvent.mouseEvent(with: t, location: c, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: w.windowNumber,
                                      context: nil, eventNumber: n, clickCount: 1, pressure: t == .leftMouseDown ? 1 : 0)!
        }
        func key(_ ch: String, _ code: UInt16, _ t: NSEvent.EventType) -> NSEvent {
            NSEvent.keyEvent(with: t, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: w.windowNumber,
                             context: nil, characters: ch, charactersIgnoringModifiers: ch, isARepeat: false, keyCode: code)!
        }
        func cpu() -> Double { Double(clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)) / 1e6 }
        func timed(_ b: () -> Void) -> (Double, Double) { let c0 = cpu(), t0 = CACurrentMediaTime(); b(); return ((CACurrentMediaTime() - t0) * 1000, cpu() - c0) }
        var clicks: [(Double, Double)] = [], draws: [(Double, Double)] = [], keys: [(Double, Double)] = [], kdraws: [(Double, Double)] = []
        let loop = Double(ProcessInfo.processInfo.environment["AKLOWER_FOCUS_LOOP"] ?? "0") ?? 0
        let count = Int(ProcessInfo.processInfo.environment["AKLOWER_FOCUS_N"] ?? "30") ?? 30
        print("[aklower] focus bench \(scr) \(which) \(type(of: f)) pid \(getpid())"); fflush(stdout)
        if let pf = ProcessInfo.processInfo.environment["AKLOWER_PIDFILE"] { try? "\(getpid())".write(toFile: pf, atomically: true, encoding: .utf8) }
        let end = CACurrentMediaTime() + loop
        var i = 0
        KeyLoop.cheap = ProcessInfo.processInfo.environment["AKLOWER_FOCUS_FULL"] == nil
        defer { KeyLoop.cheap = true }
        let fresh = ProcessInfo.processInfo.environment["AKLOWER_FOCUS_FRESH"] != nil
        var box: FlatSearchBox?
        while i < count || CACurrentMediaTime() < end {
            i += 1
            w.makeFirstResponder(nil)
            if fresh {
                // A new field every time: the first-focus cost of a field, again and again (to sample it).
                box?.removeFromSuperview()
                let b = FlatSearchBox(prompt: "Search")
                let r = f.convert(f.bounds, to: nil)
                b.frame = CGRect(x: r.minX - 25, y: r.midY - 14, width: r.width + 40, height: 28)
                w.contentView!.addSubview(b)
                box = b
                w.displayIfNeeded()
            }
            h.pump(0.05)
            NSApp.postEvent(mouse(.leftMouseUp), atStart: false)   // the field's tracking loop takes it
            clicks.append(timed { NSApp.sendEvent(mouse(.leftMouseDown)); RunLoop.main.run(mode: .default, before: .distantPast) })
            draws.append(timed { w.displayIfNeeded(); CATransaction.flush() })
            keys.append(timed { NSApp.sendEvent(key("d", 2, .keyDown)); NSApp.sendEvent(key("d", 2, .keyUp)) })
            kdraws.append(timed { w.displayIfNeeded(); CATransaction.flush() })
            NSApp.sendEvent(key("\u{7f}", 51, .keyDown)); NSApp.sendEvent(key("\u{7f}", 51, .keyUp))
            h.pump(0.2)
        }
        func line(_ name: String, _ a: [(Double, Double)]) {
            let wv = a.map(\.0).sorted(), cv = a.map(\.1).sorted()
            print(String(format: "[aklower] %@: wall med %.2f p90 %.2f max %.2f | cpu med %.2f max %.2f ms", name, wv[wv.count / 2], wv[wv.count * 9 / 10], wv.last!, cv[cv.count / 2], cv.last!))
        }
        line("click→focus", Array(clicks.dropFirst())); line("  its frame", Array(draws.dropFirst()))
        line("key", Array(keys.dropFirst())); line("  its frame", Array(kdraws.dropFirst()))
        line("first click (cold)", Array(clicks.prefix(1))); line("first key (cold)", Array(keys.prefix(1)))
        }
    }

    /// [aklower] KeyLoop: outside a Tab key, a text field (AppKit, NSSearchField, SwiftUI's TextField) answers the
    /// key-view queries from its explicit loop only (AppKit's AutoFill check on focus doesn't walk the window); while a
    /// Tab / Shift-Tab is the event being handled, AppKit's own answer (which skips views that can't take the focus).
    static var keep: [NSWindow] = []
    @Test func keyLoopKeepsTab() async throws {
        KeyLoop.install()
        let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 240), styleMask: [.titled], backing: .buffered, defer: false)
        w.isReleasedWhenClosed = false
        w.alphaValue = 0; w.ignoresMouseEvents = true   // invisible (never over the user's screen)
        defer { Self.keep.append(w) }   // never ordered in, never closed (the test app ends when its last window goes)
        let a = NSTextField(frame: NSRect(x: 20, y: 190, width: 200, height: 22))
        let hidden = NSTextField(frame: NSRect(x: 20, y: 160, width: 200, height: 22)); hidden.isHidden = true
        let b = FlatSearchBox(prompt: "Search"); b.frame = NSRect(x: 20, y: 110, width: 200, height: 28)
        let host = NSHostingView(rootView: TextField("swiftui", text: .constant("")).frame(width: 200))
        host.frame = NSRect(x: 20, y: 60, width: 200, height: 30)
        [a, hidden, b, host].forEach { w.contentView!.addSubview($0) }
        w.layoutIfNeeded(); w.displayIfNeeded()
        func fields(_ v: NSView) -> [NSTextField] { (v as? NSTextField).map { [$0] } ?? v.subviews.flatMap(fields) }
        guard let s = fields(host).first else { Issue.record("no NSTextField behind SwiftUI's TextField"); return }
        a.nextKeyView = hidden; hidden.nextKeyView = b.field; b.field.nextKeyView = s; s.nextKeyView = a
        typealias G = @convention(c) (AnyObject, Selector) -> Unmanaged<NSView>?
        let sel = #selector(getter: NSView.nextValidKeyView)
        let appKit = unsafeBitCast(class_getMethodImplementation(NSView.self, sel), to: G.self)
        // Outside a Tab: an explicit loop is AppKit's walk along it (skips the hidden field); none: no answer (no sort).
        #expect(a.nextValidKeyView === b.field)
        #expect(b.field.nextValidKeyView === s)
        let lone = NSTextField(frame: NSRect(x: 240, y: 190, width: 100, height: 22)); w.contentView!.addSubview(lone)
        #expect(lone.nextValidKeyView == nil && lone.previousValidKeyView == nil)
        #expect(s.nextValidKeyView === a, "SwiftUI's field answers cheaply too")
        #expect(s.previousValidKeyView === b.field)
        // During a Tab key (KeyLoop.isTab: the event AppKit is handling), AppKit's own answer: cheap off is that path.
        func key(_ code: UInt16, _ ch: String, _ shift: Bool = false) -> NSEvent {
            NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: shift ? [.shift] : [], timestamp: 0, windowNumber: 0, context: nil,
                             characters: ch, charactersIgnoringModifiers: ch, isARepeat: false, keyCode: code)!
        }
        #expect(KeyLoop.isTab(key(48, "\t")))
        #expect(KeyLoop.isTab(key(48, "\u{19}", true)))
        #expect(!KeyLoop.isTab(key(2, "d")))
        #expect(!KeyLoop.isTab(nil))
        KeyLoop.cheap = false
        defer { KeyLoop.cheap = true }
        #expect(a.nextValidKeyView === b.field, "AppKit's answer skips the hidden field: \(String(describing: appKit(a, sel)?.takeUnretainedValue()))")
        #expect(a.nextValidKeyView === appKit(a, sel)?.takeUnretainedValue())
        w.makeFirstResponder(a)
        w.selectKeyView(following: a)   // what the field editor's insertTab does
        let f = (w.firstResponder as? NSText)?.delegate as? NSView ?? w.firstResponder as? NSView
        #expect(f === b.field, "Tab moved the focus to \(String(describing: f))")
        w.makeFirstResponder(nil)
    }

    @Test func paneBuildSteps() async throws {
        guard ProcessInfo.processInfo.environment["AKLOWER_ROWBENCH"] != nil else { return }
        try await SharedStateGate.run {
        UIQAEnv.setUp()
        let app = AppModel(route: Route(.library), snapshot: true)
        app.library.apply(try ZLRun.payload())
        let h = UIHost(size: UIHost.fullScreen1512) { Color.black }
        defer { h.close() }
        h.pump(0.5)
        for round in 0..<3 {
            let box = NSView(frame: NSRect(x: 900, y: 100, width: 560, height: 700))
            h.host.addSubview(box)
            var steps: [(String, Double)] = []
            func time(_ n: String, _ f: () -> Void) { let t0 = CACurrentMediaTime(); f(); steps.append((n, (CACurrentMediaTime() - t0) * 1000)) }
            var pane: PerformBrowserPaneView!
            let state = PerformBrowserState()
            time("init") { pane = PerformBrowserPaneView(model: PerformModel.shared, state: state, registerAsCurrent: false) }
            time("props") { pane.sidebarShown = false; pane.showsTitle = false; pane.app = app; pane.library = app.library; pane.playlists = app.playlists }
            time("add") { pane.frame = box.bounds; box.addSubview(pane) }
            if round > 0 {   // round 0: the pane's own passes; then Lighting's way, one step a pass
                for (k, st) in pane.buildSteps().enumerated() { time("step \(k)") { st() } }
            }
            time("layout") { box.layoutSubtreeIfNeeded() }
            time("display") { h.window.displayIfNeeded() }
            for k in 0..<6 {
                // Main-thread CPU in the pass (the pane's own deferred work: rows, search warm-up, menus).
                let c0 = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)
                h.pump(0.05)
                steps.append(("pass \(k) cpu", Double(clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID) - c0) / 1e6))
                time("layout") { box.layoutSubtreeIfNeeded() }
                time("display") { h.window.displayIfNeeded() }
            }
            print("[aklower] pane build round \(round): " + steps.map { String(format: "%@ %.1f", $0.0, $0.1) }.joined(separator: ", ")
                  + " | rows \((pane.scroll.documentView as? NSTableView)?.numberOfRows ?? -1)")
            pane.removeFromSuperview(); box.removeFromSuperview()
            h.pump(0.2)
        }
        }
    }

    @Test func fxStripBudgets() async throws {
        try await SharedStateGate.run {
        UIQAEnv.setUp()
        let m = PerformModel.shared
        m.deckCount = 4
        try await PerformLayoutTests.load(4)
        UserDefaults.standard.set(true, forKey: "perform.fx.open")
        let app = AppModel(route: Route(.perform), snapshot: true)
        app.library.apply(try UIQALibrary.payload())
        let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
        defer { h.close(); for d in 0..<4 where m.decks[d].playing { m.togglePlay(d) } }
        m.wake()
        h.pump(0.8)
        for d in 0..<4 where !m.decks[d].playing { m.togglePlay(d) }
        Self.fxSetup()
        h.pump(1.0)
        guard let strip = PerformFXStripView.current, strip.window != nil else { Issue.record("no AppKit FX strip"); return }
        #expect(h.frame("perf.fx") != nil, "FX strip anchor")

        // Probe: does writing an unrelated defaults key re-evaluate SwiftUI?
        do {
            h.pump(0.05)
            BodyProbe.on = true; BodyProbe.reset()
            let l0 = UICountingHost.layouts
            UserDefaults.standard.set(Double.random(in: 0...1), forKey: "aklower.unrelated")
            h.pump(0.05)
            print("[aklower] unrelated defaults write: bodies \(BodyProbe.total), layouts \(UICountingHost.layouts - l0)")
            BodyProbe.reset()
            let l1 = UICountingHost.layouts
            UserDefaults(suiteName: "summit.ui.fast")?.set(Double.random(in: 0...1), forKey: "aklower.unrelated")
            h.pump(0.05)
            print("[aklower] suite defaults write: bodies \(BodyProbe.total), layouts \(UICountingHost.layouts - l1)")
            BodyProbe.on = false
        }
        // Tab switch: a click on FX1 / FX2, measured to the strip being restyled.
        var tabs: [Double] = []
        var bodies = 0, layouts = 0
        for t in [1, 0, 1, 0, 1, 0, 1, 0, 1, 0] {
            h.pump(0.05)
            BodyProbe.on = true; BodyProbe.reset()
            let l0 = UICountingHost.layouts, r0 = strip.refreshes
            let t0 = CACurrentMediaTime()
            strip.clickTab(t)
            strip.displayIfNeeded()
            tabs.append((CACurrentMediaTime() - t0) * 1000)
            #expect(strip.refreshes == r0 + 1, "tab switch refreshed the strip \(strip.refreshes - r0)×")
            h.pump(0.03)
            bodies += BodyProbe.total; layouts += UICountingHost.layouts - l0
            if BodyProbe.total > 0, bodies == BodyProbe.total { print("[aklower] tab bodies:\n\(BodyProbe.report(limit: 12))") }
            BodyProbe.on = false
        }
        print("[aklower] FX tab switch: \(Self.fmt(tabs)); SwiftUI bodies \(bodies), window layouts \(layouts)")
        #expect((tabs.max() ?? 0) < 16 * Self.slack, "FX tab switch \(Self.fmt(tabs))")
        #expect(bodies == 0, "tab switches evaluated SwiftUI bodies: \(BodyProbe.report())")
        #expect(layouts == 0, "tab switches laid out the window \(layouts)×")

        // ON toggle + an effect pick: strip-only.
        BodyProbe.on = true; BodyProbe.reset()
        let l0 = UICountingHost.layouts
        var acts: [Double] = []
        for k in ["delay", "echo", "flanger", "echo"] {
            let t0 = CACurrentMediaTime()
            PerformFXModel.shared.toggle(1); PerformFXModel.shared.select(0, k)
            h.pump(0.02)
            acts.append((CACurrentMediaTime() - t0) * 1000)
        }
        let actBodies = BodyProbe.total
        BodyProbe.on = false
        print("[aklower] FX ON + pick (incl. 20 ms pump): \(Self.fmt(acts)); bodies \(actBodies), layouts \(UICountingHost.layouts - l0)")
        #expect(actBodies == 0, "FX actions evaluated SwiftUI bodies: \(BodyProbe.report())")
        #expect(UICountingHost.layouts - l0 == 0, "FX actions laid out the window")

        // Pull-downs: click → menu on screen.
        let menus = Self.menuKeys(strip)
        #expect(menus.count >= 3, "type + colour pull-downs found: \(menus.count)")
        var opens: [Double] = []
        var items: [Int] = []
        RailPullDownKey.onOpen = { menu in
            items.append(menu.items.count)
            RunLoop.main.perform(inModes: [.eventTracking, .default, .common]) { menu.cancelTrackingWithoutAnimation() }
        }
        defer { RailPullDownKey.onOpen = nil }
        for k in menus where !k.isHidden && k.enabled {
            for _ in 0..<3 { k.open(); opens.append(RailPullDownKey.lastOpenMs); h.pump(0.02) }
        }
        print("[aklower] FX pull-down open: \(Self.fmt(opens)); items \(items)")
        #expect(!opens.isEmpty && (opens.max() ?? 0) < 50 * Self.slack, "pull-down open \(Self.fmt(opens))")
        #expect(items.contains(PerformFXS.kinds.count), "type menu has every effect")

        // [aklower] Browser header: a tempo + EQ sweep on every deck re-lays out nothing (0 header layouts, 0 window
        // layouts); typing in the AppKit search field costs < 8 ms per key (field → query; the rows follow after
        // the 120 ms debounce, computed off the main thread).
        guard let pane = PerformBrowserPaneView.onScreen, pane.window != nil else { Issue.record("no AppKit browser pane"); return }
        h.pump(0.3)
        // LOAD column follows the deck count (4 → 2 → 4) with no full reload; the D button stays inside it.
        if let t = pane.scroll.documentView as? NSTableView, let lc = t.tableColumn(withIdentifier: .init("load")) {
            for n in [4, 2, 4] {
                m.deckCount = n
                h.pump(0.4)
                let tc = t.tableColumn(withIdentifier: .init("title"))!
                let loadX = t.rect(ofColumn: t.column(withIdentifier: lc.identifier))
                let titleX = t.rect(ofColumn: t.column(withIdentifier: tc.identifier))
                print("[aklower] \(n) decks: LOAD \(lc.width) (want \(PerformLoadButtonsCell.width(n))), title starts \(titleX.minX), load ends \(loadX.maxX)")
                #expect(abs(lc.width - PerformLoadButtonsCell.width(n)) < 0.5, "\(n) decks: LOAD column \(lc.width)")
                #expect(titleX.minX >= loadX.maxX - 0.5, "\(n) decks: Title overlaps LOAD")
                // Title takes the flexible width (at least Artist's share), the columns fill the table exactly.
                if let ac = t.tableColumn(withIdentifier: .init("artist")), !ac.isHidden {
                    print("[aklower] \(n) decks: TITLE \(tc.width) ARTIST \(ac.width)")
                    #expect(tc.width >= ac.width, "\(n) decks: TITLE \(tc.width) pt < ARTIST \(ac.width) pt")
                }
                let filled = t.tableColumns.filter { !$0.isHidden }.reduce(0) { $0 + $1.width }
                #expect(abs(filled - pane.scroll.contentView.bounds.width) < 1.5, "columns \(filled) pt vs table \(pane.scroll.contentView.bounds.width) pt")
            }
        }
        // The deck switches above leave the hidden Lighting screen one update for a quiet moment (`Prewarm.idleLater`, 0.8 s
        // on): let it run now, so that only what the sweep itself causes is counted.
        h.pump(1.0)
        let quiet = CACurrentMediaTime() + 8
        while Prewarm.enabled, Prewarm.pending > 0, CACurrentMediaTime() < quiet { h.pump(0.05) }
        #expect(!Prewarm.enabled || Prewarm.pending == 0, "the idle queue drains")
        let hl0 = pane.headerLayouts, wl0 = UICountingHost.layouts
        SummitLayoutTraceInstall(); SummitLayoutTraceReset()
        BodyProbe.on = true; BodyProbe.reset()
        for i in 0..<120 {
            let v = sin(Double(i) / 10)
            for d in 0..<4 { m.setPitch(d, v * 0.5); m.setEQ(d, .low, (v + 1) / 2) }
            h.pump(0.008)
        }
        let sweepBodies = BodyProbe.total
        BodyProbe.on = false
        print("[aklower] tempo/EQ sweep: header layouts \(pane.headerLayouts - hl0), window layouts \(UICountingHost.layouts - wl0), bodies \(sweepBodies)")
        #expect(pane.headerLayouts - hl0 == 0, "the sweep re-laid out the browser header")
        if UICountingHost.layouts > wl0 {   // who asked for it
            for (k, v) in SummitLayoutTraceStacks() { print("[aklower] layout asked by \(k)\n\(v)") }
        }
        #expect(UICountingHost.layouts - wl0 == 0, "the sweep laid out the window")
        for d in 0..<4 { m.setPitch(d, 0); m.setEQ(d, .low, 0.5) }
        h.pump(0.2)
        h.pump(0.5)   // the pane's idle warm-up (field editor + font) has run
        let f0 = CACurrentMediaTime()
        h.window.makeFirstResponder(pane.search.field)
        print(String(format: "[aklower] search focus: %.2f ms", (CACurrentMediaTime() - f0) * 1000))
        h.pump(0.1)
        var keys: [Double] = []
        let wl1 = UICountingHost.layouts
        BodyProbe.on = true; BodyProbe.reset()
        for ch in "deep house" {
            let ed = pane.search.field.currentEditor() as? NSTextView
            let t0 = CACurrentMediaTime()
            ed?.insertText(String(ch), replacementRange: NSRange(location: NSNotFound, length: 0))
            let t1 = CACurrentMediaTime()
            pane.displayIfNeeded()
            if keys.isEmpty { print(String(format: "[aklower] first key: insert %.2f ms, display %.2f ms", (t1 - t0) * 1000, (CACurrentMediaTime() - t1) * 1000)) }
            keys.append((CACurrentMediaTime() - t0) * 1000)
            let lk = UICountingHost.layouts
            h.pump(0.03)
            _ = lk
        }
        print("[aklower] typing bodies:\n\(BodyProbe.report(limit: 12))")
        BodyProbe.on = false
        h.pump(0.4)
        print("[aklower] search typing per key: \(Self.fmt(keys)) \(keys.map { String(format: "%.1f", $0) }); window layouts \(UICountingHost.layouts - wl1); query '\(PerformBrowserPaneView.onScreen?.state.appliedQuery ?? "")'")
        #expect(pane.state.appliedQuery == "deep house", "the query reached the rows")
        #expect((keys.max() ?? 0) < 8 * Self.slack, "typing per key \(Self.fmt(keys))")
        #expect(UICountingHost.layouts - wl1 <= 3 * keys.count, "typing laid out the window more than AppKit's text field does")
        pane.state.setQuery(""); h.window.makeFirstResponder(nil); h.pump(0.3)
        }
    }

    /// `AKLOWER_SHOTS`: the right-clicked row's ring, AppKit's own vs ours (row 2 of the browser).
    @Test func contextRingShots() async throws {
        guard let dir = ProcessInfo.processInfo.environment["AKLOWER_SHOTS"] else { return }
        try await SharedStateGate.run {
        UIQAEnv.setUp()
        SummitFonts.register()
        let m = PerformModel.shared
        m.deckCount = 2
        try await PerformLayoutTests.load(2)
        let app = AppModel(route: Route(.perform), snapshot: true)
        app.library.apply(try UIQALibrary.payload())
        let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
        ContextRing.asView = true
        defer { h.close(); PerformBrowserNSTable.nativeRing = false; ContextRing.hide(); ContextRing.asView = false }
        h.pump(1.0)
        guard let pane = PerformBrowserPaneView.onScreen, let t = pane.scroll.documentView as? PerformBrowserNSTable else { Issue.record("no pane"); return }
        let rr = t.convert(t.rect(ofRow: 2), to: nil)
        let p = NSPoint(x: rr.minX + 300, y: rr.midY)
        for native in [false, true] {
            PerformBrowserNSTable.nativeRing = native
            let e = NSEvent.mouseEvent(with: .rightMouseDown, location: p, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                       windowNumber: h.window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
            _ = t.menu(for: e)
            h.pump(0.1)
            h.savePNG("\(dir)/ring-\(native ? "appkit" : "ours").png")
            ContextRing.hide()
            h.pump(0.1)
        }
        // The layer the app uses vs the view the shots use: same pixels (render the scroll view's layer tree).
        PerformBrowserNSTable.nativeRing = false
        @MainActor func render() -> NSBitmapImageRep? {
            guard let l = pane.scroll.layer else { return nil }
            let r = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(l.bounds.width * 2), pixelsHigh: Int(l.bounds.height * 2), bitsPerSample: 8,
                                     samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
            let ctx = NSGraphicsContext(bitmapImageRep: r)!.cgContext
            ctx.scaleBy(x: 2, y: 2)
            if !(pane.scroll.isFlipped) { } else { ctx.translateBy(x: 0, y: l.bounds.height); ctx.scaleBy(x: 1, y: -1) }
            l.render(in: ctx)
            return r
        }
        for v in [true, false] {
            ContextRing.asView = v
            for tv in [t as NSTableView, pane.sidebar.table as NSTableView] {
                var ms: [Double] = []
                for _ in 0..<5 {
                    let l0 = UICountingHost.layouts
                    let t0 = CACurrentMediaTime()
                    ContextRing.show(tv, row: 1, menu: nil)
                    h.window.displayIfNeeded()
                    ms.append((CACurrentMediaTime() - t0) * 1000)
                    ContextRing.hide(); h.window.displayIfNeeded(); h.pump(0.05)
                    if UICountingHost.layouts > l0 { print("[aklower] ring window layouts \(UICountingHost.layouts - l0)") }
                }
                print("[aklower] ring \(v ? "view" : "layer") on \(type(of: tv)): \(Self.fmt(ms))")
            }
        }
        do {
            let st = pane.sidebar.table
            let rr2 = st.convert(st.rect(ofRow: 1), to: nil)
            let p2 = NSPoint(x: rr2.minX + 40, y: rr2.midY)
            let e = NSEvent.mouseEvent(with: .rightMouseDown, location: p2, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                       windowNumber: h.window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
            var v = h.window.contentView?.hitTest(p2)
            while let x = v {
                let t0 = CACurrentMediaTime()
                let m = x.menu(for: e)
                print(String(format: "[aklower] menu(for:) %@ %.2f ms → %@", "\(type(of: x))", (CACurrentMediaTime() - t0) * 1000, m.map { "\($0.items.count) items" } ?? "nil"))
                if m != nil { m!.delegate?.menuNeedsUpdate?(m!); break }
                v = x.superview
            }
            ContextRing.hide()
        }
        // The layer the app shows, composited onto the window image at its place, vs AppKit's own ring.
        do {
            ContextRing.asView = false
            let e = NSEvent.mouseEvent(with: .rightMouseDown, location: p, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                       windowNumber: h.window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
            _ = t.menu(for: e); h.pump(0.1)
            let host = h.host as NSView
            if let l = ContextRing.shownLayer, let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds) {
                host.cacheDisplay(in: host.bounds, to: rep)
                let sv = pane.scroll as NSView
                let inScroll = sv.isFlipped ? l.frame : CGRect(x: l.frame.minX, y: sv.bounds.height - l.frame.maxY, width: l.frame.width, height: l.frame.height)
                let hr = host.convert(inScroll, from: sv)
                let ctx = NSGraphicsContext(bitmapImageRep: rep)!
                NSGraphicsContext.saveGraphicsState(); NSGraphicsContext.current = ctx
                let cg = ctx.cgContext
                let sx = CGFloat(rep.pixelsWide) / host.bounds.width
                cg.saveGState()
                // The bitmap context is unflipped, in pixels.
                cg.scaleBy(x: sx, y: sx)
                cg.translateBy(x: hr.minX, y: host.isFlipped ? host.bounds.height - hr.maxY : hr.minY)
                l.render(in: cg)
                cg.restoreGState()
                NSGraphicsContext.restoreGraphicsState()
                try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: "\(dir)/ring-layer.png"))
                if let a = NSBitmapImageRep(data: (try? Data(contentsOf: URL(fileURLWithPath: "\(dir)/ring-appkit.png"))) ?? Data()),
                   a.pixelsWide == rep.pixelsWide, a.pixelsHigh == rep.pixelsHigh {
                    var n = 0
                    let tr = host.convert(t.convert(t.rect(ofRow: 2).insetBy(dx: 0, dy: -6), to: nil), from: nil)
                    let py0 = Int((host.isFlipped ? tr.minY : host.bounds.height - tr.maxY) * sx), py1 = py0 + Int(tr.height * sx)
                    for y in max(0, py0)..<min(rep.pixelsHigh, py1) { for x in Int(tr.minX * sx)..<min(rep.pixelsWide, Int(tr.maxX * sx)) {
                        let c1 = a.colorAt(x: x, y: y)!, c2 = rep.colorAt(x: x, y: y)!
                        if abs(c1.redComponent - c2.redComponent) + abs(c1.greenComponent - c2.greenComponent) + abs(c1.blueComponent - c2.blueComponent) > 0.1 { n += 1 }
                    } }
                    print("[aklower] ring layer vs AppKit: \(n) differing pixels in the row ± 6 pt (\(Int(tr.width * sx))×\(py1 - py0) px)")
                }
            }
            ContextRing.hide(); h.pump(0.1)
        }
        var reps: [NSBitmapImageRep] = []
        for v in [true, false] {
            ContextRing.asView = v
            let e = NSEvent.mouseEvent(with: .rightMouseDown, location: p, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                       windowNumber: h.window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
            _ = t.menu(for: e); h.pump(0.1)
            if let r = render() { reps.append(r); try? r.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: "\(dir)/ring-layer-\(v ? "view" : "layer").png")) }
            ContextRing.hide(); h.pump(0.1)
        }
        }
    }

    static func menuKeys(_ v: NSView) -> [RailPullDownKey] {
        var out: [RailPullDownKey] = []
        if let k = v as? RailPullDownKey { out.append(k) }
        for s in v.subviews { out += menuKeys(s) }
        return out
    }

    static func crop(_ h: UIHost, fromY y: CGFloat, to path: String) {
        guard let rep = h.host.bitmapImageRepForCachingDisplay(in: h.host.bounds) else { return }
        h.host.cacheDisplay(in: h.host.bounds, to: rep)
        guard let img = rep.cgImage else { return }
        let scale = CGFloat(img.height) / h.host.bounds.height
        let r = CGRect(x: 0, y: y * scale, width: CGFloat(img.width), height: CGFloat(img.height) - y * scale)
        guard let c = img.cropping(to: r) else { return }
        try? NSBitmapImageRep(cgImage: c).representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: path))
    }

    /// [aklower] The browser with tags (every 3rd track) and the Tags column on: AKLOWER_SHOTS=<dir>/tags-*.png.
    @Test func tagsShots() async throws {
        guard let dir = ProcessInfo.processInfo.environment["AKLOWER_SHOTS"] else { return }
        try await SharedStateGate.run {
        try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        UIQAEnv.setUp()
        SummitFonts.register()
        let m = PerformModel.shared
        m.deckCount = 2
        try await PerformLayoutTests.load(2)
        let tagsWere = BrowseModel.shared.showTags
        BrowseModel.shared.showTags = true
        defer { BrowseModel.shared.showTags = tagsWere }
        let app = AppModel(route: Route(.perform), snapshot: true)
        app.library.apply(try ZLRun.payload())
        ZLRun.tag(app)
        let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
        defer { h.close() }
        m.wake()
        h.pump(1.5)
        h.savePNG("\(dir)/tags-1512x982.png")
        if let pane = PerformBrowserPaneView.onScreen, let t = pane.scroll.documentView as? NSTableView {
            let tc = t.tableColumn(withIdentifier: .init("tags"))
            print("[aklower] tags column hidden \(tc?.isHidden ?? true) width \(tc?.width ?? 0)")
        }
        }
    }

    @Test func lowerShots() async throws {
        guard let dir = ProcessInfo.processInfo.environment["AKLOWER_SHOTS"] else { return }
        try await SharedStateGate.run {
        try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        UIQAEnv.setUp()
        SummitFonts.register()   // the app's own fonts (UIQA hosts otherwise draw with the system font)
        let m = PerformModel.shared
        try await PerformLayoutTests.load(4)
        defer { PerformFXStrip.legacy = false; PerformSidebar.legacy = false; m.deckCount = 2 }
        for decks in [2, 4] {
            m.deckCount = decks
            Self.fxSetup()
            for size in [CGSize(width: 1512, height: 982), CGSize(width: 1512, height: 945)] {
                for legacy in [true, false] {
                    PerformFXStrip.legacy = legacy; PerformSidebar.legacy = legacy
                    let app = AppModel(route: Route(.perform), snapshot: true)
                    app.library.apply(try UIQALibrary.payload())
                    let h = UIHost(size: size) { RootView().environment(app) }
                    m.wake()
                    h.pump(1.2)
                    let name = "perform-\(Int(size.width))x\(Int(size.height))-\(decks)decks-\(legacy ? "before" : "after")"
                    h.savePNG("\(dir)/\(name).png")
                    if let p = PerformBrowserPaneView.onScreen, !legacy {
                        let f = p.footLeft.attributedStringValue
                        print("[aklower] footer \(p.footer.frame) left \(p.footLeft.frame) '\(f.string)' font \(String(describing: f.length > 0 ? f.attribute(.font, at: 0, effectiveRange: nil) : nil)) hint hidden \(p.footHint.isHidden) \(p.footHint.frame)")
                    }
                    let y = (h.frame("perfrow.decks.\(decks == 4 ? 1 : 0)")?.maxY ?? size.height * 0.55)
                    Self.crop(h, fromY: y, to: "\(dir)/\(name)-lower.png")
                    h.close()
                }
            }
        }
        }
    }
}
}

