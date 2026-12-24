import CPerformEngine
import Foundation

// Recording & Reliability: mix recording, the automatic tracklist, audio health (watchdog, dropouts).
// C ABI: perform_engine.h "Recording & reliability"; Rust: perform/engine/src/record.rs, health.rs.

public enum RecFormat: String, Codable, CaseIterable, Sendable {
    case wavF32 = "wav_f32", wav24, wav16, flac24, flac16
    public var ext: String { self == .flac24 || self == .flac16 ? "flac" : "wav" }
}

public enum RecSource: Codable, Equatable, Sendable {
    case master
    /// External mixer: an input device (name substring) and its first channel (0-based).
    case input(device: String, left: Int)

    enum K: String, CodingKey { case kind, device, left }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        if try c.decode(String.self, forKey: .kind) == "input" {
            self = .input(device: try c.decode(String.self, forKey: .device), left: try c.decode(Int.self, forKey: .left))
        } else { self = .master }
    }
    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: K.self)
        switch self {
        case .master: try c.encode("master", forKey: .kind)
        case .input(let d, let l):
            try c.encode("input", forKey: .kind); try c.encode(d, forKey: .device); try c.encode(l, forKey: .left)
        }
    }
}

public struct RecOptions: Encodable, Sendable {
    public var dir: String
    public var name: String?
    public var format: RecFormat
    public var cue: Bool
    public var source: RecSource
    public init(dir: String, name: String?, format: RecFormat, cue: Bool, source: RecSource) {
        self.dir = dir; self.name = name; self.format = format; self.cue = cue; self.source = source
    }
}

public struct RecEntry: Codable, Equatable, Hashable, Sendable {
    public var path: String
    public var trackId: String?
    public var title: String?
    public var artist: String?
    public var deck: Int
    public var start: Double
    public var end: Double
    public var lead: Double?
    public var audible: Double

    public var displayTitle: String {
        if let t = title, !t.isEmpty { return t }
        return URL(fileURLWithPath: path).deletingPathExtension().lastPathComponent
    }
}

public struct RecordingInfo: Codable, Equatable, Hashable, Sendable, Identifiable {
    public var path: String
    public var parts: [String]?
    public var cuePath: String?
    public var format: RecFormat
    public var sampleRate: Int
    public var seconds: Double
    public var startedAt: Int64
    public var endedAt: Int64?
    public var tracks: [RecEntry]
    public var overflowFrames: Int?
    public var complete: Bool
    public var recovered: Bool?
    public var error: String?
    /// [fidelity] Measured loudness / true peak / overs and the worst moments (perform/engine/src/record/fidelity_report.rs).
    public var fidelity: FidelityReport?
    public var id: String { path }
    public var url: URL { URL(fileURLWithPath: path) }
    public var name: String { url.deletingPathExtension().lastPathComponent }
    public var started: Date { Date(timeIntervalSince1970: Double(startedAt) / 1000) }

    public static func == (a: RecordingInfo, b: RecordingInfo) -> Bool {
        a.path == b.path && a.seconds == b.seconds && a.tracks == b.tracks && a.complete == b.complete
    }
    public func hash(into h: inout Hasher) { h.combine(path) }

    enum CodingKeys: String, CodingKey {
        case path, parts, cuePath, format, sampleRate, seconds, startedAt, endedAt, tracks, overflowFrames, complete, recovered, error, fidelity
    }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        path = try c.decode(String.self, forKey: .path)
        parts = try c.decodeIfPresent([String].self, forKey: .parts)
        cuePath = try c.decodeIfPresent(String.self, forKey: .cuePath)
        format = (try? c.decode(RecFormat.self, forKey: .format)) ?? .wav24
        sampleRate = try c.decodeIfPresent(Int.self, forKey: .sampleRate) ?? 0
        seconds = try c.decodeIfPresent(Double.self, forKey: .seconds) ?? 0
        startedAt = try c.decodeIfPresent(Int64.self, forKey: .startedAt) ?? 0
        endedAt = try c.decodeIfPresent(Int64.self, forKey: .endedAt)
        tracks = try c.decodeIfPresent([RecEntry].self, forKey: .tracks) ?? []
        overflowFrames = try c.decodeIfPresent(Int.self, forKey: .overflowFrames)
        complete = try c.decodeIfPresent(Bool.self, forKey: .complete) ?? false
        recovered = try c.decodeIfPresent(Bool.self, forKey: .recovered)
        error = try c.decodeIfPresent(String.self, forKey: .error)
        fidelity = try? c.decodeIfPresent(FidelityReport.self, forKey: .fidelity)
    }
}

