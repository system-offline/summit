import Foundation
import Observation

/// Summit's playlists and folders (plus rekordbox's own playlists, read only).
/// Every change is optimistic, sent with the playlist's `version` as `base`, undoable through `undoManager`
/// (the window's), and announced with a toast that has Undo. On a conflict (changed on the phone) it reloads.
@MainActor @Observable
public final class PlaylistStore {
    public private(set) var playlists: [Playlist] = [] { didSet { lookup = nil; revision &+= 1 } }
    public private(set) var folders: [Folder] = [] { didSet { lookup = nil; revision &+= 1 } }
    /// [aklib] Bumped on every change to playlists / folders (caches derived from them, e.g. the track menu's
    /// "Add to playlist" list, key on it). Not observed.
    @ObservationIgnored public private(set) var revision = 0

    /// [menus] id → index and folder → children, rebuilt once after a change (menus, sidebars and rows look playlists
    /// up per row: a linear scan each was O(rows × playlists) per render with 200+ playlists).
    private struct Lookup {
        var playlist: [Int: Int] = [:], folder: [Int: Int] = [:]
        var playlistsIn: [Int?: [Playlist]] = [:], foldersIn: [Int?: [Folder]] = [:]
    }
    @ObservationIgnored private var lookup: Lookup?
    private var index: Lookup {
        _ = playlists; _ = folders   // observed like the arrays themselves
        if let l = lookup { return l }
        var l = Lookup()
        for (i, p) in playlists.enumerated() { if l.playlist[p.id] == nil { l.playlist[p.id] = i }; l.playlistsIn[p.folder, default: []].append(p) }
        for (i, f) in folders.enumerated() { if l.folder[f.id] == nil { l.folder[f.id] = i }; l.foldersIn[f.parent, default: []].append(f) }
        for k in l.playlistsIn.keys { l.playlistsIn[k]!.sort { $0.name.localizedStandardCompare($1.name) == .orderedAscending } }
        for k in l.foldersIn.keys { l.foldersIn[k]!.sort { $0.name.localizedStandardCompare($1.name) == .orderedAscending } }
        lookup = l
        return l
    }
    public private(set) var rbPlaylists: [RBPlaylist] = []
    public private(set) var state: LoadState = .idle

    @ObservationIgnored let api: APIClient
    @ObservationIgnored let toasts: ToastCenter?
    @ObservationIgnored public var undoManager: UndoManager?

    public init(api: APIClient, toasts: ToastCenter? = nil) {
        self.api = api
        self.toasts = toasts
    }

    /// Fill from a library payload (LibraryStore calls this on every load).
    public func apply(_ p: LibraryPayload) {
        playlists = p.playlists; folders = p.folders; rbPlaylists = p.rbPlaylists
        state = .loaded
    }

    /// Reload only playlists and folders.
    public func reload() async {
        do {
            async let p = api.playlists()
            async let f = api.folders()
            (playlists, folders) = try await (p, f)
            state = .loaded
        } catch {
            if state != .loaded { state = .failed(error.summitMessage) } else { toasts?.error(error) }
        }
    }

    /// Phone-edit pickup: fetch playlists + folders and adopt them if they differ (skipped while our own writes are queued).
    public func refreshIfChanged() async {
        guard inFlight.values.allSatisfy({ $0 <= 0 }) else { return }
        guard let p = try? await api.playlists(), let f = try? await api.folders() else { return }
        guard inFlight.values.allSatisfy({ $0 <= 0 }) else { return }
        if p != playlists { playlists = p }
        if f != folders { folders = f }
    }

    /// Take a whole new set from the server (rekordbox mirror replies). (Added by the Playlists agent.)
    public func replace(playlists p: [Playlist], folders f: [Folder], rbPlaylists rb: [RBPlaylist]? = nil) {
        playlists = p; folders = f
        if let rb { rbPlaylists = rb }
        state = .loaded
    }

    /// Network writes still in flight (Added by the Playlists agent.)
    public var hasPendingWrites: Bool { inFlight.values.contains { $0 > 0 } }

    // MARK: lookup

