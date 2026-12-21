import AppKit

/// The app's "invalid action" beep. Every `NSSound.beep()` goes through here so UI QA runs (hidden test windows,
/// `SUMMIT_UIQA`) stay silent: there it only counts and records the call site, and tests report the count (a beep in a
/// scenario is a real "invalid action" worth a look). The app itself beeps as before.
public enum Beep {
    /// Set by the UI QA environment (`SUMMIT_UIQA`), or by a test.
    nonisolated(unsafe) public static var silent = ProcessInfo.processInfo.environment["SUMMIT_UIQA"] != nil
    nonisolated(unsafe) public private(set) static var count = 0
    nonisolated(unsafe) public private(set) static var log: [String] = []

    public static func play(_ why: String = "", file: String = #fileID, line: Int = #line) {
        guard silent else { NSSound.beep(); return }
        record("\(file):\(line)" + (why.isEmpty ? "" : " " + why))
    }
    /// A silenced beep from AppKit itself (an unhandled key: `noResponder(for:)`).
    public static func record(_ s: String) {
        count += 1
        if log.count < 200 { log.append(s) }
        // As it happens (a killed run never reaches the exit summary).
        FileHandle.standardError.write(Data("uiqa: sound silenced (beep) \(s)\n".utf8))
    }
}
