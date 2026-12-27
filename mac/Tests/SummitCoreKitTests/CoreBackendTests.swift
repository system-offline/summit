import Observation
// The app's stores running on Summit's own database (CoreBackend), built from a synthetic copy of the old
// summit.db in a temp directory. No server: every path is answered in-process (or is `notAvailable`).
import Foundation
import PerformEngine
import SQLite3
import SummitKit
import Testing
@testable import SummitCoreKit

// MARK: - a legacy database (the Python app's schema, the parts the import reads)

func makeLegacy(_ path: String) {
    var db: OpaquePointer?
    sqlite3_open(path, &db)
    defer { sqlite3_close(db) }
    let sql = """
    CREATE TABLE tracks (id TEXT PRIMARY KEY, path TEXT UNIQUE NOT NULL, hash TEXT, artist TEXT, title TEXT, album TEXT, genre TEXT,
      duration REAL, format TEXT, size INTEGER, mtime REAL, bpm REAL, key TEXT, audition REAL, added_at REAL, missing INTEGER DEFAULT 0, year INTEGER);
    CREATE TABLE layouts (space TEXT, track_id TEXT, x REAL, y REAL, cluster INTEGER, family INTEGER, PRIMARY KEY (space, track_id));
    CREATE TABLE playlists (id INTEGER PRIMARY KEY, name TEXT, kind TEXT DEFAULT 'playlist', data TEXT, created_at REAL, updated_at REAL, version INTEGER DEFAULT 0, folder_id INTEGER);
    CREATE TABLE playlist_tracks (playlist_id INTEGER, position INTEGER, track_id TEXT, PRIMARY KEY (playlist_id, position));
    CREATE TABLE folders (id INTEGER PRIMARY KEY, name TEXT, parent_id INTEGER, created_at REAL, updated_at REAL);
    CREATE TABLE likes (track_id TEXT PRIMARY KEY, created_at REAL);
    CREATE TABLE rb_tracks (track_id TEXT PRIMARY KEY, attrs TEXT);
    INSERT INTO folders VALUES (5, 'Gigs', NULL, 0, 0);
    INSERT INTO playlists VALUES (9, 'Warmup', 'playlist', NULL, 0, 0, 3, 5);
    INSERT INTO playlist_tracks VALUES (9, 0, 't1'), (9, 1, 't0');
    INSERT INTO likes VALUES ('t2', 5);
    INSERT INTO rb_tracks VALUES ('t0', '{"AverageBpm": "126.00", "Tonality": "5A"}');
    """
    sqlite3_exec(db, sql, nil, nil, nil)
    for i in 0..<5 {
        sqlite3_exec(db, "INSERT INTO tracks VALUES ('t\(i)', '/nowhere/Artist/Album/0\(i) Song \(i).mp3', 'h\(i)', 'Artist \(i)', 'Song \(i)', 'Album', 'House', 200, 'mp3', 1, 1700000000, 120, '8A', 10, \(1_700_000_000 + i), 0, 2020)", nil, nil, nil)
        sqlite3_exec(db, "INSERT INTO layouts VALUES ('clap', 't\(i)', \(i), 1, 2, 0)", nil, nil, nil)
    }
}

