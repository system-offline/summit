import Foundation

// Device sync (Garmin watch, FiiO MicroSD card), the FiiO card over Wi-Fi, LAN pairing (phone / JM21), phone streaming
// and the Android app update offered to devices. Answered in-process by perform/server (SummitCoreKit's NSRoutes).
// All /api/sync/* and /api/lan/{info,settings,devices} answer only requests made on the Mac that runs Summit (403 else).

/// One playlist that can go to a device (`GET /api/sync/library` .playlists).
public struct SyncPlaylist: Codable, Hashable, Sendable, Identifiable {
    /// Unique across sources (duplicates are renamed "<name> (rekordbox)" / "(iTunes)"): what the device endpoints take.
    public var name: String
    /// "summit" | "rekordbox" | "itunes"
    public var source: String
    /// Summit playlist id (Int, or "liked"), rekordbox / Music app id: shown only, never sent.
    public var id: JSONValue?
    /// Folder path label ("A › B").
    public var label: String?
    public var count: Int
    public var syncable: Int
    public var bytes: Double
    public var key: String { name }
    public var display: String { label ?? name }
    /// The Summit playlist id as a string ("12", "liked"), for "Send to device".
    public var summitID: String? {
        guard source == "summit", let id else { return nil }
        if let s = id.string { return s }
        return id.int.map(String.init)
    }
}

/// `GET /api/sync/library`: everything the devices can get, from Summit, the rekordbox export and the Music app.
public struct SyncLibrary: Codable, Hashable, Sendable {
    public struct Rekordbox: Codable, Hashable, Sendable {
        public var path: String?
        public var mtime: Double?
        public var error: String?
        public var tracks: Int?
        public var playlists: Int?
    }
    public struct ITunes: Codable, Hashable, Sendable {
        public var error: String?
        public var playlists: Int?
        public var tracks: Int?
    }
    public var library_root: String?
    /// Why the card can't be synced now (what the Music app's playlists hold isn't known).
    public var hold: String?
    public var rekordbox: Rekordbox?
    public var itunes: ITunes?
    /// Tracks that can go to devices.
    public var tracks: Int
    /// The whole library the card mirrors (FiiO "Whole library").
    public var mirror: Int?
    public var mirror_bytes: Double?
    public var streaming: Int?
    public var missing: Int?
    public var outside: Int?
    public var playlists: [SyncPlaylist]
}

/// `GET /api/sync/devices` row, with every field the server may send.
public struct SyncDeviceStatus: Codable, Hashable, Sendable, Identifiable {
    /// "garmin" | "fiio"
    public var id: String
    public var name: String
    public var kind: String?
    public var connected: Bool
    public var busy: Bool?
    public var detail: String?
    /// Garmin: "volume" | "mtp"
    public var mode: String?
    public var free: Double?
    public var capacity: Double?
    public var warning: String?
    public var mount: String?
    public var writable: Bool?
    /// Which drive this is, handed back with a sync or wipe: another one under the same name is refused.
    public var drive: String?
    /// Summit has synced this card before.
    public var known: Bool?
}
public struct SyncDeviceList: Codable, Hashable, Sendable { public var devices: [SyncDeviceStatus] }

/// `GET /api/sync/config` (+ read-only extras), the MusicSync config shared with the standalone app.
public struct SyncConfig: Codable, Hashable, Sendable {
    public struct Volume: Codable, Hashable, Sendable { public var path: String; public var name: String; public var fs: String?; public var size: Double? }
    public var xml_path: String?
    public var library_root: String
    public var fiio_mount: String
    public var fiio_android_root: String
    /// nil = every playlist.
    public var fiio_playlists: [String]?
    /// "library" | "playlists"
    public var fiio_scope: String?
    public var garmin_playlists: [String]?
    public var garmin_bitrate: String
    public var garmin_playlist_line: String
    public var xml_resolved: String?
    public var volumes: [Volume]?
    public var libmtp: Bool?
    public var ffmpeg: Bool?
}

/// What's on a device (`contents` job result / cached `GET /api/sync/contents/{dev}`).
public struct SyncContents: Codable, Hashable, Sendable {
    public struct Playlist: Codable, Hashable, Sendable {
        public var name: String
        public var tracks: Int?
        /// Garmin: the library playlist it came from.
        public var library_name: String?
    }
    public var model: String?
    public var tracks: Int?
    public var track_bytes: Double?
    public var managed: Int?
    public var unmanaged: Int?
    public var playlists: [Playlist]?
    public var free: Double?
    public var capacity: Double?
}

