import AppKit
import PerformEngine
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
        guard let pane = PerformBrowserPaneView.current, pane.window != nil else { Issue.record("no AppKit browser pane"); return }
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
            }
        }
        let hl0 = pane.headerLayouts, wl0 = UICountingHost.layouts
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
        print("[aklower] search typing per key: \(Self.fmt(keys)) \(keys.map { String(format: "%.1f", $0) }); window layouts \(UICountingHost.layouts - wl1); query '\(PerformBrowserPaneView.current?.state.appliedQuery ?? "")'")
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
        guard let pane = PerformBrowserPaneView.current, let t = pane.scroll.documentView as? PerformBrowserNSTable else { Issue.record("no pane"); return }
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
                    if let p = PerformBrowserPaneView.current, !legacy {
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

