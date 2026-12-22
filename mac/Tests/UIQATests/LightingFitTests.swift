import AppKit
import SwiftUI
import SummitUI
import PerformEngine
import Testing
@testable import Summit

/// [lightfit] Lighting with a show loaded and picked (the user's report: the show timeline spilled left over the
/// sidebar, the section's idea chips ran off the column, the status strip wrapped "44 fps" / "No output", the
/// Tracks # column showed "…" from 10 up, and the Generate sheet changed size while a slider moved).
enum LightFit {
    /// The user's 14" MacBook Pro full screen (below the notch and with it) plus the other full-screen sizes.
    static let sizes: [CGSize] = [CGSize(width: 1512, height: 982), CGSize(width: 1512, height: 945), CGSize(width: 1352, height: 841),
                                  CGSize(width: 1800, height: 1132), CGSize(width: 1920, height: 1080), CGSize(width: 2560, height: 1440)]

    /// A real generated show (a read-only copy of the richest one in the user's data, like UIQAEnv's venues) saved as
    /// the fake track "t0" in the scratch lighting folder. Returns the index of the section with the most blocks and
    /// a moment inside it, or nil when there is no show to copy.
    @MainActor static func installShow() -> (section: Int, at: Double)? {
        let fm = FileManager.default
        let src = fm.homeDirectoryForCurrentUser.appendingPathComponent("summit/data/lighting/shows")
        let preferred = src.appendingPathComponent("6c515722201dca7c.json")
        let file: URL? = fm.fileExists(atPath: preferred.path) ? preferred
            : (try? fm.contentsOfDirectory(at: src, includingPropertiesForKeys: [.fileSizeKey]))?
                .filter { $0.pathExtension == "json" }
                .max { ((try? $0.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0) < ((try? $1.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0) }
        guard let file, let data = try? Data(contentsOf: file),
              var json = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else { return nil }
        // Long section names (the worst case for the why line).
        if var secs = json["sections"] as? [[String: Any]] {
            for i in secs.indices { secs[i]["label"] = "\((secs[i]["label"] as? String) ?? "Section") extended mix breakdown" }
            json["sections"] = secs
        }
        var meta = json["meta"] as? [String: Any] ?? [:]
        meta["track_id"] = "t0"
        json["meta"] = meta
        let dir = LightModel.showsDir
        try? fm.createDirectory(at: dir, withIntermediateDirectories: true)
        guard let out = try? JSONSerialization.data(withJSONObject: json) else { return nil }
        try? out.write(to: dir.appendingPathComponent("t0.json"))
        guard let doc = try? JSONDecoder().decode(LightShowDoc.self, from: out), let secs = doc.sections, !secs.isEmpty else { return nil }
        let blocks = doc.blocks ?? []
        let best = secs.indices.max { a, b in
            LightBlockLane.within(blocks, secs[a].start, secs[a].end).count < LightBlockLane.within(blocks, secs[b].start, secs[b].end).count
        } ?? 0
        let s = secs[best]
        return (best, doc.seconds((s.start + s.end) / 2))
    }

    /// Every NSView of a class under `v`.
    static func find<T: NSView>(_ t: T.Type, in v: NSView) -> [T] {
        (v as? T).map { [$0] } ?? [] + v.subviews.flatMap { find(t, in: $0) }
    }
}

extension UIQA {
@MainActor @Suite(.serialized) struct LightingFitTests {
    /// The show timeline, its lines and the status strip stay inside the stage column (never over the sidebar), the
    /// status strip's fixed labels never wrap, at every full-screen size, 2 and 4 decks, a show picked and playing.
    @Test(arguments: LightFit.sizes, [2, 4])
    func showTimelineStaysInItsColumn(_ size: CGSize, _ decks: Int) async throws {
        if let only = ProcessInfo.processInfo.environment["SUMMIT_UIQA_SIZE"], Int(only) != Int(size.width) { return }
        try await SharedStateGate.run {
        UIQAEnv.setUp()
        guard let pick = LightFit.installShow() else { print("LightingFitTests: no show to copy; skipped"); return }
        let d = UserDefaults.standard
        let keep = ["light.panelWidth", "light.side", "light.view"].map { ($0, d.object(forKey: $0)) }
        defer {
            for (k, v) in keep { if let v { d.set(v, forKey: k) } else { d.removeObject(forKey: k) } }
            LightTimeline.testPick = nil
            LightEnergy.shared.set(.off)
            PerformModel.shared.deckCount = 2
        }
        d.removeObject(forKey: "light.panelWidth"); d.set("tracks", forKey: "light.side"); d.set("stage", forKey: "light.view")
        LightTimeline.testPick = pick
        PerformModel.shared.deckCount = decks
        let app = AppModel(route: Route(.lighting), snapshot: true)
        app.library.apply(try UIQALibrary.payload())
        let h = UIHost(size: size) { RootView().environment(app) }
        defer { h.close() }
        h.pump(0.6)
        let m = LightModel.shared
        m.attach(app)
        m.refreshShows()
        LightEnergy.shared.set(.high)
        m.runSnapshotScript("on")   // lighting running: the status strip shows fps / µs / output health
        m.selectedID = nil; h.pump(0.1)
        m.selectedID = "t0"
        // The timeline loads the show in a task: let main-actor work run between pumps (pump holds the main queue).
        for _ in 0..<40 { h.pump(0.04); try? await Task.sleep(for: .milliseconds(15)) }
        #expect(h.actualSize == size)
        #expect(m.isOn, "lighting didn't turn on")
        // The default panel, the user's (≈ 650 pt: a 680 pt stage column at 1512), and the widest.
        for panel in [0.0, 650.0, LightScreen.panelMax(Double(size.width) - 200)] {
        d.set(panel, forKey: "light.panelWidth")
        for _ in 0..<6 { h.pump(0.04); try? await Task.sleep(for: .milliseconds(10)) }
        let at = "\(Int(size.width))×\(Int(size.height)) \(decks) decks panel \(Int(panel))"
        guard let col = h.frame("light.stageColumn"), let tl = h.frame("light.timeline"), let st = h.frame("light.status") else {
            Issue.record("\(at): anchors missing \(UIAnchors.frames.keys.filter { $0.hasPrefix("light.") }.sorted())"); return
        }
        guard let why = h.frame("light.tl.why") else { Issue.record("\(at): the section's why line is missing (no show picked?)"); return }
        let lines = ["light.timeline": tl, "light.status": st, "light.tl.why": why]
            .merging(["light.tl.header", "light.tl.moment", "light.tl.accents"].compactMap { id in h.frame(id).map { (id, $0) } }) { a, _ in a }
        #expect(UIGeometry.outside(lines, bounds: col).isEmpty,
                "\(at): outside the stage column \(col): \(UIGeometry.outside(lines, bounds: col).sorted().map { "\($0) \(lines[$0]!)" })")
        #expect(tl.minX >= col.minX - 0.5, "\(at): the timeline starts at \(tl.minX), left of its column (\(col.minX)): over the sidebar")
        // Status strip: one line, nothing wrapped or cut.
        #expect(st.height <= 29, "\(at): status strip \(st.height) pt tall")
        for id in ["light.status.fps", "light.status.us", "light.status.health"] {
            guard let f = h.frame(id), let ideal = h.ideal(id) else { continue }
            #expect(f.width >= ideal.width - 0.5 && f.height <= ideal.height + 0.5, "\(at): \(id) wrapped or cut: \(f.size) for \(ideal)")
            #expect(f.maxX <= col.maxX + 0.5, "\(at): \(id) past the column: \(f) / \(col)")
        }
        #expect(h.frame("light.status.fps") != nil && h.frame("light.status.health") != nil, "\(at): fps / output health missing from the status strip")
        if ProcessInfo.processInfo.environment["SUMMIT_LIGHTFIT_SHOTS"] != nil {
            h.png(URL(fileURLWithPath: ProcessInfo.processInfo.environment["SUMMIT_LIGHTFIT_SHOTS"]!)
                .appendingPathComponent("\(ProcessInfo.processInfo.environment["SUMMIT_LIGHTFIT_PREFIX"] ?? "")lighting-\(Int(size.width))x\(Int(size.height))-\(decks)d-panel\(Int(panel)).png"))
        }
        }
        }
    }

    /// [flash] The flash limit's button says what it is ("Flashes 3/s") in full at both full-screen sizes, whatever is
    /// chosen, has a tooltip, and its menu offers every choice with the current one ticked.
    @Test(arguments: [CGSize(width: 1512, height: 982), UIHost.fullScreen1512])
    func flashLimitSaysWhatItIs(_ size: CGSize) async throws {
        try await SharedStateGate.run {
        UIQAEnv.setUp()
        let fl = LightFlashLimit.shared
        SummitFonts.register()
        let was = fl.perSecond, saved = UserDefaults.standard.object(forKey: LightFlashLimit.key)
        defer { fl.set(was); if saved == nil { UserDefaults.standard.removeObject(forKey: LightFlashLimit.key) } }
        let app = AppModel(route: Route(.lighting), snapshot: true)
        app.library.apply(try UIQALibrary.payload())
        let h = UIHost(size: size) { RootView().environment(app) }
        defer { h.close() }
        // a show is made for the limit in force (3 = the default, never written)
        #expect(LightGenParams.limited("{\"seed\":1}", perSecond: 3) == "{\"seed\":1}")
        #expect(LightGenParams.limited("{\"seed\":1}", perSecond: 0) == "{\"flash_limit\":0,\"seed\":1}")
        for v in LightFlashLimit.choices {
            fl.set(v)
            h.pump(0.5)
            guard let f = h.frame("light.tb.flash"),
                  let b = LightFit.find(LFlatButton.self, in: h.host).first(where: { $0.a11y == "Flash limit" }) else { Issue.record("no flash button"); return }
            #expect(b.face.title.hasPrefix("Flashes"), "the button reads \"\(b.face.title)\"")
            #expect(f.width >= LFlatButton.width(b.face) - 0.5, "\"\(b.face.title)\" is cut: \(f.width) pt")
            #expect(f.minX >= 0 && f.maxX <= size.width)
            #expect(b.help?.contains("Flash limit") == true, "no tooltip")
            let m = NSMenu(); fl.items().forEach { m.addItem($0) }
            #expect(m.items.filter { $0.state == .on }.map(\.title) == [LightFlashLimit.title(v)])
            if let dir = ProcessInfo.processInfo.environment["SUMMIT_LIGHTFIT_SHOTS"], v != 5 {
                let base = h.host.bitmapImageRepForCachingDisplay(in: h.host.bounds)!
                h.host.cacheDisplay(in: h.host.bounds, to: base)
                let img = TagsShots.drawMenu(m)
                let rep = TagsShots.composite(base, [(img, CGPoint(x: min(f.minX, size.width - img.size.width - 4), y: f.maxY + 4))])
                try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: dir).appendingPathComponent("flash-menu-\(v)-\(Int(size.height)).png"))
            }
        }
        }
    }

