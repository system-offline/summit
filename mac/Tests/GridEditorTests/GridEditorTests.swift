// Grid & cue editor (GridEditor/): edits go through the core, auto cues stay auto until accepted, and undo / redo
// restore grid, key and cues. Runs on a temp database with a synthetic 128 BPM track (no real library).
import Foundation
import PerformEngine
import SummitKit
import Testing
@testable import Summit

/// A 64-bar 128 BPM stereo WAV: kick + bass from bar 16, a louder "drop" from bar 40.
func writeSynthWAV(_ url: URL) throws {
    let sr = 22050.0, bpm = 128.0, beat = 60 / bpm, offset = 0.25
    let n = Int((offset + 64 * 4 * beat + 1) * sr)
    var pcm = [Int16](repeating: 0, count: n * 2)
    for i in 0..<n {
        let t = Double(i) / sr
        let bt = (t - offset) / beat
        guard bt >= 0, bt < 256 else { continue }
        let bar = Int(bt) / 4, ph = (bt - floor(bt)) * beat
        var s = 0.0
        let off = (bt + 0.5).truncatingRemainder(dividingBy: 1) * beat
        if off < 0.03 { s += 0.05 * Double.random(in: -1...1) }
        if bar >= 16, ph < 0.15 { s += 0.7 * sin(2 * .pi * (50 + 100 * exp(-ph * 30)) * ph) * exp(-ph * 15) }
        if bar >= 16 { s += 0.2 * sin(2 * .pi * 55 * t) }
        if bar >= 40 { s += 0.15 * sin(2 * .pi * 220 * t) + 0.1 * sin(2 * .pi * 330 * t) }
        let v = Int16(max(-1, min(1, s)) * 30000)
        pcm[2 * i] = v; pcm[2 * i + 1] = v
    }
    var d = Data()
    func u32(_ v: UInt32) { withUnsafeBytes(of: v.littleEndian) { d.append(contentsOf: $0) } }
    func u16(_ v: UInt16) { withUnsafeBytes(of: v.littleEndian) { d.append(contentsOf: $0) } }
    d.append(contentsOf: Array("RIFF".utf8)); u32(UInt32(36 + pcm.count * 2)); d.append(contentsOf: Array("WAVEfmt ".utf8))
    u32(16); u16(1); u16(2); u32(UInt32(sr)); u32(UInt32(sr) * 4); u16(4); u16(16)
    d.append(contentsOf: Array("data".utf8)); u32(UInt32(pcm.count * 2))
    pcm.withUnsafeBytes { d.append(contentsOf: $0) }
    try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
    try d.write(to: url)
}

@MainActor
func makeEditor() throws -> (GridEditorModel, SummitCore, URL) {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("ge-\(UUID().uuidString)")
    try writeSynthWAV(dir.appendingPathComponent("music/Synth/Track.wav"))
    let core = try SummitCore(path: dir.appendingPathComponent("core.db").path)
    _ = try core.addWatchFolder(path: dir.appendingPathComponent("music").path)
    try core.scan(force: true)
    var tracks: [CoreTrackRow] = []
    for _ in 0..<100 where tracks.isEmpty { tracks = (try? core.tracks()) ?? []; if tracks.isEmpty { Thread.sleep(forTimeInterval: 0.05) } }
    let t = try #require(tracks.first)
    _ = try core.callRaw("analysis.run_now", "{\"id\": \(t.id), \"kinds\": [\"beatgrid\", \"waveform\", \"structure\"]}")
    let m = GridEditorModel(uid: t.uid, core: core)
    m.load()
    return (m, core, dir)
}

