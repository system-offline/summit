import Testing
@testable import SummitKit

@Suite struct ClusterNamesTests {
    // family 0 = clusters 0, 1 (split); family 1 = cluster 2; family 2 = cluster 3
    let clusters = [Cluster(id: 0, label: nil, family: 0), Cluster(id: 1, label: nil, family: 0),
                    Cluster(id: 2, label: nil, family: 1), Cluster(id: 3, label: nil, family: 2)]
    let families = [Cluster(id: 0, label: nil, family: nil), Cluster(id: 1, label: nil, family: nil), Cluster(id: 2, label: nil, family: nil)]

    func tracks() -> ([Int], [String?]) {
        var c: [Int] = [], g: [String?] = []
        func add(_ cl: Int, _ genre: String?, _ n: Int) { for _ in 0..<n { c.append(cl); g.append(genre) } }
        add(0, "Deep House", 6); add(0, "House", 3)
        add(1, "Tech House", 4); add(1, "Dance / Pop", 2); add(1, "Dance Pop", 1)
        add(2, "Pop", 5); add(2, "R&B", 3)
        add(3, "Pop", 4); add(3, "R&B", 2); add(3, "Rock", 2)
        return (c, g)
    }

    @Test func familiesTakeTheirTopGenre() {
        let (c, g) = tracks()
        let n = ClusterNames(clusters: clusters, families: families, trackClusters: c, trackGenres: g)
        #expect(n.familyName(0) == "Deep House")
        #expect(n.familyName(1) == "Pop")
        // "Pop" is taken by the bigger family: the next genre is added
        #expect(n.familyName(2) == "Pop · R&B")
    }

    @Test func subClustersTakeTheirTopTwo() {
        let (c, g) = tracks()
        let n = ClusterNames(clusters: clusters, families: families, trackClusters: c, trackGenres: g)
        #expect(n.leafName(0) == "Deep House · House")
        // "Dance / Pop" and "Dance Pop" are one genre, spelled the way most tracks do
        #expect(n.leafName(1) == "Tech House · Dance / Pop")
        #expect(n.name(cluster: 1) == "Tech House · Dance / Pop")
        // an unsplit family's cluster is the family
        #expect(n.leafName(2) == "Pop")
        #expect(n.name(cluster: 2) == "Pop")
    }

    @Test func userNamesWin() {
        let (c, g) = tracks()
        let fams = [Cluster(id: 0, label: "Warm-up", family: nil)] + families.dropFirst()
        var cl = clusters; cl[1].label = "Peak"
        let n = ClusterNames(clusters: cl, families: fams, trackClusters: c, trackGenres: g, familyNames: [1: "Sunday"])
        #expect(n.familyName(0) == "Warm-up")
        #expect(n.familyName(1) == "Sunday")
        #expect(n.leafName(1) == "Peak")
        #expect(n.name(cluster: 1) == "Warm-up › Peak")
        #expect(n.name(cluster: 0) == "Warm-up › Deep House · House")
    }

    @Test func numberedWithoutGenres() {
        let n = ClusterNames(clusters: clusters, families: families, region: "Zone")
        #expect(n.familyName(1) == "Zone 2")
        #expect(n.leafName(1) == "Zone 1.2")
        #expect(n.name(cluster: 0) == "Zone 1.1")
        #expect(n.name(cluster: 3) == "Zone 3")
    }

    @Test func tooFewTaggedTracksStayNumbered() {
        let c = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 2, 2]
        let g: [String?] = ["House", "Pop"] + Array(repeating: nil, count: 8) + ["Unknown", "Unknown", "Unknown"]
        let n = ClusterNames(clusters: clusters, families: families, trackClusters: c, trackGenres: g)
        #expect(n.familyName(0) == "Region 1")
        #expect(n.familyName(1) == "Region 2")
    }

    @Test func displayTitles() {
        #expect(Track.cleanTitle("Adrian Lux - Teenage Crime (Duke & Jones Remix).wav 20-31-41-629") == "Adrian Lux - Teenage Crime (Duke & Jones Remix)")
        #expect(Track.cleanTitle("not-my-fault-remix-master.aif 01-13-40-161") == "not-my-fault-remix-master")
        #expect(Track.cleanTitle("Blue Sky.MP3") == "Blue Sky")
        #expect(Track.cleanTitle("Song 2") == "Song 2")
        #expect(Track.cleanTitle("1999") == "1999")
    }
}
