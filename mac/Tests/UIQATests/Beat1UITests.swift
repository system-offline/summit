import AppKit
import PerformEngine
import SwiftUI
import SummitUI
import Testing
@testable import Summit

/// [onebar] The Beat 1 Checks window: every row fits without overlapping at its opening and its smallest size, long
/// titles included; the empty state shows when nothing is left. Screenshots on a scratch copy of a library:
/// `B1_SHOT_DB=<copy> B1_SHOT_OUT=<folder> scripts/uiqa.sh --filter Beat1UITests`.
extension UIQA {
@MainActor @Suite(.serialized) struct Beat1UITests {
    static func host(_ m: Beat1Model, _ size: CGSize) -> UIHost { UIHost(size: size) { Beat1View(model: m).padding(.top, 22).background(Tokens.bg) } }

    @Test func rowsFitAndTheListEnds() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let (core, uid, dir) = try GridCuesTests.makeTrack(kinds: ["beatgrid", "waveform"])
            defer { try? FileManager.default.removeItem(at: dir) }
            let id = try #require(try core.track(uid: uid)).id
            _ = try core.call("tracks.update", ["id": CoreJSON.int(id), "fields": .object([
                "title": .string("A Very Long Song Title That Goes On (Extended Club Mix) [2026 Remaster]"),
                "artist": .string("Somebody & Somebody Else feat. A Third Person")])], as: CoreJSON.self)
            // the known BPM is another one: the widest question and answers
            _ = try core.callRaw("grid.set", "{\"id\": \(id), \"source\": \"imported\", \"grid\": {\"bpm\": 101.25, \"first_beat_ms\": 0}}")
            try core.activateGrid(trackID: id, source: "imported")
            for size in [CGSize(width: 1240, height: 412), CGSize(width: 1040, height: 412), CGSize(width: 1512, height: 945)] {
                let m = Beat1Model(core: core)
                await m.load()   // the view's own load needs the main actor, which a pump holds
                let h = Self.host(m, size)
                defer { h.close() }
                h.pump(1.5)
                #expect(m.item?.reason == "tempo")
                let f = h.frames(prefix: "b1.")
                let rows = ["b1.header", "b1.wave", "b1.answers", "b1.footer"].compactMap { f[$0] }
                #expect(rows.count == 4, "\(f.keys.sorted())")
                for r in rows { #expect(r.minX >= -0.5 && r.maxX <= size.width + 0.5 && r.minY >= -0.5 && r.maxY <= size.height + 0.5, "\(r) in \(size)") }
                for (i, a) in rows.enumerated() { for b in rows[(i + 1)...] { #expect(a.insetBy(dx: 0, dy: 1).intersects(b) == false, "\(a) over \(b)") } }
                m.skip()
                h.pump(0.3)
                #expect(m.item == nil && h.frames(prefix: "b1.")["b1.wave"] == nil, "nothing left: the empty state")
            }
        }
    }

    @Test func shots() async throws {
        let env = ProcessInfo.processInfo.environment
        guard let db = env["B1_SHOT_DB"], !db.contains("/summit/data/") else { return }
        let out = env["B1_SHOT_OUT"] ?? FileManager.default.temporaryDirectory.path
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let core = try SummitCore(path: db)
            let t0 = Date()
            _ = try core.callRaw("grid.checks", "{\"limit\": 20}")
            let t1 = Date()
            _ = try core.callRaw("grid.checks", "{\"limit\": 20}")
            print(String(format: "b1: again %.0f ms", Date().timeIntervalSince(t1) * 1000))
            print(String(format: "b1: grid.checks first and again %.0f ms", Date().timeIntervalSince(t0) * 1000))
            let m = Beat1Model(core: core)
            m.autoplay = false
            await m.load()
            let h = Self.host(m, CGSize(width: 1240, height: 412))
            defer { h.close() }
            h.pump(3)
            var seen: Set<String> = []
            for _ in 0..<400 {
                guard let r = m.item?.reason else { break }
                if seen.insert(r).inserted { m.playhead = m.loop.lowerBound + 1; try? await Task.sleep(for: .seconds(1)); #expect(m.wave != nil); h.pump(0.5); h.savePNG("\(out)/beat1-\(r).png") }
                let t = Date()
                m.skip()
                if m.items.count < 8 { await m.load() }
                if seen.count == 1 { print(String(format: "b1: next track %.1f ms", Date().timeIntervalSince(t) * 1000)) }
                h.pump(0.02)
            }
            print("b1: \(seen.sorted()), \(m.left) left")
        }
    }

    /// "Use rekordbox's beat grids": every row inside the sheet, before and after. The counts are the scratch copy's.
    @Test func rekordboxSheetFits() async throws {
        let env = ProcessInfo.processInfo.environment
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let real = env["B1_SHOT_DB"].flatMap { $0.contains("/summit/data/") ? nil : $0 }
            let (made, _, dir) = try GridCuesTests.makeTrack(kinds: ["beatgrid"])
            defer { try? FileManager.default.removeItem(at: dir) }
            let m = RBGridModel(core: try real.map { try SummitCore(path: $0) } ?? made)
            let xml = dir.appendingPathComponent("rekordbox.xml")
            try "<?xml version=\"1.0\"?><DJ_PLAYLISTS Version=\"1.0.0\"><COLLECTION Entries=\"0\"></COLLECTION></DJ_PLAYLISTS>".write(to: xml, atomically: true, encoding: .utf8)
            await m.load(path: real != nil ? env["B1_SHOT_XML"] : xml.path)
            #expect(m.preview != nil && m.error == nil)
            let size = CGSize(width: 620, height: 380)
            @MainActor func look(_ name: String) {
                let h = UIHost(size: size) { RBGridSheet(model: m, checks: {}) { _ in } }
                defer { h.close() }
                h.pump(0.6)
                let f = h.frames(prefix: "rbg."), foot = f["rbg.footer"]
                #expect(foot != nil && f["rbg.file"] != nil)
                for (k, r) in f { #expect(r.minX >= -0.5 && r.maxX <= size.width + 0.5 && r.maxY <= size.height + 0.5 && (k == "rbg.footer" || r.maxY <= (foot?.minY ?? 0) + 0.5), "\(name) \(k) \(r)") }
                if let out = env["B1_SHOT_OUT"] { h.savePNG("\(out)/rekordbox-\(name).png") }
            }
            look("preview")
            guard real != nil else { return }
            await m.apply()
            #expect(m.last?.tracks ?? 0 > 0)
            look("done")
            let b = Beat1Model(core: m.core)
            b.autoplay = false
            await b.load()
            for _ in 0..<60 where b.item?.reason != "rekordbox" { b.skip(); if b.items.count < 8 { await b.load() } }
            let h = Self.host(b, CGSize(width: 1240, height: 412))
            try? await Task.sleep(for: .seconds(1))
            b.playhead = b.loop.lowerBound + 1
            h.pump(0.6)
            h.savePNG("\(env["B1_SHOT_OUT"] ?? dir.path)/beat1-rekordbox.png")
            h.close()
            await m.undo()
            look("undone")
        }
    }

    /// The playlists' footer: both buttons inside the tree column, not over each other.
    @Test func playlistsFooterHasTheButton() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            SummitFonts.register()
            for size in GridCuesTests.sizes {
                let app = AppModel(route: Route(.playlists), snapshot: true)
                app.library.apply(try UIQALibrary.payload())
                let h = UIHost(size: size) { RootView().environment(app) }
                defer { h.close() }
                await Task.yield()
                h.pump(1.0)
                @MainActor func all(_ v: NSView) -> [NSView] { [v] + v.subviews.flatMap(all) }
                let c = try #require(all(h.window.contentView!).compactMap { $0 as? PLButton }.first { $0.title == RBGridS.openShort }), col = try #require(c.superview)
                let e = try #require(col.subviews.compactMap { $0 as? PLButton }.first { $0 !== c && abs($0.frame.minY - c.frame.minY) < 1 })
                #expect(c.frame.minX >= e.frame.maxX && c.frame.maxX <= col.bounds.maxX && !c.isHidden && c.showsLabel, "\(e.frame) \(c.frame) in \(col.bounds)")
                if let out = ProcessInfo.processInfo.environment["B1_SHOT_OUT"] { h.savePNG("\(out)/playlists-\(Int(size.width))x\(Int(size.height)).png") }
            }
        }
    }

