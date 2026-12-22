import Foundation
import Observation

// [tagui] Tags in the app: the catalogue (categories, tags, counts), every track's tags, batch add / remove
// (instant: the local state changes first, the core write follows; one undo step per batch), tag management with
// undo, filters (tags any/all + exclude, BPM range, a tag group) and "More like this" (shared tags). Tagging is the
// DJ's own: nothing is guessed. Answered by the core (perform/core/src/tags.rs) through CoreBackend's /api/tags/*.

public struct TagCategory: Codable, Hashable, Sendable, Identifiable {
    public var id: Int
    public var name: String
    public var column: String
    public var position: Int
    public var exclusive: Bool
    public init(id: Int, name: String, column: String = "Sound", position: Int = 0, exclusive: Bool = false) {
        self.id = id; self.name = name; self.column = column; self.position = position; self.exclusive = exclusive
    }
}

public struct TagInfo: Codable, Hashable, Sendable, Identifiable {
    public var id: Int
    public var category: Int
    public var name: String
    public var parent: Int?
    public var color: String?
    public var position: Int
    /// Tracks with it (from the catalogue load; the store keeps live counts in `count(of:)`).
    public var count: Int
    public init(id: Int, category: Int, name: String, parent: Int? = nil, color: String? = nil, position: Int = 0, count: Int = 0) {
        self.id = id; self.category = category; self.name = name; self.parent = parent; self.color = color
        self.position = position; self.count = count
    }
}

/// A BPM range filter. `halfDouble`: a track also matches at half or double its tempo.
public struct BPMRange: Hashable, Sendable, Codable {
    public var min: Double
    public var max: Double
    public var halfDouble: Bool
    public init(min: Double, max: Double, halfDouble: Bool = false) {
        self.min = Swift.min(min, max); self.max = Swift.max(min, max); self.halfDouble = halfDouble
    }
    /// ±spread around a tempo.
    public static func around(_ bpm: Double, _ spread: Double = 4, halfDouble: Bool = false) -> BPMRange {
        BPMRange(min: bpm - spread, max: bpm + spread, halfDouble: halfDouble)
    }
    public func contains(_ bpm: Int?) -> Bool {
        guard let b = bpm.map(Double.init), b > 0 else { return false }
        if b >= min && b <= max { return true }
        guard halfDouble else { return false }
        return (b * 2 >= min && b * 2 <= max) || (b / 2 >= min && b / 2 <= max)
    }
    public var label: String {
        func f(_ x: Double) -> String { x == x.rounded() ? String(Int(x)) : String(format: "%.1f", x) }
        return "\(f(min))–\(f(max)) BPM" + (halfDouble ? " ½×2" : "")
    }
}

/// What a list shows: tracks with any / all of `include`, none of `exclude`, in the BPM range, in a tag group.
public struct TrackFilter: Hashable, Sendable, Codable {
    public enum Mode: String, Codable, Sendable, CaseIterable { case any, all }
    public var include: Set<Int> = []
    public var exclude: Set<Int> = []
    public var mode: Mode = .any
    public var bpm: BPMRange?
    /// A group from the Grouped view (`TagGroup.key` within `groupCategory`).
    public var group: String?
    public var groupCategory: Int?
    public init(include: Set<Int> = [], exclude: Set<Int> = [], mode: Mode = .any, bpm: BPMRange? = nil, group: String? = nil, groupCategory: Int? = nil) {
        self.include = include; self.exclude = exclude; self.mode = mode; self.bpm = bpm; self.group = group; self.groupCategory = groupCategory
    }
    public var isActive: Bool { !include.isEmpty || !exclude.isEmpty || bpm != nil || group != nil }
    public var count: Int { include.count + exclude.count + (bpm == nil ? 0 : 1) + (group == nil ? 0 : 1) }
}

