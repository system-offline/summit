import Foundation

// Seams for the features that still run in the Python helper, so native implementations can replace it
// (decided 2026-12-18: no Python process in the end state). Everything is addressed by track **uid** (`Track.id`),
// never by the helper's track indices: the data source (SummitCoreKit's CoreBackend) maps uids to the library's
// indices for the screens.
//
// - `SoundServices`: CLAP vibe text search, similar tracks, playlist suggestions, Discover. Today
//   `PythonSoundServices` (SummitCoreKit); the Native ML agent replaces it (embeddings + text search in-process).
// - `DeviceSyncService`: keeping the phone / JM21 in step. Today `HelperBridge` (through the helper's database);
//   the Native Services agent replaces it with the core serving the phone's sync endpoints itself.
// - Map layout of new tracks: no call from the app's data path today (the helper's Tools › Update library lays them
//   out); a native `layoutNewTracks` belongs on `SoundServices` when Native ML has it.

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
    /// For messages: "the Summit helper", "Summit".
    var providerName: String { get }
    /// Search by sound (`mode` .vibe) or name-then-sound (.both). Name-only search never comes here.
    func vibeSearch(_ q: String, n: Int, mode: SearchMode) async throws -> [SoundHit]
    /// Nearest tracks to one track in an embedding space.
    func similar(to uid: String, k: Int, space: String) async throws -> [String]
    /// Tracks that fit a set (a playlist).
    func suggest(for uids: [String], k: Int, space: String) async throws -> [String]
    func discover(space: String, n: Int, exclude: [String]) async throws -> DiscoverPicks
}

/// Keeping the phone / devices in step with the Mac's library.
@MainActor public protocol DeviceSyncService: AnyObject {
    /// Send the Mac's edits out (the user's switch).
    var push: Bool { get set }
    var lastSync: Date? { get }
    var lastError: String? { get }
    func sync() async
    /// A Mac edit happened (send it soon when pushing).
    func localEdit()
    func start(every: Double)
    func stop()
}
