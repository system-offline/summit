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

    enum CodingKeys: String, CodingKey { case id, path, exists, bpm, key, cuePoint = "cue_point", hotcues, memory }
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
