import CPerformEngine
import Foundation

/// Stems (perform/STEMS.md): separation jobs and cache (process-wide), and per-deck stem control.
/// Stem order everywhere: vocals, drums, bass, inst.
public enum StemKind: Int, CaseIterable, Sendable {
    case vocals = 0, drums, bass, inst
}

public struct StemsDeckState: Decodable, Equatable, Sendable {
    public var ready: Bool
    public var active: Bool
    public var on: [Bool]
    public var level: [Double]
    public init(ready: Bool, active: Bool, on: [Bool], level: [Double]) {
        self.ready = ready; self.active = active; self.on = on; self.level = level
    }
    public static let empty = StemsDeckState(ready: false, active: false, on: [true, true, true, true],
                                             level: [1, 1, 1, 1])
}

public struct StemsMeta: Decodable, Equatable, Sendable {
    public var model: String
    public var duration: Double
    public var source_rate: Int
    public var decode_ms: Double
    public var separate_ms: Double
    public var encode_ms: Double
    public var total_ms: Double
    public var bytes: Int
    public var files: [String: Int]
    public var residual_db: Double
    public var levels_db: [String: Double]
    public var created: Int
    public var device: String?
}

public struct StemsTrackStatus: Decodable, Equatable, Sendable {
    /// none | queued | running | ready | error
    public var state: String
    public var progress: Double
    public var stage: String?
    public var error: String?
    public var meta: StemsMeta?
    public init(state: String, progress: Double, stage: String?, error: String?, meta: StemsMeta?) {
        self.state = state; self.progress = progress; self.stage = stage; self.error = error; self.meta = meta
    }
    public static let none = StemsTrackStatus(state: "none", progress: 0, stage: nil, error: nil, meta: nil)
}

public struct StemsStatus: Decodable, Equatable, Sendable {
    public struct Worker: Decodable, Equatable, Sendable {
        public var state: String
        /// Always "native" (in process, MLX).
        public var runtime: String?
        public var model: String
        public var device: String
        public var mlx: String
        public var load_ms: Double
        public var error: String?
        public var python: String
        public var weights_dir: String
        public var weights_bytes: Int
    }
    public struct Running: Decodable, Equatable, Sendable {
        public var path: String
        public var stage: String
        public var progress: Double
        public var elapsed_ms: Double
    }
    public struct Finished: Decodable, Equatable, Sendable {
        public var path: String
        public var ok: Bool
        public var error: String?
        public var total_ms: Double
        public var separate_ms: Double
        public var bytes: Int
    }
    public struct Cache: Decodable, Equatable, Sendable {
        public var dir: String
        public var tracks: Int
        public var bytes: Int
    }
    public struct DeckWant: Decodable, Equatable, Sendable {
        public var deck: Int
        public var path: String
        public var state: String
        public var error: String?
        public var load_ms: Double?
    }
    public var worker: Worker
    /// Live mode: batch jobs wait (on-demand jobs still run).
    public var paused: Bool?
    /// [perflib] A deck is playing: batch jobs wait (on-demand jobs still run).
    public var held: Bool?
    public var running: Running?
    public var queue: [String]
    public var recent: [Finished]
    public var cache: Cache
    /// [sets, bytes] in memory on decks.
    public var memory: [Int]
    public var decks: [DeckWant]
}

/// Process-wide separation service.
public enum Stems {
    private static func json<T: Decodable>(_ p: UnsafeMutablePointer<CChar>?, _ t: T.Type, key: String) -> T? {
        guard let p else { return nil }
        defer { pe_string_free(p) }
        return JSONGate.decode(key, p, as: T.self)   // [zerocopy] decode on change
    }

    public static func status() -> StemsStatus? { json(pe_stems_status_json(), StemsStatus.self, key: "stems.status") }

    public static func track(_ path: String) -> StemsTrackStatus {
        json(pe_stems_track_json(path), StemsTrackStatus.self, key: "stems.track:" + path) ?? .none
    }

    /// Queue a track; `front` = on demand (next up).
    @discardableResult
    public static func prepare(_ path: String, front: Bool = true) -> Bool { pe_stems_prepare(path, front) == PE_OK }

    /// Queue many in the background; returns how many were queued (not already prepared).
    @discardableResult
    public static func prepareBatch(_ paths: [String]) -> Int {
        guard let d = try? JSONEncoder().encode(paths), let s = String(data: d, encoding: .utf8) else { return 0 }
        return Int(max(0, pe_stems_prepare_batch(s)))
    }

    public static func cancel(_ path: String? = nil) {
        if let path { _ = pe_stems_cancel(path) } else { _ = pe_stems_cancel(nil) }
    }

    public static func remove(_ path: String) { _ = pe_stems_remove(path) }

    /// Live mode: pause background (batch) separation; on-demand jobs still run. Resume with false.
    public static func setPaused(_ paused: Bool) { _ = pe_stems_set_paused(paused) }

    /// [perflib] While a deck plays: hold background (batch) separation like analysis; on-demand jobs still run.
    public static func setHeld(_ held: Bool) { _ = pe_stems_set_held(held) }
}

extension Engine {
    /// Call after `load` (same path and generation): stems attach when both are ready.
    public func stemsDeckLoaded(deck: Int, path: String, gen: UInt64, autoPrepare: Bool) {
        _ = pe_stems_deck_loaded(h, Int32(deck), path, gen, autoPrepare)
    }

    public func stemsState(deck: Int) -> StemsDeckState {
        guard let p = pe_stems_deck_json(h, Int32(deck)) else { return .empty }
        defer { pe_string_free(p) }
        return JSONGate.decode("stems.deck\(deck)", p, as: StemsDeckState.self) ?? .empty
    }

    /// toggle | on | off | solo | reset
    public func stem(deck: Int, _ kind: StemKind, action: String, level: Double? = nil) {
        var o: [String: Any] = ["type": "stem", "deck": deck, "stem": kind.rawValue, "action": action]
        if let level { o["level"] = level }
        guard let d = try? JSONSerialization.data(withJSONObject: o), let s = String(data: d, encoding: .utf8) else { return }
        _ = pe_command_json(h, s)
    }
}
