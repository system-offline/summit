import Foundation

// The seam for sound features (CLAP vibe text search, similar tracks, playlist suggestions, Discover). Everything is
// addressed by track **uid** (`Track.id`); the data source (SummitCoreKit's CoreBackend) maps uids to the library's
// indices for the screens. The implementation is SummitCoreKit's `NativeSoundServices` (perform/ml in-process).

public struct SoundHit: Sendable, Hashable {
    public var uid: String
    /// 0…1, best first.
    public var score: Double
    public init(uid: String, score: Double) { self.uid = uid; self.score = score }
}

/// `/api/discover` in uids: far (least like recent listening), near (close to it, unplayed), and the basis.
public struct DiscoverPicks: Sendable {
    public var far: [String]
    public var near: [String]
    /// "plays" | "liked" | nil (nothing to go on yet)
    public var basisKind: String?
    public var basisTracks: [String]
    public var plays: Int
    public var days: Int
    public init(far: [String], near: [String], basisKind: String?, basisTracks: [String], plays: Int, days: Int) {
        self.far = far; self.near = near; self.basisKind = basisKind; self.basisTracks = basisTracks; self.plays = plays; self.days = days
    }
}

public protocol SoundServices: Sendable {
    /// For messages: "Summit".
    var providerName: String { get }
    /// Search by sound (`mode` .vibe) or name-then-sound (.both). Name-only search never comes here.
    func vibeSearch(_ q: String, n: Int, mode: SearchMode) async throws -> [SoundHit]
    /// Nearest tracks to one track in an embedding space.
    func similar(to uid: String, k: Int, space: String) async throws -> [String]
    /// Tracks that fit a set (a playlist).
    func suggest(for uids: [String], k: Int, space: String) async throws -> [String]
    func discover(space: String, n: Int, exclude: [String]) async throws -> DiscoverPicks
}
