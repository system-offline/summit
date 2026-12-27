// [colorsets] Colour sets: a global colour theme for the night (perform/LIGHTING_COLORSETS.md,
// perform/ffi/src/lighting_colorsets.rs).
import CPerformEngine
import Foundation

extension Lighting {
    /// One curated rig-tested club colour from the engine's pool (`colorsets.pool`).
    public struct PoolColor: Codable, Sendable, Equatable, Identifiable, Hashable {
        public var id: String
        public var name: String
        public var rgb: [Int]
        public var role_main: Bool
        public init(id: String, name: String, rgb: [Int], role_main: Bool = true) {
            self.id = id; self.name = name; self.rgb = rgb; self.role_main = role_main
        }
        enum CodingKeys: String, CodingKey { case id, name, rgb, role_main }
        public init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            id = try c.decode(String.self, forKey: .id)
            name = try c.decode(String.self, forKey: .name)
            rgb = try c.decode([Int].self, forKey: .rgb)
            role_main = (try? c.decode(Bool.self, forKey: .role_main)) ?? true
        }
    }

    /// A freshly sampled 1 main + 1 secondary club colour pair (`colorsets.sample_pair`).
    public struct SampledColorPair: Codable, Sendable, Equatable, Hashable {
        public var main: PoolColor
        public var secondary: PoolColor
        public var name: String
        public var spec: String?
        public init(main: PoolColor, secondary: PoolColor, name: String, spec: String? = nil) {
            self.main = main; self.secondary = secondary; self.name = name; self.spec = spec
        }
    }

    /// One theme: a name and its colours (sRGB, the first leads).
    public struct ColorTheme: Codable, Sendable, Equatable, Identifiable, Hashable {
        public var id: String
        public var name: String
        public var colors: [[Int]]
        public init(id: String = "", name: String, colors: [[Int]]) { self.id = id; self.name = name; self.colors = colors }
    }

    /// A colour set: the themes one night moves between.
    public struct ColorSet: Codable, Sendable, Equatable, Identifiable, Hashable {
        public var id: String
        public var name: String
        public var themes: [ColorTheme]
        public init(id: String = "", name: String, themes: [ColorTheme]) { self.id = id; self.name = name; self.themes = themes }
    }

    public struct ColorSetList: Decodable, Sendable {
        public struct Active: Decodable, Sendable, Equatable {
            public var set: String
            public var theme: String
            public var name: String?
            public var colors: [[Int]]?
            public init(set: String, theme: String, name: String? = nil, colors: [[Int]]? = nil) {
                self.set = set; self.theme = theme; self.name = name; self.colors = colors
            }
        }
        public struct Disk: Decodable, Sendable { public var bytes: Int; public var files: Int }
        public var sets: [ColorSet]
        public var active: Active?
        public var disk: Disk?
        /// Why `colorsets.json` can't be read (nil = it can): the sets are the example's, and the next save keeps the file aside.
        public var damaged: String?
    }

    public typealias ColorSetActive = ColorSetList.Active

    /// How the rig makes one colour: the wedge recipe (RGBWA+UV), the bar's RGB, and what each looks like.
    public struct ColorInk: Decodable, Sendable, Equatable {
        public var rgb: [Int]
        public var white: Bool
        public var wedge: [Int]
        public var bar: [Int]
        public var wedge_looks: [Int]
        public var bar_looks: [Int]
    }

    public struct ColorInks: Decodable, Sendable { public var colors: [ColorInk]; public var hues: Int; public var white_added: Bool }

    /// Per deck: where its variant in the theme came from ("stored", "generated", "derived", "pending", "") and
    /// how far a change of theme has faded in (1 = done).
    public struct ColorSetStatus: Decodable, Sendable {
        public struct Deck: Decodable, Sendable { public var source: String; public var fade: Double }
        public var set: String
        public var theme: String
        public var name: String?
        public var colors: [[Int]]?
        public var decks: [Deck]
    }

    public struct ColorVariant: Decodable, Sendable { public var source: String; public var why: String; public var outside: Int }

    /// The night's theme (`set` "" = no colour set: the shows' own colours). Every deck crossfades to that
    /// variant of its show over two bars. Accepted while lighting is off (the next `enable` plays it).
    public func setColorSet(_ set: String, theme: String) throws {
        let body = String(decoding: try JSONEncoder().encode(["type": "colorset", "set": set, "theme": theme]), as: UTF8.self)
        let r = pe_light_command(engine.h, body)
        if r != PE_OK { throw EngineError.last(r) }
    }

    /// Apply an ephemeral 2-colour `[main, secondary]` pair immediately to the running lighting system
    /// with smooth beat crossfade, without modifying `colorsets.json`.
    public func setLiveColorPair(main: [Int], secondary: [Int], name: String) throws {
        struct Cmd: Encodable {
            var type = "colorset_pair"
            var main: [Int]
            var secondary: [Int]
            var name: String
        }
        let body = String(decoding: try JSONEncoder().encode(Cmd(main: main, secondary: secondary, name: name)), as: UTF8.self)
        let r = pe_light_command(engine.h, body)
        if r != PE_OK { throw EngineError.last(r) }
    }

    /// The 20 curated rig-tested club colours (`colorsets.pool`).
    public func colorPool() -> [PoolColor] {
        struct R: Decodable { var colors: [PoolColor] }
        return ((try? call("colorsets.pool", [:], as: R.self)) ?? nil)?.colors ?? []
    }

    /// Sample a compatible 1 main + 1 secondary club colour pair (`colorsets.sample_pair`).
    public func sampleColorPair(seed: UInt64? = nil, avoidMain: String? = nil, avoidSecondary: String? = nil) -> SampledColorPair? {
        struct Req: Encodable {
            var seed: UInt64?
            var avoid_main: String?
            var avoid_secondary: String?
        }
        struct Env: Decodable {
            var ok: Bool
            var result: SampledColorPair?
        }
        guard let data = try? JSONEncoder().encode(Req(seed: seed, avoid_main: avoidMain, avoid_secondary: avoidSecondary)) else {
            return nil
        }
        let body = String(decoding: data, as: UTF8.self)
        guard let p = pe_light_call(engine.h, "colorsets.sample_pair", body) else { return nil }
        defer { pe_string_free(p) }
        guard let env = try? JSONDecoder().decode(Env.self, from: Data(String(cString: p).utf8)), env.ok else { return nil }
        return env.result
    }

    public func colorSets() -> ColorSetList? { try? call("colorsets.list", [:], as: ColorSetList.self) }

    /// Save every set (ids are filled in for new sets / themes); returns them as saved.
    public func saveColorSets(_ sets: [ColorSet]) throws -> [ColorSet] {
        struct R: Decodable { var sets: [ColorSet] }
        guard let r = try call("colorsets.save", ["sets": LightJSON.from(sets)], as: R.self) else { return sets }
        return r.sets
    }

    public func colorInks(_ colors: [[Int]]) -> ColorInks? {
        try? call("colorsets.realise", ["colors": LightJSON.from(colors)], as: ColorInks.self)
    }

    public func colorSetStatus() -> ColorSetStatus? { try? call("colorsets.status", [:], as: ColorSetStatus.self) }

    /// A track's variant in a theme (made now when it is not stored): where it came from and why.
    public func colorVariant(trackId: String, set: String, theme: String) -> ColorVariant? {
        try? call("colorsets.variant", ["track_id": .string(trackId), "set": .string(set), "theme": .string(theme)], as: ColorVariant.self)
    }

    /// The variant itself as show JSON (for the show video / rig renders).
    public func colorVariantJSON(trackId: String, set: String, theme: String) -> String? {
        guard let v = try? call("colorsets.variant", ["track_id": .string(trackId), "set": .string(set), "theme": .string(theme), "show": true]),
              case .object(let o) = v, let show = o["show"], let d = try? JSONEncoder().encode(show) else { return nil }
        return String(decoding: d, as: UTF8.self)
    }
}
