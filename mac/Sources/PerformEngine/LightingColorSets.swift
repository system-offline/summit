// [colorsets] Colour sets: a global colour theme for the night (perform/LIGHTING_COLORSETS.md,
// perform/ffi/src/lighting_colorsets.rs).
import CPerformEngine
import Foundation

extension Lighting {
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
        public struct Active: Decodable, Sendable { public var set: String; public var theme: String }
        public struct Disk: Decodable, Sendable { public var bytes: Int; public var files: Int }
        public var sets: [ColorSet]
        public var active: Active?
        public var disk: Disk?
    }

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
