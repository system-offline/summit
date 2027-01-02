import Foundation
import Observation
import SummitKit
import SummitUI
import SwiftUI

/// State shared by Library, Liked, Search and Discover: helpers over LibraryStore's artist index and search;
/// built off the main actor once per library load), per-screen UI state that survives switching screens (so tab
/// switches are instant and nothing resets), the neighbours cache, and Discover's picks.
@MainActor @Observable
final class BrowseModel {
    static let shared = BrowseModel()

    // MARK: library helpers (on top of LibraryStore's artist index and ranked search)

    /// The artist (person) with this name, else the first person credited in it ("A ft. B" → A).
    func artist(named name: String, in library: LibraryStore) -> LibraryStore.Artist? {
        if let a = library.artist(named: name) { return a }
        return LibraryStore.splitArtists(name).first.flatMap { library.artist(named: $0) }
    }

    /// Artists whose name contains every word of the filter (case/accent-insensitive), A–Z.
    /// [perf100k] Cached per (library, query, tag filter); computed off the main thread on big libraries (the last
    /// list stays up until the new one lands; older queries are dropped).
    func filterArtists(_ library: LibraryStore, _ q: String) -> [LibraryStore.Artist] {
        _ = listToken
        let w = Self.words(q)
        let f = trackFilter
        let tags = f.isActive ? TagsUI.shared.store?.snapshot : nil
        let key = "\(library.revision)\u{1}\(f.hashValue)\u{1}\(tags == nil ? 0 : TagsUI.shared.store?.revision ?? 0)\u{1}\(w.joined(separator: " "))"
        if let c = artistsCache, c.0 == key { return c.1 }
        if w.isEmpty && tags == nil { artistsCache = (key, library.artists); return library.artists }
        let snap = library.snapshot
        let work: @Sendable () -> [LibraryStore.Artist] = {
            var out = w.isEmpty ? snap.artists : snap.artists.filter { a in w.allSatisfy { a.norm.contains($0) } }
            // [tagui] The tag / BPM filter: artists with at least one matching track.
            if let tags { out = out.filter { a in a.tracks.contains { $0 < snap.tracks.count && tags.matches(snap.tracks[$0], f) } } }
            return out
        }
        if library.tracks.count >= Self.backgroundRows {
            if artistsJob?.0 != key {
                artistsJob?.1.cancel()
                artistsJob = (key, Task { @MainActor [weak self] in
                    let r = await Task.detached(priority: .userInitiated) { work() }.value
                    guard let self, !Task.isCancelled, self.artistsJob?.0 == key else { return }
                    self.artistsCache = (key, r); self.artistsJob = nil; self.listToken &+= 1
                })
            }
            return artistsCache?.1 ?? library.artists
        }
        let r = work()
        artistsCache = (key, r)
        return r
    }
    @ObservationIgnored private var artistsCache: (String, [LibraryStore.Artist])?
    @ObservationIgnored private var artistsJob: (String, Task<Void, Never>)?

    nonisolated static func words(_ q: String) -> [String] {
        q.folding(options: [.caseInsensitive, .diacriticInsensitive, .widthInsensitive], locale: nil)
            .split(whereSeparator: \.isWhitespace).map(String.init)
    }

    // MARK: Library state (persisted like the web's summit.lib)
    enum Tab: String { case artists, songs, liked }
    enum SongSort: String, CaseIterable { case az, added, bpm, grouped }   // [tagui] grouped: by the tags of one category

