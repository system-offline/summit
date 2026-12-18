import Foundation

// Helpers for Library, Search and Discover that LibraryStore doesn't have: map-region names and colour slots
// (core.js `H.clusterName`, palette order). (Artist index, sort orders and ranked name
// search live in LibraryStore.)

/// Map-region names and colour slots for one space (core.js `H.clusterName`, palette order).
public struct RegionNamer: Sendable {
    public let clusters: [Cluster]
    public let families: [Cluster]
    let leafSlot: [Int: Int]
    let familySlot: [Int: Int]
    let splitFamilies: Set<Int>
    let familyOfCluster: [Int: Int]
    let familyLabel: [Int: String]
    let leafLabel: [Int: String]

    public init(clusters: [Cluster], families: [Cluster]) {
        self.clusters = clusters; self.families = families
        var counts: [Int: Int] = [:]
        for c in clusters { counts[c.family ?? 0, default: 0] += 1 }
        splitFamilies = Set(counts.filter { $0.value > 1 }.keys)
        var leaf: [Int: Int] = [:], fam: [Int: Int] = [:]
        for (k, c) in clusters.sorted(by: { ($0.family ?? 0, $0.id) < ($1.family ?? 0, $1.id) }).enumerated() {
            leaf[c.id] = k
            if fam[c.family ?? 0] == nil { fam[c.family ?? 0] = k }   // ids are largest-first
        }
        leafSlot = leaf; familySlot = fam
        familyOfCluster = Dictionary(clusters.map { ($0.id, $0.family ?? 0) }, uniquingKeysWith: { a, _ in a })
        familyLabel = Dictionary(families.compactMap { f in f.label.map { (f.id, $0) } }, uniquingKeysWith: { a, _ in a })
        leafLabel = Dictionary(clusters.compactMap { c in c.label.map { (c.id, $0) } }, uniquingKeysWith: { a, _ in a })
    }

    public func familyOf(_ c: Int) -> Int { familyOfCluster[c] ?? 0 }
    public func familyName(_ f: Int) -> String { familyLabel[f] ?? "Family \(f + 1)" }
    public func leafName(_ c: Int) -> String { leafLabel[c] ?? "Group \(c + 1)" }
    /// "Family › Group" when the family is split, else the family's name.
    public func name(cluster c: Int) -> String {
        let f = familyOf(c)
        return splitFamilies.contains(f) ? "\(familyName(f)) › \(leafName(c))" : familyName(f)
    }
    /// Palette slot (index into the 16-colour palette, mod its size) of a sub-cluster.
    public func slot(cluster c: Int) -> Int { leafSlot[c] ?? c }

    /// Top regions of a ranked track list (weight 1 / (1 + rank/20)), most weight first.
    public static func topClusters(_ ranked: [Int], clusterOf: (Int) -> Int?, limit: Int = 3) -> [Int] {
        var w: [Int: Double] = [:]
        for (k, i) in ranked.enumerated() { if let c = clusterOf(i) { w[c, default: 0] += 1 / (1 + Double(k) / 20) } }
        return w.sorted { $0.value != $1.value ? $0.value > $1.value : $0.key < $1.key }.prefix(limit).map(\.key)
    }
}