@MainActor
@Test func editsUndoRedoAndAutoCues() throws {
    let (m, core, dir) = try makeEditor()
    defer { try? FileManager.default.removeItem(at: dir) }
    let g0 = try #require(m.state.grid)
    #expect(g0.source == "analyzed")
    #expect(abs(g0.bpm - 128) < 0.6)
    #expect(!m.beats.isEmpty)
    #expect(!m.autoCues.isEmpty, "auto cues placed on first analysis")
    #expect(m.autoCues.allSatisfy { $0.name != nil && $0.color != nil })

    // nudge +10 ms: a user grid, locked
    m.nudge(ms: 10)
    let g1 = try #require(m.state.grid)
    #expect(g1.source == "user" && m.state.gridLocked)
    #expect(abs(g1.firstBeatMs - (g0.firstBeatMs + 10)) < 0.01 || abs(g1.firstBeatMs - g0.firstBeatMs) > 0)
    #expect(try core.grids(trackID: m.trackID).first { $0.isActive }?.source == "user")

    // ×2, then undo twice → the analysed grid again, unlocked
    m.double()
    #expect(abs((m.bpm ?? 0) - g0.bpm * 2) < 0.01)
    m.undo()
    #expect(abs((m.bpm ?? 0) - g0.bpm) < 0.01)
    m.undo()
    #expect(m.state.grid?.source == "analyzed" && !m.state.gridLocked)
    #expect(!m.canUndo && m.canRedo)
    m.redo()
    #expect(m.state.grid?.source == "user")

    // key override + lock, undo
    m.setKey("8A")
    #expect(m.state.key == "8A" && m.state.keyLocked)
    m.undo()
    #expect(m.state.keySource != "user")

    // a user cue + accept one auto cue; clear the rest; undo brings auto cues back as auto
    m.playhead = 30
    m.setHotCue(7)
    #expect(m.userCues.contains { $0.slot == 7 })
    let nAuto = m.autoCues.count
    let first = try #require(m.autoCues.first)
    m.acceptCue(first)
    #expect(m.autoCues.count == nAuto - 1)
    m.clearAuto()
    #expect(m.autoCues.isEmpty && m.userCues.count == 2)
    m.undo()
    #expect(m.autoCues.count == nAuto - 1)

    // regenerating never touches the user's cues
    _ = try core.callRaw("cues.auto", "{\"id\": \(m.trackID)}")
    m.load()
    #expect(m.userCues.contains { $0.slot == 7 && $0.source == "user" })
    #expect(m.userCues.count == 2)
}

@MainActor
@Test func resetAndMarkers() throws {
    let (m, _, dir) = try makeEditor()
    defer { try? FileManager.default.removeItem(at: dir) }
    m.playhead = 40
    m.addMarkerHere()
    let at = try #require(m.pendingMarker)
    #expect(m.markers.count <= 1, "nothing stored until the tempo is entered")
    m.addMarker(at: at, bpm: 130)
    #expect(m.markers.count == 2)
    #expect(m.selectedMarker == 1)
    m.setMarkerBPM(1, 131)
    #expect(abs((m.markers.last?.bpm ?? 0) - 131) < 0.01)
    m.removeMarker(1)
    #expect(m.markers.count <= 1)
    m.setBPM(126)
    #expect(abs((m.bpm ?? 0) - 126) < 0.01)
    m.resetGrid()
    #expect(m.state.grid?.source == "analyzed")
    m.undo()
    #expect(abs((m.bpm ?? 0) - 126) < 0.01)
}

