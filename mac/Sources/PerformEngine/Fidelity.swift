import CPerformEngine
import Foundation

// [fidelity] The fidelity ledger: what costs audio quality right now, per deck and master, ranked.
// C ABI: perform_engine.h "Fidelity ledger"; Rust: perform/engine/src/fidelity.rs (kinds, numbers, weights),
// meter.rs (true peak / LUFS), record/fidelity_report.rs (the recording's report).

/// One ledger line. `value`, `a`, `b`, `text` mean different things per kind (see fidelity.rs `Item`).
public struct FidelityItem: Decodable, Equatable, Hashable, Sendable {
    public var kind: String
    public var score: Double
    /// "info" | "amber" | "red"
    public var level: String
    public var value: Double
    public var a: Double?
    public var b: Double?
    public var text: String?
}

/// The track's source analysis (summit_analysis::fidelity::SourceFidelity).
public struct FidelitySource: Decodable, Equatable, Hashable, Sendable {
    public var codec: String
    public var lossless: Bool
    public var bitrateKbps: Double?
    public var labelKbps: Int?
    public var bitrateMode: String?
    public var sampleRate: Int
    public var bits: Int?
    public var channels: Int?
    public var cutoffHz: Double?
    public var cutoffDropDb: Double?
    public var bandwidthHz: Double?
    public var transcode: String?
    public var samplePeakDbfs: Double?
    public var truePeakDbtp: Double?
    public var overs: Int?
    public var clippedRuns: Int?
    public var integratedLufs: Double?
    public var lufsSource: String?
}

public struct FidelityDeck: Decodable, Equatable, Sendable {
    public var deck: Int
    public var loaded: Bool
    public var level: String
    public var items: [FidelityItem]
    public var source: FidelitySource?
    public var fileRate: Int
    public var tp10s: Float
    public var tp60s: Float
    /// The part of the track's gain that leans on the master limiter, dB.
    public var leanDb: Double?

    // convertFromSnakeCase turns tp_10s into tp10S
    enum CodingKeys: String, CodingKey { case deck, loaded, level, items, source, fileRate, tp10s = "tp10S", tp60s = "tp60S", leanDb }
}

public struct FidelityRec: Decodable, Equatable, Sendable {
    public var format: String
    public var bits: Int
    public var float: Bool
    public var ext: String
    public var sampleRate: Int
    public var input: Bool
}

public struct FidelityMaster: Decodable, Equatable, Sendable {
    public var level: String
    public var items: [FidelityItem]
    public var tp10s: Float
    public var tp60s: Float
    public var overs60s: Int
    public var lufsM: Float
    public var lufsS: Float
    public var limiterEvents60s: Int
    /// The limiter's gain reduction (dB), now and the most in 60 s.
    public var grDb: Float?
    public var grDb60s: Float?
    public var engineRate: Int
    public var deviceRate: Int?
    public var recording: FidelityRec?
    public var metersOn: Bool

    enum CodingKeys: String, CodingKey {
        case level, items, tp10s = "tp10S", tp60s = "tp60S", overs60s = "overs60S", lufsM, lufsS
        case limiterEvents60s = "limiterEvents60S", grDb, grDb60s = "grDb60S", engineRate, deviceRate, recording, metersOn
    }
}

public struct FidelityLedger: Decodable, Equatable, Sendable {
    public var decks: [FidelityDeck]
    public var master: FidelityMaster
}

/// A worst moment in a recording's report.
public struct FidelityMoment: Codable, Equatable, Hashable, Sendable {
    public var t: Double
    public var end: Double
    public var kind: String
    public var deck: Int?
    public var score: Double
    public var level: String
    public var value: Double
    public var a: Double?
    public var b: Double?
    public var text: String?
    public var item: FidelityItem { FidelityItem(kind: kind, score: score, level: level, value: value, a: a, b: b, text: text) }
}

public struct FidelityReport: Codable, Equatable, Hashable, Sendable {
    public var integratedLufs: Double
    public var truePeakDbtp: Double
    public var samplePeakDbfs: Double
    public var overs: Int
    public var clipEvents: Int
    public var redS: Double
    public var amberS: Double
    public var worst: [FidelityMoment]
    public var format: String
    public var integer: Bool
}

private let fidDecoder: JSONDecoder = {
    let d = JSONDecoder()
    d.keyDecodingStrategy = .convertFromSnakeCase
    return d
}()

public extension Engine {
    /// The ledger now (a few times a second at most).
    func fidelity() -> FidelityLedger? {
        guard let p = pe_fidelity_json(h) else { return nil }
        defer { pe_string_free(p) }
        // snake_case → camelCase: tp_10s → tp10s, lufs_s → lufsS, overs_60s → overs60s
        return JSONGate.decode("fidelity", p, as: FidelityLedger.self, decoder: fidDecoder)   // [zerocopy] decode on change
    }

    /// The source analysis JSON (sc_call "fidelity.source" → "source") for deck `deck`'s load `gen`.
    func setSourceFidelity(deck: Int, gen: UInt64, json: String) {
        _ = pe_fidelity_set_source(h, Int32(deck), gen, json)
    }

    static func decodeFidelitySource(_ data: Data) -> FidelitySource? { try? fidDecoder.decode(FidelitySource.self, from: data) }

}

