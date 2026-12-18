// Keeping the phone in step while it still syncs through the Summit helper (the Python service, which serves the
// phone from the old summit.db).
//
// - Pull (always on; reads the helper, writes only Summit's own database): playlists, folders and likes the phone
//   (or the web app) changed in the helper since the last look come into the core. A playlist changed on both
//   sides keeps the Mac's version and is listed as a conflict.
// - Push (off until the user turns it on in Settings › Library database): the Mac's playlist / folder / like edits
//   are sent to the helper through its normal HTTP API (the same calls the app made before the switch), so the
//   phone sees them. That makes the helper write the old summit.db, which is why it is the user's choice.
//
// The core itself never opens summit.db for writing. State (which core playlist is which helper playlist, the
// versions last seen on both sides, likes last seen) lives in the core's `settings` table, key `helper_bridge`.
import Foundation
import Observation
import SummitKit

@MainActor @Observable
public final class HelperBridge {
    public struct Event: Identifiable, Hashable, Sendable {
        public var id = UUID()
        public var at: Date
        public var text: String
        public var conflict = false
    }

    public private(set) var lastSync: Date?
    public private(set) var lastError: String?
    public private(set) var events: [Event] = []
    public private(set) var syncing = false
    public var push: Bool {
        get { state.push }
        set { state.push = newValue; save(); if newValue { Task { await sync() } } }
    }
    /// Called after the core changed (reload playlists / library).
    @ObservationIgnored public var onCoreChanged: (@MainActor () -> Void)?

    struct PL: Codable, Hashable { var h: Int; var hv: Int; var cv: Int; var deleted: Bool? }
    struct FL: Codable, Hashable { var h: Int; var hn: String; var hp: Int?; var cn: String; var cp: Int? }
    struct State: Codable {
        var push = false
        var playlists: [String: PL] = [:]
        var folders: [String: FL] = [:]
        var likes: [String] = []
        var initialized = false
    }

    @ObservationIgnored let backend: CoreBackend
    @ObservationIgnored private var state = State()
    @ObservationIgnored private var task: Task<Void, Never>?

    public init(backend: CoreBackend) {
        self.backend = backend
        if let d = try? backend.ok("settings.get", ["key": "helper_bridge"]), let s = try? JSONDecoder().decode(State.self, from: d) {
            state = s
        }
    }

    private func save() {
        guard let d = try? JSONEncoder().encode(state), let o = try? JSONSerialization.jsonObject(with: d) else { return }
        _ = try? backend.ok("settings.set", ["key": "helper_bridge", "value": o])
    }

    private func log(_ s: String, conflict: Bool = false) {
        events.insert(Event(at: Date(), text: s, conflict: conflict), at: 0)
        if events.count > 50 { events.removeLast(events.count - 50) }
    }

    public func start(every: Double = 45) {
        task?.cancel()
        task = Task { [weak self] in
            while !Task.isCancelled {
                await self?.sync()
                try? await Task.sleep(for: .seconds(every))
            }
        }
    }

    public func stop() { task?.cancel() }

    /// A Mac edit happened: with push on, send it soon.
    public func localEdit() {
        guard state.push else { return }
        Task { try? await Task.sleep(for: .seconds(1)); await sync() }
    }

    // MARK: sync

    struct HPlaylist: Decodable { var id: Int; var name: String; var kind: String?; var data: JSONValue?; var ids: [String]; var version: Int; var folder: Int? }
    struct HFolder: Decodable { var id: Int; var name: String; var parent: Int? }
    struct CPlaylist: Decodable { var id: Int; var name: String; var kind: String?; var data: JSONValue?; var ids: [String]; var version: Int; var folder: Int?; var legacy: Int? }
    struct CFolder: Decodable { var id: Int; var name: String; var parent: Int?; var legacy: Int? }
    struct HLibrary: Decodable { var playlists: [HPlaylist]; var folders: [HFolder]; var liked: [String] }

