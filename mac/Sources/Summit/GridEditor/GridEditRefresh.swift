import Foundation
import PerformEngine
import SummitKit

// Grid & cue edits reach everything that shows the track right away (no reload, audio keeps playing):
//
// - decks holding the track: the engine gets the track's grids again (`Engine.setGrids` for the current load:
//   beat grid, phase, quantize, sync, loops, waveform beat lines and the XDJ-AZ screens all read the deck's
//   selected grid), and the key for the AZ screens / key sync;
// - the library row (BPM and key columns, BPM sort, search) and with it the browser and shift match, which
//   follow `LibraryStore.revision`;
// - the lighting show bound to such a deck: its beat clock moves onto the deck's new grid.
//
// The editor posts `.summitGridEdited` (uid, bpm, key) after every saved change, undo and redo.

/// Listens for `.summitGridEdited` and refreshes decks, library and lighting.
@MainActor
final class GridEditRefresh {
    static let shared = GridEditRefresh()
    private var token: NSObjectProtocol?
    /// Per uid: what the last refresh did (tests and the "why": which decks were re-gridded).
    private(set) var lastRefresh: [String: [Int]] = [:]

    /// Idempotent: the first editor that opens starts it.
    func start() {
        guard token == nil else { return }
        token = NotificationCenter.default.addObserver(forName: .summitGridEdited, object: nil, queue: nil) { n in
            let info = n.userInfo ?? [:]
            guard let uid = info["uid"] as? String else { return }
            let bpm = info["bpm"] as? Double
            let key = info["key"] as? String
            let cues = info["cues"] as? [CoreCue]
            // posted on the main thread by the editor (synchronously, so the library is patched when post returns)
            if Thread.isMainThread {
                MainActor.assumeIsolated { GridEditRefresh.shared.refresh(uid: uid, bpm: bpm, key: key, cues: cues) }
            } else {
                Task { @MainActor in GridEditRefresh.shared.refresh(uid: uid, bpm: bpm, key: key, cues: cues) }
            }
        }
    }

    func refresh(uid: String, bpm: Double?, key: String?, cues: [CoreCue]? = nil) {
        let pm = PerformModel.shared
        let keyChanged = pm.library?.track(id: uid).map { $0.key != key } ?? false
        pm.library?.patchTrack(id: uid, bpm: bpm, key: key)
        lastRefresh[uid] = pm.regrid(uid: uid, keyChanged: keyChanged)
        // [gridcues] one set of cues: decks holding the track take the editor's pads and memory cues
        if let cues {
            let (hot, memory) = Self.deckCues(cues)
            pm.applyEditedCues(uid: uid, hot: hot, memory: memory)
        }
    }

    /// The editor's cues as a deck holds them: pads 1–8 (seconds) and plain memory cues (seconds, sorted).
    nonisolated static func deckCues(_ cues: [CoreCue]) -> (hot: [Double?], memory: [Double]) {
        var hot = [Double?](repeating: nil, count: 8)
        for c in cues where c.kind == "hot" && c.endMs == nil {
            if let s = c.slot, (0..<8).contains(s) { hot[s] = c.startMs / 1000 }
        }
        let memory = cues.filter { $0.kind == "memory" && $0.endMs == nil }.map { $0.startMs / 1000 }.sorted()
        return (hot, memory)
    }
}

extension PerformModel {
    /// Hand the track's grids (as the library has them now) to every deck holding `uid`, for its current load;
    /// the key too when it changed. Nothing reloads: position, play state, loops and cues stay. Returns the decks.
    @discardableResult
    func regrid(uid: String, keyChanged: Bool) -> [Int] {
        guard let engine, let api else { return [] }
        let ds = (0..<PerformModel.maxDecks).filter { trackIDs[$0] == uid && loadingIDs[$0] == nil }
        for d in ds {
            let gen = engine.snapshot().deck(d).loadGen
            Task { [weak self] in
                guard let info = try? await api.performTrack(uid) else { return }
                guard let self, let engine = self.engine, self.trackIDs[d] == uid, engine.snapshot().deck(d).loadGen == gen else { return }
                Self.sendGrids(engine, d, gen: gen, info.grids)
                self.gridCheck[d] = info.gridCheck   // [onebar]
                self.poorStaticFit[d] = info.poorStaticGridFit
                if keyChanged { self.sendTrackInfo(d, id: uid, key: info.key, clearArtworkFirst: false) }
                // [onebar] the show rides the user's grid only (or one it already follows, so an undo reaches it too)
                if GridEditRefresh.gridsAreUsers(info.grids) || LightModel.shared.gridFollow[d]?.following == true {
                    LightModel.shared.followDeckGrid(d, trackID: uid)
                }
            }
        }
        return ds
    }
}

// MARK: lighting show clock (pure helpers, used by LightModel.followDeckGrid)

