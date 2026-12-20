import AppKit
import PerformEngine
import SwiftUI
import SummitUI
import Testing
@testable import Summit

/// [gridcues] Screenshots of the Grid & Cues editor at the user's full-screen sizes, on a scratch copy of a library
/// database: `GE_SHOT_DB=<scratch copy> GE_SHOT_UID=<track uid> GE_SHOT_OUT=<folder> scripts/uiqa.sh --filter GridCuesShots`.
/// Skipped unless GE_SHOT_DB is set (never the user's real database).
extension UIQA {
@MainActor @Suite(.serialized) struct GridCuesShots {
    @Test func shots() async throws {
        let env = ProcessInfo.processInfo.environment
        guard let db = env["GE_SHOT_DB"], let uid = env["GE_SHOT_UID"] else { return }
        #expect(!db.contains("/summit/data/"), "screenshots only on a scratch copy")
        guard !db.contains("/summit/data/") else { return }
        let out = env["GE_SHOT_OUT"] ?? FileManager.default.temporaryDirectory.path
        let tag = env["GE_SHOT_TAG"] ?? "shot"
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let core = try SummitCore(path: db)
            let defaults = UserDefaults.standard
            let saved = defaults.object(forKey: "summit.ge.showAnalysis")
            defer { if let saved { defaults.set(saved, forKey: "summit.ge.showAnalysis") } else { defaults.removeObject(forKey: "summit.ge.showAnalysis") } }
            // plain at both sizes, then help layer on, then the analysis marks on (1512×982)
            let runs: [(CGSize, Bool, Bool, String)] = [
                (CGSize(width: 1512, height: 982), false, false, ""), (CGSize(width: 1512, height: 945), false, false, ""),
                (CGSize(width: 1512, height: 982), true, false, "-help"), (CGSize(width: 1512, height: 982), false, true, "-analysis"),
            ]
            for (size, helpOn, analysis, suffix) in runs {
                HelpLayer.shared.isOn = helpOn
                defaults.set(analysis, forKey: "summit.ge.showAnalysis")
                let m = GridEditorModel(uid: uid, core: core)
                let h = UIHost(size: size) { GridEditorView(model: m).padding(.top, 22) }
                h.pump(2.5)
                h.savePNG("\(out)/\(tag)-\(Int(size.width))x\(Int(size.height))\(suffix).png")
                h.close()
            }
            HelpLayer.shared.isOn = false
        }
    }
}
}
