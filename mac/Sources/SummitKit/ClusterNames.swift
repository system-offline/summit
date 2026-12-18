import Foundation
import Observation

// Map-region (cluster) names, in one place for the Map (labels, panel), Discover and the Library/Search rows.
//
// 1. The user's own names (a cluster's `label` from the server, or a rename made this session) always win.
// 2. Otherwise a region is named after the genres of its tracks (rekordbox's Genre, else the file's genre tag, from
//    `/api/perform/genres`): a family gets its most common genre ("Deep House"), a sub-cluster its top two
//    ("House · Tech House"). A name already taken by a bigger region gets the next genre ("Pop · R&B"), then a number.
// 3. With no usable genre data: "Region 3" (family) / "Region 3.2" (second sub-cluster of family 3).

/// Region names and colour slots for one embedding space.
public struct ClusterNames: Sendable {
    /// cluster id → family id
    public private(set) var familyOfCluster: [Int: Int] = [:]
    /// family id → its sub-cluster ids (ascending; ids are largest-first)
    public private(set) var clustersOfFamily: [Int: [Int]] = [:]
    private var familyUser: [Int: String] = [:]
    private var leafUser: [Int: String] = [:]
    private var familyAuto: [Int: String] = [:]
    private var leafAuto: [Int: String] = [:]
    private var leafSlot: [Int: Int] = [:]
    private let region: String

    /// - Parameters:
    ///   - trackClusters: sub-cluster id per track index (`Space.c`); with `trackGenres` (genre per track index)
    ///     it gives the genre-based names. Leave both empty for numbered names only.
    ///   - familyNames / clusterNames: renames made this session (they override the server's labels).
    ///   - region: the word for unnamed regions ("Region", "エリア").
    public init(clusters: [Cluster], families: [Cluster], trackClusters: [Int] = [], trackGenres: [String?] = [],
                familyNames: [Int: String] = [:], clusterNames: [Int: String] = [:], region: String = "Region") {
        self.region = region
        for c in clusters {
            let f = c.family ?? 0
            familyOfCluster[c.id] = f
            clustersOfFamily[f, default: []].append(c.id)
            if let l = Self.clean(c.label) { leafUser[c.id] = l }
        }
        for k in clustersOfFamily.keys { clustersOfFamily[k]?.sort() }
        for f in families { if let l = Self.clean(f.label) { familyUser[f.id] = l } }
        for (k, v) in familyNames { if let l = Self.clean(v) { familyUser[k] = l } }
        for (k, v) in clusterNames { if let l = Self.clean(v) { leafUser[k] = l } }
        for (k, c) in clusters.sorted(by: { ($0.family ?? 0, $0.id) < ($1.family ?? 0, $1.id) }).enumerated() { leafSlot[c.id] = k }
        nameFromGenres(trackClusters: trackClusters, trackGenres: trackGenres)
    }

    private static func clean(_ s: String?) -> String? {
        guard let t = s?.trimmingCharacters(in: .whitespacesAndNewlines), !t.isEmpty else { return nil }
        return t
    }

    // MARK: names

    public func familyOf(_ c: Int) -> Int { familyOfCluster[c] ?? 0 }
    /// A family is split when it has more than one sub-cluster; unsplit families are their own sub-cluster.
    public func isSplit(_ f: Int) -> Bool { (clustersOfFamily[f]?.count ?? 0) > 1 }
    public func hasUserFamilyName(_ f: Int) -> Bool { familyUser[f] != nil }
    public func hasUserLeafName(_ c: Int) -> Bool { leafUser[c] != nil }

    public func familyName(_ f: Int) -> String { familyUser[f] ?? familyAuto[f] ?? "\(region) \(f + 1)" }

    public func leafName(_ c: Int) -> String {
        if let u = leafUser[c] { return u }
        let f = familyOf(c)
        if !isSplit(f) { return familyName(f) }
        if let a = leafAuto[c] { return a }
        let k = (clustersOfFamily[f]?.firstIndex(of: c) ?? 0) + 1
        return "\(region) \(f + 1).\(k)"
    }

    /// The name to show for a track's region: the family's name when it isn't split; for a split family the
    /// sub-cluster's name, prefixed with the family's ("Techno › Peak") only when the user named the family.
    public func name(cluster c: Int) -> String {
        let f = familyOf(c)
        guard isSplit(f) else { return familyName(f) }
        return familyUser[f] != nil ? "\(familyName(f)) › \(leafName(c))" : leafName(c)
    }

    /// Palette slot (index into the 16-colour palette, mod its size) of a sub-cluster; siblings never share one.
    public func slot(cluster c: Int) -> Int { leafSlot[c] ?? c }

    // MARK: genre naming

    /// Genres that say nothing about the sound.
    static let junk: Set<String> = ["", "unknown", "other", "others", "misc", "genre", "none", "music", "various"]

    /// Folding key: lower case, letters and digits only ("Dance / Pop" == "Dance Pop").
    static func key(_ g: String) -> String {
        String(g.folding(options: [.caseInsensitive, .diacriticInsensitive, .widthInsensitive], locale: nil)
            .unicodeScalars.filter { CharacterSet.alphanumerics.contains($0) }.map(Character.init))
    }

