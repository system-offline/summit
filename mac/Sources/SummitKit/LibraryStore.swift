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
    @ObservationIgnored private var spelling = TextMatch.Spelling([:])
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
            if state != .loaded { state = .failed(error.summitMessage) } else { toasts?.error(error, prefix: T("lib.reloadFailed", "Reload failed")) }
        }
    }

    /// Install a payload directly (tests, previews, snapshot fixtures).
    public func apply(_ payload: LibraryPayload) { apply(payload, Self.buildIndex(payload.tracks)) }
    /// [perf100k] Install a payload with the index built off the main thread (what `load()` does after the fetch).
    public func applyBuildingOffMain(_ payload: LibraryPayload) async {
        let tracks = payload.tracks
        let idx = await Task.detached(priority: .userInitiated) { Self.buildIndex(tracks) }.value
        apply(payload, idx)
    }
    /// [perf100k] Seconds the last install took on the main thread (the index itself is built off it).
    @ObservationIgnored public private(set) var lastInstallSeconds: Double = 0

    struct Index: Sendable {
        var byID: [String: Int]
        var haystack: [[UInt8]]
        var titleN: [String]
        var artistN: [String]
        var artists: [Artist]
        var artistByNorm: [String: Int]
        var albums: [Album]
        var spelling: TextMatch.Spelling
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

    /// What a search looks in: the folded text, then (when it has punctuation) the same without it.
    nonisolated static func haystack(_ title: String, _ artist: String, _ album: String, _ t: Track) -> [UInt8] {
        let text = "\(title) \(artist) \(album)"
        return Array("\(text) \(t.key.map(fold) ?? "") \(t.bpm.map(String.init) ?? "")\(TextMatch.plain(text))".utf8)
    }

    nonisolated static func buildIndex(_ tracks: [Track]) -> Index {
        let n = tracks.count
        var byID = [String: Int](minimumCapacity: n)
        var hay = [[UInt8]](), titleN = [String](), artistN = [String](), albumN = [String]()
        hay.reserveCapacity(n); titleN.reserveCapacity(n); artistN.reserveCapacity(n); albumN.reserveCapacity(n)
        var people: [String: (String, [Int])] = [:]
        var vocab: [String: Int] = [:]
        var byAlbum: [String: (String, String, [Int])] = [:]
        for (k, t) in tracks.enumerated() {
            byID[t.id] = k
            let tn = fold(t.title), an = fold(t.artist), aln = fold(t.album)
            titleN.append(tn); artistN.append(an); albumN.append(aln)
            hay.append(haystack(tn, an, aln, t))
            for w in [tn, an] { for x in TextMatch.words(w) { vocab[x, default: 0] += 1 } }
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
                     albums: albums, spelling: TextMatch.Spelling(vocab),
                     byTitle: idx.sorted { tkey[$0] < tkey[$1] },
                     byAdded: idx.sorted { tracks[$0].added > tracks[$1].added },
                     byBPM: idx.sorted { (tracks[$0].bpm ?? 999, titleN[$0]) < (tracks[$1].bpm ?? 999, titleN[$1]) })
    }

    private func apply(_ p: LibraryPayload, _ idx: Index) {
        let t0 = CFAbsoluteTimeGetCurrent()
        defer { lastInstallSeconds = CFAbsoluteTimeGetCurrent() - t0 }
        tracks = p.tracks
        spaces = p.spaces; clusters = p.clusters; families = p.families
        spaceList = p.spaceList; defaultSpace = p.defaultSpace; rekordbox = p.rekordbox
        liked = p.liked
        byID = idx.byID; haystack = idx.haystack; spelling = idx.spelling; titleN = idx.titleN; artistN = idx.artistN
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
            haystack[k] = Self.haystack(fold(t.title), fold(t.artist), fold(t.album), t)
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
    /// [perf100k] `tracks` is read once (each read of an observed property registers an access: per element that was
    /// most of the cost of a 100k-row list).
    public func tracks(ids: [String]) -> [Track] { let t = tracks, m = byID; return ids.compactMap { m[$0].map { t[$0] } } }
    public func tracks(indices: [Int]) -> [Track] { Snapshot.tracks(tracks, indices) }
    public var likedTracks: [Track] { tracks(ids: liked) }
    public func isLiked(_ id: String) -> Bool { byID[id].map { tracks[$0].liked } ?? false }

    // MARK: snapshot (off-main queries)

    /// [perf100k] What the Library's lists read, as values (O(1) to take: copy-on-write arrays), so filtering,
    /// sorting and grouping 100k-track lists runs off the main thread.
    public struct Snapshot: Sendable {
        public let revision: Int
        public let tracks: [Track]
        public let liked: [String]
        public let byTitle: [Int], byAdded: [Int], byBPM: [Int]
        let byID: [String: Int]
        let haystack: [[UInt8]]
        let titleN: [String], artistN: [String]
        let spelling: TextMatch.Spelling
        public let artists: [Artist]

        public func index(of id: String) -> Int? { byID[id] }
        public func track(id: String) -> Track? { byID[id].map { tracks[$0] } }
        public func tracks(indices: [Int]) -> [Track] { Snapshot.tracks(tracks, indices) }
        static func tracks(_ all: [Track], _ indices: [Int]) -> [Track] {
            var out = [Track](); out.reserveCapacity(indices.count)
            all.withUnsafeBufferPointer { t in for i in indices where i >= 0 && i < t.count { out.append(t[i]) } }
            return out
        }
        /// [swlib] The query with misspelt words replaced by the closest ones in the library's titles and artists; nil when
        /// nothing is close (or nothing is misspelt). For a query that matches nothing.
        public func closest(_ query: String) -> String? { spelling.correct(LibraryStore.fold(query)) }
        /// Same as `LibraryStore.filter`.
        public func filter(_ query: String, in scope: [Int]? = nil) -> [Int] {
            LibraryStore.filter(haystack, tracks, query, in: scope)
        }
        /// Same as `LibraryStore.songs`.
        public func songs(_ query: String, limit: Int = 200) -> [Int] {
            LibraryStore.songs(query, limit: limit, hay: haystack, titleN: titleN, artistN: artistN)
        }
        /// Same as `LibraryStore.searchArtists`.
        public func searchArtists(_ query: String, limit: Int = 8) -> [Artist] { LibraryStore.searchArtists(query, limit: limit, in: artists) }
    }
    public var snapshot: Snapshot {
        Snapshot(revision: revision, tracks: tracks, liked: liked, byTitle: byTitle, byAdded: byAdded, byBPM: byBPM,
                 byID: byID, haystack: haystack, titleN: titleN, artistN: artistN, spelling: spelling, artists: artists)
    }

    // MARK: search

    /// Instant local filter over artist / title / album / key / bpm. Every word must match (accent- and case-insensitive).
    /// Returns track indices in library order (or within `scope` when given). ~1 ms for 4,000 tracks.
    public func filter(_ query: String, in scope: [Int]? = nil) -> [Int] {
        Self.filter(haystack, tracks, query, in: scope)
    }
    /// [swlib] "124-128" is a tempo range and "8A" a key (when some track has it; else they are plain text).
    nonisolated static func filter(_ hay: [[UInt8]], _ tracks: [Track], _ query: String, in scope: [Int]?) -> [Int] {
        let words = Self.fold(query).split(whereSeparator: \.isWhitespace).map(String.init)
        guard !words.isEmpty else { return scope ?? Array(tracks.indices) }
        func run(_ hit: (Int) -> Bool) -> [Int] {
            if let scope { return scope.filter { $0 < hay.count && hit($0) } }
            return hay.indices.filter(hit)
        }
        let facts = TextMatch.Facts(words)
        if facts.any {
            let text = facts.rest.isEmpty ? nil : TextMatch.Needles(facts.rest)
            let r = run { facts.hit(tracks[$0]) && (text?.hit(hay[$0]) ?? true) }
            if !r.isEmpty { return r }
        }
        let needles = TextMatch.Needles(words)
        return run { needles.hit(hay[$0]) }
    }
    /// The query holds a tempo range or a key: its result isn't a part of what the shorter query matched as text.
    nonisolated public static func hasFacts(_ query: String) -> Bool {
        TextMatch.Facts(fold(query).split(whereSeparator: \.isWhitespace).map(String.init)).any
    }

    /// Song search as the web/phone rank it: every word in title/artist/album; title starts-with first, then title
    /// contains, artist starts-with, all words in title, artist contains, rest. Up to `limit` indices.
    public func songs(_ query: String, limit: Int = 200) -> [Int] {
        Self.songs(query, limit: limit, hay: haystack, titleN: titleN, artistN: artistN)
    }
    nonisolated static func songs(_ query: String, limit: Int, hay: [[UInt8]], titleN: [String], artistN: [String]) -> [Int] {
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
        let needles = TextMatch.Needles(w)
        let hits = hay.indices.filter { needles.hit(hay[$0]) }
        return hits.map { (rank($0), $0) }.sorted { $0 < $1 }.prefix(limit).map(\.1)
    }

    /// Artists whose name contains every word; names starting with the first word first, then by track count.
    public func searchArtists(_ query: String, limit: Int = 8) -> [Artist] { Self.searchArtists(query, limit: limit, in: artists) }
    nonisolated static func searchArtists(_ query: String, limit: Int, in artists: [Artist]) -> [Artist] {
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
    /// `at`: the place in Liked to put it back to (undo of an unlike), else the top.
    public func setLiked(_ id: String, _ value: Bool, undoable: Bool = true, at place: Int? = nil) {
        guard let k = byID[id], tracks[k].liked != value else { return }
        let was = liked.firstIndex(of: id)
        tracks[k].liked = value
        if value { liked.insert(id, at: min(max(place ?? 0, 0), liked.count)) } else { liked.removeAll { $0 == id } }
        if undoable, let um = undoManager {
            let ownGroup = !um.groupsByEvent && um.groupingLevel == 0
            if ownGroup { um.beginUndoGrouping() }
            um.registerUndo(withTarget: self) { s in MainActor.assumeIsolated { s.setLiked(id, !value, at: was) } }
            um.setActionName(value ? "Like" : "Unlike")
            if ownGroup { um.endUndoGrouping() }
        }
        // One request at a time per song, in order: a quick unlike → undo must not reach the server reversed.
        let previous = likeRequests[id]
        let seq = (likeRequestSeq[id] ?? 0) + 1
        likeRequestSeq[id] = seq
        let task = Task { @MainActor [weak self] in
            await previous?.value
            guard let self else { return }
            defer {
                if self.likeRequestSeq[id] == seq {
                    self.likeRequests[id] = nil
                    self.likeRequestSeq[id] = nil
                }
            }
            do {
                // The core forgets when a song was liked as it is unliked: an undo sends that time back.
                let r = try await api.setLiked(id, value, at: value && place != nil ? likedAt[id] : nil)
                if !value, let t = r.at { likedAt[id] = t }
            } catch {
                if let k = byID[id] { tracks[k].liked = !value }
                if value { liked.removeAll { $0 == id } } else { liked.insert(id, at: min(was ?? 0, liked.count)) }
                toasts?.error(error, prefix: value ? T("lib.likeFailed", "Couldn't like") : T("lib.unlikeFailed", "Couldn't unlike"))
            }
        }
        likeRequests[id] = task
    }

    /// When songs unliked in this session had been liked (core time).
    @ObservationIgnored private var likedAt: [String: Double] = [:]
    @ObservationIgnored private var likeRequests: [String: Task<Void, Never>] = [:]
    @ObservationIgnored private var likeRequestSeq: [String: Int] = [:]

    public func toggleLike(_ id: String) { setLiked(id, !isLiked(id)) }
}
