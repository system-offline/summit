import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// Tree mode's state: the tree (persisted as `summit.tree`), the camera, neighbour lookups (cached, off main),
/// and the actions the stage, the outline and the keyboard share. One per app; survives switching screens.
@MainActor @Observable
final class TreeModel {
    static let shared = TreeModel()

    var state: TreeState { didSet { scheduleSave() } }
    /// Nodes waiting for their neighbours.
    var loading = Set<Int>()
    /// A node to flash (jumps from the outline / playlist pane); `flashToken` restarts the animation.
    var flash: Int?
    var flashToken = 0
    /// Stage size in points (set by the stage).
    var stage = CGSize(width: 800, height: 600)
    private var sw: Double { Double(stage.width) }
    private var sh: Double { Double(stage.height) }

    @ObservationIgnored private var cache: [String: [Int]] = [:]
    @ObservationIgnored private var saveTask: Task<Void, Never>?
    @ObservationIgnored private var cacheRevision = -1

    private init() {
        // [int] Its own suite (FastPrefs rule: a .standard write re-evaluates every @AppStorage view); the old standard
        // value is read once when the suite has none.
        if let d = Self.store.data(forKey: Self.key) ?? UserDefaults.standard.data(forKey: Self.key), let s = try? JSONDecoder().decode(TreeState.self, from: d) {
            state = s
        } else {
            state = TreeState()
        }
    }

    nonisolated static let key = "summit.tree"
    nonisolated(unsafe) static let store = UserDefaults(suiteName: (Bundle.main.bundleIdentifier ?? "summit") + ".tree") ?? .standard

    /// [int] Encoded off the main thread, written on it: a defaults write posts didChangeNotification on the writing
    /// thread, and main-actor observers trapped when this wrote from a detached task.
    private func scheduleSave() {
        saveTask?.cancel()
        let s = state
        saveTask = Task.detached(priority: .utility) {
            try? await Task.sleep(for: .milliseconds(400))
            guard !Task.isCancelled, let d = try? JSONEncoder().encode(s) else { return }
            await MainActor.run { Self.store.set(d, forKey: Self.key) }
        }
    }

    /// After the library (re)loads: drop nodes whose track is gone, re-point the rest, forget cached neighbours.
    func sync(with library: LibraryStore) {
        guard library.revision != cacheRevision else { return }
        cacheRevision = library.revision
        cache = [:]
        var s = state
        s.reindex { library.index(of: $0) }
        s.prune { i, tid in library.track(at: i)?.id == tid }
        if let p = s.plId, library.state.isLoaded, PlaylistsLookup.exists(p) == false { s.plId = nil }
        if s != state { state = s }
    }

    // MARK: planting and growing

    /// Start a tree from a track (search pick, Now playing, "Explore similar" from anywhere).
    func plant(_ trackID: String, library: LibraryStore, api: APIClient, toasts: ToastCenter) {
        guard let i = library.index(of: trackID) else { return }
        let id = state.plant(index: i, tid: trackID)
        Task { await expand(id, library: library, api: api, toasts: toasts) }
        centre(id, minScale: 0.8)
    }

    /// Open a node: show its children (fetching neighbours the first time), or add `branch` more ("More like this").
    func expand(_ id: Int, more: Bool = false, library: LibraryStore, api: APIClient, toasts: ToastCenter) async {
        guard let n = state.nodes[id], !loading.contains(id) else { return }
        if !more, !n.kids.isEmpty {
            withAnimation(.easeOut(duration: 0.28)) { state.setOpen(id, true) }
            reveal(id)
            return
        }
        loading.insert(id)
        defer { loading.remove(id) }
        let space = library.defaultSpace
        let k = state.request(for: id, want: state.branch)
        let key = "\(space):\(n.i):\(k)"
        do {
            let idx: [Int]
            if let c = cache[key] { idx = c } else {
                idx = try await api.neighbors(of: n.i, k: k, space: space)
                cache[key] = idx
            }
            let cands = idx.compactMap { i in library.track(at: i).map { (index: i, tid: $0.id) } }
            var made: [Int] = []
            let song: (String) -> String? = { tid in
                library.index(of: tid).flatMap { library.track(at: $0) }.map { TreeState.songKey(title: $0.title, artist: $0.artist) }
            }
            withAnimation(.easeOut(duration: 0.28)) { made = state.addChildren(id, cands, limit: state.branch, song: song) }
            if made.isEmpty && more { toasts.show(PLS.treeNoNeighbours) }
            reveal(id)
        } catch {
            toasts.error(error, prefix: PLS.treeNbFail())
        }
    }

    func collapse(_ id: Int) { withAnimation(.easeOut(duration: 0.2)) { state.setOpen(id, false) } }

    /// Remove a node and its subtree (Undo puts it back).
    func remove(_ id: Int, title: String, toasts: ToastCenter) {
        let before = state
        withAnimation(.easeOut(duration: 0.2)) { state.remove(id) }
        toasts.show(PLS.treeRemoved(title), undo: { [weak self] in withAnimation { self?.state = before } })
    }

