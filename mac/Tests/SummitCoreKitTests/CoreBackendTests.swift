// The app's stores running on Summit's own database (CoreBackend), built from a synthetic copy of the old
// summit.db in a temp directory, with a mock Summit helper (or none).
import Foundation
import PerformEngine
import SQLite3
import SummitKit
import Testing
@testable import SummitCoreKit

// MARK: - a mock helper (the Python service)

final class HelperMock: URLProtocol, @unchecked Sendable {
    static let lock = NSLock()
    nonisolated(unsafe) static var down = false
    nonisolated(unsafe) static var handler: ((URLRequest) -> (Int, Data))?
    nonisolated(unsafe) static var log: [URLRequest] = []
    static func reset(down: Bool = false, _ h: ((URLRequest) -> (Int, Data))? = nil) { lock.withLock { self.down = down; handler = h; log = [] } }
    static var requests: [URLRequest] { lock.withLock { log } }
    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        var r = request
        if r.httpBody == nil, let s = r.httpBodyStream {
            s.open(); var d = Data(); var buf = [UInt8](repeating: 0, count: 4096)
            while s.hasBytesAvailable { let n = s.read(&buf, maxLength: 4096); if n <= 0 { break }; d.append(buf, count: n) }
            s.close(); r.httpBody = d
        }
        let (down, h) = Self.lock.withLock { Self.log.append(r); return (Self.down, Self.handler) }
        if down { client?.urlProtocol(self, didFailWithError: URLError(.cannotConnectToHost)); return }
        let (code, data) = h?(r) ?? (404, Data("{}".utf8))
        client?.urlProtocol(self, didReceive: HTTPURLResponse(url: r.url!, statusCode: code, httpVersion: nil, headerFields: nil)!, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: data)
        client?.urlProtocolDidFinishLoading(self)
    }
    override func stopLoading() {}
}

func mockAPI() -> APIClient {
    let cfg = URLSessionConfiguration.ephemeral
    cfg.protocolClasses = [HelperMock.self]
    return APIClient(base: URL(string: "http://helper.test/")!, configuration: cfg)
}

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

