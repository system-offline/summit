import Foundation
import simd
import Testing
@testable import Summit
@testable import SummitKit

// Map agent: the pure logic behind the Metal map (ported from web core.js / map.js / galaxy.js).

private func space(c: [Int], f: [Int]) -> Space {
    Space(x: c.indices.map { Float($0) }, y: c.indices.map { Float($0 % 3) }, c: c, f: f, xyz: nil)
}

@Suite struct MapTaxonomyTests {
    // family 0 = clusters 0, 1 (split); family 1 = cluster 2 (unsplit)
    let clusters = [Cluster(id: 0, label: nil, family: 0), Cluster(id: 1, label: "Deep", family: 0), Cluster(id: 2, label: nil, family: 1)]
    let families = [Cluster(id: 0, label: "Techno", family: nil), Cluster(id: 1, label: nil, family: nil)]

    @Test func names() {
        let t = MapTaxonomy(clusters: clusters, families: families)
        #expect(t.familyName(0) == "Techno")
        #expect(t.familyName(1) == "Region 2")
        #expect(t.leafName(0) == "Region 1.1")
        #expect(t.leafName(1) == "Deep")
        #expect(t.isSplit(0) && !t.isSplit(1))
        #expect(t.clusterName(1) == "Techno › Deep")
        #expect(t.clusterName(2) == "Region 2")
    }

    @Test func renamesOverride() {
        let t = MapTaxonomy(clusters: clusters, families: families, familyNames: [1: "House"], clusterNames: [0: "Peak"])
        #expect(t.familyName(1) == "House")
        #expect(t.clusterName(0) == "Techno › Peak")
    }

    @Test func genreNames() {
        // tracks 0–5 in cluster 0 (House ×4, Tech House ×2), 6–9 in cluster 1 (Deep House ×3), 10–13 in cluster 2 (Pop ×4)
        let c = [0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2]
        let g: [String?] = ["House", "House", "house", "House", "Tech House", "Tech House", "Deep House", "Deep House", "Deep House", nil,
                            "Pop", "Pop", "Pop", "Pop"]
        let t = MapTaxonomy(clusters: clusters, families: [Cluster(id: 0, label: nil, family: nil), Cluster(id: 1, label: nil, family: nil)],
                            trackClusters: c, trackGenres: g)
        #expect(t.familyName(0) == "House")
        #expect(t.familyName(1) == "Pop")
        #expect(t.leafName(0) == "House · Tech House")
        #expect(t.leafName(1) == "Deep")            // the user's name wins
        #expect(t.clusterName(0) == "House · Tech House")
        #expect(t.clusterName(2) == "Pop")
    }

    @Test func siblingsNeverShareAHue() {
        let t = MapTaxonomy(clusters: clusters, families: families)
        #expect(t.leafColorIndex[0] == 0 && t.leafColorIndex[1] == 1 && t.leafColorIndex[2] == 2)
        #expect(t.leafColor(0) != t.leafColor(1))
        // a family's label colour is its largest (first) sub-cluster's colour
        #expect(t.familyColor(0) == t.leafColor(0))
        #expect(t.familyColor(1) == t.leafColor(2))
        #expect(t.familyHue(1) == MapPalette.color(1))
    }

    @Test func colourModes() {
        let t = MapTaxonomy(clusters: clusters, families: families)
        let sp = space(c: [0, 1, 2], f: [0, 0, 1])
        let tracks = (0..<3).map { Track(id: "t\($0)", artist: "", title: "", bpm: [nil, 100, 140][$0], index: $0) }
        #expect(t.colors(mode: .cluster, space: sp, tracks: tracks) == [t.leafColor(0), t.leafColor(1), t.leafColor(2)])
        #expect(t.colors(mode: .family, space: sp, tracks: tracks) == [t.familyHue(0), t.familyHue(0), t.familyHue(1)])
        let b = t.colors(mode: .bpm, space: sp, tracks: tracks)
        #expect(b[1] == MapPalette.rgb(0x5AA9FF))
        #expect(simd_length(b[2] - MapPalette.rgb(0xFF4D8D)) < 1e-5)
        #expect(b[0] == MapPalette.bpm(120))     // missing BPM counts as 120
    }

    @Test func bpmScale() {
        #expect(MapPalette.scale(MapPalette.bpmStops, 0.45) == MapPalette.rgb(0x3EE6FF))
        #expect(MapPalette.scale(MapPalette.bpmStops, -3) == MapPalette.rgb(0x5AA9FF))
        let mid = MapPalette.scale(MapPalette.bpmStops, 0.6)
        #expect(simd_length(mid - (MapPalette.rgb(0x3EE6FF) + MapPalette.rgb(0xFFD84D)) / 2) < 1e-5)
    }