    public func playlist(_ id: Int) -> Playlist? { index.playlist[id].map { playlists[$0] } }
    public func folder(_ id: Int) -> Folder? { index.folder[id].map { folders[$0] } }
    /// Playlists directly in a folder (nil = top level), in name order.
    public func playlists(in folder: Int?) -> [Playlist] { index.playlistsIn[folder] ?? [] }
    /// Subfolders of a folder (nil = top level), in name order.
    public func folders(in parent: Int?) -> [Folder] { index.foldersIn[parent] ?? [] }
    /// "rekordbox › Micros" for a folder id.
    public func path(of folder: Int?) -> [String] {
        var out: [String] = [], seen = Set<Int>(), f = folder
        while let id = f, let x = self.folder(id), !seen.contains(id) { seen.insert(id); out.insert(x.name, at: 0); f = x.parent }
        return out
    }

    /// [swlib] A deleted playlist / folder that Undo brought back has a new id: old id → new id, so the undo steps from
    /// before the delete (and a route naming the old id) still find it.
    @ObservationIgnored private var movedPlaylist: [Int: Int] = [:]
    @ObservationIgnored private var movedFolder: [Int: Int] = [:]
    public func live(_ id: Int) -> Int { Self.follow(id, movedPlaylist) { self.playlist($0) != nil } }
    public func liveFolder(_ id: Int) -> Int { Self.follow(id, movedFolder) { self.folder($0) != nil } }
    private static func follow(_ id: Int, _ map: [Int: Int], _ exists: (Int) -> Bool) -> Int {
        var i = id, seen: Set<Int> = [id]
        while !exists(i), let n = map[i], seen.insert(n).inserted { i = n }
        return i
    }

    // MARK: playlists

    /// Create a playlist (undo deletes it). Returns its id.
    @discardableResult
    public func create(name: String, ids: [String] = [], folder: Int? = nil, data: JSONValue? = nil, announce: Bool = true,
                       at position: Int? = nil, undoable: Bool = true, kind: String = "playlist") async -> Int? {
        do {
            let r = try await api.createPlaylist(name: name, ids: kind == "smart" ? [] : ids, kind: kind, data: data, folder: folder)
            let p = Playlist(id: r.id, name: name, kind: kind, data: data, ids: ids, version: r.version ?? 1,
                             updated: Date().timeIntervalSince1970, folder: folder)
            playlists.insert(p, at: min(max(position ?? playlists.count, 0), playlists.count))
            if undoable { registerUndo(Self.text(.newPlaylist)) { s in s.delete(r.id, announce: false) } }
            if announce { toasts?.show(T("pl.created", "Created “{name}”", ["name": name]), undo: { [weak self] in self?.undoManager?.undo() }) }
            return r.id
        } catch {
            toasts?.error(error, prefix: T("pl.createFailed", "Couldn't create “{name}”", ["name": name]))
            return nil
        }
    }

    public func rename(_ id: Int, to name: String) {
        let id = live(id)
        guard let old = playlist(id), old.name != name, !name.isEmpty else { return }
        edit(id, action: Self.text(.rename), toast: T("pl.renamed", "Renamed to “{name}”", ["name": name]), mutate: { $0.name = name },
             send: { api, base in try await api.updatePlaylist(id, name: name, base: base) },
             undo: { s in s.rename(id, to: old.name) })
    }

    /// Delete a playlist. Undo re-creates it (same name, tracks, folder and place; a new id); redo deletes that again.
    public func delete(_ id: Int, announce: Bool = true) {
        let id = live(id)
        guard let p = playlist(id), let at = playlists.firstIndex(of: p) else { return }
        playlists.remove(at: at)
        registerUndo(Self.text(.delete)) { s in s.restore(p, at: at) }
        if announce { toasts?.show(T("pl.deleted", "Deleted “{name}”", ["name": p.name]), undo: { [weak self] in self?.undoManager?.undo() }) }
        enqueue(id) { [api] in
            do { try await api.deletePlaylist(id) } catch {
                self.playlists.insert(p, at: min(at, self.playlists.count))
                self.toasts?.error(error, prefix: T("pl.deleteFailed", "Couldn't delete “{name}”", ["name": p.name]))
            }
        }
    }

