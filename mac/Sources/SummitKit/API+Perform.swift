import Foundation

// Perform endpoints the native app still needs from the service (the engine itself runs in-process):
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

    enum CodingKeys: String, CodingKey { case id, path, exists, bpm, key, cuePoint = "cue_point", hotcues }
}

/// A track's saved cue point and 8 hot cues (seconds or nil), in Summit's database.
public struct PerformCues: Codable, Sendable, Equatable {
    public var cuePoint: Double?
    public var hotcues: [Double?]
    public init(cuePoint: Double?, hotcues: [Double?]) { self.cuePoint = cuePoint; self.hotcues = hotcues }
    enum CodingKeys: String, CodingKey { case cuePoint = "cue_point", hotcues }
}

public extension APIClient {
    /// An older service has no `/api/perform/*` routes: fall back to reading Summit's database read-only.
    private func performMissing(_ error: Error) -> Bool {
        if case SummitError.http(let status, _) = error, status == 404 || status == 405 { return isLocal }
        return false
    }

    func performTrack(_ id: String) async throws -> PerformTrackInfo {
        do {
            return try await get("/api/perform/track/\(id)")
        } catch where performMissing(error) {
            if let info = LocalLibraryFallback.track(id) { return info }
            throw error
        }
    }

    func performCues(_ id: String) async throws -> PerformCues {
        do {
            return try await get("/api/perform/cues/\(id)")
        } catch where performMissing(error) {
            return LocalLibraryFallback.localCues(id)
        }
    }

    @discardableResult
    func savePerformCues(_ id: String, _ cues: PerformCues) async throws -> PerformCues {
        do { return try await putPerformCues(id, cues) } catch where performMissing(error) {
            LocalLibraryFallback.saveLocalCues(id, cues)
            return cues
        }
    }

    private func putPerformCues(_ id: String, _ cues: PerformCues) async throws -> PerformCues {
        let hot: [JSONValue] = cues.hotcues.map { $0.map(JSONValue.number) ?? .null }
        return try await put("/api/perform/cues/\(id)", .object([
            "cue_point": cues.cuePoint.map(JSONValue.number) ?? .null,
            "hotcues": .array(hot),
        ]))
    }

    /// Genre per track id (rekordbox's Genre where it has one, else the file's tag).
    func performGenres() async throws -> [String: String] {
        do { return try await get("/api/perform/genres") } catch where performMissing(error) { return [:] }
    }
}
