import Foundation
import simd

/// GPU vertex (32 bytes, matches `VVertex` in VizShaders).
struct VizVertex {
    var px: Float, py: Float, pz: Float
    var nx: Float, ny: Float, nz: Float
    var obj: UInt16
    var mat: UInt16
    var emit: Int32
}

/// Surface materials (index into the shader's table).
enum VizMat: UInt16 {
    case floor = 0, wall, ceiling, truss, body, booth, lens, grill, ledFrame
}

/// A cone light carried by a fixture, in the fixture object's local space.
struct VizLightSlot {
    var fixture: Int
    /// Object whose transform places it (the fixture body, or a mover's head).
    var object: Int
    var localPos: SIMD3<Float>
    var localDir: SIMD3<Float>
    /// Default half-angle (radians); a zoom override replaces it.
    var halfAngle: Float
    /// Colour cells averaged for this light (bars: a quarter of the bar).
    var cellLo: Int, cellHi: Int
    /// How much it lights haze vs surfaces (wide washes glow less in haze than tight beams).
    var haze: Float
    var surface: Float
    /// Derby: rotates about the object's y axis at this rate (rad/s), with this phase.
    var spin: Float = 0
    var spinPhase: Float = 0
    /// Lens sprite size (m) at full intensity; 0 = none.
    var glow: Float
    /// Where the beam edge starts fading (0.8 crisp spot … 0 soft wash).
    var soft: Float = 0.8
}

/// Emissive geometry: a lens or a bar segment, lit by a fixture cell.
struct VizEmitter {
    var fixture: Int
    var cell: Int
    var gain: Float
}

/// Static geometry for a venue: the room, truss, booth and every fixture's body, plus where its lights and emissive
/// parts are. Built once per venue (CPU, ~1 ms); per frame only transforms, emitter colours and lights change.
struct VizScene {
    var vertices: [VizVertex] = []
    var indices: [UInt32] = []
    /// Rest transform of each object (object 0 = the room). Movers' heads get their pan/tilt applied per frame.
    var objects: [simd_float4x4] = [matrix_identity_float4x4]
    var fixtureObject: [Int] = []
    /// Mover heads: fixture → (head object, transform of the yoke pivot in the base object).
    var heads: [Int: (object: Int, pivot: simd_float4x4)] = [:]
    var lights: [VizLightSlot] = []
    var emitters: [VizEmitter] = []
    /// Plan-view footprint per fixture (centre, radius).
    var footprints: [(SIMD3<Float>, Float)] = []
    var bounds: (min: SIMD3<Float>, max: SIMD3<Float>) = (SIMD3(-9, 0, -3), SIMD3(9, 4.6, 16))

    static let roomHalfWidth: Float = 9, backWall: Float = -3.2, frontEdge: Float = 16, ceiling: Float = 4.8

    init(venue: VizVenue) {
        buildRoom()
        for (i, f) in venue.fixtures.enumerated() { addFixture(i, f) }
    }

    // MARK: primitives

    private mutating func quad(_ a: SIMD3<Float>, _ b: SIMD3<Float>, _ c: SIMD3<Float>, _ d: SIMD3<Float>,
                               obj: Int, mat: VizMat, emit: Int32 = -1) {
        // a b c d counter-clockwise seen from the front.
        let n = simd_normalize(simd_cross(b - a, c - a))
        let base = UInt32(vertices.count)
        for p in [a, b, c, d] {
            vertices.append(VizVertex(px: p.x, py: p.y, pz: p.z, nx: n.x, ny: n.y, nz: n.z,
                                      obj: UInt16(obj), mat: mat.rawValue, emit: emit))
        }
        indices += [base, base + 1, base + 2, base, base + 2, base + 3]
    }

