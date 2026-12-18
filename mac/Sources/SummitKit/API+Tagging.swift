import Foundation

// Tagging screen: rekordbox My Tags coverage (read only), the rekordbox lock / backups / blocked writes (rbguard),
// rekordbox library health (missing files, duplicates) and loudness (EBU R128).
//
// Nothing here can unlock rekordbox on its own: `setRekordboxLock` is only ever called from a button the user presses.

private extension KeyedDecodingContainer {
    /// Lenient: missing or null → the default (error replies carry only `error` and `at`).
    func v<T: Decodable>(_ key: Key, _ fallback: T) -> T { ((try? decodeIfPresent(T.self, forKey: key)) ?? nil) ?? fallback }
}

private struct AnyKey: CodingKey {
    var stringValue: String
    var intValue: Int? { nil }
    init(_ s: String) { stringValue = s }
    init?(stringValue: String) { self.stringValue = stringValue }
    init?(intValue: Int) { nil }
}

// MARK: - My Tags coverage (GET /api/rekordbox/tagging)

public struct RBTagSource: Codable, Sendable, Hashable {
    /// "local" (files) or "streaming".
    public var key: String
    public var total: Int
    public var played: Int
    public var playedTagged: Int
    enum CodingKeys: String, CodingKey { case key, total, played, playedTagged = "played_tagged" }
}

public struct RBTagColumn: Codable, Sendable, Hashable {
    /// rekordbox's My Tag column ("Genre", "Beat", …), in rekordbox's order.
    public var name: String
    /// Tags defined in this column.
    public var tags: Int
    /// Played tracks with at least one tag from this column.
    public var playedTagged: Int
    /// Tags used on played tracks, most used first.
    public var top: [TagCount]
    public struct TagCount: Sendable, Hashable { public var tag: String; public var n: Int }
    enum CodingKeys: String, CodingKey { case name, tags, playedTagged = "played_tagged", top }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        name = c.v(.name, ""); tags = c.v(.tags, 0); playedTagged = c.v(.playedTagged, 0)
        let raw: [[JSONValue]] = c.v(.top, [])
        top = raw.compactMap { p in p.count == 2 ? TagCount(tag: p[0].string ?? "", n: p[1].int ?? 0) : nil }
    }
    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(name, forKey: .name); try c.encode(tags, forKey: .tags); try c.encode(playedTagged, forKey: .playedTagged)
        try c.encode(top.map { [JSONValue.string($0.tag), JSONValue($0.n)] }, forKey: .top)
    }
}

public struct RBUntagged: Codable, Sendable, Hashable, Identifiable {
    /// rekordbox's content id.
    public var id: String
    public var title: String
    public var artist: String
    public var plays: Int
    public var path: String
    public var streaming: Bool
    /// Summit track index when the file is in Summit's library; nil for streaming / not in Summit.
    public var i: Int?
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: AnyKey.self)
        id = c.v(AnyKey("id"), ""); title = c.v(AnyKey("title"), ""); artist = c.v(AnyKey("artist"), "")
        plays = c.v(AnyKey("plays"), 0); path = c.v(AnyKey("path"), ""); streaming = c.v(AnyKey("streaming"), false)
        i = c.v(AnyKey("i"), Int?.none)
    }
}

public struct RBTagging: Decodable, Sendable {
    public var total = 0
    public var played = 0
    public var playedTagged = 0
    public var tagged = 0
    public var sources: [RBTagSource] = []
    public var columns: [RBTagColumn] = []
    public var untaggedN = 0
    public var untagged: [RBUntagged] = []
    /// When rekordbox was read (unix seconds).
    public var at: Double = 0
    /// Why rekordbox couldn't be read, if it couldn't.
    public var error: String?
    enum CodingKeys: String, CodingKey {
        case total, played, playedTagged = "played_tagged", tagged, sources, columns, untaggedN = "untagged_n", untagged, at, error
    }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        total = c.v(.total, 0); played = c.v(.played, 0); playedTagged = c.v(.playedTagged, 0); tagged = c.v(.tagged, 0)
        sources = c.v(.sources, []); columns = c.v(.columns, []); untaggedN = c.v(.untaggedN, 0); untagged = c.v(.untagged, [])
        at = c.v(.at, 0); error = c.v(.error, String?.none)
    }
}

// MARK: - Lock (rbguard)

