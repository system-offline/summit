import Foundation
import simd

/// The audience: a few hundred low-polygon figures drawn with instancing and animated in the vertex shader (bounce
/// on the beat, sway, arms up when the music's energy passes each person's own threshold). Built once per renderer
/// from a seed; nothing about it changes between runs.
struct SVRCrowd {
    /// 32 bytes, matches `CVertex` in SVRShaders.
    struct Vertex {
        var px: Float, py: Float, pz: Float
        var nx: Float, ny: Float, nz: Float
        var part: Float
        var pad: Float = 0
    }

    /// 32 bytes, matches `CInstance`.
    struct Instance {
        var posYaw: SIMD4<Float>
        var p: SIMD4<Float>
    }

    var vertices: [Vertex] = []
    var indices: [UInt32] = []
    var instances: [Instance] = []

    /// Where the audience stands (metres).
    static let area = (x: Float(-7)...Float(7), z: Float(3.6)...Float(14.5))

    init(seed: UInt32, density: Float, venue: VizVenue) {
        buildFigure()
        guard density > 0.01 else { return }
        var rng = SVRRandom(seed: seed &* 2654435761 &+ 97)
        let spacingX: Float = 0.66, spacingZ: Float = 0.7
        var z = Self.area.z.lowerBound
        var row = 0
        while z <= Self.area.z.upperBound {
            var x = Self.area.x.lowerBound + (row % 2 == 0 ? 0 : spacingX / 2)
            // the front rows are packed, the back thins out
            let depth = (z - Self.area.z.lowerBound) / (Self.area.z.upperBound - Self.area.z.lowerBound)
            let keep = density * (0.94 - 0.45 * depth * depth)
            while x <= Self.area.x.upperBound {
                let r = rng.next(), jx = rng.next() - 0.5, jz = rng.next() - 0.5
                let h = rng.next(), ph = rng.next(), thr = rng.next(), sh = rng.next(), yaw = rng.next() - 0.5
                if r < keep {
                    let px = x + jx * 0.34, pz = z + jz * 0.36
                    // nobody stands on a fixture or a truss tower
                    let blocked = venue.fixtures.contains { f in
                        let p = f.pos
                        return p.y < 1 && abs(p.x - px) < 0.45 && abs(p.z - pz) < 0.45
                    }
                    if !blocked {
                        // face the booth, with a little variety
                        let facing = atan2(px * 0.25, pz + 1.0) + yaw * 0.5
                        instances.append(Instance(posYaw: SIMD4(px, 0, pz, facing),
                                                  p: SIMD4(0.9 + 0.2 * h, ph, 0.5 + 1.5 * thr * thr + 0.2 * thr, sh)))
                    }
                }
                x += spacingX
            }
            z += spacingZ
            row += 1
        }
        // the DJ, behind the desk, facing the room
        instances.append(Instance(posYaw: SIMD4(0.1, 0.2, -1.62, .pi), p: SIMD4(1.02, 0.31, 0.78, 0.4)))
    }

    // MARK: figure (1.75 m, facing −z, feet at the origin)

    private mutating func tube(_ a: SIMD3<Float>, _ b: SIMD3<Float>, _ ra: SIMD2<Float>, _ rb: SIMD2<Float>, part: Float, sides: Int = 8, capTop: Bool = true) {
        // elliptical cross-section in x/z, axis roughly along y
        let base = UInt32(vertices.count)
        for ring in 0..<2 {
            let c = ring == 0 ? a : b, r = ring == 0 ? ra : rb
            for s in 0..<sides {
                let th = Float(s) / Float(sides) * 2 * .pi
                let n = simd_normalize(SIMD3(cos(th) / max(r.x, 1e-3), 0, sin(th) / max(r.y, 1e-3)))
                let p = c + SIMD3(cos(th) * r.x, 0, sin(th) * r.y)
                vertices.append(Vertex(px: p.x, py: p.y, pz: p.z, nx: n.x, ny: n.y, nz: n.z, part: part))
            }
        }
        for s in 0..<sides {
            let s2 = (s + 1) % sides
            let i0 = base + UInt32(s), i1 = base + UInt32(s2), j0 = base + UInt32(sides + s), j1 = base + UInt32(sides + s2)
            indices += [i0, j0, i1, i1, j0, j1]
        }
        if capTop {
            for ring in 0..<2 {
                let c = ring == 0 ? a : b, r = ring == 0 ? ra : rb
                let ny: Float = (ring == 0) == (a.y < b.y) ? -1 : 1
                let cb = UInt32(vertices.count)
                vertices.append(Vertex(px: c.x, py: c.y, pz: c.z, nx: 0, ny: ny, nz: 0, part: part))
                for s in 0..<sides {
                    let th = Float(s) / Float(sides) * 2 * .pi
                    let p = c + SIMD3(cos(th) * r.x, 0, sin(th) * r.y)
                    vertices.append(Vertex(px: p.x, py: p.y, pz: p.z, nx: 0, ny: ny, nz: 0, part: part))
                }
                for s in 0..<sides {
                    indices += [cb, cb + 1 + UInt32(s), cb + 1 + UInt32((s + 1) % sides)]
                }
            }
        }
    }

