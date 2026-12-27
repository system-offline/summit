import Foundation

// Library, playback, likes, search, playlists and folders.

public struct SearchHit: Codable, Hashable, Sendable {
    /// Track index (`Track.index`).
    public var i: Int
    /// 0…1, best first.
    public var score: Double
}

public enum SearchMode: String, Codable, Sendable, CaseIterable {
    /// Name matches first, then by sound.
    case both
    /// By sound only.
    case vibe
    /// Title / artist matches only.
    case name
}

public struct OK: Codable, Sendable { public var ok: Bool? }
public struct Created: Codable, Sendable { public var id: Int; public var version: Int? }
public struct LikeReply: Codable, Sendable {
    public var id: String; public var liked: Bool
    /// When it had been liked (reply to an unlike).
    public var at: Double?
}
public struct VersionInfo: Codable, Sendable { public var version: String }

public struct TrackFile: Codable, Sendable, Hashable {
    public var album: String?
    public var year: Int?
    public var format: String?
    /// Absolute path of the audio file on this Mac (read only!).
    public var file: String?
}

public struct TrackInfo: Codable, Sendable {
    public var track: TrackFile
    /// Loudness measurements (LUFS, peak, …) or null.
    public var loudness: JSONValue?
}

public extension APIClient {
    func version() async throws -> VersionInfo { try await get("/api/version", timeout: 3) }

    /// The whole library (~1.6 MB). `lite`: without rekordbox mirrors (devices).
    func library(lite: Bool = false) async throws -> LibraryPayload {
        try await get("/api/library", query: lite ? ["lite": "true"] : [:], timeout: 60)
    }

    /// `/api/search`: q, n (1…2000), mode.
    func search(_ q: String, n: Int = 60, mode: SearchMode = .both) async throws -> [SearchHit] {
        try await get("/api/search", query: ["q": q, "n": String(n), "mode": mode.rawValue])
    }

    /// Nearest tracks (indices) by cosine in the embedding space.
    func neighbors(of index: Int, k: Int = 10, space: String = "combined") async throws -> [Int] {
        try await get("/api/neighbors", query: ["i": String(index), "k": String(k), "space": space])
    }

    /// Tracks (indices) that fit a set of track ids.
    func suggest(ids: [String], k: Int = 20, space: String = "combined") async throws -> [Int] {
        try await post("/api/suggest", ["ids": JSONValue(ids), "k": JSONValue(k), "space": .string(space)])
    }

    func trackInfo(index: Int) async throws -> TrackInfo { try await get("/api/track/info", query: ["i": String(index)]) }

    @discardableResult
    func setLiked(_ id: String, _ liked: Bool, at: Double? = nil) async throws -> LikeReply {
        var b: [String: JSONValue] = ["id": .string(id), "liked": .bool(liked)]
        if let at { b["at"] = .number(at) }
        return try await post("/api/likes", .object(b))
    }

    /// A real listen (30 s heard, or half a short track).
    @discardableResult
    func reportPlay(id: String, secs: Double, client: String = "mac") async throws -> OK {
        try await post("/api/plays", ["id": .string(id), "client": .string(client), "secs": .number(secs)])
    }

    /// Rename a map cluster (level "cluster") or family (level "family").
    @discardableResult
    func renameCluster(space: String, cluster: Int, label: String, level: String = "cluster") async throws -> OK {
        try await post("/api/clusters", ["space": .string(space), "cluster": JSONValue(cluster), "label": .string(label), "level": .string(level)])
    }

    /// Full-quality original file (Range-capable).
    func audioURL(_ id: String) -> URL { url("/audio/\(id)") }
    /// Phone-friendly AAC (q: high | low).
    func streamURL(_ id: String, q: String = "high") -> URL { url("/stream/\(id)", query: ["q": q]) }
    /// Cover art JPEG at size s.
    func artURL(_ id: String, size: Int = 256) -> URL { url("/art/\(id)", query: ["s": String(size)]) }

    @discardableResult
    func prefetch(ids: [String], q: String = "high") async throws -> OK {
        try await post("/api/prefetch", ["ids": JSONValue(ids), "q": .string(q)])
    }

    // MARK: playlists & folders

    func playlists(lite: Bool = false) async throws -> [Playlist] {
        try await get("/api/playlists", query: lite ? ["lite": "true"] : [:])
    }

    func createPlaylist(name: String, ids: [String], kind: String = "playlist", data: JSONValue? = nil, folder: Int? = nil,
                        was: Int? = nil) async throws -> Created {
        var b: [String: JSONValue] = ["name": .string(name), "ids": JSONValue(ids), "kind": .string(kind),
                                      "data": data ?? .null, "folder": JSONValue(folder ?? 0)]
        if let was { b["was"] = JSONValue(was) }   // Undo of a delete: the id it had
        return try await post("/api/playlists", .object(b))
    }

    /// Change a playlist. Only non-nil fields are sent. `folder`: 0 = top level. `base`: the version you edited;
    /// throws `.conflict` if it changed elsewhere. Returns the updated playlist.
    func updatePlaylist(_ id: Int, name: String? = nil, ids: [String]? = nil, data: JSONValue? = nil,
                        folder: Int? = nil, base: Int? = nil) async throws -> Playlist {
        var b: [String: JSONValue] = [:]
        if let name { b["name"] = .string(name) }
        if let ids { b["ids"] = JSONValue(ids) }
        if let data { b["data"] = data }
        if let folder { b["folder"] = JSONValue(folder) }
        if let base { b["base"] = JSONValue(base) }
        return try await put("/api/playlists/\(id)", .object(b))
    }

    @discardableResult
    func deletePlaylist(_ id: Int) async throws -> OK { try await delete("/api/playlists/\(id)") }

    func folders() async throws -> [Folder] { try await get("/api/folders") }

    func createFolder(name: String, parent: Int? = nil, was: Int? = nil) async throws -> Folder {
        var b: [String: JSONValue] = ["name": .string(name), "parent": JSONValue(parent ?? 0)]
        if let was { b["was"] = JSONValue(was) }
        return try await post("/api/folders", .object(b))
    }

    /// Rename and/or move (parent 0 = top level).
    func updateFolder(_ id: Int, name: String? = nil, parent: Int? = nil) async throws -> Folder {
        var b: [String: JSONValue] = [:]
        if let name { b["name"] = .string(name) }
        if let parent { b["parent"] = JSONValue(parent) }
        return try await put("/api/folders/\(id)", .object(b))
    }

    /// Deletes only the folder; its contents move up to its parent.
    @discardableResult
    func deleteFolder(_ id: Int) async throws -> OK { try await delete("/api/folders/\(id)") }
}
