import Foundation
import simd

/// A physical camera at one instant: where it is, where it looks, and its lens (full-frame 36 mm sensor width).
struct SVRCameraState: Equatable, Sendable {
    var pos = SIMD3<Float>(0, 1.7, 10)
    var target = SIMD3<Float>(0, 1.6, 0.5)
    /// Focal length in mm (36 mm wide sensor).
    var focal: Float = 28
    /// Aperture f-number.
    var fstop: Float = 2.8
    /// Focus distance in metres; nil = distance to `target`.
    var focus: Float? = nil
    /// Degrees, positive = horizon turns clockwise.
    var roll: Float = 0

    static let sensorWidth: Float = 36

    var focusDistance: Float { max(0.2, focus ?? simd_length(target - pos)) }

    /// (right, up, forward), orthonormal, roll applied.
    var basis: (r: SIMD3<Float>, u: SIMD3<Float>, f: SIMD3<Float>) {
        var f = target - pos
        let l = simd_length(f)
        f = l > 1e-5 ? f / l : SIMD3(0, 0, -1)
        // Looking straight down or up: keep the stage at the top of the frame.
        let worldUp: SIMD3<Float> = abs(f.y) > 0.999 ? SIMD3(0, 0, -1) : SIMD3(0, 1, 0)
        var r = simd_normalize(simd_cross(f, worldUp))
        var u = simd_cross(r, f)
        if roll != 0 {
            let a = roll * .pi / 180, c = cos(a), s = sin(a)
            let r2 = r * c + u * s, u2 = u * c - r * s
            r = r2; u = u2
        }
        return (r, u, f)
    }

    func view() -> simd_float4x4 {
        let b = basis
        return simd_float4x4(rows: [
            SIMD4(b.r.x, b.r.y, b.r.z, -simd_dot(b.r, pos)),
            SIMD4(b.u.x, b.u.y, b.u.z, -simd_dot(b.u, pos)),
            SIMD4(-b.f.x, -b.f.y, -b.f.z, simd_dot(b.f, pos)),
            SIMD4(0, 0, 0, 1),
        ])
    }

    static let near: Float = 0.08, far: Float = 140

    /// Perspective projection for an output of `aspect` (the sensor is cropped top and bottom to fit).
    /// `jitter` shifts the image by that many pixels (sub-pixel anti-aliasing), `size` = output pixels.
    func projection(aspect: Float, jitter: SIMD2<Float> = .zero, size: SIMD2<Float> = SIMD2(1, 1)) -> simd_float4x4 {
        let f = max(focal, 4)
        let x = f / (Self.sensorWidth / 2), y = x * aspect
        let n = Self.near, fa = Self.far
        let z = fa / (n - fa)
        let jx = 2 * jitter.x / size.x, jy = 2 * jitter.y / size.y
        return simd_float4x4(rows: [
            SIMD4(x, 0, jx, 0),
            SIMD4(0, y, jy, 0),
            SIMD4(0, 0, z, z * n),
            SIMD4(0, 0, -1, 0),
        ])
    }

    /// Horizontal field of view in degrees.
    var fovX: Float { 2 * atan(Self.sensorWidth / 2 / max(focal, 4)) * 180 / .pi }

    /// Circle-of-confusion radius in output pixels per unit of |z − focus| / z (thin lens), for `width` pixels.
    func cocScale(width: Float) -> Float {
        let f = focal / 1000, zf = focusDistance
        let aperture = f / max(fstop, 0.7)
        // diameter on the sensor (m) = aperture · f / (zf − f) · |z − zf| / z  → radius in pixels
        return 0.5 * aperture * f / max(zf - f, 0.01) / (Self.sensorWidth / 1000) * width
    }

    static func lerp(_ a: SVRCameraState, _ b: SVRCameraState, _ t: Float) -> SVRCameraState {
        var o = a
        o.pos = a.pos + (b.pos - a.pos) * t
        o.target = a.target + (b.target - a.target) * t
        o.focal = exp(log(a.focal) + (log(b.focal) - log(a.focal)) * t)
        o.fstop = exp(log(a.fstop) + (log(b.fstop) - log(a.fstop)) * t)
        o.focus = a.focusDistance + (b.focusDistance - a.focusDistance) * t
        o.roll = a.roll + (b.roll - a.roll) * t
        return o
    }
}