    private mutating func sphere(_ c: SIMD3<Float>, _ r: SIMD3<Float>, part: Float, seg: Int = 10, rings: Int = 7) {
        let base = UInt32(vertices.count)
        for i in 0...rings {
            let v = Float(i) / Float(rings) * .pi
            for j in 0..<seg {
                let th = Float(j) / Float(seg) * 2 * .pi
                let n = SIMD3(sin(v) * cos(th), cos(v), sin(v) * sin(th))
                let p = c + n * r
                vertices.append(Vertex(px: p.x, py: p.y, pz: p.z, nx: n.x, ny: n.y, nz: n.z, part: part))
            }
        }
        for i in 0..<rings {
            for j in 0..<seg {
                let j2 = (j + 1) % seg
                let a = base + UInt32(i * seg + j), b = base + UInt32(i * seg + j2)
                let c2 = base + UInt32((i + 1) * seg + j), d = base + UInt32((i + 1) * seg + j2)
                indices += [a, b, c2, b, d, c2]
            }
        }
    }

    private mutating func buildFigure() {
        // legs
        for side: Float in [-1, 1] {
            tube(SIMD3(side * 0.085, 0, 0), SIMD3(side * 0.095, 0.88, 0), SIMD2(0.06, 0.07), SIMD2(0.085, 0.095), part: 0)
        }
        // hips → chest → shoulders
        tube(SIMD3(0, 0.84, 0), SIMD3(0, 1.12, 0), SIMD2(0.165, 0.105), SIMD2(0.15, 0.1), part: 0)
        tube(SIMD3(0, 1.12, 0), SIMD3(0, 1.36, 0), SIMD2(0.15, 0.1), SIMD2(0.185, 0.108), part: 0, capTop: false)
        tube(SIMD3(0, 1.36, 0), SIMD3(0, 1.44, 0), SIMD2(0.185, 0.108), SIMD2(0.16, 0.1), part: 0, capTop: false)
        tube(SIMD3(0, 1.44, 0), SIMD3(0, 1.5, 0), SIMD2(0.16, 0.1), SIMD2(0.06, 0.06), part: 0)
        // neck and head
        tube(SIMD3(0, 1.48, 0), SIMD3(0, 1.58, -0.005), SIMD2(0.048, 0.05), SIMD2(0.046, 0.048), part: 3, capTop: false)
        sphere(SIMD3(0, 1.655, -0.01), SIMD3(0.092, 0.115, 0.102), part: 3)
        // arms hang from the shoulders (the shader swings them up)
        for (side, part) in [(Float(-1), Float(1)), (Float(1), Float(2))] {
            sphere(SIMD3(side * 0.205, 1.42, 0), SIMD3(0.06, 0.055, 0.06), part: part, seg: 8, rings: 5)
            tube(SIMD3(side * 0.215, 1.43, 0), SIMD3(side * 0.245, 1.13, 0.01), SIMD2(0.046, 0.048), SIMD2(0.038, 0.04), part: part)
            tube(SIMD3(side * 0.245, 1.13, 0.01), SIMD3(side * 0.235, 0.87, -0.06), SIMD2(0.038, 0.04), SIMD2(0.028, 0.03), part: part)
            sphere(SIMD3(side * 0.232, 0.81, -0.07), SIMD3(0.033, 0.065, 0.04), part: part, seg: 6, rings: 4)
        }
    }
}

/// Small deterministic generator (PCG-style) for scene dressing.
struct SVRRandom {
    var state: UInt64
    init(seed: UInt32) { state = UInt64(seed) &* 6364136223846793005 &+ 1442695040888963407 }
    /// 0…1
    mutating func next() -> Float {
        state = state &* 6364136223846793005 &+ 1442695040888963407
        let x = UInt32(truncatingIfNeeded: (state >> 33) ^ (state >> 17))
        return Float(x & 0xFFFFFF) / Float(0x1000000)
    }
}
