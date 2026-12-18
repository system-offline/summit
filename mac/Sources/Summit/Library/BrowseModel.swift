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
    func filterArtists(_ library: LibraryStore, _ q: String) -> [LibraryStore.Artist] {
        let w = Self.words(q)
        guard !w.isEmpty else { return library.artists }
        return library.artists.filter { a in w.allSatisfy { a.norm.contains($0) } }
    }

    nonisolated static func words(_ q: String) -> [String] {
        q.folding(options: [.caseInsensitive, .diacriticInsensitive, .widthInsensitive], locale: nil)
            .split(whereSeparator: \.isWhitespace).map(String.init)
    }

    /// "A"…"Z" / "#" of each track's title (for the A–Z jump strip), cached per library load.
    @ObservationIgnored private var letters: (Int, [String]) = (-1, [])
    func titleLetters(_ library: LibraryStore) -> [String] {
        if letters.0 != library.revision { letters = (library.revision, library.tracks.map { LibraryStore.letter(of: $0.title) }) }
        return letters.1
    }

    // MARK: Library state (persisted like the web's summit.lib)
    enum Tab: String { case artists, songs, liked }
    enum SongSort: String, CaseIterable { case az, added, bpm }

    var browseTab: Tab = Tab(rawValue: UserDefaults.standard.string(forKey: "library.browseTab") ?? "") ?? .artists {
        didSet { UserDefaults.standard.set(browseTab.rawValue, forKey: "library.browseTab") }
    }
    var artist: String? = UserDefaults.standard.string(forKey: "library.artist") {
        didSet { UserDefaults.standard.set(artist, forKey: "library.artist") }
    }
    var songSort: SongSort = SongSort(rawValue: UserDefaults.standard.string(forKey: "library.sort") ?? "") ?? .az {
        didSet { UserDefaults.standard.set(songSort.rawValue, forKey: "library.sort") }
    }
    /// Not persisted across launches (like the web); kept while the app runs.
    var filter = ""
    var likedFilter = ""
    /// Bumped to scroll the artist list to the open artist (centred).
    var revealArtistToken = 0

    // MARK: list cache
    /// The Songs / Liked lists, cached until the library, filter, sort or likes change. Returning the same [Track]
    /// buffer also makes TrackTable's "did the rows change?" check O(1), so re-renders cost nothing.
    struct ListKey: Equatable { var rev: Int; var filter: String; var sort: SongSort; var liked: [String] }
    @ObservationIgnored private var listCache: [Tab: (ListKey, [Int], [Track])] = [:]
    func list(_ tab: Tab, _ library: LibraryStore) -> (indices: [Int], tracks: [Track]) {
        let key = ListKey(rev: library.revision, filter: tab == .liked ? likedFilter : filter,
                          sort: tab == .liked ? .az : songSort, liked: library.liked)
        if let c = listCache[tab], c.0 == key { return (c.1, c.2) }
        let idx: [Int]
        if tab == .liked {
            idx = library.filter(key.filter, in: library.liked.compactMap { library.index(of: $0) })
        } else {
            let order = songSort == .added ? library.byAdded : songSort == .bpm ? library.byBPM : library.byTitle
            idx = library.filter(key.filter, in: order)
        }
        let tracks = library.tracks(indices: idx)
        listCache[tab] = (key, idx, tracks)
        return (idx, tracks)
    }

    /// An artist's tracks, cached the same way.
    @ObservationIgnored private var artistCache: (String, Int, [String], [Track])?
    func tracks(of a: LibraryStore.Artist, _ library: LibraryStore) -> [Track] {
        if let c = artistCache, c.0 == a.id, c.1 == library.revision, c.2 == library.liked { return c.3 }
        let t = library.tracks(indices: a.tracks)
        artistCache = (a.id, library.revision, library.liked, t)
        return t
    }

    // MARK: Search state
    var searchQuery = ""
    var similarN: Int = UserDefaults.standard.object(forKey: "summit.simN") as? Int ?? 25 {
        didSet { UserDefaults.standard.set(similarN, forKey: "summit.simN") }
    }

    // MARK: neighbours cache (space:i:k)
    @ObservationIgnored private var neighbours: [String: [Int]] = [:]
    func neighbors(api: APIClient, of i: Int, k: Int, space: String) async throws -> [Int] {
        let key = "\(space):\(i):\(k)"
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
    @MainActor var title: String { self == .az ? Strings.libSortAZ : self == .added ? Strings.libSortAdded : Strings.libSortBPM }
}
