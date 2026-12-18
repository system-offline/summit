// Summit's own services, in the app (perform/server through `sc_call("phone.*" / "sync.*")`): the phone's and
// devices' side of Summit (the retired Python helper's job until 2026-12-18). See perform/NATIVE.md.
//
// - `NativeServices` (observable): Settings › Phone sync. Turns the built-in phone sync on/off (Wi-Fi listener +
//   Bonjour, optionally the localhost port `tailscale serve` forwards to), shows pairing and status.
// - `NSRoutes` (LocalRoutes, in front of CoreBackend): answers the API paths the native services own, in-process:
//     always     /api/sync/* (FiiO card, Garmin watch), /api/stream/*,
//                /api/offline, /api/extplaylists
//   (The Mac's own neighbors / suggest / discover stay with CoreBackend's SoundServices, which map uids to the Mac's
//   track order; the phone's go through perform/server's vectors.rs.)
//                /api/lan/info, /api/lan/settings, /api/lan/devices/{id} (pairing)
//   Everything else goes on to CoreBackend.
import Foundation
import Observation
import PerformEngine
import SummitKit
import iTunesLibrary

/// The `phone.status` reply.
public struct NSPhoneStatus: Decodable, Hashable, Sendable {
    public struct Device: Decodable, Hashable, Sendable, Identifiable {
        public var id: String
        public var name: String
        public var paired: Double?
        public var seen: Double?
    }
    public struct Awake: Decodable, Hashable, Sendable { public var keep_awake: Bool; public var active: Bool }
    public var running: Bool
    public var enabled: Bool
    public var code: String
    public var devices: [Device]
    public var name: String?
    public var addresses: [String]?
    public var port: Int?
    public var local_port: Int?
    public var bonjour: Bool?
    public var errors: [String]?
    public var keep_awake: Awake?
}

/// The app's settings for the built-in services (core `settings`, key `native_services`).
public struct NSSettings: Codable, Hashable, Sendable {
    /// Phone sync listener on (Wi-Fi 8767 + Bonjour).
    public var phone = false
    /// Also serve on 127.0.0.1:8766 for `tailscale serve`.
    public var tailscale = false
    public init() {}
    public init(phone: Bool, tailscale: Bool) { self.phone = phone; self.tailscale = tailscale }
}

final class NSFlags: @unchecked Sendable {
    private let lock = NSLock()
    private var _phone = false
    var phone: Bool {
        get { lock.withLock { _phone } }
        set { lock.withLock { _phone = newValue } }
    }
}

/// Calls into the native services; errors become `SummitError.http(status:detail:)` like the helper's.
struct NSCaller: Sendable {
    let core: SummitCore

    func raw(_ method: String, _ params: Any = [String: Any]()) throws -> Data {
        let p = (try? JSONSerialization.data(withJSONObject: params, options: [.fragmentsAllowed])) ?? Data("{}".utf8)
        let data: Data
        do { data = try core.callRaw(method, String(decoding: p, as: UTF8.self)) } catch {
            throw SummitError.other("Summit's services: \(error)")
        }
        let head = Data("{\"ok\":".utf8)
        if data.starts(with: head), data.last == UInt8(ascii: "}") {
            return data.subdata(in: (data.startIndex + head.count)..<(data.endIndex - 1))
        }
        let msg = ((try? JSONSerialization.jsonObject(with: data)) as? [String: Any])?["error"] as? String ?? "no reply"
        if let colon = msg.firstIndex(of: ":"), let status = Int(msg[..<colon]), (400..<600).contains(status) {
            let detail = String(msg[msg.index(after: colon)...]).trimmingCharacters(in: .whitespaces)
            throw SummitError.http(status: status, detail: detail)
        }
        throw SummitError.other(msg)
    }
}

@MainActor @Observable
public final class NativeServices {
    public private(set) var status: NSPhoneStatus?
    public private(set) var settings = NSSettings()
    public private(set) var lastError: String?
    @ObservationIgnored let caller: NSCaller
    @ObservationIgnored let flags = NSFlags()
    @ObservationIgnored public let routes: NSRoutes
    @ObservationIgnored let version: String

