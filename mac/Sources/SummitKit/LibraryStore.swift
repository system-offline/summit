import Foundation
import Observation

/// The whole library in memory: tracks (4,000+), map spaces, clusters, likes, artists and albums, with fast search.
/// Track `index` = position in `tracks` (what search / neighbors / discover return).
@MainActor @Observable
public final class LibraryStore {
    /// A person (credits split on ft. / feat. / featuring / vs / x / with / , / & / and), as in the web and phone.
    public struct Artist: Identifiable, Hashable, Sendable {
        public var name: String
        /// Folded (accent/case-insensitive) name: the id.
        public var norm: String
        /// "A"…"Z" or "#" ("The " ignored).
        public var letter: String
        /// Track indices, by album then title.
        public var tracks: [Int]
        public var id: String { norm }
    }
    public struct Album: Identifiable, Hashable, Sendable {
        public var name: String
        public var artist: String
        public var tracks: [Int]
        public var id: String { artist + "\u{1}" + name }
    }

    public private(set) var state: LoadState = .idle
    public private(set) var tracks: [Track] = []
    public private(set) var spaces: [String: Space] = [:]
    public private(set) var clusters: [String: [Cluster]] = [:]
    public private(set) var families: [String: [Cluster]] = [:]
    public private(set) var spaceList: [SpaceInfo] = []
    public private(set) var defaultSpace = "combined"
    public private(set) var rekordbox: RekordboxStatus?
    /// Liked track ids, newest first.
    public private(set) var liked: [String] = []
    public private(set) var artists: [Artist] = []
    public private(set) var albums: [Album] = []
    /// Track indices sorted by title ("The " ignored), by date added (newest first), by BPM (missing last).
    public private(set) var byTitle: [Int] = []
    public private(set) var byAdded: [Int] = []
    public private(set) var byBPM: [Int] = []
    /// Seconds the last full load took (network + decode + index).
    public private(set) var lastLoadSeconds: Double = 0
    /// Bumps on every reload; views can key caches on it.
    public private(set) var revision = 0

    @ObservationIgnored private var byID: [String: Int] = [:]
    /// Folded "title artist album key bpm" per track as UTF-8 bytes: memmem is ~9× faster than String.contains.
    @ObservationIgnored private var haystack: [[UInt8]] = []
    @ObservationIgnored private var titleN: [String] = []
    @ObservationIgnored private var artistN: [String] = []
    @ObservationIgnored private var artistByNorm: [String: Int] = [:]
    @ObservationIgnored let api: APIClient
    @ObservationIgnored let toasts: ToastCenter?
    @ObservationIgnored public var undoManager: UndoManager?
    /// Called with each fresh payload (PlaylistStore listens to fill itself).
    @ObservationIgnored public var onPayload: [@MainActor (LibraryPayload) -> Void] = []

    public init(api: APIClient, toasts: ToastCenter? = nil) {
        self.api = api
        self.toasts = toasts
    }

    // MARK: loading

    /// Fetch `/api/library` (decoded off the main actor) and rebuild indexes off-main.
    public func load() async {
        if state != .loaded { state = .loading }
        let t0 = Date()
        do {
            let payload = try await api.library()
            let idx = await Task.detached(priority: .userInitiated) { Self.buildIndex(payload.tracks) }.value
            apply(payload, idx)
            lastLoadSeconds = Date().timeIntervalSince(t0)
        } catch {
            if state != .loaded { state = .failed(error.summitMessage) } else { toasts?.error(error, prefix: T("lib.reloadFailed", "Reload failed", "再読み込みできませんでした")) }
        }
    }

    /// Install a payload directly (tests, previews, snapshot fixtures).
    public func apply(_ payload: LibraryPayload) { apply(payload, Self.buildIndex(payload.tracks)) }

    struct Index: Sendable {
        var byID: [String: Int]
        var haystack: [[UInt8]]
        var titleN: [String]
        var artistN: [String]
        var artists: [Artist]
        var artistByNorm: [String: Int]
        var albums: [Album]
        var byTitle: [Int]
        var byAdded: [Int]
        var byBPM: [Int]
    }