    /// One round: read the helper, bring its changes in, and (push on) send the Mac's out.
    public func sync() async {
        guard !syncing else { return }
        syncing = true
        defer { syncing = false }
        let helper = backend.helper
        let hl: HLibrary
        do {
            hl = try await helper.get("/api/library", timeout: 15)
        } catch {
            lastError = (error as? SummitError).map { if case .unreachable = $0 { return "The Summit helper isn't running." }; return $0.message } ?? "\(error)"
            return
        }
        lastError = nil
        var changed = false
        do {
            var cps = try JSONDecoder().decode([CPlaylist].self, from: backend.ok("app.playlists"))
            var cfs = try JSONDecoder().decode([CFolder].self, from: backend.ok("app.folders"))
            if !state.initialized { initialize(cps, cfs) }

            changed = try await syncFolders(hl.folders, &cfs) || changed
            cps = try JSONDecoder().decode([CPlaylist].self, from: backend.ok("app.playlists"))
            changed = try await syncPlaylists(hl.playlists, cps, cfs) || changed
            changed = try await syncLikes(Set(hl.liked)) || changed
            lastSync = Date()
        } catch {
            lastError = (error as? SummitError)?.message ?? "\(error)"
        }
        save()
        if changed { onCoreChanged?() }
    }

    /// First run: the core was imported from a copy of the helper's database, so the imported playlists / folders /
    /// likes are the helper's as of that copy.
    private func initialize(_ cps: [CPlaylist], _ cfs: [CFolder]) {
        for p in cps { if let l = p.legacy { state.playlists[String(p.id)] = PL(h: l, hv: p.version, cv: p.version) } }
        let byID = Dictionary(cfs.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        for f in cfs {
            guard let l = f.legacy else { continue }
            let hp = f.parent.flatMap { byID[$0]?.legacy }
            state.folders[String(f.id)] = FL(h: l, hn: f.name, hp: hp, cn: f.name, cp: f.parent)
        }
        state.likes = ((try? backend.json("app.library")) as? [String: Any])?["liked"] as? [String] ?? []
        state.initialized = true
    }

    private func coreFolder(forHelper h: Int?) -> Int? {
        guard let h else { return nil }
        return state.folders.first { $0.value.h == h }.flatMap { Int($0.key) }
    }

    private func helperFolder(forCore c: Int?) -> Int? {
        guard let c else { return nil }
        return state.folders[String(c)]?.h
    }

    private func syncFolders(_ hfs: [HFolder], _ cfs: inout [CFolder]) async throws -> Bool {
        var changed = false
        let hByID = Dictionary(hfs.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        let cByID = Dictionary(cfs.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        // New on the helper → into the core (parents first: repeat until nothing new).
        var progress = true
        while progress {
            progress = false
            for h in hfs where !state.folders.values.contains(where: { $0.h == h.id }) {
                if let p = h.parent, coreFolder(forHelper: p) == nil, hByID[p] != nil { continue }
                let o = try backend.json("app.folder.create", ["name": h.name, "parent": coreFolder(forHelper: h.parent) ?? 0]) as? [String: Any]
                guard let cid = o?["id"] as? Int else { continue }
                _ = try? backend.ok("app.set_legacy", ["id": cid, "legacy": h.id])
                state.folders[String(cid)] = FL(h: h.id, hn: h.name, hp: h.parent, cn: h.name, cp: coreFolder(forHelper: h.parent))
                log("Folder “\(h.name)” came from the helper")
                changed = true; progress = true
            }
        }
        for (k, m) in state.folders {
            guard let cid = Int(k) else { continue }
            let c = cByID[cid], h = hByID[m.h]
            switch (c, h) {
            case (nil, nil):
                state.folders[k] = nil
            case (nil, .some(let h)):
                // Deleted on the Mac.
                if state.push { _ = try? await backend.helper.delete("/api/folders/\(h.id)", as: OK.self); log("Folder “\(h.name)” removed from the helper") }
                state.folders[k] = nil
            case (.some(let c), nil):
                // Deleted on the helper: drop it here too unless the Mac renamed / moved it since.
                if c.name == m.cn && c.parent == m.cp {
                    _ = try backend.ok("app.folder.delete", ["id": c.id]); changed = true
                    log("Folder “\(c.name)” was deleted on another device")
                }
                state.folders[k] = nil
            case (.some(let c), .some(let h)):
                let helperMoved = h.name != m.hn || h.parent != m.hp
                let macMoved = c.name != m.cn || c.parent != m.cp
                if helperMoved && !macMoved {
                    _ = try backend.ok("app.folder.update", ["id": c.id, "name": h.name, "parent": coreFolder(forHelper: h.parent) ?? 0])
                    changed = true
                    state.folders[k] = FL(h: h.id, hn: h.name, hp: h.parent, cn: h.name, cp: coreFolder(forHelper: h.parent))
                } else if macMoved && state.push {
                    let r: Folder? = try? await backend.helper.put("/api/folders/\(h.id)", ["name": .string(c.name), "parent": JSONValue(helperFolder(forCore: c.parent) ?? 0)])
                    if let r { state.folders[k] = FL(h: h.id, hn: r.name, hp: r.parent, cn: c.name, cp: c.parent) }
                } else if helperMoved && macMoved {
                    log("Folder “\(c.name)” changed on both: kept the Mac's", conflict: true)
                    state.folders[k] = FL(h: h.id, hn: h.name, hp: h.parent, cn: m.cn, cp: m.cp)
                }
            }
        }
        // New on the Mac → the helper (push).
        if state.push {
            for c in cfs where state.folders[String(c.id)] == nil {
                if let p = c.parent, state.folders[String(p)] == nil { continue }   // parent first, next round
                if let f: Folder = try? await backend.helper.post("/api/folders", ["name": .string(c.name), "parent": JSONValue(helperFolder(forCore: c.parent) ?? 0)]) {
                    _ = try? backend.ok("app.set_legacy", ["id": c.id, "legacy": f.id])
                    state.folders[String(c.id)] = FL(h: f.id, hn: f.name, hp: f.parent, cn: c.name, cp: c.parent)
                    log("Folder “\(c.name)” sent to the helper")
                }
            }
        }
        cfs = try JSONDecoder().decode([CFolder].self, from: backend.ok("app.folders"))
        return changed
    }

    private func syncPlaylists(_ hps: [HPlaylist], _ cps: [CPlaylist], _ cfs: [CFolder]) async throws -> Bool {
        var changed = false
        let hByID = Dictionary(hps.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        let cByID = Dictionary(cps.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        func dataObj(_ d: JSONValue?) -> Any { (try? JSONSerialization.jsonObject(with: JSONEncoder().encode(d ?? .null), options: [.fragmentsAllowed])) ?? NSNull() }

        // New on the helper (the phone made it) → the core.
        for h in hps where !state.playlists.values.contains(where: { $0.h == h.id }) {
            let o = try backend.json("app.playlist.create", ["name": h.name, "ids": h.ids, "kind": h.kind ?? "playlist",
                                                              "data": dataObj(h.data), "folder": coreFolder(forHelper: h.folder) ?? 0]) as? [String: Any]
            guard let cid = o?["id"] as? Int, let cv = o?["version"] as? Int else { continue }
            _ = try? backend.ok("app.set_legacy", ["id": cid, "legacy": h.id])
            state.playlists[String(cid)] = PL(h: h.id, hv: h.version, cv: cv)
            log("Playlist “\(h.name)” came from the helper")
            changed = true
        }
        for (k, m) in state.playlists {
            guard let cid = Int(k) else { continue }
            let c = cByID[cid], h = hByID[m.h]
            if m.deleted == true {
                // Deleted on the Mac while push was off: forget it once the helper's copy is gone.
                if let h, state.push, h.version == m.hv {
                    _ = try? await backend.helper.delete("/api/playlists/\(h.id)", as: OK.self)
                    log("Playlist “\(h.name)” removed from the helper"); state.playlists[k] = nil
                } else if h == nil { state.playlists[k] = nil }
                continue
            }
            switch (c, h) {
            case (nil, nil):
                state.playlists[k] = nil
            case (nil, .some(let h)):
                if state.push && h.version == m.hv {
                    _ = try? await backend.helper.delete("/api/playlists/\(h.id)", as: OK.self)
                    log("Playlist “\(h.name)” removed from the helper")
                    state.playlists[k] = nil
                } else if h.version != m.hv {
                    log("Playlist “\(h.name)” was deleted on the Mac but changed on another device", conflict: true)
                    state.playlists[k] = nil   // comes back as a new playlist next round: nothing is lost
                } else {
                    state.playlists[k]?.deleted = true   // not on the phone until push is on
                }
            case (.some(let c), nil):
                if c.version == m.cv {
                    _ = try backend.ok("app.playlist.delete", ["id": c.id]); changed = true
                    log("Playlist “\(c.name)” was deleted on another device")
                    state.playlists[k] = nil
                } else {
                    log("Playlist “\(c.name)” was deleted on another device but changed on the Mac: kept", conflict: true)
                    state.playlists[k] = nil   // a new playlist on the helper's side when push is on
                }
            case (.some(let c), .some(let h)):
                let helperChanged = h.version != m.hv, macChanged = c.version != m.cv
                if helperChanged && !macChanged {
                    let o = try backend.json("app.playlist.update", ["id": c.id, "name": h.name, "ids": h.ids, "data": dataObj(h.data),
                                                                      "folder": coreFolder(forHelper: h.folder) ?? 0]) as? [String: Any]
                    state.playlists[k] = PL(h: h.id, hv: h.version, cv: o?["version"] as? Int ?? c.version + 1)
                    log("Playlist “\(h.name)” updated from another device")
                    changed = true
                } else if macChanged && state.push {
                    let body: JSONValue = ["name": .string(c.name), "ids": JSONValue(c.ids), "folder": JSONValue(helperFolder(forCore: c.folder) ?? 0),
                                           "base": JSONValue(h.version)]
                    if let r: Playlist = try? await backend.helper.put("/api/playlists/\(h.id)", body) {
                        state.playlists[k] = PL(h: h.id, hv: r.version, cv: c.version)
                    }
                } else if helperChanged && macChanged {
                    log("Playlist “\(c.name)” changed on the Mac and on another device: kept the Mac's", conflict: true)
                    state.playlists[k] = PL(h: h.id, hv: h.version, cv: m.cv)
                }
            }
        }
        // New on the Mac → the helper (push).
        if state.push {
            for c in cps where state.playlists[String(c.id)] == nil {
                if let r: Created = try? await backend.helper.createPlaylist(name: c.name, ids: c.ids, kind: c.kind ?? "playlist",
                                                                              folder: helperFolder(forCore: c.folder)) {
                    _ = try? backend.ok("app.set_legacy", ["id": c.id, "legacy": r.id])
                    state.playlists[String(c.id)] = PL(h: r.id, hv: r.version ?? 1, cv: c.version)
                    log("Playlist “\(c.name)” sent to the helper")
                }
            }
        }
        return changed
    }

    private func syncLikes(_ helper: Set<String>) async throws -> Bool {
        let base = Set(state.likes)
        let core = Set(((try? backend.json("app.library")) as? [String: Any])?["liked"] as? [String] ?? [])
        var changed = false
        for id in helper.subtracting(base) where !core.contains(id) {
            if (try? backend.ok("app.like", ["id": id, "liked": true])) != nil { changed = true }
        }
        for id in base.subtracting(helper) where core.contains(id) {
            if (try? backend.ok("app.like", ["id": id, "liked": false])) != nil { changed = true }
        }
        let result = core.union(helper.subtracting(base)).subtracting(base.subtracting(helper))
        if state.push {
            for id in result.subtracting(helper) { _ = try? await backend.helper.setLiked(id, true) }
            for id in helper.subtracting(result) { _ = try? await backend.helper.setLiked(id, false) }
            state.likes = Array(result)
        } else {
            // Without push, remember what the helper has, so its next changes are seen as changes.
            state.likes = Array(helper)
        }
        if changed { log("Likes updated from another device") }
        return changed
    }
}

/// The phone seam (SummitKit `DeviceSyncService`): the Native Services agent's core-served sync replaces this.
extension HelperBridge: DeviceSyncService {}
