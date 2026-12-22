// [beatlab] Which beat tracker made a grid, as the grid editor words it; and the tracker status / why calls on a
// temp database (the tracker is whichever this machine has: the Summit Beat Tracker when its model is installed).
import Foundation
import PerformEngine
import Testing
@testable import Summit

private func why(_ json: String) throws -> BeatGridWhy {
    let d = JSONDecoder()
    d.keyDecodingStrategy = .convertFromSnakeCase
    return try d.decode(BeatGridWhy.self, from: Data(json.utf8))
}

@MainActor
@Test func whyTextForEachPath() throws {
    // Summit Beat Tracker, tempo moves, one tempo fits badly
    let live = try why(#"{"path":"sbt","klass":"live_drifting","beats":721,"markers":721,"unsure_markers":162,"static":{"bpm":126.28,"first_beat_ms":40,"confidence":0.07}}"#)
    let a = BeatlabGridWhyText.parts(live)
    #expect(a.map(\.text) == ["Summit Beat Tracker", "live (tempo moves)", "162 unsure beats", "static grid fits poorly (0.07)"])
    #expect(a.last?.warn == true && a.first?.warn == false)
    #expect(a.last?.help.contains("126.28 BPM") == true)

    // machine-tight with tempo markers, one tempo fits
    let tight = try why(#"{"path":"sbt","klass":"machine_tight","beats":913,"markers":4,"unsure_markers":0,"static":{"bpm":127,"first_beat_ms":1,"confidence":1.0}}"#)
    #expect(BeatlabGridWhyText.parts(tight).map(\.text) == ["Summit Beat Tracker", "machine-tight", "static grid fits (1.00)"])
    #expect(BeatlabGridWhyText.parts(tight).allSatisfy { !$0.warn })

    // a constant track has no static grid to compare
    let constant = try why(#"{"path":"sbt","klass":"machine_tight","beats":512,"markers":0,"unsure_markers":0,"static":null}"#)
    #expect(BeatlabGridWhyText.parts(constant).map(\.text) == ["Summit Beat Tracker", "machine-tight", "one constant tempo"])

    // unsure is a warning
    let unsure = try why(#"{"path":"sbt","klass":"unsure","reason":"few onsets","unsure_markers":370,"static":{"bpm":130,"first_beat_ms":1,"confidence":0.06}}"#)
    let u = BeatlabGridWhyText.parts(unsure)
    #expect(u.map(\.text) == ["Summit Beat Tracker", "unsure", "static grid fits poorly (0.06)"])
    #expect(u[1].warn && u[1].help.contains("few onsets"))

    // a bar line that was a close call says so; a clear one adds nothing
    let split = try why(#"{"path":"sbt","klass":"machine_tight","unsure_markers":0,"static":null,"bar":{"by":"audio","doubtful":true}}"#)
    let b = BeatlabGridWhyText.parts(split)
    #expect(b.map(\.text) == ["Summit Beat Tracker", "machine-tight", "check beat 1", "one constant tempo"])
    #expect(b[2].warn)
    let sure = try why(#"{"path":"sbt","klass":"machine_tight","unsure_markers":0,"static":null,"bar":{"by":"neural","doubtful":false}}"#)
    #expect(!BeatlabGridWhyText.parts(sure).contains { $0.warn })

    // fallback: says so, with the reason
    let dsp = try why(#"{"path":"dsp","fallback":"coarse tracker: model not loaded","bpm":128,"markers":0}"#)
    let f = BeatlabGridWhyText.parts(dsp)
    #expect(f.count == 1 && f[0].warn && f[0].text.contains("Basic tracker") && f[0].text.contains("coarse tracker: model not loaded"))

    // nothing stored: the basic tracker (or an older analysis)
    #expect(BeatlabGridWhyText.parts(nil).first?.text.contains("Basic tracker") == true)
}

@MainActor
@Test func trackerStatusLines() {
    let p = "/m/beat_this_small0.onnx"
    let on = BeatTrackerStatus(tracker: "sbt", modelPath: p, modelPresent: true, restartNeeded: false)
    #expect(BeatlabTrackerText.line(on) == "Summit Beat Tracker (neural + sample-accurate)")
    #expect(BeatlabTrackerText.note(on) == nil)
    let off = BeatTrackerStatus(tracker: "dsp", modelPath: p, modelPresent: false, restartNeeded: false)
    #expect(BeatlabTrackerText.line(off) == "Basic tracker — neural model not installed")
    #expect(BeatlabTrackerText.note(off)?.contains(p) == true)
    let arrived = BeatTrackerStatus(tracker: "dsp", modelPath: p, modelPresent: true, restartNeeded: true)
    #expect(BeatlabTrackerText.note(arrived)?.contains("Reopen Summit") == true)
    let gone = BeatTrackerStatus(tracker: "sbt", modelPath: p, modelPresent: false, restartNeeded: true)
    #expect(BeatlabTrackerText.note(gone)?.contains("no longer") == true)
}

@MainActor
@Test func editorLoadsTheWhyOfItsGrid() throws {
    let (m, core, dir) = try makeEditor()
    defer { try? FileManager.default.removeItem(at: dir) }
    let st = try core.beatTracker()
    #expect(st.modelPath.hasSuffix("beat_this_small0.onnx"))
    #expect(st.isSBT == st.modelPresent && !st.restartNeeded)
    if st.isSBT {
        // the synthetic 128 BPM track: the Summit Beat Tracker, or its stated fallback — never nothing
        let w = try #require(m.gridWhy)
        #expect(w.path == "sbt" || (w.path == "dsp" && w.fallback != nil))
        #expect(!BeatlabGridWhyText.parts(w).isEmpty)
    } else {
        #expect(m.gridWhy == nil)
    }
    #expect(core.beatGridWhy(trackID: 999_999) == nil)
}
