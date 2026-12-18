import Foundation

// rekordbox status / mirror models that older library payloads carry (the Python era). The import / mirror / export
// calls went with the helper on 2026-12-18: export is native now (perform/export, the Export sheet).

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
