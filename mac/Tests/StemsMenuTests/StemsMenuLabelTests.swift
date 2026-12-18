import Foundation
import Testing
@testable import Summit
@testable import SummitUI

// Stems menu: the shared track menu's "Prepare Stems" entry for a selection.
@MainActor @Suite struct StemsMenuLabelTests {
    init() { Localizer.shared.setTemporarily(.en) }

    func label(_ total: Int, ready: Int = 0, queued: Int = 0, running: Int = 0) -> StemsMenuLabel.Label {
        StemsMenuLabel.make(StemsMenuCounts(total: total, ready: ready, queued: queued, running: running))
    }

    @Test func counts() {
        let c = StemsMenuCounts(total: 12, ready: 3, queued: 2, running: 1)
        #expect(c.working == 3)
        #expect(c.todo == 6)
        #expect(StemsMenuCounts(total: 2, ready: 5).todo == 0)
    }

    @Test func singleTrack() {
        #expect(label(1) == .init(title: "Prepare Stems", symbol: "waveform.badge.plus", enabled: true))
        #expect(label(1, ready: 1) == .init(title: "Stems Ready", symbol: "checkmark.circle", enabled: false))
        #expect(label(1, queued: 1).title == "Prepare Stems Now")
        #expect(label(1, queued: 1).enabled)
        #expect(label(1, running: 1) == .init(title: "Preparing Stems…", symbol: "waveform", enabled: false))
    }

    @Test func manyTracksSkipCached() {
        #expect(label(12) == .init(title: "Prepare Stems for 12 Tracks", symbol: "waveform.badge.plus", enabled: true))
        #expect(label(12, ready: 3).title == "Prepare Stems for 12 Tracks · 3 already ready")
        #expect(label(12, ready: 3, queued: 1, running: 1).title == "Prepare Stems for 12 Tracks · 3 already ready · 2 in progress")
        #expect(label(12, ready: 11).enabled)
    }

    @Test func allReadyOrWorking() {
        #expect(label(12, ready: 12) == .init(title: "Stems Ready", symbol: "checkmark.circle", enabled: false))
        let w = label(4, ready: 1, queued: 3)
        #expect(w.title == "Preparing Stems… · 1 already ready · 3 in progress")
        #expect(!w.enabled)
    }

    @Test func japanese() {
        Localizer.shared.setTemporarily(.ja)
        defer { Localizer.shared.setTemporarily(.en) }
        #expect(label(12, ready: 3).title == "12 曲のステムを準備 · 3 曲は準備済み")
        #expect(label(5, ready: 5).title == "ステム準備済み")
    }

    @Test func cacheKeyMatchesService() {
        // Same FNV-1a 64 as perform/stems `cache_key` over "path|size|mtime ns"; a missing file has no key.
        #expect(StemsQueue.cacheKey("/nonexistent/x.mp3") == nil)
        let f = FileManager.default.temporaryDirectory.appendingPathComponent("stems-key-\(UUID().uuidString)")
        try? Data("abc".utf8).write(to: f)
        defer { try? FileManager.default.removeItem(at: f) }
        let k = StemsQueue.cacheKey(f.path)
        #expect(k?.count == 16)
        #expect(StemsQueue.scanCache(URL(fileURLWithPath: "/nonexistent")).isEmpty)
    }

    /// With STEMS_TEST_CACHE=<a cache the Rust service wrote>, every entry is found (Swift key == Rust key).
    @Test func scansRealCache() throws {
        guard let d = ProcessInfo.processInfo.environment["STEMS_TEST_CACHE"] else { return }
        let dirs = try FileManager.default.contentsOfDirectory(atPath: d)
        #expect(!dirs.isEmpty)
        #expect(StemsQueue.scanCache(URL(fileURLWithPath: d)).count == dirs.count)
    }
}
