// The Mac app's data source on Summit's own database (perform/core, `SummitCore`).
//
// The SummitKit stores (LibraryStore, PlaylistStore, PlayerStore, ArtCache, the Perform model …) talk in API paths
// (the same ones the phone speaks). `CoreBackend` is installed on the `APIClient` (behind NativeServices' routes) and
// answers them in-process, in the JSON shapes the stores decode (summit_core::compat, `app.*` methods):
//
//   core                         /api/library, /api/playlists[/id], /api/folders[/id], /api/likes, /api/plays,
//                                /api/clusters, /api/track/info, /api/perform/{track,cues,genres}, /art/{id},
//                                /api/search?mode=name, /api/version
//   SoundServices                /api/search (vibe), /api/neighbors, /api/suggest, /api/discover: by uid through
//                                `sound` (NativeSoundServices: perform/ml in-process); the library's indices are
//                                mapped here
//   CoreBackend+Tools            /api/pending, /api/update (scan → analyse → place on the map), /api/reload,
//                                /api/loudness[/run|/outliers] (from the core's own loudness analysis)
//
// Paths nobody answers fail with `SummitError.notAvailable` (APIClient): there is no server behind this any more
// (the Python helper was retired on 2026-12-18).
import CoreGraphics
import Foundation
import ImageIO
import PerformEngine
import SummitKit
import UniformTypeIdentifiers

public final class CoreBackend: LocalRoutes, @unchecked Sendable {
    public let core: SummitCore
    /// Sound features (vibe search, similar, Discover).
    public var sound: any SoundServices
    /// Called after the core changed playlists / folders / likes.
    public var onLocalEdit: (@Sendable (LocalEdit) -> Void)?
    /// Library update / loudness job state (CoreBackend+Tools).
    let tools = ToolsJob()

    public enum LocalEdit: Sendable {
        case playlist(Int), playlistDeleted(Int, legacy: Int?), folder(Int), folderDeleted(Int, legacy: Int?), like(String, Bool)
    }

