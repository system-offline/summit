import Foundation

// [secml] [fuse] Which method makes a track's sections (`sections.model`, `sections.set_algo`, `sections.ensure`,
// `sections.why`). Answered in perform/ffi/src/sections_model.rs; see perform/SECTIONS_EVAL.md ("auto").

/// `sections.model`: the section choice in force and what the structure model is doing.
public struct SectionModelStatus: Decodable, Sendable, Equatable {
    /// The setting: "auto" (analysis + structure model, fused), "analysis" (no model) or "model" (the model decides).
    public var algo: String
    /// The choice wants the model and its files are installed: it runs wherever a track's stems are at hand.
    public var usesModel: Bool
    public var modelPresent: Bool
    /// The folder the model's files are expected in.
    public var modelPath: String
    /// How many of the model's 8 folds are installed (they are averaged).
    public var folds: Int
    /// The stem separator's weights are downloaded (a track without prepared stems is separated on deck load).
    public var stemsReady: Bool
    /// Tracks loaded on a deck that wait for their model pass, and whether one runs now.
    public var waiting: Int
    public var running: Bool
    /// The pass is held because a deck is playing (or Live mode).
    public var held: Bool
    /// Tracks whose stored sections had the model / still wait for it (nil when the core could not count).
    public var withModel: Int?
    public var withoutModel: Int?
    /// The last failure in the last ten minutes ("track.flac: stem separation failed …"); the analysis' sections were used.
    public var lastError: String?

    public init(algo: String, usesModel: Bool, modelPresent: Bool, modelPath: String, folds: Int, stemsReady: Bool, waiting: Int = 0, running: Bool = false,
                held: Bool = false, withModel: Int? = nil, withoutModel: Int? = nil, lastError: String? = nil) {
        self.algo = algo; self.usesModel = usesModel; self.modelPresent = modelPresent; self.modelPath = modelPath; self.folds = folds
        self.stemsReady = stemsReady; self.waiting = waiting; self.running = running; self.held = held
        self.withModel = withModel; self.withoutModel = withoutModel; self.lastError = lastError
    }
}

/// `sections.why`: a track's fusion report (who decided each section, whether the model ran).
public struct SectionWhyReport: Decodable, Sendable, Equatable {
    public struct Section: Decodable, Sendable, Equatable {
        public var startBar: Int
        public var kind: String
        /// "analysis" | "model" | "both" | "stems"
        public var method: String
        public var confidence: Double
        public var votes: String
        public var why: String
    }
    public var algo: String
    public var form: String
    public var modelUsed: Bool
    public var modelNote: String?
    public var modelPending: Bool?
    public var model: String?
    public var stemsSource: String?
    public var sections: [Section]
    public var confidence: Double
    public var agreement: Double
}

public extension SummitCore {
    func sectionModel() throws -> SectionModelStatus { try call("sections.model", as: SectionModelStatus.self) }

    /// Store the choice ("auto" | "analysis" | "model") and apply it; tracks made under another choice are
    /// re-analysed in the background (no stem separation).
    @discardableResult
    func setSections(algo: String) throws -> SectionModelStatus {
        try call("sections.set_algo", ["algo": CoreJSON.string(algo)], as: SectionModelStatus.self)
    }

    /// Ask for one track's model pass (a track loaded on a deck). Returns at once; the pass waits while a deck plays.
    func ensureSections(uid: String) {
        _ = try? callRaw("sections.ensure", "{\"uid\":\(Self.quoted(uid))}")
    }

    /// The track's fusion report, nil when it has none yet.
    func sectionsWhy(uid: String) -> SectionWhyReport? {
        struct R: Decodable { var why: SectionWhyReport? }
        return (try? call("sections.why", ["uid": CoreJSON.string(uid)], as: R.self))?.why
    }

    private static func quoted(_ s: String) -> String {
        "\"" + s.replacingOccurrences(of: "\\", with: "").replacingOccurrences(of: "\"", with: "") + "\""
    }
}
