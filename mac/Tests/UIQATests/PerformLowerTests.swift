import AppKit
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
        RailMenuKey.onOpen = { menu in
            items.append(menu.items.count)
            RunLoop.main.perform(inModes: [.eventTracking, .default, .common]) { menu.cancelTrackingWithoutAnimation() }
        }
        defer { RailMenuKey.onOpen = nil }
        for k in menus where !k.isHidden && k.enabled {
            for _ in 0..<3 { k.open(); opens.append(RailMenuKey.lastOpenMs); h.pump(0.02) }
        }
        print("[aklower] FX pull-down open: \(Self.fmt(opens)); items \(items)")
        #expect(!opens.isEmpty && (opens.max() ?? 0) < 50 * Self.slack, "pull-down open \(Self.fmt(opens))")
        #expect(items.contains(PerformFXS.kinds.count), "type menu has every effect")
        }
    }

    static func menuKeys(_ v: NSView) -> [RailMenuKey] {
        var out: [RailMenuKey] = []
        if let k = v as? RailMenuKey { out.append(k) }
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

