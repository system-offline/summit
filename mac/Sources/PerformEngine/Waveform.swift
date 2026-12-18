import Foundation

/// Waveform summary of a loaded track: per bin (1/150 s) the peak of three bands, 0...255.
/// The bytes are shared with the engine's buffer (no copy). Upload `bytes` to a Metal buffer as
/// is: 3 × UInt8 per bin, low / mid / high.
public struct Waveform: Sendable {
    public let binsPerSecond: Int
    /// Interleaved low, mid, high, one triple per bin.
    public let bytes: Data

    public var binCount: Int { bytes.count / 3 }
    public var duration: Double { Double(binCount) / Double(binsPerSecond) }

    public init(binsPerSecond: Int, bytes: Data) {
        self.binsPerSecond = binsPerSecond
        self.bytes = bytes
    }

    public func low(_ bin: Int) -> UInt8 { bytes[bytes.startIndex + 3 * bin] }
    public func mid(_ bin: Int) -> UInt8 { bytes[bytes.startIndex + 3 * bin + 1] }
    public func high(_ bin: Int) -> UInt8 { bytes[bytes.startIndex + 3 * bin + 2] }

    /// Bin index for a time in seconds (clamped).
    public func bin(at seconds: Double) -> Int {
        min(max(Int(seconds * Double(binsPerSecond)), 0), max(binCount - 1, 0))
    }

    /// Fast access for draw loops / Metal uploads.
    public func withUnsafeBins<R>(_ body: (UnsafeBufferPointer<UInt8>) throws -> R) rethrows -> R {
        try bytes.withUnsafeBytes { try body($0.bindMemory(to: UInt8.self)) }
    }
}