/// A track's group in one category: its tags there ("Driving + Tight"), or none ("—").
public struct TagGroup: Hashable, Sendable, Comparable {
    /// Tag names in catalogue order; empty = untagged in that category.
    public var names: [String]
    public var order: [Int]
    public var key: String { names.isEmpty ? "—" : names.joined(separator: " + ") }
    public var label: String { key }
    public static func < (a: TagGroup, b: TagGroup) -> Bool {
        if a.names.isEmpty != b.names.isEmpty { return !a.names.isEmpty }
        return a.order.lexicographicallyPrecedes(b.order)
    }
}

@MainActor @Observable
public final class TagStore {
    public private(set) var categories: [TagCategory] = []
    public private(set) var tags: [TagInfo] = []
    /// Bumped on every change (memo keys, table redraws).
    public private(set) var revision = 0
    public private(set) var loaded = false
    /// Most recently used tag ids, newest first (the menus list them first).
    public private(set) var recent: [Int] = (PlayerStore.prefs.array(forKey: "tags.recent") ?? UserDefaults.standard.array(forKey: "tags.recent")) as? [Int] ?? []

    @ObservationIgnored public private(set) var confirmed: [String: Set<Int>] = [:]
    @ObservationIgnored private var byID: [Int: TagInfo] = [:]
    @ObservationIgnored private var catByID: [Int: TagCategory] = [:]
    @ObservationIgnored private var counts: [Int: Int] = [:]
    /// Core writes in flight, in order (undo waits for the write it undoes).
    @ObservationIgnored private var last: Task<Void, Never>?

    @ObservationIgnored let api: APIClient
    @ObservationIgnored public var undoManager: UndoManager?
    /// Called after every local change (table cells redraw).
    @ObservationIgnored public var onChange: [@MainActor () -> Void] = []
    @ObservationIgnored public var onError: (@MainActor (Error) -> Void)?

    public init(api: APIClient) { self.api = api }

    // MARK: load

    private struct Catalog: Decodable, Sendable { var categories: [TagCategory]; var tags: [TagInfo] }
    private struct TrackMap: Decodable, Sendable { var confirmed: [String: [Int]] }

    public func load() async {
        do {
            let c: Catalog = try await api.get("/api/tags/catalog")
            let m: TrackMap = try await api.get("/api/tags/tracks")
            setCatalog(c.categories, c.tags)
            confirmed = m.confirmed.mapValues(Set.init)
            loaded = true
            recount()
            changed()
        } catch {
            onError?(error)
        }
    }

    /// Reload only the catalogue (after management edits).
    public func reloadCatalog() async {
        guard let c: Catalog = try? await api.get("/api/tags/catalog") else { return }
        setCatalog(c.categories, c.tags)
        recount()
        changed()
    }

    /// For tests and previews: set everything directly.
    public func setForTesting(categories: [TagCategory], tags: [TagInfo], confirmed: [String: Set<Int>] = [:]) {
        setCatalog(categories, tags)
        self.confirmed = confirmed
        loaded = true
        recount()
        changed()
    }