    var browseTab: Tab = Tab(rawValue: LibPrefs.string("library.browseTab") ?? "") ?? .artists {
        didSet { LibPrefs.set(browseTab.rawValue, "library.browseTab") }
    }
    var artist: String? = LibPrefs.string("library.artist") {
        didSet { LibPrefs.set(artist, "library.artist") }
    }
    var songSort: SongSort = SongSort(rawValue: LibPrefs.string("library.sort") ?? "") ?? .az {
        didSet { LibPrefs.set(songSort.rawValue, "library.sort") }
    }
    /// Not persisted across launches (like the web); kept while the app runs.
    var filter = ""
    var likedFilter = ""
    /// [tagui] The Library's tag / BPM / group filter (every tab), kept across launches.
    var trackFilter: TrackFilter = {
        guard let d = LibPrefs.object("library.trackFilter") as? Data, let f = try? JSONDecoder().decode(TrackFilter.self, from: d) else { return TrackFilter() }
        return f
    }() {
        didSet { LibPrefs.set(try? JSONEncoder().encode(trackFilter), "library.trackFilter") }
    }
    /// [tagui] The category the Grouped view groups by (e.g. Beat, Sound).
    var groupCategory: Int? = LibPrefs.object("library.groupCategory") as? Int {
        didSet { LibPrefs.set(groupCategory, "library.groupCategory"); trackFilter.group = nil }
    }
    /// The category the Grouped view uses now: the chosen one, else Beat, else the first.
    func groupCat(_ store: TagStore) -> Int? {
        if let g = groupCategory, store.category(g) != nil { return g }
        return store.category(named: "Beat")?.id ?? store.categories.first?.id
    }
    /// [tagui] "More like this": the Songs tab lists the tracks sharing the most tags with this one.
    var likeSeed: String?
    /// Show the Tags column in the track tables.
    /// Off unless turned on with the tag button in the Library (new key: the first default was on).
    var showTags: Bool = LibPrefs.object("tracks.tagsColumn.v2") as? Bool ?? false {
        didSet { LibPrefs.set(showTags, "tracks.tagsColumn.v2") }
    }

    /// [tagui] The tag store's revision when it matters to a list (a filter or the Grouped order), else 0.
    func tagKey(sorting grouped: Bool) -> Int {
        guard trackFilter.isActive || grouped || likeSeed != nil else { return 0 }
        return TagsUI.shared.store?.revision ?? 0
    }

    /// [tagui] Apply the Library's filter (and the Grouped order) to a list.
    func filtered(_ tracks: [Track], grouped: Bool = false) -> [Track] {
        guard let store = TagsUI.shared.store else { return tracks }
        let t = store.filter(tracks, trackFilter)
        if grouped, let c = groupCat(store) { return store.groupSort(t, in: c) }
        return t
    }
    /// [perf100k] The first row of each letter in a list (the A–Z strip).
    nonisolated static func letterFirsts(_ indices: [Int], tracks: [Track]) -> [(String, Int)] {
        var firsts: [(String, Int)] = [], seen = Set<String>()
        var last = ""
        for i in indices where i < tracks.count {
            let l = LibraryStore.letter(of: tracks[i].title)
            if l != last && !seen.contains(l) { last = l; seen.insert(l); firsts.append((l, i)) }
        }
        return firsts
    }
    /// Bumped to scroll the artist list to the open artist (centred).
    var revealArtistToken = 0

    // MARK: list cache
    /// The Songs / Liked lists, cached until the library, filter, sort or likes change. Returning the same [Track]
    /// buffer also makes TrackTable's "did the rows change?" check O(1), so re-renders cost nothing.
    struct ListKey: Equatable { var rev: Int; var filter: String; var sort: SongSort; var liked: [String]
        var tf = TrackFilter(); var tagRev = 0; var seed: String? }
    /// A computed list: rows, their library indices and total length (the summary line).
    struct ListResult: Sendable { var indices: [Int]; var tracks: [Track]; var seconds: Int
        /// The A–Z strip's first row per letter, for the plain A–Z list (computed with the list, off the main thread).
        var firsts: [(String, Int)]? = nil
        /// [swlib] Nothing matched the filter as typed: these match this closest spelling.
        var spelled: String? = nil }
    @ObservationIgnored private var listCache: [Tab: (ListKey, ListResult)] = [:]
    /// Another library altogether (tests: two apps in one process).
    func forgetLists() { listJobs = [:]; listCache = [:] }

