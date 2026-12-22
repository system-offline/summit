// Swift wrapper over Summit's Rust core (perform/core, C ABI perform/ffi/include/summit_core.h).
//
// Compiled only with SUMMIT_CORE defined, because today's libperform_ffi.a is built without the `core` feature.
// To switch on (see perform/core/SCHEMA.md "Switching the app over"):
//   1. mac/scripts/build-engine.sh: `cargo build --release -p perform_ffi --features core ...`
//   2. CPerformEngine/module.modulemap: add `header "../../../perform/ffi/include/summit_core.h"` (or copy the
//      header into include/) next to perform_engine.h.
//   3. Package.swift, PerformEngine target: swiftSettings `.define("SUMMIT_CORE")`.
#if SUMMIT_CORE
import CPerformEngine
import Foundation

public enum CoreError: Error, CustomStringConvertible {
    case open(String)
    case call(method: String, message: String)
    case decode(method: String, message: String)

    public var description: String {
        switch self {
        case .open(let m): return "core: open failed: \(m)"
        case .call(let method, let m): return "core.\(method): \(m)"
        case .decode(let method, let m): return "core.\(method): bad reply: \(m)"
        }
    }
}

// MARK: - Models (field names follow the JSON; snake_case is converted)

public struct CoreTrackRow: Codable, Sendable, Identifiable, Hashable {
    public var id: Int64
    public var uid: String
    public var title: String?
    public var artist: String?
    public var album: String?
    public var genre: String?
    public var label: String?
    public var year: Int?
    public var durationMs: Int64?
    public var bpm: Double?
    public var key: String?
    public var lufs: Double?
    public var addedAt: Int64
    public var artworkId: Int64?
    public var path: String?
    public var missing: Bool
    public var liked: Bool
    public var hasShow: Bool
}

public struct CoreTrackQuery: Codable, Sendable {
    public var search: String?
    public var playlistId: Int64?
    public var liked = false
    public var includeMissing = false
    public var includeHidden = false
    /// added_at | title | artist | album | bpm | key | year | duration | genre | label | playlist
    public var sort: String?
    public var desc = false
    public var limit: Int?
    public var offset: Int?
    public init(search: String? = nil, playlistId: Int64? = nil, liked: Bool = false, sort: String? = nil, desc: Bool = false) {
        self.search = search
        self.playlistId = playlistId
        self.liked = liked
        self.sort = sort
        self.desc = desc
    }
}

public struct CoreTempoMarker: Codable, Sendable, Hashable {
    public var positionMs: Double
    public var bpm: Float
    public var beatInBar: UInt8
    /// bit 0: user-placed, bit 1: anchor
    public var flags: UInt8
    public init(positionMs: Double, bpm: Float, beatInBar: UInt8, flags: UInt8 = 1) {
        self.positionMs = positionMs
        self.bpm = bpm
        self.beatInBar = beatInBar
        self.flags = flags
    }
}

public struct CoreBeatgrid: Codable, Sendable, Hashable {
    public var id: Int64 = 0
    /// analyzed | user | imported
    public var source: String = "user"
    public var importedFrom: String?
    public var analyzerVersion: Int?
    public var isActive = false
    public var bpm: Double
    public var firstBeatMs: Double
    public var beatsPerBar: Int = 4
    /// Empty = static grid.
    public var markers: [CoreTempoMarker] = []
    public var confidence: Double?
    public init(bpm: Double, firstBeatMs: Double, beatsPerBar: Int = 4, markers: [CoreTempoMarker] = []) {
        self.bpm = bpm
        self.firstBeatMs = firstBeatMs
        self.beatsPerBar = beatsPerBar
        self.markers = markers
    }
}

/// [onebar] Which grid the app counts beats and bars on: the user's, else the active one if it has a real first beat,
/// else the analysed one. Never the plain active row: an imported BPM has no beat 1.
public struct CorePlayedGrid: Codable, Sendable, Hashable {
    public var grid: CoreBeatgrid
    /// user | active | analyzed | octave | tempo | no_beat1
    public var why: String
    /// The user should confirm it.
    public var check: Bool
    /// The BPM known before (imported), when `grid` is another grid.
    public var knownBpm: Double?
}

public struct CoreKey: Codable, Sendable, Hashable {
    public var source: String
    public var key: String
    public var confidence: Double?
    public var isActive: Bool
}

