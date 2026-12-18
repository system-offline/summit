import Foundation
import simd
import SummitKit

// Pure map logic (no UI, no Metal): colours, names, labels, camera maths, picking, lasso. Unit-tested in MapTests.
// Ported from src/summit/web/core.js (palette / names), map.js (colour modes, labels) and galaxy.js (camera).

// MARK: - colour

enum MapColorMode: String, CaseIterable, Sendable {
    /// Each sub-cluster its own hue (default).
    case cluster
    /// One hue per family.
    case family
    /// A blue → cyan → yellow → pink scale over 100…140 BPM.
    case bpm
}

enum MapPalette {
    /// The 16-colour Ice Wire cluster palette (core.js LOOKS.icewire.palette).
    static let hex: [UInt32] = [0x2F7BFF, 0x7CC8FF, 0x6FFFE0, 0xA48BFF, 0xD8F6FF, 0x38B6FF, 0x5CE1E6, 0x6E8BFF,
                                0x9FE8FF, 0x4F6DFF, 0x3DFFC0, 0xC6D8FF, 0x00D2FF, 0x8EF0FF, 0x7A7DFF, 0xB8F2FF]
    static let colors: [SIMD3<Float>] = hex.map(rgb)
    static func color(_ i: Int) -> SIMD3<Float> { colors[((i % colors.count) + colors.count) % colors.count] }

    static func rgb(_ h: UInt32) -> SIMD3<Float> {
        SIMD3(Float((h >> 16) & 0xFF) / 255, Float((h >> 8) & 0xFF) / 255, Float(h & 0xFF) / 255)
    }

    static let bpmStops: [(Float, SIMD3<Float>)] = [(0, rgb(0x5AA9FF)), (0.45, rgb(0x3EE6FF)), (0.75, rgb(0xFFD84D)), (1, rgb(0xFF4D8D))]

    /// Colour at v (0…1) along a scale (map.js `scale`, without the hex rounding).
    static func scale(_ stops: [(Float, SIMD3<Float>)], _ v: Float) -> SIMD3<Float> {
        let v = min(max(v, 0), 1)
        var k = 1
        while k < stops.count - 1 && stops[k].0 < v { k += 1 }
        let (a, ca) = stops[k - 1], (b, cb) = stops[k]
        let t = (v - a) / ((b - a) == 0 ? 1 : (b - a))
        return ca + (cb - ca) * t
    }

    /// BPM colour: (bpm − 100) / 40 clamped; missing BPM counts as 120.
    static func bpm(_ bpm: Int?) -> SIMD3<Float> { scale(bpmStops, (Float(bpm ?? 120) - 100) / 40) }
}

// MARK: - names and families (one space)

/// Families › sub-clusters of one space, with their names (`ClusterNames`: the user's names, else genre names, else
/// "Region n") and colours.
struct MapTaxonomy: Sendable {
    /// Names and family structure (the one place regions are named; Discover and the Library rows use it too).
    let names: ClusterNames
    var familyOfCluster: [Int: Int] { names.familyOfCluster }
    var clustersOfFamily: [Int: [Int]] { names.clustersOfFamily }
    /// cluster id → palette index; family id → palette index of its largest (first) sub-cluster.
    private(set) var leafColorIndex: [Int: Int] = [:]
    private(set) var familyColorIndex: [Int: Int] = [:]

    init(clusters: [Cluster], families: [Cluster], familyNames: [Int: String] = [:], clusterNames: [Int: String] = [:],
         trackClusters: [Int] = [], trackGenres: [String?] = [], region: String = "Region") {
        self.init(names: ClusterNames(clusters: clusters, families: families, trackClusters: trackClusters, trackGenres: trackGenres,
                                      familyNames: familyNames, clusterNames: clusterNames, region: region), clusters: clusters)
    }

    init(names: ClusterNames, clusters: [Cluster]) {
        self.names = names
        // Siblings never share a hue: assign palette slots in (family, id) order; ids are largest-first, so a
        // family's first sub-cluster is its largest and gives the family its label colour.
        let leaves = clusters.sorted { ($0.family ?? 0, $0.id) < ($1.family ?? 0, $1.id) }
        for (k, c) in leaves.enumerated() {
            leafColorIndex[c.id] = k
            let f = c.family ?? 0
            if familyColorIndex[f] == nil { familyColorIndex[f] = k }
        }
    }

    func familyOf(_ c: Int) -> Int { names.familyOf(c) }
    /// A family is split when it has more than one sub-cluster; unsplit families are their own subgenre.
    func isSplit(_ f: Int) -> Bool { names.isSplit(f) }
    func familyName(_ f: Int) -> String { names.familyName(f) }
    func leafName(_ c: Int) -> String { names.leafName(c) }
    /// The region name for a track (see `ClusterNames.name(cluster:)`).
    func clusterName(_ c: Int) -> String { names.name(cluster: c) }
    func leafColor(_ c: Int) -> SIMD3<Float> { MapPalette.color(leafColorIndex[c] ?? 0) }
    func familyColor(_ f: Int) -> SIMD3<Float> { MapPalette.color(familyColorIndex[f] ?? 0) }
    /// "Family" colour mode: one distinct palette colour per family.
    func familyHue(_ f: Int) -> SIMD3<Float> { MapPalette.color(f) }