    /// `dataDir`: the database's folder (where the phone's `lan.json` lives).
    public init(core: SummitCore, next: any LocalRoutes, dataDir: URL? = nil) {
        caller = NSCaller(core: core)
        let v = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String
        version = "Summit for Mac \(v ?? "dev")"
        routes = NSRoutes(caller: caller, next: next, flags: flags)
        if let d = try? caller.raw("settings.get", ["key": "native_services"]),
           let s = try? JSONDecoder().decode(NSSettings.self, from: d) { settings = s }
        else if let dataDir, let s = Self.migrated(dataDir: dataDir) {
            // First launch after the helper was retired: the user had its phone sync, so keep the phone working.
            settings = s
            save()
        }
        flags.phone = settings.phone
    }

    /// Settings for a user who never touched built-in phone sync: on (Wi-Fi + the Tailscale port the helper served)
    /// when the helper's pairing file says its phone sync was on; nil (stay off) otherwise.
    nonisolated static func migrated(dataDir: URL) -> NSSettings? {
        guard let d = try? Data(contentsOf: dataDir.appendingPathComponent("lan.json")),
              let o = try? JSONSerialization.jsonObject(with: d) as? [String: Any] else { return nil }
        guard o["enabled"] as? Bool ?? true else { return nil }
        return NSSettings(phone: true, tailscale: true)
    }

    private func save() {
        guard let d = try? JSONEncoder().encode(settings), let o = try? JSONSerialization.jsonObject(with: d) else { return }
        _ = try? caller.raw("settings.set", ["key": "native_services", "value": o])
    }

    /// At launch: start the listener if the user turned it on, and hand over the Music app's playlists.
    public func startIfOn() async {
        if settings.phone { await apply() } else { await refresh() }
        await loadMusicPlaylists()
    }

    /// Re-read the Music app's playlists (launch, and when device sync's library is reloaded).
    public func loadMusicPlaylists() async {
        let c = caller
        await Task.detached(priority: .utility) { NSRoutes.pushMusic(c) }.value
    }

    public func setPhone(_ on: Bool) async {
        settings.phone = on
        flags.phone = on
        save()
        // The pairing file's own switch follows (it gates every Wi-Fi request).
        let c = caller
        _ = try? await Task.detached { try c.raw("phone.settings", ["enabled": on]) }.value
        await apply()
    }

    public func setTailscale(_ on: Bool) async {
        settings.tailscale = on
        save()
        if settings.phone { await apply(restart: true) }
    }

    private func apply(restart: Bool = false) async {
        let c = caller, s = settings, v = version
        await Task.detached(priority: .userInitiated) {
            if restart || !s.phone { _ = try? c.raw("phone.stop") }
            if s.phone {
                _ = try? c.raw("phone.start", ["lan_port": 8767, "local_port": s.tailscale ? 8766 : NSNull(), "advertise": true, "version": v] as [String: Any])
            }
        }.value
        await refresh()
    }

    public func refresh() async {
        let c = caller
        do {
            let d = try await Task.detached { try c.raw("phone.status") }.value
            status = try JSONDecoder().decode(NSPhoneStatus.self, from: d)
            lastError = nil
        } catch { lastError = "\(error)" }
    }

    public func newCode() async {
        let c = caller
        _ = try? await Task.detached { try c.raw("phone.settings", ["new_code": true]) }.value
        await refresh()
    }

    public func forget(_ id: String) async {
        let c = caller
        _ = try? await Task.detached { try c.raw("phone.forget", ["id": id]) }.value
        await refresh()
    }

    public func setKeepAwake(_ on: Bool) async {
        let c = caller
        _ = try? await Task.detached { try c.raw("phone.awake", ["on": on]) }.value
        await refresh()
    }


    /// Stop the listener (app quitting).
    public func shutdown() {
        _ = try? caller.raw("phone.stop")
    }
}

/// The API paths the native services answer (see the file comment); everything else goes to `next`.
public final class NSRoutes: LocalRoutes, @unchecked Sendable {
    let caller: NSCaller
    let next: any LocalRoutes
    let flags: NSFlags

    init(caller: NSCaller, next: any LocalRoutes, flags: NSFlags) {
        self.caller = caller
        self.next = next
        self.flags = flags
    }

    /// Read the Music app's playlists and hand them to device sync and the phone.
    static func pushMusic(_ c: NSCaller) {
        let r = NSMusicLibrary.read()
        let lists: [[String: Any]] = r.playlists.map { ["parts": $0.parts, "paths": $0.paths] }
        _ = try? c.raw("phone.music_playlists", ["playlists": lists, "error": r.error ?? NSNull(), "tracks": r.tracks] as [String: Any])
    }

