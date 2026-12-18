// `SoundServices` in-process (Native ML agent): CLAP vibe search, similar tracks, playlist suggestions and Discover
// answered by perform/ml through `sc_call("ml.*")`. No Python helper, no network: the models run in ONNX Runtime
// inside the app (models in ~/summit/models, exported once by perform/ml/tools/export_models.py).
//
// Also the ML "why"/status view's data (`mlStatus`, `mlTrack`), map placement of new tracks (`layoutNewTracks`)
// and Live mode's pause (`setPaused`).
import Foundation
import PerformEngine
import SummitKit

public final class NativeSoundServices: SoundServices, @unchecked Sendable {
    public let core: SummitCore
    public var providerName: String { "Summit" }

    public init(core: SummitCore, warm: Bool = true) {
        self.core = core
        // Load the CLAP text model in the background so the first "search a vibe" is fast.
        if warm { _ = try? core.callRaw("ml.warm") }
    }

    /// The `ok` value of an `ml.*` call (JSON), or a SummitError with the core's message.
    func ml(_ method: String, _ params: [String: Any] = [:]) throws -> Any {
        let p = try JSONSerialization.data(withJSONObject: params)
        let data: Data
        do { data = try core.callRaw(method, String(decoding: p, as: UTF8.self)) } catch {
            throw SummitError.other("Sound features: \(error)")
        }
        let o = (try? JSONSerialization.jsonObject(with: data, options: [.fragmentsAllowed])) as? [String: Any] ?? [:]
        if let e = o["error"] as? String { throw SummitError.other(e) }
        return o["ok"] ?? NSNull()
    }

    private func off<T: Sendable>(_ f: @escaping @Sendable () throws -> T) async throws -> T {
        try await Task.detached(priority: .userInitiated) { try f() }.value
    }

    // MARK: SoundServices

    public func vibeSearch(_ q: String, n: Int, mode: SearchMode) async throws -> [SoundHit] {
        let m = mode == .both ? "both" : "vibe"
        return try await off {
            let r = try self.ml("ml.search", ["q": q, "n": n, "mode": m]) as? [String: Any]
            return (r?["hits"] as? [[String: Any]] ?? []).compactMap { h in
                (h["uid"] as? String).map { SoundHit(uid: $0, score: (h["score"] as? Double) ?? 0) }
            }
        }
    }

    public func similar(to uid: String, k: Int, space: String) async throws -> [String] {
        try await off {
            let r = try self.ml("ml.similar", ["uid": uid, "k": k, "space": space]) as? [String] ?? []
            if r.isEmpty, k > 0 {
                // (like PythonSoundServices' messages: English; the screens show their own localized empty states)
                throw SummitError.other("This track has no sound fingerprint yet. It is analysed in the background; try again in a moment.")
            }
            return r
        }
    }

    public func suggest(for uids: [String], k: Int, space: String) async throws -> [String] {
        try await off { try self.ml("ml.suggest", ["uids": uids, "k": k, "space": space]) as? [String] ?? [] }
    }

    public func discover(space: String, n: Int, exclude: [String]) async throws -> DiscoverPicks {
        try await off {
            let v = try self.ml("ml.discover", ["space": space, "n": n, "exclude": exclude]) as? [String: Any] ?? [:]
            let basis = v["basis"] as? [String: Any]
            return DiscoverPicks(far: v["far"] as? [String] ?? [], near: v["near"] as? [String] ?? [],
                                 basisKind: basis?["kind"] as? String, basisTracks: basis?["tracks"] as? [String] ?? [],
                                 plays: basis?["plays"] as? Int ?? 0, days: basis?["days"] as? Int ?? 0)
        }
    }

    // MARK: beyond the protocol

    /// Place tracks that have embeddings but no map point (nothing already on the map moves). Returns how many per
    /// space. New tracks are also placed as soon as they are embedded; this catches up any left over.
    @discardableResult
    public func layoutNewTracks(_ uids: [String]? = nil) async throws -> [String: Int] {
        try await off {
            var p: [String: Any] = [:]
            if let uids { p["uids"] = uids }
            let r = try self.ml("ml.layout_new", p) as? [String: Any]
            return r?["placed"] as? [String: Int] ?? [:]
        }
    }

    /// Queue every library track that has no embeddings yet (background analysis does the rest).
    @discardableResult
    public func queueMissing() throws -> Int { try ml("ml.queue_missing") as? Int ?? 0 }

    /// Live mode: hold embedding work while a set is playing.
    public func setPaused(_ paused: Bool) { _ = try? ml("ml.pause", ["paused": paused]) }

    /// Runtime, model files, counts (embedded / queued / failed / unplaced), the last job's timings.
    public func mlStatus() throws -> [String: Any] { try ml("ml.status") as? [String: Any] ?? [:] }

    /// One track's "why": embeddings, analysed windows, map point and the neighbours that place it.
    public func mlTrack(_ uid: String) throws -> [String: Any] { try ml("ml.track", ["uid": uid]) as? [String: Any] ?? [:] }
}