public struct RBBlocked: Codable, Sendable, Hashable {
    public var at: Double
    /// What Summit tried ("fix missing files and duplicates", "restore 2026…").
    public var action: String
    /// Which code asked ("rbhealth.fix").
    public var caller: String
}

public struct RBLock: Decodable, Sendable, Hashable {
    public var locked = true
    /// Unlocked for the next write only (re-locks after it).
    public var once = false
    public var at: Double?
    /// The latest writes the lock turned into no-ops, newest first.
    public var blocked: [RBBlocked] = []
    public init(locked: Bool = true, once: Bool = false) { self.locked = locked; self.once = once }
    enum CodingKeys: String, CodingKey { case locked, once, at, blocked }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        locked = c.v(.locked, true); once = c.v(.once, false); at = c.v(.at, Double?.none); blocked = c.v(.blocked, [])
    }
}

public struct RBRunning: Decodable, Sendable {
    /// rekordbox is open on this Mac (writes would be overwritten when it closes, so they're refused).
    public var running: Bool
    public var lock: RBLock
}

public struct RBBackup: Decodable, Sendable, Hashable, Identifiable {
    /// "20261215-184210" (folder name, local time).
    public var stamp: String
    /// "before: fix missing files and duplicates"
    public var note: String?
    /// What the change after this backup did (relocated, merged, …), when recorded.
    public var counts: [String: Int] = [:]
    public var id: String { stamp }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: AnyKey.self)
        stamp = c.v(AnyKey("stamp"), ""); note = c.v(AnyKey("note"), String?.none)
        for k in c.allKeys where k.stringValue != "stamp" && k.stringValue != "note" {
            if let n = try? c.decode(Int.self, forKey: k) { counts[k.stringValue] = n }
        }
    }
    /// The stamp as a date.
    public var date: Date? {
        let f = DateFormatter(); f.dateFormat = "yyyyMMdd-HHmmss"; f.locale = Locale(identifier: "en_US_POSIX")
        return f.date(from: stamp)
    }
}

/// Reply of a guarded write (`/api/rekordbox/restore`, `/api/rekordbox/health/fix`).
public struct RBWriteResult: Decodable, Sendable {
    /// The lock was on: nothing was written (and the attempt is listed under Blocked).
    public var noop = false
    public var locked = false
    public var unchanged = false
    public var restored: String?
    /// The backup taken before the change.
    public var backup: String?
    public var relocated = 0
    public var merged = 0
    public var duplicatesCollected = 0
    public var playlistEntriesMoved = 0
    enum CodingKeys: String, CodingKey {
        case noop, locked, unchanged, restored, backup, relocated, merged
        case duplicatesCollected = "duplicates_collected", playlistEntriesMoved = "playlist_entries_moved"
    }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        noop = c.v(.noop, false); locked = c.v(.locked, false); unchanged = c.v(.unchanged, false)
        restored = c.v(.restored, String?.none); backup = c.v(.backup, String?.none)
        relocated = c.v(.relocated, 0); merged = c.v(.merged, 0)
        duplicatesCollected = c.v(.duplicatesCollected, 0); playlistEntriesMoved = c.v(.playlistEntriesMoved, 0)
    }
}

// MARK: - Library health (GET /api/rekordbox/health)

public struct RBEntry: Decodable, Sendable, Hashable, Identifiable {
    public var id: String
    public var title: String
    public var artist: String
    public var path: String
    public var cues: Int
    public var playlists: Int
    public var plays: Int
    /// "2025-06-13"
    public var added: String
    public var inDupPlaylist: Bool
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: AnyKey.self)
        id = c.v(AnyKey("id"), ""); title = c.v(AnyKey("title"), ""); artist = c.v(AnyKey("artist"), "")
        path = c.v(AnyKey("path"), ""); cues = c.v(AnyKey("cues"), 0); playlists = c.v(AnyKey("playlists"), 0)
        plays = c.v(AnyKey("plays"), 0); added = c.v(AnyKey("added"), ""); inDupPlaylist = c.v(AnyKey("in_dup_playlist"), false)
    }
}

public struct RBMissing: Decodable, Sendable, Hashable, Identifiable {
    public var entry: RBEntry
    /// Possible files (closest first, ≤ 4).
    public var candidates: [String]
    /// "relocate", "merge" or nil (can't be fixed).
    public var action: String?
    /// The file it will be pointed at.
    public var new: String?
    /// The other rekordbox entry for that file (merge).
    public var other: RBEntry?
    /// Why (plain language, from the server).
    public var reason: String
    public var id: String { entry.id }
    public var fixable: Bool { action != nil }
    public init(from decoder: Decoder) throws {
        entry = try RBEntry(from: decoder)
        let c = try decoder.container(keyedBy: AnyKey.self)
        candidates = c.v(AnyKey("candidates"), []); action = c.v(AnyKey("action"), String?.none)
        new = c.v(AnyKey("new"), String?.none); other = c.v(AnyKey("other"), RBEntry?.none); reason = c.v(AnyKey("reason"), "")
    }
}

