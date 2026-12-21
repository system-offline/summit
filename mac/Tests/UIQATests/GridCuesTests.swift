import AppKit
import PerformEngine
import SQLite3
import SwiftUI
import SummitUI
import Testing
@testable import Summit

/// [gridcues] The Grid & Cues editor at the user's full-screen sizes, on a temp database with a synthetic track
/// (never the user's library):
/// - opening it writes nothing (no analysis, no grid / key / cue change), even for a track that misses its sections;
/// - layout: header, transport, overview, waveform at a normal height, the 8 pads, grid tools, memory cues and key all
///   fit without overlapping, analysis marks off and on, help layer off and on;
/// - pads set / jump / delete (undoable), never more than 8 hot cues; the analysis marks toggle is remembered.
extension UIQA {
@MainActor @Suite(.serialized) struct GridCuesTests {
    static let sizes = [CGSize(width: 1512, height: 982), CGSize(width: 1512, height: 945)]

    /// A temp library with one synthetic 120 BPM track, analysed with `kinds`.
    static func makeTrack(kinds: [String]) throws -> (SummitCore, String, URL) {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("gridcues-\(UUID().uuidString)")
        let music = dir.appendingPathComponent("music/Synth")
        try FileManager.default.createDirectory(at: music, withIntermediateDirectories: true)
        try FileManager.default.copyItem(atPath: TestAudio.wav(seconds: 64, bpm: 120), toPath: music.appendingPathComponent("Track.wav").path)
        let dbPath = dir.appendingPathComponent("core.db").path
        let core = try SummitCore(path: dbPath)
        _ = try core.addWatchFolder(path: dir.appendingPathComponent("music").path)
        try core.scan(force: true)
        var tracks: [CoreTrackRow] = []
        for _ in 0..<200 where tracks.isEmpty { tracks = (try? core.tracks()) ?? []; if tracks.isEmpty { Thread.sleep(forTimeInterval: 0.05) } }
        let t = try #require(tracks.first)
        let list = kinds.map { "\"\($0)\"" }.joined(separator: ",")
        _ = try core.callRaw("analysis.run_now", "{\"id\": \(t.id), \"kinds\": [\(list)]}")
        return (core, t.uid, dir)
    }

    /// Everything the editor could write, read with a separate read-only connection.
    static func fingerprint(_ dir: URL) -> String {
        var db: OpaquePointer?
        guard sqlite3_open_v2(dir.appendingPathComponent("core.db").path, &db, SQLITE_OPEN_READONLY, nil) == SQLITE_OK else { return "open failed" }
        defer { sqlite3_close(db) }
        let queries = [
            "SELECT count(*), coalesce(sum(updated_at),0), coalesce(sum(is_active),0), coalesce(sum(bpm),0) FROM beatgrids",
            "SELECT count(*), coalesce(sum(updated_at),0), coalesce(sum(start_ms),0) FROM cues",
            "SELECT count(*) FROM segments",
            "SELECT count(*), coalesce(sum(updated_at),0) FROM analysis_blobs",
            "SELECT count(*) FROM track_keys",
            "SELECT coalesce(sum(bpm),0), group_concat(key), coalesce(sum(grid_locked),0) FROM tracks",
        ]
        return queries.map { q in
            var st: OpaquePointer?
            guard sqlite3_prepare_v2(db, q, -1, &st, nil) == SQLITE_OK else { return "?" }
            defer { sqlite3_finalize(st) }
            guard sqlite3_step(st) == SQLITE_ROW else { return "-" }
            return (0..<sqlite3_column_count(st)).map { i in sqlite3_column_text(st, i).map { String(cString: $0) } ?? "nil" }.joined(separator: ",")
        }.joined(separator: " | ")
    }

    static func host(_ m: GridEditorModel, _ size: CGSize) -> UIHost {
        UIHost(size: size) { GridEditorView(model: m).padding(.top, 22) }
    }