    private mutating func nameFromGenres(trackClusters: [Int], trackGenres: [String?]) {
        let n = min(trackClusters.count, trackGenres.count)
        guard n > 0 else { return }
        // Count per key; spell each key the way most tracks do.
        var spellings: [String: [String: Int]] = [:]
        var leafCounts: [Int: [String: Int]] = [:], famCounts: [Int: [String: Int]] = [:]
        var leafSize: [Int: Int] = [:], famSize: [Int: Int] = [:]
        for i in 0..<n {
            let c = trackClusters[i], f = familyOf(c)
            leafSize[c, default: 0] += 1; famSize[f, default: 0] += 1
            guard let raw = trackGenres[i]?.trimmingCharacters(in: .whitespacesAndNewlines) else { continue }
            let k = Self.key(raw)
            guard !Self.junk.contains(k) else { continue }
            spellings[k, default: [:]][raw, default: 0] += 1
            leafCounts[c, default: [:]][k, default: 0] += 1
            famCounts[f, default: [:]][k, default: 0] += 1
        }
        let spell = spellings.mapValues { s in s.max { $0.value != $1.value ? $0.value < $1.value : $0.key > $1.key }!.key }
        /// Genres of a region that are common enough to name it, most first (ties by name, for stable names).
        func ranked(_ counts: [String: Int]?, size: Int) -> [String] {
            guard let counts else { return [] }
            let top = counts.sorted { $0.value != $1.value ? $0.value > $1.value : $0.key < $1.key }
            guard let first = top.first, first.value >= 3, Double(first.value) >= 0.05 * Double(size) else { return [] }
            return [first.key] + top.dropFirst().filter { $0.value >= 2 }.prefix(3).map(\.key)
        }
        func label(_ keys: [String]) -> String { keys.map { spell[$0] ?? $0 }.joined(separator: " · ") }
        var taken = Set((familyUser.values.map { $0 } + leafUser.values.map { $0 }).map(Self.key))
        /// First candidate not taken yet, else the first one numbered.
        func pick(_ cands: [[String]]) -> String? {
            guard let first = cands.first else { return nil }
            for c in cands { let l = label(c); if taken.insert(Self.key(l)).inserted { return l } }
            var k = 2
            while true { let l = "\(label(first)) \(k)"; if taken.insert(Self.key(l)).inserted { return l }; k += 1 }
        }
        // Biggest regions first: they get the plain names.
        for f in famSize.keys.sorted(by: { famSize[$0]! != famSize[$1]! ? famSize[$0]! > famSize[$1]! : $0 < $1 }) where familyUser[f] == nil {
            let g = ranked(famCounts[f], size: famSize[f]!)
            guard let g1 = g.first else { continue }
            familyAuto[f] = pick([[g1]] + g.dropFirst().map { [g1, $0] })
        }
        for c in leafSize.keys.sorted(by: { leafSize[$0]! != leafSize[$1]! ? leafSize[$0]! > leafSize[$1]! : $0 < $1 })
        where leafUser[c] == nil && isSplit(familyOf(c)) {
            let g = ranked(leafCounts[c], size: leafSize[c]!)
            guard let g1 = g.first else { continue }
            var cands: [[String]] = g.count > 1 ? [[g1, g[1]]] : [[g1]]
            cands += g.dropFirst(2).map { [g1, $0] }
            if g.count > 2 { cands.append(Array(g.prefix(3))) }
            leafAuto[c] = pick(cands)
        }
    }
}

// MARK: - genre per track

/// Genre per track id (rekordbox's Genre, else the file's genre tag), fetched once per library load from
/// `/api/perform/genres` (local service only; without it, regions keep numbered names). `revision` bumps when the
/// genres change, so views and caches that name regions re-read.
@MainActor @Observable
public final class TrackGenres {
    public static let shared = TrackGenres()
    public private(set) var byID: [String: String] = [:]
    public private(set) var revision = 0
    @ObservationIgnored private var requested: (ObjectIdentifier, Int)?

    /// Fetch (once per library load) in the background.
    public func ensure(_ library: LibraryStore) {
        guard library.state.isLoaded else { return }
        let key = (ObjectIdentifier(library), library.revision)
        if let r = requested, r.0 == key.0, r.1 == key.1 { return }
        requested = key
        let api = library.api
        Task { [weak self] in
            guard let g = try? await api.performGenres(), let self else { return }
            if g != self.byID { self.byID = g; self.revision += 1 }
        }
    }

    /// Genre per track index of the library.
    public func perTrack(_ library: LibraryStore) -> [String?] { library.tracks.map { byID[$0.id] } }
}

public extension ClusterNames {
    /// Names for one space of the loaded library, with its tracks' genres (starts fetching them if needed).
    @MainActor static func make(_ library: LibraryStore, space: String, familyNames: [Int: String] = [:],
                                clusterNames: [Int: String] = [:], region: String = "Region") -> ClusterNames {
        let genres = TrackGenres.shared
        genres.ensure(library)
        return ClusterNames(clusters: library.clusters[space] ?? [], families: library.families[space] ?? [],
                            trackClusters: library.spaces[space]?.c ?? [], trackGenres: genres.perTrack(library),
                            familyNames: familyNames, clusterNames: clusterNames, region: region)
    }
}
