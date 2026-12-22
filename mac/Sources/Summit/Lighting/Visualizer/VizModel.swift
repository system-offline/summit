import Foundation
import QuartzCore
import simd

// Data the 3D stage renders: the venue (fixtures in space) and, every display frame, each fixture's state.
// The venue JSON is the Lighting Engine's schema (perform/lighting/src/venue.rs, `~/summit/data/lighting/venues/*.json`);
// unknown fields are ignored and every visualizer-only field is optional, so the file stays the engine's.

// MARK: - venue

struct VizVenue: Codable, Sendable {
    var version: Int = 1
    var name: String
    var source: String? = nil
    var fixtures: [VizFixture]
    var groups: [VizGroup]? = nil
}

struct VizGroup: Codable, Sendable {
    var name: String
    var fixtures: [UInt32]
}

struct VizChannel: Codable, Sendable {
    var offset: Int
    var kind: String
    var cell: Int? = nil
}

struct VizFixture: Codable, Sendable {
    var id: UInt32
    var name: String
    /// "wedge", "bar", "par", "mover", "effect" (derby / gobo flower), "other".
    var kind: String
    var profile: String? = nil
    var mode: String? = nil
    var channels: [VizChannel]? = nil
    /// Colour cells (pixels) the show can address. 1 for most fixtures.
    var cells: Int? = nil
    /// Metres: x right, y up, z towards the audience (the engine's convention).
    var position: [Float]? = nil
    var beam_angle: Float? = nil
    // Visualizer-only, optional (not written by the engine today):
    /// Beam direction at rest (unit vector). Default per kind (wedges up and slightly back, bars to the audience).
    var aim: [Float]? = nil
    /// "floor" | "truss". Default: truss when y > 2 m.
    var mount: String? = nil

    var cellCount: Int { max(1, cells ?? 1) }
    func has(_ k: String) -> Bool { channels?.contains { $0.kind == k } ?? false }
    var hasPanTilt: Bool { kind == "mover" || (has("pan") && has("tilt")) }
}

extension VizVenue {
    /// The user's SoundSwitch MAIN venue as the engine imports it (10 Rockwedge RGBWA+UV, 5 × 224-LED bars), used
    /// until the engine has written `venues/MAIN.json`.
    static var builtinMain: VizVenue {
        let wedgeCh = ["intensity", "red", "green", "blue", "white", "amber", "uv", "strobe", "function", "function_speed"]
            .enumerated().map { VizChannel(offset: $0.offset, kind: $0.element) }
        let barCh = ["intensity", "red", "green", "blue", "function", "function", "function", "strobe"]
            .enumerated().map { VizChannel(offset: $0.offset, kind: $0.element) }
        var fx: [VizFixture] = []
        for i in 0..<10 {
            fx.append(VizFixture(id: UInt32(1246 + i), name: "Rockwedge \(i + 1)", kind: "wedge",
                                 profile: "Rockwedge LED 54W RGBWA+UV", mode: "Mode 2", channels: wedgeCh, cells: 1,
                                 position: [-4.5 + 9 * Float(i) / 9, 0, 2], beam_angle: 30))
        }
        let bars: [(UInt32, String)] = [(1404, "Bar Left"), (1403, "Bar Center Left"), (1400, "Bar Center"),
                                        (1401, "Bar Center Right"), (1402, "Bar Right")]
        for (j, b) in bars.enumerated() {
            fx.append(VizFixture(id: b.0, name: b.1, kind: "bar", profile: "224LED Bar", mode: "Mode 1", channels: barCh,
                                 cells: 1, position: [-4.5 + 2.25 * Float(j), 0, 0.5]))
        }
        return VizVenue(name: "MAIN", source: "built-in copy of SoundSwitch MAIN", fixtures: fx,
                        groups: [VizGroup(name: "wedges", fixtures: (0..<10).map { UInt32(1246 + $0) }),
                                 VizGroup(name: "bars", fixtures: bars.map(\.0))])
    }

    static var venuesDir: URL {
        let base = ProcessInfo.processInfo.environment["SUMMIT_LIGHTING_DIR"].map { URL(fileURLWithPath: $0) }
            ?? FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("summit/data/lighting")
        return base.appendingPathComponent("venues")
    }