    /// Undo of a delete. Registers its own inverse synchronously (so it lands on the redo stack while undoing),
    /// then re-creates the playlist on the server; the redo deletes whatever id the server gave it, even if the
    /// create is still in flight when redo is pressed.
    private func restore(_ p: Playlist, at: Int) {
        let box = PendingID()
        registerUndo(Self.text(.delete)) { s in
            if let id = box.id { s.delete(id, announce: false) } else { box.deleteWhenCreated = true }
        }
        let task = Task { @MainActor in
            await self.queues[p.id]?.value   // the delete must reach the server first
            let id = await self.create(name: p.name, ids: p.ids, folder: p.folder.map(self.liveFolder), data: p.data, announce: false, at: at, undoable: false, kind: p.kind == "smart" ? "smart" : "playlist")
            box.id = id
            if let id, id != p.id { self.movedPlaylist[p.id] = id }
            if let id, box.deleteWhenCreated { box.deleteWhenCreated = false; self.delete(id, announce: false) }
        }
        pendingRestores.append(task)
    }

    /// The playlist tracks were last added to (offered first when dropping on the sidebar's Playlists).
    @ObservationIgnored public private(set) var lastAddedTo: Int?

    @ObservationIgnored private var pendingRestores: [Task<Void, Never>] = []

    private final class PendingID { var id: Int?; var deleteWhenCreated = false }

    /// Replace a playlist's tracks (the primitive behind add / remove / reorder). Undoable.
    public func setTracks(_ id: Int, _ ids: [String], action: String? = nil, toast: String? = nil) {
        let id = live(id)
        let action = action ?? Self.text(.edit)
        guard let old = playlist(id), old.ids != ids else { return }
        edit(id, action: action, toast: toast, mutate: { $0.ids = ids },
             send: { api, base in try await api.updatePlaylist(id, ids: ids, base: base) },
             undo: { s in s.setTracks(id, old.ids, action: action) })
    }

    /// Add tracks (at `index`, default the end). Tracks already in it are skipped unless `allowDuplicates`.
    public func add(_ trackIDs: [String], to id: Int, at index: Int? = nil, allowDuplicates: Bool = false) {
        guard let p = playlist(id) else { return }
        lastAddedTo = id
        let have = Set(p.ids)
        let new = allowDuplicates ? trackIDs : trackIDs.filter { !have.contains($0) }
        guard !new.isEmpty else { toasts?.show(T("pl.already", "Already in “{name}”", ["name": p.name])); return }
        var ids = p.ids
        ids.insert(contentsOf: new, at: min(max(index ?? ids.count, 0), ids.count))
        setTracks(id, ids, action: Self.text(.add),
                  toast: new.count == 1 ? T("pl.added1", "Added 1 track to “{name}”", ["name": p.name])
                                        : T("pl.addedN", "Added {n} tracks to “{name}”", ["name": p.name, "n": String(new.count)]))
    }

    /// Remove the tracks at these positions.
    public func remove(at positions: IndexSet, from id: Int) {
        guard let p = playlist(id) else { return }
        let ids = p.ids.enumerated().filter { !positions.contains($0.offset) }.map(\.element)
        let n = p.ids.count - ids.count
        setTracks(id, ids, action: Self.text(.remove),
                  toast: n == 1 ? T("pl.removed1", "Removed 1 track from “{name}”", ["name": p.name])
                                : T("pl.removedN", "Removed {n} tracks from “{name}”", ["name": p.name, "n": String(n)]))
    }

    /// Remove every occurrence of these track ids.
    public func remove(trackIDs: Set<String>, from id: Int) {
        guard let p = playlist(id) else { return }
        remove(at: IndexSet(p.ids.indices.filter { trackIDs.contains(p.ids[$0]) }), from: id)
    }

