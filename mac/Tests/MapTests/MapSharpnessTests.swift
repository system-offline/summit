import AppKit
import simd
import Testing
@testable import Summit

/// [swshell] A star's edge is about one pixel wide at any zoom (it was 14 % of the dot: soft once zoomed in).
@MainActor @Suite struct MapSharpnessTests {
    /// The star's radius and the width of its edge (90 % to 10 % of its brightness), in pixels.
    static func edge(zoom: Float) throws -> (radius: Int, edge: Int) {
        let e = try #require(MapEngine())
        e.setPositions(x: [0, -1, 1, 0, 0], y: [0, 0, 0, -1, 1], xyz: nil, animate: false)
        e.setStyle(colors: Array(repeating: SIMD3<Float>(0.2, 0.9, 0.9), count: 5), alpha: nil, sizes: Array(repeating: 3, count: 5), animate: false)
        e.resize(sizePt: CGSize(width: 400, height: 400), scale: 2)
        e.fit(animate: false)
        e.centerOn(0, zoom: zoom, animate: false)
        // Outwards from the star's middle.
        let img = try #require(e.renderImage()), rep = NSBitmapImageRep(cgImage: img)
        let v = (img.width / 2..<img.width).map { Double(rep.colorAt(x: $0, y: img.height / 2)?.greenComponent ?? 0) }
        let low = v.last ?? 0, top = 0.9
        let a = v.firstIndex { $0 < low + (top - low) * 0.85 } ?? 0, b = v.firstIndex { $0 < low + (top - low) * 0.35 } ?? 0
        return (a, b - a)
    }

    @Test func edgeStaysSharpWhenZoomedIn() throws {
        for z: Float in [1, 4, 12] {
            let r = try Self.edge(zoom: z)
            print("map star at zoom \(z): radius \(r.radius) px, edge \(r.edge) px")
            #expect(r.radius > 2 && r.edge <= 2, "zoom \(z): \(r)")
        }
    }

    /// The background warm-up must not put an old size back over the one set while it ran (the map opened empty).
    @Test func warmUpKeepsTheSizeSetMeanwhile() throws {
        for i in 0..<30 {
            let e = try #require(MapEngine())
            e.setPositions(x: [0, 1], y: [0, 1], xyz: nil, animate: false)
            Thread.sleep(forTimeInterval: Double(i % 6) * 0.001)
            e.resize(sizePt: CGSize(width: 200, height: 100), scale: 2)
            Thread.sleep(forTimeInterval: 0.04)   // the warm-up has ended
            #expect(e.renderImage()?.width == 400, "round \(i)")
        }
    }
}
