import Foundation

// Pure logic behind the Playlists and Tree screens (tested in Tests/SummitKitTests/PlaylistLogicTests.swift).

public enum PlaylistLogic {
    // MARK: outline (the folder tree in the Playlists sidebar)

    public enum Row: Hashable, Sendable {
        /// A Summit folder: `count` = playlists inside, recursively.
        case folder(id: Int, depth: Int, count: Int, open: Bool)
        case playlist(id: Int, depth: Int)
        /// A rekordbox folder (read only); `key` = "rb/<a>/<b>".
        case rbFolder(key: String, name: String, depth: Int, count: Int, open: Bool)
        case rbPlaylist(id: String, depth: Int)

        public var depth: Int {
            switch self {
            case .folder(_, let d, _, _), .playlist(_, let d), .rbFolder(_, _, let d, _, _), .rbPlaylist(_, let d): return d
            }
        }
    }

    static func byName(_ a: String, _ b: String) -> Bool { a.localizedStandardCompare(b) == .orderedAscending }

    /// A folder id that no longer exists counts as top level.
    public static func effectiveParent(_ id: Int?, folders: Set<Int>) -> Int? { id.flatMap { folders.contains($0) ? $0 : nil } }

    /// Depth-first rows: each folder's subfolders first, then its playlists (same order as the rekordbox export).
    /// Closed folders hide their contents. `hiddenFolders`: folders not to show at all (none by default).
    public static func outline(playlists: [Playlist], folders: [Folder], closed: Set<Int>) -> [Row] {
        let ids = Set(folders.map(\.id))
        var subs: [Int?: [Folder]] = [:], pls: [Int?: [Playlist]] = [:]
        for f in folders { subs[effectiveParent(f.parent, folders: ids), default: []].append(f) }
        for p in playlists { pls[effectiveParent(p.folder, folders: ids), default: []].append(p) }
        for k in subs.keys { subs[k]!.sort { byName($0.name, $1.name) } }
        for k in pls.keys { pls[k]!.sort { byName($0.name, $1.name) } }
        var counts: [Int: Int] = [:]
        var visiting = Set<Int>()
        func count(_ f: Int) -> Int {
            if let c = counts[f] { return c }
            guard visiting.insert(f).inserted else { return 0 }   // a cycle (shouldn't happen): stop
            let c = (pls[f]?.count ?? 0) + (subs[f] ?? []).reduce(0) { $0 + count($1.id) }
            counts[f] = c
            return c
        }
        var out: [Row] = []
        var seen = Set<Int>()
        func walk(_ parent: Int?, _ depth: Int) {
            for f in subs[parent] ?? [] where seen.insert(f.id).inserted {
                let open = !closed.contains(f.id)
                out.append(.folder(id: f.id, depth: depth, count: count(f.id), open: open))
                if open { walk(f.id, depth + 1) }
            }
            for p in pls[parent] ?? [] { out.append(.playlist(id: p.id, depth: depth)) }
        }
        walk(nil, 0)
        return out
    }

    /// rekordbox's own playlists as a tree under a root folder "rb" (read only). Closed keys like "rb/Gig/Warmup".
    public static func rbOutline(_ rbs: [RBPlaylist], closed: Set<String>, baseDepth: Int = 0) -> [Row] {
        guard !rbs.isEmpty else { return [] }
        final class Node { var name: String; var kids: [String: Node] = [:]; var order: [String] = []; var pls: [RBPlaylist] = []
            init(_ n: String) { name = n } }
        let root = Node("rekordbox")
        for p in rbs {
            var n = root
            for f in p.folders {
                if n.kids[f] == nil { n.kids[f] = Node(f); n.order.append(f) }
                n = n.kids[f]!
            }
            n.pls.append(p)
        }
        func count(_ n: Node) -> Int { n.pls.count + n.kids.values.reduce(0) { $0 + count($1) } }
        var out: [Row] = []
        func walk(_ n: Node, _ key: String, _ depth: Int) {
            let open = !closed.contains(key)
            out.append(.rbFolder(key: key, name: n.name, depth: depth, count: count(n), open: open))
            guard open else { return }
            for k in n.order { walk(n.kids[k]!, key + "/" + k, depth + 1) }
            for p in n.pls { out.append(.rbPlaylist(id: p.id, depth: depth + 1)) }
        }
        walk(root, "rb", baseDepth)
        return out
    }

