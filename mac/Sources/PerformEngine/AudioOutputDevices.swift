import CPerformEngine
import Foundation

// [audioout] Output device choice (perform/engine/src/output.rs: OutputPick, OutputLayout).
// Enumerating is read-only: nothing is opened.

/// One output device as the engine sees it.
public struct OutputDeviceEntry: Decodable, Equatable, Hashable, Sendable {
    /// Known controller (DDJ-FLX10…): its master and phones pairs (0-based first channel).
    public struct ControllerPairs: Decodable, Equatable, Hashable, Sendable {
        public var master: Int
        public var phones: Int
        public init(master: Int, phones: Int) { self.master = master; self.phones = phones }
    }
    /// CoreAudio UID.
    public var uid: String
    public var name: String
    public var channels: Int
    public var isDefault: Bool
    public var controller: ControllerPairs?

    public init(uid: String, name: String, channels: Int, isDefault: Bool = false, controller: ControllerPairs? = nil) {
        self.uid = uid; self.name = name; self.channels = channels; self.isDefault = isDefault; self.controller = controller
    }

    enum CodingKeys: String, CodingKey { case uid, name, channels, controller; case isDefault = "is_default" }
}

public enum OutputDevices {
    /// Every output device (CoreAudio enumeration, read-only; a few ms: call off the main thread).
    public static func list() -> [OutputDeviceEntry] {
        guard let p = pe_output_devices_json() else { return [] }
        defer { pe_string_free(p) }
        return (try? JSONDecoder().decode([OutputDeviceEntry].self, from: Data(String(cString: p).utf8))) ?? []
    }
}

extension Engine {
    /// The pick the next `Engine(...)` starts with (its first open is already on that device).
    public static func setInitialOutputPick(device: String?, pairs: (master: Int, phones: Int)?) {
        pe_set_initial_output_pick(device, Int32(pairs?.master ?? -1), Int32(pairs?.phones ?? -1))
    }

    /// The rate that pick had when it was last live (0 = unknown): the next `Engine(...)` starts at it when the
    /// device isn't connected yet. After `setInitialOutputPick`.
    public static func setInitialOutputRate(_ hz: Int) {
        pe_set_initial_output_rate(UInt32(clamping: hz))
    }

    /// The device buffer in frames (nil = Summit's default). Returns at once; the engine reopens the stream itself.
    public func setOutputBuffer(_ frames: Int?) {
        _ = pe_set_output_buffer(h, UInt32(clamping: frames ?? 0))
    }

    /// Output device (nil = the system default; else a CoreAudio UID or name) and layout:
    /// `pairs` nil = the stereo headphone mix on 1–2; else master and phones on their own pairs
    /// (0-based first channels). Returns at once; the engine reopens the stream itself.
    public func setOutputPick(device: String?, pairs: (master: Int, phones: Int)?) {
        _ = pe_set_output_pick(h, device, Int32(pairs?.master ?? -1), Int32(pairs?.phones ?? -1))
    }
}
