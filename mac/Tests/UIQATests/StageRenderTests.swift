import AppKit
import Foundation
import PerformEngine
import simd
import Testing
@testable import Summit

/// [rig] The stage picture, rendered offscreen: beams that fade out instead of ending in a disc, fixtures one can see
/// while they are dark, colors that stay themselves where many beams cross, and what a frame costs.
/// STAGE_DUMP=<dir> writes the pictures.
extension UIQA {
@MainActor @Suite(.serialized) struct StageRenderTests {
    final class Fixed: LightingFrameSource, @unchecked Sendable {
        let venue = VizVenue.builtinMain
        let venueRevision = 1
        let look: @Sendable (Int, VizFixture) -> (SIMD3<Float>, Float)
        init(_ l: @escaping @Sendable (Int, VizFixture) -> (SIMD3<Float>, Float)) { look = l }
        func fill(_ frame: VizFrame, at t: CFTimeInterval) {
            for i in frame.states.indices {
                var s = VizFixtureState(); let (c, k) = look(i, venue.fixtures[i])
                s.color = c; s.intensity = k; frame.states[i] = s
            }
            for i in frame.cells.indices { frame.cells[i] = .zero }
            frame.time = t
        }
    }
    struct Picture {
        let w: Int, h: Int; let px: [UInt8]
        func rgb(_ x: Int, _ y: Int) -> SIMD3<Float> { let i = (y * w + x) * 4; return SIMD3(Float(px[i]), Float(px[i + 1]), Float(px[i + 2])) }
        /// Mean brightness (0-255) of a small block.
        func light(_ x: Int, _ y: Int, _ r: Int = 3) -> Float {
            var s: Float = 0, n: Float = 0
            for yy in max(0, y - r)...min(h - 1, y + r) { for xx in max(0, x - r)...min(w - 1, x + r) { s += rgb(xx, yy).max(); n += 1 } }
            return s / n
        }
    }

    static func render(_ name: String, _ l: @escaping @Sendable (Int, VizFixture) -> (SIMD3<Float>, Float), w: Int = 1200, h: Int = 720) -> (Picture, VizRenderer)? {
        guard let r = VizRenderer() else { return nil }
        r.setSource(Fixed(l)); r.setHaze(1)
        guard let img = r.renderImage(width: w, height: h, sourceTime: 1) else { return nil }
        if let dir = ProcessInfo.processInfo.environment["STAGE_DUMP"] {
            try? NSBitmapImageRep(cgImage: img).representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: "\(dir)/\(name).png"))
        }
        var px = [UInt8](repeating: 0, count: w * h * 4)
        let ctx = CGContext(data: &px, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        ctx.draw(img, in: CGRect(x: 0, y: 0, width: w, height: h))
        return (Picture(w: w, h: h, px: px), r)
    }

    static func pixel(_ p: SIMD3<Float>, _ w: Int, _ h: Int) -> (Int, Int) {
        let a = Float(w) / Float(h)
        let c = VizRenderer.shot(.frontOfHouse, aspect: a).viewProjection(aspect: a) * SIMD4(p, 1)
        return (Int((c.x / c.w * 0.5 + 0.5) * Float(w)), Int((0.5 - c.y / c.w * 0.5) * Float(h)))
    }

    @Test func aBeamFadesOutBelowTheCeiling() throws {
        let wedge = 3
        guard let (p, _) = Self.render("one-wedge", { i, _ in (SIMD3(1, 1, 1), i == wedge ? 1 : 0) }) else { return }
        let f = VizVenue.builtinMain.fixtures[wedge], d = VizScene.defaultAim(f)
        func at(_ y: Float) -> Float { let q = f.pos + d * (y / d.y); let (x, yy) = Self.pixel(q, p.w, p.h); return p.light(x, yy) }
        let low = at(1.2), mid = at(2.6), high = at(4.3)
        print("[stage] beam brightness at 1.2 / 2.6 / 4.3 m: \(low) / \(mid) / \(high)")
        #expect(low > 90, "the beam itself is gone: \(low)")
        #expect(high < 0.45 * mid && high < 0.3 * low, "the beam is cut off, not faded: \(low) \(mid) \(high)")
    }

    @Test func darkFixturesCanBeSeen() throws {
        guard let (p, _) = Self.render("all-dark", { _, _ in (.zero, 0) }) else { return }
        for f in VizVenue.builtinMain.fixtures {
            let bar = f.kind == "bar"
            let (x, y) = Self.pixel(f.pos + SIMD3(0, bar ? 0.55 : 0.07, 0), p.w, p.h)
            let body = p.light(x, y, 1), around = min(p.light(x - 26, y, 1), p.light(x + 26, y, 1))
            if f.id == VizVenue.builtinMain.fixtures[0].id || bar { print("[stage] \(f.name) dark: body \(body), around \(around)") }
            #expect(body >= around + 9, "\(f.name) can't be told from the dark: \(body) vs \(around)")
            #expect(body < 70, "\(f.name) glows while dark: \(body)")
        }
    }

    @Test func crossingBeamsKeepTheirColor() throws {
        guard let (p, _) = Self.render("all-red", { _, _ in (SIMD3(1, 0, 0), 1) }) else { return }
        var worst: Float = 0
        for y in stride(from: 0, to: p.h, by: 3) { for x in stride(from: 0, to: p.w, by: 3) {
            let c = p.rgb(x, y); if c.x > 60 { worst = max(worst, max(c.y, c.z) / c.x) }
        } }
        print("[stage] all red: most green or blue beside red \(worst)")
        #expect(worst < 0.2, "deep red washes out where beams cross: \(worst)")
    }

    /// STAGE_BENCH=1 on the optimized build: every light on (the worst case) and the demo show.
    @Test(.enabled(if: ProcessInfo.processInfo.environment["STAGE_BENCH"] != nil)) func cost() throws {
        for (name, src) in [("all 15 lights full", Fixed { _, _ in (SIMD3(1, 0.3, 0.1), 1) } as LightingFrameSource), ("demo show", VizDemoSource(venue: .builtinMain))] {
            for round in 1...3 {
                guard let r = VizRenderer() else { return }
                r.setSource(src); r.setHaze(1)
                _ = r.benchmark(width: 1828, height: 1100, frames: 60)
                let b = r.benchmark(width: 1828, height: 1100, frames: 400)
                func med(_ a: [Double]) -> Double { a.isEmpty ? 0 : a.sorted()[a.count / 2] }
                func cpu() -> Double { var t = timespec(); clock_gettime(CLOCK_THREAD_CPUTIME_ID, &t); return Double(t.tv_sec) * 1000 + Double(t.tv_nsec) / 1e6 }
                let c0 = cpu(); _ = r.benchmark(width: 1828, height: 1100, frames: 400); let c = (cpu() - c0) / 400
                print(String(format: "[stage-bench] %@ #%d: GPU median %.2f ms, CPU %.3f ms per frame at 1828x1100", name, round, med(b.gpu), c))
            }
        }
    }
}
}
