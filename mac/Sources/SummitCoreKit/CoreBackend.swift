// The Mac app's data source on Summit's own database (perform/core, `SummitCore`).
//
// The SummitKit stores (LibraryStore, PlaylistStore, PlayerStore, ArtCache, the Perform model …) talk to the API
// paths the Python service has always served. `CoreBackend` is installed on the `APIClient` (`api.install(local:)`)
// and answers the paths the core owns in-process, in the service's JSON shapes (summit_core::compat, `app.*`
// methods), so screens keep their models and only the source of the data changes:
//
//   core (in-process)            /api/library, /api/playlists[/id], /api/folders[/id], /api/likes, /api/plays,
//                                /api/clusters, /api/track/info, /api/perform/{track,cues,genres}, /art/{id},
//                                /api/search?mode=name (and the name half of the others when the helper is down)
//   helper (Python, remapped)    /api/search (vibe), /api/neighbors, /api/suggest, /api/discover,
//                                /api/rekordbox/tagging: their track indices are translated between the helper's
//                                track order and the core's
//   helper (as is)               everything else (device sync, rekordbox via rbguard, Wi-Fi/phone admin, loudness
//                                jobs, library update/map layout, streaming)
//
// When the helper isn't running, its paths fail with a plain "needs the Summit helper" message instead of a
// connection error; everything the core serves keeps working.
import CoreGraphics
import Foundation
import ImageIO
import PerformEngine
import SummitKit
import UniformTypeIdentifiers

public final class CoreBackend: LocalRoutes, @unchecked Sendable {
    public let core: SummitCore
    /// The Summit helper (the Python service) without this data source.
    public let helper: APIClient
    /// Called after the core changed playlists / folders / likes (the phone bridge pushes them).
    public var onLocalEdit: (@Sendable (LocalEdit) -> Void)?

    public enum LocalEdit: Sendable {
        case playlist(Int), playlistDeleted(Int, legacy: Int?), folder(Int), folderDeleted(Int, legacy: Int?), like(String, Bool)
    }

    private let lock = NSLock()
    /// Track uids in the order of the last `/api/library` served (index = `Track.index`).
    private var order: [String] = []
    private var orderIndex: [String: Int] = [:]
    private var artIDs: [String: Int64] = [:]
    /// The helper's track order (its indices) and its rekordbox parts, from its own `/api/library`.
    private var helperOrder: [String]?
    private var helperIndex: [String: Int] = [:]
    private var helperRB: (playlists: Any, status: Any)?

    public init(core: SummitCore, helper: APIClient) {
        self.core = core
        self.helper = helper
    }

    // MARK: core calls

    /// The `ok` value's JSON bytes of a method call (no re-encoding), or a SummitError.
    public func ok(_ method: String, _ params: [String: Any] = [:]) throws -> Data {
        let p = try JSONSerialization.data(withJSONObject: params)
        let data: Data
        do { data = try core.callRaw(method, String(decoding: p, as: UTF8.self)) } catch {
            throw SummitError.other("Summit's library database: \(error)")
        }
        let head = Data("{\"ok\":".utf8)
        if data.starts(with: head), data.last == UInt8(ascii: "}") {
            return data.subdata(in: (data.startIndex + head.count)..<(data.endIndex - 1))
        }
        let msg = ((try? JSONSerialization.jsonObject(with: data)) as? [String: Any])?["error"] as? String ?? "no reply"
        if msg.hasPrefix("404: ") { throw SummitError.http(status: 404, detail: String(msg.dropFirst(5))) }
        if msg.hasPrefix("400: ") { throw SummitError.http(status: 400, detail: String(msg.dropFirst(5))) }
        throw SummitError.other("Summit's library database: \(msg)")
    }

    public func json(_ method: String, _ params: [String: Any] = [:]) throws -> Any {
        try JSONSerialization.jsonObject(with: ok(method, params), options: [.fragmentsAllowed])
    }

    private static func encode(_ v: Any) throws -> Data { try JSONSerialization.data(withJSONObject: v, options: [.fragmentsAllowed]) }

    private func body(_ b: Data?) -> [String: Any] {
        guard let b, let o = (try? JSONSerialization.jsonObject(with: b)) as? [String: Any] else { return [:] }
        return o
    }

    // MARK: LocalRoutes

    public func helperUnavailable(_ path: String) -> SummitError {
        .other(Self.helperMessage(for: path))
    }