    private let lock = NSLock()
    /// Track uids in the order of the last `/api/library` served (index = `Track.index`).
    private var order: [String] = []
    private var orderIndex: [String: Int] = [:]
    private var artIDs: [String: Int64] = [:]
    public init(core: SummitCore, sound: (any SoundServices)? = nil) {
        self.core = core
        self.sound = sound ?? NativeSoundServices(core: core)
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

    public func respond(_ method: String, _ path: String, query: [String: String], body raw: Data?) async throws -> Data? {
        let parts = path.split(separator: "/").map(String.init)   // ["api", "playlists", "12"]
        let b = body(raw)
        let a = parts.first == "api" ? Array(parts.dropFirst()) : parts
        let s0 = a.first ?? "", s1 = a.count > 1 ? a[1] : "", s2 = a.count > 2 ? a[2] : ""
        if let d = try tool(method, a, query: query, body: b) { return d }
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
        case ("PUT", 3, "perform", "sync_grid"):   // [sync]
            var p = b; p["id"] = s2
            return try ok("app.perform_sync_grid", p)
        case ("GET", 3, "perform", "cues"):
            return try ok("app.cues.get", ["id": s2])
        case ("PUT", 3, "perform", "cues"):
            var p = b; p["id"] = s2
            return try ok("app.cues.put", p)
        case ("GET", 2, "perform", "genres"):
            return try ok("app.genres")
        case ("GET", 2, "art", let id) where parts.first == "art":
            guard let d = try art(id, size: Int(query["s"] ?? "") ?? 256) else { throw SummitError.http(status: 404, detail: "no art") }
            return d
        case ("GET", 1, "search", _):
            return try await search(query)
        case ("GET", 1, "neighbors", _):
            guard let i = Int(query["i"] ?? ""), let u = uid(at: i) else { return nil }
            let r = try await soundCall("/api/neighbors") {
                try await self.sound.similar(to: u, k: Int(query["k"] ?? "") ?? 10, space: query["space"] ?? "combined")
            }
            return try Self.encode(indices(r))
        case ("POST", 1, "suggest", _):
            let ids = b["ids"] as? [String] ?? []
            let r = try await soundCall("/api/suggest") {
                try await self.sound.suggest(for: ids, k: b["k"] as? Int ?? 20, space: b["space"] as? String ?? "combined")
            }
            return try Self.encode(indices(r))
        case ("POST", 1, "discover", _):
            let ex = (b["exclude"] as? [Int] ?? []).compactMap { uid(at: $0) }
            let d = try await soundCall("/api/discover") {
                try await self.sound.discover(space: b["space"] as? String ?? "combined", n: b["n"] as? Int ?? 20, exclude: ex)
            }
            let basis: Any = d.basisKind.map { ["kind": $0, "tracks": indices(d.basisTracks), "plays": d.plays, "days": d.days] as [String: Any] } ?? NSNull()
            return try Self.encode(["far": indices(d.far), "near": indices(d.near), "basis": basis] as [String: Any])
        // [library] smart playlist rules, "mixes well with" pairs
        case ("GET", 2, "smart", "fields"):
            return try ok("app.smart.fields")
        case ("POST", 2, "smart", "preview"):
            return try ok("app.smart.preview", b)
        case ("POST", 2, "smart", "explain"):
            return try ok("app.smart.explain", b)
        case ("GET", 1, "pairs", _):
            return try ok("app.pairs.all")
        case ("POST", 1, "pairs", _):
            return try ok("app.pairs.put", b)
        case ("POST", 2, "pairs", "scan"):
            return try ok("app.pairs.scan")
        case ("PUT", 2, "pairs", let id):
            guard let id = Int(id) else { return nil }
            var p = b; p["pair"] = id
            return try ok("app.pairs.update", p)
        case ("DELETE", 2, "pairs", let id):
            guard let id = Int(id) else { return nil }
            return try ok("app.pairs.delete", ["pair": id])
        case ("POST", 3, "pairs", let id) where s2 == "status":
            guard let id = Int(id) else { return nil }
            var p = b; p["pair"] = id
            return try ok("app.pairs.status", p)
        // [tagui] tags (perform/core/src/tags.rs): /api/tags/<verb>
        case ("GET", 2, "tags", "catalog"): return try ok("tags.catalog")
        case ("GET", 2, "tags", "tracks"): return try ok("tags.tracks")
        case ("POST", 2, "tags", let verb)
            where ["apply", "restore", "create", "update", "delete", "undelete", "merge", "unmerge"].contains(verb):
            return try ok("tags.\(verb)", b)
        default:
            return nil
        }
    }

    // MARK: library

    /// The core's library.
    func library() async throws -> Data {
        let data = try ok("app.library")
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

    /// Uids → the library's indices (unknown ones dropped).
    func indices(_ uids: [String]) -> [Int] { lock.withLock { uids.compactMap { orderIndex[$0] } } }

    /// A sound-service call (kept as one seam for errors).
    func soundCall<T>(_ path: String, _ f: @escaping () async throws -> T) async throws -> T {
        try await f()
    }

    // MARK: search

    func search(_ q: [String: String]) async throws -> Data {
        let mode = q["mode"] ?? "both", n = Int(q["n"] ?? "") ?? 60
        func names() throws -> [[String: Any]] {
            let uids = try JSONSerialization.jsonObject(with: ok("app.search", ["q": q["q"] ?? "", "n": n])) as? [String] ?? []
            return uids.compactMap { index(of: $0) }.map { ["i": $0, "score": 1.0] }
        }
        if mode == "name" { return try Self.encode(names()) }
        let hits = try await sound.vibeSearch(q["q"] ?? "", n: n, mode: mode == "vibe" ? .vibe : .both)
        let mapped = hits.compactMap { h -> [String: Any]? in index(of: h.uid).map { ["i": $0, "score": h.score] } }
        return try Self.encode(mapped)
    }

    // MARK: art

    /// Embedded cover art, scaled to `size` and JPEG-encoded (what `/art/{id}?s=` sends). nil: no art in the
    /// core for this track (the caller shows no art).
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

    // MARK: legacy ids (the phone keeps them)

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
