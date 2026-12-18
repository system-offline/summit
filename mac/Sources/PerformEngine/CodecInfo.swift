import CPerformEngine
import Foundation

// Codec agent: what Summit's decoder does with a file (`pe_codec_info`, perform/ffi/src/codec.rs),
// for "why" views: codec, decoder backend, bit depth, and the gapless trim that sets the timeline.

public struct PerformCodecInfo: Codable, Sendable, Equatable {
    public var codec: String?
    /// "symphonia" | "audiotoolbox"
    public var backend: String?
    public var bits: Int?
    public var source_channels: Int?
    public var sample_rate: Int?
    /// Frames dropped from the raw decode (AAC priming, MP3 delays): Summit's timeline starts after them.
    public var trim_start: Int?
    public var trim_ms: Double?
    public var valid_frames: Int?
    /// "iTunSMPB", "mp4 edit list", "LAME/Xing header", "529 decoder delay (no header)", …
    public var gapless_basis: String?
    public var error: String?
    /// FairPlay DRM: only Music can play it.
    public var protected: Bool?

    /// Reads the file's headers only (read-only, fast). nil if the call returned nothing.
    public static func of(path: String) -> PerformCodecInfo? {
        guard let p = path.withCString({ pe_codec_info($0) }) else { return nil }
        defer { pe_string_free(p) }
        return try? JSONDecoder().decode(PerformCodecInfo.self, from: Data(String(cString: p).utf8))
    }
}