    /// Box from centre, half extents and orientation (columns = local axes).
    private mutating func box(_ c: SIMD3<Float>, _ h: SIMD3<Float>, _ r: simd_float3x3 = matrix_identity_float3x3,
                              obj: Int, mat: VizMat, skip: Set<Int> = []) {
        func p(_ x: Float, _ y: Float, _ z: Float) -> SIMD3<Float> { c + r * SIMD3(x * h.x, y * h.y, z * h.z) }
        let faces: [[SIMD3<Float>]] = [
            [p(-1, -1, 1), p(1, -1, 1), p(1, 1, 1), p(-1, 1, 1)],      // +z
            [p(1, -1, -1), p(-1, -1, -1), p(-1, 1, -1), p(1, 1, -1)],  // -z
            [p(1, -1, 1), p(1, -1, -1), p(1, 1, -1), p(1, 1, 1)],      // +x
            [p(-1, -1, -1), p(-1, -1, 1), p(-1, 1, 1), p(-1, 1, -1)],  // -x
            [p(-1, 1, 1), p(1, 1, 1), p(1, 1, -1), p(-1, 1, -1)],      // +y
            [p(-1, -1, -1), p(1, -1, -1), p(1, -1, 1), p(-1, -1, 1)],  // -y
        ]
        for (k, f) in faces.enumerated() where !skip.contains(k) { quad(f[0], f[1], f[2], f[3], obj: obj, mat: mat) }
    }

    /// A tube-like square member from a to b.
    private mutating func member(_ a: SIMD3<Float>, _ b: SIMD3<Float>, _ t: Float, obj: Int, mat: VizMat) {
        let ax = b - a, len = simd_length(ax)
        guard len > 1e-4 else { return }
        let y = ax / len
        let helper: SIMD3<Float> = abs(y.y) < 0.9 ? SIMD3(0, 1, 0) : SIMD3(1, 0, 0)
        let x = simd_normalize(simd_cross(helper, y)), z = simd_cross(x, y)
        box((a + b) / 2, SIMD3(t, len / 2, t), simd_float3x3(columns: (x, y, z)), obj: obj, mat: mat)
    }

    /// Square box truss (0.29 m) from a to b with zig-zag lacing.
    private mutating func truss(_ a: SIMD3<Float>, _ b: SIMD3<Float>) {
        let ax = b - a, len = simd_length(ax), y = ax / len
        let helper: SIMD3<Float> = abs(y.y) < 0.9 ? SIMD3(0, 1, 0) : SIMD3(0, 0, 1)
        let u = simd_normalize(simd_cross(helper, y)), v = simd_cross(y, u)
        let w: Float = 0.145
        let uw: SIMD3<Float> = u * w, vw: SIMD3<Float> = v * w
        let corners: [SIMD3<Float>] = [uw + vw, vw - uw, -uw - vw, uw - vw]
        for c in corners { member(a + c, b + c, 0.022, obj: 0, mat: .truss) }
        let steps = max(1, Int(len / 0.5))
        for k in 0..<4 {
            let c0 = corners[k], c1 = corners[(k + 1) % 4]
            for s in 0..<steps {
                let f0: Float = Float(s) / Float(steps), f1: Float = Float(s + 1) / Float(steps)
                let p0: SIMD3<Float> = a + ax * f0, p1: SIMD3<Float> = a + ax * f1
                let even = s % 2 == 0
                let from: SIMD3<Float> = p0 + (even ? c0 : c1), to: SIMD3<Float> = p1 + (even ? c1 : c0)
                member(from, to, 0.009, obj: 0, mat: .truss)
            }
        }
    }

    // MARK: room