// [cuesgrid] A grid edit with the track on a deck: the deck's grid (beat phase, BPM) changes in place while it plays,
// the library row's BPM / key update, and a bound lighting show's clock can follow. No reload.
@MainActor
@Test func gridEditsReachTheDeckAndTheLibraryRow() async throws {
    // [uifix] PerformModel.shared is process-wide: one test at a time drives it (UI QA suites host the app too).
    try await SharedStateGate.run {
    let (m, core, dir) = try makeEditor()
    defer { try? FileManager.default.removeItem(at: dir) }
    let path = try #require(m.path)
    let g0 = try #require(m.state.grid)

    // the library as the app holds it (BPM / key columns read this)
    let lib = LibraryStore(api: APIClient())
    lib.apply(LibraryPayload(tracks: [Track(id: m.uid, artist: "Synth", title: "Track", bpm: Int(g0.bpm.rounded()), key: nil)]))
    PerformModel.shared.library = lib
    let rev0 = lib.revision

    // the track on deck A, playing, with the library's grids (what PerformModel.load sends)
    let e = try Engine(.null)
    let ready = try await e.load(deck: 0, path: path, bpm: g0.bpm)
    @MainActor func grids() throws -> JSONValue? {
        let info = try core.call("app.perform_track", ["id": CoreJSON.string(m.uid)], as: JSONValue.self)
        if case .object(let o) = info { return o["grids"] }
        return nil
    }
    PerformModel.sendGrids(e, 0, gen: ready.loadGen, try grids())
    try e.send(.play(deck: 0))
    try await Task.sleep(for: .milliseconds(300))
    let a = e.snapshot().deck(0)
    #expect(a.isPlaying)
    #expect(abs(a.beatOffset - (g0.firstBeatMs / 1000).truncatingRemainder(dividingBy: 60 / g0.bpm)) < 0.002 || abs(a.beatOffset - g0.firstBeatMs / 1000) < 0.002,
            "deck on the library grid: \(a.beatOffset) vs \(g0.firstBeatMs)")

    // the edit: nudge +20 ms and set the BPM to 127; the editor posts .summitGridEdited (uid, bpm, key)
    var posted: [[AnyHashable: Any]] = []
    let tok = NotificationCenter.default.addObserver(forName: .summitGridEdited, object: nil, queue: nil) { posted.append($0.userInfo ?? [:]) }
    defer { NotificationCenter.default.removeObserver(tok) }
    m.nudge(ms: 20)
    #expect(posted.last?["uid"] as? String == m.uid)
    // GridEditRefresh (started by the editor) patched the library row: no reload
    m.setBPM(127)
    #expect(lib.track(id: m.uid)?.bpm == 127, "library BPM column")
    #expect(lib.revision > rev0, "browser / shift match key on revision")
    m.setKey("8A")
    #expect(lib.track(id: m.uid)?.key == "8A", "library key column")

    // the deck gets the edited grids for the same load (PerformModel.regrid does exactly this per deck)
    let before = e.snapshot().deck(0)
    PerformModel.sendGrids(e, 0, gen: before.loadGen, try grids())
    try await Task.sleep(for: .milliseconds(150))
    let b = e.snapshot().deck(0)
    #expect(b.loadGen == ready.loadGen, "no reload")
    #expect(b.isPlaying, "still playing")
    #expect(b.position > before.position, "playhead kept going: \(before.position) → \(b.position)")
    #expect(abs((b.bpm ?? 0) - 127) < 1e-6, "deck BPM \(b.bpm ?? 0)")
    let g1 = try #require(m.state.grid)
    #expect(abs(b.beatOffset - (g1.firstBeatMs / 1000).truncatingRemainder(dividingBy: 60 / 127)) < 0.002 || abs(b.beatOffset - g1.firstBeatMs / 1000) < 0.002,
            "deck on the edited grid: \(b.beatOffset) vs \(g1.firstBeatMs)")
    #expect(abs(b.beatOffset - a.beatOffset) > 0.005, "beat phase moved: \(a.beatOffset) → \(b.beatOffset)")
    }
}

@Test func showClockFollowsTheGrid() throws {
    let show = #"{"version":1,"meta":{"track_id":"t1","title":"a \"bpm\":1 b","bpm":128.0,"beat_offset_ms":250.0,"seed":18446744073709551615,"generator":"x"},"timebase":"beats","tracks":[]}"#
    let d = Data(show.utf8)
    let c = try #require(GridEditRefresh.showClock(d))
    #expect(c.bpm == 128 && c.offsetMs == 250)
    let out = try #require(GridEditRefresh.retimed(d, bpm: 127.5, offsetMs: 270))
    let s = String(decoding: out, as: UTF8.self)
    #expect(s.contains(#""bpm":127.5"#) && s.contains(#""beat_offset_ms":270.0"#))
    #expect(s.contains(#""title":"a \"bpm\":1 b""#), "strings untouched")
    #expect(s.contains("18446744073709551615"), "64-bit seed kept exactly")
    #expect(GridEditRefresh.showClock(Data(#"{"meta":{"bpm":120},"timebase":"ms"}"#.utf8)) == nil, "ms shows follow track time")
    // beat 0 → the new grid's nearest downbeat, tempo from the grid there
    var beats: [(time: Double, inBar: Int)] = []
    for i in 0..<32 {
        let t: Double = 0.27 + Double(i) * 60.0 / 127.5
        beats.append((time: t, inBar: i % 4 + 1))
    }
    let g = try #require(GridEditRefresh.nearestDownbeat(beats, to: 0.25))
    #expect(abs(g.time - 0.27) < 1e-9 && abs(g.bpm - 127.5) < 1e-6)
    #expect(GridEditRefresh.showFileName("a/b c") == "a_b_c.json")
}