/// A temp dir with a legacy db, imported into a core db; the backend installed on a mock-helper API client.
@MainActor func setup() throws -> (URL, CoreModel, APIClient) {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("corekit-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    makeLegacy(dir.appendingPathComponent("summit.db").path)
    let paths = CorePaths(db: dir.appendingPathComponent("summit-core.db"), legacy: dir.appendingPathComponent("summit.db"),
                          libraryRoot: "/nowhere", backups: dir.appendingPathComponent("backups/core"))
    return (dir, CoreModel(paths: paths), mockAPI())
}

@Suite(.serialized) @MainActor struct CoreBackendTests {
    @Test func pathsNeverTheRealDatabaseInTests() {
        #expect(CorePaths.resolve(env: [:], testMode: true) == nil)
        #expect(CorePaths.resolve(env: ["SUMMIT_SERVER": "http://127.0.0.1:8829/"], testMode: false) == nil)
        #expect(CorePaths.resolve(env: ["SUMMIT_CORE": "0"], testMode: false) == nil)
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
        HelperMock.reset(down: true)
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

        // Name search works without the helper; vibe search says it needs the helper.
        let hits = try await api.search("song 3", mode: .name)
        #expect(hits.map(\.i) == [3])
        let both = try await api.search("song 3", mode: .both)
        #expect(both.map(\.i) == [3], "by name until the helper is back")
        do {
            _ = try await api.search("dark", mode: .vibe)
            Issue.record("expected the helper message")
        } catch let e as SummitError { #expect(e.message.contains("Summit helper")) }
        do {
            _ = try await api.neighbors(of: 0)
            Issue.record("expected the helper message")
        } catch let e as SummitError { #expect(e.message.contains("Summit helper")) }
    }

    @Test func helperIndicesAreTranslated() async throws {
        let (dir, core, api) = try setup()
        defer { core.stop(); try? FileManager.default.removeItem(at: dir) }
        // The helper lists the tracks in another order (t4, t3, …) and answers with its own indices.
        HelperMock.reset { r in
            switch r.url!.path {
            case "/api/library":
                return (200, Data(#"{"tracks":[{"id":"t4"},{"id":"t3"},{"id":"t2"},{"id":"t1"},{"id":"t0"}],"rbPlaylists":[],"rekordbox":null,"playlists":[],"folders":[],"liked":["t2"]}"#.utf8))
            case "/api/neighbors":
                #expect(r.url!.query?.contains("i=4") == true, "core index 0 (t0) is the helper's 4")
                return (200, Data("[0, 1]".utf8))
            case "/api/search": return (200, Data(#"[{"i": 4, "score": 1.0}]"#.utf8))
            default: return (404, Data("{}".utf8))
            }
        }
        core.analysisEnabled = false
        await core.start(api: api)
        let lib = LibraryStore(api: api)
        await lib.load()
        let n = try await api.neighbors(of: 0)
        #expect(n.map { lib.tracks[$0].id } == ["t4", "t3"])
        let s = try await api.search("x", mode: .vibe)
        #expect(s.map { lib.tracks[$0.i].id } == ["t0"])
    }

    /// The seam: a native SoundServices replaces the helper without the screens noticing (uids in, indices out).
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
        HelperMock.reset(down: true)
        core.analysisEnabled = false
        await core.start(api: api)
        core.backend!.sound = Native()
        let lib = LibraryStore(api: api)
        await lib.load()
        #expect(try await api.search("warm", mode: .vibe).map { lib.tracks[$0.i].id } == ["t2"])
        #expect(try await api.neighbors(of: lib.index(of: "t0")!).map { lib.tracks[$0].id } == ["t1"])
        #expect(try await api.suggest(ids: ["t0"]).map { lib.tracks[$0].id } == ["t4"])
        #expect(!HelperMock.requests.contains { $0.url!.path != "/api/library" }, "no helper call for sound features")
    }

    @Test func dailyBackupsKeepSeven() async throws {
        let (dir, core, api) = try setup()
        defer { core.stop(); try? FileManager.default.removeItem(at: dir) }
        HelperMock.reset(down: true)
        core.analysisEnabled = false
        await core.start(api: api)
        let b = try #require(core.paths?.backups)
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

    @Test func phoneBridgePullsAndOnlyPushesWhenAllowed() async throws {
        let (dir, core, api) = try setup()
        defer { core.stop(); try? FileManager.default.removeItem(at: dir) }
        // The helper (phone side): the Warmup playlist (legacy 9) changed (version 4), a new playlist, t3 liked.
        let helperLib = #"""
        {"tracks":[], "rbPlaylists":[], "rekordbox":null,
         "playlists":[{"id":9,"name":"Warmup (phone)","kind":"playlist","data":null,"ids":["t0","t4"],"version":4,"folder":5},
                      {"id":20,"name":"From phone","kind":"playlist","data":null,"ids":["t2"],"version":1,"folder":null}],
         "folders":[{"id":5,"name":"Gigs","parent":null}],
         "liked":["t2","t3"]}
        """#
        HelperMock.reset { r in
            if r.httpMethod == "GET", r.url!.path == "/api/library" { return (200, Data(helperLib.utf8)) }
            if r.httpMethod == "PUT" { return (200, Data(#"{"id":20,"name":"x","kind":"playlist","ids":[],"version":2}"#.utf8)) }
            if r.httpMethod == "POST", r.url!.path == "/api/playlists" { return (200, Data(#"{"id":21,"version":1}"#.utf8)) }
            if r.httpMethod == "POST", r.url!.path == "/api/likes" { return (200, Data(#"{"id":"t0","liked":true}"#.utf8)) }
            return (404, Data("{}".utf8))
        }
        core.analysisEnabled = false
        await core.start(api: api)
        let bridge = HelperBridge(backend: core.backend!)
        #expect(bridge.push == false)
        await bridge.sync()
        #expect(bridge.lastError == nil)
        let pls = try JSONDecoder().decode([Playlist].self, from: core.backend!.ok("app.playlists"))
        #expect(pls.first { $0.name == "Warmup (phone)" }?.ids == ["t0", "t4"], "a phone edit comes in")
        #expect(pls.contains { $0.name == "From phone" }, "a playlist made on the phone comes in")
        let liked = (try core.backend!.json("app.library") as? [String: Any])?["liked"] as? [String] ?? []
        #expect(Set(liked) == ["t2", "t3"])
        #expect(!HelperMock.requests.contains { $0.httpMethod != "GET" }, "push off: nothing is written to the helper")

        // A Mac edit with push off stays on the Mac; with push on it is sent.
        _ = try core.backend!.ok("app.playlist.create", ["name": "Mac only", "ids": ["t1"]])
        await bridge.sync()
        #expect(!HelperMock.requests.contains { $0.httpMethod != "GET" })
        bridge.push = true
        await bridge.sync()
        #expect(HelperMock.requests.contains { $0.httpMethod == "POST" && $0.url!.path == "/api/playlists" })
    }
}