    @Test func labelLevels() {
        let t = MapTaxonomy(clusters: clusters, families: families)
        let sp = space(c: [0, 0, 1, 2, 2], f: [0, 0, 0, 1, 1])
        let both = MapLabels.specs(space: sp, taxonomy: t, families: true, subs: true, mode: .cluster)
        // families first (by size), then leaves of split families only
        #expect(both.map(\.text) == ["Techno", "Region 2", "Region 1.1", "Deep"])
        #expect(both[0].maxZoom == MapLabels.leafZoom)          // split family hands over to its groups
        #expect(both[1].maxZoom == .infinity)                    // unsplit family always labelled
        #expect(both[2].minZoom == MapLabels.leafZoom)
        let famOnly = MapLabels.specs(space: sp, taxonomy: t, families: true, subs: false, mode: .cluster)
        #expect(famOnly.map(\.text) == ["Techno", "Region 2"] && famOnly.allSatisfy { $0.maxZoom == .infinity })
        let subOnly = MapLabels.specs(space: sp, taxonomy: t, families: false, subs: true, mode: .cluster)
        #expect(Set(subOnly.map(\.text)) == ["Region 2", "Region 1.1", "Deep"] && subOnly.allSatisfy { !$0.big && $0.minZoom == 0 })
        #expect(MapLabels.specs(space: sp, taxonomy: t, families: false, subs: false, mode: .cluster).isEmpty)
        let fam = MapLabels.specs(space: sp, taxonomy: t, families: true, subs: false, mode: .family)
        #expect(fam[0].color == t.familyHue(0))
    }
}

@Suite struct MapGeometryTests {
    @Test func polygonAndLasso() {
        let square: [SIMD2<Float>] = [SIMD2(0, 0), SIMD2(10, 0), SIMD2(10, 10), SIMD2(0, 10)]
        #expect(MapGeometry.inside(SIMD2(5, 5), square))
        #expect(!MapGeometry.inside(SIMD2(15, 5), square))
        let proj: [SIMD3<Float>] = [SIMD3(5, 5, 1), SIMD3(20, 5, 1), SIMD3(2, 8, 1), SIMD3(5, 5, -1)]
        #expect(MapGeometry.lasso(proj, square) == [0, 2])     // behind the camera never selects
        #expect(MapGeometry.lasso(proj, Array(square.prefix(3))).isEmpty)  // too few points
    }

    @Test func picking() {
        let proj: [SIMD3<Float>] = [SIMD3(0, 0, 5), SIMD3(10, 0, 5), SIMD3(3, 0, 2), SIMD3(3, 0, 1)]
        #expect(MapGeometry.pick(proj, at: SIMD2(9, 0), radius: 14) == 1)
        #expect(MapGeometry.pick(proj, at: SIMD2(100, 0), radius: 14) == nil)
        #expect(MapGeometry.pick(proj, at: SIMD2(3, 0), radius: 14) == 3)   // equal distance: the nearer point (3D)
        #expect(MapGeometry.pick(proj, at: SIMD2(3, 0), radius: 14, alpha: [1, 1, 1, 0.01]) == 2)  // invisible points don't pick
    }

    @Test func cameraProjectsTargetToCentre() {
        var cam = MapCamera(); cam.t = SIMD3(3, -2, 0); cam.d = 20
        let vp = MapCamera.projection(aspect: 2) * cam.view
        let p = MapGeometry.project(cam.t, viewProj: vp, size: SIMD2(800, 400))
        #expect(abs(p.x - 400) < 1e-3 && abs(p.y - 200) < 1e-3)
        // a point one world unit right of the target is on the right; up is up (screen y down)
        let r = MapGeometry.project(cam.t + SIMD3(1, 1, 0), viewProj: vp, size: SIMD2(800, 400))
        #expect(r.x > 400 && r.y < 200)
        // worldPerPx: the visible height at the target is 2·d·tan(fov/2)
        let top = MapGeometry.project(cam.t + SIMD3(0, cam.worldPerPx(height: 400) * 200, 0), viewProj: vp, size: SIMD2(800, 400))
        #expect(abs(top.y) < 0.01)
        // tilted and turned (3D): the target stays centred
        cam.ph = 0.95; cam.th = 0.5
        let q = MapGeometry.project(cam.t, viewProj: MapCamera.projection(aspect: 2) * cam.view, size: SIMD2(800, 400))
        #expect(abs(q.x - 400) < 1e-2 && abs(q.y - 200) < 1e-2)
    }

    @Test func fitDistance() {
        var b = MapBounds()
        b.add(SIMD3(-10, -5, 0)); b.add(SIMD3(10, 5, 0))
        let d = b.fitDistance(aspect: 1, padding: 1, threeD: false)
        #expect(abs(d - 20 / (2 * MapCamera.tanHalf)) < 1e-3)   // width-limited at aspect 1
        let wide = b.fitDistance(aspect: 4, padding: 1, threeD: false)
        #expect(abs(wide - 10 / (2 * MapCamera.tanHalf)) < 1e-3) // height-limited
        #expect(b.center == SIMD3(0, 0, 0))
    }

    @Test func easing() {
        #expect(MapGeometry.ease(0) == 0 && MapGeometry.ease(1) == 1 && MapGeometry.ease(2) == 1)
        #expect(MapGeometry.ease(0.5) > 0.5)
        #expect(MapGeometry.bpmRange([120, 124, 128, 130, 140, 100, 110, 125, 126, 127])! == (110, 140))
        #expect(MapGeometry.bpmRange([]) == nil)
    }
}