    private mutating func buildRoom() {
        let W = Self.roomHalfWidth, B = Self.backWall, F = Self.frontEdge, H = Self.ceiling
        // floor (normal +y), back wall (+z), side walls (inward), ceiling (−y). Back faces are culled, so from
        // outside (plan view, high orbit) walls and ceiling disappear like a doll's house.
        quad(SIMD3(-W, 0, F), SIMD3(W, 0, F), SIMD3(W, 0, B), SIMD3(-W, 0, B), obj: 0, mat: .floor)
        quad(SIMD3(-W, 0, B), SIMD3(W, 0, B), SIMD3(W, H, B), SIMD3(-W, H, B), obj: 0, mat: .wall)
        quad(SIMD3(-W, 0, F), SIMD3(-W, 0, B), SIMD3(-W, H, B), SIMD3(-W, H, F), obj: 0, mat: .wall)
        quad(SIMD3(W, 0, B), SIMD3(W, 0, F), SIMD3(W, H, F), SIMD3(W, H, B), obj: 0, mat: .wall)
        quad(SIMD3(-W, H, B), SIMD3(W, H, B), SIMD3(W, H, F), SIMD3(-W, H, F), obj: 0, mat: .ceiling)
        // DJ booth: riser + desk + two players and a mixer on top.
        box(SIMD3(0, 0.1, -1.55), SIMD3(2.2, 0.1, 1.2), obj: 0, mat: .booth)
        box(SIMD3(0, 0.62, -1.05), SIMD3(1.3, 0.42, 0.42), obj: 0, mat: .booth)
        for x: Float in [-0.62, 0, 0.62] {
            box(SIMD3(x, 1.08, -1.05), SIMD3(x == 0 ? 0.2 : 0.24, 0.04, 0.22), obj: 0, mat: .body)
        }
        // Speaker stacks.
        for x: Float in [-6.4, 6.4] {
            box(SIMD3(x, 0.35, -1.6), SIMD3(0.5, 0.35, 0.45), obj: 0, mat: .grill)
            box(SIMD3(x, 1.25, -1.6), SIMD3(0.36, 0.55, 0.4), obj: 0, mat: .grill)
        }
        // Ground-supported truss: two towers and a span across the stage.
        let y: Float = 4.0, z: Float = 0.9
        truss(SIMD3(-6.2, 0.02, z), SIMD3(-6.2, y, z))
        truss(SIMD3(6.2, 0.02, z), SIMD3(6.2, y, z))
        truss(SIMD3(-6.35, y, z), SIMD3(6.35, y, z))
        for x: Float in [-6.2, 6.2] { box(SIMD3(x, 0.01, z), SIMD3(0.4, 0.01, 0.4), obj: 0, mat: .truss) }
    }

    // MARK: fixtures

    static func defaultAim(_ f: VizFixture) -> SIMD3<Float> {
        if let a = f.aim, a.count == 3, simd_length(SIMD3(a[0], a[1], a[2])) > 0.01 {
            return simd_normalize(SIMD3(a[0], a[1], a[2]))
        }
        let p = f.pos
        switch f.kind {
        case "bar": return SIMD3(0, 0, 1)
        case "mover", "effect": return isTruss(f) ? SIMD3(0, -1, 0) : SIMD3(0, 1, 0)
        default:
            // Uplighters: up, leaning back over the booth, fanned out towards the sides.
            return simd_normalize(SIMD3(p.x * 0.045, 1, -0.32))
        }
    }

    static func isTruss(_ f: VizFixture) -> Bool { f.mount == "truss" || (f.mount == nil && f.pos.y > 2) }

    private mutating func addFixture(_ i: Int, _ f: VizFixture) {
        let obj = objects.count
        let p = f.pos
        objects.append(matrix_float4x4(translation: p))
        fixtureObject.append(obj)
        let half = (f.beam_angle ?? 0) > 0 ? f.beam_angle! * .pi / 360 : 0
        switch f.kind {
        case "bar": addBar(i, f, obj)
        case "mover": addMover(i, f, obj, half: half > 0 ? half : 7 * .pi / 180)
        case "effect": addDerby(i, f, obj)
        default: addWedge(i, f, obj, half: half > 0 ? half : 15 * .pi / 180)
        }
    }