    public static func helperMessage(for path: String) -> String {
        let what: String
        switch path {
        case _ where path.hasPrefix("/api/search"): what = "Searching by sound (a vibe)"
        case _ where path.hasPrefix("/api/discover"), _ where path.hasPrefix("/api/neighbors"), _ where path.hasPrefix("/api/suggest"):
            what = "Discover and similar tracks"
        case _ where path.hasPrefix("/api/sync"), _ where path.hasPrefix("/api/lan"): what = "Syncing to the phone"
        case _ where path.hasPrefix("/api/rekordbox"): what = "rekordbox tools"
        case _ where path.hasPrefix("/api/pending"), _ where path.hasPrefix("/api/update"):
            what = "Laying out new tracks on the sound map"
        case _ where path.hasPrefix("/api/loudness"): what = "Loudness tools"
        default: what = "This"
        }
        return "\(what) needs the Summit helper (the Python service), which isn't running. Start it in Settings › Service; your library, playlists and Perform work without it."
    }

    public func respond(_ method: String, _ path: String, query: [String: String], body raw: Data?) async throws -> Data? {
        let parts = path.split(separator: "/").map(String.init)   // ["api", "playlists", "12"]
        let b = body(raw)
        let a = parts.first == "api" ? Array(parts.dropFirst()) : parts
        let s0 = a.first ?? "", s1 = a.count > 1 ? a[1] : "", s2 = a.count > 2 ? a[2] : ""
        switch (method, a.count, s0, s1) {
        case ("GET", 1, "library", _):
            return try await library()
        case ("GET", 1, "playlists", _):
            return try ok("app.playlists")
        case ("POST", 1, "playlists", _):
            let d = try ok("app.playlist.create", b)
            if let id = (try? JSONSerialization.jsonObject(with: d) as? [String: Any])?["id"] as? Int { onLocalEdit?(.playlist(id)) }
            return d
        case ("PUT", 2, "playlists", let id):
            guard let id = Int(id) else { return nil }
            var p = b; p["id"] = id
            let d = try ok("app.playlist.update", p)
            if let o = try? JSONSerialization.jsonObject(with: d) as? [String: Any], o["conflict"] as? Bool == true { throw SummitError.conflict }
            onLocalEdit?(.playlist(id))
            return d
        case ("DELETE", 2, "playlists", let id):
            guard let id = Int(id) else { return nil }
            let legacy = legacyID(playlist: id)
            let d = try ok("app.playlist.delete", ["id": id])
            onLocalEdit?(.playlistDeleted(id, legacy: legacy))
            return d
        case ("GET", 1, "folders", _):
            return try ok("app.folders")
        case ("POST", 1, "folders", _):
            let d = try ok("app.folder.create", b)
            if let id = (try? JSONSerialization.jsonObject(with: d) as? [String: Any])?["id"] as? Int { onLocalEdit?(.folder(id)) }
            return d
        case ("PUT", 2, "folders", let id):
            guard let id = Int(id) else { return nil }
            var p = b; p["id"] = id
            let d = try ok("app.folder.update", p)
            onLocalEdit?(.folder(id))
            return d
        case ("DELETE", 2, "folders", let id):
            guard let id = Int(id) else { return nil }
            let legacy = legacyID(folder: id)
            let d = try ok("app.folder.delete", ["id": id])
            onLocalEdit?(.folderDeleted(id, legacy: legacy))
            return d
        case ("POST", 1, "likes", _):
            let d = try ok("app.like", b)
            if let id = b["id"] as? String { onLocalEdit?(.like(id, b["liked"] as? Bool ?? true)) }
            return d
        case ("POST", 1, "plays", _):
            return try ok("app.play", b)
        case ("POST", 1, "clusters", _):
            return try ok("app.rename_region", b)
        case ("GET", 2, "track", "info"):
            guard let i = Int(query["i"] ?? ""), let uid = uid(at: i) else { throw SummitError.http(status: 404, detail: nil) }
            return try ok("app.track_info", ["id": uid])
        case ("GET", 3, "perform", "track"):
            return try ok("app.perform_track", ["id": s2])
        case ("GET", 3, "perform", "cues"):
            return try ok("app.cues.get", ["id": s2])
        case ("PUT", 3, "perform", "cues"):
            var p = b; p["id"] = s2
            return try ok("app.cues.put", p)
        case ("GET", 2, "perform", "genres"):
            return try ok("app.genres")
        case ("GET", 2, "art", let id) where parts.first == "art":
            return try art(id, size: Int(query["s"] ?? "") ?? 256)
        case ("GET", 1, "search", _):
            return try await search(query)
        case ("GET", 1, "neighbors", _):
            guard let i = Int(query["i"] ?? "") else { return nil }
            let hi = try await toHelper(i)
            var q = query; q["i"] = String(hi)
            let r: [Int] = try await helper.get("/api/neighbors", query: q)
            return try Self.encode(fromHelper(r))
        case ("POST", 1, "suggest", _):
            let r: [Int] = try await helper.request("POST", "/api/suggest", body: JSONValue.from(b))
            _ = try await helperMap()
            return try Self.encode(fromHelper(r))
        case ("POST", 1, "discover", _):
            return try await discover(b)
        case ("GET", 2, "rekordbox", "tagging"):
            let d = try await helper.data("/api/rekordbox/tagging", query: query, timeout: 60)
            guard var o = try JSONSerialization.jsonObject(with: d) as? [String: Any] else { return d }
            if let u = o["untagged"] as? [[String: Any]] {
                _ = try? await helperMap()
                o["untagged"] = u.map { row -> [String: Any] in
                    var r = row
                    if let i = r["i"] as? Int { r["i"] = fromHelper([i]).first ?? NSNull() }
                    return r
                }
            }
            return try Self.encode(o)
        default:
            return nil
        }
    }