    private func setCatalog(_ c: [TagCategory], _ t: [TagInfo]) {
        categories = c.sorted { ($0.position, $0.id) < ($1.position, $1.id) }
        tags = t
        byID = Dictionary(t.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        catByID = Dictionary(c.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        recent = recent.filter { byID[$0] != nil }
    }

    private func recount() {
        var n: [Int: Int] = [:]
        for (_, s) in confirmed { for t in s { n[t, default: 0] += 1 } }
        counts = n
    }

    /// [swlib] Set one track's tags and keep the counts right (no recount over the whole library per tag applied).
    @discardableResult private func put(_ id: String, _ new: Set<Int>) -> Bool {
        let old = confirmed[id] ?? []
        guard new != old else { return false }
        for t in old where !new.contains(t) { counts[t, default: 1] -= 1 }
        for t in new where !old.contains(t) { counts[t, default: 0] += 1 }
        confirmed[id] = new.isEmpty ? nil : new
        return true
    }
    /// [swlib] Bumped by every local tag edit: a write's answer only touches the local state while it is the newest.
    @ObservationIgnored private var edits = 0

    private func changed() {
        revision += 1
        for f in onChange { f() }
    }

    // MARK: lookup

    public func tag(_ id: Int) -> TagInfo? { byID[id] }
    public func category(_ id: Int) -> TagCategory? { catByID[id] }
    public func category(named n: String) -> TagCategory? { categories.first { $0.name.caseInsensitiveCompare(n) == .orderedSame } }
    public func tags(in category: Int) -> [TagInfo] { tags.filter { $0.category == category }.sorted { ($0.position, $0.id) < ($1.position, $1.id) } }
    /// Tracks with this tag confirmed (live).
    public func count(of tag: Int) -> Int { counts[tag] ?? 0 }

    public func has(_ id: String, _ tag: Int) -> Bool { confirmed[id]?.contains(tag) == true }

    /// A track's tags for display, in category then catalogue order.
    public func display(_ id: String) -> [TagInfo] {
        (confirmed[id] ?? []).compactMap { byID[$0] }.sorted { a, b in
            let ca = catByID[a.category]?.position ?? 99, cb = catByID[b.category]?.position ?? 99
            return (ca, a.position, a.id) < (cb, b.position, b.id)
        }
    }

    /// How many of `ids` have each tag: the menus' "(n of m)" and the palette's states.
    public func coverage(_ ids: [String]) -> [Int: Int] {
        var n: [Int: Int] = [:]
        for id in Set(ids) { for t in confirmed[id] ?? [] { n[t, default: 0] += 1 } }
        return n
    }

    // MARK: batch add / remove

    private struct RowState: Codable, Sendable {
        struct Row: Codable, Sendable { var status: String; var source: String; var weight: Double?; var updated_at: Int }
        var uid: String
        var tag: Int
        var row: Row?
    }
    private struct Applied: Decodable, Sendable { var before: [RowState]; var after: [RowState]; var changed: Int }

    /// Add a tag to tracks. Returns how many tracks gain it (0: nothing to do, no undo step).
    @discardableResult
    public func add(_ tag: Int, to ids: [String], actionName: String? = nil) -> Int {
        batch(ids, add: [tag], remove: [], actionName: actionName)
    }

    /// Remove a tag from tracks (written as rejected, so an imported tag doesn't come back). Returns how many lose it.
    @discardableResult
    public func remove(_ tag: Int, from ids: [String], actionName: String? = nil) -> Int {
        batch(ids, add: [], remove: [tag], actionName: actionName)
    }

    /// One batch = one undo step.
    @discardableResult
    public func batch(_ ids: [String], add: [Int], remove: [Int], actionName: String? = nil) -> Int {
        let ids = Array(NSOrderedSet(array: ids)) as? [String] ?? ids
        var n = 0
        var before: [String: Set<Int>] = [:]
        for id in ids {
            var c = confirmed[id] ?? []
            let old = c
            for t in add {
                if let cat = byID[t].flatMap({ catByID[$0.category] }), cat.exclusive {
                    for o in c where o != t && byID[o]?.category == cat.id { c.remove(o) }
                }
                c.insert(t)
            }
            for t in remove { c.remove(t) }
            if put(id, c) { n += 1; before[id] = old }
        }
        guard n > 0 else { return 0 }
        for t in add { touchRecent(t) }
        edits += 1
        let edit = edits
        changed()
        let body: JSONValue = ["uids": JSONValue(ids), "add": JSONValue(add), "remove": JSONValue(remove)]
        let api = api
        let prev = last
        let write = Task { @MainActor [weak self] () -> Applied? in
            await prev?.value
            do { return try await api.post("/api/tags/apply", body) as Applied } catch { self?.onError?(error); return nil }
        }
        last = Task { _ = await write.value }
        Task { @MainActor [weak self] in
            let r = await write.value
            guard let self else { return }
            if let r {
                // Older answers are dropped: a quick add → remove must not show the tag again in between.
                if self.edits == edit { self.applyLocal(r.after) }
            } else if self.edits == edit {
                // Refused: the tracks go back to what they were, so nothing looks tagged that isn't.
                var any = false
                for (id, old) in before where self.put(id, old) { any = true }
                if any { self.changed() }
            } else {
                await self.last?.value
                await self.load()   // newer edits on top: take the core's state
            }
        }
        register { s in s.undoBatch(write) }
        if let actionName { undoManager?.setActionName(actionName) }
        return n
    }

    private func undoBatch(_ write: Task<Applied?, Never>) {
        edits += 1
        later { [weak self] in
            guard let self, let r = await write.value else { return }
            self.applyLocal(r.before)
            _ = try? await self.api.post("/api/tags/restore", ["rows": self.encode(r.before)]) as Int
        }
        register { s in s.redoBatch(write) }
    }

    private func redoBatch(_ write: Task<Applied?, Never>) {
        edits += 1
        later { [weak self] in
            guard let self, let r = await write.value else { return }
            self.applyLocal(r.after)
            _ = try? await self.api.post("/api/tags/restore", ["rows": self.encode(r.after)]) as Int
        }
        register { s in s.undoBatch(write) }
    }

    private func encode(_ rows: [RowState]) -> JSONValue {
        guard let d = try? JSONEncoder().encode(rows), let v = try? JSONDecoder().decode(JSONValue.self, from: d) else { return [] }
        return v
    }

    /// Put rows in the local maps exactly as the core has them.
    private func applyLocal(_ rows: [RowState]) {
        var any = false
        for r in rows {
            var c = confirmed[r.uid] ?? []
            if r.row?.status == "confirmed" { c.insert(r.tag) } else { c.remove(r.tag) }
            if put(r.uid, c) { any = true }
        }
        if any { changed() }   // [swlib] usually nothing: the lists don't recompute twice per tag
    }

    /// Wait for every core write so far (tests, before reading the database).
    public func settle() async { await last?.value }

    private func touchRecent(_ t: Int) {
        recent.removeAll { $0 == t }
        recent.insert(t, at: 0)
        if recent.count > 8 { recent.removeLast(recent.count - 8) }
        // [swlib] FastPrefs: a standard write re-evaluates every @AppStorage view, once per tag applied.
        PlayerStore.prefs.set(recent, forKey: "tags.recent")
    }

    // MARK: management (each one undoable; the inverse is registered synchronously so redo works)

    func later(_ f: @escaping @MainActor () async -> Void) { last = chain(f) }

    /// Run after the writes before it (so undo / redo never overtake the change they reverse).
    private func chain(_ f: @escaping @MainActor () async -> Void) -> Task<Void, Never> {
        let prev = last
        return Task { @MainActor in await prev?.value; await f() }
    }

    /// Register an undo step, opening a group when none is open (an undo manager that doesn't group by event).
    private func register(_ f: @escaping @MainActor (TagStore) -> Void) {
        guard let um = undoManager else { return }
        let open = um.groupingLevel == 0 && !um.groupsByEvent
        if open { um.beginUndoGrouping() }
        um.registerUndo(withTarget: self) { s in MainActor.assumeIsolated { f(s) } }
        if open { um.endUndoGrouping() }
    }

    /// Create a tag (or find the one with that name) in a category.
    public func create(name: String, category: Int) async -> Int? {
        let n = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !n.isEmpty else { return nil }
        if let t = tags.first(where: { $0.category == category && $0.name.caseInsensitiveCompare(n) == .orderedSame }) { return t.id }
        struct R: Decodable, Sendable { var id: Int; var created: Bool }
        do {
            let r: R = try await api.post("/api/tags/create", ["category": .number(Double(category)), "name": .string(n)])
            await reloadCatalog()
            return r.id
        } catch { onError?(error); return nil }
    }

    private func snapshot(_ t: TagInfo) -> JSONValue {
        ["id": .number(Double(t.id)), "name": .string(t.name), "color": .string(t.color ?? ""),
         "category": .number(Double(t.category)), "position": .number(Double(t.position))]
    }

    /// Rename / recolor / move. Undo writes the old values back (redo the new ones).
    @discardableResult
    public func update(_ id: Int, name: String? = nil, color: String? = nil, category: Int? = nil) async -> Bool {
        guard let before = tag(id) else { return false }
        var body: [String: JSONValue] = ["id": .number(Double(id))]
        if let name { body["name"] = .string(name) }
        if let color { body["color"] = .string(color) }
        if let category { body["category"] = .number(Double(category)) }
        do {
            let _: JSONValue = try await api.post("/api/tags/update", .object(body))
            await reloadCatalog()
            let old = snapshot(before)
            register { s in s.revertTag(to: old) }
            return true
        } catch { onError?(error); return false }
    }

    private func revertTag(to v: JSONValue) {
        guard let id = v["id"]?.int, let now = tag(id) else { return }
        let cur = snapshot(now)
        register { s in s.revertTag(to: cur) }
        later { [weak self] in
            guard let self else { return }
            _ = try? await self.api.post("/api/tags/update", v) as JSONValue
            await self.reloadCatalog()
        }
    }

    /// Delete a tag (from every track). Undo puts it back with its tracks.
    @discardableResult
    public func delete(_ id: Int) async -> Bool {
        do {
            let snap: JSONValue = try await api.post("/api/tags/delete", ["id": .number(Double(id))])
            await load()
            register { s in s.undoDelete(snap) }
            return true
        } catch { onError?(error); return false }
    }

    private func undoDelete(_ snap: JSONValue) {
        register { s in s.redoDelete(snap) }
        later { [weak self] in
            guard let self else { return }
            _ = try? await self.api.post("/api/tags/undelete", snap) as Bool
            await self.load()
        }
    }

    private func redoDelete(_ snap: JSONValue) {
        register { s in s.undoDelete(snap) }
        later { [weak self] in
            guard let self, let id = snap["id"]?.int else { return }
            _ = try? await self.api.post("/api/tags/delete", ["id": .number(Double(id))]) as JSONValue
            await self.load()
        }
    }

    /// Merge `from` into `into` (every track with `from` gets `into`; `from` goes). Undo splits them again.
    @discardableResult
    public func merge(_ from: Int, into: Int) async -> Bool {
        do {
            let m: JSONValue = try await api.post("/api/tags/merge", ["from": .number(Double(from)), "into": .number(Double(into))])
            await load()
            register { s in s.undoMerge(m, from: from, into: into) }
            return true
        } catch { onError?(error); return false }
    }

    private func undoMerge(_ m: JSONValue, from: Int, into: Int) {
        // Redo merges again and needs the fresh undo data the core returns then.
        register { s in s.redoMerge(from: from, into: into) }
        later { [weak self] in
            guard let self else { return }
            _ = try? await self.api.post("/api/tags/unmerge", m) as Bool
            await self.load()
        }
    }

    private func redoMerge(from: Int, into: Int) {
        let box = MergeBox()
        register { s in s.undoMergeLater(box, from: from, into: into) }
        later { [weak self] in
            guard let self else { return }
            box.value = try? await self.api.post("/api/tags/merge", ["from": .number(Double(from)), "into": .number(Double(into))]) as JSONValue
            await self.load()
        }
    }

    private func undoMergeLater(_ box: MergeBox, from: Int, into: Int) {
        register { s in s.redoMerge(from: from, into: into) }
        later { [weak self] in
            guard let self, let m = box.value else { return }
            _ = try? await self.api.post("/api/tags/unmerge", m) as Bool
            await self.load()
        }
    }

    private final class MergeBox: @unchecked Sendable { var value: JSONValue? }

    // MARK: filters, groups, similar

    /// [perf100k] Everything the filters, groups and "more like this" read, as a value (O(1) to take: the
    /// dictionaries are copy-on-write), so big lists are filtered / grouped off the main thread.
    public var snapshot: TagSnapshot { TagSnapshot(confirmed: confirmed, byID: byID, categories: categories) }

    public func matches(_ t: Track, _ f: TrackFilter) -> Bool { snapshot.matches(t, f) }
    public func filter(_ tracks: [Track], _ f: TrackFilter) -> [Track] { snapshot.filter(tracks, f) }
    /// A track's tags in one category, as a group.
    public func group(_ id: String, in category: Int) -> TagGroup { snapshot.group(id, in: category) }
    /// Groups of these tracks in a category, biggest first (untagged last).
    public func groups(_ tracks: [Track], in category: Int) -> [(group: TagGroup, count: Int)] { snapshot.groups(tracks, in: category) }
    /// The Grouped view's order: by group (catalogue order, untagged last), then the list's own order.
    public func groupSort(_ tracks: [Track], in category: Int) -> [Track] { snapshot.groupSort(tracks, in: category) }
    /// "More like this": tracks sharing the most tags with this one (Jaccard; Era / Edit say nothing about the
    /// sound and don't count), best first. Nothing when the track has no tags.
    public func similar(to id: String, in tracks: [Track], limit: Int = 100) -> [Track] { snapshot.similar(to: id, in: tracks, limit: limit) }
}

/// [perf100k] TagStore's filter / group / similar logic over a value copy of its maps (Sendable: usable off main).
public struct TagSnapshot: Sendable {
    public var confirmed: [String: Set<Int>]
    var byID: [Int: TagInfo]
    var categories: [TagCategory]
    public init(confirmed: [String: Set<Int>], byID: [Int: TagInfo], categories: [TagCategory]) {
        self.confirmed = confirmed; self.byID = byID; self.categories = categories
    }

    public func matches(_ t: Track, _ f: TrackFilter) -> Bool {
        if let b = f.bpm, !b.contains(t.bpm) { return false }
        if !f.include.isEmpty || !f.exclude.isEmpty {
            let has = confirmed[t.id] ?? []
            if !f.exclude.isDisjoint(with: has) { return false }
            if !f.include.isEmpty {
                if f.mode == .all ? !f.include.isSubset(of: has) : f.include.isDisjoint(with: has) { return false }
            }
        }
        if let g = f.group, let cat = f.groupCategory, group(t.id, in: cat).key != g { return false }
        return true
    }

    public func filter(_ tracks: [Track], _ f: TrackFilter) -> [Track] {
        guard f.isActive else { return tracks }
        // [perf100k] The group test builds a TagGroup: once per distinct tag set, not per track.
        if let g = f.group, let cat = f.groupCategory {
            var memo: [Set<Int>: Bool] = [:]
            var plain = f; plain.group = nil
            let none = Set<Int>()
            return tracks.filter { t in
                guard matches(t, plain) else { return false }
                let set = confirmed[t.id] ?? none
                if let m = memo[set] { return m }
                let m = group(of: set, in: cat).key == g
                memo[set] = m
                return m
            }
        }
        return tracks.filter { matches($0, f) }
    }

    public func group(_ id: String, in category: Int) -> TagGroup { group(of: confirmed[id] ?? [], in: category) }

    /// The name of a track's first tag in display order (TagStore.display), nil when untagged.
    public func firstDisplayName(_ id: String) -> String? {
        guard let set = confirmed[id], !set.isEmpty else { return nil }
        let pos = { (c: Int) in categories.first { $0.id == c }?.position ?? 99 }
        return set.compactMap { byID[$0] }.min { a, b in (pos(a.category), a.position, a.id) < (pos(b.category), b.position, b.id) }?.name
    }

    func group(of set: Set<Int>, in category: Int) -> TagGroup {
        let ts = set.compactMap { byID[$0] }.filter { $0.category == category }.sorted { ($0.position, $0.id) < ($1.position, $1.id) }
        return TagGroup(names: ts.map(\.name), order: ts.map(\.position))
    }

    public func groups(_ tracks: [Track], in category: Int) -> [(group: TagGroup, count: Int)] {
        // [perf100k] Count distinct tag sets first (a handful), then build one group per set.
        var bySet: [Set<Int>: Int] = [:]
        let none = Set<Int>()
        for t in tracks { bySet[confirmed[t.id] ?? none, default: 0] += 1 }
        var n: [TagGroup: Int] = [:]
        for (set, c) in bySet { n[group(of: set, in: category), default: 0] += c }
        return n.map { ($0.key, $0.value) }.sorted { a, b in
            if a.0.names.isEmpty != b.0.names.isEmpty { return !a.0.names.isEmpty }
            return a.1 != b.1 ? a.1 > b.1 : a.0 < b.0
        }
    }

    public func groupSort(_ tracks: [Track], in category: Int) -> [Track] {
        // [perflib] A group per distinct tag set (a handful), ranked once; the tracks then sort by (rank, position):
        // 50,000 tracks went from ~480 ms (a group built and compared per track) to a few ms.
        var memo: [Set<Int>: Int] = [:]
        var groups: [TagGroup] = []
        let none = Set<Int>()
        let gid: [Int] = tracks.map { t in
            let set = confirmed[t.id] ?? none
            if let g = memo[set] { return g }
            groups.append(group(of: set, in: category))
            memo[set] = groups.count - 1
            return groups.count - 1
        }
        // Equal groups (two tag sets with nothing in this category) share a rank.
        let distinct = Array(Set(groups)).sorted { $0 < $1 || (!($1 < $0) && $0.key < $1.key) }
        var rankOf: [TagGroup: Int] = [:]
        for (r, g) in distinct.enumerated() { rankOf[g] = r }
        let rank = gid.map { rankOf[groups[$0]]! }
        return tracks.indices.sorted { (rank[$0], $0) < (rank[$1], $1) }.map { tracks[$0] }
    }

    public func similar(to id: String, in tracks: [Track], limit: Int = 100) -> [Track] {
        let ignore = Set(categories.filter { ["era", "edit"].contains($0.name.lowercased()) }.map(\.id))
        func tagset(_ x: String) -> Set<Int> { (confirmed[x] ?? []).filter { byID[$0].map { !ignore.contains($0.category) } ?? false } }
        let mine = tagset(id)
        guard !mine.isEmpty else { return [] }
        var scored: [(Double, Track)] = []
        for t in tracks where t.id != id {
            let theirs = tagset(t.id)
            let shared = mine.intersection(theirs).count
            guard shared > 0 else { continue }
            scored.append((Double(shared) / Double(mine.union(theirs).count), t))
        }
        return scored.sorted { $0.0 != $1.0 ? $0.0 > $1.0 : $0.1.index < $1.1.index }.prefix(limit).map(\.1)
    }
}

extension TagSnapshot {
    /// [swperf] A track's tags in the categories with these lower-case names (Perform's Next).
    public func tagIDs(_ id: String, in names: Set<String>) -> Set<Int> {
        guard let set = confirmed[id], !set.isEmpty else { return [] }
        let cats = Set(categories.filter { names.contains($0.name.lowercased()) }.map(\.id))
        return set.filter { byID[$0].map { cats.contains($0.category) } ?? false }
    }
    /// [swperf] Tag names in catalogue order.
    public func names(_ ids: Set<Int>) -> [String] {
        ids.compactMap { byID[$0] }.sorted { ($0.category, $0.position, $0.id) < ($1.category, $1.position, $1.id) }.map(\.name)
    }
}
