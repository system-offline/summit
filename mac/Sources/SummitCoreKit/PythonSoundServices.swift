// `SoundServices` over the Python helper (127.0.0.1:8766): the only code in the core-backed app that asks the helper
// for sound features. It translates between uids and the helper's own track indices (the helper numbers tracks
// in its own order). To be replaced by the Native ML agent's in-process implementation.
import Foundation
import SummitKit

public final class PythonSoundServices: SoundServices, @unchecked Sendable {
    public let helper: APIClient
    public var providerName: String { "the Summit helper" }

    private let lock = NSLock()
    private var order: [String]?
    private var index: [String: Int] = [:]
    /// The helper's rekordbox parts of its library payload (rbPlaylists, rekordbox status), passed through.
    private var rb: (playlists: Any, status: Any)?

    public init(helper: APIClient) { self.helper = helper }

    /// Re-read the helper's library (its track order + rekordbox parts). false when it isn't running.
    @discardableResult
    public func refresh(timeout: TimeInterval = 4) async -> Bool {
        guard let d = try? await helper.data("/api/library", timeout: timeout),
              let o = try? JSONSerialization.jsonObject(with: d) as? [String: Any] else { return false }
        let ids = (o["tracks"] as? [[String: Any]] ?? []).compactMap { $0["id"] as? String }
        lock.withLock {
            order = ids
            index = Dictionary(ids.enumerated().map { ($1, $0) }, uniquingKeysWith: { a, _ in a })
            rb = (o["rbPlaylists"] ?? [], o["rekordbox"] ?? NSNull())
        }
        return true
    }

    public var rekordboxParts: (playlists: Any, status: Any)? { lock.withLock { rb } }

    private func ensureOrder() async throws {
        if lock.withLock({ order != nil }) { return }
        if await refresh(timeout: 10) { return }
        throw SummitError.unreachable(server: helper.hostLabel)
    }

    public func helperIndex(of uid: String) -> Int? { lock.withLock { index[uid] } }

    public func uids(_ idx: [Int]) -> [String] {
        lock.withLock { idx.compactMap { i in order.flatMap { $0.indices.contains(i) ? $0[i] : nil } } }
    }

    // MARK: SoundServices

    public func vibeSearch(_ q: String, n: Int, mode: SearchMode) async throws -> [SoundHit] {
        let hits: [SearchHit] = try await helper.get("/api/search", query: ["q": q, "n": String(n), "mode": mode.rawValue])
        try await ensureOrder()
        return hits.compactMap { h in uids([h.i]).first.map { SoundHit(uid: $0, score: h.score) } }
    }

    public func similar(to uid: String, k: Int, space: String) async throws -> [String] {
        try await ensureOrder()
        guard let i = helperIndex(of: uid) else {
            throw SummitError.other("This track isn't on the sound map yet. New tracks are laid out by Tools › Update library.")
        }
        let r: [Int] = try await helper.get("/api/neighbors", query: ["i": String(i), "k": String(k), "space": space])
        return uids(r)
    }

    public func suggest(for ids: [String], k: Int, space: String) async throws -> [String] {
        let r: [Int] = try await helper.post("/api/suggest", ["ids": JSONValue(ids), "k": JSONValue(k), "space": .string(space)])
        try await ensureOrder()
        return uids(r)
    }

    public func discover(space: String, n: Int, exclude: [String]) async throws -> DiscoverPicks {
        try await ensureOrder()
        let ex = exclude.compactMap { helperIndex(of: $0) }
        let v: JSONValue = try await helper.post("/api/discover", ["space": .string(space), "n": JSONValue(n), "exclude": JSONValue(ex)],
                                                  timeout: 60)
        let ints: (JSONValue?) -> [Int] = { $0?.array?.compactMap(\.int) ?? [] }
        let basis = v["basis"]
        return DiscoverPicks(far: uids(ints(v["far"])), near: uids(ints(v["near"])),
                             basisKind: basis?["kind"]?.string, basisTracks: uids(ints(basis?["tracks"])),
                             plays: basis?["plays"]?.int ?? 0, days: basis?["days"]?.int ?? 0)
    }
}