    /// A deck whose grid isn't confirmed says so on the grid key, and the key stays inside its deck at every layout.
    @Test func deckSaysTheGridIsNotChecked() async throws {
        try await SharedStateGate.run {
            try await PerformLayoutTests.withDefaults {
                UIQAEnv.setUp()
                SummitFonts.register()
                let m = PerformModel.shared
                defer { m.deckCount = 2; m.gridCheck = m.gridCheck.map { _ in nil } }
                for decks in [2, 4] {
                    m.deckCount = decks
                    try await PerformLayoutTests.load(decks)
                    m.gridCheck[0] = "tempo"
                    m.gridCheck[1] = nil
                    for size in GridCuesTests.sizes {
                        let app = AppModel(route: Route(.perform), snapshot: true)
                        app.library.apply(try UIQALibrary.payload())
                        let h = UIHost(size: size) { RootView().environment(app) }
                        await Task.yield()
                        h.pump(1.0)
                        let views = UIQA.PerformAppKitTests.decks(h).sorted { $0.d < $1.d }
                        let tag = "\(decks) decks \(Int(size.height))"
                        #expect(views.first?.s.gridCheck == "tempo" && views.dropFirst().first?.s.gridCheck == nil, "\(tag)")
                        if let g = h.frame("perf.grid.0"), let d = h.frame("perf.deck.0") {
                            #expect(g.minX >= d.minX - 0.5 && g.maxX <= d.maxX + 0.5, "\(tag): \(g) in \(d)")
                        } else { Issue.record("no grid key at \(tag)") }
                        if let out = ProcessInfo.processInfo.environment["B1_SHOT_OUT"] { h.savePNG("\(out)/deck-\(decks)-\(Int(size.width))x\(Int(size.height)).png") }
                        h.close()
                    }
                }
            }
        }
    }
}
}