    /// One colour per track.
    func colors(mode: MapColorMode, space: Space, tracks: [Track]) -> [SIMD3<Float>] {
        let n = min(space.c.count, tracks.count)
        switch mode {
        case .bpm: return (0..<n).map { MapPalette.bpm(tracks[$0].bpm) }
        case .family: return (0..<n).map { familyHue(space.f[$0]) }
        case .cluster: return (0..<n).map { leafColor(space.c[$0]) }
        }
    }
}

// MARK: - labels

struct MapLabelSpec: Equatable, Sendable {
    var text: String
    var color: SIMD3<Float>
    /// Track indices whose mean screen position places the label.
    var members: [Int]
    /// Family-size type (else the smaller leaf size).
    var big: Bool
    /// Visible while minZoom ≤ zoom < maxZoom (zoom 1 = whole map).
    var minZoom: Float
    var maxZoom: Float
    /// What renaming it changes.
    var family: Int?
    var cluster: Int?
}

enum MapLabels {
    /// Sub-cluster labels take over from family labels (of split families) at this zoom when both are on.
    static let leafZoom: Float = 2

    /// map.js `labels()`: family labels on the whole map, sub-cluster labels inside split families once zoomed in.
    /// Only Genres → family labels at every zoom; only Subgenres → leaf labels at every zoom (unsplit families shown
    /// with their family name at leaf size); both off → none. Sorted family-first, then by member count.
    static func specs(space: Space, taxonomy t: MapTaxonomy, families showFam: Bool, subs showSub: Bool,
                      mode: MapColorMode) -> [MapLabelSpec] {
        guard showFam || showSub else { return [] }
        var fams: [Int: [Int]] = [:], leaves: [Int: [Int]] = [:]
        for j in 0..<space.f.count { fams[space.f[j], default: []].append(j) }
        for j in 0..<space.c.count { leaves[space.c[j], default: []].append(j) }
        let both = showFam && showSub
        var out: [MapLabelSpec] = []
        for (f, idxs) in fams {
            let split = t.isSplit(f)
            if showFam || !split {
                out.append(MapLabelSpec(text: t.familyName(f), color: mode == .family ? t.familyHue(f) : t.familyColor(f),
                                        members: idxs, big: showFam, minZoom: 0,
                                        maxZoom: both && split ? leafZoom : .infinity, family: f, cluster: split ? nil : t.clustersOfFamily[f]?.first))
            }
        }
        if showSub {
            for (c, idxs) in leaves where t.isSplit(t.familyOf(c)) {
                out.append(MapLabelSpec(text: t.leafName(c), color: t.leafColor(c), members: idxs, big: false,
                                        minZoom: both ? leafZoom : 0, maxZoom: .infinity, family: nil, cluster: c))
            }
        }
        return out.sorted { a, b in
            if a.big != b.big { return a.big }
            if a.members.count != b.members.count { return a.members.count > b.members.count }
            return a.text < b.text
        }
    }
}

// MARK: - camera

/// Orbit camera (galaxy.js): target T, distance d, azimuth th, tilt ph (0 = straight down). Vertical FOV 35°.
struct MapCamera: Equatable, Sendable {
    var t = SIMD3<Float>(0, 0, 0)
    var d: Float = 30
    var th: Float = 0
    var ph: Float = 0

    static let fov: Float = 35 * .pi / 180
    static let tanHalf: Float = tan(fov / 2)

    var eye: SIMD3<Float> {
        SIMD3(t.x + d * sin(ph) * sin(th), t.y - d * sin(ph) * cos(th), t.z + d * cos(ph))
    }
    var up: SIMD3<Float> { SIMD3(-sin(th), cos(th), 0) }

    var view: simd_float4x4 {
        let f = simd_normalize(t - eye)
        var s = simd_cross(f, up)
        if simd_length(s) < 1e-6 { s = SIMD3(cos(th), sin(th), 0) }
        s = simd_normalize(s)
        let u = simd_cross(s, f)
        let e = eye
        return simd_float4x4(rows: [
            SIMD4(s.x, s.y, s.z, -simd_dot(s, e)),
            SIMD4(u.x, u.y, u.z, -simd_dot(u, e)),
            SIMD4(-f.x, -f.y, -f.z, simd_dot(f, e)),
            SIMD4(0, 0, 0, 1),
        ])
    }

    /// Metal clip space (z 0…1), right-handed view.
    static func projection(aspect: Float, near: Float = 0.01, far: Float = 2000) -> simd_float4x4 {
        let y = 1 / tanHalf, x = y / aspect
        let zr = far / (near - far)
        return simd_float4x4(rows: [
            SIMD4(x, 0, 0, 0),
            SIMD4(0, y, 0, 0),
            SIMD4(0, 0, zr, zr * near),
            SIMD4(0, 0, -1, 0),
        ])
    }