    /// The Tracks table's # column fits "999" (it showed "…" from row 10 up), even after an old saved width of 28 pt.
    @Test(arguments: [CGSize(width: 1512, height: 982), UIHost.fullScreen1512])
    func trackNumbersFit(_ size: CGSize) async throws {
        try await SharedStateGate.run {
        UIQAEnv.setUp()
        let d = UserDefaults.standard
        let keep = ["light.panelWidth", "light.side"].map { ($0, d.object(forKey: $0)) }
        defer { for (k, v) in keep { if let v { d.set(v, forKey: k) } else { d.removeObject(forKey: k) } } }
        d.removeObject(forKey: "light.panelWidth"); d.set("tracks", forKey: "light.side")
        let app = AppModel(route: Route(.lighting), snapshot: true)
        app.library.apply(try UIQALibrary.payload())
        let h = UIHost(size: size) { RootView().environment(app) }
        defer { h.close() }
        h.pump(0.8)
        guard let table = LightFit.find(NSTableView.self, in: h.host).first(where: { $0.tableColumn(withIdentifier: .init("index")) != nil }),
              let col = table.tableColumn(withIdentifier: .init("index")) else { Issue.record("no browser table"); return }
        col.isHidden = false   // shown for playlists (the fake library has none)
        col.width = 28   // what an old autosave or a drag can leave
        h.pump(0.3)
        let font = NSFont.monospacedDigitSystemFont(ofSize: 12, weight: .regular)
        let need = ("999" as NSString).size(withAttributes: [.font: font]).width
        guard table.numberOfRows > 12 else { Issue.record("only \(table.numberOfRows) rows"); return }
        if let cell = table.view(atColumn: table.column(withIdentifier: .init("index")), row: 11, makeIfNecessary: true) as? NSTableCellView,
           let tf = cell.textField {
            cell.layoutSubtreeIfNeeded()
            // NSTextField draws its text 2 pt in from each side.
            #expect(tf.frame.width - 4 >= need, "the # column's label is \(tf.frame.width) pt wide: \"999\" needs \(need + 4) (column \(col.width))")
        } else {
            // [aklight] FastRow (ready/fastrow): the row view draws the number in the column, 8 pt cell padding and
            // 2 pt text inset each side (FastRowView.Cell defaults): the column must leave "999" that much room.
            #expect(col.width - 2 * (8 + 2) >= need, "the # column is \(col.width) pt: \"999\" needs \(need + 20)")
        }
        }
    }

