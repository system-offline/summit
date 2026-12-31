import Observation
import QuartzCore
import SummitKit
import SummitUI
import SwiftUI

/// Where the browser's tracks come from.
enum PerformBrowserSource: Hashable {
    case all, liked, playlist(Int), rekordbox(String)

    var key: String {
        switch self {
        case .all: return "all"
        case .liked: return "liked"
        case .playlist(let id): return "pl:\(id)"
        case .rekordbox(let k): return "rb:\(k)"
        }
    }
    init(key: String) {
        if key == "liked" { self = .liked }
        else if key.hasPrefix("pl:"), let id = Int(key.dropFirst(3)) { self = .playlist(id) }
        else if key.hasPrefix("rb:") { self = .rekordbox(String(key.dropFirst(3))) }
        else { self = .all }
    }
}

/// The browser's state: source, search, Matches, sort, selection; the visible rows are recomputed only when one of
/// their inputs changes (never per frame).
@MainActor @Observable
final class PerformBrowserState {
    var source: PerformBrowserSource = PerformBrowserSource(key: FastPrefs.read("perform.src") as String? ?? "all") {
        didSet { FastPrefs.store.set(source.key, forKey: "perform.src"); selection = [] }   // [aklower] FastPrefs
    }
    var query = ""
    var appliedQuery = ""
    var onlyMatches = FastPrefs.read("perform.matches") as Bool? ?? false {
        didSet { FastPrefs.store.set(onlyMatches, forKey: "perform.matches"); if onlyMatches { onlyShift = false; onlyNext = false } }
    }
    /// [shift-match] Only tracks that fit when played at the deck's tempo with keylock off (PerformShiftMatch.swift).
    var onlyShift = (FastPrefs.read("perform.shift") as Bool? ?? false)
        || (PerformShiftStore.demoRequested && ProcessInfo.processInfo.environment["SUMMIT_SHIFT_DEMO"] != "list") {
        didSet {
            if !PerformModel.isSnapshot { FastPrefs.store.set(onlyShift, forKey: "perform.shift") }
            if onlyShift { onlyMatches = false; onlyNext = false }
        }
    }
    /// [swperf] "Next": tracks that feel like the deck you're hearing, best first (PerformNext.swift).
    var onlyNext = FastPrefs.read("perform.next") as Bool? ?? false {
        didSet {
            if !PerformModel.isSnapshot { FastPrefs.store.set(onlyNext, forKey: "perform.next") }
            if onlyNext { onlyMatches = false; onlyShift = false }
        }
    }
    var sorts: [String: PerformBrowserSort] = {
        guard let d = FastPrefs.read("perform.sorts") as Data?,
              let s = try? JSONDecoder().decode([String: PerformBrowserSort].self, from: d) else { return [:] }
        return s
    }() {
        didSet { if let d = try? JSONEncoder().encode(sorts) { FastPrefs.store.set(d, forKey: "perform.sorts") } }
    }
    var selection: Set<String> = []
    /// [library] Only tracks paired with a loaded track (PairsUI.swift).
    var onlyPairs = FastPrefs.read("perform.pairs") as Bool? ?? false {
        didSet { if !PerformModel.isSnapshot { FastPrefs.store.set(onlyPairs, forKey: "perform.pairs") } }
    }
    /// [library] The partners of the loaded tracks and a key that changes with them.
    @ObservationIgnored var pairPartners: () -> (key: AnyHashable, ids: Set<String>) = {
        (AnyHashable([AnyHashable(PairsUI.shared.pairs?.revision ?? 0), AnyHashable(PerformModel.shared.trackIDs)]), PairsUI.shared.partnersOfLoaded())
    }
    /// [tagui] Tag / BPM filter (the header's Tags ▾), kept across launches.
    var tagFilter: TrackFilter = {
        guard let d = UserDefaults.standard.data(forKey: "perform.tagFilter"), let f = try? JSONDecoder().decode(TrackFilter.self, from: d) else { return TrackFilter() }
        return f
    }() {
        didSet { if !PerformModel.isSnapshot { UserDefaults.standard.set(try? JSONEncoder().encode(tagFilter), forKey: "perform.tagFilter") } }
    }
    @ObservationIgnored var seenPin = 0   // [shift-match]
    var renaming: Int?
    var flash: Int?

    @ObservationIgnored private var hay: [String] = []
    @ObservationIgnored private var hayRev = -1
    @ObservationIgnored private var hayGenres = -1
    @ObservationIgnored private var searchTimer: Timer?
    @ObservationIgnored private var typingSince: Double?
    /// [swlib] Where the selected ids are in the last computed rows, worked out with them off the main thread.
    @ObservationIgnored private(set) var selectionRows: PerformBrowserJob.SelectionRows?

    /// Playlists default to their own order; other sources to artist.
    var sort: PerformBrowserSort {
        get { sorts[sortKey] ?? (isPlaylist || onlyShift || onlyNext ? PerformBrowserSort(column: nil) : PerformBrowserSort(column: "artist")) }
        set { sorts[sortKey] = newValue }
    }
    /// [shift-match] Shift match has its own sort; "#" (no column) = best score first.
    private var sortKey: String { onlyNext ? "next" : onlyShift ? "shift" : isPlaylist ? "playlist" : source.key == "liked" ? "liked" : "all" }
    var isPlaylist: Bool { if case .playlist = source { return true }; if case .rekordbox = source { return true }; return false }

