import Foundation
import simd

/// Orbit camera around a target. yaw 0 looks from the audience (+z) towards the stage; pitch up from the floor.
/// The plan view is the same camera at pitch 90° with a near-zero field of view (a dolly zoom), so switching between
/// 3D and plan animates smoothly instead of cutting.
struct VizCameraPose: Equatable, Sendable {
    var target = SIMD3<Float>(0, 1.4, 0.4)
    var yaw: Float = 0
    var pitch: Float = 0.16
    /// Height of the view at the target (metres): zoom.
    var span: Float = 7
    /// 0 = perspective (50° fov), 1 = plan (orthographic-looking).
    var plan: Float = 0

    static let frontOfHouse = VizCameraPose(target: SIMD3(0, 1.8, 0.2), yaw: 0, pitch: 0.1, span: 8.6, plan: 0)
    static let top = VizCameraPose(target: SIMD3(0, 0.6, 0.9), yaw: 0.22, pitch: 0.82, span: 11.5, plan: 0)
    static let dj = VizCameraPose(target: SIMD3(0, 0.5, 6.5), yaw: .pi, pitch: 0.2, span: 7.6, plan: 0)
    static let side = VizCameraPose(target: SIMD3(0, 1.6, 0.6), yaw: 0.95, pitch: 0.22, span: 7.2, plan: 0)
    static let planView = VizCameraPose(target: SIMD3(0, 0, 0.9), yaw: 0, pitch: .pi / 2 - 0.0005, span: 10, plan: 1)

    var fov: Float { 0.87 * (1 - plan) + 0.012 * plan }  // radians
    var distance: Float { span / (2 * tan(fov / 2)) }

    var eye: SIMD3<Float> {
        let d = distance
        return target + d * SIMD3(cos(pitch) * sin(yaw), sin(pitch), cos(pitch) * cos(yaw))
    }

    var right: SIMD3<Float> { SIMD3(cos(yaw), 0, -sin(yaw)) }
    var forward: SIMD3<Float> { simd_normalize(target - eye) }
    var up: SIMD3<Float> { simd_normalize(simd_cross(right, forward)) }

    func view() -> simd_float4x4 {
        let f = forward, r = right, u = simd_cross(r, f)
        let e = eye
        return simd_float4x4(rows: [
            SIMD4(r.x, r.y, r.z, -simd_dot(r, e)),
            SIMD4(u.x, u.y, u.z, -simd_dot(u, e)),
            SIMD4(-f.x, -f.y, -f.z, simd_dot(f, e)),
            SIMD4(0, 0, 0, 1),
        ])
    }

    func projection(aspect: Float) -> simd_float4x4 {
        let d = distance
        let near = max(0.05, d - 40), far = d + 60
        let y = 1 / tan(fov / 2), x = y / max(aspect, 0.01)
        let z = far / (near - far)
        return simd_float4x4(rows: [
            SIMD4(x, 0, 0, 0),
            SIMD4(0, y, 0, 0),
            SIMD4(0, 0, z, z * near),
            SIMD4(0, 0, -1, 0),
        ])
    }

    func viewProjection(aspect: Float) -> simd_float4x4 { projection(aspect: aspect) * view() }

    /// Exponential approach towards `goal` (frame-rate independent). Yaw takes the short way round.
    mutating func approach(_ goal: VizCameraPose, dt: Float, tau: Float) -> Bool {
        let k = 1 - exp(-dt / max(tau, 0.001))
        var dy = goal.yaw - yaw
        dy = atan2(sin(dy), cos(dy))
        target += (goal.target - target) * k
        yaw += dy * k
        pitch += (goal.pitch - pitch) * k
        span *= pow(goal.span / span, k)
        plan += (goal.plan - plan) * k
        let done = simd_length(goal.target - target) < 0.0005 && abs(dy) < 0.0002 && abs(goal.pitch - pitch) < 0.0002
            && abs(goal.span / span - 1) < 0.0005 && abs(goal.plan - plan) < 0.0005
        if done { self = goal; yaw = goal.yaw }
        return !done
    }

    // MARK: input (applied to the goal)

    mutating func orbit(dx: Float, dy: Float) {
        yaw -= dx * 0.006
        pitch = min(max(pitch + dy * 0.005, -0.05), .pi / 2 - 0.0005)
    }

    mutating func pan(dx: Float, dy: Float, viewHeight: Float) {
        let wpp = span / max(viewHeight, 1)
        if plan > 0.5 {
            // Top-down: screen up = -z rotated by yaw.
            let fwd = SIMD3<Float>(-sin(yaw), 0, -cos(yaw))
            target += (-dx * wpp) * right + (dy * wpp) * fwd
        } else {
            target += (-dx * wpp) * right + (dy * wpp) * up
        }
        target.y = min(max(target.y, -1), 6)
        target.x = min(max(target.x, -14), 14)
        target.z = min(max(target.z, -10), 18)
    }

    mutating func zoom(_ factor: Float) {
        span = min(max(span * factor, 1.2), 40)
    }
}