    /// Releases derived browse caches under memory pressure (rebuilt lazily on demand).
    func trimMemory() {
        artistsJob?.1.cancel(); artistsJob = nil
        artistsCache = nil
        listJobs = [:]; listCache = [:]
        rowsCache = nil
        groupsCache = nil
        artistCache = nil
        nameCache = nil
    }
    /// [perf100k] Libraries with at least this many tracks compute their lists off the main thread: the last list
    /// stays up (and interactive) until the new one lands; a newer query cancels an older one (stale results are
    /// dropped). Smaller libraries compute in place (a few ms).
    static var backgroundRows = 8_000 { didSet { listBackgroundRows = min(1_500, backgroundRows) } }
    /// [r31] Songs and Liked: sorting 4,000 tracks took 10-14 ms on the main thread; the new order lands a frame later.
    private(set) static var listBackgroundRows = 1_500
    /// Bumped when a list computed off the main thread lands (views that read a list re-render).
    private(set) var listToken = 0
    @ObservationIgnored private var listJobs: [Tab: ListKey] = [:]   // the list each tab waits for; an older one landing is dropped

    func list(_ tab: Tab, _ library: LibraryStore) -> (indices: [Int], tracks: [Track]) {
        let r = listResult(tab, library)
        return (r.indices, r.tracks)
    }

    func listResult(_ tab: Tab, _ library: LibraryStore) -> ListResult {
        _ = listToken   // observed: a list landing from the background re-renders the reader
        let (key, job) = makeJob(tab, library)
        if let c = listCache[tab], c.0 == key { listJobs[tab] = nil; return c.1 }
        if library.tracks.count >= Self.listBackgroundRows, let shown = listCache[tab] {
            startJob(tab, key, job)
            return shown.1
        }
        let r = job.run() ?? ListResult(indices: [], tracks: [], seconds: 0)
        listCache[tab] = (key, r)
        return r
    }

    /// `listResult` is the list of what is asked for now (not the last one, shown until it comes).
    func listSettled(_ tab: Tab, _ library: LibraryStore) -> Bool { listCache[tab]?.0 == makeJob(tab, library).0 }

    /// [r32] The sort of the list `listResult` last gave (the picked sort's list may still be on its way).
    func shownSort(_ tab: Tab) -> SongSort? { listCache[tab]?.0.sort }

    private func makeJob(_ tab: Tab, _ library: LibraryStore) -> (ListKey, ListJob) {
        let grouped = tab != .liked && songSort == .grouped
        let seed = tab == .songs ? likeSeed : nil
        let key = ListKey(rev: library.revision, filter: tab == .liked ? likedFilter : filter,
                          sort: tab == .liked ? .az : songSort, liked: library.liked,
                          tf: trackFilter, tagRev: tagKey(sorting: grouped) &+ (grouped ? (groupCategory ?? -1) &* 1_000_003 : 0), seed: seed)
        let job = ListJob(tab: tab, key: key, prev: listCache[tab], lib: library.snapshot, tags: TagsUI.shared.store?.snapshot,
                          groupCat: grouped ? TagsUI.shared.store.flatMap { groupCat($0) } : nil)
        return (key, job)
    }

    private func startJob(_ tab: Tab, _ key: ListKey, _ job: ListJob) {
        guard listJobs[tab] != key else { return }
        listJobs[tab] = key
        let asked = CACurrentMediaTime()
        run(job) { [weak self] r in
            let land = {
                guard let self, let r, self.listJobs[tab] == key else { return }
                self.listCache[tab] = (key, r)
                self.listJobs[tab] = nil
                self.listToken &+= 1
            }
            // [r37] A short list (Liked) is found at once: its rows then came in the frame that draws the letter typed.
            let early = 0.009 - (CACurrentMediaTime() - asked)
            if RowStage.live, early > 0 { ShellRunLoop.after(early) { land() } } else { land() }
        }
    }
    /// Off the main thread, back through the run loop (a Task on the main actor waits while an event is being handled).
    private func run(_ job: ListJob, _ done: @escaping @MainActor @Sendable (ListResult?) -> Void) {
        DispatchQueue.global(qos: .userInitiated).async {
            let r = job.run()
            RunLoop.main.perform(inModes: [.common]) { MainActor.assumeIsolated { done(r) } }
            CFRunLoopWakeUp(CFRunLoopGetMain())
        }
    }

    /// [aklists] A big library's Songs and Liked lists, computed off the main thread as soon as it loads, so the
    /// first visit doesn't compute them on the main thread (~60 ms at 100,000 tracks).
    func prewarm(_ library: LibraryStore) {
        guard library.tracks.count >= Self.backgroundRows else { return }
        for tab in [Tab.songs, .liked] where listCache[tab] == nil {
            let (key, job) = makeJob(tab, library)
            startJob(tab, key, job)
        }
    }