    func setQuery(_ q: String) {
        query = q
        // [aklower] A run-loop timer in the common modes (not a main-queue Task): it fires while a menu tracks or a
        // nested run loop spins too.
        searchTimer?.invalidate()
        // [swlib] 0.12 s after the last key, but never more than 0.25 s behind while the typing goes on (a fast typist
        // saw the old list until the first pause). A running pass is dropped when the next one starts (`rows`), not on the
        // next key: with 100,000 songs a pass outlasts the gap between two keys, and the list never moved while typing.
        let now = CACurrentMediaTime()
        let from = typingSince ?? now
        typingSince = from
        let wait = max(0, min(0.12, from + 0.25 - now))
        let t = Timer(timeInterval: wait, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated { self?.typingSince = nil; self?.appliedQuery = q }
        }
        RunLoop.main.add(t, forMode: .common)
        searchTimer = t
    }

    static func fold(_ s: String) -> String { s.folding(options: [.diacriticInsensitive, .caseInsensitive, .widthInsensitive], locale: nil) }

    /// The source's tracks in their own order.
    func sourceTracks(_ lib: LibraryStore, _ pl: PlaylistStore) -> [Track] {
        switch source {
        case .all: return lib.tracks
        case .liked: return lib.likedTracks
        case .playlist(let id): return lib.tracks(ids: pl.playlist(id)?.ids ?? [])
        case .rekordbox(let k): return lib.tracks(ids: pl.rbPlaylists.first { $0.key == k }?.ids ?? [])
        }
    }

    @ObservationIgnored private var memoKey: [AnyHashable] = []
    @ObservationIgnored private var memoRows: [Track] = []
    /// [perf100k] Libraries with at least this many tracks compute the browser's rows off the main thread: the last
    /// list stays up until the new one lands; a newer input cancels an older job (its result is dropped).
    static var backgroundRows = 8_000
    static let firstRowsSync = ProcessInfo.processInfo.environment["SUMMIT_PANE_ROWS_SYNC"] != nil
    /// The browser that appeared last (UI tests drive it).
    static weak var current: PerformBrowserState?
    /// Bumped when rows computed off the main thread land (the pane re-renders).
    private(set) var rowsToken = 0
    /// A row job is running (the pane doesn't call the stale / empty list "no tracks", nor reorders it).
    @ObservationIgnored private(set) var isComputing = false
    @ObservationIgnored private var job: ([AnyHashable], Task<Void, Never>)?
    /// [perf100k] Recent results shared by every browser (Perform's, the Lighting screen's, which is rebuilt on each
    /// visit): a browser that opens on the same inputs shows them at once.
    private static var recent: [([AnyHashable], [Track])] = []

    func rows(_ lib: LibraryStore, _ pl: PlaylistStore, genres: [String: String], match: PerformMatchRef?,
              shift: PerformShiftStore? = nil) -> [Track] {
        _ = rowsToken
        let shift = shift ?? .shared
        var srcVersion: AnyHashable = 0
        switch source {
        case .playlist(let id): srcVersion = AnyHashable(pl.playlist(id)?.ids ?? [])
        case .liked: srcVersion = AnyHashable(lib.liked)
        case .rekordbox(let k): srcVersion = AnyHashable(pl.rbPlaylists.first { $0.key == k }?.ids ?? [])
        case .all: break
        }
        // [aklower] The library itself is part of the key: `recent` is shared by every browser, and two libraries
        // (tests, a reloaded store) can be at the same revision; their rows were served for each other.
        let key: [AnyHashable] = [ObjectIdentifier(lib), source.key, srcVersion, appliedQuery, onlyMatches, sort.column ?? "", sort.ascending,
                                  lib.revision, genres.count, onlyMatches ? AnyHashable(match?.bpm) : 0,
                                  onlyMatches ? AnyHashable(match?.key) : 0,
                                  onlyShift, onlyShift ? shift.table.version : 0,   // [shift-match]
                                  onlyPairs, onlyPairs ? pairPartners().key : 0,   // [library]
                                  onlyNext, onlyNext ? Self.nextKey(match) : 0,   // [swperf]
                                  tagFilter, tagFilter.isActive || sort.column == "tags" || onlyNext ? (TagsUI.shared.store?.revision ?? 0) : 0]   // [tagui]
        if key == memoKey { return memoRows }
        let hit = Self.recent.first { $0.0 == key }
        // [swlib] A long list with a selection: finding the selected rows in it takes a pass off the main thread too.
        if let hit, selection.isEmpty || hit.1.count < 2_000 || !Prewarm.enabled {
            job?.1.cancel(); job = nil; isComputing = false; selectionRows = nil
            memoKey = key; memoRows = hit.1
            return hit.1
        }
        var j = makeJob(lib, pl, genres: genres, match: match, shift: shift)
        // [swlib] More text on the same list only narrows it: filter the rows already there, in their order, instead of
        // sorting / ranking the whole library again for every few letters.
        if let hit { j.base = hit.1; j.query = "" }
        else if key.count == memoKey.count, let old = memoKey[3].base as? String, Self.fold(appliedQuery).hasPrefix(Self.fold(old)),
                key.indices.allSatisfy({ $0 == 3 || key[$0] == memoKey[$0] }) { j.base = memoRows }
        // [trims2] A browser's first rows in the app (Perform's pane at launch: sorting the whole library was most of
        // an 11 ms first refresh on main) are computed off the main thread at any size; the table fills when they
        // land a few ms later. UI QA (Prewarm off) keeps the synchronous first list its tests read at once.
        // SUMMIT_PANE_ROWS_SYNC=1: the old synchronous first list (rollback / before-numbers).
        // [warmups] In the app (Prewarm on) every recompute goes off main, not only the first: at launch the genres
        // landing re-sorted the 4k-track library on main (8.1 ms, about 2 µs a track); the last list stays up until
        // the new one lands (the 100k path). UI QA keeps the synchronous lists its tests read at once.
        let offMain = Prewarm.enabled && !lib.tracks.isEmpty && !Self.firstRowsSync
        if lib.tracks.count >= Self.backgroundRows || offMain {
            if job?.0 != key {
                job?.1.cancel()
                isComputing = true
                // The result lands through the main run loop (every common mode), not the main queue: it shows
                // during menu tracking / a nested run loop too. A newer key drops it.
                let text = j.query.isEmpty ? nil : PerformHay.text(lib, genres)
                let task = Task.detached(priority: .userInitiated) { [weak self, j] in
                    var j = j
                    if let text { j.hay = (await text.value, j.lib.revision, j.genres.count) }
                    guard !Task.isCancelled else { return }
                    let r = j.run()
                    guard !Task.isCancelled, let r else { return }
                    onMainLoop {
                        guard let self, self.job?.0 == key else { return }
                        self.install(key, r)
                        self.job = nil; self.isComputing = false
                        self.rowsToken &+= 1
                    }
                }
                job = (key, task)
            }
            return memoRows
        }
        let r = j.run()!
        install(key, r)
        return r.rows
    }

