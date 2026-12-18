import CPerformEngine
import Foundation

// Pixel bars (Pixel Bars agent): per-cell output, the pattern catalog, live pixel triggers and the offline
// gallery preview, over `pe_light_cells` / `pe_light_call("pixel.*")` / `pe_light_pixel_preview_*`.
// Contract: perform/LIGHTING_PIXELS.md. Types are nested in `Lighting` to avoid clashes.

public typealias LightCell = PELightCell

extension Lighting {
    /// Live per-cell output: `max(1, cells)` entries per venue fixture in venue order. Returns the count;
    /// 0 when off or when the venue has no pixel fixtures (use `fixtures(into:)`). Reuse `buffer` across frames.
    @discardableResult
    public func cells(into buffer: inout [LightCell]) -> Int {
        let n = Int(buffer.withUnsafeMutableBufferPointer { pe_light_cells(engine.h, $0.baseAddress, $0.count) })
        if n > buffer.count {
            buffer = Array(repeating: LightCell(), count: n)
            _ = buffer.withUnsafeMutableBufferPointer { pe_light_cells(engine.h, $0.baseAddress, $0.count) }
        }
        return max(0, n)
    }

    public struct PixelPattern: Decodable, Sendable, Identifiable, Hashable {
        public var pattern: String
        public var label: String
        public var label_ja: String
        /// "within" | "across" | "audio" | "section"
        public var group: String
        public var about: String
        public var about_ja: String
        public var reacts: String
        public var id: String { pattern }
        public static func == (a: PixelPattern, b: PixelPattern) -> Bool { a.pattern == b.pattern }
        public func hash(into h: inout Hasher) { h.combine(pattern) }
    }

    public struct PixelTriggerStatus: Decodable, Sendable { public var id: String; public var pattern: String; public var progress: Float; public var level: Float; public var releasing: Bool }
    public struct PixelStatus: Decodable, Sendable {
        public var running: Bool
        public var triggers: [PixelTriggerStatus]
        public var pixel_fixtures: Int
        public var cells: Int?
        public var venue: String?
    }
    public struct PixelPlanRow: Decodable, Sendable, Identifiable {
        public var id: UInt32
        public var name: String?
        public var universe: Int
        public var dmx: Int
        public var from: Int
        public var to: Int
        public var changed: Bool
        /// [spatial] mounted upside down: segment 1 at the top (output reversed)
        public var flip: Bool?
    }
    public struct PixelVenueInfo: Decodable, Sendable {
        public var name: String
        public var exists: Bool
        public var mode: String
        public var cells: Int
        public var plan: [PixelPlanRow]
    }

    /// Every pixel pattern (gallery, live pads).
    public func pixelCatalog() -> [PixelPattern] {
        (try? call("pixel.catalog", [:], as: [PixelPattern].self)) ?? []
    }

    /// Fire a signature trigger ("shockwave", "waterfall", "bounce", …); `hold` = until `pixelRelease`.
    public func pixelTrigger(_ pattern: String, hold: Bool = false) throws {
        try call("pixel.trigger", ["pattern": .string(pattern), "hold": .bool(hold)])
    }

    public func pixelRelease(_ id: String) { _ = try? call("pixel.release", ["id": .string(id)]) }
    public func pixelReleaseAll() { _ = try? call("pixel.release_all") }
    public func pixelStatus() -> PixelStatus? { try? call("pixel.status", [:], as: PixelStatus.self) }

    /// The "MAIN (pixel bars)" venue: address plan; `create` writes it from MAIN.
    public func pixelVenue(create: Bool = false) throws -> PixelVenueInfo? {
        try call("pixel.venue", ["create": .bool(create)], as: PixelVenueInfo.self)
    }

    public struct PixelInfo: Decodable, Sendable {
        public var catalog: [PixelPattern]
        public var venue: PixelVenueInfo?
    }

    /// Catalog + pixel venue plan without an engine (lighting may be off). `create` saves "MAIN (pixel bars)".
    public static func pixelInfo(create: Bool = false) -> PixelInfo? {
        guard let p = pe_light_pixel_info_json(create) else { return nil }
        defer { pe_string_free(p) }
        return try? JSONDecoder().decode(PixelInfo.self, from: Data(String(cString: p).utf8))
    }

    /// [spatial] Mark a pixel bar upside down (segment 1 at the top) in "MAIN (pixel bars)" (saves the venue).
    public static func pixelFlip(id: UInt32, _ flip: Bool) throws {
        let r = pe_light_pixel_flip(id, flip)
        if r < 0 { throw EngineError.last(r) }
    }

    /// Offline preview of one pattern (no lighting system, nothing sent to any output).
    public final class PixelPreview: @unchecked Sendable {
        private let p: OpaquePointer
        private var buf: [LightCell] = Array(repeating: LightCell(), count: 256)
        private let lock = NSLock()

        /// venue nil = the pixel-bars venue if saved, else MAIN; fx = a pattern name or PixelFx JSON.
        public init?(venue: String? = nil, fx: String, group: String = "bars") {
            guard let p = pe_light_pixel_preview_new(venue, fx, group) else { return nil }
            self.p = p
        }
        deinit { pe_light_pixel_preview_free(p) }

        public struct Slot: Decodable, Sendable { public var id: UInt32; public var name: String; public var kind: String; public var x: Float; public var cells: Int; public var on: Bool }
        /// Fixtures in render order (cells per fixture, stage x, whether the pattern covers it).
        public lazy var layout: [Slot] = {
            guard let s = pe_light_pixel_preview_layout_json(p) else { return [] }
            defer { pe_string_free(s) }
            return (try? JSONDecoder().decode([Slot].self, from: Data(String(cString: s).utf8))) ?? []
        }()

        /// Cells at beat `beat` of a `len`-beat cue (pe_light_cells layout). Thread-safe.
        public func render(beat: Double, len: Double, into out: inout [LightCell]) -> Int {
            lock.lock(); defer { lock.unlock() }
            let n = Int(buf.withUnsafeMutableBufferPointer { pe_light_pixel_preview_render(p, beat, len, $0.baseAddress, $0.count) })
            if out.count < n { out = Array(repeating: LightCell(), count: n) }
            for i in 0..<min(n, buf.count) { out[i] = buf[i] }
            return n
        }
    }
}
