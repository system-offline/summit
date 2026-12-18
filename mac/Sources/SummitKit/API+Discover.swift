import Foundation

// Discover (`POST /api/discover`), owned by the Library agent.

public struct DiscoverBasis: Codable, Sendable, Equatable {
    /// "plays" (recent listening) or "liked" (no plays yet).
    public var kind: String
    /// Track indices, heaviest first (≤200).
    public var tracks: [Int]
    public var plays: Int?
    public var days: Int?
}

public struct DiscoverReply: Codable, Sendable, Equatable {
    /// Furthest from recent listening, spread over the map.
    public var far: [Int]
    /// Closest to recent listening, never played or liked.
    public var near: [Int]
    /// What the picks are measured from; nil = nothing to go on yet.
    public var basis: DiscoverBasis?
}

public extension APIClient {
    /// Fresh picks in `space`, never repeating `exclude` (track indices).
    func discover(space: String, n: Int = 20, exclude: [Int] = []) async throws -> DiscoverReply {
        try await post("/api/discover", ["space": .string(space), "n": JSONValue(n), "exclude": JSONValue(exclude)], timeout: 60)
    }
}
