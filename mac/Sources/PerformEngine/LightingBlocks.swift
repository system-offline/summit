import Foundation

// [blocks] Lighting building blocks 11–20 (perform/LIGHTING_BLOCKS.md): the catalog the Generate sheet's
// block toggles are built from, the House Lights pad, Freeze Frame, and the Slow Accretion set clock,
// over `pe_light_call("blocks.*" / "accretion.*" / "override.press")`. Types are nested in `Lighting`.

extension Lighting {
    public struct BlockParamSpec: Decodable, Sendable, Hashable {
        public var key: String
        public var label: String
        /// "toggle" | "slider" | "choice" | "kelvin" | "color"
        public var kind: String
        public var min: Double?
        public var max: Double?
        public var choices: [String]

        // [lightfit] The engine leaves `choices` out when it is empty (sliders, toggles): decoding it as required
        // failed the whole catalog ("Blocks unavailable: the data couldn't be read because it is missing").
        private enum CodingKeys: String, CodingKey { case key, label, kind, min, max, choices }
        public init(from d: Decoder) throws {
            let c = try d.container(keyedBy: CodingKeys.self)
            key = try c.decode(String.self, forKey: .key)
            label = try c.decode(String.self, forKey: .label)
            kind = try c.decode(String.self, forKey: .kind)
            min = try c.decodeIfPresent(Double.self, forKey: .min)
            max = try c.decodeIfPresent(Double.self, forKey: .max)
            choices = try c.decodeIfPresent([String].self, forKey: .choices) ?? []
        }
    }

    public struct BlockInfo: Decodable, Sendable, Identifiable, Hashable {
        public var id: String
        public var number: Int
        public var name: String
        public var summary: String
        /// "show" (generated cues), "live" (a pad), "set" (the set clock).
        public var surfaces: [String]
        public var params: [BlockParamSpec]
    }

    /// A style's block defaults: `blocks[id][key]`, plus its restraint level.
    public struct BlockPreset: Decodable, Sendable {
        public var restraint: Double
        public var blocks: [String: [String: LightJSON]]
    }

    public struct BlockCatalog: Decodable, Sendable {
        public var blocks: [BlockInfo]
        public var presets: [String: BlockPreset]
    }

    /// Blocks 11–20 and each style's defaults (works with lighting off).
    public func blockCatalog() throws -> BlockCatalog {
        guard let c = try call("blocks.catalog", [:], as: BlockCatalog.self) else { throw CallError(message: "blocks.catalog: empty") }
        return c
    }

    // MARK: live pads

    /// House Lights → Drop: flat warm room light that releases itself at the leading deck's next drop
    /// (or when released). Status kind "house", `beats_left` = beats to the drop.
    public func pressHouse(id: String = "house", kelvin: Double = 3000, level: Double = 0.6) throws {
        try call("override.press", ["override": ["id": .string(id), "latched": true,
                                                 "kind": ["type": "house", "kelvin": .number(kelvin), "level": .number(level)]]])
    }

    public enum FreezeFrameMode: String, Codable, Sendable, CaseIterable { case freeze, cut, single }

    /// Freeze Frame (momentary): hold the look, cut to black, or keep one light. Release to let go.
    public func pressFreezeFrame(id: String = "freeze_frame", mode: FreezeFrameMode) throws {
        try call("override.press", ["override": ["id": .string(id), "kind": ["type": "freeze_frame", "mode": .string(mode.rawValue)]]])
    }

    // MARK: Slow Accretion

    public struct AccretionStep: Codable, Sendable, Equatable, Hashable {
        /// "pulse" | "movement" | "strobe" | "colour" | "accent"
        public var layer: String
        public var at_min: Double
        public init(layer: String, at_min: Double) { self.layer = layer; self.at_min = at_min }
    }

    public struct AccretionSettings: Codable, Sendable, Equatable {
        public var schedule: [AccretionStep]
        /// Start the clock at the first play (instead of when armed).
        public var start_on_play: Bool
        public init(schedule: [AccretionStep], start_on_play: Bool = true) { self.schedule = schedule; self.start_on_play = start_on_play }
    }

    public struct AccretionStatus: Codable, Sendable, Equatable {
        public var armed: Bool
        /// Armed, waiting for the first play.
        public var waiting: Bool
        public var minutes: Double
        /// Layers allowed now ("wash" always).
        public var layers: [String]
        public var next: String?
        public var next_in_min: Double?
        public var settings: AccretionSettings?
    }

    public func accretionStatus() throws -> AccretionStatus? { try call("accretion.status", [:], as: AccretionStatus.self) }

    /// Arm the set clock (settings nil = the saved ones). `offsetMin` jumps the clock (e.g. arming mid-set).
    public func armAccretion(_ settings: AccretionSettings? = nil, offsetMin: Double? = nil) throws {
        var p: [String: LightJSON] = [:]
        if let s = settings { p["settings"] = .from(s) }
        if let o = offsetMin { p["offset_min"] = .number(o) }
        try call("accretion.arm", .object(p))
    }

    public func disarmAccretion() throws { try call("accretion.disarm") }
}
