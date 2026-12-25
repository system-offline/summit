import CPerformEngine
import Foundation

// [fx] Beat FX (FX1, FX2, PAD FX), stem FX and colour FX: state from pe_fx_json, commands via pe_command_json.

public struct FXUnitState: Decodable, Equatable, Sendable {
    public var kind: String
    public var beats: Double
    public var ms: Double
    public var depth: Double
    public var on: Bool
    /// 0..<EngineFrame.maxDecks = deck, `FXChannel.master` = master
    public var channel: Int
    /// bits: 1 vocals, 2 drums, 4 bass, 8 inst; 0 = whole channel
    public var part: Int
    public var active: Bool
    public var needs_stems: Bool
    public var bpm: Double
    public var time_ms: Double
    public var locked: Bool
    /// The effect's second knob (0.5 = as made), the ranges it works on (1 low, 2 mid, 4 high), FX QUANTIZE and the
    /// tapped tempo (0 = each track's own); the last two are the same for every unit.
    public var param = 0.5
    public var bands = 7
    public var quantize = true
    public var tempo = 0.0
    public static let off = FXUnitState(kind: "echo", beats: 0.5, ms: 0, depth: 0.5, on: false, channel: FXChannel.master, part: 0,
                                        active: false, needs_stems: false, bpm: 120, time_ms: 0, locked: false)
}

/// FX channel values (`fx_channel`, `FXUnitState.channel`).
public enum FXChannel {
    /// Crossfader side A bus (`PE_FX_CF_A`).
    public static let cfA = Int(PE_FX_CF_A)
    /// Crossfader side B bus (`PE_FX_CF_B`).
    public static let cfB = Int(PE_FX_CF_B)
    /// Sampler bus (`PE_FX_SAMPLER`).
    public static let sampler = Int(PE_FX_SAMPLER)
    /// The master bus (`PE_FX_MASTER`). Decks are 0..<EngineFrame.maxDecks.
    public static let master = Int(PE_FX_MASTER)
    public static func isDeck(_ c: Int) -> Bool { c >= 0 && c < EngineFrame.maxDecks }
}

public struct FXColourState: Decodable, Equatable, Sendable {
    public var kind: String
    public var value: [Double]
    public var active: [Bool]
    /// PARAMETER of the type chosen (Filter: its resonance).
    public var param = 0.5
}

/// [build] One knob per deck that builds tension and lets go on the beat.
public struct FXBuildState: Decodable, Equatable, Sendable {
    public var kind = "lift"
    /// The color knobs turn Build now (the app's and a controller's).
    public var knobs = false
    /// 0.5 = off.
    public var value = [Double](repeating: 0.5, count: EngineFrame.maxDecks)
    public var active = [Bool](repeating: false, count: EngineFrame.maxDecks)
    /// Let go, waiting for the beat.
    public var waiting = [Bool](repeating: false, count: EngineFrame.maxDecks)
    /// Let go with the knob still turned.
    public var spent = [Bool](repeating: false, count: EngineFrame.maxDecks)
    public init() {}
}

public struct FXState: Decodable, Equatable, Sendable {
    public var units: [FXUnitState]
    public var colour: FXColourState
    public var build = FXBuildState()
    public var beats: [Double]
    public static let empty = FXState(units: [.off, .off, .off],
                                      colour: FXColourState(kind: "filter", value: [0.5, 0.5, 0.5, 0.5], active: [false, false, false, false]),
                                      beats: [0.03125, 0.0625, 0.125, 0.25, 0.5, 0.75, 1, 2, 4, 8, 16])
}

extension FXState {
    /// [zerocopy] Kind names by index, fetched once (static strings in the engine).
    static let kindNames: [String] = (0..<64).map { i -> String? in pe_fx_kind_name(UInt32(i)).map { String(cString: $0) } }
        .prefix { $0 != nil }.map { $0! }
    static let colourNames: [String] = (0..<64).map { i -> String? in pe_fx_colour_name(UInt32(i)).map { String(cString: $0) } }
        .prefix { $0 != nil }.map { $0! }

    static let buildNames: [String] = (0..<16).map { i -> String? in pe_fx_build_name(UInt32(i)).map { String(cString: $0) } }
        .prefix { $0 != nil }.map { $0! }

    init(raw f: PEFxFrame) {
        func unit(_ u: PEFxUnit) -> FXUnitState {
            let k = Int(u.kind)
            return FXUnitState(kind: k < Self.kindNames.count ? Self.kindNames[k] : "echo", beats: u.beats, ms: u.ms, depth: u.depth,
                               on: u.on, channel: Int(u.channel), part: Int(u.part), active: u.active,
                               needs_stems: u.needs_stems, bpm: u.bpm, time_ms: u.time_ms, locked: u.locked,
                               param: u.param, bands: Int(u.bands), quantize: f.quantize, tempo: f.tempo)
        }
        let c = Int(f.colour_kind)
        let value = withUnsafeBytes(of: f.colour_value) { Array($0.bindMemory(to: Double.self)) }
        let active = withUnsafeBytes(of: f.colour_active) { Array($0.bindMemory(to: Bool.self)) }
        self.init(units: [unit(f.units.0), unit(f.units.1), unit(f.units.2)],
                  colour: FXColourState(kind: c < Self.colourNames.count ? Self.colourNames[c] : "filter", value: value, active: active, param: f.colour_param),
                  beats: FXState.empty.beats)
        build.kind = Int(f.build_kind) < Self.buildNames.count ? Self.buildNames[Int(f.build_kind)] : "lift"
        build.knobs = f.build_knobs
        build.value = withUnsafeBytes(of: f.build_value) { Array($0.bindMemory(to: Double.self)) }
        build.active = withUnsafeBytes(of: f.build_active) { Array($0.bindMemory(to: Bool.self)) }
        build.waiting = withUnsafeBytes(of: f.build_waiting) { Array($0.bindMemory(to: Bool.self)) }
        build.spent = withUnsafeBytes(of: f.build_spent) { Array($0.bindMemory(to: Bool.self)) }
    }
}

extension Engine {
    /// [zerocopy] From the shared region (fixed C struct the audio thread publishes): no JSON, no call.
    public func fxState() -> FXState {
        if JSONGate.bypass { return fxStateJSON() }
        var f = PEFxFrame()
        _ = pe_shared_copy_fx(shared, &f)
        return FXState(raw: f)
    }

    /// The old JSON path (`pe_fx_json`), for comparison tests only.
    public func fxStateJSON() -> FXState {
        guard let p = pe_fx_json(h) else { return .empty }
        defer { pe_string_free(p) }
        jsonDecodes &+= 1; JSONGate.countUngated(#function)
        return (try? JSONDecoder().decode(FXState.self, from: Data(String(cString: p).utf8))) ?? .empty
    }

    /// One FX command: `type` is fx_select, fx_beats, fx_beat_step, fx_time, fx_depth, fx_on, fx_channel, fx_part,
    /// fx_pad, colour_select, colour or stem_part; `fields` are its other keys.
    public func fx(_ type: String, _ fields: [String: Any]) {
        var o = fields
        o["type"] = type
        guard let d = try? JSONSerialization.data(withJSONObject: o), let s = String(data: d, encoding: .utf8) else { return }
        _ = pe_command_json(h, s)
    }
}
