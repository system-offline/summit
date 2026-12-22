import Foundation

// Perform data the native app needs (the engine itself runs in-process):
// resolving a track to its file + BPM, saved cue points / hot cues, and the browser's genre column.

/// `GET /api/perform/track/{id}`: what loading a track onto a deck needs.
public struct PerformTrackInfo: Codable, Sendable {
    public var id: String
    /// The file on disk (opened read-only by the engine).
    public var path: String
    public var exists: Bool
    /// rekordbox's BPM when it has one, else Summit's (unrounded).
    public var bpm: Double?
    public var key: String?
    public var cuePoint: Double?
    public var hotcues: [Double?]
    /// Memory cues (seconds, sorted); nil from a server without them.
    public var memory: [Double]?
    /// [sync] Static and dynamic grids for the engine (`Engine.setGrids`), as the library sends
    /// them; nil = none (the engine estimates a grid from `bpm`).
    public var grids: JSONValue?
    /// [sync] "static" | "dynamic": this track's remembered choice, else the app default.
    public var syncGrid: String?
    /// Measured loudness and true peak, for the engine's automatic gain; nil = not measured.
    public var lufs: Double?
    public var truePeakDb: Double?

    enum CodingKeys: String, CodingKey { case id, path, exists, bpm, key, cuePoint = "cue_point", hotcues, memory, grids, syncGrid = "sync_grid", lufs, truePeakDb = "true_peak_db" }
}

// [beatlab] How well one constant tempo fits a tempo-mapped track.
public extension PerformTrackInfo {
    /// Below this, the static grid "fits poorly" and the deck's STATIC is dimmed (it stays clickable).
    /// From the 44 parity fixtures (perform/DESIGN.md, "Static grid fit"): tracks where one tempo does not hold
    /// score 0.02–0.36, tracks where it does 0.55–1.00; 0.5 sits in the gap.
    static let poorStaticFit = 0.5

    /// The static grid's fit (0…1: the share of the track's real beats within 10 ms of the constant grid), when
    /// the static grid was derived from a tempo-mapped grid. nil for a constant track (its one grid is the static
    /// grid: nothing to compare), for a track without grids, and for grids stored before the fit was measured.
    var staticGridFit: Double? {
        guard let s = grids?["static"], s["source"]?.string?.hasSuffix("_static") == true else { return nil }
        return s["confidence"]?.double
    }

    /// [onebar] Why the grid the deck got still needs the user's ear ("analyzed" = low confidence, "tempo", "octave",
    /// "no_beat1"); nil = it is fine or the user's own.
    var gridCheck: String? { grids?["check"]?.bool == true ? grids?["why"]?.string : nil }

    /// The fit, when it is poor enough to warn about; nil otherwise.
    var poorStaticGridFit: Double? { staticGridFit.flatMap { $0 < Self.poorStaticFit ? $0 : nil } }
}

/// A track's saved cue point and 8 hot cues (seconds or nil), in Summit's database.
public struct PerformCues: Codable, Sendable, Equatable {
    public var cuePoint: Double?
    public var hotcues: [Double?]
    /// Memory cues (seconds, sorted; kind `memory` in the cues table). nil = leave the stored ones alone.
    public var memory: [Double]?
    public init(cuePoint: Double?, hotcues: [Double?], memory: [Double]? = nil) {
        self.cuePoint = cuePoint; self.hotcues = hotcues; self.memory = memory
    }
    enum CodingKeys: String, CodingKey { case cuePoint = "cue_point", hotcues, memory }
}

public extension APIClient {
    // Served in-process by Summit's own database (SummitCoreKit's CoreBackend) when the app runs on the core.

    func performTrack(_ id: String) async throws -> PerformTrackInfo { try await get("/api/perform/track/\(id)") }

    /// [sync] Remember the track's Static / Dynamic grid choice (nil = back to the app default).
    func setPerformSyncGrid(_ id: String, _ mode: String?) async throws {
        let _: JSONValue = try await put("/api/perform/sync_grid/\(id)", .object(["mode": mode.map(JSONValue.string) ?? .null]))
    }

    func performCues(_ id: String) async throws -> PerformCues { try await get("/api/perform/cues/\(id)") }

    @discardableResult
    func savePerformCues(_ id: String, _ cues: PerformCues) async throws -> PerformCues {
        let hot: [JSONValue] = cues.hotcues.map { $0.map(JSONValue.number) ?? .null }
        var body: [String: JSONValue] = [
            "cue_point": cues.cuePoint.map(JSONValue.number) ?? .null,
            "hotcues": .array(hot),
        ]
        if let m = cues.memory { body["memory"] = .array(m.map(JSONValue.number)) }
        return try await put("/api/perform/cues/\(id)", .object(body))
    }

    /// Genre per track id (rekordbox's Genre where it has one, else the file's tag).
    func performGenres() async throws -> [String: String] { try await get("/api/perform/genres") }
}