    /// Move tracks at `positions` so they land before `destination` (SwiftUI `onMove` semantics).
    public func move(_ positions: IndexSet, to destination: Int, in id: Int) {
        guard let p = playlist(id) else { return }
        setTracks(id, Self.moving(p.ids, positions, to: destination), action: Self.text(.reorder))
    }

    nonisolated public static func moving<T>(_ a: [T], _ positions: IndexSet, to destination: Int) -> [T] {
        var ids = a
        let valid = positions.filter { $0 < a.count }
        let moving = valid.sorted().map { ids[$0] }
        let before = valid.filter { $0 < destination }.count
        for k in valid.sorted(by: >) { ids.remove(at: k) }
        ids.insert(contentsOf: moving, at: min(max(destination - before, 0), ids.count))
        return ids
    }

    /// Move a playlist into a folder (nil = top level).
    public func move(playlist id: Int, toFolder folder: Int?) {
        let id = live(id), folder = folder.map(liveFolder)
        guard let old = playlist(id), old.folder != folder else { return }
        edit(id, action: Self.text(.move), toast: nil, mutate: { $0.folder = folder },
             send: { api, base in try await api.updatePlaylist(id, folder: folder ?? 0, base: base) },
             undo: { s in s.move(playlist: id, toFolder: old.folder) })
    }

    // MARK: smart playlists [library]

    /// Create a smart playlist (rules → tracks, live). Undo deletes it. Returns its id.
    @discardableResult
    public func createSmart(name: String, rules: SmartNode, folder: Int? = nil) async -> Int? {
        do {
            let r = try await api.createPlaylist(name: name, ids: [], kind: "smart", data: ["rules": rules.stored], folder: folder)
            if let p = try? await api.playlists() { playlists = p }
            if playlist(r.id) == nil {
                playlists.append(Playlist(id: r.id, name: name, kind: "smart", data: ["rules": rules.stored], version: r.version ?? 1, folder: folder))
            }
            registerUndo(Self.text(.newPlaylist)) { s in s.delete(r.id, announce: false) }
            toasts?.show(T("pl.created", "Created “{name}”", ["name": name]), undo: { [weak self] in self?.undoManager?.undo() })
            return r.id
        } catch {
            toasts?.error(error, prefix: T("pl.createFailed", "Couldn't create “{name}”", ["name": name]))
            return nil
        }
    }

    /// Replace a smart playlist's rules; the server sends back what they match now. Undoable.
    public func setRules(_ id: Int, _ rules: SmartNode) {
        let id = live(id)
        guard let old = playlist(id), old.isSmart, !old.smartRules.sameRules(rules) else { return }
        let before = old.smartRules
        edit(id, action: T("pl.u.rules", "Edit Rules"), toast: nil, mutate: { $0.data = ["rules": rules.stored] },
             send: { api, base in try await api.updatePlaylist(id, data: ["rules": rules.stored], base: base) },
             undo: { s in s.setRules(id, before) })
    }

    /// A static copy of what a smart playlist matches now ("Convert to Playlist"): a new playlist next to it,
    /// the smart one stays. Undo deletes the copy.
    @discardableResult
    public func snapshot(_ id: Int, name: String? = nil) async -> Int? {
        guard let p = playlist(id) else { return nil }
        let n = name ?? T("pl.snapshotName", "{name} (snapshot)", ["name": p.name])
        return await create(name: n, ids: p.ids, folder: p.folder)
    }

    /// Re-read playlists so smart ones show what their rules match now (after tags / plays / pairs change).
    public func refreshSmart() async {
        guard playlists.contains(where: \.isSmart) else { return }
        await refreshIfChanged()
    }

    // MARK: folders

    @discardableResult
    public func createFolder(name: String, parent: Int? = nil, undoable: Bool = true) async -> Int? {
        do {
            let f = try await api.createFolder(name: name, parent: parent)
            folders.append(f)
            if undoable { registerUndo(Self.text(.newFolder)) { s in s.deleteFolder(f.id, announce: false) } }
            return f.id
        } catch {
            toasts?.error(error, prefix: T("pl.folderCreateFailed", "Couldn't create folder"))
            return nil
        }
    }

