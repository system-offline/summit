import CPerformEngine
import Foundation

// Live lighting API (Live Lighting agent): performance overrides, fog, scenes and cue stacks, the show
// timeline editor, the venue editor and the control surface, over `pe_light_call` / `pe_light_live`.
// Contract and JSON shapes: perform/LIGHTING.md, "Live lighting API". All types are nested in `Lighting`
// to avoid clashes. Every call is cheap except `regenerateSection` (may decode the track: use the async form).

/// Any JSON value (effects, patches, op payloads the UI builds freely).
public enum LightJSON: Codable, Sendable, Equatable {
    case null
    case bool(Bool)
    case number(Double)
    case string(String)
    case array([LightJSON])
    case object([String: LightJSON])

    public init(from decoder: Decoder) throws {
        let c = try decoder.singleValueContainer()
        if c.decodeNil() { self = .null }
        else if let b = try? c.decode(Bool.self) { self = .bool(b) }
        else if let n = try? c.decode(Double.self) { self = .number(n) }
        else if let s = try? c.decode(String.self) { self = .string(s) }
        else if let a = try? c.decode([LightJSON].self) { self = .array(a) }
        else { self = .object(try c.decode([String: LightJSON].self)) }
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        switch self {
        case .null: try c.encodeNil()
        case .bool(let b): try c.encode(b)
        case .number(let n): try c.encode(n)
        case .string(let s): try c.encode(s)
        case .array(let a): try c.encode(a)
        case .object(let o): try c.encode(o)
        }
    }

    /// Wrap any Encodable value.
    public static func from<T: Encodable>(_ v: T) -> LightJSON {
        guard let d = try? JSONEncoder().encode(v), let j = try? JSONDecoder().decode(LightJSON.self, from: d) else { return .null }
        return j
    }

    public subscript(key: String) -> LightJSON? {
        if case .object(let o) = self { return o[key] }
        return nil
    }
}

extension LightJSON: ExpressibleByStringLiteral, ExpressibleByFloatLiteral, ExpressibleByIntegerLiteral,
    ExpressibleByBooleanLiteral, ExpressibleByDictionaryLiteral, ExpressibleByArrayLiteral, ExpressibleByNilLiteral {
    public init(stringLiteral v: String) { self = .string(v) }
    public init(floatLiteral v: Double) { self = .number(v) }
    public init(integerLiteral v: Int) { self = .number(Double(v)) }
    public init(booleanLiteral v: Bool) { self = .bool(v) }
    public init(dictionaryLiteral e: (String, LightJSON)...) { self = .object(Dictionary(e, uniquingKeysWith: { $1 })) }
    public init(arrayLiteral e: LightJSON...) { self = .array(e) }
    public init(nilLiteral: ()) { self = .null }
}

extension Lighting {
    // MARK: transport

    public struct CallError: Error, LocalizedError, Sendable {
        public var message: String
        public var errorDescription: String? { message }
    }

    private struct Envelope<T: Decodable>: Decodable {
        var ok: Bool
        var result: T?
        var error: String?
    }

    /// Raw JSON method call (see LIGHTING.md for methods). Returns the "result" value.
    @discardableResult
    public func call(_ method: String, _ params: LightJSON = [:]) throws -> LightJSON {
        try call(method, params, as: LightJSON.self) ?? .null
    }

    /// Typed call: decodes "result" as `T` (nil when the result is null).
    public func call<T: Decodable>(_ method: String, _ params: LightJSON = [:], as: T.Type) throws -> T? {
        let body = String(decoding: try JSONEncoder().encode(params), as: UTF8.self)
        guard let p = pe_light_call(engine.h, method, body) else { throw EngineError.last(PE_ERR_NULL) }
        defer { pe_string_free(p) }
        // [zerocopy] decode on change (same bytes, same value): status polls that didn't change decode nothing
        guard let env = JSONGate.decode("light." + method, p, as: Envelope<T>.self) else { throw CallError(message: "\(method): bad reply") }
        if !env.ok { throw CallError(message: env.error ?? "\(method) failed") }
        return env.result
    }

    private func req<T: Decodable>(_ method: String, _ params: LightJSON = [:], as t: T.Type) throws -> T {
        guard let v = try call(method, params, as: t) else { throw CallError(message: "\(method): empty result") }
        return v
    }

    // MARK: shared models

    public struct Color: Codable, Sendable, Equatable, Hashable {
        public var r: Int, g: Int, b: Int
        public var w: Int?, a: Int?, uv: Int?
        public init(r: Int, g: Int, b: Int, w: Int? = nil, a: Int? = nil, uv: Int? = nil) {
            self.r = r; self.g = g; self.b = b; self.w = w; self.a = a; self.uv = uv
        }
        public static let white = Color(r: 255, g: 255, b: 255)
    }

    public struct PaletteEntry: Codable, Sendable { public var name: String; public var color: Color }

    // MARK: overrides

    /// What an override does. JSON: `{"type":"strobe","every_beats":0.25}` etc.
    public enum OverrideKind: Codable, Sendable, Equatable {
        /// Beat-synced when everyBeats > 0 (0.25 = 16ths), else hz (≤ 25). colour nil = white.
        case strobe(hz: Double = 0, everyBeats: Double = 0.25, duty: Double = 0.5, color: Color? = nil)
        case blackout
        case color(Color)
        /// level 1 = full hit while held; colour nil keeps the show's colour (dark fixtures go white).
        case intensity(level: Double, color: Color? = nil)
        /// One-shot hit decaying over decayMs ("drop" flash). Ends by itself.
        case flash(color: Color? = nil, decayMs: Double = 600)
        case freeze
        /// 0.25 … 4.
        case chaseSpeed(factor: Double)
        /// Build into a drop. bars 0 = to the next 8-bar phrase line; untilDrop = to the leading deck's
        /// next drop (show sections); manual = until released. Release (or the end) fires the drop hit.
        case build(bars: Int = 0, untilDrop: Bool = false, manual: Bool = false, params: BuildParams = .init())
        /// Live color scheme override (`schemes::LIBRARY` id): preserves movement, intensity, and per-cell patterns.
        case scheme(scheme: String, params: LightJSON? = nil)