public struct CoreCue: Codable, Sendable, Hashable {
    public var id: Int64 = 0
    /// load | memory | hot
    public var kind: String
    /// Hot cue slot 0…7 (A…H).
    public var slot: Int?
    public var startMs: Double
    /// Set = loop.
    public var endMs: Double?
    public var name: String?
    /// #rrggbb
    public var color: String?
    public var source: String = "user"
    public init(kind: String, slot: Int? = nil, startMs: Double, endMs: Double? = nil, name: String? = nil, color: String? = nil) {
        self.kind = kind
        self.slot = slot
        self.startMs = startMs
        self.endMs = endMs
        self.name = name
        self.color = color
    }
}

public struct CoreShowInfo: Codable, Sendable, Hashable {
    public var id: Int64
    public var uid: String
    public var trackId: Int64
    public var version: Int
    public var source: String
    public var name: String?
    public var style: String?
    public var generator: String?
    public var isActive: Bool
    public var createdAt: Int64
}

public struct CoreAnalysisState: Codable, Sendable, Hashable {
    public var kind: String
    public var version: Int
    public var status: String
    public var error: String?
    public var finishedAt: Int64?
    public var runMs: Int64?
}

/// Everything about one track (tracks.get).
public struct CoreTrack: Codable, Sendable {
    public var id: Int64
    public var uid: String
    public var title: String?
    public var artist: String?
    public var albumArtist: String?
    public var album: String?
    public var remixer: String?
    public var composer: String?
    public var genre: String?
    public var label: String?
    public var year: Int?
    public var trackNo: Int?
    public var discNo: Int?
    public var grouping: String?
    public var comment: String?
    public var durationMs: Int64?
    public var bpm: Double?
    public var bpmSource: String?
    public var key: String?
    public var keySource: String?
    public var gridLocked: Bool
    public var keyLocked: Bool
    public var lufs: Double?
    public var previewMs: Double?
    public var path: String?
    public var missing: Bool
    public var liked: Bool
    public var hasShow: Bool
    public var hidden: Bool
    public var artworkId: Int64?
    /// Fields the user edited (rescans keep them).
    public var edited: [String]
    public var analysis: [CoreAnalysisState]
    public var cues: [CoreCue]
    public var grids: [CoreBeatgrid]
    /// [onebar] The grid decks play, and why (`library::played_grid`).
    public var played: CorePlayedGrid?
    public var keys: [CoreKey]
    public var shows: [CoreShowInfo]
}

public struct CorePlaylistNode: Codable, Sendable, Identifiable, Hashable {
    public var id: Int64
    public var uid: String
    public var parentId: Int64?
    /// folder | playlist | smart
    public var kind: String
    public var name: String
    public var position: Double
    public var count: Int
    public var version: Int
}

public struct CoreScanStats: Codable, Sendable, Hashable {
    public var seen, unchanged, new, updated, moved, skipped, unreadable, missing, returned, ms: Int
}

public struct CoreScanProgress: Codable, Sendable, Equatable {
    public var running: Bool
    public var folder: String?
    public var done: Int
    public var total: Int
    public var last: CoreScanStats?
    public var lastError: String?
}

public struct CoreWatchFolder: Codable, Sendable, Identifiable, Hashable {
    public var id: Int64
    public var path: String
    public var name: String?
    public var enabled: Bool
    public var lastScanAt: Int64?
    public var lastScanStats: CoreScanStats?
    /// ok | offline | error
    public var status: String
    public var error: String?
    public var tracks: Int
}

public struct CoreAnalysisStatus: Codable, Sendable, Equatable {
    public var running: Bool
    public var workers: Int
    public var kinds: [String]
    /// kind → status → count
    public var counts: [String: [String: Int]]
    public var current: [String]
    /// [crashproof] Held while a deck plays (`analysis.pause`); older cores leave it out.
    public var paused: Bool?
    public var pausedReason: String?
}

public struct CoreCounts: Codable, Sendable, Equatable {
    public var tracks, missing, hidden, playlists, likes, shows: Int
}

public struct CoreStatus: Codable, Sendable, Equatable {
    public var schema: Int
    public var path: String
    public var counts: CoreCounts
    public var scan: CoreScanProgress
    public var watching: Bool
    public var analysis: CoreAnalysisStatus
}

public struct CoreImportReport: Codable, Sendable {
    /// (what, rows in the source, rows written)
    public var counts: [[CoreJSON]]
    public var notes: [String]
    public var ms: Int
}

