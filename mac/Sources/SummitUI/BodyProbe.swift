import Foundation

/// [livelayer] Counts SwiftUI body evaluations of the app's views (UIQA's live-layer gate: with decks playing and no
/// input, nothing in Perform or Lighting re-evaluates). Each probed body starts with `let _ = BodyProbe.hit(#fileID, #line)`.
/// Off (one load and a branch) unless a test turns it on.
public enum BodyProbe {
    nonisolated(unsafe) public static var on = false
    nonisolated(unsafe) public static var counts: [String: Int] = [:]

    @inline(__always) public static func hit(_ file: StaticString, _ line: UInt) {
        guard on else { return }
        record(file, line)
    }
    @inline(never) static func record(_ file: StaticString, _ line: UInt) {
        let k = "\(file):\(line)"
        counts[k, default: 0] += 1
    }
    public static func reset() { counts = [:] }
    public static var total: Int { counts.values.reduce(0, +) }
    /// "file:line ×n" lines, most first.
    public static func report(limit: Int = 30) -> String {
        counts.sorted { $0.value > $1.value }.prefix(limit).map { "\($0.key) ×\($0.value)" }.joined(separator: "\n")
    }
}
