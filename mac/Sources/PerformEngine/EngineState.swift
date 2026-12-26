import CPerformEngine
import Foundation

/// The full engine state (slow path), decoded from the state JSON in perform/DESIGN.md.
/// Everything per-frame is also in `EngineFrame`; this adds paths, errors, the MIDI "why" log
/// and the output device.
public struct EngineState: Decodable, Sendable {
    public var sampleRate: Int
    public var decks: [Deck]
    public var crossfader: Double
    public var masterVolume: Double
    public var headphoneVolume: Double
    public var cueMix: Double
    public var headphoneMode: String
    public var levels: Levels
    public var midi: Midi
    public var output: Output
    public var seq: UInt64
    public var time: Double

    public struct Deck: Decodable, Sendable {
        public var path: String?
        public var status: String
        public var error: String?
        /// The file is damaged: this many seconds of it are silence, or missing at the end.
        public var damaged: Double?
        public var duration: Double
        public var position: Double
        public var playing: Bool
        public var bpm: Double?
        public var rate: Double
        public var effectiveBpm: Double?
        public var keylock: Bool
        public var pitchRange: Double
        public var volume: Double
        public var eq: EQ
        public var filter: Double
        public var pfl: Bool
        public var cuePoint: Double
        public var hotcues: [Double?]
        public var loop: Loop?
        public var beatOffset: Double
        public var pitch: Double
        public var synced: Bool
        public var scratching: Bool
        public var loadMs: Double?
        /// Additive (4 decks / XDJ-AZ): memory cues (seconds, sorted), slip, crossfader side.
        public var memoryCues: [Double]?
        public var slip: Bool?
        public var crossfaderAssign: String?
    }

    public struct EQ: Decodable, Sendable { public var low, mid, high: Double }
    public struct Loop: Decodable, Sendable { public var start, end, beats: Double }
    public struct Levels: Decodable, Sendable { public var master, cue: [Float] }

    public struct Midi: Decodable, Sendable {
        public var connected: Bool
        public var port: String?
        public var shift: Bool
        public var vinyl: Bool
        /// The controller's "why" view: last ~50 messages, oldest first.
        public var recent: [MidiLogEntry]
    }

    public struct MidiLogEntry: Decodable, Sendable {
        /// Hex, e.g. "B1 0A 01".
        public var bytes: String
        /// The command it produced, as compact JSON text (same form `Engine.send(json:)` takes).
        public var command: String?
        /// Why, when it isn't obvious ("shift layer", "soft takeover: waiting (...)", "unmapped: FX pad").
        public var note: String?

        enum CodingKeys: String, CodingKey { case bytes, command, note }

        public init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            bytes = try c.decode(String.self, forKey: .bytes)
            note = try c.decodeIfPresent(String.self, forKey: .note)
            command = try c.decodeIfPresent(JSONText.self, forKey: .command)?.text
        }
    }

    public struct Output: Decodable, Sendable {
        /// Current device name; nil while there is none (decks keep running silently).
        public var device: String?
        public var bufferFrames: Int?
        public var deviceSampleRate: Int?
        public var resampling: Bool
        public var switches: Int
        public var lastEvent: String?
        public var error: String?
        /// Set when the requested buffer was raised to the rate's minimum (plain English).
        public var bufferNote: String?
        /// [audioout] CoreAudio UID of the device in use.
        public var uid: String?
        /// [audioout] The picked device is missing and the system default plays (plain English).
        public var fallback: String?
        /// [audioout] Live pairs (0-based first channel): master nil = the stereo headphone mix.
        public var masterPair: Int?
        public var phonesPair: Int?
        public var channels: Int?
        public var load: Float
        public var loadMax: Float
    }

    static let decoder: JSONDecoder = {
        let d = JSONDecoder()
        d.keyDecodingStrategy = .convertFromSnakeCase
        return d
    }()
}

/// Any JSON value, re-serialised as compact text.
private struct JSONText: Decodable {
    var text: String
    init(from decoder: Decoder) throws {
        let v = try JSONValue(from: decoder)
        text = v.text
    }
}

private enum JSONValue: Decodable {
    case null, bool(Bool), number(Double), string(String), array([JSONValue]), object([(String, JSONValue)])

    struct Key: CodingKey {
        var stringValue: String
        var intValue: Int? { nil }
        init(stringValue: String) { self.stringValue = stringValue }
        init?(intValue: Int) { nil }
    }

    init(from decoder: Decoder) throws {
        if let c = try? decoder.container(keyedBy: Key.self) {
            self = .object(try c.allKeys.sorted { $0.stringValue < $1.stringValue }.map {
                ($0.stringValue, try c.decode(JSONValue.self, forKey: $0))
            })
            return
        }
        if var c = try? decoder.unkeyedContainer() {
            var a: [JSONValue] = []
            while !c.isAtEnd { a.append(try c.decode(JSONValue.self)) }
            self = .array(a)
            return
        }
        let c = try decoder.singleValueContainer()
        if c.decodeNil() { self = .null }
        else if let b = try? c.decode(Bool.self) { self = .bool(b) }
        else if let n = try? c.decode(Double.self) { self = .number(n) }
        else { self = .string(try c.decode(String.self)) }
    }

    var text: String {
        switch self {
        case .null: return "null"
        case .bool(let b): return b ? "true" : "false"
        case .number(let n): return n == n.rounded() && abs(n) < 1e15 ? String(Int64(n)) : String(n)
        case .string(let s):
            let d = (try? JSONSerialization.data(withJSONObject: s, options: [.fragmentsAllowed])) ?? Data()
            return String(decoding: d, as: UTF8.self)
        case .array(let a): return "[" + a.map(\.text).joined(separator: ",") + "]"
        case .object(let o): return "{" + o.map { JSONValue.string($0.0).text + ":" + $0.1.text }.joined(separator: ",") + "}"
        }
    }
}

/// [zerocopy] The 4 Hz status poll's slice of the state (`pe_status_json`): output, MIDI, per-deck status / error /
/// memory cues. Nothing in it moves while decks play, so the poll decodes it only when something changed.
public struct EngineStatus: Decodable, Sendable {
    public var sampleRate: Int
    public var output: EngineState.Output
    public var midi: EngineState.Midi
    public var decks: [Deck]
    public struct Deck: Decodable, Sendable {
        public var status: String
        public var error: String?
        public var memoryCues: [Double]?
        /// "a", "thru" or "b".
        public var crossfaderAssign: String?
    }
}

extension Engine {
    /// [zerocopy] Output / MIDI / deck-status for the slow poll, decoded only on a change (`JSONGate`).
    /// `recent`: include the MIDI log (the controller panel). Load comes from the frame, not from here.
    public func status(recent: Bool) -> EngineStatus? {
        guard let p = pe_status_json(h, recent) else { return nil }
        defer { pe_string_free(p) }
        return JSONGate.decode("engine.status", p, as: EngineStatus.self, decoder: EngineState.decoder)
    }
}