    /// Folder `id` and every folder below it (you can't drop a folder into any of these).
    public static func descendants(of id: Int, folders: [Folder]) -> Set<Int> {
        var out: Set<Int> = [id]
        var changed = true
        while changed {
            changed = false
            for f in folders where !out.contains(f.id) {
                if let p = f.parent, out.contains(p) { out.insert(f.id); changed = true }
            }
        }
        return out
    }

    /// Can a folder move into `target` (nil = top level)? Not into itself or its own subfolders, not where it is.
    public static func canMove(folder id: Int, into target: Int?, folders: [Folder]) -> Bool {
        guard let f = folders.first(where: { $0.id == id }) else { return false }
        if let target { return f.parent != target && !descendants(of: id, folders: folders).contains(target) }
        return f.parent != nil
    }

    /// Ancestor folder ids of a folder (nearest first), to open them when showing something inside.
    public static func ancestors(of folder: Int?, folders: [Folder]) -> [Int] {
        var out: [Int] = [], f = folder, seen = Set<Int>()
        while let id = f, seen.insert(id).inserted, let x = folders.first(where: { $0.id == id }) { out.append(id); f = x.parent }
        return out
    }

    // MARK: rekordbox mirror (H.rbMirrorOf)

    public struct Mirror: Equatable, Sendable {
        /// Still follows rekordbox (data.v == version): updated by each new export.
        public var following: Bool
        /// rekordbox folder path + name.
        public var path: [String]
        /// rekordbox's track count.
        public var total: Int?
        /// The rekordbox playlist it copies, if rekordbox still has it.
        public var rbID: String?
    }

    public static func mirror(of p: Playlist, rb: [RBPlaylist]) -> Mirror? {
        guard let d = p.data, let path = d["rekordbox"] else { return nil }
        let key = d["key"]?.string
        return Mirror(following: d["v"]?.int == p.version,
                      path: path.array?.compactMap(\.string) ?? [path.string ?? ""],
                      total: d["total"]?.int,
                      rbID: key.flatMap { k in rb.first { $0.key == k }?.id })
    }

    // MARK: stats

    public struct Stats: Equatable, Sendable {
        public var count: Int
        public var seconds: Int
        /// 10th–90th percentile BPM (nil when no track has one).
        public var bpm: ClosedRange<Int>?
    }

    public static func stats(_ tracks: [Track]) -> Stats {
        let b = tracks.compactMap(\.bpm).filter { $0 > 0 }.sorted()
        var range: ClosedRange<Int>?
        if !b.isEmpty {
            let lo = b[Int((Double(b.count - 1) * 0.1).rounded())], hi = b[Int((Double(b.count - 1) * 0.9).rounded())]
            range = min(lo, hi)...max(lo, hi)
        }
        return Stats(count: tracks.count, seconds: tracks.reduce(0) { $0 + $1.dur }, bpm: range)
    }

    /// "1:02:03" / "45:10".
    public static func duration(_ s: Int) -> String {
        s >= 3600 ? String(format: "%d:%02d:%02d", s / 3600, s / 60 % 60, s % 60) : String(format: "%d:%02d", s / 60, s % 60)
    }

    /// How long ago, the web's way: "N min" / "N h" (under 48 h) / "N d". Returns (number, unit) so it can be localized.
    public enum AgoUnit: Sendable { case min, h, d }
    public static func ago(_ t: Double, now: Double = Date().timeIntervalSince1970) -> (Int, AgoUnit) {
        let s = max(0, now - t)
        if s < 3600 { return (max(1, Int(s / 60)), .min) }
        if s < 48 * 3600 { return (Int(s / 3600), .h) }
        return (Int(s / 86400), .d)
    }