        enum K: String, CodingKey { case type, hz, every_beats, duty, color, level, decay_ms, factor, bars, until_drop, manual, params, scheme }

        public init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: K.self)
            switch try c.decode(String.self, forKey: .type) {
            case "strobe":
                self = .strobe(hz: try c.decodeIfPresent(Double.self, forKey: .hz) ?? 0,
                               everyBeats: try c.decodeIfPresent(Double.self, forKey: .every_beats) ?? 0,
                               duty: try c.decodeIfPresent(Double.self, forKey: .duty) ?? 0.5,
                               color: try c.decodeIfPresent(Color.self, forKey: .color))
            case "blackout": self = .blackout
            case "color": self = .color(try c.decode(Color.self, forKey: .color))
            case "intensity": self = .intensity(level: try c.decode(Double.self, forKey: .level), color: try c.decodeIfPresent(Color.self, forKey: .color))
            case "flash": self = .flash(color: try c.decodeIfPresent(Color.self, forKey: .color), decayMs: try c.decodeIfPresent(Double.self, forKey: .decay_ms) ?? 600)
            case "freeze": self = .freeze
            case "chase_speed": self = .chaseSpeed(factor: try c.decode(Double.self, forKey: .factor))
            case "build":
                self = .build(bars: try c.decodeIfPresent(Int.self, forKey: .bars) ?? 0,
                              untilDrop: try c.decodeIfPresent(Bool.self, forKey: .until_drop) ?? false,
                              manual: try c.decodeIfPresent(Bool.self, forKey: .manual) ?? false,
                              params: try c.decodeIfPresent(BuildParams.self, forKey: .params) ?? .init())
            case "scheme":
                self = .scheme(scheme: try c.decode(String.self, forKey: .scheme),
                               params: try c.decodeIfPresent(LightJSON.self, forKey: .params))
            case let t: throw DecodingError.dataCorruptedError(forKey: .type, in: c, debugDescription: "unknown override \(t)")
            }
        }

        public func encode(to encoder: Encoder) throws {
            var c = encoder.container(keyedBy: K.self)
            switch self {
            case let .strobe(hz, eb, duty, color):
                try c.encode("strobe", forKey: .type); try c.encode(hz, forKey: .hz); try c.encode(eb, forKey: .every_beats)
                try c.encode(duty, forKey: .duty); try c.encodeIfPresent(color, forKey: .color)
            case .blackout: try c.encode("blackout", forKey: .type)
            case .color(let col): try c.encode("color", forKey: .type); try c.encode(col, forKey: .color)
            case let .intensity(level, color):
                try c.encode("intensity", forKey: .type); try c.encode(level, forKey: .level); try c.encodeIfPresent(color, forKey: .color)
            case let .flash(color, decay):
                try c.encode("flash", forKey: .type); try c.encodeIfPresent(color, forKey: .color); try c.encode(decay, forKey: .decay_ms)
            case .freeze: try c.encode("freeze", forKey: .type)
            case .chaseSpeed(let f): try c.encode("chase_speed", forKey: .type); try c.encode(f, forKey: .factor)
            case let .build(bars, untilDrop, manual, params):
                try c.encode("build", forKey: .type); try c.encode(bars, forKey: .bars); try c.encode(untilDrop, forKey: .until_drop)
                try c.encode(manual, forKey: .manual); try c.encode(params, forKey: .params)
            case let .scheme(scheme, params):
                try c.encode("scheme", forKey: .type); try c.encode(scheme, forKey: .scheme)
                try c.encodeIfPresent(params, forKey: .params)
            }
        }
    }

    /// What happens at the drop.
    public enum BuildRelease: String, Codable, Sendable, CaseIterable { case hit, blackout_hit, hold_hit, straight }

    /// The Build effect's look (live override, show cue effect `{"type":"build",…}`, generator).
    public struct BuildParams: Codable, Sendable, Equatable {
        public var intensity: Double = 1
        /// 0 none … 1 strobe over the last 60 %, down to 1/16 beats.
        public var strobe: Double = 0.6
        /// Pan/tilt sweeps, derby spin, chase busyness.
        public var movement: Double = 0.6
        /// Room dims, only the chase pulses (instead of a swell).
        public var tension = false
        /// Wash to white by the end, 0…1.
        public var desaturate: Double = 0.8
        public var release: BuildRelease = .hit
        /// Fog burst near the end (live; needs fog armed).
        public var fog = true
        public var colors: [Color]? = nil
        /// Show cues: the last N beats are the drop hit.
        public var hit_beats: Double? = nil
        /// Inserted by the user: regenerating the section keeps it.
        public var user: Bool? = nil
        /// A generated build's climb, chase pattern and held-back look: not edited here, but sent back unchanged
        /// (changing any other control used to reset them).
        public var ramp: [Double]? = nil
        public var style: Int? = nil
        public var held_back: Bool? = nil
        public var pace: Double? = nil
        public init() {}
    }

    public struct Override: Codable, Sendable, Equatable {
        /// Slot id: pressing an active id updates it; release fades it out.
        public var id: String
        public var kind: OverrideKind
        /// Venue groups / "all" / "fixture:<id>"; empty = everything.
        public var groups: [String]? = nil
        /// nil = the kind's default (colour 10, intensity 20, freeze 30, strobe 50, flash 60, blackout 100).
        public var priority: Int? = nil
        public var fade_in_ms: Double = 0
        public var fade_out_ms: Double = 0
        /// UI hint: latched (toggle) vs momentary (press / release).
        public var latched: Bool = false
        public init(id: String, kind: OverrideKind, groups: [String]? = nil, priority: Int? = nil,
                    fadeInMs: Double = 0, fadeOutMs: Double = 0, latched: Bool = false) {
            self.id = id; self.kind = kind; self.groups = groups; self.priority = priority
            self.fade_in_ms = fadeInMs; self.fade_out_ms = fadeOutMs; self.latched = latched
        }
    }

    public func press(_ o: Override) throws { try call("override.press", ["override": .from(o)]) }
    public func toggle(_ o: Override) throws { try call("override.toggle", ["override": .from(o)]) }
    public func release(override id: String) throws { try call("override.release", ["id": .string(id)]) }
    public func setLiveScheme(_ schemeID: String?, fadeMs: Double = 400) throws {
        if let schemeID {
            try press(Override(id: "scheme", kind: .scheme(scheme: schemeID), priority: 12, fadeInMs: fadeMs, fadeOutMs: fadeMs, latched: true))
        } else {
            try release(override: "scheme")
        }
    }
    public func releaseAllOverrides(fadeMs: Double? = nil) throws {
        try call("override.release_all", fadeMs.map { ["fade_ms": .number($0)] } ?? [:])
    }
    public func palette() throws -> [PaletteEntry] { try req("palette", as: [PaletteEntry].self) }

    // MARK: mode / live status

    public enum LiveMode: String, Codable, Sendable { case show, scene, mix }

    public func setMode(_ m: LiveMode, fadeMs: Double = 500) throws {
        try call("mode.set", ["mode": .string(m.rawValue), "fade_ms": .number(fadeMs)])
    }
    /// Mix fader 0 (show) … 1 (scene); switches to mix mode.
    public func setMix(_ v: Double) throws { try call("mix.set", ["value": .number(max(0, min(1, v)))]) }

    public struct OverrideStatus: Codable, Sendable {
        public var id, kind: String; public var level: Float; public var priority: Int; public var releasing: Bool
        /// Build: progress 0…1 and beats to the drop (nil for manual builds / other kinds).
        public var progress: Float?; public var beats_left: Float?
    }
    public struct StackStatus: Codable, Sendable {
        public var id, name: String; public var index: Int?; public var steps: Int
        public var current, next: String; public var follow_in_s: Float?
    }
    public struct FogSettings: Codable, Sendable, Equatable {
        public var armed = false
        public var level: Double = 1
        public var burst_ms: Int = 3000
        public var auto_every_s: Double = 0
        public var auto_burst_ms: Int = 2000
        public var before_drop = false
        public var before_drop_beats: Double = 8
        public var before_drop_ms: Int = 3000
        public var max_burst_ms: Int = 10000
        public var min_gap_ms: Int = 5000
        public var max_duty: Double = 0.25
        public var duty_window_s: Double = 300
        public init() {}
    }
    public struct FogStatus: Codable, Sendable {
        public var armed, on: Bool; public var level, remaining_s, cooldown_s, duty: Float
        public var blocked: String?; public var reason: String; public var fixtures: Int; public var settings: FogSettings
    }
    public struct Clock: Codable, Sendable { public var beat, bpm: Double; public var deck: Int }
    public struct LiveStatus: Codable, Sendable {
        public var mode: LiveMode; public var mix, scene_level: Float
        public var scene, scene_from: String?; public var crossfade: Float
        public var overrides: [OverrideStatus]; public var chase_factor: Float
        public var stack: StackStatus?; public var fog: FogStatus; public var clock: Clock
    }

    /// Slow path (JSON): everything live, with names and reasons ("why fog didn't fire").
    public func liveStatus() throws -> LiveStatus { try req("live.status", as: LiveStatus.self) }

    /// Fast path, per display frame.
    public struct LiveFrame: Sendable {
        public let raw: PELightLive
        public var mode: LiveMode { [.show, .scene, .mix][Int(max(0, min(2, raw.mode)))] }
        public var mix: Float { raw.mix }
        public var sceneLevel: Float { raw.scene_level }
        public var crossfade: Float { raw.crossfade }
        public var overrideCount: Int { Int(raw.override_count) }
        public func has(_ bit: UInt32) -> Bool { raw.override_mask & bit != 0 }
        public var strobing: Bool { has(PE_LIGHT_OV_STROBE) }
        public var chaseFactor: Float { raw.chase_factor }
        public var fogArmed: Bool { raw.fog_armed }
        public var fogOn: Bool { raw.fog_on }
        public var fogBlocked: Bool { raw.fog_blocked }
        public var fogRemaining: Float { raw.fog_remaining_s }
        public var fogCooldown: Float { raw.fog_cooldown_s }
        public var controlConnected: Bool { raw.control_connected }
        public var stackIndex: Int? { raw.stack_index >= 0 ? Int(raw.stack_index) : nil }
        public var stackSteps: Int { Int(raw.stack_steps) }
        public var stackFollowIn: Float? { raw.stack_follow_in_s >= 0 ? raw.stack_follow_in_s : nil }
        public var clockDeck: Int? { raw.clock_deck >= 0 ? Int(raw.clock_deck) : nil }
        public var beat: Double { raw.beat }
        public var bpm: Double { raw.bpm }
        public var building: Bool { has(PE_LIGHT_OV_BUILD) }
        /// Running build progress 0…1 (nil: none, or a held/manual build).
        public var buildProgress: Float? { raw.build_progress >= 0 ? raw.build_progress : nil }
        public var buildBeatsLeft: Float? { raw.build_beats_left >= 0 ? raw.build_beats_left : nil }
        public var source: Source { raw.source == 1 ? .prodjlink : .engine }
    }

    // MARK: build (live)

    /// Build button: tap = to the next phrase line (or `bars` / the next drop); `manual` = while held
    /// (call `dropBuild()` on release). Bar-quantised, beat-synced to the leading deck.
    public func startBuild(id: String = "build", bars: Int = 0, untilDrop: Bool = false, manual: Bool = false,
                           params: BuildParams = .init(), groups: [String]? = nil) throws {
        try press(Override(id: id, kind: .build(bars: bars, untilDrop: untilDrop, manual: manual, params: params), groups: groups, latched: !manual))
    }
    /// The drop: ends the build with its release style's hit.
    public func dropBuild(id: String = "build") throws { try release(override: id) }

    // MARK: deck source

    /// Which decks the lights follow.
    public enum Source: String, Codable, Sendable { case engine, prodjlink }
    public struct SourceDeck: Codable, Sendable {
        public var player: Int?; public var track_id: String?
        public var show: Bool; public var absolute: Bool
        /// "show", "no match", "no show for this track", "beats only", "no player".
        public var why: String
    }
    /// `following`: what the lights really follow now. Pro DJ Link chosen with the link off = Summit's decks.
    public struct SourceStatus: Codable, Sendable { public var source: Source; public var link_running: Bool; public var following: Source?; public var decks: [SourceDeck] }
    /// Live switch (no restart). Pro DJ Link: shows load for matched tracks on CDJ-3000s; others autoloop.
    public func setSource(_ s: Source) throws {
        let r = pe_light_command(engine.h, #"{"type":"source","name":"\#(s.rawValue)"}"#)
        if r != PE_OK { throw EngineError.last(r) }
    }
    public func sourceStatus() throws -> SourceStatus { try req("source.status", as: SourceStatus.self) }

    public func liveFrame() -> LiveFrame {
        var f = PELightLive()
        _ = pe_light_live(engine.h, &f)
        return LiveFrame(raw: f)
    }

    // MARK: fog

    public func fogSettings() throws -> FogSettings { try req("fog.settings", as: FogSettings.self) }
    /// Saved (without `armed`) and applied; values are clamped to safe ranges. Returns what was applied.
    @discardableResult
    public func setFogSettings(_ s: FogSettings) throws -> FogSettings { try req("fog.settings", ["settings": .from(s)], as: FogSettings.self) }
    public func armFog(_ on: Bool) throws { try call("fog.arm", ["on": .bool(on)]) }
    public func fogBurst(ms: Int? = nil) throws { try call("fog.burst", ms.map { ["ms": .number(Double($0))] } ?? [:]) }
    public func fogHold(_ on: Bool) throws { try call("fog.hold", ["on": .bool(on)]) }
    public func fogStop() throws { try call("fog.stop") }

    // MARK: scenes and cue stacks

    public struct SceneLayer: Codable, Sendable, Equatable {
        public var group: String
        public var color: Color
        public var intensity: Double = 1
        /// {"hz":…} or {"every_beats":…, "duty":…}
        public var strobe: LightJSON? = nil
        /// Show effect JSON ({"type":"chase","colors":[…],"step_beats":1} …; LIGHTING.md).
        public var effect: LightJSON? = nil
        public init(group: String, color: Color, intensity: Double = 1, strobe: LightJSON? = nil, effect: LightJSON? = nil) {
            self.group = group; self.color = color; self.intensity = intensity; self.strobe = strobe; self.effect = effect
        }
    }

    public struct Scene: Codable, Sendable, Equatable, Identifiable {
        /// "" when new (the engine assigns one).
        public var id: String
        public var name: String
        public var layers: [SceneLayer]
        /// true: fixtures outside the layers go dark; false: they keep the show.
        public var exclusive: Bool = true
        public var fade_ms: Double = 0
        public var swatch: Color? = nil
        public var created: Int = 0
        public var modified: Int = 0
        public init(id: String = "", name: String, layers: [SceneLayer], exclusive: Bool = true, fadeMs: Double = 0) {
            self.id = id; self.name = name; self.layers = layers; self.exclusive = exclusive; self.fade_ms = fadeMs
        }
    }

    public enum Follow: Codable, Sendable, Equatable {
        case manual, afterMs(Double), afterBeats(Double), nextBar, nextPhrase
        enum K: String, CodingKey { case type, ms, beats }
        public init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: K.self)
            switch try c.decode(String.self, forKey: .type) {
            case "after_ms": self = .afterMs(try c.decode(Double.self, forKey: .ms))
            case "after_beats": self = .afterBeats(try c.decode(Double.self, forKey: .beats))
            case "next_bar": self = .nextBar
            case "next_phrase": self = .nextPhrase
            default: self = .manual
            }
        }
        public func encode(to encoder: Encoder) throws {
            var c = encoder.container(keyedBy: K.self)
            switch self {
            case .manual: try c.encode("manual", forKey: .type)
            case .afterMs(let ms): try c.encode("after_ms", forKey: .type); try c.encode(ms, forKey: .ms)
            case .afterBeats(let b): try c.encode("after_beats", forKey: .type); try c.encode(b, forKey: .beats)
            case .nextBar: try c.encode("next_bar", forKey: .type)
            case .nextPhrase: try c.encode("next_phrase", forKey: .type)
            }
        }
    }

    public struct StackStep: Codable, Sendable, Equatable {
        public var scene: String
        public var fade_ms: Double = 0
        /// > 0 wins over fade_ms.
        public var fade_beats: Double = 0
        public var follow: Follow = .manual
        public var label: String? = nil
        public init(scene: String, fadeMs: Double = 0, fadeBeats: Double = 0, follow: Follow = .manual, label: String? = nil) {
            self.scene = scene; self.fade_ms = fadeMs; self.fade_beats = fadeBeats; self.follow = follow; self.label = label
        }
    }

    public struct CueStack: Codable, Sendable, Equatable, Identifiable {
        public var id: String
        public var name: String
        public var steps: [StackStep]
        public var loop: Bool = false
        public var created: Int = 0
        public var modified: Int = 0
        public init(id: String = "", name: String, steps: [StackStep], loop: Bool = false) {
            self.id = id; self.name = name; self.steps = steps; self.loop = loop
        }
    }

    public func scenes() throws -> [Scene] { try req("scene.list", as: [Scene].self) }
    @discardableResult public func saveScene(_ s: Scene) throws -> Scene { try req("scene.save", ["scene": .from(s)], as: Scene.self) }
    public func deleteScene(id: String) throws { try call("scene.delete", ["id": .string(id)]) }
    /// Fire a saved scene (fadeMs nil = the scene's own fade). In show mode this switches to scene mode.
    public func goScene(id: String, fadeMs: Double? = nil) throws {
        var p: [String: LightJSON] = ["id": .string(id)]
        if let f = fadeMs { p["fade_ms"] = .number(f) }
        try call("scene.go", .object(p))
    }
    /// Fire an unsaved scene (preview while editing).
    public func previewScene(_ s: Scene, fadeMs: Double = 0) throws { try call("scene.go", ["scene": .from(s), "fade_ms": .number(fadeMs)]) }
    public func releaseScene(fadeMs: Double = 500) throws { try call("scene.release", ["fade_ms": .number(fadeMs)]) }
    /// Save what's on stage now as a static scene.
    @discardableResult public func recordScene(name: String) throws -> Scene { try req("scene.record", ["name": .string(name)], as: Scene.self) }

    public func cueStacks() throws -> [CueStack] { try req("stack.list", as: [CueStack].self) }
    @discardableResult public func saveCueStack(_ s: CueStack) throws -> CueStack { try req("stack.save", ["stack": .from(s)], as: CueStack.self) }
    public func deleteCueStack(id: String) throws { try call("stack.delete", ["id": .string(id)]) }
    public func loadCueStack(id: String, go: Bool = false) throws { try call("stack.load", ["id": .string(id), "go": .bool(go)]) }
    /// GO (id = load that stack and fire step 1 if it isn't the loaded one).
    public func stackGo(id: String? = nil) throws { try call("stack.go", id.map { ["id": .string($0)] } ?? [:]) }
    public func stackBack() throws { try call("stack.back") }
    public func stackGoto(_ index: Int) throws { try call("stack.goto", ["index": .number(Double(index))]) }
    public func releaseCueStack(fadeMs: Double = 500) throws { try call("stack.release", ["fade_ms": .number(fadeMs)]) }

    // MARK: show timeline editor

    /// Editor state after an operation.
    public struct EditState: Codable, Sendable { public var index: Int?; public var can_undo, can_redo: Int; public var dirty: Bool }
    public struct EditInfo: Codable, Sendable {
        public var version, parent: Int; public var edited_at: Int
        public var base_generator: String; public var base_seed: Int; public var base_style: String; public var ops: Int
    }
    /// The show JSON (schema in LIGHTING.md) + editor state.
    public struct ShowEdit: Decodable, Sendable { public var show: LightJSON?; public var state: EditState; public var changed: Bool? }
    public struct ShowVersion: Codable, Sendable, Identifiable {
        public var id, source, generator, style: String; public var seed: Int
        public var edit_version: Int?; public var archived_ms: Int; public var cues: Int
    }

    /// Timeline editor operations (times in the show's timebase, beats for generated shows).
    public struct ShowOp: Sendable {
        public var json: LightJSON
        public init(_ json: LightJSON) { self.json = json }
        static func op(_ name: String, _ f: [String: LightJSON]) -> ShowOp {
            var o = f; o["op"] = .string(name); return ShowOp(.object(o))
        }
        /// `cue`: {"start","end","color",…} (show cue JSON).
        /// A Build segment [start, end) (show timebase units) on groups (empty = "all", on top), then a
        /// `hitBeats` drop hit. Kept by regenerate-section; move/resize like any cue.
        public static func insertBuild(start: Double, end: Double, groups: [String] = [], params: BuildParams = .init(), hitBeats: Double = 2) -> ShowOp {
            op("insert_build", ["start": .number(start), "end": .number(end), "groups": .array(groups.map { .string($0) }),
                                "params": .from(params), "hit_beats": .number(hitBeats)])
        }
        public static func addCue(group: String, cue: LightJSON) -> ShowOp { op("add_cue", ["group": .string(group), "cue": cue]) }
        public static func addCue(track: Int, cue: LightJSON) -> ShowOp { op("add_cue", ["track": .number(Double(track)), "cue": cue]) }
        public static func moveCue(track: Int, index: Int, start: Double) -> ShowOp {
            op("move_cue", ["track": .number(Double(track)), "index": .number(Double(index)), "start": .number(start)])
        }
        public static func resizeCue(track: Int, index: Int, start: Double? = nil, end: Double? = nil) -> ShowOp {
            var f: [String: LightJSON] = ["track": .number(Double(track)), "index": .number(Double(index))]
            if let s = start { f["start"] = .number(s) }
            if let e = end { f["end"] = .number(e) }
            return op("resize_cue", f)
        }
        public static func deleteCue(track: Int, index: Int) -> ShowOp { op("delete_cue", ["track": .number(Double(track)), "index": .number(Double(index))]) }
        /// patch: {"color":{…}} / {"intensity":0.5} / {"effect":{…}} / {"effect":null} …
        public static func setCue(track: Int, index: Int, patch: LightJSON) -> ShowOp {
            op("set_cue", ["track": .number(Double(track)), "index": .number(Double(index)), "patch": patch])
        }
        public static func setCues(_ items: [(track: Int, index: Int)], patch: LightJSON) -> ShowOp {
            op("set_cues", ["items": refs(items), "patch": patch])
        }
        public static func moveCues(_ items: [(track: Int, index: Int)], delta: Double) -> ShowOp { op("move_cues", ["items": refs(items), "delta": .number(delta)]) }
        public static func deleteCues(_ items: [(track: Int, index: Int)]) -> ShowOp { op("delete_cues", ["items": refs(items)]) }
        public static func copyRange(start: Double, end: Double, to: Double, tracks: [Int]? = nil) -> ShowOp {
            var f: [String: LightJSON] = ["start": .number(start), "end": .number(end), "to": .number(to)]
            if let t = tracks { f["tracks"] = .array(t.map { .number(Double($0)) }) }
            return op("copy_range", f)
        }
        public static func copySection(from: Int, to: Int, tracks: [Int]? = nil) -> ShowOp {
            var f: [String: LightJSON] = ["from": .number(Double(from)), "to": .number(Double(to))]
            if let t = tracks { f["tracks"] = .array(t.map { .number(Double($0)) }) }
            return op("copy_section", f)
        }
        public static func clearRange(start: Double, end: Double, tracks: [Int]? = nil) -> ShowOp {
            var f: [String: LightJSON] = ["start": .number(start), "end": .number(end)]
            if let t = tracks { f["tracks"] = .array(t.map { .number(Double($0)) }) }
            return op("clear_range", f)
        }
        public static func setSection(index: Int, kind: String? = nil, label: String? = nil, why: String? = nil) -> ShowOp {
            var f: [String: LightJSON] = ["index": .number(Double(index))]
            if let k = kind { f["kind"] = .string(k) }
            if let l = label { f["label"] = .string(l) }
            if let w = why { f["why"] = .string(w) }
            return op("set_section", f)
        }
        public static func addTrack(group: String) -> ShowOp { op("add_track", ["group": .string(group)]) }
        public static func removeTrack(_ track: Int) -> ShowOp { op("remove_track", ["track": .number(Double(track))]) }
        static func refs(_ items: [(track: Int, index: Int)]) -> LightJSON {
            .array(items.map { ["track": .number(Double($0.track)), "index": .number(Double($0.index))] })
        }
    }

    /// Open the track's active show in the editor (kept open until close; decks playing it preview edits live).
    public func openShow(trackId: String, reload: Bool = false) throws -> ShowEdit {
        try req("show.open", ["track_id": .string(trackId), "reload": .bool(reload)], as: ShowEdit.self)
    }
    @discardableResult
    public func applyEdit(trackId: String, _ op: ShowOp, returnShow: Bool = true) throws -> ShowEdit {
        try req("show.apply", ["track_id": .string(trackId), "op": op.json, "return_show": .bool(returnShow)], as: ShowEdit.self)
    }
    @discardableResult public func undoShowEdit(trackId: String) throws -> ShowEdit { try req("show.undo", ["track_id": .string(trackId)], as: ShowEdit.self) }
    @discardableResult public func redoShowEdit(trackId: String) throws -> ShowEdit { try req("show.redo", ["track_id": .string(trackId)], as: ShowEdit.self) }
    /// Save as the track's user-edited show (re-generation never overwrites it).
    @discardableResult public func saveShowEdit(trackId: String) throws -> EditInfo {
        struct R: Decodable { var edit: EditInfo }
        return try req("show.save", ["track_id": .string(trackId)], as: R.self).edit
    }
    public func closeShowEditor(trackId: String, discard: Bool = false) throws { try call("show.close", ["track_id": .string(trackId), "discard": .bool(discard)]) }
    public func showVersions(trackId: String) throws -> [ShowVersion] { try req("show.versions", ["track_id": .string(trackId)], as: [ShowVersion].self) }
    /// Make an archived version ("generated" = the kept-aside newer generated show) active.
    @discardableResult public func restoreShowVersion(trackId: String, version: String) throws -> LightJSON {
        try call("show.restore", ["track_id": .string(trackId), "version": .string(version)])
    }
    /// The app wrote or removed show files itself: decks on Pro DJ Link look for their shows again.
    public func showsChanged() { _ = pe_light_command(engine.h, #"{"type":"shows_changed"}"#) }
    @discardableResult public func adoptGeneratedShow(trackId: String) throws -> LightJSON { try call("show.adopt_generated", ["track_id": .string(trackId)]) }

    /// Regenerate one section with other parameters (style name or GenParams JSON; nil = the show's
    /// style with a new seed). Undoable. May decode the track the first time: runs off the main thread.
    public func regenerateSection(trackId: String, section: Int, params: LightJSON? = nil) async throws -> ShowEdit {
        let me = self
        return try await Task.detached(priority: .userInitiated) {
            var p: [String: LightJSON] = ["track_id": .string(trackId), "section": .number(Double(section))]
            if let params { p["params"] = params }
            return try me.req("show.regenerate_section", .object(p), as: ShowEdit.self)
        }.value
    }

    // MARK: venue editor

    public struct Channel: Codable, Sendable, Equatable {
        public var offset: Int; public var kind: String; public var name: String?; public var cell: Int?; public var `default`: Int?
    }
    public struct ProfileMode: Codable, Sendable, Equatable { public var name: String; public var channels: [Channel]; public var cells: Int? }
    public struct FixtureProfile: Codable, Sendable, Equatable, Identifiable {
        public var id, name, maker, kind: String; public var modes: [ProfileMode]
        public var beam_angle: Float?; public var origin: String; public var notes: [String]?
    }
    public struct VenueFixture: Codable, Sendable, Equatable, Identifiable {
        public var id: UInt32; public var name, kind: String; public var profile, maker, mode: String?
        public var universe, address: Int; public var channels: [Channel]; public var cells: Int?
        public var position: [Float]?; public var beam_angle: Float?
        /// Rest beam direction (unit vector) and "floor" | "truss" | "wall" (visualizer).
        public var aim: [Float]?; public var mount: String?; public var profile_id: String?
    }
    public struct VenueGroup: Codable, Sendable, Equatable { public var name: String; public var fixtures: [UInt32] }
    public struct VenueDoc: Codable, Sendable, Equatable {
        public var version: Int; public var name: String; public var source: String?
        public var fixtures: [VenueFixture]; public var groups: [VenueGroup]; public var notes: [String]?
    }
    public struct VenueEditState: Codable, Sendable { public var ids: [UInt32]; public var problems: [String]; public var can_undo, can_redo: Int; public var dirty: Bool }
    public struct VenueEdit: Decodable, Sendable { public var venue: VenueDoc; public var state: VenueEditState; public var changed: Bool? }
    public struct VenueList: Decodable, Sendable { public var venues: [String]; public var running: String? }

    public struct VenueOp: Sendable {
        public var json: LightJSON
        public init(_ json: LightJSON) { self.json = json }
        static func op(_ name: String, _ f: [String: LightJSON]) -> VenueOp { var o = f; o["op"] = .string(name); return VenueOp(.object(o)) }
        static func v3(_ v: [Float]) -> LightJSON { .array(v.map { .number(Double($0)) }) }
        static func ids(_ v: [UInt32]) -> LightJSON { .array(v.map { .number(Double($0)) }) }
        /// nil universe/address = next free slot; positions step by `spacing` for count > 1.
        public static func addFixture(profile: String, mode: String? = nil, name: String? = nil, universe: Int? = nil,
                                      address: Int? = nil, position: [Float]? = nil, spacing: [Float]? = nil,
                                      aim: [Float]? = nil, mount: String? = nil, count: Int = 1, group: String? = nil) -> VenueOp {
            var f: [String: LightJSON] = ["profile": .string(profile), "count": .number(Double(count))]
            if let mode { f["mode"] = .string(mode) }
            if let name { f["name"] = .string(name) }
            if let universe { f["universe"] = .number(Double(universe)) }
            if let address { f["address"] = .number(Double(address)) }
            if let position { f["position"] = v3(position) }
            if let spacing { f["spacing"] = v3(spacing) }
            if let aim { f["aim"] = v3(aim) }
            if let mount { f["mount"] = .string(mount) }
            if let group { f["group"] = .string(group) }
            return op("add_fixture", f)
        }
        public static func removeFixture(_ id: UInt32) -> VenueOp { op("remove_fixture", ["id": .number(Double(id))]) }
        public static func patch(_ id: UInt32, universe: Int, address: Int) -> VenueOp {
            op("patch", ["id": .number(Double(id)), "universe": .number(Double(universe)), "address": .number(Double(address))])
        }
        public static func autoPatch(ids: [UInt32]? = nil, universe: Int? = nil) -> VenueOp {
            var f: [String: LightJSON] = [:]
            if let ids { f["ids"] = Self.ids(ids) }
            if let universe { f["universe"] = .number(Double(universe)) }
            return op("auto_patch", f)
        }
        public static func place(_ id: UInt32, position: [Float]? = nil, aim: [Float]? = nil, clearAim: Bool = false,
                                 mount: String? = nil, beamAngle: Float? = nil) -> VenueOp {
            var f: [String: LightJSON] = ["id": .number(Double(id)), "clear_aim": .bool(clearAim)]
            if let position { f["position"] = v3(position) }
            if let aim { f["aim"] = v3(aim) }
            if let mount { f["mount"] = .string(mount) }
            if let beamAngle { f["beam_angle"] = .number(Double(beamAngle)) }
            return op("place", f)
        }
        public static func renameFixture(_ id: UInt32, _ name: String) -> VenueOp { op("rename_fixture", ["id": .number(Double(id)), "name": .string(name)]) }
        public static func setMode(_ id: UInt32, _ mode: String) -> VenueOp { op("set_mode", ["id": .number(Double(id)), "mode": .string(mode)]) }
        public static func setGroup(_ name: String, fixtures: [UInt32]) -> VenueOp { op("set_group", ["name": .string(name), "fixtures": ids(fixtures)]) }
        public static func addToGroup(_ name: String, _ f: [UInt32]) -> VenueOp { op("add_to_group", ["name": .string(name), "ids": ids(f)]) }
        public static func removeFromGroup(_ name: String, _ f: [UInt32]) -> VenueOp { op("remove_from_group", ["name": .string(name), "ids": ids(f)]) }
        public static func deleteGroup(_ name: String) -> VenueOp { op("delete_group", ["name": .string(name)]) }
        public static func renameGroup(_ from: String, to: String) -> VenueOp { op("rename_group", ["from": .string(from), "to": .string(to)]) }
        public static func moveFixture(_ id: UInt32, to: Int) -> VenueOp { op("move_fixture", ["id": .number(Double(id)), "to": .number(Double(to))]) }
    }

    public func venueList() throws -> VenueList { try req("venue.list", as: VenueList.self) }
    public func venueDoc(_ name: String) throws -> VenueEdit { try req("venue.get", ["name": .string(name)], as: VenueEdit.self) }
    /// New empty venue, or a copy of `from`.
    @discardableResult public func createVenue(_ name: String, from: String? = nil) throws -> VenueDoc {
        try req("venue.create", from.map { ["name": .string(name), "from": .string($0)] } ?? ["name": .string(name)], as: VenueDoc.self)
    }
    @discardableResult public func renameVenue(_ from: String, to: String) throws -> VenueDoc { try req("venue.rename", ["from": .string(from), "to": .string(to)], as: VenueDoc.self) }
    public func deleteVenue(_ name: String) throws { try call("venue.delete", ["name": .string(name)]) }
    public func openVenue(_ name: String, reload: Bool = false) throws -> VenueEdit { try req("venue.open", ["name": .string(name), "reload": .bool(reload)], as: VenueEdit.self) }
    /// Applies to the open editor; if this venue is the running one the rig follows at once (live: false = don't).
    @discardableResult public func applyVenueEdit(_ name: String, _ op: VenueOp, live: Bool = true) throws -> VenueEdit {
        try req("venue.apply", ["name": .string(name), "op": op.json, "live": .bool(live)], as: VenueEdit.self)
    }
    @discardableResult public func undoVenueEdit(_ name: String) throws -> VenueEdit { try req("venue.undo", ["name": .string(name)], as: VenueEdit.self) }
    @discardableResult public func redoVenueEdit(_ name: String) throws -> VenueEdit { try req("venue.redo", ["name": .string(name)], as: VenueEdit.self) }
    public func saveVenue(_ name: String) throws { try call("venue.save", ["name": .string(name)]) }
    public func closeVenueEditor(_ name: String, discard: Bool = false) throws { try call("venue.close", ["name": .string(name), "discard": .bool(discard)]) }
    /// Switch the running rig to a venue without restarting the output.
    public func useVenue(_ name: String) throws { try call("venue.use", ["name": .string(name)]) }
    public func fixtureProfiles() throws -> [FixtureProfile] { try req("profiles.list", as: [FixtureProfile].self) }
    @discardableResult public func saveFixtureProfile(_ p: FixtureProfile) throws -> FixtureProfile { try req("profile.save", ["profile": .from(p)], as: FixtureProfile.self) }
    public func deleteFixtureProfile(id: String) throws { try call("profile.delete", ["id": .string(id)]) }

    // MARK: control surface (Control One MIDI port; input only, nothing is sent to the device)

    public struct ControlBinding: Codable, Sendable, Equatable {
        /// "note:1:36" / "cc:1:71" / "pb:1".
        public var input: String
        /// Action JSON fields flattened: {"action":"override","override":{…}} etc.
        public var action: String
        public var label: String?
        public var led: LightJSON?
        public var extra: [String: LightJSON] = [:]
        enum Fixed: String { case input, action, label, led }
        struct Key: CodingKey {
            var stringValue: String; var intValue: Int? { nil }
            init(stringValue s: String) { stringValue = s }
            init?(intValue: Int) { nil }
        }
        public init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: Key.self)
            input = try c.decode(String.self, forKey: Key(stringValue: "input"))
            action = try c.decode(String.self, forKey: Key(stringValue: "action"))
            label = try c.decodeIfPresent(String.self, forKey: Key(stringValue: "label"))
            led = try c.decodeIfPresent(LightJSON.self, forKey: Key(stringValue: "led"))
            for k in c.allKeys where Fixed(rawValue: k.stringValue) == nil {
                extra[k.stringValue] = try c.decode(LightJSON.self, forKey: k)
            }
        }
        public func encode(to encoder: Encoder) throws {
            var c = encoder.container(keyedBy: Key.self)
            try c.encode(input, forKey: Key(stringValue: "input"))
            try c.encode(action, forKey: Key(stringValue: "action"))
            try c.encodeIfPresent(label, forKey: Key(stringValue: "label"))
            try c.encodeIfPresent(led, forKey: Key(stringValue: "led"))
            for (k, v) in extra { try c.encode(v, forKey: Key(stringValue: k)) }
        }
    }
    public struct ControlMap: Codable, Sendable, Equatable {
        public var name, device: String; public var bindings: [ControlBinding]; public var source: String?; public var notes: [String]?
    }
    public struct ControlStatus: Decodable, Sendable {
        public var connected, mock: Bool; public var port: String?; public var map_name, map_source: String?
        public var bindings: Int; public var conflicts: [String]; public var learning: LightJSON?; public var learned: LightJSON?
        public var input_log: [String]; public var led_log: [String]; public var leds_computed: Int; public var output: String
    }
    public struct ControlPorts: Decodable, Sendable { public var inputs: [String]; public var control_one: String? }

    /// Actions a control can be learned to (JSON: {"action":"master"} …; LIGHTING.md).
    public enum ControlAction {
        public static let master: LightJSON = ["action": "master"]
        public static let blackout: LightJSON = ["action": "blackout"]
        public static let releaseOverrides: LightJSON = ["action": "release_overrides"]
        public static let strobeRate: LightJSON = ["action": "strobe_rate"]
        public static let chaseSpeed: LightJSON = ["action": "chase_speed"]
        public static let sceneRelease: LightJSON = ["action": "scene_release"]
        public static let sceneMix: LightJSON = ["action": "scene_mix"]
        public static let stackBack: LightJSON = ["action": "stack_back"]
        public static let fogHold: LightJSON = ["action": "fog_hold"]
        public static let fogBurst: LightJSON = ["action": "fog_burst"]
        public static func override(_ o: Override) -> LightJSON { ["action": "override", "override": .from(o)] }
        public static func scene(id: String) -> LightJSON { ["action": "scene", "id": .string(id)] }
        public static func sceneSlot(_ n: Int) -> LightJSON { ["action": "scene_slot", "slot": .number(Double(n))] }
        public static func stackGo(id: String? = nil) -> LightJSON { id.map { ["action": "stack_go", "id": .string($0)] } ?? ["action": "stack_go"] }
        public static func mode(_ m: LiveMode) -> LightJSON { ["action": "mode", "mode": .string(m.rawValue)] }
    }

    public func controlStatus() throws -> ControlStatus { try req("control.status", as: ControlStatus.self) }
    public func controlPorts() throws -> ControlPorts { try req("control.ports", as: ControlPorts.self) }
    /// Open a MIDI input (nil = the Control One's port). Input only.
    @discardableResult public func connectControl(port: String? = nil) throws -> LightJSON { try call("control.connect", port.map { ["port": .string($0)] } ?? [:]) }
    public func disconnectControl() throws { try call("control.disconnect") }
    /// Pick up a surface that was plugged in, let go of one that was unplugged (its held buttons are released).
    /// Asks the MIDI system for its ports: call it off the main thread, every couple of seconds.
    public func checkControl() { _ = try? call("control.check") }
    /// Simulated interface: a surface with no device; drive it with `injectMIDI`.
    public func setControlMock(_ on: Bool) throws { try call("control.mock", ["on": .bool(on)]) }
    public func injectMIDI(_ bytes: [UInt8]) throws { try call("control.midi_in", ["bytes": .array(bytes.map { .number(Double($0)) })]) }
    public func controlMap() throws -> ControlMap { try req("control.map", as: ControlMap.self) }
    public func setControlMap(_ m: ControlMap) throws { try call("control.map.set", ["map": .from(m)]) }
    @discardableResult public func resetControlMap() throws -> ControlMap { try req("control.map.reset", as: ControlMap.self) }
    public func deleteControlBinding(input: String) throws { try call("control.binding.delete", ["input": .string(input)]) }
    /// MIDI learn: the next control touched gets `action` (poll controlStatus().learned).
    public func learnControl(_ action: LightJSON) throws { try call("control.learn", ["action": action]) }
    public func cancelLearn() throws { try call("control.learn.cancel") }
    /// Re-read scenes / stacks for pads after editing them.
    public func refreshControl() throws { try call("control.refresh") }
}