    /// [r31] True when this tab's list is there; else it is computed off the main thread, whatever the library's size (a
    /// pane made ahead waits for it: sorting on the main thread took 54 ms), and `then` runs once it has landed.
    func prepare(_ tab: Tab, _ library: LibraryStore, then: @escaping @MainActor @Sendable () -> Void) -> Bool {
        let (key, job) = makeJob(tab, library)
        if let c = listCache[tab], c.0 == key { return true }
        run(job) { [weak self] r in
            if let self, let r, self.listCache[tab]?.0 != key { self.listCache[tab] = (key, r) }
            then()
        }
        return false
    }

    /// One list computation over value snapshots (runs on or off the main thread).
    struct ListJob: Sendable {
        let tab: Tab, key: ListKey, prev: (ListKey, ListResult)?
        let lib: LibraryStore.Snapshot, tags: TagSnapshot?, groupCat: Int?

        /// nil when cancelled.
        func run() -> ListResult? {
            let grouped = groupCat != nil
            // [perflib] Typing on (the query only grew, nothing else changed): every match of the longer query is a
            // match of the shorter one, so search only the last result (same order), not the whole library.
            if let c = prev, !grouped, key.seed == nil, c.1.spelled == nil, !c.1.indices.isEmpty,
               !LibraryStore.hasFacts(key.filter), !LibraryStore.hasFacts(c.0.filter),   // [swlib] "8" → "8A": not a part of it
               !c.0.filter.isEmpty, key.filter.hasPrefix(c.0.filter) {
                var p = c.0; p.filter = key.filter
                if p == key {
                    let hits = lib.filter(key.filter, in: c.1.indices)
                    if !hits.isEmpty { return Self.result(hits, lib) }   // none: look for the closest spelling below
                }
            }
            let order = tab == .liked ? lib.liked.compactMap { lib.index(of: $0) }
                : key.sort == .added ? lib.byAdded : key.sort == .bpm ? lib.byBPM : lib.byTitle
            var idx = lib.filter(key.filter, in: order)
            var spelled: String?
            if idx.isEmpty, !key.filter.isEmpty, let c = lib.closest(key.filter) {
                idx = lib.filter(c, in: order)
                if !idx.isEmpty { spelled = c }
            }
            if Task.isCancelled { return nil }
            var tracks = lib.tracks(indices: idx)
            if let seed = key.seed, let store = tags {   // [tagui] More like this: most shared tags first
                tracks = store.similar(to: seed, in: store.filter(tracks, key.tf), limit: 200)
                if let t = lib.track(id: seed) { tracks.insert(t, at: 0) }
                idx = tracks.map(\.index)
            } else if let store = tags, key.tf.isActive || grouped {
                tracks = store.filter(tracks, key.tf)
                if Task.isCancelled { return nil }
                if let c = groupCat { tracks = store.groupSort(tracks, in: c) }
                idx = tracks.map(\.index)
            }
            var r = ListResult(indices: idx, tracks: tracks, seconds: tracks.reduce(0) { $0 + $1.dur }, spelled: spelled)
            if tab == .songs, key.sort == .az, key.filter.isEmpty, !key.tf.isActive, key.seed == nil {
                r.firsts = BrowseModel.letterFirsts(idx, tracks: lib.tracks)
            }
            return r
        }
        static func result(_ idx: [Int], _ lib: LibraryStore.Snapshot) -> ListResult {
            let t = lib.tracks(indices: idx)
            return ListResult(indices: idx, tracks: t, seconds: t.reduce(0) { $0 + $1.dur })
        }
    }