/// Any JSON value (for method params and untyped replies).
public enum CoreJSON: Codable, Sendable, Hashable {
    case null, bool(Bool), int(Int64), double(Double), string(String), array([CoreJSON]), object([String: CoreJSON])

    public init(from d: Decoder) throws {
        let c = try d.singleValueContainer()
        if c.decodeNil() { self = .null }
        else if let b = try? c.decode(Bool.self) { self = .bool(b) }
        else if let i = try? c.decode(Int64.self) { self = .int(i) }
        else if let x = try? c.decode(Double.self) { self = .double(x) }
        else if let s = try? c.decode(String.self) { self = .string(s) }
        else if let a = try? c.decode([CoreJSON].self) { self = .array(a) }
        else { self = .object(try c.decode([String: CoreJSON].self)) }
    }

    public func encode(to e: Encoder) throws {
        var c = e.singleValueContainer()
        switch self {
        case .null: try c.encodeNil()
        case .bool(let b): try c.encode(b)
        case .int(let i): try c.encode(i)
        case .double(let x): try c.encode(x)
        case .string(let s): try c.encode(s)
        case .array(let a): try c.encode(a)
        case .object(let o): try c.encode(o)
        }
    }
}

private struct Envelope<T: Decodable>: Decodable {
    var ok: T?
    var error: String?
}

/// "No parameters" for `SummitCore.call`.
public struct CoreNoParams: Codable, Sendable { public init() {} }

// MARK: - The core

/// Summit's library database + scanner + analysis queue, in-process (Rust).
///
/// Thread rules (why `@unchecked Sendable`): every method may be called from any thread concurrently; the core
/// serialises writes itself and reads run on a pool of connections. Calls do blocking database work
/// (sub-millisecond to a few ms; a 10k-track listing ~10 ms): call them off the main thread where it matters.
/// `scan(…)` and the analysis queue run in the background; poll `status()`.
public final class SummitCore: @unchecked Sendable {
    private let h: OpaquePointer

    private static let decoder: JSONDecoder = {
        let d = JSONDecoder()
        d.keyDecodingStrategy = .convertFromSnakeCase
        return d
    }()

    private static let encoder: JSONEncoder = {
        let e = JSONEncoder()
        e.keyEncodingStrategy = .convertToSnakeCase
        return e
    }()

    /// Opens (creating and migrating if needed) the database at `path`.
    public init(path: String) throws {
        guard let h = sc_open(path) else {
            throw CoreError.open(String(cString: pe_last_error()))
        }
        self.h = h
        SourcesTransport.install()   // [sources] perform/sources talks to the network through URLSession
    }

    deinit { sc_close(h) }

    // MARK: raw calls

    /// Raw method call: params as JSON text, reply as the JSON text of `ok`'s value (or a thrown error).
    public func callRaw(_ method: String, _ paramsJSON: String = "{}") throws -> Data {
        guard let s = sc_call(h, method, paramsJSON) else {
            throw CoreError.call(method: method, message: String(cString: pe_last_error()))
        }
        defer { pe_string_free(s) }
        return Data(bytes: s, count: strlen(s))
    }

    /// Typed call: `params` encoded with snake_case keys, the reply's `ok` decoded as `T`.
    public func call<T: Decodable>(_ method: String, _ params: (some Encodable)? = nil as CoreNoParams?, as: T.Type = T.self) throws -> T {
        let p: String
        if let params {
            p = String(decoding: try Self.encoder.encode(params), as: UTF8.self)
        } else {
            p = "{}"
        }
        let data = try callRaw(method, p)
        let env: Envelope<T>
        do {
            env = try Self.decoder.decode(Envelope<T>.self, from: data)
        } catch {
            throw CoreError.decode(method: method, message: "\(error)")
        }
        if let e = env.error { throw CoreError.call(method: method, message: e) }
        guard let ok = env.ok else {
            // `ok: null` is a valid reply for optional T.
            if let v = Optional<Any>.none as? T { return v }
            throw CoreError.decode(method: method, message: "missing ok")
        }
        return ok
    }

    @discardableResult
    private func run(_ method: String, _ params: [String: CoreJSON]) throws -> CoreJSON {
        try call(method, params, as: CoreJSON.self)
    }

    // MARK: status

    public func status() throws -> CoreStatus { try call("status", as: CoreStatus.self) }

    // MARK: tracks

