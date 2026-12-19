import Foundation

// [crashproof] `Int(x)` traps on NaN, ±infinity and values outside Int's range. Display, layout and engine
// numbers can be any of those (a 0-length file, a 0 BPM, a NaN from a divide). Use `trapFreeInt` where a
// Double from outside reaches an Int.
extension BinaryFloatingPoint {
    /// `Int(self)` (truncating toward zero), or `fallback` for NaN; ±infinity and huge values clamp to ±2^52.
    public func trapFreeInt(_ fallback: Int = 0) -> Int {
        guard !isNaN else { return fallback }
        let lim: Self = 4_503_599_627_370_496   // 2^52, exact in Float and Double
        return Int(Swift.min(Swift.max(self, -lim), lim))
    }
}

extension Collection {
    /// The element at `i`, or nil when `i` is outside the collection (no trap).
    public subscript(ifIn i: Index) -> Element? { indices.contains(i) ? self[i] : nil }
}