    // MARK: library

    /// The core's library, with the helper's rekordbox playlists / status when it's running.
    func library() async throws -> Data {
        await refreshHelper(timeout: 4)
        var p: [String: Any] = [:]
        if let rb = lock.withLock({ helperRB }) { p["rb_playlists"] = rb.playlists; p["rekordbox"] = rb.status }
        let data = try ok("app.library", p)
        // The order this payload uses (Track.index), and art ids, for the paths that take an index or a track id.
        let ids = Self.trackIDs(data)
        let rows = (try? core.tracks(CoreTrackQuery())) ?? []
        var art: [String: Int64] = [:]
        for r in rows { if let a = r.artworkId { art[r.uid] = a } }
        lock.withLock {
            order = ids
            orderIndex = Dictionary(ids.enumerated().map { ($1, $0) }, uniquingKeysWith: { a, _ in a })
            artIDs = art
        }
        return data
    }

    static func trackIDs(_ data: Data) -> [String] {
        struct P: Decodable { struct T: Decodable { var id: String }; var tracks: [T] }
        return ((try? JSONDecoder().decode(P.self, from: data))?.tracks ?? []).map(\.id)
    }

    public func uid(at index: Int) -> String? { lock.withLock { order.indices.contains(index) ? order[index] : nil } }
    public func index(of uid: String) -> Int? { lock.withLock { orderIndex[uid] } }

    // MARK: helper (Python) track order

    /// Fetch the helper's library (its track order and rekordbox parts). Quiet when it isn't running.
    @discardableResult
    public func refreshHelper(timeout: TimeInterval = 4) async -> Bool {
        guard let d = try? await helper.data("/api/library", timeout: timeout),
              let o = try? JSONSerialization.jsonObject(with: d) as? [String: Any] else { return false }
        let ids = (o["tracks"] as? [[String: Any]] ?? []).compactMap { $0["id"] as? String }
        lock.withLock {
            helperOrder = ids
            helperIndex = Dictionary(ids.enumerated().map { ($1, $0) }, uniquingKeysWith: { a, _ in a })
            helperRB = (o["rbPlaylists"] ?? [], o["rekordbox"] ?? NSNull())
        }
        return true
    }

    private func helperMap() async throws -> [String] {
        if let h = lock.withLock({ helperOrder }) { return h }
        if await refreshHelper(timeout: 10), let h = lock.withLock({ helperOrder }) { return h }
        throw helperUnavailable("/api/discover")
    }

    /// Core index → the helper's index for the same track.
    func toHelper(_ i: Int) async throws -> Int {
        _ = try await helperMap()
        guard let uid = uid(at: i), let h = lock.withLock({ helperIndex[uid] }) else {
            throw SummitError.other("This track isn't on the sound map yet. The Summit helper lays out new tracks (Tools › Update library).")
        }
        return h
    }