    /// The library listing. Uses the compact binary row format (10k rows decode in a few ms; JSON would take ~100).
    public func tracks(_ q: CoreTrackQuery = CoreTrackQuery()) throws -> [CoreTrackRow] {
        let qs = String(decoding: try Self.encoder.encode(q), as: UTF8.self)
        var len = 0
        guard let p = sc_tracks(h, qs, &len) else {
            throw CoreError.call(method: "tracks", message: String(cString: pe_last_error()))
        }
        defer { pe_bytes_free(p, len) }
        guard let rows = Self.decodeRows(UnsafeRawBufferPointer(start: p, count: len)) else {
            throw CoreError.decode(method: "tracks", message: "malformed row data")
        }
        return rows
    }

    /// Decoder for "SCT1" (summit_core::library::encode_rows).
    static func decodeRows(_ b: UnsafeRawBufferPointer) -> [CoreTrackRow]? {
        var o = 0
        func need(_ n: Int) -> Bool { o + n <= b.count }
        func i64() -> Int64 { defer { o += 8 }; return Int64(littleEndian: b.loadUnaligned(fromByteOffset: o, as: Int64.self)) }
        func f64() -> Double { defer { o += 8 }; return Double(bitPattern: UInt64(littleEndian: b.loadUnaligned(fromByteOffset: o, as: UInt64.self))) }
        func i32() -> Int32 { defer { o += 4 }; return Int32(littleEndian: b.loadUnaligned(fromByteOffset: o, as: Int32.self)) }
        func u32() -> UInt32 { defer { o += 4 }; return UInt32(littleEndian: b.loadUnaligned(fromByteOffset: o, as: UInt32.self)) }
        func str() -> String?? {
            guard need(4) else { return .none }
            let n = u32()
            if n == UInt32.max { return .some(nil) }
            guard need(Int(n)) else { return .none }
            defer { o += Int(n) }
            return .some(String(decoding: UnsafeRawBufferPointer(rebasing: b[o..<o + Int(n)]), as: UTF8.self))
        }
        guard b.count >= 8, b[0] == 0x53, b[1] == 0x43, b[2] == 0x54, b[3] == 0x31 else { return nil }
        o = 4
        let count = Int(u32())
        var rows: [CoreTrackRow] = []
        rows.reserveCapacity(count)
        for _ in 0..<count {
            guard need(8 * 6 + 4 + 1) else { return nil }
            let id = i64(), added = i64(), dur = i64(), art = i64(), bpm = f64(), lufs = f64(), year = i32()
            let flags = b[o]
            o += 1
            guard let uid = str(), let title = str(), let artist = str(), let album = str(), let genre = str(),
                  let label = str(), let key = str(), let path = str() else { return nil }
            rows.append(CoreTrackRow(
                id: id, uid: uid ?? "", title: title, artist: artist, album: album, genre: genre, label: label,
                year: year == 0 ? nil : Int(year), durationMs: dur < 0 ? nil : dur, bpm: bpm.isNaN ? nil : bpm, key: key,
                lufs: lufs.isNaN ? nil : lufs, addedAt: added, artworkId: art < 0 ? nil : art, path: path,
                missing: flags & 1 != 0, liked: flags & 2 != 0, hasShow: flags & 4 != 0))
        }
        return rows
    }

    public func track(id: Int64) throws -> CoreTrack? {
        try call("tracks.get", ["id": CoreJSON.int(id)], as: CoreTrack?.self)
    }

    public func track(uid: String) throws -> CoreTrack? {
        try call("tracks.get", ["uid": CoreJSON.string(uid)], as: CoreTrack?.self)
    }

    /// Edit metadata (Summit's own; files are never written). `.null` clears a field and forgets the edit.
    public func updateTrack(id: Int64, fields: [String: CoreJSON]) throws {
        try run("tracks.update", ["id": .int(id), "fields": .object(fields)])
    }

    public func setLiked(id: Int64, _ liked: Bool) throws {
        try run("tracks.like", ["id": .int(id), "liked": .bool(liked)])
    }

    public func setHidden(id: Int64, _ hidden: Bool) throws {
        try run("tracks.hide", ["id": .int(id), "hidden": .bool(hidden)])
    }

    // MARK: tempo, grid, key (manual editing; user values lock the track against re-analysis)

    public func grids(trackID: Int64) throws -> [CoreBeatgrid] {
        try call("grid.list", ["id": CoreJSON.int(trackID)], as: [CoreBeatgrid].self)
    }