    @Test(arguments: sizes)
    func openingNeverWrites(_ size: CGSize) async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            UserDefaults.standard.removeObject(forKey: "summit.ge.showAnalysis")
            // grid + waveform but no sections: the old editor ran the analysis (sections, auto cues) on open
            let (core, uid, dir) = try Self.makeTrack(kinds: ["beatgrid", "waveform"])
            defer { try? FileManager.default.removeItem(at: dir) }
            let before = Self.fingerprint(dir)
            let m = GridEditorModel(uid: uid, core: core)
            let h = Self.host(m, size)
            h.pump(2.0)
            #expect(m.loaded && m.busy == nil, "the editor opened and started nothing")
            #expect(m.needsAnalysis, "a track without sections offers Analyse instead of running it")
            #expect(!m.canUndo, "nothing was recorded as a change")
            let after = Self.fingerprint(dir)
            #expect(before == after, "opening the editor wrote to the database:\n\(before)\n→\n\(after)")
            h.close()
        }
    }

    @Test(arguments: sizes, [false, true])
    func layoutFits(_ size: CGSize, _ analysis: Bool) async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            UserDefaults.standard.set(analysis, forKey: "summit.ge.showAnalysis")
            defer { UserDefaults.standard.removeObject(forKey: "summit.ge.showAnalysis") }
            let (core, uid, dir) = try Self.makeTrack(kinds: ["beatgrid", "waveform", "structure"])
            defer { try? FileManager.default.removeItem(at: dir) }
            for helpOn in [false, true] {
                HelpLayer.shared.isOn = helpOn
                defer { HelpLayer.shared.isOn = false }
                let m = GridEditorModel(uid: uid, core: core)
                let h = Self.host(m, size)
                h.pump(1.2)
                let bounds = CGRect(origin: .zero, size: size)
                let ids = ["ge.header", "ge.transport", "ge.overview", "ge.wave", "ge.pads", "ge.grid", "ge.memory", "ge.key"]
                let frames = Dictionary(uniqueKeysWithValues: ids.compactMap { id in h.frame(id).map { (id, $0) } })
                let ctx = "\(Int(size.width))×\(Int(size.height)) analysis \(analysis) help \(helpOn)"
                #expect(frames.count == ids.count, "missing at \(ctx): \(Set(ids).subtracting(frames.keys).sorted())")
                #expect(UIGeometry.outside(frames, bounds: bounds).isEmpty, "off screen at \(ctx): \(UIGeometry.outside(frames, bounds: bounds))")
                #expect(UIGeometry.overlaps(frames).isEmpty, "overlap at \(ctx): \(UIGeometry.overlaps(frames))")
                // the waveform is a normal size (ruler + waveform [+ sections]), not the whole window
                if let w = frames["ge.wave"] {
                    #expect(w.height >= 190 && w.height <= 230, "waveform \(Int(w.height)) pt tall at \(ctx)")
                    #expect(w.height < size.height * 0.3, "waveform takes \(Int(100 * w.height / size.height)) % of the window at \(ctx)")
                }
                if let mem = frames["ge.memory"] { #expect(mem.height >= 150, "memory cues get \(Int(mem.height)) pt at \(ctx)") }
                let pads = h.frames(prefix: "ge.pad.")
                #expect(pads.count == 8, "8 hot cue pads at \(ctx), got \(pads.count)")
                #expect(UIGeometry.overlaps(pads).isEmpty && UIGeometry.outside(pads, bounds: bounds).isEmpty, "pads overlap / leave the window at \(ctx)")
                #expect(pads.values.allSatisfy { $0.width >= 80 && $0.height >= 34 }, "pads too small at \(ctx): \(pads.values.map { Int($0.width) })")
                #expect((h.frame("ge.sections") != nil) == analysis, "sections strip follows the Analysis toggle at \(ctx)")
                h.close()
            }
        }
    }

    @Test func padsSetJumpDeleteAndAtMostEight() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let (core, uid, dir) = try Self.makeTrack(kinds: ["beatgrid", "waveform"])
            defer { try? FileManager.default.removeItem(at: dir) }
            let m = GridEditorModel(uid: uid, core: core)
            let h = Self.host(m, Self.sizes[0])
            defer { h.close() }
            h.pump(0.6)
            m.quantize = true
            #expect(m.hotCue(2) == nil)
            m.seek(10.1)
            m.padPressed(2)                     // empty pad: saves the playhead (on the nearest beat)
            let c = try #require(m.hotCue(2))
            #expect(abs(c.startMs / 1000 - 10.0) < 0.06, "snapped to the beat at 10 s, got \(c.startMs / 1000)")
            #expect(c.source == "user")
            #expect(try core.track(uid: uid)?.cues.contains { $0.kind == "hot" && $0.slot == 2 } == true, "stored where decks read it")
            m.seek(30)
            m.padPressed(2)                     // set pad: jumps there
            #expect(abs(m.playhead - c.startMs / 1000) < 0.001)
            #expect(m.viewStart <= m.playhead && m.playhead <= m.viewStart + m.span, "the view follows the jump")
            m.deleteCue(c)
            #expect(m.hotCue(2) == nil)
            m.undo()
            #expect(m.hotCue(2) != nil, "delete is undoable")
            for i in 0..<8 { m.seek(Double(i) * 4 + 2); m.setHotCue(i) }
            for i in 0..<8 { m.seek(Double(i) * 3 + 1); m.setHotCue(i) }
            m.setHotCue(8)                      // no 9th pad
            let hot = (try core.track(uid: uid)?.cues ?? []).filter { $0.kind == "hot" }
            #expect(hot.count == 8 && Set(hot.compactMap(\.slot)) == Set(0..<8), "at most 8 hot cues, one per pad: \(hot.map { $0.slot ?? -1 })")
        }
    }

    @Test func analysisToggleIsRemembered() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            UserDefaults.standard.removeObject(forKey: "summit.ge.showAnalysis")
            defer { UserDefaults.standard.removeObject(forKey: "summit.ge.showAnalysis") }
            let (core, uid, dir) = try Self.makeTrack(kinds: ["beatgrid", "waveform", "structure"])
            defer { try? FileManager.default.removeItem(at: dir) }
            let m = GridEditorModel(uid: uid, core: core)
            let h = Self.host(m, Self.sizes[0])
            h.pump(0.8)
            #expect(h.frame("ge.sections") == nil, "analysis marks are off by default")
            #expect(h.frame("ge.accents") == nil)
            #expect(m.accents.phase == .idle, "accents aren't read (or analysed) while hidden")
            UserDefaults.standard.set(true, forKey: "summit.ge.showAnalysis")
            h.pump(0.5)
            #expect(h.frame("ge.sections") != nil, "switching Analysis on shows the sections")
            h.close()
            let m2 = GridEditorModel(uid: uid, core: core)
            let h2 = Self.host(m2, Self.sizes[0])
            h2.pump(0.8)
            #expect(h2.frame("ge.sections") != nil, "remembered for the next editor")
            h2.close()
        }
    }
}
}