    /// Clear the whole tree (the playlist stays). Undo instead of a confirm.
    func clear(toasts: ToastCenter) {
        let before = state
        var s = state
        s.clear()
        withAnimation(.easeOut(duration: 0.2)) { state = s }
        toasts.show(PLS.treeClearUndo, undo: { [weak self] in withAnimation { self?.state = before } })
    }

    // MARK: camera

    static let minScale = 0.2, maxScale = 2.5

    func zoom(by factor: Double, at p: CGPoint) {
        var c = state.cam
        let s = min(max(c.s * factor, Self.minScale), Self.maxScale)
        let wx = (p.x - c.x) / c.s, wy = (p.y - c.y) / c.s
        c.x = p.x - wx * s; c.y = p.y - wy * s; c.s = s
        state.cam = c
    }

    func pan(dx: Double, dy: Double) { state.cam.x += dx; state.cam.y += dy }

    /// Fit every visible node (max 1.2×), animated.
    func fit(animated: Bool = true) {
        let L = state.layout()
        guard L.width > 0, L.height > 0 else { return }
        let pad = 60.0
        let s = min(1.2, max(Self.minScale, min(sw / (L.width + pad * 2), sh / (L.height + pad * 2))))
        let cam = TreeCamera(x: (sw - L.width * s) / 2, y: (sh - L.height * s) / 2, s: s)
        if animated { withAnimation(.easeInOut(duration: 0.35)) { state.cam = cam } } else { state.cam = cam }
    }

    /// After a resize: fit the whole tree if it stays readable (≥ `readable` zoom); otherwise zoom to that and keep the
    /// focused song and its children in view.
    func autoFit(readable: Double = 0.65, animated: Bool = true) {
        let L = state.layout()
        guard L.width > 0, L.height > 0 else { return }
        let pad = 60.0
        let s = min(sw / (L.width + pad * 2), sh / (L.height + pad * 2))
        if s >= readable { fit(animated: animated); return }
        guard let f = state.focus ?? state.visible().first?.id, let p = L.pos[f] else { return }
        let cy = p.y + TreeState.cardH / 2
        let cam = TreeCamera(x: 24 - p.x * readable, y: sh / 2 - cy * readable, s: readable)
        if animated { withAnimation(.easeInOut(duration: 0.3)) { state.cam = cam } } else { state.cam = cam }
        reveal(f, animated: false)
    }

    /// Centre a node (at least `minScale` zoom) and flash it.
    func centre(_ id: Int, minScale: Double = 0.8) {
        let L = state.layout()
        guard let p = L.pos[id] else { return }
        let s = max(state.cam.s, minScale)
        let cx = p.x + TreeState.cardW / 2, cy = p.y + TreeState.cardH / 2
        withAnimation(.easeInOut(duration: 0.35)) {
            state.cam = TreeCamera(x: sw / 2 - cx * s, y: sh / 2 - cy * s, s: s)
        }
        flash = id
        flashToken += 1
    }

    /// Move the camera as little as possible so a node and its children are in view.
    func reveal(_ id: Int, animated: Bool = true) {
        let L = state.layout()
        guard let p = L.pos[id] else { return }
        var minX = p.x, minY = p.y, maxX = p.x + TreeState.cardW, maxY = p.y + TreeState.cardH
        for k in state.nodes[id]?.kids ?? [] { if let q = L.pos[k] {
            minX = min(minX, q.x); minY = min(minY, q.y); maxX = max(maxX, q.x + TreeState.cardW); maxY = max(maxY, q.y + TreeState.cardH)
        } }
        let c = state.cam, m = 24.0
        let sx0 = minX * c.s + c.x, sx1 = maxX * c.s + c.x, sy0 = minY * c.s + c.y, sy1 = maxY * c.s + c.y
        var dx = 0.0, dy = 0.0
        if sx1 - sx0 > sw - 2 * m { dx = m - sx0 } else if sx0 < m { dx = m - sx0 } else if sx1 > sw - m { dx = sw - m - sx1 }
        if sy1 - sy0 > sh - 2 * m { dy = m - sy0 } else if sy0 < m { dy = m - sy0 } else if sy1 > sh - m { dy = sh - m - sy1 }
        guard dx != 0 || dy != 0 else { return }
        if animated { withAnimation(.easeInOut(duration: 0.3)) { state.cam.x += dx; state.cam.y += dy } }
        else { state.cam.x += dx; state.cam.y += dy }
    }

    // MARK: keyboard walking

    func move(_ dir: Int) {   // -1 previous sibling, +1 next
        guard let f = state.focus else { return }
        let sib = state.siblings(f)
        guard let k = sib.firstIndex(of: f), sib.indices.contains(k + dir) else { return }
        state.focus = sib[k + dir]
        reveal(sib[k + dir])
    }

    func toParent() {
        guard let f = state.focus, let n = state.nodes[f] else { return }
        if n.open && !n.kids.isEmpty { collapse(f) } else if let p = n.parent { state.focus = p; reveal(p) }
    }
}

/// Lets TreeModel check playlist ids without holding the store.
@MainActor
enum PlaylistsLookup {
    static weak var store: PlaylistStore?
    static func exists(_ id: Int) -> Bool? { store.map { $0.playlist(id) != nil } }
}