    /// Save the user's grid (activates it and locks the track's grid).
    public func setGrid(trackID: Int64, _ grid: CoreBeatgrid) throws {
        struct P: Encodable { var id: Int64; var grid: CoreBeatgrid; var source = "user" }
        _ = try call("grid.set", P(id: trackID, grid: grid), as: CoreJSON.self)
    }

    /// Back to the analyzer's grid (unlocks; keeps the user's grid unless `discardUser`).
    public func resetGrid(trackID: Int64, discardUser: Bool = false) throws {
        try run("grid.reset", ["id": .int(trackID), "discard_user": .bool(discardUser)])
    }

    /// source: analyzed | user | imported
    public func activateGrid(trackID: Int64, source: String) throws {
        try run("grid.activate", ["id": .int(trackID), "source": .string(source)])
    }

    public func lockGrid(trackID: Int64, _ locked: Bool) throws {
        try run("grid.lock", ["id": .int(trackID), "locked": .bool(locked)])
    }

    /// Key in any common spelling (8A, Am, A minor, F#m); stored as Camelot.
    public func setKey(trackID: Int64, _ key: String) throws {
        try run("key.set", ["id": .int(trackID), "key": .string(key)])
    }

    public func resetKey(trackID: Int64, discardUser: Bool = false) throws {
        try run("key.reset", ["id": .int(trackID), "discard_user": .bool(discardUser)])
    }

    public func lockKey(trackID: Int64, _ locked: Bool) throws {
        try run("key.lock", ["id": .int(trackID), "locked": .bool(locked)])
    }

    // MARK: cues

    public func cues(trackID: Int64) throws -> [CoreCue] {
        try call("cues.get", ["id": CoreJSON.int(trackID)], as: [CoreCue].self)
    }

    /// Replace all of a track's cues.
    public func setCues(trackID: Int64, _ cues: [CoreCue]) throws {
        struct P: Encodable { var id: Int64; var cues: [CoreCue] }
        _ = try call("cues.set", P(id: trackID, cues: cues), as: CoreJSON.self)
    }

    // MARK: playlists

    /// The whole tree, depth-first (parentId + position give the shape).
    public func playlists() throws -> [CorePlaylistNode] { try call("playlists.list", as: [CorePlaylistNode].self) }

    /// A playlist's tracks in order (missing ones included, flagged).
    public func playlistTracks(id: Int64) throws -> [CoreTrackRow] {
        var q = CoreTrackQuery(playlistId: id)
        q.includeMissing = true
        return try tracks(q)
    }

    /// kind: playlist | folder | smart
    public func createPlaylist(name: String, kind: String = "playlist", parentID: Int64? = nil) throws -> Int64 {
        struct R: Decodable { var id: Int64 }
        var p: [String: CoreJSON] = ["name": .string(name), "kind": .string(kind)]
        if let parentID { p["parent_id"] = .int(parentID) }
        return try call("playlists.create", p, as: R.self).id
    }

    public func renamePlaylist(id: Int64, name: String) throws {
        try run("playlists.update", ["id": .int(id), "name": .string(name)])
    }

    public func movePlaylist(id: Int64, parentID: Int64?, position: Double? = nil) throws {
        var p: [String: CoreJSON] = ["id": .int(id), "parent_id": parentID.map { .int($0) } ?? .null]
        if let position { p["position"] = .double(position) }
        try run("playlists.update", p)
    }

    public func deletePlaylist(id: Int64) throws { try run("playlists.delete", ["id": .int(id)]) }

    /// Replace the contents (the new order).
    public func setPlaylistTracks(id: Int64, trackIDs: [Int64]) throws {
        try run("playlists.set_tracks", ["id": .int(id), "tracks": .array(trackIDs.map { .int($0) })])
    }

    public func addToPlaylist(id: Int64, trackIDs: [Int64]) throws {
        try run("playlists.add", ["id": .int(id), "tracks": .array(trackIDs.map { .int($0) })])
    }

    public func recordPlay(trackID: Int64, seconds: Double, context: String = "listen", deck: Int? = nil) throws {
        var p: [String: CoreJSON] = ["id": .int(trackID), "secs": .double(seconds), "client": .string("mac"), "context": .string(context)]
        if let deck { p["deck"] = .int(Int64(deck)) }
        try run("plays.record", p)
    }

    // MARK: watch folders and scanning

    public func watchFolders() throws -> [CoreWatchFolder] { try call("folders.list", as: [CoreWatchFolder].self) }