/// The preview of a sync (`plan` job result). Garmin and FiiO fields together; each device fills its own.
public struct SyncPlan: Codable, Hashable, Sendable {
    public var model: String?
    public var playlists_selected: Int?
    public var tracks_selected: Int?
    public var unchanged: Int?
    public var add: Int?
    public var add_bytes: Double?
    public var transcode: Int?
    public var delete: Int?
    public var delete_bytes: Double?
    public var replace: Int?
    public var rename: Int?
    public var kept_orphans: Int?
    public var tracks: Int?
    public var playlists_write: Int?
    public var playlists_delete: Int?
    public var sidecars: Int?
    public var sidecar_bytes: Double?
    public var unmanaged: Int?
    public var free: Double?
    public var capacity: Double?
    public var net: Double?
    public var fits: Bool?
    /// Not enough room beside the old songs: what is removed goes first.
    public var delete_first: Bool?
    public var add_sample: [String]?
    public var delete_sample: [String]?
    public var skipped_streaming: Int?
    public var skipped_missing: Int?
    public var skipped_outside: Int?
    /// FiiO: the drive this preview is about, and whether Summit has synced it before.
    public var drive: String?
    public var drive_path: String?
    public var drive_known: Bool?
    /// Songs and playlists on it that Summit didn't put there: they stay.
    public var yours: Int?
    public var yours_sample: [String]?
}

/// A device job (`GET /api/sync/job` .job). One at a time on the server.
public struct SyncJob: Codable, Hashable, Sendable, Identifiable {
    public var id: String
    /// "contents" | "plan" | "sync" | "wipe"
    public var kind: String
    public var device: String
    public var title: String
    /// "running" | "done" | "error" | "cancelled"
    public var status: String
    public var done: Int
    public var total: Int
    public var message: String?
    public var log: [String]?
    public var result: JSONValue?
    public var error: String?
    public var started: Double?
    public var finished: Double?
    public var running: Bool { status == "running" }
    public var fraction: Double? { total > 0 ? Double(done) / Double(total) : nil }
}
struct SyncJobReply: Codable, Sendable { var job: SyncJob? }
struct SyncContentsReply: Codable, Sendable { var contents: SyncContents? }

/// `GET /api/sync/wifi`: the player's last Wi-Fi card sync and the paired device names.
public struct WifiCardStatus: Codable, Hashable, Sendable {
    public struct Report: Codable, Hashable, Sendable {
        public var device: String?
        public var at: Double?
        /// "ok" or a failure status
        public var status: String?
        public var note: String?
        public var added: Int?
        public var added_bytes: Double?
        public var deleted: Int?
        public var playlists: Int?
        public var errors: Int?
        public var tracks: Int?
        public var free: Double?
        public var capacity: Double?
        public var pending_delete: Int?
    }
    public var last: Report?
    public var paired: [String]?
}

/// The Android build offered to devices (`GET /api/app/version`, `/api/lan/info` .apk).
public struct AndroidBuild: Codable, Hashable, Sendable {
    public var versionCode: Int?
    public var versionName: String?
    public var bytes: Double?
    public var built: Double?
    public var profile: Bool?
}

/// `GET /api/lan/info`: Wi-Fi sync (LAN pairing) for the phone and the JM21.
public struct LanInfo: Codable, Hashable, Sendable {
    public struct Device: Codable, Hashable, Sendable, Identifiable {
        public var id: String
        public var name: String
        public var paired: Double?
        public var seen: Double?
    }
    public var enabled: Bool
    public var code: String
    public var port: Int
    public var running: Bool?
    public var name: String?
    public var addresses: [String]?
    public var bonjour: Bool?
    public var devices: [Device]
    public var apk: AndroidBuild?
}

public extension APIClient {
    /// True when the server is on this Mac (device sync, pairing and the service only work there).
    /// Always true now: everything is served in-process on this Mac (kept for the screens' checks).
    var isLocal: Bool { true }