    /// Helper indices → core indices (tracks the core doesn't list are dropped).
    func fromHelper(_ idx: [Int]) -> [Int] {
        lock.withLock {
            idx.compactMap { i in
                guard let h = helperOrder, h.indices.contains(i) else { return nil }
                return orderIndex[h[i]]
            }
        }
    }

    // MARK: search

    func search(_ q: [String: String]) async throws -> Data {
        let mode = q["mode"] ?? "both", n = Int(q["n"] ?? "") ?? 60
        func names() throws -> [[String: Any]] {
            let uids = try JSONSerialization.jsonObject(with: ok("app.search", ["q": q["q"] ?? "", "n": n])) as? [String] ?? []
            return uids.compactMap { index(of: $0) }.map { ["i": $0, "score": 1.0] }
        }
        if mode == "name" { return try Self.encode(names()) }
        do {
            let hits: [SearchHit] = try await helper.get("/api/search", query: q)
            _ = try await helperMap()
            let mapped = hits.compactMap { h -> [String: Any]? in
                guard let i = fromHelper([h.i]).first else { return nil }
                return ["i": i, "score": h.score]
            }
            return try Self.encode(mapped)
        } catch let e as SummitError {
            guard case .unreachable = e else { throw e }
            if mode == "vibe" { throw helperUnavailable("/api/search") }
            return try Self.encode(names())   // by name until the helper is back
        }
    }

    // MARK: discover

    func discover(_ b: [String: Any]) async throws -> Data {
        var p = b
        _ = try await helperMap()
        let ex = (b["exclude"] as? [Int] ?? []).compactMap { i -> Int? in
            guard let u = uid(at: i) else { return nil }
            return lock.withLock { helperIndex[u] }
        }
        p["exclude"] = ex
        let d = try await helper.data("/api/discover", timeout: 60, method: "POST", body: Self.encode(p))
        guard var o = try JSONSerialization.jsonObject(with: d) as? [String: Any] else { return d }
        for k in ["far", "near"] { if let a = o[k] as? [Int] { o[k] = fromHelper(a) } }
        if var basis = o["basis"] as? [String: Any], let t = basis["tracks"] as? [Int] {
            basis["tracks"] = fromHelper(t)
            o["basis"] = basis
        }
        return try Self.encode(o)
    }

    // MARK: art

    /// Embedded cover art, scaled to `size` and JPEG-encoded (what `/art/{id}?s=` sends). nil: no art in the
    /// core for this track (the helper is asked).
    func art(_ uid: String, size: Int) throws -> Data? {
        guard let aid = lock.withLock({ artIDs[uid] }), let bytes = core.artwork(id: aid) else { return nil }
        guard let src = CGImageSourceCreateWithData(bytes as CFData, nil) else { return nil }
        let opts: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceThumbnailMaxPixelSize: max(size, 16),
            kCGImageSourceCreateThumbnailWithTransform: true,
        ]
        guard let img = CGImageSourceCreateThumbnailAtIndex(src, 0, opts as CFDictionary) else { return nil }
        let out = NSMutableData()
        guard let dst = CGImageDestinationCreateWithData(out, UTType.jpeg.identifier as CFString, 1, nil) else { return nil }
        CGImageDestinationAddImage(dst, img, [kCGImageDestinationLossyCompressionQuality: 0.85] as CFDictionary)
        guard CGImageDestinationFinalize(dst) else { return nil }
        return out as Data
    }

    // MARK: helpers for the bridge

    func legacyID(playlist id: Int) -> Int? {
        ((try? json("app.playlists")) as? [[String: Any]])?.first { $0["id"] as? Int == id }?["legacy"] as? Int
    }

    func legacyID(folder id: Int) -> Int? {
        ((try? json("app.folders")) as? [[String: Any]])?.first { $0["id"] as? Int == id }?["legacy"] as? Int
    }
}

extension JSONValue {
    /// From a JSONSerialization object.
    static func from(_ o: Any) -> JSONValue {
        if let d = try? JSONSerialization.data(withJSONObject: o, options: [.fragmentsAllowed]),
           let v = try? JSONDecoder().decode(JSONValue.self, from: d) { return v }
        return .null
    }
}

extension APIClient {
    /// Raw bytes with a method and body (POST passthrough).
    func data(_ path: String, timeout: TimeInterval, method: String, body: Data) async throws -> Data {
        let (d, _) = try await raw(method, url(path), body: body, timeout: timeout)
        return d
    }
}
