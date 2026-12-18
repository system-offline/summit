// NativeSoundServices (Native ML agent): similar / suggest / Discover / map placement answered in-process by
// perform/ml through sc_call("ml.*"), on a synthetic core database. No helper, no Python, no models needed.
import Foundation
import PerformEngine
import SQLite3
import SummitKit
import Testing
@testable import SummitCoreKit

private func mlLibrary() throws -> (SummitCore, URL) {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("ml-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    let path = dir.appendingPathComponent("core.db").path
    let core = try SummitCore(path: path)
    var db: OpaquePointer?
    sqlite3_open(path, &db)
    defer { sqlite3_close(db) }
    func exec(_ sql: String) { sqlite3_exec(db, sql, nil, nil, nil) }
    func blob(_ v: [Float]) -> String { v.map { String(format: "%08x", $0.bitPattern.littleEndian.byteSwapped) }.joined() }
    exec("INSERT INTO watch_folders (path, added_at) VALUES ('/m', 0)")
    exec("INSERT OR REPLACE INTO map_spaces (space, label, kinds) VALUES ('combined', 'Combined', '[\"clap\",\"effnet\"]')")
    for i in 0..<60 {
        let k = i / 20
        exec("INSERT INTO files (folder_id, path, path_key, size, mtime_ns, status, first_seen_at, last_seen_at) VALUES (1, '/m/\(i)', '/m/\(i)', 1, 1, 'ok', 0, 0)")
        exec("INSERT INTO tracks (uid, file_id, title, artist, duration_ms, added_at, updated_at) VALUES ('t\(i)', \(i + 1), 'T\(i)', 'A', 300000, 0, 0)")
        var clap = [Float](repeating: 0, count: 8); clap[k] = 1; clap[7] = Float(i % 5) * 0.05
        var eff = [Float](repeating: 0, count: 4); eff[k] = 1; eff[3] = Float(i % 3) * 0.05
        exec("INSERT INTO embeddings (track_id, kind, model, dim, vec, updated_at) VALUES (\(i + 1), 'clap', 't', 8, X'\(blob(clap))', 0)")
        exec("INSERT INTO embeddings (track_id, kind, model, dim, vec, updated_at) VALUES (\(i + 1), 'effnet', 't', 4, X'\(blob(eff))', 0)")
        if i % 20 != 19 {
            exec("INSERT INTO map_points (space, track_id, x, y, cluster, family) VALUES ('combined', \(i + 1), \(Double(k) * 5), 0, \(k), \(k))")
        }
    }
    exec("INSERT INTO plays (track_id, at, client) VALUES (1, \(Int(Date().timeIntervalSince1970 * 1000)), 'mac')")
    return (core, dir)
}

@Test func nativeSoundServicesAnswerInProcess() async throws {
    let (core, dir) = try mlLibrary()
    defer { try? FileManager.default.removeItem(at: dir) }
    let s = NativeSoundServices(core: core, warm: false)
    #expect(s.providerName == "Summit")

    let sim = try await s.similar(to: "t25", k: 5, space: "combined")
    #expect(sim.count == 5)
    #expect(sim.allSatisfy { (20..<40).contains(Int($0.dropFirst())!) })

    let sug = try await s.suggest(for: ["t41", "t42"], k: 3, space: "combined")
    #expect(sug.allSatisfy { (40..<60).contains(Int($0.dropFirst())!) })

    let d = try await s.discover(space: "combined", n: 4, exclude: [])
    #expect(d.basisKind == "plays")
    #expect(d.near.count == 4)

    // the three tracks without a map point are placed in their own cluster; nothing else moves
    let placed = try await s.layoutNewTracks()
    #expect(placed["combined"] == 3)
    let st = try s.mlStatus()
    #expect((st["python"] as? Bool) == false)
    let why = try s.mlTrack("t19")
    let p = ((why["map"] as? [String: Any])?["combined"] as? [String: Any])?["point"] as? [String: Any]
    #expect((p?["cluster"] as? Int) == 0)

    s.setPaused(true)
    #expect((try s.mlStatus()["paused"] as? Bool) == true)
    s.setPaused(false)
}