    /// Like `request`, but a 409 keeps the server's message ("Busy: Syncing Garmin") instead of the playlist-conflict text.
    private func syncCall<T: Decodable & Sendable>(_ method: String, _ path: String, _ body: JSONValue? = nil,
                                                   timeout: TimeInterval? = nil) async throws -> T {
        // --- Native services agent: device sync answered in-process (perform/server) when the app has it.
        if let local, let answered = try await local.respond(method, path, query: [:], body: try body.map { try JSONEncoder().encode($0) }) {
            do { return try JSONDecoder().decode(T.self, from: answered) } catch let e as DecodingError {
                throw SummitError.decoding(what: path, detail: SummitError.describe(e))
            }
        }
        // --- end Native services agent
        // [fixlib] The app never goes to the network: without the in-process data source (the database isn't open
        // yet) say so in plain words, never "Can't reach summit.invalid".
        guard allowsNetwork else {
            if local == nil { throw SummitError.notReady }
            throw SummitError.notAvailable(path)
        }
        var req = URLRequest(url: url(path))
        req.httpMethod = method
        if let timeout { req.timeoutInterval = timeout }
        if let body {
            req.httpBody = try JSONEncoder().encode(body)
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        }
        let data: Data
        do {
            let (d, resp) = try await session.data(for: req)
            guard let http = resp as? HTTPURLResponse else { throw SummitError.other("No HTTP response") }
            guard (200..<300).contains(http.statusCode) else {
                throw SummitError.http(status: http.statusCode, detail: Self.detail(d))
            }
            data = d
        } catch {
            throw SummitError.from(error, server: hostLabel)
        }
        do { return try JSONDecoder().decode(T.self, from: data) } catch let e as DecodingError {
            throw SummitError.decoding(what: path, detail: SummitError.describe(e))
        }
    }

    // MARK: devices
    func syncDeviceList() async throws -> [SyncDeviceStatus] {
        let r: SyncDeviceList = try await syncCall("GET", "/api/sync/devices", timeout: 15); return r.devices
    }
    /// force: re-read the music folder index, the rekordbox export and the Music app.
    func syncLibrarySummary(force: Bool = false) async throws -> SyncLibrary {
        try await syncCall(force ? "POST" : "GET", force ? "/api/sync/library/reload" : "/api/sync/library", force ? [:] : nil, timeout: 180)
    }
    func syncSettings() async throws -> SyncConfig { try await syncCall("GET", "/api/sync/config", timeout: 30) }
    /// Only the config's own keys are kept by the server; returns the merged config (without the read-only extras).
    @discardableResult func saveSyncSettings(_ updates: [String: JSONValue]) async throws -> JSONValue {
        try await syncCall("POST", "/api/sync/config", .object(updates))
    }
    func syncCurrentJob() async throws -> SyncJob? { let r: SyncJobReply = try await syncCall("GET", "/api/sync/job"); return r.job }
    func cancelDeviceJob() async throws { let _: JSONValue = try await syncCall("POST", "/api/sync/job/cancel", [:]) }
    /// The device's last read, if any (instant).
    func cachedContents(device: String) async throws -> SyncContents? {
        let r: SyncContentsReply = try await syncCall("GET", "/api/sync/contents/\(device)"); return r.contents
    }
    /// Start a device job: "contents" | "plan" | "sync" | "wipe". 409 "Busy: …" while another job runs.
    func startDeviceJob(_ action: String, device: String, body: JSONValue = [:]) async throws -> SyncJob? {
        let r: SyncJobReply = try await syncCall("POST", "/api/sync/\(action)/\(device)", body, timeout: 120); return r.job
    }
    /// `diskutil eject` the FiiO card.
    func ejectCard() async throws { let _: JSONValue = try await syncCall("POST", "/api/sync/eject/fiio", [:], timeout: 60) }
    func wifiCardStatus() async throws -> WifiCardStatus { try await syncCall("GET", "/api/sync/wifi") }

    // MARK: LAN pairing
    func lanStatus() async throws -> LanInfo { try await syncCall("GET", "/api/lan/info", timeout: 15) }
    func setLan(enabled: Bool? = nil, newCode: Bool = false) async throws -> LanInfo {
        try await syncCall("POST", "/api/lan/settings", ["enabled": enabled.map(JSONValue.bool) ?? .null, "new_code": .bool(newCode)])
    }
    func forgetLanDevice(_ id: String) async throws -> LanInfo { try await syncCall("DELETE", "/api/lan/devices/\(id)") }
    func androidBuild() async throws -> AndroidBuild { try await syncCall("GET", "/api/app/version") }
}