    /// [perf100k] The rows' ids (the controller's browse / LOAD asks per encoder tick), cached per row list.
    @ObservationIgnored private var idsCache: ([Track], [String])?
    func rowIDs(_ rows: [Track]) -> [String] {
        if let c = idsCache, c.0.withUnsafeBufferPointer({ a in rows.withUnsafeBufferPointer { a.baseAddress == $0.baseAddress && a.count == $0.count } }) { return c.1 }
        let ids = rows.map(\.id)
        idsCache = (rows, ids)
        return ids
    }

    private func install(_ key: [AnyHashable], _ r: PerformBrowserJob.Result) {
        memoKey = key
        memoRows = r.rows
        selectionRows = r.selection
        if let h = r.hay { hay = h.hay; hayRev = h.rev; hayGenres = h.genres }
        Self.recent.removeAll { $0.0 == key }
        Self.recent.insert((key, r.rows), at: 0)
        if Self.recent.count > 6 { Self.recent.removeLast() }
    }

    /// [swperf] What Next ranks against (the deck you're hearing), and a key that changes with it.
    static func nextQuery(_ match: PerformMatchRef?) -> PerformNextQuery? {
        let m = PerformModel.shared
        guard let d = m.reference, let id = m.trackIDs[d] else { return nil }
        let decks = Set(m.trackIDs.compactMap { $0 })
        return PerformNextQuery(refID: id, refTitle: m.library?.track(id: id)?.title ?? "", match: match, tags: TagsUI.shared.store?.snapshot,
                                partners: PairsUI.shared.pairs?.partners(of: id) ?? [], skip: decks.union(PerformPlayed.shared.at.keys))
    }
    private static func nextKey(_ match: PerformMatchRef?) -> AnyHashable {
        let m = PerformModel.shared
        return AnyHashable([AnyHashable(m.reference.flatMap { m.trackIDs[$0] }), AnyHashable(m.trackIDs), AnyHashable(match?.bpm), AnyHashable(match?.key),
                            AnyHashable(PairsUI.shared.pairs?.revision ?? 0), AnyHashable(PerformPlayed.shared.revision)])
    }

    /// Everything a row computation reads, as values (copy-on-write: O(1) to take).
    private func makeJob(_ lib: LibraryStore, _ pl: PlaylistStore, genres: [String: String], match: PerformMatchRef?,
                         shift: PerformShiftStore) -> PerformBrowserJob {
        var ids: [String]? = nil
        switch source {
        case .all: break
        case .liked: ids = lib.liked
        case .playlist(let id): ids = pl.playlist(id)?.ids ?? []
        case .rekordbox(let k): ids = pl.rbPlaylists.first { $0.key == k }?.ids ?? []
        }
        let tagsNeeded = tagFilter.isActive || sort.column == "tags"
        return PerformBrowserJob(lib: lib.snapshot, ids: ids, query: appliedQuery, genres: genres,
                                 hay: (hay, hayRev, hayGenres),
                                 match: onlyMatches ? match : nil, tagFilter: tagFilter,
                                 tags: tagsNeeded ? TagsUI.shared.store?.snapshot : nil,
                                 partners: onlyPairs ? pairPartners().ids : nil,
                                 shiftRank: onlyShift ? shift.rank : nil, next: onlyNext, nextQuery: onlyNext ? Self.nextQuery(match) : nil, sort: sort, selection: selection)
    }
}

