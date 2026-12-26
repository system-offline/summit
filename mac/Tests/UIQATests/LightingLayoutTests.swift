import AppKit
import SwiftUI
import SummitUI
import Testing
@testable import Summit

/// [uifix] Lighting screen layout: dragging the right panel's divider (Tracks / Light shows / Pixel bars) resizes the
/// stage column and the panel only. The deck strip above (deck A–D headers, crossfader) never moves, nothing overlaps,
/// nothing leaves the window. Run at every full-screen size Summit is used at.
extension UIQA {
@MainActor @Suite(.serialized) struct LightingLayoutTests {
    @Test(arguments: UIHost.fullScreenSizes, [2, 4])
    func sidebarDragNeverMovesTheDecks(_ size: CGSize, _ decks: Int) async throws {
        try await SharedStateGate.run {
        UIQAEnv.setUp()
        let defaults = UserDefaults.standard
        let saved = defaults.object(forKey: "light.panelWidth")
        defer { if let saved { defaults.set(saved, forKey: "light.panelWidth") } else { defaults.removeObject(forKey: "light.panelWidth") } }
        PerformModel.shared.deckCount = decks
        defaults.set(420.0, forKey: "light.panelWidth")
        let app = AppModel(route: Route(.lighting), snapshot: true)
        app.library.apply(try UIQALibrary.payload())
        let h = UIHost(size: size) { RootView().environment(app) }
        defer { h.close(); PerformModel.shared.deckCount = 2 }
        h.pump(0.8)
        #expect(h.actualSize == size, "the harness must honour the requested size exactly")
        let ids = (0..<decks).map { "light.deck.\($0)" } + ["light.xf", "light.deckRow"]
        let base = Dictionary(uniqueKeysWithValues: ids.compactMap { id in h.frame(id).map { (id, $0) } })
        #expect(base.count == ids.count, "deck strip anchors missing: \(Set(ids).subtracting(base.keys))")
        let bounds = CGRect(origin: .zero, size: size)
        // The panel from its minimum to its maximum (60 % of the screen), and a few values beyond both ends.
        let maxW = Double(size.width) * 0.6
        for w in stride(from: 200.0, through: maxW + 200, by: 60) {
            defaults.set(w, forKey: "light.panelWidth")
            h.pump(0.12)
            await Task.yield()   // let other suites' main-actor work run between steps (pump blocks the main queue)
            for id in ids {
                guard let f = h.frame(id), let b = base[id] else { continue }
                #expect(abs(f.minX - b.minX) < 0.5 && abs(f.width - b.width) < 0.5 && abs(f.minY - b.minY) < 0.5,
                        "\(id) moved when the panel became \(Int(w)) pt wide at \(Int(size.width))×\(Int(size.height)): \(b) → \(f)")
            }
            let row = Dictionary(uniqueKeysWithValues: ids.dropLast().compactMap { id in h.frame(id).map { (id, $0) } })
            #expect(UIGeometry.overlaps(row).isEmpty, "deck strip overlaps at panel \(Int(w)): \(UIGeometry.overlaps(row))")
            let cols = ["light.stageColumn", "light.panel", "light.deckRow"]
            let colFrames = Dictionary(uniqueKeysWithValues: cols.compactMap { id in h.frame(id).map { (id, $0) } })
            #expect(UIGeometry.outside(colFrames, bounds: bounds).isEmpty,
                    "off screen at panel \(Int(w)), \(Int(size.width))×\(Int(size.height)): \(UIGeometry.outside(colFrames, bounds: bounds)) \(colFrames)")
            if let s = colFrames["light.stageColumn"], let p = colFrames["light.panel"] {
                #expect(s.maxX <= p.minX + 1, "stage column runs under the panel at \(Int(w)): \(s) / \(p)")
                #expect(s.width >= 300, "stage squashed to \(s.width) pt at panel \(Int(w))")
            }
        }
            }
    }

    /// [fixlight] QA lighting.md 1–3: the toolbar is one row of fixed height, and the toolbar, deck strip and crossfader
    /// stay exactly where they are when only the deck count (2 / 4), the lighting level (Off / High / Low / Off with the
    /// engine running) or the right panel's width changes. Master / Follow / the deck chips
    /// don't slide sideways between 2 and 4 decks or Off and On. Nothing in the toolbar overlaps or leaves the window,
    /// and the crossfader keeps a right margin.
    @Test(arguments: UIHost.fullScreenSizes)
    func toolbarAndDeckStripStayPut(_ size: CGSize) async throws {
        if let only = ProcessInfo.processInfo.environment["SUMMIT_UIQA_SIZE"], Int(only) != Int(size.width) { return }
        try await SharedStateGate.run {
        UIQAEnv.setUp()
        let defaults = UserDefaults.standard
        let saved = defaults.object(forKey: "light.panelWidth")
        defer {
            if let saved { defaults.set(saved, forKey: "light.panelWidth") } else { defaults.removeObject(forKey: "light.panelWidth") }
            LightEnergy.shared.set(.off)
            PerformModel.shared.deckCount = 2
        }
        LightEnergy.shared.set(.off)
        PerformModel.shared.deckCount = 2
        defaults.set(420.0, forKey: "light.panelWidth")
        let app = AppModel(route: Route(.lighting), snapshot: true)
        app.library.apply(try UIQALibrary.payload())
        let h = UIHost(size: size) { RootView().environment(app) }
        defer { h.close() }
        h.pump(0.8)
        let at = "\(Int(size.width))×\(Int(size.height))"
        let bounds = CGRect(origin: .zero, size: size)
        func near(_ a: CGFloat, _ b: CGFloat) -> Bool { abs(a - b) < 0.5 }
        var toolbar: CGRect?
        var toolbarY: (CGFloat, CGFloat)?          // minY, height: every state
        var row: [Int: CGRect] = [:]               // deck strip, per deck count (4 decks is taller)
        var xf: [Int: CGRect] = [:]                // crossfader, per deck count
        var xfX: (CGFloat, CGFloat)?               // crossfader right edge + width: every deck count
        var items: [String: CGFloat] = [:]        // toolbar items' x
        var stageY: CGFloat?
        let maxW = LightScreen.panelMax(Double(size.width) - 200)
        for decks in [2, 4] {
            PerformModel.shared.deckCount = decks
            for level in [LightEnergy.Level.off, .high, .low, .off] {
                LightEnergy.shared.set(level)
                for w in [420.0, 280.0, maxW] {
                    defaults.set(w, forKey: "light.panelWidth")
                    h.pump(0.15)
                    await Task.yield()
                    let tag = "\(at) \(decks) decks \(level.rawValue) panel \(Int(w))"
                    guard let tb = h.frame("light.toolbar"), let r = h.frame("light.deckRow"), let x = h.frame("light.xf"),
                          let st = h.frame("light.stageColumn") else {
                        Issue.record("\(tag): anchors missing \(UIAnchors.frames.keys.filter { $0.hasPrefix("light.") }.sorted())"); continue
                    }
                    // One row, never wrapping: same y and height in every state.
                    #expect(tb.height < 90, "\(tag): toolbar wrapped to \(tb.height) pt")
                    if let (y, ht) = toolbarY {
                        #expect(near(tb.minY, y) && near(tb.height, ht), "\(tag): toolbar moved/resized: y \(y)→\(tb.minY), h \(ht)→\(tb.height)")
                    } else { toolbarY = (tb.minY, tb.height) }
                    // (x is measured from the window's right edge: other `swift test` processes share this process's
                    // defaults domain and may resize or collapse the sidebar under us, which moves left edges.)
                    if let t = toolbar { #expect(near(t.maxX, tb.maxX), "\(tag): toolbar \(t) → \(tb)") } else { toolbar = tb }
                    // Deck strip: same origin in every state; same height for the same deck count.
                    if let b = row[decks] {
                        #expect(near(b.minY, r.minY) && near(b.height, r.height) && near(b.maxX, r.maxX), "\(tag): deck strip \(b) → \(r)")
                    } else { row[decks] = r }
                    if let s = stageY { if decks == 2 { #expect(near(s, st.minY), "\(tag): stage column y \(s) → \(st.minY)") } } else { stageY = st.minY }
                    // Crossfader: identical frame for the deck count, same right edge and width for any deck count.
                    if let b = xf[decks] { #expect(near(b.minX, x.minX) && near(b.minY, x.minY) && near(b.width, x.width) && near(b.height, x.height),
                                                   "\(tag): crossfader \(b) → \(x)") } else { xf[decks] = x }
                    if let (mx, wd) = xfX { #expect(near(mx, x.maxX) && near(wd, x.width), "\(tag): crossfader x \(mx)/\(wd) → \(x.maxX)/\(x.width)") } else { xfX = (x.maxX, x.width) }
                    #expect(x.maxX <= size.width - 12, "\(tag): crossfader ends \(size.width - x.maxX) pt from the window edge")
                    // Every deck inside the strip (QA 1: deck C/D controls cut off).
                    let deckFrames = h.frames(prefix: "light.deck.").filter { $0.key.count == 12 }
                    #expect(UIGeometry.outside(deckFrames, bounds: r).isEmpty, "\(tag): decks outside the deck strip \(r): \(deckFrames)")
                    // Toolbar items: inside the toolbar, not overlapping, not sliding sideways.
                    let tbItems = h.frames(prefix: "light.tb.")
                    #expect(UIGeometry.outside(tbItems, bounds: tb).isEmpty, "\(tag): toolbar items outside the toolbar: \(UIGeometry.outside(tbItems, bounds: tb)) \(tbItems) in \(tb)")
                    #expect(UIGeometry.overlaps(tbItems).isEmpty, "\(tag): toolbar items overlap: \(UIGeometry.overlaps(tbItems))")
                    #expect(UIGeometry.outside(["toolbar": tb, "row": r, "xf": x], bounds: bounds).isEmpty, "\(tag): off screen")
                    for id in ["light.tb.master", "light.tb.follow", "light.tb.chips"] {
                        guard let f = h.frame(id) else { Issue.record("\(tag): \(id) missing"); continue }
                        let dx = tb.maxX - f.minX
                        if let b = items[id] { #expect(near(b, dx), "\(tag): \(id) slid: \(b) → \(dx) pt from the toolbar's right end") }
                        else { items[id] = dx }
                    }
                }
            }
        }
            }
    }
}
}

/// [fixlight] The rest of the Lighting QA round (mac/QA/lighting.md) at every full-screen size.
extension UIQA {
@MainActor @Suite(.serialized) struct LightingPanelTests {
    /// QA 6: the Perception test is folded to one line under the Light shows list (it used to take the bottom of
    /// the panel and slice the list); the list keeps most of the panel, nothing overlaps.
    @Test(arguments: UIHost.fullScreenSizes)
    func perceptionTestDoesNotSqueezeTheShowsList(_ size: CGSize) async throws {
        try await SharedStateGate.run {
        UIQAEnv.setUp()
        let d = UserDefaults.standard
        let keep = ["light.filter", "light.perception.open", "light.panelWidth"].map { ($0, d.object(forKey: $0)) }
        defer { for (k, v) in keep { if let v { d.set(v, forKey: k) } else { d.removeObject(forKey: k) } }; LightModel.shared.snapshotSide = nil }
        d.set("all", forKey: "light.filter")
        d.removeObject(forKey: "light.perception.open")
        d.set(420.0, forKey: "light.panelWidth")
        LightModel.shared.snapshotSide = "shows"
        let app = AppModel(route: Route(.lighting), snapshot: true)
        app.library.apply(try UIQALibrary.payload())
        let h = UIHost(size: size) { RootView().environment(app) }
        defer { h.close() }
        h.pump(0.8)
        let at = "\(Int(size.width))×\(Int(size.height))"
        guard let list = h.frame("light.shows.list"), let pt = h.frame("light.perception"), let panel = h.frame("light.panel") else {
            Issue.record("\(at): anchors missing \(UIAnchors.frames.keys.filter { $0.hasPrefix("light.") }.sorted())"); return
        }
        #expect(pt.height <= 40, "\(at): perception test takes \(pt.height) pt while folded")
        #expect(list.maxY <= pt.minY + 0.5, "\(at): list \(list) runs under the perception test \(pt)")
        #expect(list.height >= panel.height * 0.55, "\(at): the shows list gets \(list.height) of \(panel.height) pt")
        #expect(UIGeometry.outside(["pt": pt, "list": list], bounds: panel).isEmpty, "\(at): outside the panel")
            }
    }

    /// QA 10: Lighting › Videos has no pads, deck chips, Hold or "Without a show" (they act on nothing there).
    @Test func videosViewHasNoLightingControls() async throws {
        try await SharedStateGate.run {
        UIQAEnv.setUp()
        let d = UserDefaults.standard
        let keep = d.object(forKey: "light.view")
        defer { if let keep { d.set(keep, forKey: "light.view") } else { d.removeObject(forKey: "light.view") } }
        d.set("videos", forKey: "light.view")
        let app = AppModel(route: Route(.lighting), snapshot: true)
        app.library.apply(try UIQALibrary.payload())
        let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
        defer { h.close() }
        h.pump(0.8)
        #expect(h.frames(prefix: "light.tb.").isEmpty, "Videos shows lighting controls: \(h.frames(prefix: "light.tb.").keys.sorted())")
        #expect((h.frame("light.toolbar")?.height ?? 999) < 50)
            }
    }

    /// QA 14: the Controllers tabs start at the content's left padding, not ~85 pt in.
    @Test(arguments: UIHost.fullScreenSizes)
    func controllerTabsAlignLeft(_ size: CGSize) async throws {
        try await SharedStateGate.run {
        UIQAEnv.setUp()
        let app = AppModel(route: Route(.controllers), snapshot: true)
        app.library.apply(try UIQALibrary.payload())
        let h = UIHost(size: size) { RootView().environment(app) }
        h.pump(0.6)
        if let tabs = h.frame("ctl.tabs"), let screen = h.frame("ctl.screen") {
            #expect(abs(tabs.minX - screen.minX - Tokens.s4) < 1, "\(Int(size.width)): tabs at \(tabs.minX - screen.minX) pt from the edge")
        } else { Issue.record("controllers anchors missing") }
        h.close()
            }
    }

    /// QA 1 (windowed, lower priority): in a short 1100×700 window every deck sits whole inside the deck strip.
    @Test(arguments: [2, 4])
    func shortWindowDecksAreWhole(_ decks: Int) async throws {
        try await SharedStateGate.run {
        UIQAEnv.setUp()
        PerformModel.shared.deckCount = decks
        defer { PerformModel.shared.deckCount = 2 }
        let app = AppModel(route: Route(.lighting), snapshot: true)
        app.library.apply(try UIQALibrary.payload())
        let h = UIHost(size: CGSize(width: 1100, height: 700)) { RootView().environment(app) }
        defer { h.close() }
        h.pump(0.8)
        guard let row = h.frame("light.deckRow") else { Issue.record("no deck strip"); return }
        let deckFrames = h.frames(prefix: "light.deck.").filter { $0.key.count == 12 }
        #expect(deckFrames.count == decks)
        #expect(UIGeometry.outside(deckFrames, bounds: row).isEmpty, "\(decks) decks: outside the strip \(row): \(deckFrames)")
            }
    }
}
}

/// [fixlight] Screenshots at exact full-screen sizes (the snapshot tool's windows are clamped to the display):
/// `SUMMIT_UIQA_SHOTS=<dir> scripts/uiqa.sh --filter LightingShots` writes one PNG per state. Off otherwise.
extension UIHost {
    func png(_ url: URL) {
        guard let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds) else { return }
        host.cacheDisplay(in: host.bounds, to: rep)
        try? rep.representation(using: .png, properties: [:])?.write(to: url)
    }
}

extension UIQA {
@MainActor @Suite(.serialized, .enabled(if: ProcessInfo.processInfo.environment["SUMMIT_UIQA_SHOTS"] != nil))
struct LightingShots {
    @Test func shots() async throws {
        try await SharedStateGate.run {
        UIQAEnv.setUp()
        SummitFonts.register()   // [aklight2] the app's fonts (UIQA runs on fallbacks otherwise)
        let dir = URL(fileURLWithPath: ProcessInfo.processInfo.environment["SUMMIT_UIQA_SHOTS"]!)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let prefix = ProcessInfo.processInfo.environment["SUMMIT_UIQA_SHOTS_PREFIX"] ?? ""
        let defaults = UserDefaults.standard
        defaults.set(Double(ProcessInfo.processInfo.environment["SUMMIT_UIQA_SHOTS_PANEL"] ?? "") ?? 420.0, forKey: "light.panelWidth")
        let sizes = ProcessInfo.processInfo.environment["SUMMIT_UIQA_SHOTS_SIZE"].map { s in
            ([CGSize(width: 1512, height: 982)] + UIHost.fullScreenSizes).filter { Int($0.width) == Int(s) } } ?? UIHost.fullScreenSizes   // [aklight2] + the user's 1512×982
        defer { LightEnergy.shared.set(.off); PerformModel.shared.deckCount = 2 }
        let screens = (ProcessInfo.processInfo.environment["SUMMIT_UIQA_SHOTS_SCREENS"] ?? "lighting").split(separator: ",").map(String.init)
        for screen in screens {
            for size in sizes where size.width <= 1512 || screen == "lighting" {
                for decks in screen == "lighting" ? [2, 4] : [2] {
                    for level in screen == "lighting" ? [LightEnergy.Level.off, .high] : [.off] {
                        PerformModel.shared.deckCount = decks
                        LightEnergy.shared.set(level)
                        let app = AppModel(route: Route(screen == "controllers" ? .controllers : .lighting), snapshot: true)
                        app.library.apply(try UIQALibrary.payload())
                        let h = UIHost(size: size) { RootView().environment(app) }
                        h.pump(1.0)
                        // [aklight2] SUMMIT_UIQA_SHOTS_LOAD=1: the test track on every deck (titles, keys, rig strips)
                        if ProcessInfo.processInfo.environment["SUMMIT_UIQA_SHOTS_LOAD"] != nil {
                            let m = PerformModel.shared
                            for d in 0..<decks where !m.decks[d].loaded { try await m.loadFileForTesting(TestAudio.wav(), deck: d, id: "t\(d)") }
                            if level != .off { LightEnergy.shared.set(level) }
                            h.pump(1.0)
                        }
                        if let w2 = ProcessInfo.processInfo.environment["SUMMIT_UIQA_SHOTS_PANEL2"].flatMap(Double.init) {
                            let w1 = defaults.double(forKey: "light.panelWidth")
                            defaults.set(w2, forKey: "light.panelWidth"); h.pump(0.3)
                            defaults.set(w1, forKey: "light.panelWidth"); h.pump(0.3)
                            print("ANCHORS", UIAnchors.frames.sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" }.joined(separator: " "))
                        }
                        let name = "\(prefix)\(screen)-\(Int(size.width))x\(Int(size.height))" + (screen == "lighting" ? "-\(decks)d-\(level.rawValue)" : "") + ".png"
                        h.png(dir.appendingPathComponent(name))
                        h.close()
                    }
                }
            }
        }
            }
    }
}
}

/// [songform2] A batch's listening pass shows its own bar under "Light shows": the line, the progress and the stop
/// button stay inside the panel at its narrowest and at its default width, nothing overlaps, the list below keeps
/// its place under the bar, and the deck strip does not move when the bar comes and goes.
extension UIQA {
@MainActor @Suite(.serialized) struct LightingListenBarTests {
    @Test(arguments: UIHost.fullScreenSizes)
    func listeningBarFitsThePanel(_ size: CGSize) async throws {
        try await SharedStateGate.run {
        UIQAEnv.setUp()
        let defaults = UserDefaults.standard
        let saved = defaults.object(forKey: "light.panelWidth")
        let side = LightModel.shared.snapshotSide
        defer {
            if let saved { defaults.set(saved, forKey: "light.panelWidth") } else { defaults.removeObject(forKey: "light.panelWidth") }
            LightModel.shared.runSnapshotScript("listen:off")
            LightModel.shared.snapshotSide = side   // the other suites look at the Tracks side
        }
        let app = AppModel(route: Route(.lighting), snapshot: true)
        app.library.apply(try UIQALibrary.payload())
        let h = UIHost(size: size) { RootView().environment(app) }
        defer { h.close() }
        h.pump(0.8)
        LightModel.shared.attach(app)
        LightModel.shared.runSnapshotScript("shows")
        h.pump(0.4)
        let strip = ["light.deck.0", "light.deck.1", "light.xf", "light.deckRow"]
        let base = Dictionary(uniqueKeysWithValues: strip.compactMap { id in h.frame(id).map { (id, $0) } })
        for width in [200.0, 0.0] {   // the narrowest panel, then the default
            defaults.set(width, forKey: "light.panelWidth")
            for script in ["listen:100/300", "listen:2999/3000", "listen:12/300/held"] {
                LightModel.shared.runSnapshotScript(script)
                h.pump(0.3)
                await Task.yield()
                let at = "\(script), panel \(Int(width)), \(Int(size.width))×\(Int(size.height))"
                guard let panel = h.frame("light.panel"), let bar = h.frame("light.listen.bar"),
                      let line = h.frame("light.listen.line"), let stop = h.frame("light.listen.stop") else {
                    Issue.record("listening bar anchors missing (\(at))"); continue
                }
                #expect(bar.minX >= panel.minX - 0.5 && bar.maxX <= panel.maxX + 0.5, "bar leaves the panel (\(at)): \(bar) / \(panel)")
                #expect(line.minX >= bar.minX && line.maxX <= stop.minX + 0.5, "the line runs under the stop button (\(at)): \(line) / \(stop)")
                #expect(stop.maxX <= panel.maxX + 0.5 && stop.width >= 10, "stop button cut off (\(at)): \(stop)")
                #expect(line.width >= 150, "the line is squashed to \(line.width) pt (\(at))")
                if let list = h.frame("light.shows.list") {
                    #expect(list.minY >= bar.maxY - 0.5, "the list runs under the bar (\(at)): \(list) / \(bar)")
                    #expect(list.height >= 120, "the list is squashed to \(list.height) pt (\(at))")
                }
                for id in strip {
                    guard let f = h.frame(id), let b = base[id] else { continue }
                    #expect(abs(f.minX - b.minX) < 0.5 && abs(f.minY - b.minY) < 0.5 && abs(f.width - b.width) < 0.5, "\(id) moved with the listening bar (\(at)): \(b) → \(f)")
                }
            }
        }
        }
    }
}

@MainActor @Suite(.serialized) struct LightingGenerateIndicatorTests {
    @Test func generationBannerAndTimelineIndicatorsStayVisible() async throws {
        try await SharedStateGate.run {
        UIQAEnv.setUp()
        let defaults = UserDefaults.standard
        let savedWidth = defaults.object(forKey: "light.panelWidth")
        let savedSide = defaults.object(forKey: "light.side")
        let m = LightModel.shared
        let savedSnapSide = m.snapshotSide
        defer {
            if let savedWidth { defaults.set(savedWidth, forKey: "light.panelWidth") } else { defaults.removeObject(forKey: "light.panelWidth") }
            if let savedSide { defaults.set(savedSide, forKey: "light.side") } else { defaults.removeObject(forKey: "light.side") }
            m.snapshotSide = savedSnapSide
            m.runSnapshotScript("gendone")
            m.dismissGenerateDone()
        }
        defaults.set(420.0, forKey: "light.panelWidth")
        defaults.set("tracks", forKey: "light.side")
        let app = AppModel(route: Route(.lighting), snapshot: true)
        app.library.apply(try UIQALibrary.payload())
        let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
        defer { h.close() }
        h.pump(0.8)
        m.attach(app)
        m.selectedID = app.library.tracks.first?.id

        m.runSnapshotScript("genui")
        #expect(abs(m.activeGenerateFraction - 0.58) < 0.001)
        if case .running(let done, let total, let fraction, let stage, _) = m.generateBanner?.phase {
            #expect(done == 0 && total == 1)
            #expect(abs(fraction - 0.58) < 0.001)
            #expect(stage.contains("Separating stems"))
        } else {
            Issue.record("expected .running banner phase for genui, got \(String(describing: m.generateBanner))")
        }

        for panelWidth in [420.0, 300.0] {
            defaults.set(panelWidth, forKey: "light.panelWidth")
            h.pump(0.3)
            await Task.yield()
            guard let panel = h.frame("light.panel"), let badge = h.frame("light.jobs.badge") else {
                Issue.record("light.jobs.badge missing at panel width \(Int(panelWidth))"); continue
            }
            #expect(abs(badge.minX - panel.minX) < 1 && abs(badge.width - panel.width) < 1,
                    "banner not full-width at \(Int(panelWidth)): \(badge) / \(panel)")
            #expect(abs(badge.height - LightJobsBanner.height) < 1,
                    "banner height \(badge.height) != \(LightJobsBanner.height)")
            guard let timeline = h.frame("light.timeline"), let gen = h.frame("light.tl.generating") else {
                Issue.record("light.tl.generating missing at panel width \(Int(panelWidth))"); continue
            }
            #expect(UIGeometry.outside(["light.tl.generating": gen], bounds: timeline).isEmpty,
                    "generating view outside timeline: \(gen) / \(timeline)")
        }

        m.runSnapshotScript("gendone")
        h.pump(0.3)
        await Task.yield()
        if case .completed(let done) = m.generateBanner?.phase {
            #expect(done.ok == 1 && done.total == 1 && !done.isError)
            #expect(done.message.contains("Light show ready"))
        } else {
            Issue.record("expected .completed banner phase for gendone, got \(String(describing: m.generateBanner))")
        }
        if let panel = h.frame("light.panel"), let badge = h.frame("light.jobs.badge") {
            #expect(abs(badge.width - panel.width) < 1 && abs(badge.height - LightJobsBanner.height) < 1,
                    "completed banner frame wrong: \(badge) / \(panel)")
        } else {
            Issue.record("light.jobs.badge missing in gendone state")
        }

        m.dismissGenerateDone()
        h.pump(0.2)
        await Task.yield()
        #expect(m.generateBanner == nil)
        }
    }
}
}
