import Foundation
import PerformEngine
import Testing
@testable import Summit

/// [songform2] A batch of light shows: the shows first, then the section model listens track by track. The parts
/// that need no engine: the progress line, the time left, what counts as a changed show, the job's details.
@MainActor @Suite struct SongformListenTests {
    @Test func theProgressLineSaysWhatIsLeft() {
        var p = LightListenProgress(done: 0, total: 300)
        // before the first track is done: the measured cost of two at a time (about 7 s a track)
        #expect(abs(p.secondsLeft - 300 * LightListenProgress.guess) < 0.01)
        #expect(p.line.contains("0 of 300") && p.line.contains("min left"))
        // then from what the tracks really took
        p.done = 100; p.spent = 600
        #expect(abs(p.secondsLeft - 1200) < 0.01)
        #expect(p.line == "Section model listening: 100 of 300 · about 20 min left")
        p.held = true
        #expect(p.line == "Section model: 100 of 300 · waits while a deck plays")
        #expect(LightListenProgress.duration(40) == "about a minute")
        #expect(LightListenProgress.duration(2 * 3600 + 5 * 60) == "about 2 h 5 min")
    }

    @Test func everyStageHasAPlainLine() {
        #expect(LightJobUI.label(stage: "stems") == "Separating stems for the section model…")
        #expect(LightJobUI.label(stage: "model") == "Section model listening…")
        #expect(LightJobUI.label(stage: "show") == "Making the show…")
        #expect(LightJobUI.label(stage: "analyse") == "Analysing…" && LightJobUI.label(stage: "") == "Analysing…")
    }

    /// A show "got new sections" when a section's kind or start differs; the looks inside may differ freely.
    @Test func aChangedShowIsOneWithOtherSections() {
        func show(_ secs: [(String, Double)], extra: String = "") -> Data {
            let s = secs.map { "{\"kind\":\"\($0.0)\",\"start\":\($0.1),\"end\":\($0.1 + 32),\"why\":\"x\(extra)\"}" }.joined(separator: ",")
            return Data("{\"version\":3,\"sections\":[\(s)],\"tracks\":[]}".utf8)
        }
        let a = show([("intro", 0), ("verse", 32), ("chorus", 96)])
        #expect(!LightModel.sectionsDiffer(a, show([("intro", 0), ("verse", 32), ("chorus", 96)], extra: " decided by the model")))
        #expect(LightModel.sectionsDiffer(a, show([("intro", 0), ("verse", 32), ("chorus", 88)])))   // the chorus two bars earlier
        #expect(LightModel.sectionsDiffer(a, show([("intro", 0), ("chorus", 32), ("chorus", 96)])))
        #expect(LightModel.sectionsDiffer(a, nil))
    }

    /// The engine's job details carry the stage and whether the section model listened; older fields still decode.
    @Test func jobDetailsCarryTheModelFields() throws {
        let j = #"{"id":7,"track_id":"t","progress":0.4,"done":false,"error":null,"show_path":null,"elapsed_ms":12.5,"stage":"stems","model_used":null,"model_pending":false,"model_note":""}"#
        let d = try JSONDecoder().decode(Lighting.JobDetails.self, from: Data(j.utf8))
        #expect(d.stage == "stems" && d.model_used == nil && d.model_pending == false)
        let done = #"{"id":7,"track_id":"t","progress":1,"done":true,"error":null,"show_path":"/x.json","elapsed_ms":900,"stage":"show","model_used":false,"model_pending":true,"model_note":"no prepared stems yet"}"#
        let e = try JSONDecoder().decode(Lighting.JobDetails.self, from: Data(done.utf8))
        #expect(e.model_used == false && e.model_pending == true && e.model_note == "no prepared stems yet")
        let old = #"{"id":7,"track_id":"t","progress":1,"done":true,"error":null,"show_path":"/x.json","elapsed_ms":900}"#
        #expect(try JSONDecoder().decode(Lighting.JobDetails.self, from: Data(old.utf8)).stage == nil)
    }
}