/// [swlib] The text the search looks in (title, artist, album, genre; folded), one per library revision and shared by
/// every browser. Built off the main thread in a task of its own: typing on cancels a pass, never this.
@MainActor enum PerformHay {
    private static var now: (key: [AnyHashable], text: Task<[String], Never>)?
    static func text(_ lib: LibraryStore, _ genres: [String: String]) -> Task<[String], Never> {
        let key: [AnyHashable] = [ObjectIdentifier(lib), lib.revision, genres.count]
        if let n = now, n.key == key { return n.text }
        let tracks = lib.snapshot.tracks
        let t = Task.detached(priority: .userInitiated) {
            tracks.map { PerformBrowserJob.fold("\($0.title) \($0.artist) \($0.album) \(genres[$0.id] ?? "")") }
        }
        // The old text is let go off the main thread: freeing 100,000 strings there took 2-10 ms in the first search after
        // the library changed.
        if let old = now { now = nil; Task.detached(priority: .utility) { try? await Task.sleep(for: .seconds(1)); withExtendedLifetime(old.text) {} } }
        now = (key, t)
        return t
    }
}

/// [perf100k] One browser row computation over value snapshots (runs on or off the main thread). Same filters and
/// order as before; the sort keys are computed once per row (Camelot parsed once, strings bridged once), not in
/// every comparison.
struct PerformBrowserJob: Sendable {
    let lib: LibraryStore.Snapshot
    /// The source's ids in order (nil = every track).
    let ids: [String]?
    var query: String
    let genres: [String: String]
    var hay: (hay: [String], rev: Int, genres: Int)
    let match: PerformMatchRef?
    let tagFilter: TrackFilter
    let tags: TagSnapshot?
    let partners: Set<String>?
    let shiftRank: [String: Int]?
    var next = false
    var nextQuery: PerformNextQuery?
    let sort: PerformBrowserSort
    /// [swlib] Rows already filtered and in order for a shorter text: only the words are left to check.
    var base: [Track]?
    var selection: Set<String> = []

    struct SelectionRows: Sendable { var ids: Set<String>; var rows: [Int] }
    struct Result: Sendable { var rows: [Track]; var hay: (hay: [String], rev: Int, genres: Int)?; var selection: SelectionRows? }

    /// `rows` with where the selected ones are.
    private func result(_ ts: [Track], _ h: (hay: [String], rev: Int, genres: Int)?) -> Result {
        var r = Result(rows: ts, hay: h)
        if !selection.isEmpty { r.selection = SelectionRows(ids: selection, rows: ts.indices.filter { selection.contains(ts[$0].id) }) }
        return r
    }

    static func fold(_ s: String) -> String { s.folding(options: [.diacriticInsensitive, .caseInsensitive, .widthInsensitive], locale: nil) }

    /// nil when cancelled.
    func run() -> Result? {
        var ts = base ?? ids.map { $0.compactMap { lib.index(of: $0).map { lib.tracks[$0] } } } ?? lib.tracks
        var newHay: (hay: [String], rev: Int, genres: Int)? = nil
        let words = Self.fold(query).split(separator: " ").map(String.init)
        if !words.isEmpty {
            var h = hay.hay
            if hay.rev != lib.revision || hay.genres != genres.count {
                h = lib.tracks.map { t in Self.fold("\(t.title) \(t.artist) \(t.album) \(genres[t.id] ?? "")") }
                newHay = (h, lib.revision, genres.count)
            }
            if Task.isCancelled { return nil }
            var kept: [Track] = []
            for (k, t) in ts.enumerated() {
                if k & 1023 == 0, Task.isCancelled { return nil }
                if t.index < h.count, words.allSatisfy({ h[t.index].contains($0) }) { kept.append(t) }
            }
            // Every row still matches: the same array, or the table compares 100,000 songs one by one on the main thread.
            if kept.count != ts.count { ts = kept }
        }
        if base != nil { return Task.isCancelled ? nil : result(ts, newHay) }
        if let m = match {
            ts = ts.filter { performBPMMatches($0.bpm.map(Double.init), m.bpm) && PerformCamelot.compatible($0.key, m.key) }
        }
        if tagFilter.isActive, let tags {   // [tagui]
            ts = tags.filter(ts, tagFilter)
        }
        if let partners {   // [library]
            ts = ts.filter { partners.contains($0.id) }
        }
        if let rank = shiftRank {   // [shift-match]
            ts = ts.filter { rank[$0.id] != nil }
            if sort.column == nil {
                let r = ts.map { rank[$0.id]! }
                ts = Array(ts.indices).sorted { r[$0] < r[$1] }.map { ts[$0] }
            }
        }
        if next { ts = nextQuery.map { PerformNextRank.rank(ts, $0) } ?? [] }   // [swperf] best first
        if Task.isCancelled { return nil }
        if let c = sort.column {
            ts = Self.sorted(ts, by: c, genres: genres, tags: tags)
            if !sort.ascending { ts.reverse() }
        } else if !sort.ascending {
            ts.reverse()
        }
        return result(ts, newHay)
    }