    // MARK: editing with tracks that aren't on the map

    /// Reorder the visible (on-map) tracks and keep the rest at the end, as the web does.
    /// `positions`/`destination` index into the visible list (`onMove` semantics).
    public static func reorder(_ ids: [String], visible: (String) -> Bool, positions: IndexSet, to destination: Int) -> [String] {
        let shown = ids.filter(visible), hidden = ids.filter { !visible($0) }
        return PlaylistStore.moving(shown, positions, to: destination) + hidden
    }

    /// Insert ids at a position of the visible list (dropped tracks), skipping ones already in it.
    /// Returns nil when nothing is new.
    public static func insert(_ new: [String], into ids: [String], visible: (String) -> Bool, at row: Int?) -> [String]? {
        var seen = Set(ids)
        let add = new.filter { seen.insert($0).inserted }
        guard !add.isEmpty else { return nil }
        var out = ids
        let shown = ids.indices.filter { visible(ids[$0]) }
        let at: Int
        if let row, row < shown.count { at = shown[max(row, 0)] }
        else { at = (shown.last.map { $0 + 1 }) ?? 0 }
        out.insert(contentsOf: add, at: min(at, out.count))
        return out
    }

    /// Insert or move one id to a position (Tree's playlist pane: dropping a card that may already be in it).
    public static func place(_ id: String, in ids: [String], visible: (String) -> Bool, at row: Int?) -> [String] {
        var shown = ids.filter(visible), hidden = ids.filter { !visible($0) }
        let wasAt = shown.firstIndex(of: id)
        var r = row ?? shown.count
        if let k = wasAt { shown.remove(at: k); if k < r { r -= 1 } }
        hidden.removeAll { $0 == id }
        shown.insert(id, at: min(max(r, 0), shown.count))
        return shown + hidden
    }

    /// "New playlist", "New playlist 2", … — the first name nobody uses.
    public static func uniqueName(_ base: String, taken: [String]) -> String {
        let t = Set(taken.map { $0.lowercased() })
        if !t.contains(base.lowercased()) { return base }
        var n = 2
        while t.contains("\(base) \(n)".lowercased()) { n += 1 }
        return "\(base) \(n)"
    }
}

// MARK: - Tree (grow a playlist by following neighbours)

public struct TreeNode: Codable, Hashable, Sendable {
    public var id: Int
    /// Track index (library position) when planted; checked against `tid` after the library reloads.
    public var i: Int
    public var tid: String
    public var parent: Int?
    public var kids: [Int]
    public var open: Bool
    public var depth: Int
}

public struct TreeCamera: Codable, Hashable, Sendable {
    public var x: Double = 0
    public var y: Double = 0
    public var s: Double = 1
    public init(x: Double = 0, y: Double = 0, s: Double = 1) { self.x = x; self.y = y; self.s = s }
}

/// The whole tree: persisted as JSON (`summit.tree`), like the web's localStorage state.
public struct TreeState: Codable, Hashable, Sendable {
    public var nodes: [Int: TreeNode] = [:]
    public var roots: [Int] = []
    public var seq = 0
    public var focus: Int?
    public var branch = 8
    public var plId: Int?
    public var cam = TreeCamera()

    public init() {}

    // Layout constants (points).
    public static let column: Double = 300
    public static let cardW: Double = 240
    public static let cardH: Double = 58
    public static let rootH: Double = 64
    public static let rowH: Double = 70
    public static let moreH: Double = 34
    public static let treeGap: Double = 40

    public var isEmpty: Bool { roots.isEmpty }

