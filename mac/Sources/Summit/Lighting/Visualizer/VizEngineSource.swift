import CPerformEngine
import Foundation
import PerformEngine
import QuartzCore

/// The live source: the Lighting Engine's per-fixture output (`pe_light_fixtures`, venue order), read on the
/// visualizer's render thread once per display frame (a struct copy, no allocation). Strobe and master are already
/// applied by the engine, so the stage shows exactly what goes to DMX.
///
/// Create it after `engine.lighting.enable(...)`; nil when lighting is off. Make a new one when the venue changes.
final class VizEngineSource: LightingFrameSource, @unchecked Sendable {
    let venue: VizVenue
    let venueRevision: Int
    private let lighting: Lighting
    private var buffer: [PELightFixture]
    private let lock = NSLock()
    nonisolated(unsafe) private static var revisions = 0

    init?(engine: Engine) {
        let l = engine.lighting
        guard l.isEnabled, let v = l.venue() else { return nil }
        lighting = l
        venue = VizVenue(name: v.name, source: v.source, fixtures: v.fixtures.map {
            VizFixture(id: $0.id, name: $0.name, kind: $0.kind, profile: $0.profile, mode: $0.mode,
                       channels: $0.channels.map { VizChannel(offset: $0.offset, kind: $0.kind) },
                       cells: 1, position: $0.position, beam_angle: $0.beam_angle)
        }, groups: v.groups.map { VizGroup(name: $0.name, fixtures: $0.fixtures) })
        buffer = Array(repeating: PELightFixture(), count: v.fixtures.count)
        Self.revisions += 1
        venueRevision = Self.revisions
    }

    func fill(_ frame: VizFrame, at t: CFTimeInterval) {
        lock.lock(); defer { lock.unlock() }
        frame.time = t
        let n = min(lighting.fixtures(into: &buffer), frame.states.count, buffer.count)
        for i in 0..<frame.states.count {
            guard i < n else { frame.states[i] = VizFixtureState(); continue }
            let f = buffer[i]
            var s = VizFixtureState()
            s.color = SIMD3(Float(f.r), Float(f.g), Float(f.b)) / 255
            s.white = Float(f.w) / 255
            s.amber = Float(f.a) / 255
            s.uv = Float(f.uv) / 255
            s.intensity = f.intensity
            s.pan = f.pan.isNaN ? 0 : f.pan * 270
            s.tilt = f.tilt.isNaN ? 0 : f.tilt * 135
            frame.states[i] = s
        }
    }
}