extension GridEditRefresh {
    /// `shows/<id>.json` (perform/lighting show.rs `sanitize`).
    nonisolated static func showFileName(_ trackID: String) -> String {
        String(trackID.map { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-" || $0 == "_") ? $0 : "_" }) + ".json"
    }

    /// A beat-timebase show's clock: (bpm, beat 0 in ms). nil for ms-timebase shows (they follow track time).
    nonisolated static func showClock(_ data: Data) -> (bpm: Double, offsetMs: Double)? {
        guard let o = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              (o["timebase"] as? String) == "beats", let meta = o["meta"] as? [String: Any],
              let bpm = (meta["bpm"] as? NSNumber)?.doubleValue, bpm > 0 else { return nil }
        return (bpm, (meta["beat_offset_ms"] as? NSNumber)?.doubleValue ?? 0)
    }

    /// The show with its clock moved, everything else byte for byte (a text edit of the two numbers in `meta`, which
    /// serde writes first: a JSON round trip would turn 64-bit seeds into doubles the engine refuses).
    nonisolated static func retimed(_ data: Data, bpm: Double, offsetMs: Double) -> Data? {
        guard var s = String(data: data, encoding: .utf8),
              let m = s.range(of: #""meta"\s*:\s*\{"#, options: .regularExpression) else { return nil }
        let end = s.range(of: #""timebase"\s*:"#, options: .regularExpression, range: m.upperBound..<s.endIndex)?.lowerBound ?? s.endIndex
        var meta = String(s[m.upperBound..<end])
        let num = #"-?[0-9][0-9.eE+-]*"#
        func set(_ key: String, _ v: Double) -> Bool {
            guard let r = meta.range(of: #"(?<!\\)""# + key + #""\s*:\s*"# + num, options: .regularExpression) else { return false }
            meta.replaceSubrange(r, with: "\"\(key)\":\(v)")
            return true
        }
        guard set("bpm", bpm) else { return nil }
        if !set("beat_offset_ms", offsetMs) { meta = "\"beat_offset_ms\":\(offsetMs)," + meta }
        s.replaceSubrange(m.upperBound..<end, with: meta)
        return s.data(using: .utf8)
    }

    /// The downbeat nearest `t` and the grid's tempo there (over up to 8 beats from it).
    nonisolated static func nearestDownbeat(_ beats: [(time: Double, inBar: Int)], to t: Double) -> (time: Double, bpm: Double)? {
        guard let i = beats.indices.filter({ beats[$0].inBar == 1 }).min(by: { abs(beats[$0].time - t) < abs(beats[$1].time - t) }) else { return nil }
        let j = min(i + 8, beats.count - 1)
        let k = j > i ? i : max(0, i - 8)
        let span = abs(beats[j].time - beats[k].time)
        guard j != k, span > 0 else { return nil }
        return (beats[i].time, 60 * Double(abs(j - k)) / span)
    }

    /// Whether the library's grids for a load are the user's own (then a bound show is re-timed onto them).
    nonisolated static func gridsAreUsers(_ grids: JSONValue?) -> Bool {
        guard case .object(let o)? = grids else { return false }
        return ["static", "dynamic"].contains { k in
            if case .object(let g)? = o[k], case .string(let s)? = g["source"] { return s == "user" || s == "user_static" }
            return false
        }
    }
}

// MARK: snapshot demo (Perform param "demo,regrid"; needs SUMMIT_CORE_DB = a scratch copy: it saves a grid edit)

extension GridEditRefresh {
    /// Once deck A has its demo track: edit its grid as the editor would (+2 BPM, +20 ms), show the track's browser
    /// row, and print the deck and the library row before / after (the snapshot is taken after this settles).
    static func snapshotDemo(_ model: PerformModel, core: SummitCore?, showRow: @escaping (String) -> Void) {
        guard PerformModel.isSnapshot, let core else { return }
        Task { @MainActor in
            for _ in 0..<200 where !(model.decks[0].loaded && model.trackIDs[0] != nil) { try? await Task.sleep(for: .milliseconds(25)) }
            for _ in 0..<120 where !model.decks[0].playing { try? await Task.sleep(for: .milliseconds(25)) }
            try? await Task.sleep(for: .milliseconds(300))
            guard let uid = model.trackIDs[0], let e = model.engineForGrid else { print("regrid demo: no track on deck A"); return }
            let t = model.library?.track(id: uid)
            showRow(t?.title ?? "")
            let a = e.snapshot().deck(0)
            let ed = GridEditorModel(uid: uid, core: core)
            ed.load()
            guard let bpm = ed.bpm else { print("regrid demo: no grid"); return }
            ed.setBPM(((bpm + 2) * 100).rounded() / 100)
            ed.nudge(ms: 20)
            try? await Task.sleep(for: .milliseconds(600))
            let b = e.snapshot().deck(0)
            let row = model.library?.track(id: uid)
            print(String(format: "regrid demo: %@ | deck A bpm %.2f → %.2f, beat offset %.4f → %.4f s, gen %llu → %llu, playing %@ → %@, position %.2f → %.2f | library row bpm %@ → %@ | decks re-gridded %@",
                         t?.title ?? uid, a.bpm ?? 0, b.bpm ?? 0, a.beatOffset, b.beatOffset, a.loadGen, b.loadGen,
                         "\(a.isPlaying)", "\(b.isPlaying)", a.position, b.position,
                         t?.bpm.map(String.init) ?? "-", row?.bpm.map(String.init) ?? "-", "\(GridEditRefresh.shared.lastRefresh[uid] ?? [])"))
        }
    }
}
