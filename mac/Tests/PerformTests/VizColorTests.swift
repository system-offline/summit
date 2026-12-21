import CoreGraphics
import ImageIO
import Foundation
import Metal
import simd
import Testing
@testable import Summit

/// [redfix] The stage shows a saturated fixture colour as that colour: pure red reads red, not pink (no white or
/// blue creeping in through tone mapping, bloom, haze or the DMX → light conversion).
@Suite struct VizColorTests {
    final class Solid: LightingFrameSource, @unchecked Sendable {
        let venue = VizVenue.builtinMain
        let venueRevision = 1
        let st: VizFixtureState
        init(_ rgbwau: [Float]) {
            var s = VizFixtureState()
            s.color = SIMD3(rgbwau[0], rgbwau[1], rgbwau[2]) / 255
            s.white = rgbwau[3] / 255; s.amber = rgbwau[4] / 255; s.uv = rgbwau[5] / 255
            s.intensity = 1
            st = s
        }
        func fill(_ frame: VizFrame, at t: CFTimeInterval) {
            for i in frame.states.indices { frame.states[i] = st }
            for i in frame.cells.indices { frame.cells[i] = .zero }
            frame.time = t
        }
    }

    /// Mean colour (0…255) of the lit pixels, and the share of lit pixels that look pink/white (green or blue above
    /// `tint` of red) for a red rig.
    static func render(_ c: [Float]) -> (mean: SIMD3<Float>, tinted: Float, lit: Int)? {
        guard let r = VizRenderer() else { return nil }
        r.setSource(Solid(c))
        r.setHaze(1)
        guard let img = r.renderImage(width: 640, height: 360, sourceTime: 1) else { return nil }
        if let dir = ProcessInfo.processInfo.environment["VIZ_COLOR_DUMP"],
           let dst = CGImageDestinationCreateWithURL(URL(fileURLWithPath: dir + "/viz-\(c.map { Int($0) }).png") as CFURL, "public.png" as CFString, 1, nil) {
            CGImageDestinationAddImage(dst, img, nil); CGImageDestinationFinalize(dst)
        }
        let w = img.width, h = img.height
        var px = [UInt8](repeating: 0, count: w * h * 4)
        let ctx = CGContext(data: &px, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                            space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        ctx.draw(img, in: CGRect(x: 0, y: 0, width: w, height: h))
        var sum = SIMD3<Float>(0, 0, 0), n = 0, tinted = 0
        for i in stride(from: 0, to: px.count, by: 4) {
            let p = SIMD3(Float(px[i]), Float(px[i + 1]), Float(px[i + 2]))
            guard p.max() > 150 else { continue }   // the bright parts: where a clipping channel lets the others catch up
            n += 1; sum += p
            let lead = p.max()
            let others = p.sum() - lead - p.min()   // the middle channel
            if others > 0.35 * lead { tinted += 1 }
        }
        return (n > 0 ? sum / Float(n) : .zero, Float(tinted) / Float(max(n, 1)), n)
    }

    @Test func pureRedStaysRed() throws {
        guard let res = Self.render([255, 0, 0, 0, 0, 0]) else { return }   // no Metal device (CI): skip
        print("viz red: mean \(res.mean) tinted \(res.tinted) lit \(res.lit)")
        #expect(res.lit > 2000)
        #expect(res.mean.y < 0.12 * res.mean.x && res.mean.z < 0.12 * res.mean.x, "red rig reads \(res.mean)")
        #expect(res.tinted < 0.03, "pink/white pixels in a red rig: \(res.tinted)")
    }

    @Test func crimsonAndBlueStaySaturated() throws {
        // blood red's crimson (a touch of blue on the wedges) must not turn magenta when the red channel clips
        guard let cr = Self.render([255, 0, 22, 0, 0, 0]) else { return }
        print("viz crimson: mean \(cr.mean) tinted \(cr.tinted)")
        #expect(cr.mean.z < 0.3 * cr.mean.x && cr.mean.y < 0.12 * cr.mean.x, "crimson reads \(cr.mean)")
        guard let cg = Self.render([40, 0, 255, 0, 0, 200]) else { return }   // congo (with UV)
        print("viz congo: mean \(cg.mean) tinted \(cg.tinted)")
        #expect(cg.mean.y < 0.15 * cg.mean.z && cg.mean.x < 0.6 * cg.mean.z, "congo reads \(cg.mean)")
    }
}
