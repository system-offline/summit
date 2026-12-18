import Foundation

/// One track as `/api/library` sends it. `index` is its position in the library's track list: the `i` that
/// `/api/search`, `/api/neighbors`, `/api/discover`, map spaces and `/api/track/info` use.
public struct Track: Codable, Hashable, Identifiable, Sendable {
    public let id: String
    public var artist: String
    public var title: String
    public var album: String
    /// Duration in whole seconds.
    public var dur: Int
    /// File extension / format ("mp3", "flac", "wav", …).
    public var ext: String
    public var bpm: Int?
    public var key: String?
    /// Where the audition (preview) starts, in seconds.
    public var audition: Double
    public var liked: Bool
    /// When it was added (unix seconds).
    public var added: Int
    /// Album order from the file name (disc*100 + track), if any.
    public var no: Int?
    /// Position in `Library.tracks` (set by the decoder; not in the JSON).
    public var index: Int = 0

    enum CodingKeys: String, CodingKey { case id, artist, title, album, dur, ext, bpm, key, audition, liked, added, no }

    public init(id: String, artist: String, title: String, album: String = "", dur: Int = 0, ext: String = "mp3",
                bpm: Int? = nil, key: String? = nil, audition: Double = 0, liked: Bool = false, added: Int = 0,
                no: Int? = nil, index: Int = 0) {
        self.id = id; self.artist = artist; self.title = title; self.album = album; self.dur = dur; self.ext = ext
        self.bpm = bpm; self.key = key; self.audition = audition; self.liked = liked; self.added = added; self.no = no
        self.index = index
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        artist = try c.decodeIfPresent(String.self, forKey: .artist) ?? ""
        title = try c.decodeIfPresent(String.self, forKey: .title) ?? ""
        album = try c.decodeIfPresent(String.self, forKey: .album) ?? ""
        dur = Int(try c.decodeIfPresent(Double.self, forKey: .dur) ?? 0)
        ext = try c.decodeIfPresent(String.self, forKey: .ext) ?? ""
        bpm = try c.decodeIfPresent(Double.self, forKey: .bpm).map { Int($0.rounded()) }
        key = try c.decodeIfPresent(String.self, forKey: .key)
        audition = try c.decodeIfPresent(Double.self, forKey: .audition) ?? 0
        liked = try c.decodeIfPresent(Bool.self, forKey: .liked) ?? false
        added = Int(try c.decodeIfPresent(Double.self, forKey: .added) ?? 0)
        no = try c.decodeIfPresent(Int.self, forKey: .no)
    }

    public static func == (a: Track, b: Track) -> Bool {
        a.id == b.id && a.liked == b.liked && a.title == b.title && a.artist == b.artist && a.bpm == b.bpm && a.key == b.key
    }
    public func hash(into h: inout Hasher) { h.combine(id) }

    /// "3:25"
    public var durationText: String { Track.format(seconds: Double(dur)) }
    public static func format(seconds: Double) -> String {
        guard seconds.isFinite, seconds >= 0 else { return "–:––" }
        let s = Int(seconds.rounded(.down))
        return s >= 3600 ? String(format: "%d:%02d:%02d", s / 3600, s / 60 % 60, s % 60) : String(format: "%d:%02d", s / 60, s % 60)
    }
}

/// A map space's layout: per-track positions (indexed like `Library.tracks`), sub-cluster and family.
public struct Space: Codable, Sendable {
    public var x: [Float]
    public var y: [Float]
    /// Sub-cluster id per track.
    public var c: [Int]
    /// Family (region) id per track.
    public var f: [Int]
    /// Optional 3D layout: [xs, ys, zs].
    public var xyz: [[Float]]?
}

public struct Cluster: Codable, Hashable, Sendable, Identifiable {
    public var id: Int
    /// Only names the user gave; nil = unnamed.
    public var label: String?
    public var family: Int?
}

public struct SpaceInfo: Codable, Hashable, Sendable, Identifiable {
    public var key: String
    public var label: String
    public var id: String { key }
}

