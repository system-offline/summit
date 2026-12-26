// What to do when Summit's library database isn't there or won't open: put a daily copy back, import the old
// library, or try again. Nothing here deletes a database: what is replaced moves to `replaced/<time>/` next to it.
import Foundation
import PerformEngine

/// Why the library didn't open, and what can be done about it (`CoreModel.recovery`).
public struct CoreRecovery: Equatable, Sendable {
    public enum Reason: Equatable, Sendable {
        /// The database file is gone, though Summit had one here (daily copies or its side files are there).
        case missing
        /// The file is there and didn't open: SQLite's or the core's message.
        case wontOpen(String)
    }
    public var reason: Reason
    /// The daily copies, newest first.
    public var backups: [CoreBackup]
    /// The old (Python-era) library is there to import: a fresh start without newer cues, playlists and tags.
    public var canImportOld: Bool

    public init(reason: Reason, backups: [CoreBackup], canImportOld: Bool) {
        self.reason = reason; self.backups = backups; self.canImportOld = canImportOld
    }

    public var message: String {
        switch reason {
        case .missing: return "the library file is missing"
        case .wontOpen(let m): return m
        }
    }
}

/// One daily copy of the library database.
public struct CoreBackup: Identifiable, Equatable, Sendable {
    public var url: URL
    /// When it was made.
    public var date: Date
    public var bytes: Int
    public var id: String { url.lastPathComponent }
}

extension CoreSetup {
    private static func exists(_ p: String) -> Bool { FileManager.default.fileExists(atPath: p) }

    /// The daily copies, newest first.
    public static func backups(_ paths: CorePaths) -> [CoreBackup] {
        let keys: Set<URLResourceKey> = [.contentModificationDateKey, .fileSizeKey]
        let files = (try? FileManager.default.contentsOfDirectory(at: paths.backups, includingPropertiesForKeys: Array(keys))) ?? []
        return files.filter { $0.lastPathComponent.hasPrefix("summit-core-") && $0.pathExtension == "db" }
            .sorted { $0.lastPathComponent > $1.lastPathComponent }
            .map { let v = try? $0.resourceValues(forKeys: keys)
                return CoreBackup(url: $0, date: v?.contentModificationDate ?? .distantPast, bytes: v?.fileSize ?? 0) }
    }

    /// The database file is gone but one was here before: not a first launch.
    public static func databaseLost(_ paths: CorePaths) -> Bool {
        !exists(paths.db.path) && (["-wal", "-shm"].contains { exists(paths.db.path + $0) } || !backups(paths).isEmpty)
    }

    /// Move the database and its side files (which belong to it alone: left behind, they would damage the next one)
    /// to `replaced/<time>/`. Returns that folder, or nil when there was nothing.
    @discardableResult
    public static func setAside(_ paths: CorePaths, now: Date = Date()) throws -> URL? {
        let names = ["", "-wal", "-shm", "-journal"].filter { exists(paths.db.path + $0) }
        guard !names.isEmpty else { return nil }
        let f = DateFormatter(); f.dateFormat = "yyyy-MM-dd HH.mm.ss"; f.locale = Locale(identifier: "en_US_POSIX")
        let base = paths.db.deletingLastPathComponent().appendingPathComponent("replaced")
        var dir = base.appendingPathComponent(f.string(from: now)), n = 2
        while exists(dir.path) { dir = base.appendingPathComponent("\(f.string(from: now)) \(n)"); n += 1 }
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        var moved: [String] = []
        do {
            for x in names {
                try FileManager.default.moveItem(atPath: paths.db.path + x, toPath: dir.appendingPathComponent(paths.db.lastPathComponent + x).path)
                moved.append(x)
            }
        } catch {
            putBack(moved, from: dir, paths)
            throw error
        }
        return dir
    }

    private static func putBack(_ names: [String], from dir: URL, _ paths: CorePaths) {
        for x in names { try? FileManager.default.moveItem(atPath: dir.appendingPathComponent(paths.db.lastPathComponent + x).path, toPath: paths.db.path + x) }
    }

    /// Put a daily copy in the database's place (the database closed). The copy is made and checked first; the
    /// backup itself is only read. If anything fails everything is where it was. Returns the folder with the old file.
    @discardableResult
    public static func restore(_ backup: URL, _ paths: CorePaths) throws -> URL? {
        try FileManager.default.createDirectory(at: paths.db.deletingLastPathComponent(), withIntermediateDirectories: true)
        let part = URL(fileURLWithPath: paths.db.path + ".restoring")
        defer { for x in ["", "-wal", "-shm"] { try? FileManager.default.removeItem(atPath: part.path + x) } }
        try copyDatabase(from: backup, to: part)
        try check(part)
        _ = try { try SummitCore(path: part.path) }()   // opens, and closes again
        for x in ["-wal", "-shm"] { try? FileManager.default.removeItem(atPath: part.path + x) }
        let old = try setAside(paths)
        do { try FileManager.default.moveItem(at: part, to: paths.db) } catch {
            if let old { putBack(["", "-wal", "-shm", "-journal"], from: old, paths) }
            throw error
        }
        return old
    }

    /// Before an import starts a new library: move the old daily copies to `before import <n>/`, where the daily
    /// rotation doesn't reach them.
    static func keepBackups(_ paths: CorePaths) throws {
        let all = backups(paths)
        guard !all.isEmpty else { return }
        var n = 1
        while exists(paths.backups.appendingPathComponent("before import \(n)").path) { n += 1 }
        let dir = paths.backups.appendingPathComponent("before import \(n)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        for b in all { try FileManager.default.moveItem(at: b.url, to: dir.appendingPathComponent(b.url.lastPathComponent)) }
    }

    /// The daily copy chosen in Settings to replace the library at the next launch (a file next to the database
    /// that names it).
    static func stagedFile(_ paths: CorePaths) -> URL { URL(fileURLWithPath: paths.db.path + ".restore") }

    public static func staged(_ paths: CorePaths) -> CoreBackup? {
        guard let name = try? String(contentsOf: stagedFile(paths), encoding: .utf8) else { return nil }
        return backups(paths).first { $0.id == name }
    }

    public static func stage(_ backup: CoreBackup?, _ paths: CorePaths) throws {
        if let backup { try backup.id.write(to: stagedFile(paths), atomically: true, encoding: .utf8) }
        else if exists(stagedFile(paths).path) { try FileManager.default.removeItem(at: stagedFile(paths)) }
    }

    /// At launch, before the database opens. The choice is dropped first: one that fails isn't tried at every launch.
    static func applyStaged(_ paths: CorePaths) throws {
        guard exists(stagedFile(paths).path) else { return }
        let b = staged(paths)
        try stage(nil, paths)
        if let b { try restore(b.url, paths) }
    }
}