    /// [r31] The row of each selected id in a list of library indices (ids not listed are left out). By library index: a map
    /// of every listed id took 15 ms on the main thread for the first key typed with a song selected.
    static func places(_ ids: Set<String>, in indices: [Int], _ library: LibraryStore) -> [String: Int] {
        let tracks = library.tracks   // read once: each read of an observed property costs
        var wanted = [Bool](repeating: false, count: tracks.count), left = 0
        for id in ids { if let i = library.index(of: id), i < wanted.count, !wanted[i] { wanted[i] = true; left += 1 } }
        var out: [String: Int] = [:]
        guard left > 0 else { return out }
        for (row, i) in indices.enumerated() where i < wanted.count && wanted[i] {
            wanted[i] = false; left -= 1
            out[tracks[i].id] = row
            if left == 0 { break }
        }
        return out
    }

    /// [perf100k] Row of each id in a list (the selection bar's order, keeping a selection across filter changes),
    /// built once per list.
    @ObservationIgnored private var rowsCache: (Tab, [Track], [String: Int])?
    func rows(_ tab: Tab, _ tracks: [Track]) -> [String: Int] {
        if let c = rowsCache, c.0 == tab, c.1.withUnsafeBufferPointer({ a in tracks.withUnsafeBufferPointer { a.baseAddress == $0.baseAddress && a.count == $0.count } }) { return c.2 }
        var m = [String: Int](minimumCapacity: tracks.count)
        for (k, t) in tracks.enumerated() where m[t.id] == nil { m[t.id] = k }
        rowsCache = (tab, tracks, m)
        return m
    }

    /// [perf100k] The Grouped strip's groups (biggest first) of the Songs list without its group filter, cached per
    /// library / tag / filter state; computed off the main thread on big libraries like the lists.
    @ObservationIgnored private var groupsCache: (String, [(group: TagGroup, count: Int)])?
    @ObservationIgnored private var groupsJob: (String, Task<Void, Never>)?
    func groupStrip(_ library: LibraryStore, _ store: TagStore, cat: Int) -> [(group: TagGroup, count: Int)] {
        _ = listToken
        var f = trackFilter; f.group = nil
        let key = "\(library.revision):\(store.revision):\(cat):\(f.hashValue)"
        if let c = groupsCache, c.0 == key { return c.1 }
        let lib = library.snapshot, tags = store.snapshot, base = f
        let work: @Sendable () -> [(group: TagGroup, count: Int)] = { tags.groups(tags.filter(lib.tracks, base), in: cat) }
        if library.tracks.count >= Self.backgroundRows {
            if groupsJob?.0 != key {
                groupsJob?.1.cancel()
                groupsJob = (key, Task { @MainActor [weak self] in
                    let g = await Task.detached(priority: .userInitiated) { work() }.value
                    guard let self, !Task.isCancelled, self.groupsJob?.0 == key else { return }
                    self.groupsCache = (key, g); self.groupsJob = nil; self.listToken &+= 1
                })
            }
            return groupsCache?.1 ?? []
        }
        let g = work()
        groupsCache = (key, g)
        return g
    }

    /// An artist's tracks, cached the same way.
    @ObservationIgnored private var artistCache: (String, Int, [String], [Track], String)?
    func tracks(of a: LibraryStore.Artist, _ library: LibraryStore) -> [Track] {
        let fk = "\(trackFilter.hashValue):\(tagKey(sorting: false))"
        if let c = artistCache, c.0 == a.id, c.1 == library.revision, c.2 == library.liked, c.4 == fk { return c.3 }
        let t = filtered(library.tracks(indices: a.tracks))
        artistCache = (a.id, library.revision, library.liked, t, fk)
        return t
    }

    // MARK: Search state
    var searchQuery = ""