public struct RBDuplicate: Decodable, Sendable, Hashable, Identifiable {
    public var path: String
    /// The entry that stays (most cues, playlists, plays).
    public var keep: RBEntry
    public var extra: [RBEntry]
    /// Set when every entry is already queued for removal.
    public var warn: String?
    public var id: String { keep.id }
}

public struct RBAbsent: Decodable, Sendable, Hashable, Identifiable {
    /// Summit track id.
    public var id: String
    public var artist: String
    public var title: String
    public var i: Int?
}

public struct RBHealth: Decodable, Sendable {
    public var total = 0
    public var streaming = 0
    public var missing: [RBMissing] = []
    public var duplicates: [RBDuplicate] = []
    /// Entries already in the "Duplicates – remove" playlist.
    public var dupPlaylist = 0
    public var notInRb = 0
    public var notInRbList: [RBAbsent] = []
    public var fixable = 0
    public var at: Double = 0
    public var error: String?
    public var running = false
    public var lock = RBLock()
    public var backups: [RBBackup] = []
    enum CodingKeys: String, CodingKey {
        case total, streaming, missing, duplicates, dupPlaylist = "dup_playlist", notInRb = "not_in_rb"
        case notInRbList = "not_in_rb_list", fixable, at, error, running, lock, backups
    }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        total = c.v(.total, 0); streaming = c.v(.streaming, 0); missing = c.v(.missing, []); duplicates = c.v(.duplicates, [])
        dupPlaylist = c.v(.dupPlaylist, 0); notInRb = c.v(.notInRb, 0); notInRbList = c.v(.notInRbList, [])
        fixable = c.v(.fixable, 0); at = c.v(.at, 0); error = c.v(.error, String?.none); running = c.v(.running, false)
        lock = c.v(.lock, RBLock()); backups = c.v(.backups, [])
    }
    /// Missing entries with a file found again.
    public var foundAgain: Int { missing.filter(\.fixable).count }
    public var lost: Int { missing.count - foundAgain }
    /// Duplicates whose extra entries still need collecting.
    public var dupsToCollect: Int { duplicates.filter { $0.warn == nil }.reduce(0) { $0 + $1.extra.filter { !$0.inDupPlaylist }.count } }
}

// MARK: - Loudness (GET /api/loudness)

public struct LoudRow: Decodable, Sendable, Hashable, Identifiable {
    /// Summit track id.
    public var id: String
    public var lufs: Double
    public var peak: Double?
    public var lra: Double?
    public var artist: String
    public var title: String
    /// dB to add (negative: turn down) to sit at the library median.
    public var trim: Double
    /// Boosting by `trim` would pass 0 dBTP.
    public var clips: Bool
    enum CodingKeys: String, CodingKey { case id, lufs, peak, lra, artist, title, trim, clips }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = c.v(.id, ""); lufs = c.v(.lufs, 0); peak = c.v(.peak, Double?.none); lra = c.v(.lra, Double?.none)
        artist = c.v(.artist, ""); title = c.v(.title, ""); trim = c.v(.trim, 0); clips = c.v(.clips, false)
    }
}

/// A server job (`summit <cmd>` subprocess) as `/api/loudness` etc. report it.
public struct JobState: Decodable, Sendable, Hashable {
    public var running = false
    public var stage: String?
    /// [done, total]
    public var progress: [Int]?
    /// Exit code once finished (0 = ok).
    public var code: Int?
    public var stopped = false
    /// Last lines of the job's output.
    public var log: [String] = []
    public init() {}
    enum CodingKeys: String, CodingKey { case running, stage, progress, code, stopped, log }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        running = c.v(.running, false); stage = c.v(.stage, String?.none); progress = c.v(.progress, [Int]?.none)
        code = c.v(.code, Int?.none); stopped = c.v(.stopped, false); log = c.v(.log, [])
    }
    public var done: Int? { progress.flatMap { $0.count == 2 ? $0[0] : nil } }
    public var total: Int? { progress.flatMap { $0.count == 2 ? $0[1] : nil } }
    public var failed: Bool { !running && !stopped && (code ?? 0) != 0 }
}