    /// Decorate-sort-undecorate with the browser's comparators.
    static func sorted(_ ts: [Track], by c: String, genres: [String: String], tags: TagSnapshot?) -> [Track] {
        var order = Array(ts.indices)
        func strings(_ f: (Track) -> String) -> [NSString] { ts.map { f($0) as NSString } }
        func std(_ a: NSString, _ b: NSString) -> ComparisonResult { a.localizedStandardCompare(b as String) }
        let index = ts.map(\.index)
        switch c {
        case "title":
            let t = strings(\.title)
            order.sort { std(t[$0], t[$1]) == .orderedAscending }
        case "artist":
            let a = strings(\.artist), t = strings(\.title)
            order.sort {
                let r = std(a[$0], a[$1])
                return r == .orderedSame ? std(t[$0], t[$1]) == .orderedAscending : r == .orderedAscending
            }
        case "bpm":
            let k = ts.map { $0.bpm ?? 0 }
            order.sort { (k[$0], index[$0]) < (k[$1], index[$1]) }
        case "key":
            let k = ts.map { PerformCamelot.sortKey($0.key) }
            order.sort { (k[$0], index[$0]) < (k[$1], index[$1]) }
        case "genre":
            let g = strings { genres[$0.id] ?? "~" }
            order.sort { std(g[$0], g[$1]) == .orderedAscending }
        case "time":
            let k = ts.map(\.dur)
            order.sort { (k[$0], index[$0]) < (k[$1], index[$1]) }
        case "tags":   // [tagui] by the first tag's name, untagged last
            let k: [NSString] = ts.map { (tags?.firstDisplayName($0.id) ?? "~") as NSString }
            order.sort {
                let r = std(k[$0], k[$1])
                return r == .orderedSame ? index[$0] < index[$1] : r == .orderedAscending
            }
        default:
            order.sort { index[$0] < index[$1] }
        }
        return order.map { ts[$0] }
    }
}

/// The browser pane: header (source, search, Matches, reference line), the list, a footer.
struct PerformBrowserPane: View {
    let model: PerformModel
    @Bindable var state: PerformBrowserState
    /// Double-click also starts playback when no deck is playing (the Lighting screen; Perform only cues).
    var playOnActivate = false
    /// [fixperf] false in the Lighting panel: its own source menu above names the list.
    var showTitle = true
    @Environment(LibraryStore.self) private var library
    @Environment(PlaylistStore.self) private var playlists
    @Environment(AppModel.self) private var app
    @Environment(\.screenActive) private var screenActive
    @FocusState private var searchFocus: Bool
    @State private var hookToken = HookToken()
    private final class HookToken { var active = true }