public struct RecStatus: Decodable, Equatable, Sendable {
    public var recording: Bool
    public var stopping: Bool
    public var path: String?
    public var seconds: Double
    public var peak: [Float]
    public var maxPeak: Float
    public var bytes: Int64
    public var overflowFrames: Int
    public var sampleRate: Int
    public var format: RecFormat
    public var error: String?
    public var tracks: [RecEntry]
    public var device: String?
    public var last: RecordingInfo?
    public static let idle = RecStatus(recording: false, stopping: false, path: nil, seconds: 0, peak: [0, 0], maxPeak: 0, bytes: 0,
                                       overflowFrames: 0, sampleRate: 0, format: .wav24, error: nil, tracks: [], device: nil, last: nil)
}

public struct RecInputDevice: Decodable, Equatable, Hashable, Sendable, Identifiable {
    public var name: String
    public var channels: Int
    public var sampleRate: Int
    public var sampleFormat: String
    public var id: String { name }
}

public struct AudioHealthEvent: Decodable, Equatable, Hashable, Sendable {
    public var at: Double
    /// lost | recovered | dropout | stall
    public var kind: String
    public var message: String
    public var recoveryMs: Double?
    public var device: String?
}

public struct AudioHealth: Decodable, Equatable, Sendable {
    public var callbacks: Int64
    public var dropouts: Int
    public var starved: Int
    public var overruns: Int
    public var xruns: Int
    public var recoveries: Int
    public var lastRecoveryMs: Double?
    public var sinceCallback: Double?
    public var recovering: Bool
    public var worstLoad: Float
    public var eventSeq: Int
    public var events: [AudioHealthEvent]
    /// Everything the listener could have heard as a gap.
    public var gaps: Int { dropouts + starved }
}

private let recDecoder: JSONDecoder = {
    let d = JSONDecoder()
    d.keyDecodingStrategy = .convertFromSnakeCase
    return d
}()

private func takeString(_ p: UnsafeMutablePointer<CChar>?) -> String? {
    guard let p else { return nil }
    defer { pe_string_free(p) }
    return String(cString: p)
}

private func decode<T: Decodable>(_ p: UnsafeMutablePointer<CChar>?, _ t: T.Type) -> T? {
    guard let p else { return nil }
    defer { pe_string_free(p) }
    return JSONGate.decode("rec.\(T.self)", p, as: T.self, decoder: recDecoder)   // [zerocopy] decode on change
}

public extension Engine {
    /// Start recording (files are created before this returns).
    func recStart(_ o: RecOptions) throws {
        let enc = JSONEncoder()
        enc.keyEncodingStrategy = .convertToSnakeCase
        let js = String(decoding: try enc.encode(o), as: UTF8.self)
        let r = pe_rec_start(h, js)
        if r != PE_OK { throw EngineError.last(r) }
    }

    /// Stop and finish the files (≲ 0.3 s). Returns the finished recording.
    func recStop() throws -> RecordingInfo {
        guard let p = pe_rec_stop(h) else { throw EngineError.last(PE_ERR_ENGINE) }
        guard let s = takeString(p), let info = try? recDecoder.decode(RecordingInfo.self, from: Data(s.utf8)) else {
            throw EngineError.engine("recording finished but its info didn't decode")
        }
        return info
    }

    func recStatus() -> RecStatus { decode(pe_rec_status_json(h), RecStatus.self) ?? .idle }

    /// What the tracklist calls the file at `path`.
    func recLabel(path: String, trackID: String?, title: String?, artist: String?) {
        var o: [String: String] = [:]
        o["track_id"] = trackID; o["title"] = title; o["artist"] = artist
        guard let d = try? JSONSerialization.data(withJSONObject: o) else { return }
        _ = pe_rec_label(h, path, String(decoding: d, as: UTF8.self))
    }

    /// Finish recordings a crash left open in `dir`; returns their paths.
    func recRepair(dir: String) -> [String] { decode(pe_rec_repair_json(h, dir), [String].self) ?? [] }

    func health() -> AudioHealth? { decode(pe_health_json(h), AudioHealth.self) }
    func healthReset() { _ = pe_health_reset(h) }
    /// A plain line per dropout, overrun and device loss goes to this local file (written by the engine's own thread).
    func healthLog(to file: URL) { _ = pe_health_log(h, file.path) }
    /// 0 = the device reports itself gone (reopen), 1 = all devices gone, 2 = back.
    func healthTest(_ kind: Int32) { _ = pe_health_test(h, kind) }

    /// Finish crash-interrupted recordings in `dir` when no engine is running (nothing is being written).
    static func recRepair(dir: String) -> [String] { decode(pe_rec_repair_json(nil, dir), [String].self) ?? [] }

    static func recList(dir: String) -> [RecordingInfo] { decode(pe_rec_list_json(dir), [RecordingInfo].self) ?? [] }
    /// "txt" | "cue" | "json"
    static func recExport(path: String, kind: String) -> String? { takeString(pe_rec_export(path, kind)) }
    static func recInputDevices() -> [RecInputDevice] { decode(pe_rec_input_devices_json(), [RecInputDevice].self) ?? [] }
}