    /// [perf100k] Search › names: artists and ranked songs for a query, cached per (query, library); on big
    /// libraries computed off the main thread (the last answer stays up until the new one lands, older queries are
    /// dropped).
    typealias NameHits = (artists: [LibraryStore.Artist], songs: [Int])
    @ObservationIgnored private var nameCache: (String, Int, NameHits)?
    @ObservationIgnored private var nameJob: (String, Task<Void, Never>)?
    func nameHits(_ query: String, _ library: LibraryStore, limit: Int = 500) -> NameHits {
        _ = listToken
        let key = "\(library.revision)\u{1}\(limit)\u{1}\(query)"
        if let c = nameCache, c.0 == key { return c.2 }
        let snap = library.snapshot
        let work: @Sendable () -> NameHits = { (snap.searchArtists(query, limit: 8), snap.songs(query, limit: limit)) }
        if library.tracks.count >= Self.backgroundRows {
            if nameJob?.0 != key {
                nameJob?.1.cancel()
                nameJob = (key, Task { @MainActor [weak self] in
                    let r = await Task.detached(priority: .userInitiated) { work() }.value
                    guard let self, !Task.isCancelled, self.nameJob?.0 == key else { return }
                    self.nameCache = (key, 0, r); self.nameJob = nil; self.listToken &+= 1
                })
            }
            return nameCache?.2 ?? ([], [])
        }
        let r = work()
        nameCache = (key, 0, r)
        return r
    }
    /// Ranked song matches, off the main thread (the sound search's "already shown by name" set).
    nonisolated static func songs(_ query: String, _ snap: LibraryStore.Snapshot, limit: Int = 500) async -> [Int] {
        await Task.detached(priority: .userInitiated) { snap.songs(query, limit: limit) }.value
    }
    var similarN: Int = UserDefaults.standard.object(forKey: "summit.simN") as? Int ?? 25 {
        didSet { UserDefaults.standard.set(similarN, forKey: "summit.simN") }
    }

    // MARK: neighbours cache (space:i:k)
    @ObservationIgnored private var neighbours: [String: [Int]] = [:]
    func neighbors(api: APIClient, of i: Int, k: Int, space: String) async throws -> [Int] {
        // [swlib] Rows move when the library reloads: answers are per load.
        let key = "\(TagsUI.shared.model?.library.revision ?? 0):\(space):\(i):\(k)"
        if let hit = neighbours[key] { return hit }
        let r = try await api.neighbors(of: i, k: k, space: space)
        neighbours[key] = r
        if neighbours.count > 200 { neighbours.removeAll() }
        return r
    }
    func clearNeighbours() { neighbours.removeAll() }

    // MARK: Discover state
    var discover: DiscoverReply?
    var discoverSpace: String?
    var discoverBusy = false
    var discoverError: String?

    // MARK: space & regions
    /// The map's current embedding space (`summit.space`, shared with the Map), falling back to the default.
    func space(_ library: LibraryStore) -> String {
        let s = UserDefaults.standard.string(forKey: "summit.space") ?? ""
        return library.spaces[s] != nil ? s : library.spaces[library.defaultSpace] != nil ? library.defaultSpace : (library.spaces.keys.sorted().first ?? "combined")
    }
    /// Region names (the same as the Map's: `ClusterNames`, named after genres), cached per library load, genre load
    /// and language.
    @ObservationIgnored private var namers: [String: (String, ClusterNames)] = [:]
    func regions(_ library: LibraryStore, space: String) -> ClusterNames {
        let key = "\(library.revision):\(TrackGenres.shared.revision):\(MapStr.region)"
        if let (k, n) = namers[space], k == key { return n }
        let n = ClusterNames.make(library, space: space, region: MapStr.region)
        namers[space] = (key, n)
        return n
    }
}

extension BrowseModel.SongSort {
    @MainActor var title: String {
        switch self {
        case .az: return Strings.libSortAZ
        case .added: return Strings.libSortAdded
        case .bpm: return Strings.libSortBPM
        case .grouped: return L("lib.sortGrouped", en: "Grouped")
        }
    }
}

/// [aklib] The Library's remembered state (tab, artist, sort, tag filter, group, Tags column) lives in FastPrefs: a
/// write to UserDefaults.standard re-evaluates every @AppStorage view in the window (each tab switch wrote one).
/// Reads fall back to the old standard key once (migration).
@MainActor enum LibPrefs {
    static func object(_ k: String) -> Any? { FastPrefs.store.object(forKey: k) ?? UserDefaults.standard.object(forKey: k) }
    static func string(_ k: String) -> String? { object(k) as? String }
    static func set(_ v: Any?, _ k: String) {
        if let v { FastPrefs.store.set(v, forKey: k) } else { FastPrefs.store.removeObject(forKey: k) }
        // Migrated: the old key goes (one standard write per key, ever), so a cleared value doesn't fall back to it.
        if UserDefaults.standard.object(forKey: k) != nil { UserDefaults.standard.removeObject(forKey: k) }
    }
}
