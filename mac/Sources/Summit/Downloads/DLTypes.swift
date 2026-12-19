// [downloads] The Downloads page's data: what the core says (the delta: `sc_call "downloads.*"`, perform/core
// src/downloads) and what the service layer says (accounts, lists, jobs, store matches: `sc_call "sources.*"`,
// perform/sources). All decoded with snake_case → camelCase.
import Foundation
import PerformEngine
import SummitKit

// MARK: - the delta (core)

struct DLWhy: Decodable, Hashable, Sendable {
    var confidence: Double
    var strong: Bool
    var isrc: Bool
    /// exact | fuzzy
    var title: String
    /// same | partial | remixer | unknown | different
    var artist: String
    /// close | near | far | unknown
    var duration: String
    /// same | cut | different
    var version: String
    var remoteMs: Int64?
    var localMs: Int64?
    var user: Bool
}

struct DLMatch: Decodable, Hashable, Sendable {
    var trackId: Int64
    var trackUid: String
    var title: String
    var artist: String
    var why: DLWhy
}

/// The groups the page lists, top to bottom.
enum DLGroup: String, CaseIterable, Sendable, Hashable {
    case staged, syncing, handed, ready, needsYou = "needs_you", unavailable, toBuy = "to_buy", have, ignored
    /// Groups that are "new to you": counted on a list's badge.
    static let new: [DLGroup] = [.ready, .needsYou, .unavailable, .toBuy]
}

/// Where the DJ gets a track Summit can't fetch (the service layer's `Availability`).
struct DLLink: Decodable, Hashable, Sendable {
    var how: String
    var url: String?
    var gate: String?
    var store: String?
    var label: String?
}

struct DLCarted: Codable, Hashable, Sendable {
    var service: String
    var title: String
    var artist: String
    var url: String?
    /// added | already_in_cart | wishlisted | needs_you
    var result: String
}

struct DLEdit: Codable, Hashable, Sendable {
    var title: String?
    var artist: String?
    var mix: String?
    var album: String?
    var playlists: [String]?
    var artPath: String?
    var addedTo: [String]?
}

struct DLItem: Decodable, Identifiable, Hashable, Sendable {
    var id: Int64
    var service: String
    var extId: String
    var title: String
    var artist: String
    var album: String?
    var label: String?
    var durationMs: Int64?
    var url: String?
    var artUrl: String?
    var availability: String
    var format: String?
    var group: String
    var sources: [Int64]
    var job: String?
    var link: DLLink?
    var carted: DLCarted?
    var stage: String?
    var stageError: String?
    var stagedPath: String?
    var edit: DLEdit?
    var playlists: [String]
    var match: DLMatch?
    var others: [DLMatch]
    var imported: Bool
    var firstSeenAt: Int64

    var groupKind: DLGroup { DLGroup(rawValue: group) ?? .unavailable }
}

struct DLSource: Decodable, Identifiable, Hashable, Sendable {
    var id: Int64
    var service: String
    var kind: String
    var extId: String
    var name: String
    var url: String?
    var enabled: Bool
    var playlistName: String
    var remoteCount: Int?
    var lastCheckedAt: Int64?
    var lastError: String?
    var counts: [String: Int]
    var total: Int

    /// Tracks in this list that aren't in the library (and aren't ignored).
    var newCount: Int { DLGroup.new.reduce(0) { $0 + (counts[$1.rawValue] ?? 0) } }
}

struct DLDelta: Decodable, Sendable {
    var sources: [DLSource]
    var items: [DLItem]
    var counts: [String: Int]
    var libraryTracks: Int
    var ms: Double
}

struct DLBatch: Decodable, Hashable, Sendable {
    var batch: Int64?
    var total: Int
    var waiting: Int
    var inFolder: Int
    var imported: Int
    var failed: Int
    var analysed: Int
    var tracks: [String]
    var playlists: [String]
    var handedAt: Int64?
}

struct DLImported: Decodable, Hashable, Sendable {
    var item: Int64
    var trackId: Int64
    var trackUid: String
    var path: String
    var title: String
    var artist: String
    var playlists: [String]
}

struct DLReconcile: Decodable, Sendable {
    var imported: [DLImported]
    var status: DLBatch
    var scanning: Bool
}

struct DLHandoff: Decodable, Sendable {
    struct Failed: Decodable, Sendable { var item: Int64; var error: String }
    var batch: Int64
    var handed: [Int64]
    var failed: [Failed]
    var folder: String
}

struct DLStagedFile: Decodable, Hashable, Sendable {
    var path: String
    var name: String?
    var format: String?
    var size: Int64
    var title: String?
    var artist: String?
    var album: String?
    var durationMs: Int64
    var sampleRate: Int?
    var bitDepth: Int?
    var bitrate: Int?
    var hasArt: Bool
}

// MARK: - the services (perform/sources model.rs)

struct DLAccount: Decodable, Hashable, Sendable, Identifiable {
    var service: String
    /// needs_setup | signed_out | connected | expired
    var state: String
    /// oauth | web_session | none
    var signIn: String
    var username: String?
    var profileUrl: String?
    var can: [String]
    var hint: String?
    var id: String { service }
    var connected: Bool { state == "connected" }
}