    nonisolated static func fold(_ s: String) -> String {
        s.folding(options: [.caseInsensitive, .diacriticInsensitive, .widthInsensitive], locale: nil)
    }

    nonisolated static func sortKey(_ s: String) -> String {
        let f = fold(s).trimmingCharacters(in: .whitespaces)
        return f.hasPrefix("the ") ? String(f.dropFirst(4)) : f
    }

    nonisolated public static func letter(of s: String) -> String {
        guard let c = sortKey(s).uppercased().first, c >= "A", c <= "Z" else { return "#" }
        return String(c)
    }

    /// Same pattern as the web (core.js SPLIT, case-insensitive).
    nonisolated static let splitRegex = try! NSRegularExpression(
        pattern: #"\s+(?:ft\.?|feat\.?|featuring|vs\.?|x|with)\s+|\s*[,&]\s*|\s+and\s+(?=[A-Z])"#, options: [.caseInsensitive])

    /// "A ft. B & C" → ["A", "B", "C"].
    nonisolated public static func splitArtists(_ credit: String) -> [String] {
        let ns = credit as NSString
        var parts: [String] = [], last = 0
        for m in splitRegex.matches(in: credit, range: NSRange(location: 0, length: ns.length)) {
            parts.append(ns.substring(with: NSRange(location: last, length: m.range.location - last)))
            last = m.range.location + m.range.length
        }
        parts.append(ns.substring(from: last))
        return parts.map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
    }

    nonisolated static func buildIndex(_ tracks: [Track]) -> Index {
        let n = tracks.count
        var byID = [String: Int](minimumCapacity: n)
        var hay = [[UInt8]](), titleN = [String](), artistN = [String](), albumN = [String]()
        hay.reserveCapacity(n); titleN.reserveCapacity(n); artistN.reserveCapacity(n); albumN.reserveCapacity(n)
        var people: [String: (String, [Int])] = [:]
        var byAlbum: [String: (String, String, [Int])] = [:]
        for (k, t) in tracks.enumerated() {
            byID[t.id] = k
            let tn = fold(t.title), an = fold(t.artist), aln = fold(t.album)
            titleN.append(tn); artistN.append(an); albumN.append(aln)
            hay.append(Array("\(tn) \(an) \(aln) \(t.key.map(fold) ?? "") \(t.bpm.map(String.init) ?? "")".utf8))
            for a in splitArtists(t.artist) {
                let key = fold(a)
                if people[key] == nil { people[key] = (a, []) }
                people[key]!.1.append(k)
            }
            if !t.album.isEmpty { byAlbum[t.artist + "\u{1}" + t.album, default: (t.album, t.artist, [])].2.append(k) }
        }
        let artists = people.map { key, v in
            Artist(name: v.0, norm: key, letter: letter(of: v.0),
                   tracks: v.1.sorted { (albumN[$0], titleN[$0]) < (albumN[$1], titleN[$1]) })
        }.sorted { a, b in
            if (a.letter == "#") != (b.letter == "#") { return b.letter == "#" }
            return sortKey(a.name).localizedCompare(sortKey(b.name)) == .orderedAscending
        }
        var artistByNorm: [String: Int] = [:]
        for (k, a) in artists.enumerated() { artistByNorm[a.norm] = k }
        let albums = byAlbum.values.map { v in
            Album(name: v.0, artist: v.1, tracks: v.2.sorted { (tracks[$0].no ?? Int.max, titleN[$0]) < (tracks[$1].no ?? Int.max, titleN[$1]) })
        }.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
        let idx = Array(0..<n)
        let tkey = titleN.map { $0.hasPrefix("the ") ? String($0.dropFirst(4)) : $0 }
        return Index(byID: byID, haystack: hay, titleN: titleN, artistN: artistN, artists: artists, artistByNorm: artistByNorm,
                     albums: albums,
                     byTitle: idx.sorted { tkey[$0] < tkey[$1] },
                     byAdded: idx.sorted { tracks[$0].added > tracks[$1].added },
                     byBPM: idx.sorted { (tracks[$0].bpm ?? 999, titleN[$0]) < (tracks[$1].bpm ?? 999, titleN[$1]) })
    }

    private func apply(_ p: LibraryPayload, _ idx: Index) {
        tracks = p.tracks
        spaces = p.spaces; clusters = p.clusters; families = p.families
        spaceList = p.spaceList; defaultSpace = p.defaultSpace; rekordbox = p.rekordbox
        liked = p.liked
        byID = idx.byID; haystack = idx.haystack; titleN = idx.titleN; artistN = idx.artistN
        artists = idx.artists; artistByNorm = idx.artistByNorm; albums = idx.albums
        byTitle = idx.byTitle; byAdded = idx.byAdded; byBPM = idx.byBPM
        revision += 1
        state = .loaded
        for f in onPayload { f(p) }
    }

    // [cuesgrid] A grid / key edit (Grid & Cue editor): patch the row in place, so the BPM and key columns, the
    // BPM sort, search and everything keyed on `revision` (browser, shift match) update now, without a reload.
    /// Returns true when the row changed.
    @discardableResult
    public func patchTrack(id: String, bpm: Double?, key: String?) -> Bool {
        guard let k = byID[id] else { return false }
        let b = bpm.flatMap { $0 > 0 && $0.isFinite ? Int($0.rounded()) : nil }   // [crashaudit] inf from a degenerate grid
        guard tracks[k].bpm != b || tracks[k].key != key else { return false }
        tracks[k].bpm = b
        tracks[k].key = key
        let t = tracks[k]
        let fold = Self.fold
        if haystack.indices.contains(k) {
            haystack[k] = Array("\(fold(t.title)) \(fold(t.artist)) \(fold(t.album)) \(t.key.map(fold) ?? "") \(t.bpm.map(String.init) ?? "")".utf8)
        }
        if titleN.count == tracks.count {
            byBPM = byBPM.sorted { (tracks[$0].bpm ?? 999, titleN[$0]) < (tracks[$1].bpm ?? 999, titleN[$1]) }
        }
        revision += 1
        return true
    }
    // [/cuesgrid]

    // MARK: lookup

    public func index(of id: String) -> Int? { byID[id] }
    public func track(id: String) -> Track? { byID[id].map { tracks[$0] } }
    public func track(at index: Int) -> Track? { tracks.indices.contains(index) ? tracks[index] : nil }
    /// Tracks for ids, skipping unknown ones (keeps order).
    public func tracks(ids: [String]) -> [Track] { ids.compactMap { byID[$0].map { tracks[$0] } } }
    public func tracks(indices: [Int]) -> [Track] { indices.compactMap { tracks.indices.contains($0) ? tracks[$0] : nil } }
    public var likedTracks: [Track] { tracks(ids: liked) }
    public func isLiked(_ id: String) -> Bool { byID[id].map { tracks[$0].liked } ?? false }

    // MARK: search

    /// Instant local filter over artist / title / album / key / bpm. Every word must match (accent- and case-insensitive).
    /// Returns track indices in library order (or within `scope` when given). ~1 ms for 4,000 tracks.
    public func filter(_ query: String, in scope: [Int]? = nil) -> [Int] {
        let words = Self.fold(query).split(whereSeparator: \.isWhitespace).map(String.init)
        guard !words.isEmpty else { return scope ?? Array(tracks.indices) }
        let hay = haystack, needles = words.map { Array($0.utf8) }
        func hit(_ k: Int) -> Bool { Self.contains(hay[k], all: needles) }
        if let scope { return scope.filter { $0 < hay.count && hit($0) } }
        return hay.indices.filter(hit)
    }

    /// Song search as the web/phone rank it: every word in title/artist/album; title starts-with first, then title
    /// contains, artist starts-with, all words in title, artist contains, rest. Up to `limit` indices.
    public func songs(_ query: String, limit: Int = 200) -> [Int] {
        let w = Self.fold(query).split(whereSeparator: \.isWhitespace).map(String.init)
        guard !w.isEmpty else { return [] }
        let whole = w.joined(separator: " ")
        func rank(_ i: Int) -> Int {
            let t = titleN[i], a = artistN[i]
            if t.hasPrefix(whole) { return 0 }
            if t.contains(whole) { return 1 }
            if a.hasPrefix(whole) { return 2 }
            if w.allSatisfy({ t.contains($0) }) { return 3 }
            if a.contains(whole) { return 4 }
            return 5
        }
        let hay = haystack, needles = w.map { Array($0.utf8) }
        let hits = hay.indices.filter { Self.contains(hay[$0], all: needles) }
        return hits.map { (rank($0), $0) }.sorted { $0 < $1 }.prefix(limit).map(\.1)
    }

    /// Artists whose name contains every word; names starting with the first word first, then by track count.
    public func searchArtists(_ query: String, limit: Int = 8) -> [Artist] {
        let w = Self.fold(query).split(whereSeparator: \.isWhitespace).map(String.init)
        guard let first = w.first else { return [] }
        return artists.filter { a in w.allSatisfy { a.norm.contains($0) } }
            .sorted { a, b in
                let sa = a.norm.hasPrefix(first), sb = b.norm.hasPrefix(first)
                return sa != sb ? sa : a.tracks.count > b.tracks.count
            }
            .prefix(limit).map { $0 }
    }

    /// Every needle occurs in the haystack (byte substring search; both already folded).
    nonisolated static func contains(_ hay: [UInt8], all needles: [[UInt8]]) -> Bool {
        hay.withUnsafeBytes { h in
            needles.allSatisfy { n in n.withUnsafeBytes { memmem(h.baseAddress, h.count, $0.baseAddress, $0.count) != nil } }
        }
    }

    /// The artist (person) by name, accent/case-insensitive.
    public func artist(named name: String) -> Artist? { artistByNorm[Self.fold(name)].map { artists[$0] } }

    /// Server search (`/api/search`, name + vibe via CLAP). Returns track indices, best first.
    public func search(_ query: String, mode: SearchMode = .both, limit: Int = 200) async throws -> [SearchHit] {
        try await api.search(query, n: limit, mode: mode)
    }

    // MARK: likes

    /// Like or unlike (optimistic; reverts with a message if the server refuses). Undoable.
    public func setLiked(_ id: String, _ value: Bool, undoable: Bool = true) {
        guard let k = byID[id], tracks[k].liked != value else { return }
        tracks[k].liked = value
        if value { liked.insert(id, at: 0) } else { liked.removeAll { $0 == id } }
        if undoable, let um = undoManager {
            let ownGroup = !um.groupsByEvent && um.groupingLevel == 0
            if ownGroup { um.beginUndoGrouping() }
            um.registerUndo(withTarget: self) { s in MainActor.assumeIsolated { s.setLiked(id, !value) } }
            um.setActionName(value ? "Like" : "Unlike")
            if ownGroup { um.endUndoGrouping() }
        }
        // One request at a time per song, in order: a quick unlike → undo must not reach the server reversed.
        let previous = likeRequests[id]
        likeRequests[id] = Task {
            await previous?.value
            do { try await api.setLiked(id, value) } catch {
                if let k = byID[id] { tracks[k].liked = !value }
                if value { liked.removeAll { $0 == id } } else { liked.insert(id, at: 0) }
                toasts?.error(error, prefix: value ? T("lib.likeFailed", "Couldn't like", "お気に入りにできませんでした") : T("lib.unlikeFailed", "Couldn't unlike", "お気に入りから外せませんでした"))
            }
        }
    }

    @ObservationIgnored private var likeRequests: [String: Task<Void, Never>] = [:]

    public func toggleLike(_ id: String) { setLiked(id, !isLiked(id)) }
}