    /// Reads `venues/<name>.json` (read-only). nil when missing or unreadable.
    static func load(named name: String) -> VizVenue? {
        // [spatial] the engine's file name (show::sanitize): "MAIN (pixel bars)" → MAIN__pixel_bars_.json
        let file = String(name.map { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-" || $0 == "_") ? $0 : "_" })
        let url = venuesDir.appendingPathComponent("\(file).json")
        guard let d = try? Data(contentsOf: url) else { return nil }
        return try? JSONDecoder().decode(VizVenue.self, from: d)
    }

    /// The engine's MAIN venue if it exists, else the built-in copy.
    static var main: VizVenue { load(named: "MAIN") ?? builtinMain }

    /// [spatial] The venue lighting turns on with: "MAIN (pixel bars)" (16 cells per bar) when the Pixel bars setting
    /// is on, else MAIN. The demo stage uses it so lighting-off previews match the rig.
    @MainActor static var active: VizVenue {
        if let c = LightRigPrefs.custom, let v = load(named: c) { return v }   // [rig]
        guard LightPixelPrefs.on else { return main }
        if let v = load(named: LightPixelPrefs.venueName) { return v }
        var v = main
        for i in v.fixtures.indices where v.fixtures[i].kind == "bar" { v.fixtures[i].cells = 16 }
        return v
    }

    /// Fixture indices of a group ("all", a venue group, or "fixture:<id>"), in effect order.
    func indices(of group: String) -> [Int] {
        if group == "all" { return Array(fixtures.indices) }
        if let id = group.hasPrefix("fixture:") ? UInt32(group.dropFirst(8)) : nil {
            return fixtures.firstIndex { $0.id == id }.map { [$0] } ?? []
        }
        if let g = groups?.first(where: { $0.name == group }) {
            return g.fixtures.compactMap { id in fixtures.firstIndex { $0.id == id } }
        }
        let kind = group.hasSuffix("s") ? String(group.dropLast()) : group
        return fixtures.indices.filter { fixtures[$0].kind == kind }.sorted { fixtures[$0].pos.x < fixtures[$1].pos.x }
    }
}

extension VizFixture {
    var pos: SIMD3<Float> {
        guard let p = position, p.count == 3 else { return .zero }
        return SIMD3(p[0], p[1], p[2])
    }
}

// MARK: - per-frame state

/// One fixture's output for a frame. Colours 0…1 (DMX / 255). Defaults = dark.
struct VizFixtureState: Sendable {
    var color = SIMD3<Float>(0, 0, 0)
    var white: Float = 0
    var amber: Float = 0
    var uv: Float = 0
    /// Master intensity 0…1 (dimmer channel × show intensity).
    var intensity: Float = 0
    /// Strobe rate in Hz (0 = open). The renderer flashes it; sources that already bake strobe into intensity leave 0.
    var strobe: Float = 0
    /// Degrees from the fixture's rest aim (movers).
    var pan: Float = 0
    var tilt: Float = 0
    /// Beam angle override in degrees (0 = fixture default).
    var zoom: Float = 0
}

/// A frame's state for the whole venue. Preallocated per venue and filled in place by the source on the render thread
/// (no allocation per frame). `cells` holds per-cell rgb + intensity for fixtures with more than one cell, starting at
/// `cellStart[i]`; when a source leaves a fixture's cells at zero intensity the fixture colour is used for every cell.
final class VizFrame: @unchecked Sendable {
    var states: [VizFixtureState]
    var cells: [SIMD4<Float>]
    let cellStart: [Int]
    /// Seconds; the time the frame was filled for (strobe phase uses it).
    var time: CFTimeInterval = 0

    init(venue: VizVenue) {
        states = Array(repeating: VizFixtureState(), count: venue.fixtures.count)
        var start: [Int] = [], n = 0
        for f in venue.fixtures { start.append(n); n += f.cellCount }
        cellStart = start
        cells = Array(repeating: .zero, count: max(n, 1))
    }

    func reset() {
        for i in states.indices { states[i] = VizFixtureState() }
        for i in cells.indices { cells[i] = .zero }
    }
}

// MARK: - source

/// Where the stage gets its light from. Called on the visualizer's render thread once per displayed frame; must be
/// cheap (< 0.2 ms) and must not block. The Lighting Engine adapter reads `pe_light_frame`; `VizDemoSource` animates
/// the venue by itself.
protocol LightingFrameSource: AnyObject, Sendable {
    /// The venue being lit. Return a new value only together with a new `venueRevision`.
    var venue: VizVenue { get }
    var venueRevision: Int { get }
    /// Fill `frame` (already sized for `venue`) for display time `t` (CACurrentMediaTime seconds).
    func fill(_ frame: VizFrame, at t: CFTimeInterval)
}
