import Foundation
import SQLite3

/// Read-only fallback for when the running service predates the Perform endpoints (`/api/perform/*` → 404).
/// Resolves a track id to its file path / BPM / key straight from Summit's own database, opened **read-only**
/// (`SQLITE_OPEN_READONLY`), so Perform can load tracks on an older service. Cues are kept in UserDefaults until
/// the service has `/api/perform/cues`. Only used when the server is on this Mac.
public enum LocalLibraryFallback {
    /// Summit's database: `$SUMMIT_DB`, else `~/summit/data/summit.db`.
    public static var databaseURL: URL {
        if let p = ProcessInfo.processInfo.environment["SUMMIT_DB"], !p.isEmpty { return URL(fileURLWithPath: p) }
        return FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("summit/data/summit.db")
    }

    public static func track(_ id: String) -> PerformTrackInfo? {
        var db: OpaquePointer?
        guard sqlite3_open_v2(databaseURL.path, &db, SQLITE_OPEN_READONLY, nil) == SQLITE_OK, let db else {
            sqlite3_close(db); return nil
        }
        defer { sqlite3_close(db) }
        sqlite3_busy_timeout(db, 2000)
        var st: OpaquePointer?
        guard sqlite3_prepare_v2(db, "SELECT path, bpm, key FROM tracks WHERE id = ?", -1, &st, nil) == SQLITE_OK
        else { return nil }
        defer { sqlite3_finalize(st) }
        let transient = unsafeBitCast(-1, to: sqlite3_destructor_type.self)
        sqlite3_bind_text(st, 1, id, -1, transient)
        guard sqlite3_step(st) == SQLITE_ROW, let p = sqlite3_column_text(st, 0) else { return nil }
        let path = String(cString: p)
        let bpm = sqlite3_column_type(st, 1) == SQLITE_NULL ? nil : sqlite3_column_double(st, 1)
        let key = sqlite3_column_text(st, 2).map { String(cString: $0) }
        let cues = localCues(id)
        return PerformTrackInfo(id: id, path: path, exists: FileManager.default.isReadableFile(atPath: path),
                                bpm: (bpm ?? 0) > 0 ? bpm : nil, key: key,
                                cuePoint: cues.cuePoint, hotcues: cues.hotcues)
    }

    private static func cueKey(_ id: String) -> String { "perform.localCues.\(id)" }

    public static func localCues(_ id: String) -> PerformCues {
        guard let data = UserDefaults.standard.data(forKey: cueKey(id)),
              let c = try? JSONDecoder().decode(PerformCues.self, from: data)
        else { return PerformCues(cuePoint: nil, hotcues: Array(repeating: nil, count: 8)) }
        return c
    }

    public static func saveLocalCues(_ id: String, _ cues: PerformCues) {
        if let data = try? JSONEncoder().encode(cues) { UserDefaults.standard.set(data, forKey: cueKey(id)) }
    }
}
