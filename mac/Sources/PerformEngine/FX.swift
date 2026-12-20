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
    public static let off = FXUnitState(kind: "echo", beats: 0.5, ms: 0, depth: 0.5, on: false, channel: FXChannel.master, part: 0,
                                        active: false, needs_stems: false, bpm: 120, time_ms: 0, locked: false)
}

/// FX channel values (`fx_channel`, `FXUnitState.channel`).
public enum FXChannel {
    /// The master bus (`PE_FX_MASTER`). Decks are 0..<EngineFrame.maxDecks.
    public static let master = Int(PE_FX_MASTER)
    public static func isDeck(_ c: Int) -> Bool { c >= 0 && c < EngineFrame.maxDecks }
}

public struct FXColourState: Decodable, Equatable, Sendable {
    public var kind: String
    public var value: [Double]
    public var active: [Bool]
}

public struct FXState: Decodable, Equatable, Sendable {
    public var units: [FXUnitState]
    public var colour: FXColourState
    public var beats: [Double]
    public static let empty = FXState(units: [.off, .off, .off],
                                      colour: FXColourState(kind: "filter", value: [0.5, 0.5, 0.5, 0.5], active: [false, false, false, false]),
                                      beats: [0.0625, 0.125, 0.25, 0.5, 0.75, 1, 2, 4, 8, 16])
}

extension Engine {
    public func fxState() -> FXState {
        guard let p = pe_fx_json(h) else { return .empty }
        defer { pe_string_free(p) }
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