    /// Rockwedge: a low wedge on the floor whose sloped face (with the LED lens) faces the aim.
    private mutating func addWedge(_ i: Int, _ f: VizFixture, _ obj: Int, half: Float) {
        let aim = Self.defaultAim(f)
        let hx: Float = 0.15, hz: Float = 0.12, hc: Float = 0.13
        // Rotate the footprint so the wedge faces where it points (yaw from the aim's horizontal part).
        let yaw = atan2(aim.x, aim.z)
        let rot = simd_float3x3(simd_quatf(angle: yaw + .pi, axis: SIMD3(0, 1, 0)))
        let n = aim
        func top(_ x: Float, _ z: Float) -> SIMD3<Float> {
            let q = rot * SIMD3(x, 0, z)
            // plane through (0, hc, 0) with normal n: n·(q + y·up − c) = 0
            let y = n.y > 0.2 ? hc - (n.x * q.x + n.z * q.z) / n.y : hc
            return SIMD3(q.x, max(0.04, y), q.z)
        }
        func bot(_ x: Float, _ z: Float) -> SIMD3<Float> { rot * SIMD3(x, 0.005, z) }
        let t = [top(-hx, hz), top(hx, hz), top(hx, -hz), top(-hx, -hz)]
        let b = [bot(-hx, hz), bot(hx, hz), bot(hx, -hz), bot(-hx, -hz)]
        quad(t[0], t[1], t[2], t[3], obj: obj, mat: .body)
        quad(b[3], b[2], b[1], b[0], obj: obj, mat: .body)
        for k in 0..<4 {
            let k2 = (k + 1) % 4
            quad(b[k], b[k2], t[k2], t[k], obj: obj, mat: .body)
        }
        // Lens: an inset panel on the sloped face, emissive.
        let c = SIMD3<Float>(0, hc, 0) + n * 0.004
        let ex = simd_normalize(rot * SIMD3(1, 0, 0) - n * simd_dot(rot * SIMD3(1, 0, 0), n))
        let ey = simd_cross(n, ex)
        let lx: Float = 0.115, ly: Float = 0.085
        let e = Int32(emitters.count)
        emitters.append(VizEmitter(fixture: i, cell: 0, gain: 1))
        quad(c - ex * lx - ey * ly, c + ex * lx - ey * ly, c + ex * lx + ey * ly, c - ex * lx + ey * ly, obj: obj, mat: .lens, emit: e)
        lights.append(VizLightSlot(fixture: i, object: obj, localPos: c + n * 0.01, localDir: n, halfAngle: half,
                                   cellLo: 0, cellHi: 0, haze: 1, surface: 1, glow: 0.55))
        footprints.append((f.pos, 0.28))
    }

    /// LED bar standing on a foot, its LED strip facing the aim (default: the audience). 28 visible segments.
    private mutating func addBar(_ i: Int, _ f: VizFixture, _ obj: Int) {
        let aim = Self.defaultAim(f)
        let yaw = atan2(aim.x, aim.z)
        let r = simd_float3x3(simd_quatf(angle: yaw, axis: SIMD3(0, 1, 0)))
        let len: Float = 1.0, y0: Float = 0.06
        box(SIMD3(0, 0.015, 0), SIMD3(0.12, 0.015, 0.09), r, obj: obj, mat: .body)
        box(SIMD3(0, y0 + len / 2, -0.012), SIMD3(0.028, len / 2, 0.03), r, obj: obj, mat: .body)
        let cells = f.cellCount
        let segs = cells > 1 ? cells * max(1, 28 / cells) : 28  // [pixels] whole segments per cell
        let segH = len / Float(segs)
        let zf: Float = 0.0185
        for s in 0..<segs {
            let ya = y0 + Float(s) * segH + segH * 0.1, yb = y0 + Float(s + 1) * segH - segH * 0.1
            let cell = min(cells - 1, s * cells / segs)
            let e = Int32(emitters.count)
            emitters.append(VizEmitter(fixture: i, cell: cell, gain: 1.6))
            quad(r * SIMD3(-0.02, ya, zf), r * SIMD3(0.02, ya, zf), r * SIMD3(0.02, yb, zf), r * SIMD3(-0.02, yb, zf),
                 obj: obj, mat: .lens, emit: e)
        }
        // Two soft wash lights (lower / upper half of the cells), set a little behind the strip so the floor pool
        // reads as one wide wash from a line source rather than stacked spots.
        for q in 0..<2 {
            let y = y0 + len * (Float(q) + 0.5) / 2
            let lo = q * cells / 2, hi = max(lo, (q + 1) * cells / 2 - 1)
            lights.append(VizLightSlot(fixture: i, object: obj, localPos: r * SIMD3(0, y, -0.25), localDir: r * simd_normalize(SIMD3(0, 0.08, 1)),
                                       halfAngle: 62 * .pi / 180, cellLo: min(lo, cells - 1), cellHi: min(hi, cells - 1),
                                       haze: 0.02, surface: 0.6, glow: 0, soft: 0.05))
        }
        footprints.append((f.pos, 0.22))
    }

