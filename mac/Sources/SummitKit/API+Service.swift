import Foundation

// Shell-owned endpoints: library update (pending files, scan → analyze → layout), phone streaming, the phone's offline
// set, external playlists, LAN hello. Other areas have their own files: API+Tagging (loudness, rekordbox lock/health,
// JobState), API+Playlists (mirror, import, export), API+Sync (devices, config, LAN admin), API+Discover, API+Perform.

/// `GET /api/pending`: library files not on the map yet (counts omitted while a job runs).
public struct PendingInfo: Decodable, Hashable, Sendable {
    public var new: Int?
    public var unanalyzed: Int?
    public var unplaced: Int?
    public var failed: Int?
    public var job: JobState
    /// Files waiting for `Update library`.
    public var todo: Int { (new ?? 0) + (unanalyzed ?? 0) + (unplaced ?? 0) }
}

/// `GET /api/stream/info` (phone copies, keep-awake, Tailscale).
public struct StreamInfo: Decodable, Hashable, Sendable {
    public struct Coverage: Codable, Hashable, Sendable { public var ready: Int; public var total: Int }
    public struct Awake: Codable, Hashable, Sendable { public var keep_awake: Bool; public var active: Bool }
    public struct Offline: Codable, Hashable, Sendable {
        public var tracks: Int; public var bytes: Int; public var budget_mb: Int; public var oldest_added: Double?
    }
    public var coverage: [String: Coverage]
    public var job: JobState
    public var awake: Awake?
    public var offline: Offline?
    /// {installed, running, peers:[{name, os, online, direct, relay, last_seen}]}
    public var tailscale: JSONValue?
}

public struct LanHello: Codable, Hashable, Sendable { public var summit: Bool; public var name: String; public var version: String }

public extension JobState {
    /// done / total, 0…1.
    var fraction: Double? { done.flatMap { d in total.flatMap { $0 > 0 ? Double(d) / Double($0) : nil } } }
}

public extension APIClient {
    // library update (scan → analyze → layout)
    func pending() async throws -> PendingInfo { try await get("/api/pending") }
    func updateState() async throws -> JobState { try await get("/api/update") }
    func startUpdate() async throws -> JobState { try await post("/api/update") }
    func stopUpdate() async throws -> JobState { try await delete("/api/update") }
    /// Ask the service to reload its in-memory library (after a terminal pipeline run).
    @discardableResult func reloadServerLibrary() async throws -> OK { try await post("/api/reload") }

    // phone streaming
    func streamInfo() async throws -> StreamInfo { try await get("/api/stream/info") }
    func startStreamCopies() async throws -> JobState { try await post("/api/stream/run") }
    func stopStreamCopies() async throws -> JobState { try await delete("/api/stream/run") }
    func setKeepAwake(_ on: Bool) async throws -> JSONValue { try await post("/api/stream/awake", ["on": .bool(on)]) }
    /// The phone's offline set: {budget_mb, bytes, tracks:[{id, bytes}], oldest_added}.
    func offlineSet(budgetMB: Int = 6144) async throws -> JSONValue { try await get("/api/offline", query: ["budget_mb": String(budgetMB)]) }

    /// rekordbox + Music app playlists in app format (read only).
    func externalPlaylists() async throws -> JSONValue { try await get("/api/extplaylists") }
    func lanHello() async throws -> LanHello { try await get("/api/lan/hello") }
}
