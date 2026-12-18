import Foundation

// rekordbox export / import / mirror, for the Playlists screen. Every rekordbox change goes through the service,
// which goes through rbguard; these calls only read rekordbox's collection export and write Summit's own files.

/// `POST /api/export`: summit.xml + one .m3u8 per playlist.
public struct ExportResult: Codable, Sendable {
    public var xml: String?
    public var m3u8: String?
    public var playlists: Int
    public var folders: Int?
    public var tracks: Int
}

/// `POST /api/rekordbox/import`
public struct RekordboxImportResult: Codable, Sendable {
    public var path: String?
    public var tracks: Int?
    public var matched: Int?
    public var playlists: Int?
}

/// Counts from one mirror run (`result` of `/api/rekordbox/mirror`).
public struct MirrorCounts: Codable, Sendable, Hashable {
    public var playlists: Int?
    public var added: Int?
    public var updated: Int?
    public var same: Int?
    public var kept: Int?
    public var removed: Int?
    public var unmatched: Int?
}

/// `POST|DELETE /api/rekordbox/mirror`: the counts plus everything the Playlists screen shows, in one round trip.
public struct MirrorReply: Decodable, Sendable {
    public var result: MirrorCounts
    public var playlists: [Playlist]
    public var folders: [Folder]
    public var rekordbox: RekordboxStatus?
    public var rbPlaylists: [RBPlaylist]?
}

/// The mirror state inside `RekordboxStatus.mirror`.
public struct MirrorState: Codable, Sendable, Hashable {
    /// The top-level "rekordbox" folder the mirror fills.
    public var root: Int?
    /// Folders the mirror made.
    public var folders: [Int]?
    /// When it last ran (unix seconds).
    public var at: Double?
    public var last: MirrorCounts?
    public var error: String?
    public var error_at: Double?
}

public extension RekordboxStatus {
    /// Mirroring is on (the status has a mirror object).
    var mirrorState: MirrorState? {
        guard let m = mirror, !m.isNull else { return nil }
        return try? m.decode(MirrorState.self)
    }
}

public extension APIClient {
    func rekordboxStatus() async throws -> RekordboxStatus { try await get("/api/rekordbox") }

    /// Read rekordbox's collection export (File → Export Collection in xml format). nil path = the last one used.
    func rekordboxImport(path: String?) async throws -> RekordboxImportResult {
        try await post("/api/rekordbox/import", ["path": JSONValue(path)], timeout: 120)
    }

    /// Mirror rekordbox's playlists into a "rekordbox" folder. `force`: mirrored playlists you changed, to follow again.
    func rekordboxMirror(force: [Int]? = nil) async throws -> MirrorReply {
        try await post("/api/rekordbox/mirror", ["force": force.map { JSONValue($0) } ?? .null], timeout: 120)
    }

    /// Stop mirroring: unchanged mirrored playlists go, changed ones stay as yours.
    func rekordboxUnmirror() async throws -> MirrorReply { try await delete("/api/rekordbox/mirror") }

    /// Export every playlist (and Liked) to data/exports/summit.xml + .m3u8 files.
    func exportPlaylists() async throws -> ExportResult { try await post("/api/export", nil, timeout: 120) }
}
