import Foundation
import PerformEngine
import SQLite3
import SummitKit
import Testing
@testable import SummitCoreKit

/// The library database doesn't open: a daily copy goes in its place, and nothing is lost. Scratch files only.
@Suite @MainActor struct CoreRestoreTests {
    private func scratch() throws -> CorePaths {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("restore-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir.appendingPathComponent("music"), withIntermediateDirectories: true)
        return CorePaths(db: dir.appendingPathComponent("summit-core.db"), legacy: dir.appendingPathComponent("summit.db"),
                         libraryRoot: dir.appendingPathComponent("music").path, backups: dir.appendingPathComponent("backups/core"))
    }
    private func text(_ u: String) -> String? { try? String(contentsOfFile: u, encoding: .utf8) }

    @Test func aBackupComesBackAndTheBrokenFileIsKept() async throws {
        let p = try scratch(), fm = FileManager.default
        defer { try? fm.removeItem(at: p.db.deletingLastPathComponent()) }
        // A good database with a mark in it, its daily copy, then the file is ruined and a log is left beside it.
        do {
            let c = try SummitCore(path: p.db.path)
            _ = try c.callRaw("settings.set", #"{"key": "restore_test", "value": "from the backup"}"#)
            #expect(CoreModel.backup(paths: p, backend: CoreBackend(core: c), force: false) == nil)
        }
        for x in ["-wal", "-shm"] { try? fm.removeItem(atPath: p.db.path + x) }
        try "broken".write(to: p.db, atomically: true, encoding: .utf8)

        let m = CoreModel(paths: p, testMode: true)
        m.analysisEnabled = false
        let api = APIClient()
        await m.start(api: api)
        guard case .failed = m.phase else { Issue.record("a ruined file opened: \(m.phase)"); return }
        let copy = try #require(m.backups.first, "the backups are offered when it fails")
        #expect(!m.failedLocked)
        // (Left by a crash. Written now: SQLite throws such files away itself when it opens a file that is no database.)
        try "old log".write(toFile: p.db.path + "-wal", atomically: true, encoding: .utf8)
        try "old index".write(toFile: p.db.path + "-shm", atomically: true, encoding: .utf8)
        let aside = try #require(try await m.restore(copy))
        #expect(text(aside.appendingPathComponent("summit-core.db").path) == "broken")
        #expect(text(aside.appendingPathComponent("summit-core.db-wal").path) == "old log")
        #expect(text(aside.appendingPathComponent("summit-core.db-shm").path) == "old index")
        #expect(!fm.fileExists(atPath: p.db.path + "-wal"), "the old log would be played into the copy")
        #expect(fm.fileExists(atPath: copy.path), "the backup itself stays")
        await m.start(api: api)
        defer { m.stop() }
        #expect(m.phase == .ready)
        let v = String(decoding: try #require(m.core).callRaw("settings.get", #"{"key": "restore_test"}"#), as: UTF8.self)
        #expect(v.contains("from the backup"), "\(v)")
    }

    /// A copy that is damaged itself: refused, and everything is where it was.
    @Test func aDamagedCopyChangesNothing() throws {
        let p = try scratch(), fm = FileManager.default
        defer { try? fm.removeItem(at: p.db.deletingLastPathComponent()) }
        try "broken".write(to: p.db, atomically: true, encoding: .utf8)
        try "old log".write(toFile: p.db.path + "-wal", atomically: true, encoding: .utf8)
        try fm.createDirectory(at: p.backups, withIntermediateDirectories: true)
        let copy = p.backups.appendingPathComponent("summit-core-2026-12-01.db")
        try Data(repeating: 0x41, count: 9000).write(to: copy)
        #expect(throws: (any Error).self) { try CoreSetup.restore(copy, to: p) }
        #expect(text(p.db.path) == "broken" && text(p.db.path + "-wal") == "old log")
        #expect(!fm.fileExists(atPath: p.db.path + ".restoring"))
    }
}
