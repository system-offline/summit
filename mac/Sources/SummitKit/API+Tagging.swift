import Foundation

// Loudness (EBU R128, from Summit's own analysis; answered by SummitCoreKit's CoreBackend+Tools) and the job state the
// Tools paths report. (The rekordbox My Tags / lock / health models went with the Python helper on 2026-12-18.)

private extension KeyedDecodingContainer {
    /// Lenient: missing or null → the default (error replies carry only `error` and `at`).
    func v<T: Decodable>(_ key: Key, _ fallback: T) -> T { ((try? decodeIfPresent(T.self, forKey: key)) ?? nil) ?? fallback }
}

private struct AnyKey: CodingKey {
    var stringValue: String
    var intValue: Int? { nil }
    init(_ s: String) { stringValue = s }
    init?(stringValue: String) { self.stringValue = stringValue }
    init?(intValue: Int) { nil }
}

// MARK: - Loudness (GET /api/loudness)

public struct LoudRow: Decodable, Sendable, Hashable, Identifiable {
    /// Summit track id.
    public var id: String
    public var lufs: Double
    public var peak: Double?
    public var lra: Double?
    public var artist: String
    public var title: String
    /// dB to add (negative: turn down) to sit at the library median.
    public var trim: Double
    /// Boosting by `trim` would pass 0 dBTP.
    public var clips: Bool
    enum CodingKeys: String, CodingKey { case id, lufs, peak, lra, artist, title, trim, clips }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = c.v(.id, ""); lufs = c.v(.lufs, 0); peak = c.v(.peak, Double?.none); lra = c.v(.lra, Double?.none)
        artist = c.v(.artist, ""); title = c.v(.title, ""); trim = c.v(.trim, 0); clips = c.v(.clips, false)
    }
}

/// A server job (`summit <cmd>` subprocess) as `/api/loudness` etc. report it.
public struct JobState: Decodable, Sendable, Hashable {
    public var running = false
    public var stage: String?
    /// [done, total]
    public var progress: [Int]?
    /// Exit code once finished (0 = ok).
    public var code: Int?
    public var stopped = false
    /// Last lines of the job's output.
    public var log: [String] = []
    public init() {}
    enum CodingKeys: String, CodingKey { case running, stage, progress, code, stopped, log }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        running = c.v(.running, false); stage = c.v(.stage, String?.none); progress = c.v(.progress, [Int]?.none)
        code = c.v(.code, Int?.none); stopped = c.v(.stopped, false); log = c.v(.log, [])
    }
    public var done: Int? { progress.flatMap { $0.count == 2 ? $0[0] : nil } }
    public var total: Int? { progress.flatMap { $0.count == 2 ? $0[1] : nil } }
    public var failed: Bool { !running && !stopped && (code ?? 0) != 0 }
}

public struct Loudness: Decodable, Sendable {
    public var total = 0
    public var measured = 0
    public var failed = 0
    public var pending = 0
    /// The library's typical level (median LUFS); nil before anything is measured.
    public var median: Double?
    /// How far from the median counts as an outlier (dB).
    public var outlierDb = 3.0
    /// 1-LUFS buckets: (lower edge, count), −30…0.
    public var hist: [(bucket: Int, n: Int)] = []
    public var nQuiet = 0
    public var nLoud = 0
    public var quiet: [LoudRow] = []
    public var loud: [LoudRow] = []
    public var job = JobState()
    enum CodingKeys: String, CodingKey {
        case total, measured, failed, pending, median, outlierDb = "outlier_db", hist, nQuiet = "n_quiet", nLoud = "n_loud", quiet, loud, job
    }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        total = c.v(.total, 0); measured = c.v(.measured, 0); failed = c.v(.failed, 0); pending = c.v(.pending, 0)
        median = c.v(.median, Double?.none); outlierDb = c.v(.outlierDb, 3.0)
        let raw: [[Double]] = c.v(.hist, [])
        hist = raw.compactMap { $0.count == 2 ? (Int($0[0]), Int($0[1])) : nil }
        nQuiet = c.v(.nQuiet, 0); nLoud = c.v(.nLoud, 0); quiet = c.v(.quiet, []); loud = c.v(.loud, []); job = c.v(.job, JobState())
    }
}

public struct LoudOutliers: Decodable, Sendable {
    public var ids: [String]
    /// "Quiet: −3 dB or more from −8.3 LUFS"
    public var name: String
}

/// Per track, from `/api/track/info` `loudness`.
public struct TrackLoudness: Decodable, Sendable, Hashable {
    public var lufs: Double?
    public var peak: Double?
    public var lra: Double?
    public var error: String?
    public var median: Double?
    public var trim: Double?
}

// MARK: - Endpoints

public extension APIClient {
    /// My Tags coverage. `refresh`: read rekordbox again (else the server's cached reading).
    func loudness() async throws -> Loudness { try await get("/api/loudness", timeout: 30) }

    @discardableResult
    func startLoudness() async throws -> JobState { try await post("/api/loudness/run") }

    @discardableResult
    func stopLoudness() async throws -> JobState { try await delete("/api/loudness/run") }

    /// Every quiet (or loud) outlier, furthest first, and a playlist name for them.
    func loudnessOutliers(_ which: String) async throws -> LoudOutliers {
        try await get("/api/loudness/outliers", query: ["which": which])
    }

    /// `/api/track/info` with its loudness decoded.
    func trackLoudness(index: Int) async throws -> TrackLoudness? {
        try await trackInfo(index: index).loudness.flatMap { $0.isNull ? nil : try? $0.decode(TrackLoudness.self) }
    }
}
