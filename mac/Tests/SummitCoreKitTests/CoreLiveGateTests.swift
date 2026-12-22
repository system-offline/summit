import Foundation
import PerformEngine
import Testing
@testable import SummitCoreKit

/// [swperf] Live mode gives back exactly the folder watching it found.
@Suite struct CoreLiveGateTests {
    private func core() throws -> (SummitCore, URL) {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("gate-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir.appendingPathComponent("music"), withIntermediateDirectories: true)
        let c = try SummitCore(path: dir.appendingPathComponent("core.db").path)
        _ = try c.addWatchFolder(path: dir.appendingPathComponent("music").path)
        return (c, dir)
    }
    private func watching(_ c: SummitCore) throws -> Bool { try c.status().watching }

    @Test func givesBackWhatItFound() throws {
        let (c, dir) = try core()
        defer { try? FileManager.default.removeItem(at: dir) }
        for before in [false, true] {
            if before { try c.startWatching() } else { try c.stopWatching() }
            let g = CoreLiveGate()
            g.hold(c); g.settle()
            #expect(try !watching(c), "still watching in Live mode")
            g.release(c, workers: 1); g.settle()
            #expect(try watching(c) == before, "was \(before) before Live mode")
        }
        try c.stopWatching()
    }

    /// After a crash Live mode is back before the launch gets to its own start.
    @Test func aLaunchInLiveModeWaits() throws {
        let (c, dir) = try core()
        defer { try? FileManager.default.removeItem(at: dir) }
        let g = CoreLiveGate()
        g.hold(c)
        g.startWatching(c)
        #expect(try !watching(c), "the launch started watching in the middle of a set")
        g.release(c, workers: 1); g.settle()
        #expect(try watching(c), "watching never came back")
        for _ in 0..<4 { g.hold(c); g.release(c, workers: 1) }
        g.settle()
        #expect(try watching(c), "quick on / off lost it")
        g.hold(c); g.settle()
        #expect(try !watching(c))
        try c.stopWatching()
    }
}
