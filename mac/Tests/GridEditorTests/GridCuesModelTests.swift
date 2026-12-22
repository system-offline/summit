// [gridcues] The editor model: opening never writes, same-BPM entry is a no-op, pads set / jump, quantize, and the
// cues as the decks take them (one source of truth: the cues table).
import AVFoundation
import Foundation
import PerformEngine
import SummitKit
import Testing
@testable import Summit

@MainActor
@Test func loadNeverAnalysesOrWrites() throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("gc-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: dir) }
    try writeSynthWAV(dir.appendingPathComponent("music/Synth/Track.wav"))
    let core = try SummitCore(path: dir.appendingPathComponent("core.db").path)
    _ = try core.addWatchFolder(path: dir.appendingPathComponent("music").path)
    try core.scan(force: true)
    var tracks: [CoreTrackRow] = []
    for _ in 0..<100 where tracks.isEmpty { tracks = (try? core.tracks()) ?? []; if tracks.isEmpty { Thread.sleep(forTimeInterval: 0.05) } }
    let t = try #require(tracks.first)
    _ = try core.callRaw("analysis.run_now", "{\"id\": \(t.id), \"kinds\": [\"beatgrid\", \"waveform\"]}")
    let before = try #require(try core.track(uid: t.uid))
    let m = GridEditorModel(uid: t.uid, core: core)
    m.load()
    Thread.sleep(forTimeInterval: 0.5)
    #expect(m.busy == nil, "no analysis started on open")
    #expect(m.needsAnalysis)
    let after = try #require(try core.track(uid: t.uid))
    #expect(after.cues == before.cues && after.grids == before.grids && after.gridLocked == before.gridLocked)
    #expect(m.segments.isEmpty)
}

@MainActor
@Test func sameBPMIsNoChange() throws {
    let (m, core, dir) = try makeEditor()
    defer { try? FileManager.default.removeItem(at: dir) }
    let g0 = try #require(m.state.grid)
    m.setBPM(g0.bpm)
    m.setBPM((g0.bpm * 100).rounded() / 100)
    #expect(!m.canUndo, "typing the same BPM changes nothing")
    #expect(try core.grids(trackID: m.trackID).first { $0.isActive }?.source == g0.source)
    #expect(!m.state.gridLocked || g0.source == "user")
}