/// A Summit playlist (`/api/playlists`, `library.playlists`).
public struct Playlist: Codable, Hashable, Identifiable, Sendable {
    public var id: Int
    public var name: String
    public var kind: String
    /// Free-form data (e.g. rekordbox mirror info: {"rekordbox": [path], "key": …, "total": n, "v": version}).
    public var data: JSONValue?
    /// Track ids, in order.
    public var ids: [String]
    /// Server version; send it as `base` when editing to detect edits from other devices.
    public var version: Int
    public var updated: Double?
    /// Folder id; nil = top level.
    public var folder: Int?

    public init(id: Int, name: String, kind: String = "playlist", data: JSONValue? = nil, ids: [String] = [],
                version: Int = 1, updated: Double? = nil, folder: Int? = nil) {
        self.id = id; self.name = name; self.kind = kind; self.data = data; self.ids = ids; self.version = version
        self.updated = updated; self.folder = folder
    }

    /// A mirror of a rekordbox playlist (data.rekordbox is set).
    public var isRekordboxMirror: Bool { data?["rekordbox"] != nil }
}

public struct Folder: Codable, Hashable, Identifiable, Sendable {
    public var id: Int
    public var name: String
    /// Parent folder id; nil = top level.
    public var parent: Int?
    public init(id: Int, name: String, parent: Int? = nil) { self.id = id; self.name = name; self.parent = parent }
}

/// One of rekordbox's own playlists (read only).
public struct RBPlaylist: Codable, Hashable, Identifiable, Sendable {
    public var id: String
    public var key: String
    public var name: String
    /// Folder path inside rekordbox.
    public var folders: [String]
    /// Track count in rekordbox (some may not be in Summit).
    public var total: Int
    public var kind: String
    public var ids: [String]
}

public struct RekordboxStatus: Codable, Hashable, Sendable {
    public var path: String?
    public var exists: Bool?
    public var exported: Double?
    public var imported: Double?
    public var stale: Bool?
    public var matched: Int?
    public var playlists: Int?
    /// Mirror state (root folder, folders, last run counts) or null.
    public var mirror: JSONValue?
    public var error: String?
}

/// Everything `/api/library` sends.
public struct LibraryPayload: Decodable, Sendable {
    public var tracks: [Track]
    public var spaces: [String: Space]
    public var clusters: [String: [Cluster]]
    public var families: [String: [Cluster]]
    public var spaceList: [SpaceInfo]
    public var defaultSpace: String
    public var playlists: [Playlist]
    public var folders: [Folder]
    /// Liked track ids, newest first.
    public var liked: [String]
    public var rbPlaylists: [RBPlaylist]
    public var rekordbox: RekordboxStatus?

    enum CodingKeys: String, CodingKey {
        case tracks, spaces, clusters, families, spaceList, defaultSpace, playlists, folders, liked, rbPlaylists, rekordbox
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        var t = try c.decode([Track].self, forKey: .tracks)
        for k in t.indices { t[k].index = k }
        tracks = t
        spaces = try c.decodeIfPresent([String: Space].self, forKey: .spaces) ?? [:]
        clusters = try c.decodeIfPresent([String: [Cluster]].self, forKey: .clusters) ?? [:]
        families = try c.decodeIfPresent([String: [Cluster]].self, forKey: .families) ?? [:]
        spaceList = try c.decodeIfPresent([SpaceInfo].self, forKey: .spaceList) ?? []
        defaultSpace = try c.decodeIfPresent(String.self, forKey: .defaultSpace) ?? "combined"
        playlists = try c.decodeIfPresent([Playlist].self, forKey: .playlists) ?? []
        folders = try c.decodeIfPresent([Folder].self, forKey: .folders) ?? []
        liked = try c.decodeIfPresent([String].self, forKey: .liked) ?? []
        rbPlaylists = try c.decodeIfPresent([RBPlaylist].self, forKey: .rbPlaylists) ?? []
        rekordbox = try? c.decodeIfPresent(RekordboxStatus.self, forKey: .rekordbox)
    }

    public init(tracks: [Track], playlists: [Playlist] = [], folders: [Folder] = [], liked: [String] = []) {
        self.tracks = tracks; spaces = [:]; clusters = [:]; families = [:]; spaceList = []; defaultSpace = "combined"
        self.playlists = playlists; self.folders = folders; self.liked = liked; rbPlaylists = []; rekordbox = nil
    }
}