    public func renameFolder(_ id: Int, to name: String) {
        let id = liveFolder(id)
        guard let old = folder(id), old.name != name, !name.isEmpty else { return }
        editFolder(id, action: Self.text(.renameFolder), local: { $0.name = name },
                   send: { api in try await api.updateFolder(id, name: name) },
                   undo: { s in s.renameFolder(id, to: old.name) })
    }

    /// Move a folder under another (nil = top level).
    public func moveFolder(_ id: Int, to parent: Int?) {
        let id = liveFolder(id), parent = parent.map(liveFolder)
        guard let old = folder(id), old.parent != parent, parent != id else { return }
        editFolder(id, action: Self.text(.moveFolder), local: { $0.parent = parent },
                   send: { api in try await api.updateFolder(id, parent: parent ?? 0) },
                   undo: { s in s.moveFolder(id, to: old.parent) })
    }

    /// Delete a folder; its playlists and subfolders move up. Local first (instant) with the undo registered at once,
    /// so undo / redo stay symmetric. Undo re-creates it (a new id) and moves them back; redo deletes that again.
    public func deleteFolder(_ id: Int, announce: Bool = true) {
        let id = liveFolder(id)
        guard let f = folder(id), let at = folders.firstIndex(where: { $0.id == id }) else { return }
        let kids = playlists.filter { $0.folder == id }.map(\.id)
        let subs = folders.filter { $0.parent == id }.map(\.id)
        let snapshot = (playlists, folders)
        folders.remove(at: at)
        for k in playlists.indices where playlists[k].folder == id { playlists[k].folder = f.parent; playlists[k].version += 1 }
        for k in folders.indices where folders[k].parent == id { folders[k].parent = f.parent }
        registerUndo(Self.text(.deleteFolder)) { s in s.restoreFolder(f, kids: kids, subs: subs) }
        if announce { toasts?.show(T("pl.folderDeleted", "Deleted folder “{name}”", ["name": f.name]), undo: { [weak self] in self?.undoManager?.undo() }) }
        enqueue(-id - 1) { [api] in
            do { try await api.deleteFolder(id) } catch {
                (self.playlists, self.folders) = snapshot
                self.toasts?.error(error, prefix: T("pl.folderDeleteFailed", "Couldn't delete folder"))
            }
        }
    }

    private func restoreFolder(_ f: Folder, kids: [Int], subs: [Int]) {
        let box = PendingID()
        registerUndo(Self.text(.deleteFolder)) { s in
            if let id = box.id { s.deleteFolder(id, announce: false) } else { box.deleteWhenCreated = true }
        }
        let task = Task { @MainActor in
            await self.queues[-f.id - 1]?.value
            guard let nf = await self.createFolder(name: f.name, parent: f.parent.map(self.liveFolder), undoable: false) else { return }
            if nf != f.id { self.movedFolder[f.id] = nf }
            self.suppressUndo = true
            for p in kids { self.move(playlist: p, toFolder: nf) }
            for sub in subs { self.moveFolder(sub, to: nf) }
            self.suppressUndo = false
            box.id = nf
            if box.deleteWhenCreated { box.deleteWhenCreated = false; self.deleteFolder(nf, announce: false) }
        }
        pendingRestores.append(task)
    }

    // MARK: internals

    enum UndoName { case newPlaylist, rename, delete, edit, add, remove, reorder, move, newFolder, renameFolder, moveFolder, deleteFolder }
    /// Undo / Redo menu names ("Undo Delete Playlist").
    static func text(_ n: UndoName) -> String {
        switch n {
        case .newPlaylist: return T("pl.u.new", "New Playlist")
        case .rename: return T("pl.u.rename", "Rename Playlist")
        case .delete: return T("pl.u.delete", "Delete Playlist")
        case .edit: return T("pl.u.edit", "Edit Playlist")
        case .add: return T("pl.u.add", "Add to Playlist")
        case .remove: return T("pl.u.remove", "Remove from Playlist")
        case .reorder: return T("pl.u.reorder", "Reorder Playlist")
        case .move: return T("pl.u.move", "Move Playlist")
        case .newFolder: return T("pl.u.newFolder", "New Folder")
        case .renameFolder: return T("pl.u.renameFolder", "Rename Folder")
        case .moveFolder: return T("pl.u.moveFolder", "Move Folder")
        case .deleteFolder: return T("pl.u.deleteFolder", "Delete Folder")
        }
    }