    @discardableResult
    public func addWatchFolder(path: String) throws -> Int64 {
        struct R: Decodable { var id: Int64 }
        return try call("folders.add", ["path": CoreJSON.string(path)], as: R.self).id
    }

    public func removeWatchFolder(id: Int64) throws { try run("folders.remove", ["id": .int(id)]) }

    /// Starts a background scan (all folders, or one). Poll `scanProgress()` / `status()`.
    public func scan(folderID: Int64? = nil, force: Bool = false) throws {
        var p: [String: CoreJSON] = ["force": .bool(force)]
        if let folderID { p["folder_id"] = .int(folderID) }
        try run("scan.start", p)
    }

    public func scanProgress() throws -> CoreScanProgress { try call("scan.progress", as: CoreScanProgress.self) }

    /// FSEvents on every enabled watch folder: changes are picked up automatically.
    public func startWatching() throws { try run("watch.start", [:]) }
    public func stopWatching() throws { try run("watch.stop", [:]) }

    // MARK: analysis

    @discardableResult
    public func enqueueAnalysis(trackIDs: [Int64] = [], kinds: [String] = [], priority: Int = 0, force: Bool = false) throws -> Int {
        struct R: Decodable { var queued: Int }
        return try call("analysis.enqueue", [
            "tracks": CoreJSON.array(trackIDs.map { .int($0) }), "kinds": .array(kinds.map { .string($0) }),
            "priority": .int(Int64(priority)), "force": .bool(force),
        ], as: R.self).queued
    }

    public func startAnalysis(workers: Int = 2) throws { try run("analysis.start", ["workers": .int(Int64(workers))]) }
    public func stopAnalysis() throws { try run("analysis.stop", [:]) }
    public func analysisStatus() throws -> CoreAnalysisStatus { try call("analysis.status", as: CoreAnalysisStatus.self) }

    // MARK: lighting

    public func shows(trackID: Int64) throws -> [CoreShowInfo] {
        try call("shows.list", ["id": CoreJSON.int(trackID)], as: [CoreShowInfo].self)
    }

    /// The show JSON (perform/LIGHTING.md): the active one, or a given version.
    public func showData(trackID: Int64, showID: Int64? = nil) throws -> Data? {
        var p: [String: CoreJSON] = ["id": .int(trackID)]
        if let showID { p["show_id"] = .int(showID) }
        let v = try call("shows.get", p, as: CoreJSON.self)
        if v == .null { return nil }
        return try JSONEncoder().encode(v)
    }

    /// Adds a new version of the track's show (and makes it active). `showJSON` is the Show document.
    @discardableResult
    public func putShow(trackID: Int64, showJSON: Data, source: String = "generated", style: String? = nil, params: CoreJSON? = nil) throws -> Int64 {
        struct R: Decodable { var id: Int64 }
        let data = try JSONDecoder().decode(CoreJSON.self, from: showJSON)
        var show: [String: CoreJSON] = ["source": .string(source), "data": data]
        if let style { show["style"] = .string(style) }
        if let params { show["params"] = params }
        return try call("shows.put", ["id": CoreJSON.int(trackID), "show": .object(show)], as: R.self).id
    }

    public func activateShow(showID: Int64) throws { try run("shows.activate", ["show_id": .int(showID)]) }

    // MARK: bulk bytes

    /// Embedded cover art (JPEG/PNG), read from the music file on demand.
    public func artwork(id: Int64) -> Data? {
        var len = 0
        guard let p = sc_artwork(h, id, &len), len > 0 else { return nil }
        defer { pe_bytes_free(p, len) }
        return Data(bytes: p, count: len)
    }

    /// A stored waveform: (bins per second, bytes). resolution: overview | detail | hires.
    public func waveform(trackID: Int64, resolution: String = "overview") -> (binsPerSecond: Double, data: Data)? {
        var len = 0
        var bps = 0.0
        guard let p = sc_waveform(h, trackID, resolution, &bps, &len), len > 0 else { return nil }
        defer { pe_bytes_free(p, len) }
        return (bps, Data(bytes: p, count: len))
    }

    // MARK: migration

    /// One-time import from a COPY of the legacy summit.db into this (empty) database.
    public func importLegacy(copyOf source: String, libraryRoot: String?) throws -> CoreImportReport {
        var p: [String: CoreJSON] = ["source": .string(source)]
        if let libraryRoot { p["library_root"] = .string(libraryRoot) }
        return try call("legacy.import", p, as: CoreImportReport.self)
    }
}
#endif
