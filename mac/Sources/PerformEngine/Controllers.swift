import CPerformEngine
import Foundation

// Controllers agent: Swift side of `pe_controller_call` (perform/ffi/src/controllers.rs,
// perform/CONTROLLERS.md): controller maps (summit.controller-map/1), MIDI learn, the control
// monitor, the rekordbox CSV importer, and the passive Pro DJ Link listener.

public struct ControllerAPIError: Error, LocalizedError, Sendable {
    public let message: String
    public var errorDescription: String? { message }
}

public enum ControllerAPI {
    public static let decoder: JSONDecoder = {
        let d = JSONDecoder()
        d.keyDecodingStrategy = .convertFromSnakeCase
        return d
    }()
    public static let encoder: JSONEncoder = {
        let e = JSONEncoder()
        e.keyEncodingStrategy = .convertToSnakeCase
        e.outputFormatting = [.prettyPrinted, .sortedKeys]
        return e
    }()

    /// Raw call: params as a JSON string; returns the `ok` value as JSON data.
    public static func callJSON(_ engine: Engine?, _ method: String, _ params: String = "{}") throws -> Data {
        let p: UnsafeMutablePointer<CChar>? = method.withCString { m in
            params.withCString { pj in pe_controller_call(engine?.h, m, pj) }
        }
        guard let p else { throw ControllerAPIError(message: "no reply") }
        defer { pe_string_free(p) }
        let data = Data(String(cString: p).utf8)
        guard let obj = try JSONSerialization.jsonObject(with: data, options: [.fragmentsAllowed]) as? [String: Any] else {
            throw ControllerAPIError(message: "bad reply")
        }
        if let e = obj["error"] as? String { throw ControllerAPIError(message: e) }
        return try JSONSerialization.data(withJSONObject: obj["ok"] ?? NSNull(), options: [.fragmentsAllowed])
    }

    public static func call<T: Decodable>(_ engine: Engine?, _ method: String, _ params: [String: Any] = [:],
                                          as: T.Type = T.self) throws -> T {
        let pj = String(decoding: try JSONSerialization.data(withJSONObject: params), as: UTF8.self)
        return try decoder.decode(T.self, from: try callJSON(engine, method, pj))
    }

    /// Call with an Encodable value under `key` (maps, bindings), for controller `unit` (0: the main one).
    public static func call<T: Decodable, P: Encodable>(_ engine: Engine?, _ method: String, key: String, value: P, unit: Int = 0,
                                                        as: T.Type = T.self) throws -> T {
        let v = String(decoding: try encoder.encode(value), as: UTF8.self)
        return try decoder.decode(T.self, from: try callJSON(engine, method, "{\"\(key)\":\(v),\"unit\":\(unit)}"))
    }

    public static func encodeMap(_ m: ControllerMapDoc) throws -> Data { try encoder.encode(m) }
    public static func decodeMap(_ d: Data) throws -> ControllerMapDoc { try decoder.decode(ControllerMapDoc.self, from: d) }
}

/// Any JSON value (binding params).
public enum ControllerJSON: Codable, Equatable, Hashable, Sendable {
    case null, bool(Bool), number(Double), string(String), array([ControllerJSON]), object([String: ControllerJSON])