    /// The Generate / Regenerate sheet keeps its size while any slider moves across its range (Fine tune open).
    @Test func generateSheetKeepsItsSizeWhileSliding() async throws {
        try await SharedStateGate.run {
        UIQAEnv.setUp()
        _ = LightFit.installShow()
        let d = UserDefaults.standard
        let keys = ["light.sheet.fine", "light.blocks.open", "light.blocks2.open"]
        let keep = keys.map { ($0, d.object(forKey: $0)) }
        let params = LightModel.shared.params
        defer { for (k, v) in keep { if let v { d.set(v, forKey: k) } else { d.removeObject(forKey: k) } }; LightModel.shared.params = params }
        d.set(true, forKey: "light.blocks.open"); d.set(true, forKey: "light.blocks2.open")   // every slider on show
        LightModel.shared.params = LightGenParams.preset("club")
        for adv in [false, true] {
            d.set(adv, forKey: "light.sheet.fine")   // [rows] the redesigned sheet: Busy + Flash, Fine tune adds 3
            let app = AppModel(route: Route(.lighting), snapshot: true)
            app.library.apply(try UIQALibrary.payload())
            LightModel.shared.attach(app)
            LightModel.shared.refreshShows()
            let h = UIHost(size: UIHost.fullScreen1512) {
                LightGenerateSheet(ids: ["t0"]).fixedSize()
                    .uiAnchor("light.sheet")
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                    .environment(app).environment(app.library).environment(app.playlists).environment(app.player)
                    .environment(app.toasts).environment(app.router)
            }
            defer { h.close() }
            for _ in 0..<15 { h.pump(0.04); try? await Task.sleep(for: .milliseconds(15)) }
            guard let base = h.frame("light.sheet"), let content = h.frame("light.sheet.content") else { Issue.record("no sheet"); return }
            let sliders = LightFit.find(NSSlider.self, in: h.host)
            #expect(sliders.count >= (adv ? 5 : 2), "only \(sliders.count) sliders found (advanced \(adv)); blocks \(LightBlockCatalog.shared.catalog?.blocks.count ?? -1) \(LightBlockCatalog.shared.error ?? "")")
            var changes: [String] = []
            for (i, s) in sliders.enumerated() {
                for f in [0.0, 0.07, 0.33, 0.5, 0.77, 1.0, 0.5] {
                    guard s.window != nil, !s.isHidden else { continue }
                    s.doubleValue = s.minValue + (s.maxValue - s.minValue) * f
                    if let a = s.action { NSApp.sendAction(a, to: s.target, from: s) }
                    h.pump(0.04); try? await Task.sleep(for: .milliseconds(10)); h.pump(0.03)
                    if let dir = ProcessInfo.processInfo.environment["SUMMIT_LIGHTFIT_SHEETSHOTS"] { h.png(URL(fileURLWithPath: dir).appendingPathComponent("sheet-\(adv)-\(i)-\(f).png")) }
                    if let now = h.frame("light.sheet"), abs(now.width - base.width) > 0.5 || abs(now.height - base.height) > 0.5 {
                        changes.append("slider \(i) at \(f): sheet \(base.size) → \(now.size)")
                    }
                    // No row appears or disappears while sliding (a capped sheet scrolls, so check its content too).
                    if let now = h.frame("light.sheet.content"), abs(now.height - content.height) > 0.5 {
                        changes.append("slider \(i) at \(f): settings \(content.height) → \(now.height) pt tall")
                    }
                }
            }
            #expect(changes.isEmpty, "advanced \(adv): the sheet changed size while sliding: \(changes.prefix(8))")
        }
        }
    }
}
}
