import Foundation

// [beatlab] Which beat tracker makes the grids (`beatgrid.tracker`) and why a track's grid is what it is
// (`beatgrid.why`, the analyzer's `beatgrid_why` blob). Both are answered in perform/ffi/src/core_db.rs.

/// `beatgrid.tracker`: the tracker this launch analyses beat grids with.
public struct BeatTrackerStatus: Decodable, Sendable, Equatable {
    /// "sbt" = Summit Beat Tracker (neural coarse tracker + sample-accurate fine stage); "dsp" = the basic tracker.
    public var tracker: String
    /// Where the neural model file is expected.
    public var modelPath: String
    /// Whether that file is there now.
    public var modelPresent: Bool
    /// The file appeared or went since the app opened: the tracker changes at the next launch.
    public var restartNeeded: Bool

    public var isSBT: Bool { tracker == "sbt" }

    public init(tracker: String, modelPath: String, modelPresent: Bool, restartNeeded: Bool) {
        self.tracker = tracker; self.modelPath = modelPath; self.modelPresent = modelPresent; self.restartNeeded = restartNeeded
    }
}

/// A track's `beatgrid_why` blob. Every field is optional: the fallback path stores only a few.
public struct BeatGridWhy: Decodable, Sendable, Equatable {
    public struct StaticGrid: Decodable, Sendable, Equatable {
        public var bpm: Double?
        public var firstBeatMs: Double?
        /// Share (0…1) of the track's beats within 10 ms of the one-tempo grid.
        public var confidence: Double?
    }
    /// "sbt" | "dsp"
    public var path: String?
    /// Why the Summit Beat Tracker's result was not used (path "dsp").
    public var fallback: String?
    /// "machine_tight" | "live_drifting" | "unsure"
    public var klass: String?
    public var reason: String?
    public var bpm: Double?
    public var beats: Int?
    public var markers: Int?
    public var unsureMarkers: Int?
    public var tightCoverage: Double?
    public var coarseBeats: Int?
    public struct Bar: Decodable, Sendable, Equatable {
        /// Worth a check by ear: the tracker's downbeats were split, or disagreed with the audio.
        public var doubtful: Bool?
    }
    /// How the bar line was found; nil = analysed before this was recorded.
    public var bar: Bar?
    /// nil for a constant track (its grid is one tempo already).
    public var `static`: StaticGrid?
}

public extension SummitCore {
    func beatTracker() throws -> BeatTrackerStatus { try call("beatgrid.tracker", as: BeatTrackerStatus.self) }

    /// nil = no explanation stored (analysed by the basic tracker, imported, or not analysed yet).
    func beatGridWhy(trackID: Int64) -> BeatGridWhy? {
        struct Reply: Decodable { var why: BeatGridWhy? }
        return (try? call("beatgrid.why", ["id": CoreJSON.int(trackID)], as: Reply.self))?.why
    }
}