    /// Moving head: base, yoke, and a head that pans/tilts per frame (object `obj + 1`).
    private mutating func addMover(_ i: Int, _ f: VizFixture, _ obj: Int, half: Float) {
        let flip = Self.isTruss(f)
        let base = flip ? simd_float3x3(simd_quatf(angle: .pi, axis: SIMD3(1, 0, 0))) : matrix_identity_float3x3
        box(base * SIMD3(0, 0.07, 0), SIMD3(0.16, 0.07, 0.13), base, obj: obj, mat: .body)
        let head = objects.count
        let pivot = matrix_float4x4(translation: base * SIMD3(0, 0.3, 0)) * matrix_float4x4(simd_quatf(base))
        objects.append(objects[obj] * pivot)
        heads[i] = (head, pivot)
        // Yoke arms move with pan: put them on the head object too, below the tilt axis is fine visually.
        box(SIMD3(0, -0.02, 0), SIMD3(0.12, 0.1, 0.1), obj: head, mat: .body)
        box(SIMD3(0, 0.1, 0), SIMD3(0.065, 0.065, 0.065), obj: head, mat: .body)
        let e = Int32(emitters.count)
        emitters.append(VizEmitter(fixture: i, cell: 0, gain: 1.4))
        let c = SIMD3<Float>(0, 0.167, 0)
        quad(c + SIMD3(-0.05, 0, 0.05), c + SIMD3(0.05, 0, 0.05), c + SIMD3(0.05, 0, -0.05), c + SIMD3(-0.05, 0, -0.05),
             obj: head, mat: .lens, emit: e)
        lights.append(VizLightSlot(fixture: i, object: head, localPos: c + SIMD3(0, 0.01, 0), localDir: SIMD3(0, 1, 0),
                                   halfAngle: half, cellLo: 0, cellHi: 0, haze: 1.4, surface: 1, glow: 0.35))
        footprints.append((f.pos, 0.25))
    }

    /// Derby / flower effect: a box with a dome throwing six narrow beams that turn slowly.
    private mutating func addDerby(_ i: Int, _ f: VizFixture, _ obj: Int) {
        let flip = Self.isTruss(f)
        let up: SIMD3<Float> = flip ? SIMD3(0, -1, 0) : SIMD3(0, 1, 0)
        box(up * 0.08, SIMD3(0.16, 0.08, 0.14), obj: obj, mat: .body)
        let e = Int32(emitters.count)
        emitters.append(VizEmitter(fixture: i, cell: 0, gain: 1.2))
        let c = up * 0.165
        quad(c + SIMD3(-0.07, 0, 0.07), c + SIMD3(0.07, 0, 0.07), c + SIMD3(0.07, 0, -0.07), c + SIMD3(-0.07, 0, -0.07),
             obj: obj, mat: .lens, emit: e)
        let cells = f.cellCount
        for k in 0..<6 {
            let a = Float(k) / 6 * 2 * .pi
            let d = simd_normalize(up + SIMD3(cos(a), 0, sin(a)) * 0.75)
            lights.append(VizLightSlot(fixture: i, object: obj, localPos: c, localDir: d, halfAngle: 3 * .pi / 180,
                                       cellLo: k % cells, cellHi: k % cells, haze: 1.5, surface: 0.6,
                                       spin: 0.7, spinPhase: a, glow: k == 0 ? 0.3 : 0))
        }
        footprints.append((f.pos, 0.22))
    }
}

extension matrix_float4x4 {
    init(translation t: SIMD3<Float>) {
        self = matrix_identity_float4x4
        columns.3 = SIMD4(t, 1)
    }
}
