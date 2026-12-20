import Foundation

/// [fixlib] The one place the app's analysis numbers come from: the top bar's "N to analyze", Settings › Library
/// database › Analysis, and Settings › Sound features all read this, so they can't contradict each other (QA: Settings
/// said "20,308 of 20,308 done" in items while the top bar said "1 to analyze" and Sound features "0 of 0").
///
/// Everything is counted in **tracks of the library** (file present, not hidden), never in analysis items (one track
/// has ~6 kinds of analysis).
public struct AnalysisSummary: Equatable, Sendable {
    /// Library tracks (ml.status `library`).
    public var tracks: Int
    /// Tracks still waiting for (or in) an analysis: the kind with the most queued + running (each kind covers every
    /// track, so the worst kind is the number of tracks not finished). The sound fingerprint is one of these kinds.
    public var waiting: Int
    /// Tracks whose analysis failed (the worst kind).
    public var failed: Int
    /// Tracks with a sound fingerprint (ml.status `embedded`).
    public var fingerprinted: Int
    /// Fingerprinted tracks that aren't on the map yet.
    public var unplaced: Int
    /// Sound fingerprints waiting / failed.
    public var fingerprintWaiting: Int
    public var fingerprintFailed: Int

    public init(tracks: Int = 0, waiting: Int = 0, failed: Int = 0, fingerprinted: Int = 0, unplaced: Int = 0,
                fingerprintWaiting: Int = 0, fingerprintFailed: Int = 0) {
        self.tracks = tracks; self.waiting = waiting; self.failed = failed; self.fingerprinted = fingerprinted
        self.unplaced = unplaced; self.fingerprintWaiting = fingerprintWaiting; self.fingerprintFailed = fingerprintFailed
    }

    /// From the analysis queue's counts (kind → status → count) and ml.status's `counts`.
    public init(analysis: [String: [String: Int]], ml: [String: Int]) {
        let waiting = analysis.values.map { ($0["queued"] ?? 0) + ($0["running"] ?? 0) }.max() ?? 0
        let failed = analysis.values.map { $0["failed"] ?? 0 }.max() ?? 0
        let mlWaiting = ml["queued"] ?? 0
        self.init(tracks: ml["library"] ?? 0, waiting: max(waiting, mlWaiting), failed: failed,
                  fingerprinted: min(ml["embedded"] ?? 0, ml["library"] ?? Int.max), unplaced: ml["unplaced"] ?? 0,
                  fingerprintWaiting: mlWaiting, fingerprintFailed: ml["failed"] ?? 0)
    }

    /// The top bar's "N to analyze": tracks waiting for analysis plus fingerprinted tracks not yet on the map.
    public var todo: Int { waiting + unplaced }
    /// Tracks whose analysis has finished (failed ones included: nothing more will happen to them on its own).
    public var analysed: Int { max(0, tracks - waiting) }
    /// Nothing waiting and nothing to place: Pause / Resume have nothing to act on.
    public var idle: Bool { todo == 0 }
}