    public init(from d: Decoder) throws {
        let c = try d.singleValueContainer()
        if c.decodeNil() { self = .null }
        else if let b = try? c.decode(Bool.self) { self = .bool(b) }
        else if let n = try? c.decode(Double.self) { self = .number(n) }
        else if let s = try? c.decode(String.self) { self = .string(s) }
        else if let a = try? c.decode([ControllerJSON].self) { self = .array(a) }
        else { self = .object(try c.decode([String: ControllerJSON].self)) }
    }
    public func encode(to e: Encoder) throws {
        var c = e.singleValueContainer()
        switch self {
        case .null: try c.encodeNil()
        case .bool(let b): try c.encode(b)
        case .number(let n): try c.encode(n)
        case .string(let s): try c.encode(s)
        case .array(let a): try c.encode(a)
        case .object(let o): try c.encode(o)
        }
    }
    public subscript(_ k: String) -> ControllerJSON? {
        if case .object(let o) = self { return o[k] }
        return nil
    }
    public var number: Double? { if case .number(let n) = self { return n }; return nil }
    public var string: String? { if case .string(let s) = self { return s }; return nil }
    /// Compact text ("index 2", "beats 4").
    public var short: String {
        switch self {
        case .object(let o): return o.sorted { $0.key < $1.key }.map { "\($0.key) \($0.value.short)" }.joined(separator: ", ")
        case .number(let n): return n == n.rounded() ? String(Int(n)) : String(n)
        case .string(let s): return s
        case .bool(let b): return b ? "on" : "off"
        case .array(let a): return a.map(\.short).joined(separator: " ")
        case .null: return ""
        }
    }
}

/// One Summit function a control can do.
public struct ControllerAction: Codable, Hashable, Sendable, Identifiable {
    public let id: String
    public let kind: String   // button | absolute | relative
    public let deck: Bool
    public let param: String
    public let en: String
    public let group: String
}

public struct ControllerOptions: Codable, Equatable, Sendable {
    public var vinylDefault: Bool?
    public var jogTicksPerRev: Double?
    public var takeover: Double?
    public var pitchTakeover: Double?
    public var ledOn: Int?
    public var ledOff: Int?
    public var centerZone: Double?
}

public struct ControllerBinding: Codable, Equatable, Hashable, Sendable {
    public var midi: String
    public var lsb: String?
    public var enc: String?
    public var layer: String?
    public var deck: Int?
    public var action: String
    public var params: ControllerJSON?
    public var label: String?
    public var note: String?
    public var invert: Bool?
    public var takeover: Bool?
    public var scale: Double?
    public var pressOnly: Bool?
}

public struct ControllerLED: Codable, Equatable, Sendable {
    public var midi: String
    public var deck: Int?
    public var state: String
    public var params: ControllerJSON?
    public var on: Int?
    public var off: Int?
}

public struct ControllerFallback: Codable, Equatable, Sendable {
    public var status: String
    public var label: String
    public var pressOnly: Bool?
}

public struct ControllerUnmapped: Codable, Equatable, Hashable, Sendable {
    public var function: String
    public var midi: String?
    public var reason: String
}

/// A whole mapping (summit.controller-map/1).
public struct ControllerMapDoc: Codable, Equatable, Sendable, Identifiable {
    public var format: String?
    public var id: String
    public var name: String
    public var source: String?
    public var ports: [String]?
    public var decks: Int?
    public var routing: [Int?]?
    public var hello: [String]?
    public var goodbye: [String]?
    public var options: ControllerOptions?
    public var inputs: [ControllerBinding]
    public var outputs: [ControllerLED]?
    public var fallbacks: [ControllerFallback]?
    public var unmapped: [ControllerUnmapped]?
    public var notes: [String]?

    public init(id: String, name: String, ports: [String]) {
        self.format = "summit.controller-map/1"; self.id = id; self.name = name; self.source = "user"
        self.ports = ports; self.decks = 2; self.inputs = []
    }

    public func matches(port: String) -> Bool {
        (ports ?? []).contains { port == $0 || port.lowercased().contains($0.lowercased()) }
    }
}

public struct ControllerLearnTarget: Codable, Equatable, Sendable {
    public var action: String
    public var deck: Int?
    public var params: ControllerJSON?
    public var layer: String?
    public var label: String?
    public init(action: String, deck: Int?, params: ControllerJSON? = nil, label: String? = nil) {
        self.action = action; self.deck = deck; self.params = params; self.label = label
    }
}

public struct ControllerLearnResult: Codable, Equatable, Sendable {
    public var binding: ControllerBinding
    public var replaced: [ControllerBinding]
    public var refined: String?
}

