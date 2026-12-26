// The library database is gone or won't open: nothing is imported, replaced or rotated until the user picks what to do.
import Foundation
import SummitKit
import Testing
@testable import SummitCoreKit

@Suite(.serialized) @MainActor struct CoreRecoveryTests {
    /// A library opened once, with one daily copy of it and a like that only the copy and the database have.
    static func used() async throws -> (URL, CorePaths) {
        let (dir, m, api) = try setup()
        m.analysisEnabled = false
        await m.start(api: api)
        #expect(m.phase == .ready)
        _ = try await api.setLiked("t4", true)
        let paths = try #require(m.paths)
        #expect(CoreModel.backup(paths: paths, backend: m.backend!, force: true) == nil)
        m.stop()
        return (dir, paths)
    }
    static func open(_ p: CorePaths) async -> (CoreModel, APIClient) {
        let m = CoreModel(paths: p), api = APIClient()
        m.analysisEnabled = false
        await m.start(api: api)
        return (m, api)
    }
    static func likes(_ api: APIClient) async throws -> Set<String> {
        let l = LibraryStore(api: api)
        await l.load()
        return Set(l.tracks.filter(\.liked).map(\.id))
    }
    static func remove(_ p: CorePaths) { for x in ["", "-wal", "-shm"] { try? FileManager.default.removeItem(atPath: p.db.path + x) } }
    static func names(_ u: URL) -> [String] { ((try? FileManager.default.contentsOfDirectory(atPath: u.path)) ?? []).sorted() }

    /// D108
    @Test func aMissingDatabaseStopsAndAsks() async throws {
        let (dir, p) = try await Self.used()
        defer { try? FileManager.default.removeItem(at: dir) }
        let copies = Self.names(p.backups)
        #expect(copies.count == 1)
        Self.remove(p)
        let (m, api) = await Self.open(p)
        #expect(m.recovery?.reason == .missing && m.recovery?.canImportOld == true && m.recovery?.backups.map(\.id) == copies)
        guard case .failed = m.phase else { Issue.record("phase \(m.phase)"); return }
        #expect(!FileManager.default.fileExists(atPath: p.db.path), "the old library was imported unasked")
        #expect(Self.names(p.backups) == copies)
        await m.retryOpen()
        #expect(m.recovery?.reason == .missing)
        var told = false
        m.onRecovered = { told = true }
        await m.restore(try #require(m.recovery?.backups.first))
        #expect(m.phase == .ready && m.recovery == nil && told)
        #expect(try await Self.likes(api).contains("t4"), "the copy's like is there")
        #expect(Self.names(p.backups) == copies)
        m.stop()
    }

    @Test func importingAgainKeepsTheOldCopies() async throws {
        let (dir, p) = try await Self.used()
        defer { try? FileManager.default.removeItem(at: dir) }
        let copies = Self.names(p.backups)
        Self.remove(p)
        let (m, api) = await Self.open(p)
        await m.importOldLibrary()
        #expect(m.phase == .ready)
        #expect(try await Self.likes(api) == ["t2"])
        #expect(Self.names(p.backups.appendingPathComponent("before import 1")) == copies)
        m.stop()
    }

    /// D108, L38: a damaged file with side files of its own; the copy doesn't get them, and nothing is deleted.
    @Test func aDamagedDatabaseIsReplacedWhole() async throws {
        let (dir, p) = try await Self.used()
        defer { try? FileManager.default.removeItem(at: dir) }
        Self.remove(p)
        let junk = Data(repeating: 0x55, count: 8192)
        for x in ["", "-wal"] { try junk.write(to: URL(fileURLWithPath: p.db.path + x)) }
        let (m, api) = await Self.open(p)
        guard case .wontOpen = m.recovery?.reason else { Issue.record("\(String(describing: m.recovery))"); return }
        #expect(try Data(contentsOf: p.db) == junk)
        await m.restore(try #require(m.recovery?.backups.first))
        #expect(m.phase == .ready)
        #expect(try await Self.likes(api).contains("t4"))
        let aside = p.db.deletingLastPathComponent().appendingPathComponent("replaced")
        let kept = aside.appendingPathComponent(try #require(Self.names(aside).first))
        #expect(try Data(contentsOf: kept.appendingPathComponent(p.db.lastPathComponent)) == junk)
        m.stop()
        // Side files go with their database, whether or not SQLite would use them.
        try junk.write(to: URL(fileURLWithPath: p.db.path + "-wal"))
        let moved = try #require(try CoreSetup.setAside(p))
        #expect(Self.names(moved).contains(p.db.lastPathComponent + "-wal"))
    }

    /// L38: Settings puts a copy back at the next launch, once.
    @Test func aCopyPickedInSettingsReplacesAtTheNextLaunch() async throws {
        let (dir, p) = try await Self.used()
        defer { try? FileManager.default.removeItem(at: dir) }
        let (m, api) = await Self.open(p)
        _ = try await api.setLiked("t4", false)
        m.stageRestore(m.backupCopies.first)
        #expect(m.stagedBackup != nil)
        m.stageRestore(nil)
        #expect(m.stagedBackup == nil)
        m.stageRestore(m.backupCopies.first)
        #expect(try await !Self.likes(api).contains("t4"))
        m.stop()
        let (n, api2) = await Self.open(p)
        #expect(n.phase == .ready && n.restoreError == nil && n.stagedBackup == nil)
        #expect(try await Self.likes(api2).contains("t4"))
        n.stop()
    }

    /// D110: "Back up now" that fails leaves today's copy.
    @Test func aFailedBackupKeepsTodaysCopy() async throws {
        let (dir, m, api) = try setup()
        defer { m.stop(); try? FileManager.default.removeItem(at: dir) }
        m.analysisEnabled = false
        await m.start(api: api)
        let p = try #require(m.paths), b = try #require(m.backend)
        #expect(CoreModel.backup(paths: p, backend: b, force: true) == nil)
        let f = p.backups.appendingPathComponent(try #require(Self.names(p.backups).first))
        let had = try Data(contentsOf: f)
        try FileManager.default.createDirectory(at: URL(fileURLWithPath: f.path + ".part/x"), withIntermediateDirectories: true)
        try FileManager.default.setAttributes([.posixPermissions: 0o500], ofItemAtPath: f.path + ".part")
        defer { try? FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: f.path + ".part") }
        #expect(CoreModel.backup(paths: p, backend: b, force: true) != nil)
        #expect(try Data(contentsOf: f) == had)
    }
}