@MainActor
@Test func padsQuantizeAndDeckCues() throws {
    let (m, _, dir) = try makeEditor()
    defer { try? FileManager.default.removeItem(at: dir) }
    let saved = UserDefaults.standard.object(forKey: "summit.ge.quantize")
    defer { if let saved { UserDefaults.standard.set(saved, forKey: "summit.ge.quantize") } else { UserDefaults.standard.removeObject(forKey: "summit.ge.quantize") } }
    m.clearAuto()
    m.quantize = false
    m.seek(20.123)
    m.padPressed(5)
    #expect(abs((m.hotCue(5)?.startMs ?? 0) - 20123) < 1, "quantize off: exactly at the playhead")
    m.quantize = true
    m.seek(30.05)
    m.setHotCue(5)
    let snapped = try #require(m.hotCue(5)).startMs / 1000
    #expect(m.beats.contains { abs($0.t - snapped) < 0.001 }, "quantize on: on a beat")
    m.seek(0)
    m.padPressed(5)
    #expect(abs(m.playhead - snapped) < 0.001, "a set pad jumps")
    m.addMemoryCue()
    m.addMemoryCue()   // the same spot twice: one memory cue
    #expect(m.listCues.filter { $0.kind == "memory" }.count == 1)
    let (hot, memory) = GridEditRefresh.deckCues(m.state.cues)
    #expect(hot.count == 8 && hot[5].map { abs($0 - snapped) < 0.001 } == true && hot.enumerated().allSatisfy { $0.offset == 5 || $0.element == nil })
    #expect(memory.count == 1)
    m.renameCue(try #require(m.hotCue(5)), "  Vocal in ")
    #expect(m.hotCue(5)?.name == "Vocal in")
    m.recolorCue(try #require(m.hotCue(5)), "#DE44CF")
    #expect(m.hotCue(5)?.color == "#DE44CF")
}

@MainActor
@Test func zoomIsInBars() throws {
    let (m, _, dir) = try makeEditor()
    defer { try? FileManager.default.removeItem(at: dir) }
    let saved = UserDefaults.standard.object(forKey: GridEditorModel.zoomKey)
    defer { if let saved { UserDefaults.standard.set(saved, forKey: GridEditorModel.zoomKey) } else { UserDefaults.standard.removeObject(forKey: GridEditorModel.zoomKey) } }
    m.zoomBars = 4
    m.applyZoom(keepCentre: true)
    #expect(abs(m.span - 4 * 240 / (m.bpm ?? 128)) < 0.05)
    m.zoom(0.5)
    #expect(m.zoomBars == 2)
    for _ in 0..<10 { m.zoom(2) }
    #expect(m.zoomBars == 32)
    let p = m.playhead
    m.step(1, bar: false)
    #expect(m.playhead > p)
}

/// [swperf] Undo takes back its own step only: ⌘Z on a grid nudge used to write the whole old state back, deleting a hot
/// cue the deck had saved since.
@MainActor
@Test func undoKeepsWhatADeckSavedSince() throws {
    let (m, core, dir) = try makeEditor()
    defer { try? FileManager.default.removeItem(at: dir) }
    m.clearAuto()
    m.quantize = false
    let first = try #require(m.beats.first?.t)
    m.nudge(ms: 7)
    m.seek(12); m.setHotCue(1)
    // the deck saves pad 4
    let stored = try #require(try core.track(uid: m.uid)).cues
    try core.setCues(trackID: m.trackID, stored + [CoreCue(kind: "hot", slot: 3, startMs: 9000)])
    m.undo()   // pad 2
    #expect(m.hotCue(1) == nil && m.hotCue(3) != nil, "undoing a cue removed the deck's")
    m.undo()   // the nudge
    #expect(abs((m.beats.first?.t ?? 0) - first) < 0.0005)
    #expect(m.hotCue(3) != nil, "undoing the grid removed the deck's cue")
    m.redo(); m.redo()
    #expect(abs((m.beats.first?.t ?? 0) - first - 0.007) < 0.0005 && m.hotCue(1) != nil && m.hotCue(3) != nil)
}

@MainActor
@Test func auditionStopsAtTheEnd() throws {
    let (m, _, dir) = try makeEditor()
    defer { try? FileManager.default.removeItem(at: dir) }
    let was = GridEditorAudition.offlineForTests
    GridEditorAudition.offlineForTests = true
    defer { GridEditorAudition.offlineForTests = was }
    m.seek(m.duration - 0.5)
    m.togglePlay()
    let e = try #require(m.audition.engine)
    let buf = try #require(AVAudioPCMBuffer(pcmFormat: e.manualRenderingFormat, frameCapacity: 4096))
    for _ in 0..<20 { _ = try e.renderOffline(4096, to: buf) }
    m.tick()
    #expect(!m.audition.playing && m.playhead == m.duration, "played on past the end: \(m.playhead) of \(m.duration)")
}

@MainActor
@Test func aClickOnTheRulerIsNotADrag() {
    #expect(!GridEditorModel.isDrag(1) && !GridEditorModel.isDrag(-2) && GridEditorModel.isDrag(3))
}

/// [swperf] A color the user gave an auto cue stays when the auto cues are placed again.
@MainActor
@Test func aRecoloredAutoCueKeepsItsColor() async throws {
    let (m, core, dir) = try makeEditor()
    defer { try? FileManager.default.removeItem(at: dir) }
    let c = try #require(m.state.cues.first { $0.kind == "hot" && $0.source == "analyzed" })
    m.recolorCue(c, "#DE44CF")
    m.regenerate()
    #expect(m.busy != nil)
    for _ in 0..<600 where m.busy != nil { try await Task.sleep(for: .milliseconds(50)) }
    let kept = { (cues: [CoreCue]) in cues.contains { $0.kind == "hot" && $0.color == "#DE44CF" && abs($0.startMs - c.startMs) < 0.5 } }
    #expect(kept(m.state.cues), "placing the auto cues again threw the color away")
    #expect(kept(try #require(try core.track(uid: m.uid)).cues), "not saved")
}