public struct Loudness: Decodable, Sendable {
    public var total = 0
    public var measured = 0
    public var failed = 0
    public var pending = 0
    /// The library's typical level (median LUFS); nil before anything is measured.
    public var median: Double?
    /// How far from the median counts as an outlier (dB).
    public var outlierDb = 3.0
    /// 1-LUFS buckets: (lower edge, count), −30…0.
    public var hist: [(bucket: Int, n: Int)] = []
    public var nQuiet = 0
    public var nLoud = 0
    public var quiet: [LoudRow] = []
    public var loud: [LoudRow] = []
    public var job = JobState()
    enum CodingKeys: String, CodingKey {
        case total, measured, failed, pending, median, outlierDb = "outlier_db", hist, nQuiet = "n_quiet", nLoud = "n_loud", quiet, loud, job
    }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        total = c.v(.total, 0); measured = c.v(.measured, 0); failed = c.v(.failed, 0); pending = c.v(.pending, 0)
        median = c.v(.median, Double?.none); outlierDb = c.v(.outlierDb, 3.0)
        let raw: [[Double]] = c.v(.hist, [])
        hist = raw.compactMap { $0.count == 2 ? (Int($0[0]), Int($0[1])) : nil }
        nQuiet = c.v(.nQuiet, 0); nLoud = c.v(.nLoud, 0); quiet = c.v(.quiet, []); loud = c.v(.loud, []); job = c.v(.job, JobState())
    }
}

public struct LoudOutliers: Decodable, Sendable {
    public var ids: [String]
    /// "Quiet: −3 dB or more from −8.3 LUFS"
    public var name: String
}

/// Per track, from `/api/track/info` `loudness`.
public struct TrackLoudness: Decodable, Sendable, Hashable {
    public var lufs: Double?
    public var peak: Double?
    public var lra: Double?
    public var error: String?
    public var median: Double?
    public var trim: Double?
}

// MARK: - Endpoints

public extension APIClient {
    /// My Tags coverage. `refresh`: read rekordbox again (else the server's cached reading).
    func rekordboxTagging(refresh: Bool = false) async throws -> RBTagging {
        try await get("/api/rekordbox/tagging", query: refresh ? ["refresh": "1"] : [:], timeout: 120)
    }

    func rekordboxRunning() async throws -> RBRunning { try await get("/api/rekordbox/running", timeout: 10) }

    /// The user's lock switch. Call ONLY from a button the user pressed: Summit never unlocks rekordbox on its own.
    func setRekordboxLock(locked: Bool, once: Bool = false) async throws -> RBLock {
        try await post("/api/rekordbox/lock", ["locked": .bool(locked), "once": .bool(once)])
    }

    /// Put rekordbox's library back to a backup (rbguard; a no-op while locked, 423 while rekordbox is open).
    func restoreRekordbox(stamp: String) async throws -> RBWriteResult {
        try await post("/api/rekordbox/restore", ["stamp": .string(stamp)], timeout: 120)
    }

    func rekordboxHealth(refresh: Bool = false) async throws -> RBHealth {
        try await get("/api/rekordbox/health", query: refresh ? ["refresh": "1"] : [:], timeout: 120)
    }

    /// Fix missing files and collect duplicates (only these rekordbox entry ids, if given). Backs up first; no-op while locked.
    func fixRekordboxHealth(ids: [String]? = nil) async throws -> RBWriteResult {
        try await post("/api/rekordbox/health/fix", ["ids": ids.map { JSONValue($0) } ?? .null], timeout: 300)
    }

    func loudness() async throws -> Loudness { try await get("/api/loudness", timeout: 30) }

    @discardableResult
    func startLoudness() async throws -> JobState { try await post("/api/loudness/run") }

    @discardableResult
    func stopLoudness() async throws -> JobState { try await delete("/api/loudness/run") }

    /// Every quiet (or loud) outlier, furthest first, and a playlist name for them.
    func loudnessOutliers(_ which: String) async throws -> LoudOutliers {
        try await get("/api/loudness/outliers", query: ["which": which])
    }

    /// `/api/track/info` with its loudness decoded.
    func trackLoudness(index: Int) async throws -> TrackLoudness? {
        try await trackInfo(index: index).loudness.flatMap { $0.isNull ? nil : try? $0.decode(TrackLoudness.self) }
    }
}