/// A temp dir with a legacy db, imported into a core db; the API client the backend gets installed on.
@MainActor func setup() throws -> (URL, CoreModel, APIClient) {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("corekit-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    makeLegacy(dir.appendingPathComponent("summit.db").path)
    let paths = CorePaths(db: dir.appendingPathComponent("summit-core.db"), legacy: dir.appendingPathComponent("summit.db"),
                          libraryRoot: "/nowhere", backups: dir.appendingPathComponent("backups/core"))
    return (dir, CoreModel(paths: paths), APIClient())
}

@Suite(.serialized) @MainActor struct CoreBackendTests {
    /// [swshell] "Back up now" replaces the waiting 6-hour check instead of adding one more endless chain.
    @Test func oneBackupCheckWaitsHoweverOftenYouBackUp() async throws {
        let (dir, m, api) = try setup()
        defer { try? FileManager.default.removeItem(at: dir) }
        await m.start(api: api)
        m.backupIfDue(force: true)
        let first = try #require(m.backupTimer)
        m.backupIfDue(force: true)
        #expect(first.isCancelled && m.backupTimer?.isCancelled == false)
        m.backupTimer?.cancel()
    }

    /// [swshell] The 3-second poll publishes nothing when the status is the same, and finds that out without JSON.
    @Test func unchangedStatusIsNotPublished() async throws {
        let (dir, m, api) = try setup()
        defer { m.stop(); try? FileManager.default.removeItem(at: dir) }
        await m.start(api: api)
        // The first scan and its counts have settled: the same twice, 0.3 s apart, nothing running.
        var before: CoreStatus?
        for _ in 0..<40 {
            await m.refresh(light: true)
            if let now = m.status, now == before, !now.scan.running, !now.analysis.running { break }
            before = m.status
            try await Task.sleep(for: .milliseconds(300))
        }
        let st = try #require(m.status)
        let hits = Hits()
        withObservationTracking { _ = m.status } onChange: { hits.n += 1 }
        for _ in 0..<3 { await m.refresh(light: true) }
        #expect(m.status == st && hits.n == 0, "an unchanged poll re-rendered Settings")
        var other = st; other.counts.tracks += 1
        #expect(other != st)
        func ms(_ f: () -> Bool) -> Double { let t = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID); for _ in 0..<200 { _ = f() }; return Double(clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID) - t) / 200e6 }
        let enc = JSONEncoder(); enc.outputFormatting = .sortedKeys
        let old = ms { (try? enc.encode(st)) != (try? enc.encode(m.status)) }, new = ms { st != m.status }
        print(String(format: "core status compare: JSON %.4f ms, values %.4f ms", old, new))
        #expect(new < old / 5)
    }
    private final class Hits: @unchecked Sendable { var n = 0 }

    @Test func pathsNeverTheRealDatabaseInTests() {
        // Snapshot / UI-test mode without SUMMIT_CORE_DB: a temp copy of the real database, never the real one.
        #expect(CorePaths.resolve(env: ["SUMMIT_ROOT": "/nowhere-\(UUID().uuidString)"], testMode: true) == nil, "nothing to copy")
        let p = CorePaths.resolve(env: ["SUMMIT_CORE_DB": "/tmp/x/summit-core.db"], testMode: true)
        #expect(p?.db.path == "/tmp/x/summit-core.db")
        #expect(p?.legacy.path == "/tmp/x/summit.db")
        #expect(p?.backups.path == "/tmp/x/backups/core")
        let real = CorePaths.resolve(env: ["SUMMIT_ROOT": "/r"], testMode: false)
        #expect(real?.db.path == "/r/data/summit-core.db")
    }

    @Test func firstRunImportsACopyAndTheStoresReadTheCore() async throws {
        let (dir, core, api) = try setup()
        defer { core.stop(); try? FileManager.default.removeItem(at: dir) }
        let legacyBefore = try Data(contentsOf: dir.appendingPathComponent("summit.db"))
        core.analysisEnabled = false
        await core.start(api: api)
        #expect(core.phase == .ready)
        #expect(core.importedThisLaunch)
        #expect(try Data(contentsOf: dir.appendingPathComponent("summit.db")) == legacyBefore, "the old database is never written")

        let lib = LibraryStore(api: api)
        await lib.load()
        #expect(lib.state == .loaded)
        #expect(lib.tracks.count == 5)
        #expect(lib.track(id: "t0")?.bpm == 126, "rekordbox's BPM is the active value")
        #expect(lib.track(id: "t0")?.key == "5A")
        #expect(lib.liked == ["t2"])
        #expect(lib.spaces["clap"]?.x.count == 5)

        let pls = PlaylistStore(api: api)
        await pls.reload()
        let warm = try #require(pls.playlists.first { $0.name == "Warmup" })
        #expect(warm.ids == ["t1", "t0"])
        #expect(pls.folders.first?.name == "Gigs")
        #expect(warm.folder == pls.folders.first?.id)

        // Edits go to the core; undo works; a stale base is a conflict.
        let um = UndoManager(); um.groupsByEvent = false
        pls.undoManager = um
        pls.rename(warm.id, to: "Warm")
        pls.setTracks(warm.id, ["t3", "t1", "t0"])
        await pls.settle()
        let fresh = try JSONDecoder().decode([Playlist].self, from: core.backend!.ok("app.playlists"))
        #expect(fresh.first { $0.id == warm.id }?.name == "Warm")
        #expect(fresh.first { $0.id == warm.id }?.ids == ["t3", "t1", "t0"])
        um.undo()
        await pls.settle()
        let undone = try JSONDecoder().decode([Playlist].self, from: core.backend!.ok("app.playlists"))
        #expect(undone.first { $0.id == warm.id }?.ids == ["t1", "t0"])
        do {
            _ = try await api.updatePlaylist(warm.id, name: "x", base: 1)
            Issue.record("expected a conflict")
        } catch let e as SummitError { #expect(e == .conflict) }

        let nid = await pls.create(name: "New", ids: ["t4"], announce: false)
        #expect(nid != nil)
        let fid = await pls.createFolder(name: "Sub", parent: warm.folder, undoable: false)
        #expect(fid != nil)

        // P33: Delete and Undo give a playlist and a folder the ids they had (exports remember playlists by them).
        let again = try #require(nid)
        pls.delete(again, announce: false); um.undo(); await pls.settle()
        #expect(try JSONDecoder().decode([Playlist].self, from: core.backend!.ok("app.playlists")).first { $0.name == "New" }?.id == again)
        let sub = try #require(fid)
        pls.deleteFolder(sub, announce: false); um.undo(); await pls.settle()
        #expect(pls.folders.contains { $0.id == sub && $0.name == "Sub" })

        // Likes, plays, Perform resolve + cues, track info.
        lib.setLiked("t0", true, undoable: false)
        try await Task.sleep(for: .milliseconds(200))
        let liked = (try core.backend!.json("app.library") as? [String: Any])?["liked"] as? [String]
        #expect(liked?.first == "t0")
        try await api.reportPlay(id: "t0", secs: 31)
        let info = try await api.performTrack("t0")
        #expect(info.bpm == 126)
        #expect(info.exists == false)
        _ = try await api.savePerformCues("t0", PerformCues(cuePoint: 2.5, hotcues: [nil, 8, nil, nil, nil, nil, nil, nil]))
        #expect(try await api.performCues("t0").hotcues[1] == 8)
        let ti = try await api.trackInfo(index: 0)
        #expect(ti.track.file?.hasSuffix("00 Song 0.mp3") == true)

        let hits = try await api.search("song 3", mode: .name)
        #expect(hits.map(\.i) == [3])

        // The retired helper's paths are not served, and nothing is sent anywhere.
        do {
            let _: JSONValue = try await api.get("/api/rekordbox/health")
            Issue.record("expected notAvailable")
        } catch let e as SummitError { #expect(e == .notAvailable("/api/rekordbox/health")) }
    }

    /// Tools › Library update and Loudness are answered from the core (no helper).
    @Test func toolsPathsAreNative() async throws {
        let (dir, core, api) = try setup()
        defer { core.stop(); try? FileManager.default.removeItem(at: dir) }
        core.analysisEnabled = false
        await core.start(api: api)
        let v = try await api.version()
        #expect(v.version.hasPrefix("Summit for Mac"))
        let p = try await api.pending()
        #expect(p.new == 0)
        #expect(p.job.running == false || p.job.stage == "scan")
        let l = try await api.loudness()
        #expect(l.total == 5)
        #expect(l.measured + l.pending == 5)
        let o = try await api.loudnessOutliers("quiet")
        #expect(o.ids.count <= 5)
        do {
            let _: Loudness = try await api.get("/api/loudness/outliers", query: ["which": "x"])
            Issue.record("expected 400")
        } catch let e as SummitError { if case .http(400, _) = e {} else { Issue.record("\(e)") } }
    }

    /// Existing users who had the helper's phone sync (lan.json, enabled) get built-in phone sync on, Tailscale
    /// port included; everyone else stays off; a saved choice always wins.
    @Test func phoneSyncMigratesFromTheHelper() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("lanmig-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        #expect(NativeServices.migrated(dataDir: dir) == nil, "no lan.json: off")
        try Data(#"{"enabled": false, "code": "1234", "devices": {}}"#.utf8).write(to: dir.appendingPathComponent("lan.json"))
        #expect(NativeServices.migrated(dataDir: dir) == nil, "helper's Wi-Fi was off: off")
        try Data(#"{"enabled": true, "code": "1234", "devices": {}}"#.utf8).write(to: dir.appendingPathComponent("lan.json"))
        #expect(NativeServices.migrated(dataDir: dir) == NSSettings(phone: true))
    }

    /// The seam: any SoundServices plugs in without the screens noticing (uids in, indices out).
    @Test func soundServicesSeam() async throws {
        struct Native: SoundServices {
            var providerName: String { "Summit" }
            func vibeSearch(_ q: String, n: Int, mode: SearchMode) async throws -> [SoundHit] { [SoundHit(uid: "t2", score: 0.9)] }
            func similar(to uid: String, k: Int, space: String) async throws -> [String] { uid == "t0" ? ["t1", "nope"] : [] }
            func suggest(for uids: [String], k: Int, space: String) async throws -> [String] { ["t4"] }
            func discover(space: String, n: Int, exclude: [String]) async throws -> DiscoverPicks {
                DiscoverPicks(far: ["t3"], near: ["t1"], basisKind: "liked", basisTracks: ["t2"], plays: 0, days: 30)
            }
        }
        let (dir, core, api) = try setup()
        defer { core.stop(); try? FileManager.default.removeItem(at: dir) }
        core.analysisEnabled = false
        await core.start(api: api)
        core.backend!.sound = Native()
        let lib = LibraryStore(api: api)
        await lib.load()
        #expect(try await api.search("warm", mode: .vibe).map { lib.tracks[$0.i].id } == ["t2"])
        #expect(try await api.neighbors(of: lib.index(of: "t0")!).map { lib.tracks[$0].id } == ["t1"])
        #expect(try await api.suggest(ids: ["t0"]).map { lib.tracks[$0].id } == ["t4"])
    }

    @Test func dailyBackupsKeepSeven() async throws {
        let (dir, core, api) = try setup()
        defer { core.stop(); try? FileManager.default.removeItem(at: dir) }
        core.analysisEnabled = false
        await core.start(api: api)
        let b = try #require(core.paths?.backups)
        // The test library is imported in the background (at background QoS): wait for its 5 tracks before backing up.
        func trackCount() -> Int32 {
            var h: OpaquePointer?
            guard sqlite3_open_v2(core.paths!.db.path, &h, SQLITE_OPEN_READONLY, nil) == SQLITE_OK else { return 0 }
            defer { sqlite3_close(h) }
            var q: OpaquePointer?
            guard sqlite3_prepare_v2(h, "SELECT COUNT(*) FROM tracks", -1, &q, nil) == SQLITE_OK else { return 0 }
            defer { sqlite3_finalize(q) }
            return sqlite3_step(q) == SQLITE_ROW ? sqlite3_column_int(q, 0) : 0
        }
        for _ in 0..<200 where trackCount() < 5 { try await Task.sleep(for: .milliseconds(25)) }
        try FileManager.default.createDirectory(at: b, withIntermediateDirectories: true)
        for d in 1...9 { FileManager.default.createFile(atPath: b.appendingPathComponent(String(format: "summit-core-2026-11-%02d.db", d)).path, contents: Data()) }
        #expect(CoreModel.backup(paths: core.paths!, backend: core.backend!, force: false) == nil)
        let files = try FileManager.default.contentsOfDirectory(atPath: b.path).sorted()
        #expect(files.count == 7)
        #expect(files.last == "summit-core-\(CoreModel.dayFormat.string(from: Date())).db")
        // The copy is a database with the library in it.
        var db: OpaquePointer?
        sqlite3_open_v2(b.appendingPathComponent(files.last!).path, &db, SQLITE_OPEN_READONLY, nil)
        var st: OpaquePointer?
        sqlite3_prepare_v2(db, "SELECT COUNT(*) FROM tracks", -1, &st, nil)
        sqlite3_step(st)
        #expect(sqlite3_column_int(st, 0) == 5)
        sqlite3_finalize(st); sqlite3_close(db)
    }
}
