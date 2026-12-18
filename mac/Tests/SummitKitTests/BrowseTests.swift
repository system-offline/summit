import Foundation
import Testing
@testable import SummitKit

// Library agent: the browse rules Library / Search rely on (LibraryStore's artist index, sorts, ranked search),
// region names (Browse.swift), and search speed on the real library fixture.

private func t(_ title: String, _ artist: String, album: String = "", bpm: Int? = nil, added: Int = 0, i: Int) -> Track {
    Track(id: "t\(i)", artist: artist, title: title, album: album, bpm: bpm, added: added, index: i)
}

@MainActor private func store(_ tracks: [Track]) -> LibraryStore {
    let s = LibraryStore(api: APIClient())
    s.apply(LibraryPayload(tracks: tracks))
    return s
}

@MainActor @Suite struct BrowseLogic {
    @Test func splitsCreditsIntoPeople() {
        #expect(LibraryStore.splitArtists("Kaskade ft Dani Poppitt") == ["Kaskade", "Dani Poppitt"])
        #expect(LibraryStore.splitArtists("A feat. B & C, D") == ["A", "B", "C", "D"])
        #expect(LibraryStore.splitArtists("Lil Wayne x SIDEPIECE") == ["Lil Wayne", "SIDEPIECE"])
        #expect(LibraryStore.splitArtists("Above vs. Beyond") == ["Above", "Beyond"])
        #expect(LibraryStore.splitArtists("Xenia") == ["Xenia"])               // "x" only as a word
        #expect(LibraryStore.splitArtists("  ") == [])
        #expect(LibraryStore.letter(of: "The Killers") == "K")
        #expect(LibraryStore.letter(of: "2Pac") == "#")
        #expect(LibraryStore.letter(of: "Ólafur") == "O")
    }

    @Test func artistIndexGroupsPeople() {
        let s = store([t("One", "Pharrell", i: 0), t("Two", "Daft Punk ft PHARRELL", i: 1), t("Three", "808 State", i: 2),
                       t("Four", "Ábba", i: 3)])
        #expect(s.artist(named: "pharrell")?.tracks.sorted() == [0, 1])
        #expect(s.artist(named: "ABBA")?.name == "Ábba")
        #expect(s.artists.last?.letter == "#")
        #expect(s.artists.first?.name == "Ábba")
    }

    @Test func rankedNameSearch() {
        let s = store([
            t("Something About Love", "Zed", i: 0),          // title contains (1)
            t("Lovely Day", "Bill Withers", i: 1),          // title starts with (0)
            t("Dance", "Love Inc", i: 2),                   // artist starts with (2)
            t("Song", "Courtney Love", i: 3),               // artist contains (4)
            t("Other", "Nobody", album: "Love Album", i: 4), // album only (5)
            t("Nothing", "Nobody", i: 5),
        ])
        #expect(s.songs("love") == [1, 0, 2, 3, 4])
        #expect(s.songs("LÖVE day") == [1])
        #expect(s.songs("") == [])
        #expect(s.songs("love", limit: 2) == [1, 0])
        #expect(s.filter("love", in: [5, 4, 3, 2, 1, 0]) == [4, 3, 2, 1, 0])   // keeps the given order
        #expect(s.filter("zzz").isEmpty)
    }

    @Test func artistSearchPrefersPrefixThenSize() {
        let s = store([t("a", "Ali Love", i: 0), t("b", "Lovejoy", i: 1), t("c", "Lovejoy", i: 2), t("d", "LOVESLAP", i: 3)])
        #expect(s.searchArtists("love").map { $0.name } == ["Lovejoy", "LOVESLAP", "Ali Love"])
    }

    @Test func sortOrders() {
        let s = store([t("The Zoo", "a", bpm: 120, added: 5, i: 0), t("apple", "a", added: 9, i: 1), t("Banana", "a", bpm: 90, added: 1, i: 2)])
        #expect(s.byTitle == [1, 2, 0])     // "The" ignored
        #expect(s.byAdded == [1, 0, 2])     // newest first
        #expect(s.byBPM == [2, 0, 1])       // unknown BPM last
    }

    @Test func regionNames() {
        let clusters = [Cluster(id: 0, label: nil, family: 0), Cluster(id: 1, label: "Deep", family: 1), Cluster(id: 2, label: nil, family: 1)]
        let r = RegionNamer(clusters: clusters, families: [Cluster(id: 0, label: nil), Cluster(id: 1, label: "House")])
        #expect(r.name(cluster: 0) == "Family 1")
        #expect(r.name(cluster: 1) == "House › Deep")
        #expect(r.name(cluster: 2) == "House › Group 3")
        #expect(r.slot(cluster: 2) == 2)
        #expect(RegionNamer.topClusters([10, 11, 12, 13], clusterOf: { $0 == 10 ? 5 : 7 }) == [7, 5])
    }

    /// The real library fixture: per-keystroke work (Library filter; Search's filter + ranked songs + artists).
    @Test func searchSpeedOnRealLibrary() throws {
        let p = try JSONDecoder().decode(LibraryPayload.self, from: fixture("library"))
        let s = LibraryStore(api: APIClient())
        let clock = ContinuousClock()
        let build = clock.measure { s.apply(p) }
        var worst = Duration.zero, worstFilter = Duration.zero
        for q in ["l", "lo", "lov", "love", "a", "the", "daft punk", "zzzz"] {
            worstFilter = max(worstFilter, clock.measure { _ = s.filter(q, in: s.byTitle) })
            worst = max(worst, clock.measure { _ = s.filter(q, in: s.byTitle); _ = s.songs(q, limit: 500); _ = s.searchArtists(q) })
        }
        print("browse perf: \(p.tracks.count) tracks, \(s.artists.count) artists; index \(build); filter worst \(worstFilter); search keystroke worst \(worst)")
        #expect(worst < .milliseconds(60))   // debug build bound; release is several times faster
    }
}