    /// Set (synchronously, never across an await) while replaying parts of an undo that must not register their own.
    @ObservationIgnored private var suppressUndo = false

    private func registerUndo(_ name: String, _ handler: @escaping @MainActor (PlaylistStore) -> Void) {
        guard let um = undoManager, !suppressUndo else { return }
        let ownGroup = !um.groupsByEvent && um.groupingLevel == 0  // no event loop grouping (tests, background)
        if ownGroup { um.beginUndoGrouping() }
        um.registerUndo(withTarget: self) { s in MainActor.assumeIsolated { handler(s) } }
        um.setActionName(name)
        if ownGroup { um.endUndoGrouping() }
    }

    @ObservationIgnored private var queues: [Int: Task<Void, Never>] = [:]
    @ObservationIgnored private var inFlight: [Int: Int] = [:]

    /// Run network work for one playlist after the previous one finished (so each send carries the latest version).
    private func enqueue(_ id: Int, _ work: @escaping @MainActor () async -> Void) {
        let prev = queues[id]
        inFlight[id, default: 0] += 1
        queues[id] = Task { @MainActor in
            await prev?.value
            await work()
            self.inFlight[id, default: 1] -= 1
        }
    }

    /// Wait until all pending network writes have finished (tests, before quitting).
    public func settle() async {
        for t in pendingRestores { await t.value }
        pendingRestores.removeAll()
        for t in queues.values { await t.value }
    }

    /// Optimistic playlist edit: change locally and register undo now; send (with the latest `base`) in order.
    /// While more edits are queued, only the server's version is taken, so the UI never flickers back.
    private func edit(_ id: Int, action: String, toast: String?, mutate: (inout Playlist) -> Void,
                      send: @escaping @Sendable (APIClient, Int) async throws -> Playlist,
                      undo: @escaping @MainActor (PlaylistStore) -> Void) {
        guard let k = playlists.firstIndex(where: { $0.id == id }) else { return }
        let before = playlists[k]
        mutate(&playlists[k])
        registerUndo(action, undo)
        if let toast { toasts?.show(toast, undo: { [weak self] in self?.undoManager?.undo() }) }
        enqueue(id) { [api] in
            let base = self.playlist(id)?.version ?? before.version
            do {
                let server = try await send(api, base)
                if let j = self.playlists.firstIndex(where: { $0.id == id }) {
                    if (self.inFlight[id] ?? 0) > 1 { self.playlists[j].version = server.version } else { self.playlists[j] = server }
                }
            } catch {
                if let j = self.playlists.firstIndex(where: { $0.id == id }) { self.playlists[j] = before }
                if (error as? SummitError) == .conflict {
                    await self.reload()
                    self.toasts?.error(SummitError.conflict)
                } else {
                    self.toasts?.error(error, prefix: T("pl.changeFailed", "Couldn't change “{name}”", ["name": before.name]))
                }
            }
        }
    }

    private func editFolder(_ id: Int, action: String, local: (inout Folder) -> Void,
                            send: @escaping @Sendable (APIClient) async throws -> Folder,
                            undo: @escaping @MainActor (PlaylistStore) -> Void) {
        guard let k = folders.firstIndex(where: { $0.id == id }) else { return }
        let before = folders[k]
        local(&folders[k])
        registerUndo(action, undo)
        enqueue(-id - 1) { [api] in
            do {
                let f = try await send(api)
                if let j = self.folders.firstIndex(where: { $0.id == id }) { self.folders[j] = f }
            } catch {
                if let j = self.folders.firstIndex(where: { $0.id == id }) { self.folders[j] = before }
                self.toasts?.error(error, prefix: T("pl.folderChangeFailed", "Couldn't change folder “{name}”", ["name": before.name]))
            }
        }
    }
}
