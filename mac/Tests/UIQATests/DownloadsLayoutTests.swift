import AppKit
import PerformEngine
import SwiftUI
import Testing
@testable import Summit

/// [fixdl] The Downloads page in every mock state (`DLShots`: pretend services, a temp core database, a stand-in
/// for Music, scratch folders) at every full-screen size: the page's parts don't overlap, nothing sits behind the
/// key-hint footer, Restore can be reached, the Find panel sits under its row instead of over the list, and the
/// rekordbox help stays one line in the sources column. Nothing here touches the network, Music or ~/Music.
extension UIQA {
@MainActor @Suite(.serialized) struct DownloadsLayoutTests {
    static let states = ["empty", "connected", "delta", "waiting", "cleanup", "sent", "done", "find", "carted", "options"]

    /// A temp core with a few library tracks (so the mock's "already have" group fills), the mock services and the
    /// stand-in for Music, attached to the model the screen uses, then walked into `state`.
    static func prepare(_ state: String, dir: URL) async throws -> DLModel {
        let core = try SummitCore(path: dir.appendingPathComponent("core.db").path)
        let lib = dir.appendingPathComponent("library")
        try FileManager.default.createDirectory(at: lib, withIntermediateDirectories: true)
        for (a, t) in [("Ada Lune", "Morning Static"), ("Brass Ferry", "Copper Wire"), ("Cold Harbour", "Signal Fire"), ("Dune Avenue", "Late Train"),
                       ("Echo Basin", "Paper Moon"), ("Field Notes", "Slow River"), ("Glass Coast", "Night Market"), ("Harbor Club", "Blue Hour")] {
            // iTunes-style Artist/Album/Title: the scan takes artist and title from the folders and the name.
            let d = lib.appendingPathComponent(a).appendingPathComponent(t)
            try FileManager.default.createDirectory(at: d, withIntermediateDirectories: true)
            try DLMockService.wav(seconds: 62, seed: t).write(to: d.appendingPathComponent("\(t).wav"))
        }
        let folder = try core.addWatchFolder(path: lib.path)
        try core.scan(folderID: folder)
        for _ in 0..<200 {
            try await Task.sleep(for: .milliseconds(50))
            if let p = try? core.scanProgress(), !p.running { break }
        }
        let folders: DLFolders = try await core.dl("downloads.folders")
        let mock = DLMockService(staging: URL(fileURLWithPath: folders.staging), inbox: URL(fileURLWithPath: folders.inbox),
                                 signedIn: state != "empty", librarySample: await DLModel.librarySample(core))
        let fake = DLFakeMusic(handoff: dir.appendingPathComponent("auto-add"), library: dir.appendingPathComponent("music"))
        _ = try core.addWatchFolder(path: fake.library.path)
        let m = DLModel.shared
        m.detach()
        m.collapsed = ["have", "ignored"]
        m.rekordboxHelp = false
        m.showOptions = false
        await m.attach(core: core, service: mock, music: fake, dataDir: dir, libraryRoot: fake.library.path, scratch: true)
        await DLShots.script(state, m: m)
        return m
    }

    /// Anchors that live inside the list's scroll view (they may be scrolled below its visible part).
    static func inList(_ id: String) -> Bool {
        ["dl.row.", "dl.clean.", "dl.different.", "dl.hide.", "dl.restore.", "dl.group.", "dl.find", "dl.restoreAll", "dl.connect."].contains { id.hasPrefix($0) }
    }