public struct ControllerLearnState: Codable, Equatable, Sendable {
    public var armed: ControllerLearnTarget?
    public var result: ControllerLearnResult?
}

public struct ControllerMapSummary: Codable, Equatable, Sendable {
    public var id: String
    public var name: String
    public var source: String
    public var ports: [String]
    public var decks: Int
    public var inputs: Int
    public var outputs: Int
    /// It has a jog wheel.
    public var jogs: Bool?
}

public struct ControllerEngineState: Codable, Equatable, Sendable {
    public var ports: [String]
    public var connected: Bool
    public var port: String?
    public var map: ControllerMapSummary
    public var revision: UInt64
    public var shift: Bool
    public var vinyl: Bool
    public var learn: ControllerLearnState
}

/// [units] One of the connected controllers: 0 is the main one, others were added beside it.
public struct ControllerUnit: Codable, Equatable, Sendable, Identifiable {
    public var unit: Int
    public var port: String?
    public var connected: Bool
    public var on: Bool
    public var map: ControllerMapSummary
    public var revision: UInt64
    public var id: Int { unit }
}

public struct ControllerMonitorEntry: Codable, Equatable, Sendable, Identifiable {
    public var seq: UInt64
    public var bytes: String
    public var control: String
    public var value: Int
    public var label: String
    public var action: String?
    public var deck: Int?
    public var command: ControllerJSON?
    public var note: String?
    public var id: UInt64 { seq }
}

public struct RekordboxCSVFile: Codable, Equatable, Sendable, Identifiable, Hashable {
    public var file: String
    public var path: String
    public var name: String
    public var id: String { path }
}

public struct RekordboxImport: Codable, Sendable {
    public var map: ControllerMapDoc
    public var mapped: Int
    public var leds: Int
    public var unmapped: Int
}

// MARK: Pro DJ Link

public struct ProLinkDevice: Codable, Equatable, Sendable, Identifiable {
    public var number: Int
    public var name: String
    public var ip: String
    public var kind: String
    public var age: Double
    public var id: Int { number }
}

public struct ProLinkPlayer: Codable, Equatable, Sendable, Identifiable {
    public var number: Int
    public var name: String
    public var bpm: Double
    public var pitch: Double
    public var effectiveBpm: Double
    public var beatInBar: Int
    public var beatsSeen: Int
    public var playing: Bool
    public var playingSource: String
    public var onAir: Bool?
    public var master: Bool
    public var position: Double?
    public var trackLength: Double?
    public var rekordboxId: Int?
    public var trackGen: Int
    public var age: Double
    public var summitDeck: Int?
    public var id: Int { number }
}

public struct ProLinkDeckAssign: Codable, Equatable, Sendable {
    public var player: Int?
    public var trackId: String?
    public var bpm: Double?
    public var beatOffset: Double?
    public var gen: Int
}

public struct ProLinkCounters: Codable, Equatable, Sendable {
    public var packets: Int
    public var keepAlive: Int
    public var beat: Int
    public var position: Int
    public var onAir: Int
    public var status: Int
    public var other: Int
    public var notProdjlink: Int
    public var short: Int
}

public struct ProLinkState: Codable, Equatable, Sendable {
    public var running: Bool
    public var simulated: Bool?
    public var bound: [Int]?
    public var errors: [String]?
    public var devices: [ProLinkDevice]
    public var players: [ProLinkPlayer]
    public var decks: [ProLinkDeckAssign]?
    public var counters: ProLinkCounters?
    public var rejects: [String]?
}

public struct ProLinkMatch: Codable, Equatable, Sendable {
    public var id: String
    public var score: Double
    public var why: [String]
}

public struct ProLinkMatchResult: Codable, Equatable, Sendable {
    public var best: ProLinkMatch?
    public var confident: Bool
    public var candidates: [ProLinkMatch]
    public var note: String?
}

public struct ProLinkMatchReply: Codable, Sendable {
    public var result: ProLinkMatchResult
}