    private func obj(_ b: Data?) -> Any {
        guard let b, !b.isEmpty, let o = try? JSONSerialization.jsonObject(with: b, options: [.fragmentsAllowed]) else { return [String: Any]() }
        return o
    }

    public func respond(_ method: String, _ path: String, query: [String: String], body: Data?) async throws -> Data? {
        if let d = try native(method, path, query: query, body: body) { return d }
        return try await next.respond(method, path, query: query, body: body)
    }

    func native(_ method: String, _ path: String, query: [String: String], body: Data?) throws -> Data? {
        let a = path.split(separator: "/").map(String.init)
        guard a.first == "api", a.count >= 2 else { return nil }
        let p = Array(a.dropFirst())
        let b = obj(body)
        let c = caller
        switch (method, p.count, p[0]) {
        case (_, _, "sync"):
            switch (method, Array(p.dropFirst())) {
            case ("GET", ["devices"]): return try c.raw("sync.devices")
            case ("GET", ["library"]): return try c.raw("sync.library")
            case ("POST", ["library", "reload"]):
                Self.pushMusic(c)
                return try c.raw("sync.library", ["force": true])
            case ("GET", ["config"]): return try c.raw("sync.config")
            case ("POST", ["config"]): return try c.raw("sync.config.set", b)
            case ("GET", ["job"]): return try c.raw("sync.job")
            case ("POST", ["job", "cancel"]): return try c.raw("sync.job.cancel")
            case ("GET", ["wifi"]): return try c.raw("sync.wifi")
            case ("GET", let r) where r.count == 2 && r[0] == "contents": return try c.raw("sync.contents.cached", ["dev": r[1]])
            case ("POST", let r) where r.count == 2: return try c.raw("sync.action", ["action": r[0], "dev": r[1], "body": b])
            default: return nil
            }
        case ("GET", 2, "stream") where p[1] == "info": return try c.raw("phone.stream_info")
        case ("POST", 2, "stream") where p[1] == "run": return try c.raw("phone.copies.start")
        case ("DELETE", 2, "stream") where p[1] == "run": return try c.raw("phone.copies.stop")
        case ("POST", 2, "stream") where p[1] == "awake": return try c.raw("phone.awake", b)
        case ("GET", 1, "offline"): return try c.raw("phone.offline", ["budget_mb": Int(query["budget_mb"] ?? "") ?? 6144])
        case ("GET", 1, "extplaylists"):
            // the same reply the phone gets
            return try c.raw("phone.ext_playlists")
        case (_, _, "lan"):
            switch (method, Array(p.dropFirst())) {
            case ("GET", ["info"]): return try c.raw("phone.status")
            case ("POST", ["settings"]): return try c.raw("phone.settings", b)
            case ("DELETE", let r) where r.count == 2 && r[0] == "devices": return try c.raw("phone.forget", ["id": r[1]])
            default: return nil
            }
        default: return nil
        }
    }
}

/// The Music app's own playlists (regular and smart, with their folder path), read through Apple's iTunesLibrary
/// framework, which is read-only by design (CLAUDE.md: the Music files are only ever read). Same rules as the old
/// helper's sync/itunes.py: built-in and Genius lists and folders are skipped.
public enum NSMusicLibrary {
    public struct Read: Sendable {
        public var playlists: [(parts: [String], paths: [String])]
        public var tracks: Int
        public var error: String?
    }

    public static func read() -> Read {
        guard let lib = try? ITLibrary(apiVersion: "1.1") else {
            return Read(playlists: [], tracks: 0, error: "Couldn't read the Music library (no access, or no library)")
        }
        let all = lib.allPlaylists
        var byID: [NSNumber: ITLibPlaylist] = [:]
        for p in all { byID[p.persistentID] = p }
        func parts(_ p: ITLibPlaylist) -> [String] {
            var out = [p.name], seen = Set<NSNumber>(), parent = p.parentID
            while let id = parent, let q = byID[id], !seen.contains(id) {
                seen.insert(id)
                out.insert(q.name, at: 0)
                parent = q.parentID
            }
            return out
        }
        var lists: [(parts: [String], paths: [String])] = []
        for p in all {
            guard !p.isPrimary, p.distinguishedKind == .kindNone, p.kind == .regular || p.kind == .smart, p.isVisible else { continue }
            let paths = p.items.compactMap { $0.location }.filter(\.isFileURL).map(\.path)
            lists.append((parts(p), paths))
        }
        return Read(playlists: lists, tracks: lib.allMediaItems.count, error: nil)
    }
}
