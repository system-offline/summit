// [onebar] One bar line (the editor and the decks show the played grid) and the Beat 1 Checks. Null audio.
import Foundation
import PerformEngine
import Testing
@testable import Summit

/// The library as it really is: an imported BPM without a beat 1 is the active row, the analysis sits next to it.
@MainActor
private func importedBPM(_ m: GridEditorModel, _ core: SummitCore, bpm: Double, confidence: Double) throws {
    var a = try #require(try core.grids(trackID: m.trackID).first { $0.source == "analyzed" })
    a.confidence = confidence
    struct P: Encodable { var id: Int64; var grid: CoreBeatgrid; var source: String }
    _ = try core.call("grid.set", P(id: m.trackID, grid: a, source: "analyzed"), as: CoreJSON.self)
    _ = try core.call("grid.set", P(id: m.trackID, grid: CoreBeatgrid(bpm: bpm, firstBeatMs: 0), source: "imported"), as: CoreJSON.self)
    try core.activateGrid(trackID: m.trackID, source: "imported")
    m.load()
}

@MainActor private func activeSource(_ m: GridEditorModel, _ core: SummitCore) throws -> String? {
    try core.grids(trackID: m.trackID).first { $0.isActive }?.source
}

@MainActor
@Test func editorShowsTheGridTheDecksPlay() throws {
    let (m, core, dir) = try makeEditor()
    defer { try? FileManager.default.removeItem(at: dir) }
    try importedBPM(m, core, bpm: 128, confidence: 0.9)
    let a = try #require(m.analyzedGrid)
    #expect(m.state.grid?.source == "analyzed" && m.state.grid?.firstBeatMs == a.firstBeatMs, "not the import's 0:00")
    #expect(m.state.activeSource == "imported" && m.gridPlayed?.check == false)
    // an edit starts from what is shown; undo puts the import back as the active row
    m.nudge(ms: 10)
    #expect(try activeSource(m, core) == "user")
    m.undo()
    #expect(try activeSource(m, core) == "imported")
    #expect(m.state.grid?.firstBeatMs == a.firstBeatMs && !m.state.gridLocked)
    // locking keeps what is shown
    m.setGridLocked(true)
    #expect(m.state.grid?.source == "user" && abs((m.state.grid?.firstBeatMs ?? 0) - a.firstBeatMs) < 0.01)
}

@MainActor
@Test func beat1ChecksAnswerUndoAndExport() async throws {
    let was = GridEditorAudition.offlineForTests
    GridEditorAudition.offlineForTests = true
    defer { GridEditorAudition.offlineForTests = was }
    let (m, core, dir) = try makeEditor()
    defer { try? FileManager.default.removeItem(at: dir) }
    try importedBPM(m, core, bpm: 128, confidence: 0.1)
    let b = Beat1Model(core: core)
    await b.load()
    let it = try #require(b.item)
    #expect(it.uid == m.uid && it.reason == "unsure" && b.left == 1)
    #expect(b.playing, "it plays by itself")
    let one = try #require(b.this.beats.first { $0.b == 1 && $0.t > 5 }), beat = 60 / b.this.bpm
    let other = try #require(b.that.beats.min { abs($0.t - one.t) < abs($1.t - one.t) })
    #expect(other.b == 3 && abs(other.t - one.t) < 0.002, "the other answer: the same beats, half a bar away")

    // "that one": the user's grid with that bar line, and nothing left to check
    b.answer(.that)
    #expect(b.item == nil && b.left == 0 && b.answered == 1 && !b.playing)
    m.load()
    #expect(m.state.grid?.source == "user" && m.state.gridLocked)
    #expect(m.beats.contains { $0.b == 3 && abs($0.t - one.t) < 0.002 })
    let truth = try JSONDecoder().decode(CoreJSON.self, from: try b.truth())
    guard case .object(let o) = truth, case .array(let ts)? = o["tracks"] else { Issue.record("no tracks in the export"); return }
    #expect(ts.count == 1)

    // undo: asked again, the library as before
    b.undo()
    #expect(b.item?.uid == m.uid && b.answered == 0 && b.left == 1 && !b.canUndo)
    #expect(try activeSource(m, core) == "imported")
    #expect(try core.grids(trackID: m.trackID).contains { $0.source == "user" } == false)

    // tap near the next beat: that beat is a 1, the beats themselves stay
    if b.playing { b.toggle() }
    b.playhead = one.t + beat + 0.05
    b.tap()
    m.load()
    #expect(m.beats.contains { $0.b == 1 && abs($0.t - (one.t + beat)) < 0.002 })
    b.undo()

    // skip saves nothing
    b.skip()
    #expect(b.item == nil && b.answered == 0)
    #expect(try activeSource(m, core) == "imported")
    b.close()
}

/// rekordbox's collection export: counted first, applied on one click, taken back by one Undo, also from a new sheet.
@MainActor
@Test func rekordboxGridsPreviewApplyUndo() async throws {
    let was = GridEditorAudition.offlineForTests
    GridEditorAudition.offlineForTests = true
    defer { GridEditorAudition.offlineForTests = was }
    let (m, core, dir) = try makeEditor()
    defer { try? FileManager.default.removeItem(at: dir) }
    let t = try #require(try core.track(uid: m.uid)), was0 = try core.grids(trackID: t.id)
    let a = try #require(m.analyzedGrid)
    // the same beats, beat 1 one beat later than the analysis has it
    let one = a.firstBeatMs / 1000 + 60 / a.bpm
    let url = URL(fileURLWithPath: try #require(t.path)).absoluteString.replacingOccurrences(of: "file:///", with: "file://localhost/")
    let xml = dir.appendingPathComponent("rekordbox.xml")
    try """
    <?xml version="1.0" encoding="UTF-8"?><DJ_PLAYLISTS Version="1.0.0"><COLLECTION Entries="1"><TRACK TrackID="1" Name="Track" \
    TotalTime="\(Int((t.durationMs ?? 0) / 1000))" AverageBpm="\(String(format: "%.2f", a.bpm))" Location="\(url)">\
    <TEMPO Inizio="\(String(format: "%.3f", one))" Bpm="\(String(format: "%.2f", a.bpm))" Metro="4/4" Battito="1"/></TRACK></COLLECTION></DJ_PLAYLISTS>
    """.write(to: xml, atomically: true, encoding: .utf8)

    let r = RBGridModel(core: core)
    await r.load(path: xml.path)
    #expect(r.error == nil)
    let p = try #require(r.preview)
    #expect(p.matched == 1 && p.change == 1 && p.bar == 1 && p.held == 0 && p.skipped == 0)
    #expect(try core.grids(trackID: t.id) == was0, "the preview saves nothing")
    #expect(RBGridS.counts(p) == "1 tracks matched · 1 would change · 0 skipped")

    await r.apply()
    #expect(r.error == nil && !r.busy && r.changed && r.last?.tracks == 1)
    m.load()
    #expect(m.state.grid?.source == "imported" && abs((m.state.grid?.firstBeatMs ?? 0) - one * 1000) < 1 && m.gridPlayed?.check == false)
    let b = Beat1Model(core: core)
    await b.load()
    #expect(b.item?.reason == "rekordbox" && b.item?.that != nil, "both are marked in the checks")
    b.close()

    let again = RBGridModel(core: core)   // a new sheet, as after a relaunch
    await again.load(path: xml.path)
    #expect(again.last?.tracks == 1 && again.preview?.change == 0)
    await again.undo()
    #expect(again.last == nil)
    #expect(try core.grids(trackID: t.id) == was0)
    #expect(try core.track(uid: m.uid)?.bpm == t.bpm)
}