    /// Plant a new root under the existing trees; it becomes the focus.
    @discardableResult
    /// A song's identity for de-duplication: title and artist, case- and accent-insensitive, spaces collapsed.
    public static func songKey(title: String, artist: String) -> String {
        func norm(_ s: String) -> String {
            s.folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil)
                .split(whereSeparator: \.isWhitespace).joined(separator: " ")
        }
        return norm(title) + "\u{1F}" + norm(artist)
    }

    public mutating func plant(index: Int, tid: String) -> Int {
        seq += 1
        nodes[seq] = TreeNode(id: seq, i: index, tid: tid, parent: nil, kids: [], open: false, depth: 0)
        roots.append(seq)
        focus = seq
        return seq
    }

    /// Track ids of a node and its ancestors (never offered as its neighbours).
    public func lineage(_ id: Int) -> [String] {
        var out: [String] = [], n = nodes[id]
        while let x = n { out.append(x.tid); n = x.parent.flatMap { nodes[$0] } }
        return out
    }

    /// How many neighbours to ask for so that, after dropping ancestors and existing children, `want` remain.
    public func request(for id: Int, want: Int) -> Int { want + lineage(id).count + (nodes[id]?.kids.count ?? 0) }

    /// Add neighbours as children (skipping ancestors and children it already has), up to `limit`; opens the node.
    /// Returns the new node ids.
    @discardableResult
    /// `song`: a track's song identity (e.g. normalised title + artist). Two files of one song (a duplicate in the
    /// library) count as the same track, so the tree never shows the same song twice under one parent or as its own
    /// neighbour ([fixlib] QA: "Walk On · U2" twice).
    public mutating func addChildren(_ id: Int, _ candidates: [(index: Int, tid: String)], limit: Int,
                                     song: ((String) -> String?)? = nil) -> [Int] {
        guard var n = nodes[id] else { return [] }
        var skip = Set(lineage(id))
        for k in n.kids { if let t = nodes[k]?.tid { skip.insert(t) } }
        var songs = Set(skip.compactMap { song?($0) })
        var made: [Int] = []
        for c in candidates where made.count < limit && !skip.contains(c.tid) {
            if let key = song?(c.tid) { guard songs.insert(key).inserted else { continue } }
            skip.insert(c.tid)
            seq += 1
            nodes[seq] = TreeNode(id: seq, i: c.index, tid: c.tid, parent: id, kids: [], open: false, depth: n.depth + 1)
            n.kids.append(seq)
            made.append(seq)
        }
        n.open = true
        nodes[id] = n
        return made
    }

    public mutating func setOpen(_ id: Int, _ open: Bool) { nodes[id]?.open = open }

    /// Remove a node and everything under it.
    public mutating func remove(_ id: Int) {
        guard let n = nodes[id] else { return }
        var stack = [id]
        while let k = stack.popLast() { if let x = nodes.removeValue(forKey: k) { stack += x.kids } }
        if let p = n.parent { nodes[p]?.kids.removeAll { $0 == id } } else { roots.removeAll { $0 == id } }
        if let f = focus, nodes[f] == nil { focus = n.parent ?? roots.last }
    }

    public mutating func clear() { nodes = [:]; roots = []; focus = nil; cam = TreeCamera() }

    /// Nodes in depth-first order through open nodes (the outline).
    public func visible() -> [TreeNode] {
        var out: [TreeNode] = []
        func walk(_ id: Int) {
            guard let n = nodes[id] else { return }
            out.append(n)
            if n.open { n.kids.forEach(walk) }
        }
        roots.forEach(walk)
        return out
    }

    /// The node's level: its parent's children, or the roots.
    public func siblings(_ id: Int) -> [Int] {
        guard let n = nodes[id] else { return [] }
        return n.parent.flatMap { nodes[$0]?.kids } ?? roots
    }

    /// Nodes from the root down to this one (the "hot" path).
    public func path(to id: Int?) -> Set<Int> {
        var out = Set<Int>(), n = id.flatMap { nodes[$0] }
        while let x = n { out.insert(x.id); n = x.parent.flatMap { nodes[$0] } }
        return out
    }

    /// After a library reload: drop nodes whose track moved (index no longer names the same id); re-link the rest.
    public mutating func prune(valid: (Int, String) -> Bool) {
        let bad = nodes.values.filter { !valid($0.i, $0.tid) }.map(\.id)
        for id in bad where nodes[id] != nil { remove(id) }
    }

    /// Re-point indices from track ids (the library was re-laid out but the tracks still exist).
    public mutating func reindex(_ index: (String) -> Int?) {
        for k in nodes.keys { if let i = index(nodes[k]!.tid) { nodes[k]!.i = i } }
    }

    public struct Layout: Sendable {
        /// Card top-left per visible node.
        public var pos: [Int: (x: Double, y: Double)] = [:]
        /// "More like this" button top-left per open node (under its last child).
        public var more: [Int: (x: Double, y: Double)] = [:]
        public var width: Double = 0
        public var height: Double = 0
    }

    /// Levels left → right, each leaf one row, parents centred on their children, a gap between trees.
    public func layout() -> Layout {
        var L = Layout()
        var y = 0.0
        func place(_ id: Int) -> Double {   // returns the node's centre y
            guard let n = nodes[id] else { return y }
            let x = Double(n.depth) * Self.column
            let h = n.parent == nil ? Self.rootH : Self.cardH
            let kids = n.open ? n.kids.filter { nodes[$0] != nil } : []
            let cy: Double
            if kids.isEmpty {
                cy = y + Self.rowH / 2
                y += Self.rowH
            } else {
                let centres = kids.map(place)
                cy = (centres.first! + centres.last!) / 2
                L.more[id] = (x + Self.column, y)
                y += Self.moreH
            }
            L.pos[id] = (x, cy - h / 2)
            L.width = max(L.width, x + Self.cardW)
            return cy
        }
        for (k, r) in roots.enumerated() {
            if k > 0 { y += Self.treeGap }
            _ = place(r)
        }
        L.height = y
        return L
    }

    enum CodingKeys: String, CodingKey { case nodes, roots, seq, focus, branch, plId, cam }

    public init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        // JSON object keys are strings.
        let raw = try c.decodeIfPresent([String: TreeNode].self, forKey: .nodes) ?? [:]
        nodes = Dictionary(uniqueKeysWithValues: raw.compactMap { k, v in Int(k).map { ($0, v) } })
        roots = try c.decodeIfPresent([Int].self, forKey: .roots) ?? []
        seq = try c.decodeIfPresent(Int.self, forKey: .seq) ?? (nodes.keys.max() ?? 0)
        focus = try c.decodeIfPresent(Int.self, forKey: .focus)
        branch = try c.decodeIfPresent(Int.self, forKey: .branch) ?? 8
        plId = try c.decodeIfPresent(Int.self, forKey: .plId)
        cam = try c.decodeIfPresent(TreeCamera.self, forKey: .cam) ?? TreeCamera()
        roots = roots.filter { nodes[$0] != nil }
        for k in nodes.keys { nodes[k]!.kids = nodes[k]!.kids.filter { nodes[$0] != nil } }
        if let f = focus, nodes[f] == nil { focus = nil }
    }

    public func encode(to e: Encoder) throws {
        var c = e.container(keyedBy: CodingKeys.self)
        try c.encode(Dictionary(uniqueKeysWithValues: nodes.map { (String($0.key), $0.value) }), forKey: .nodes)
        try c.encode(roots, forKey: .roots)
        try c.encode(seq, forKey: .seq)
        try c.encodeIfPresent(focus, forKey: .focus)
        try c.encode(branch, forKey: .branch)
        try c.encodeIfPresent(plId, forKey: .plId)
        try c.encode(cam, forKey: .cam)
    }

    public static func == (a: TreeState, b: TreeState) -> Bool {
        a.nodes == b.nodes && a.roots == b.roots && a.seq == b.seq && a.focus == b.focus && a.branch == b.branch
            && a.plId == b.plId && a.cam == b.cam
    }
}
