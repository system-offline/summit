// [fixlib] QA bug 2: the analysis numbers the app shows must agree. The top bar's "N to analyze" (GET /api/pending),
// Settings › Analysis and Settings › Sound features all come from the same counts. A library where everything is
// analysed must show nothing to analyze, even when an old fingerprint of a now-missing file has no map point (the real
// library had exactly that: the top bar said "1 TO ANALYZE" while Settings said everything was done).
import Foundation
import PerformEngine
import SQLite3
import SummitKit
import Testing
@testable import SummitCoreKit

/// 10 library tracks, every analysis kind done, fingerprinted and on the map; plus one track whose file went missing
/// (fingerprint kept, no map point) and one hidden track.
private func analysedLibrary() throws -> (SummitCore, URL) {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("counts-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    let path = dir.appendingPathComponent("core.db").path
    let core = try SummitCore(path: path)
    var db: OpaquePointer?
    sqlite3_open(path, &db)
    defer { sqlite3_close(db) }
    func exec(_ sql: String) { sqlite3_exec(db, sql, nil, nil, nil) }
    exec("INSERT INTO watch_folders (path, added_at) VALUES ('/m', 0)")
    exec("INSERT OR REPLACE INTO map_spaces (space, label, kinds) VALUES ('clap', 'Sound', '[\"clap\"]')")
    for i in 0..<12 {
        let status = i == 10 ? "missing" : "ok"
        exec("INSERT INTO files (folder_id, path, path_key, size, mtime_ns, status, first_seen_at, last_seen_at) VALUES (1, '/m/\(i)', '/m/\(i)', 1, 1, '\(status)', 0, 0)")
        exec("INSERT INTO tracks (uid, file_id, title, artist, duration_ms, added_at, updated_at, hidden) VALUES ('t\(i)', \(i + 1), 'T\(i)', 'A', 300000, 0, 0, \(i == 11 ? 1 : 0))")
        exec("INSERT INTO embeddings (track_id, kind, model, dim, vec, updated_at) VALUES (\(i + 1), 'clap', 't', 2, X'0000803F00000000', 0)")
        if i != 10 { exec("INSERT INTO map_points (space, track_id, x, y, cluster, family) VALUES ('clap', \(i + 1), \(i), 0, 0, 0)") }
        for kind in ["beatgrid", "key", "waveform", "structure", "embed"] {
            exec("INSERT INTO analysis_state (track_id, kind, status, version) VALUES (\(i + 1), '\(kind)', '\(i == 3 && kind == "key" ? "failed" : "done")', 1)")
        }
    }
    return (core, dir)
}

/// What each place in the app shows, computed the way the app computes it.
private func shown(_ core: SummitCore) throws -> (topBar: Int, settings: AnalysisSummary, sound: [String: Int]) {
    let backend = CoreBackend(core: core)
    let pending = try backend.pending()
    let topBar = (pending["unanalyzed"] as? Int ?? 0) + (pending["unplaced"] as? Int ?? 0)
    let ml = (try NativeSoundServices(core: core, warm: false).mlStatus()["counts"] as? [String: Int]) ?? [:]
    let summary = AnalysisSummary(analysis: try core.status().analysis.counts, ml: ml)
    return (topBar, summary, ml)
}

@Test func analysisCountsAgreeOnAnAnalysedLibrary() throws {
    let (core, dir) = try analysedLibrary()
    defer { try? FileManager.default.removeItem(at: dir) }
    let s = try shown(core)
    print("analysed library: top bar \(s.topBar), settings \(s.settings), sound \(s.sound)")
    // Settings: 10 tracks (the missing and the hidden one aren't in the library), all analysed, one failed.
    #expect(s.settings.tracks == 10)
    #expect(s.settings.waiting == 0)
    #expect(s.settings.analysed == 10)
    #expect(s.settings.failed == 1)
    #expect(s.settings.idle)
    // Sound features counts the same tracks.
    #expect(s.sound["library"] == 10 && s.sound["embedded"] == 10, "\(s.sound)")
    #expect(s.sound["unplaced"] == 0, "a missing file's fingerprint isn't 'not on the map yet': \(s.sound)")
    // The top bar agrees: nothing to analyze.
    #expect(s.topBar == s.settings.todo)
    #expect(s.topBar == 0, "top bar would say \(s.topBar) to analyze while Settings says all \(s.settings.tracks) are done")
}

@Test func analysisCountsAgreeWhileWorkIsQueued() throws {
    let (core, dir) = try analysedLibrary()
    defer { try? FileManager.default.removeItem(at: dir) }
    var db: OpaquePointer?
    sqlite3_open(dir.appendingPathComponent("core.db").path, &db)
    // Two tracks changed on disk: every kind is queued again for them, fingerprints included.
    sqlite3_exec(db, "UPDATE analysis_state SET status = 'queued' WHERE track_id IN (1, 2)", nil, nil, nil)
    sqlite3_close(db)
    let s = try shown(core)
    #expect(s.settings.waiting == 2, "two tracks, not 2 × 5 items: \(s.settings)")
    #expect(s.settings.analysed == 8)
    #expect(s.topBar == s.settings.todo)
    #expect(s.topBar == 2, "the fingerprint queue is one of the kinds, not counted twice: \(s.topBar)")
}

/// The same invariant on a scratch copy of a real library database, when one is given:
/// `SUMMIT_TEST_CORE_COPY=/private/tmp/…/core.db swift test --filter analysisCountsAgreeOnARealCopy`. The file is
/// copied again before opening (opening may migrate it), so the given file isn't changed either. Never the real
/// ~/summit/data/summit-core.db.
@Test(.enabled(if: ProcessInfo.processInfo.environment["SUMMIT_TEST_CORE_COPY"] != nil))
func analysisCountsAgreeOnARealCopy() throws {
    let src = URL(fileURLWithPath: ProcessInfo.processInfo.environment["SUMMIT_TEST_CORE_COPY"]!)
    #expect(!src.path.hasSuffix("summit/data/summit-core.db"), "use a scratch copy")
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("counts-real-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: dir) }
    let copy = dir.appendingPathComponent("core.db")
    try FileManager.default.copyItem(at: src, to: copy)
    let core = try SummitCore(path: copy.path)
    let s = try shown(core)
    print("real copy: top bar \(s.topBar), settings \(s.settings), sound \(s.sound)")
    #expect(s.topBar == s.settings.todo)
    #expect(s.sound["embedded"] ?? 0 <= s.sound["library"] ?? 0, "\(s.sound)")
    if s.settings.waiting == 0 && s.settings.fingerprinted == s.settings.tracks {
        #expect(s.topBar == 0, "everything is analysed, but the top bar says \(s.topBar) to analyze: \(s.sound)")
    }
}