    /// World units per screen point at the target's depth.
    func worldPerPx(height: Float) -> Float { 2 * d * Self.tanHalf / max(height, 1) }

    /// Screen right and up directions on the ground plane (for panning), from the azimuth.
    var right: SIMD2<Float> { SIMD2(cos(th), sin(th)) }
    var forward: SIMD2<Float> { SIMD2(-sin(th), cos(th)) }

    func lerp(to g: MapCamera, _ k: Float) -> MapCamera {
        MapCamera(t: t + (g.t - t) * k, d: d + (g.d - d) * k, th: th + (g.th - th) * k, ph: ph + (g.ph - ph) * k)
    }

    /// Close enough to stop easing.
    func settled(_ g: MapCamera) -> Bool {
        simd_length(g.t - t) < max(d * 2e-5, 1e-5) && abs(g.d - d) < d * 1e-4 && abs(g.th - th) < 1e-4 && abs(g.ph - ph) < 1e-4
    }
}

/// Bounds of a set of points.
struct MapBounds: Sendable {
    var lo = SIMD3<Float>(repeating: .infinity)
    var hi = SIMD3<Float>(repeating: -.infinity)
    mutating func add(_ p: SIMD3<Float>) { lo = simd_min(lo, p); hi = simd_max(hi, p) }
    var center: SIMD3<Float> { (lo + hi) / 2 }
    var isEmpty: Bool { lo.x > hi.x }

    /// Camera distance that fits these bounds in a viewport of this aspect (galaxy.js `distFor`).
    func fitDistance(aspect: Float, padding: Float = 1.12, threeD: Bool) -> Float {
        let w = max(hi.x - lo.x, 0.5), h = max(hi.y - lo.y, 0.5)
        let s = max(h, w / max(aspect, 0.01)) * padding
        return s / (2 * MapCamera.tanHalf) + (threeD ? (hi.z - lo.z) / 2 : 0)
    }
}

// MARK: - geometry helpers

enum MapGeometry {
    static func ease(_ t: Float) -> Float { let u = 1 - min(max(t, 0), 1); return 1 - u * u * u }

    /// Project world points to screen points (origin top-left). Returns (x, y, w); w ≤ 0 = behind the camera.
    static func project(_ p: SIMD3<Float>, viewProj: simd_float4x4, size: SIMD2<Float>) -> SIMD3<Float> {
        let c = viewProj * SIMD4(p, 1)
        guard c.w > 1e-6 else { return SIMD3(-1e6, -1e6, c.w) }
        return SIMD3((c.x / c.w + 1) * size.x / 2, (1 - c.y / c.w) * size.y / 2, c.w)
    }

    /// Nearest projected point within `radius` (ties prefer the nearer point in 3D). `alpha` < 0.05 isn't pickable.
    static func pick(_ proj: [SIMD3<Float>], at p: SIMD2<Float>, radius: Float, alpha: [Float]? = nil) -> Int? {
        var best = -1, bd = radius * radius, bz = Float.infinity
        for i in 0..<proj.count {
            let q = proj[i]
            guard q.z > 0 else { continue }
            if let alpha, i < alpha.count, alpha[i] < 0.05 { continue }
            let dx = q.x - p.x, dy = q.y - p.y, e = dx * dx + dy * dy
            if e < bd || (e == bd && q.z < bz) { bd = e; best = i; bz = q.z }
        }
        return best < 0 ? nil : best
    }

    /// Even-odd point in polygon.
    static func inside(_ p: SIMD2<Float>, _ poly: [SIMD2<Float>]) -> Bool {
        guard poly.count > 2 else { return false }
        var inPoly = false
        var b = poly.count - 1
        for a in 0..<poly.count {
            let A = poly[a], B = poly[b]
            if (A.y > p.y) != (B.y > p.y), p.x < (B.x - A.x) * (p.y - A.y) / (B.y - A.y) + A.x { inPoly.toggle() }
            b = a
        }
        return inPoly
    }

    /// Indices of projected points inside a lasso polygon (screen points).
    static func lasso(_ proj: [SIMD3<Float>], _ poly: [SIMD2<Float>]) -> [Int] {
        guard poly.count > 3 else { return [] }
        var lo = SIMD2<Float>(repeating: .infinity), hi = SIMD2<Float>(repeating: -.infinity)
        for q in poly { lo = simd_min(lo, q); hi = simd_max(hi, q) }
        var out: [Int] = []
        for i in 0..<proj.count {
            let q = proj[i]
            guard q.z > 0, q.x >= lo.x, q.x <= hi.x, q.y >= lo.y, q.y <= hi.y else { continue }
            if inside(SIMD2(q.x, q.y), poly) { out.append(i) }
        }
        return out
    }

    /// 10th–90th percentile BPM range of a selection, or nil without BPMs.
    static func bpmRange(_ bpms: [Int]) -> (Int, Int)? {
        let s = bpms.sorted()
        guard !s.isEmpty else { return nil }
        return (s[Int(Double(s.count) * 0.1)], s[min(Int(Double(s.count) * 0.9), s.count - 1)])
    }
}