    private var match: PerformMatchRef? {
        model.matchReference.map { PerformMatchRef(bpm: $0.bpm.map { ($0 * 2).rounded() / 2 }, key: $0.key) }
    }
    private var shift: PerformShiftStore { .shared }   // [shift-match]
    private var editablePlaylist: Playlist? {
        if case .playlist(let id) = state.source, let p = playlists.playlist(id), !p.isRekordboxMirror, !p.isSmart { return p }   // [library] smart: rules decide
        return nil
    }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let _ = { if PerfDebug.on { Self._printChanges() } }()
        let rows = state.rows(library, playlists, genres: model.genres, match: match)
        let editable = editablePlaylist
        let canReorder = editable != nil && !state.isComputing && state.sort.column == nil && state.sort.ascending && state.appliedQuery.isEmpty && !state.onlyMatches
            && !state.onlyShift
        let shiftRef = shift.reference(model, library)   // [shift-match]
        VStack(spacing: 0) {
            header(shiftRef)
            PerformShiftBar(model: model, state: state, offered: false)   // [shift-match] pinned track
            if state.tagFilter.isActive {   // [tagui] active tag / BPM filters
                Hairline(color: Tokens.lineSoft)
                TrackFilterChips(filter: $state.tagFilter)
            }
            Hairline()
            ZStack {
                PerformBrowserTable(rows: rows, showIndex: state.isPlaylist || state.onlyShift, reorderable: canReorder, acceptsDrops: editable != nil,
                             selection: $state.selection, sort: $state.sort, match: match, onDeck: model.trackIDs,
                             genres: model.genres,
                             onActivate: { model.loadToFreeDeck($0.id, play: playOnActivate) },
                             onLoad: { t, d in model.load(t.id, deck: d) },
                             onReorder: { from, to in
                                 guard let p = editable else { return }
                                 // Rows are the playlist in order here (reorder only when unsorted / unfiltered), without its missing songs.
                                 playlists.setTracks(p.id, PlaylistLogic.reorder(p.ids, visible: { library.index(of: $0) != nil }, positions: from, to: to), action: "Reorder Playlist")
                             },
                             onDropIDs: { ids, row in
                                 guard let p = editable else { return }
                                 let at = row < rows.count ? (p.ids.firstIndex(of: rows[row].id) ?? p.ids.count) : p.ids.count
                                 playlists.add(ids, to: p.id, at: at)
                             },
                             onDelete: { ids in
                                 if let p = editable { playlists.remove(trackIDs: ids, from: p.id) }
                             },
                             menu: { ids in menuItems(ids, editable: editable) }, decks: model.deckCount,
                             shift: shift.table, shiftColumn: state.onlyShift,
                             pairsRev: app.pairs.revision,   // [library]
                             showTags: BrowseModel.shared.showTags)   // [tagui]
                if rows.isEmpty && !state.isComputing { emptyState(editable: editable) }
            }
            .uiAnchor("br.table")
            PerformShiftBar(model: model, state: state, pin: false)   // "Match tempo, keylock off": under the list, no row moves
            Hairline()
            footer(rows.count, editable: editable, canReorder: canReorder)
        }
        .onAppear {
            hookToken.active = screenActive
            let id = ObjectIdentifier(hookToken)
            let hasValidSel = !state.selection.isEmpty && ownRows().contains(where: state.selection.contains)
            installHook(claim: hookToken.active && (hasValidSel || !model.hasVisibleBrowserSelection(excluding: id)))
        }   // [xdjaz]
        .onChange(of: screenActive) { _, on in
            hookToken.active = on
            if on {
                let id = ObjectIdentifier(hookToken)
                let hasValidSel = !state.selection.isEmpty && ownRows().contains(where: state.selection.contains)
                installHook(claim: hasValidSel || !model.hasVisibleBrowserSelection(excluding: id))
            }
        }
        .onChange(of: state.selection) { _, sel in
            if hookToken.active && !sel.isEmpty && ownRows().contains(where: sel.contains) {
                installHook(claim: true)
            }
        }
        .onDisappear {
            hookToken.active = false
            model.unregisterBrowserHook(id: ObjectIdentifier(hookToken))
        }
        // [shift-match] Recompute shift matches when the reference, the options or the library change.
        .task(id: shiftRef.map { shift.query(for: $0, revision: library.revision) }) {
            try? await Task.sleep(for: .milliseconds(60))
            guard !Task.isCancelled else { return }
            await shift.refresh(shiftRef, revision: library.revision, core: app.core.core)
        }
        .onChange(of: shift.pinRequest, initial: true) {   // "Find Shift Matches" (track menu) turns Shift match on
            if shift.pinRequest != state.seenPin { state.seenPin = shift.pinRequest; state.onlyShift = true }
        }
    }

    // MARK: header

    private var sourceName: String {
        switch state.source {
        case .all: return PerfS.allTracks
        case .liked: return PerfS.liked
        case .playlist(let id): return playlists.playlist(id)?.name ?? PerfS.allTracks
        case .rekordbox(let k): return playlists.rbPlaylists.first { $0.key == k }?.name ?? "rekordbox"
        }
    }

    /// [fixperf] The header never truncates its own labels: it picks the widest layout that fits, dropping in order
    /// the legend, then the buttons' words (icons with tooltips), then the long search prompt, then going to two rows
    /// (search above the buttons: the Lighting panel at its narrowest).
    /// [fixedlayout] CachedFit, not ViewThatFits: the layouts are measured once per `headerKey` (what their widths depend
    /// on: title, legend text, filter state; never tempo / key / BPM), then picked from the width. During knob and
    /// tempo sweeps the header keeps one structure, so Matches / Shift match keep their identity (ViewThatFits rebuilt
    /// every candidate's PerformShiftControls on each step).
    private func header(_ shiftRef: PerformShiftRef?) -> some View {
        CachedFit(key: headerKey, count: 6) { i in
            switch i {
            case 0: headerRow(shiftRef, labels: true, legend: true, shortPrompt: false)
            case 1: headerRow(shiftRef, labels: true, legend: false, shortPrompt: false)
            case 2: headerRow(shiftRef, labels: false, legend: false, shortPrompt: false)
            case 3: headerRow(shiftRef, labels: false, legend: false, shortPrompt: true)
            case 4: headerTwoRows(shiftRef, shortPrompt: false)
            default: headerTwoRows(shiftRef, shortPrompt: true)
            }
        }
        .padding(.horizontal, Tokens.s3)
        .frame(maxWidth: .infinity, minHeight: 38, alignment: .leading)
        .uiAnchor("br.header")
    }

    /// Everything the header layouts' ideal widths depend on.
    private var headerKey: String {
        let legend = state.onlyShift ? shift.ref.map(PerfShiftS.legend) ?? "" : model.matchReference.map { PerfS.greenFits($0.deck) } ?? ""
        return "brheader|\(showTitle)|\(showTitle ? sourceName : "")|\(legend)|\(state.tagFilter.count)"
    }

    private func headerRow(_ shiftRef: PerformShiftRef?, labels: Bool, legend: Bool, shortPrompt: Bool) -> some View {
        HStack(spacing: labels ? Tokens.s3 : Tokens.s2) {
            if showTitle { titleLabel }
            searchField(short: shortPrompt).layoutPriority(1)
            headerButtons(shiftRef, labels: labels)
            if legend { legendLabel }
            Spacer(minLength: 0)
        }
    }

    private func headerTwoRows(_ shiftRef: PerformShiftRef?, shortPrompt: Bool) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: Tokens.s2) {
                if showTitle { titleLabel }
                searchField(short: shortPrompt).layoutPriority(1)
                Spacer(minLength: 0)
            }
            HStack(spacing: Tokens.s2) {
                headerButtons(shiftRef, labels: false)
                Spacer(minLength: 0)
            }
        }
        .padding(.vertical, 6)
    }

    private var titleLabel: some View {
        Text(sourceName).font(Typo.body(13, .semibold)).foregroundStyle(Tokens.hi).lineLimit(1)
            .uiFitAnchor("br.title")
            .frame(maxWidth: 220, alignment: .leading)
            .layoutPriority(2)
    }

    /// Never narrower than its placeholder: a hidden copy of the prompt (plus the field's magnifier and padding)
    /// sizes it; it grows to 300 pt when there's room.
    private func searchField(short: Bool) -> some View {
        let prompt = short ? PerfS.searchShort : PerfS.searchPrompt
        return Text(prompt).font(Typo.body(12.5)).lineLimit(1).fixedSize().hidden()
            .uiIdeal("br.search.prompt")
            .padding(.leading, 30).padding(.trailing, 12)
            .frame(maxWidth: 300, alignment: .leading)
            .overlay {
                FlatSearchField(prompt, text: Binding(get: { state.query }, set: { state.setQuery($0) }), focus: $searchFocus)
                    .onExitCommand { state.setQuery("") }
            }
            .uiAnchor("br.search")
    }

    /// Matches / Shift match / Pairs / Pair: with their words, or icons only (`labels: false`; tooltips say what).
    @ViewBuilder private func headerButtons(_ shiftRef: PerformShiftRef?, labels: Bool) -> some View {
        let compact = !labels
        PerformDeckButton(title: compact ? "" : PerfS.matchesTitle, icon: "checkmark.seal", lit: state.onlyMatches, color: Tokens.green,
                   reason: match == nil ? PerfS.matchesNoDeck : nil, help: PerfS.matchesHelp, height: 24,
                   onRefuse: { model.refuse(nil, $0) }) { state.onlyMatches.toggle() }
            .fixedSize()
            .uiAnchor("br.matches")
        PerformShiftControls(model: model, state: state, reference: shiftRef, compact: compact)   // [shift-match]
            .fixedSize()
            .uiAnchor("br.shift")
        PerformPairsFilter(model: model, state: state, compact: compact)   // [library]
            .fixedSize()
            .uiAnchor("br.pairs")
        if showTitle {   // [tagui] tag + BPM filter (not in the narrow Lighting browser: active filters still show as chips)
            TrackFilterButton(filter: $state.tagFilter, compact: compact, referenceBPM: model.matchReference?.bpm)
                .fixedSize()
                .uiAnchor("perf.tagFilter")
        }
        PerformPairButton(model: model, compact: compact)
            .fixedSize()
            .uiAnchor("br.pair")
    }

    /// "Green = fits deck A" / the Shift match legend; shown only where it fits whole (the rows' colours and the
    /// buttons' tooltips say the same).
    @ViewBuilder private var legendLabel: some View {
        if state.onlyShift, let r = shift.ref {
            Text(PerfShiftS.legend(r)).foregroundStyle(PerformShiftColor.color)
                .font(Typo.body(11)).lineLimit(1).fixedSize()
                .uiFitAnchor("br.legend")
                .help(PerfShiftS.legendHelp(r))
        } else if let m = model.matchReference {
            Text(PerfS.greenFits(m.deck)).foregroundStyle(Tokens.green)
                .font(Typo.body(11)).lineLimit(1).fixedSize()
                .uiFitAnchor("br.legend")
                .help(PerfS.greenFits(m.deck) + " " + PerfS.refDetail(m.bpm, m.key) + ". " + PerfS.matchRowHelp)
        }
    }

    private func footer(_ n: Int, editable: Playlist?, canReorder: Bool) -> some View {
        HStack(spacing: Tokens.s3) {
            if state.selection.count >= 2 {
                Text(PerfS.nSelected(state.selection.count)).foregroundStyle(Tokens.tube)
                FlatButton(PerfS.newFromThese, icon: "plus", compact: true) { newPlaylist(Array(orderedSelection())) }
                FlatButton(L("tag.selTag", en: "Tag…"), icon: "tag", compact: true) { TagsUI.shared.openPalette(orderedSelection()) }   // [tagui]
                    .tip(L("tag.selTagTip", en: "Add or remove tags on these tracks"), key: "⌘T")
                FlatButton(PerfS.clear, kind: .ghost, compact: true) { state.selection = [] }
            } else {
                Text(PerfS.nTracks(n)).foregroundStyle(Tokens.muted)
                if editable != nil {
                    Text(canReorder ? PerfS.dragReorder : PerfS.sortToReorder).foregroundStyle(Tokens.faint)
                } else if state.isPlaylist {
                    Text(PerfS.readOnly).foregroundStyle(Tokens.faint)
                }
            }
            Spacer(minLength: 0)
            // [uilint] A shorter hint, or none, where the full one would end in "…" (the Lighting browser is narrow).
            ViewThatFits(in: .horizontal) {
                Text(PerfS.footerHint).lineLimit(1)
                Text(PerfS.footerHintShort).lineLimit(1)
                Color.clear.frame(width: 0, height: 0)
            }
            .foregroundStyle(Tokens.faint)
        }
        .font(Typo.body(11))
        .padding(.horizontal, Tokens.s3)
        .frame(height: 26)
    }

    private func ownRows() -> [String] {
        let m = model.matchReference.map { PerformMatchRef(bpm: $0.bpm.map { ($0 * 2).rounded() / 2 }, key: $0.key) }
        return state.rowIDs(state.rows(library, playlists, genres: model.genres, match: m))
    }

    /// [xdjaz] Lets the controller's LOAD / TRACK SEARCH / browse use this list.
    private func installHook(claim: Bool = true) {
        if claim && PerformBrowserState.current == nil {
            PerformBrowserState.current = state   // [perf100k] tests reach the browser on screen
        }
        let hookToken = self.hookToken
        let hook = PerformBrowserHook(
            id: ObjectIdentifier(hookToken),
            isVisible: { [hookToken] in hookToken.active },
            rows: { [state, library, playlists, model] in
                let m = model.matchReference.map { PerformMatchRef(bpm: $0.bpm.map { ($0 * 2).rounded() / 2 }, key: $0.key) }
                return state.rowIDs(state.rows(library, playlists, genres: model.genres, match: m))
            },
            selection: { [state] in state.selection },
            select: { [state] id in state.selection = [id] },
            row: { nil },
            selectRow: { [state, library, playlists, model] row in
                let m = model.matchReference.map { PerformMatchRef(bpm: $0.bpm.map { ($0 * 2).rounded() / 2 }, key: $0.key) }
                let rows = state.rowIDs(state.rows(library, playlists, genres: model.genres, match: m))
                if rows.indices.contains(row) { state.selection = [rows[row]] }
            },
            back: { [state] in
                guard !state.query.isEmpty else { return false }
                state.setQuery("")
                return true
            })
        model.registerBrowserHook(hook, claim: claim)
    }

    private func orderedSelection() -> [String] {
        let rows = state.rows(library, playlists, genres: model.genres, match: match)
        return rows.map(\.id).filter { state.selection.contains($0) }
    }

    @ViewBuilder private func emptyState(editable: Playlist?) -> some View {
        if !state.appliedQuery.isEmpty {
            EmptyState(PerfS.noMatchTitle, symbol: "magnifyingglass", message: PerfS.noMatch(state.appliedQuery, sourceName),
                       actionTitle: state.source == .all ? nil : PerfS.searchAll) {
                state.source = .all
            }
        } else if state.tagFilter.isActive {   // [tagui]
            EmptyState(L("tf.noMatchTitle", en: "No tracks with these tags"), symbol: "line.3.horizontal.decrease",
                       message: L("tf.noMatchMsg", en: "Nothing in this list matches the tag / BPM filter."),
                       actionTitle: TagFilterS.clear) { state.tagFilter = TrackFilter(mode: state.tagFilter.mode) }
        } else if state.onlyPairs {   // [library]
            EmptyState(PairS.noPairsTitle, symbol: "link", message: model.trackIDs.contains { $0 != nil } ? PairS.noPairsLoaded : PairS.filterNoDeck,
                       actionTitle: PairS.filterOff) { state.onlyPairs = false }
        } else if state.onlyShift {   // [shift-match]
            EmptyState(PerfShiftS.noFitsTitle, symbol: "arrow.up.and.down.text.horizontal", message: shift.ref == nil ? PerfShiftS.noDeck : PerfShiftS.noFits,
                       actionTitle: PerfShiftS.off) { state.onlyShift = false }
        } else if state.onlyMatches {
            EmptyState(PerfS.noFitsTitle, symbol: "checkmark.seal", message: PerfS.noFits, actionTitle: PerfS.matchesOff) { state.onlyMatches = false }
        } else if editable != nil {
            EmptyState(PerfS.emptyPlaylistTitle, symbol: "music.note.list", message: PerfS.emptyPlaylist)
        } else if state.source == .liked {
            EmptyState(PerfS.noLikedTitle, symbol: "heart", message: PerfS.noLiked)
        } else {
            EmptyState(PerfS.nothingHere, symbol: "tray")
        }
    }

    // MARK: menu

    private func menuItems(_ ids: [String], editable: Playlist?) -> [TrackMenuItem] {
        var extra: [TrackMenuItem] = []
        if let first = ids.first {
            for d in 0..<model.deckCount {
                extra.append(.action(PerfS.loadOn(d), symbol: "\(performDeckLetter(d).lowercased()).square") { model.load(first, deck: d) })
            }
            extra.append(.action(PerfS.newFromSelection(ids.count), symbol: "plus.rectangle.on.rectangle") { newPlaylist(ids) })
        }
        if let p = editable {
            extra.append(.action(PerfS.removeFrom(p.name), symbol: "minus.circle", key: "⌫") {
                playlists.remove(trackIDs: Set(ids), from: p.id)
            })
        }
        return app.trackMenu(ids, extra: extra)
    }

    private func newPlaylist(_ ids: [String]) {
        Task { await PerformSidebar.createPlaylist(ids: ids, playlists: playlists, state: state, toasts: app.toasts) }
    }
}
