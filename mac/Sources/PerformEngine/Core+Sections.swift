import Foundation

// [secml] Which segmenter makes a track's sections (`sections.model`, `sections.set_algo`). Answered in
// perform/ffi/src/sections_model.rs; see perform/ml/SECTIONS_MODELS.md.

/// `sections.model`: the section segmenter in force.
public struct SectionModelStatus: Decodable, Sendable, Equatable {
    /// The setting: "ml" = the structure model, "dsp" = Summit's own analysis.
    public var algo: String
    /// What a track analysed now gets: "ml" only when the setting is on, the model is installed and the stem
    /// separator's weights are there.
    public var active: String
    public var modelPresent: Bool
    /// The folder the model's files are expected in.
    public var modelPath: String
    /// How many of the model's 8 folds are installed (they are averaged).
    public var folds: Int
    /// The stem separator's weights are downloaded (the model reads the track's stems).
    public var stemsReady: Bool

    public var wantsModel: Bool { algo == "ml" }
    public var usesModel: Bool { active == "ml" }

    public init(algo: String, active: String, modelPresent: Bool, modelPath: String, folds: Int, stemsReady: Bool) {
        self.algo = algo; self.active = active; self.modelPresent = modelPresent; self.modelPath = modelPath; self.folds = folds; self.stemsReady = stemsReady
    }
}

public extension SummitCore {
    func sectionModel() throws -> SectionModelStatus { try call("sections.model", as: SectionModelStatus.self) }

    /// Store the choice and apply it to tracks analysed from now on.
    @discardableResult
    func setSectionModel(on: Bool) throws -> SectionModelStatus {
        try call("sections.set_algo", ["algo": CoreJSON.string(on ? "ml" : "dsp")], as: SectionModelStatus.self)
    }
}