    @Test(arguments: states)
    func downloadsFitsEveryFullScreenSize(_ state: String) async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let dir = FileManager.default.temporaryDirectory.appendingPathComponent("summit-fixdl-uiqa-\(UUID().uuidString)")
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            defer { try? FileManager.default.removeItem(at: dir) }
            let m = try await Self.prepare(state, dir: dir)
            defer { m.detach() }
            // The states the checks below rely on really are there.
            if state == "delta" { #expect(!m.items(.ignored).isEmpty && !m.items(.have).isEmpty, "delta: \(m.items(.ignored).count) ignored, \(m.items(.have).count) already have") }
            if state == "find" || state == "carted" { #expect((m.findItem != nil) == (state == "find") && (state != "find" || m.findResult != nil)) }
            for size in UIHost.fullScreenSizes {
                let app = AppModel(route: Route(.downloads), snapshot: true)
                app.library.apply(try UIQALibrary.payload())
                let h = UIHost(size: size) { RootView().environment(app) }
                await Task.yield()
                h.pump(0.8)
                let tag = "downloads[\(state)] \(Int(size.width))×\(Int(size.height))"
                // Opt-in pictures for eyeballing at exact full-screen sizes: SUMMIT_FIXDL_SHOTS=<folder>.
                if let shots = ProcessInfo.processInfo.environment["SUMMIT_FIXDL_SHOTS"], !shots.isEmpty,
                   let rep = h.host.bitmapImageRepForCachingDisplay(in: h.host.bounds) {
                    h.host.cacheDisplay(in: h.host.bounds, to: rep)
                    try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: shots).appendingPathComponent("dl-\(state)-\(Int(size.width))x\(Int(size.height)).png"))
                }
                #expect(h.actualSize == size, "\(tag): window is \(h.actualSize)")
                let bounds = CGRect(origin: .zero, size: size)
                let all = UIAnchors.frames.filter { $0.value.width > 0 && $0.value.height > 0 }
                let fixed = all.filter { !Self.inList($0.key) }
                let out = UIGeometry.outside(fixed, bounds: bounds)
                #expect(out.isEmpty, "\(tag): off screen: \(out.map { "\($0) \(all[$0]!)" })")

                // The page's parts: sources column, pipeline strip, list, key hints, rekordbox line never overlap.
                let parts = all.filter { ["dl.sources", "dl.strip", "dl.list", "dl.keys", "dl.sync"].contains($0.key) }
                let o = UIGeometry.overlaps(parts)
                #expect(o.isEmpty, "\(tag): page parts overlap: \(o)")
                if let send = all["dl.send"], let strip = all["dl.strip"] { #expect(strip.insetBy(dx: -0.5, dy: -0.5).contains(send), "\(tag): Send leaves the strip") }
                if let rb = all["dl.rbfooter"], let src = all["dl.sources"] {
                    #expect(rb.height <= 40, "\(tag): the rekordbox help takes \(rb.height) pt of the sources column")
                    #expect(src.contains(rb.insetBy(dx: 0.5, dy: 0.5)), "\(tag): rekordbox line outside the sources column")
                }

                if let list = all["dl.list"] {
                    if let keys = all["dl.keys"] { #expect(list.maxY <= keys.minY + 0.5, "\(tag): list runs under the key hints") }
                    // Row parts stay inside the list's width; row buttons don't overlap each other.
                    let rowParts = all.filter { Self.inList($0.key) && !$0.key.hasPrefix("dl.connect.") }
                    for (k, f) in rowParts where f.minX < list.minX - 0.5 || f.maxX > list.maxX + 0.5 {
                        Issue.record("\(tag): \(k) \(f) leaves the list \(list)")
                    }
                    let buttons = all.filter { ["dl.different.", "dl.hide.", "dl.restore."].contains(where: $0.key.hasPrefix) }
                    #expect(UIGeometry.overlaps(buttons).isEmpty, "\(tag): row buttons overlap")
                    for (k, f) in buttons { #expect(f.height >= 20 && f.width >= 20, "\(tag): \(k) is \(f.size): too small to read as a button") }

                    // Opening the Ignored section brings its rows (and Restore) into view above the key hints.
                    if let ig = m.items(.ignored).first, m.visibleGroups.contains(.ignored) {
                        m.collapsed.insert("ignored"); h.pump(0.3)
                        m.collapsed.remove("ignored"); h.pump(0.8)
                        let row = UIAnchors.frames["dl.row.\(ig.id)"]
                        #expect(row != nil, "\(tag): the ignored row isn't laid out after opening its section")
                        if let row { #expect(list.insetBy(dx: -0.5, dy: -0.5).contains(row), "\(tag): ignored row \(row) not inside the visible list \(list)") }
                        if let r = UIAnchors.frames["dl.restore.\(ig.id)"] { #expect(list.insetBy(dx: -0.5, dy: -0.5).contains(r), "\(tag): Restore \(r) is hidden") }
                    }

                    // Find: in place under its row, inside the list, only as tall as its content.
                    if let it = m.findItem {
                        let find = try #require(UIAnchors.frames["dl.find"], "\(tag): no find panel")
                        let n = m.findResult?.matches.count ?? 0
                        #expect(find.height <= 40 + CGFloat(n) * 40 + 30, "\(tag): find panel is \(find.height) pt for \(n) matches")
                        #expect(abs(find.width - list.width) <= 1, "\(tag): find panel \(find.width) vs list \(list.width)")
                        if let row = UIAnchors.frames["dl.row.\(it.id)"] { #expect(row.maxY <= find.minY + 0.5, "\(tag): find panel covers its row") }
                        #expect(list.insetBy(dx: -0.5, dy: -0.5).contains(find), "\(tag): find panel \(find) not fully visible in \(list)")
                    }
                }
                h.close()
            }
        }
    }
}
}