struct DLCollection: Decodable, Hashable, Sendable, Identifiable {
    /// `soundcloud:likes`, `soundcloud:playlist:<id>`, `bandcamp:purchases`, `bandcamp:wishlist`, `bandcamp:cart` …
    var id: String
    var service: String
    /// likes | playlist | purchases | wishlist | cart
    var kind: String
    var title: String
    var trackCount: Int?
    var url: String?
    var selected: Bool
    var refreshedAtMs: Int64?
}

struct DLNeedsYou: Decodable, Hashable, Sendable {
    var url: String
    var reason: String
    var saveTo: String
    var openedAtMs: Int64?
}

struct DLJobFile: Codable, Hashable, Sendable {
    var path: String
    var role: String
    var trackNumber: Int?
    var title: String?
}

struct DLJob: Decodable, Hashable, Sendable, Identifiable {
    var id: String
    /// queued | running | needs_you | done | imported | failed | cancelled
    var state: String
    var needsYou: DLNeedsYou?
    var bytesDone: Int64
    var bytesTotal: Int64?
    var files: [DLJobFile]
    var error: String?
    var errorCode: String?

    var progress: Double? { bytesTotal.flatMap { $0 > 0 ? min(1, Double(bytesDone) / Double($0)) : nil } }
}

/// A store's candidate for a track. Kept whole as JSON too (`raw`): `save_for_purchase` wants it back as given.
struct DLStoreMatch: Hashable, Sendable, Identifiable {
    var service: String
    var remoteId: String
    var title: String
    var artist: String
    var mixName: String?
    var album: String?
    var label: String?
    var durationMs: Int64?
    var url: String
    var price: Double?
    var currency: String?
    var score: Double
    var reasons: [String]
    var raw: Data
    var id: String { "\(service):\(remoteId)" }
}

struct DLSearchLink: Decodable, Hashable, Sendable {
    var service: String
    var url: String
}

struct DLFindResult: Sendable {
    var matches: [DLStoreMatch]
    var links: [DLSearchLink]
    var errors: [String]
}

struct DLCartOutcome: Decodable, Hashable, Sendable {
    /// added | already_in_cart | wishlisted | needs_you
    var result: String
    var cartUrl: String?
    var url: String?
    var reason: String?
    var cartCount: Int?
    var openUrl: String? { cartUrl ?? url }
}

struct DLFolders: Decodable, Hashable, Sendable {
    var staging: String
    var inbox: String
    var alsoWatch: [String]?
}

// MARK: - helpers

enum DLError: Error, CustomStringConvertible {
    case message(String)
    var description: String { if case .message(let m) = self { return m }; return "" }
    /// "<code>: <plain words>" → the plain words; `code` is the part before.
    var plain: String {
        let d = description
        if let r = d.range(of: ": "), d[d.startIndex..<r.lowerBound].allSatisfy({ $0.isLetter || $0 == "_" || $0.isNumber }) { return String(d[r.upperBound...]) }
        return d
    }
    var code: String? {
        let d = description
        guard let r = d.range(of: ": ") else { return nil }
        let c = d[d.startIndex..<r.lowerBound]
        return c.allSatisfy({ $0.isLetter || $0 == "_" }) ? String(c) : nil
    }
}

enum DLJSON {
    static let decoder: JSONDecoder = {
        let d = JSONDecoder()
        d.keyDecodingStrategy = .convertFromSnakeCase
        return d
    }()

    static let encoder: JSONEncoder = {
        let e = JSONEncoder()
        e.keyEncodingStrategy = .convertToSnakeCase
        return e
    }()

    /// A Codable value as a JSON object for `[String: Any]` params.
    static func object<T: Encodable>(_ v: T) -> Any {
        (try? encoder.encode(v)).flatMap { try? JSONSerialization.jsonObject(with: $0, options: [.fragmentsAllowed]) } ?? NSNull()
    }

    /// The `ok` part of an `sc_call` reply as raw JSON, or the error.
    static func ok(_ reply: Data) throws -> Data {
        let head = Data("{\"ok\":".utf8)
        if reply.starts(with: head), reply.last == UInt8(ascii: "}") {
            return reply.subdata(in: (reply.startIndex + head.count)..<(reply.endIndex - 1))
        }
        let msg = ((try? JSONSerialization.jsonObject(with: reply)) as? [String: Any])?["error"] as? String ?? "no reply"
        throw DLError.message(msg)
    }

    static func text(_ v: Any) -> String {
        (try? JSONSerialization.data(withJSONObject: v, options: [.fragmentsAllowed])).map { String(decoding: $0, as: UTF8.self) } ?? "{}"
    }
}

extension SummitCore {
    /// `sc_call` off the main thread; returns the `ok` value's JSON.
    func dlRaw(_ method: String, _ params: String = "{}") async throws -> Data {
        try await Task.detached(priority: .userInitiated) { try DLJSON.ok(try self.callRaw(method, params)) }.value
    }
    func dlRaw(_ method: String, _ params: [String: Any]) async throws -> Data {
        try await dlRaw(method, DLJSON.text(params))
    }
    func dl<T: Decodable & Sendable>(_ method: String, _ params: [String: Any] = [:], as: T.Type = T.self) async throws -> T {
        let d = try await dlRaw(method, params)
        return try DLJSON.decoder.decode(T.self, from: d)
    }
}

func dlDuration(_ ms: Int64?) -> String {
    guard let ms, ms > 0 else { return "" }
    let s = Int((Double(ms) / 1000).rounded())
    return String(format: "%d:%02d", s / 60, s % 60)
}
