import AppKit
import PerformEngine
import SummitUI
import SwiftUI

// Grid & cue editor (Auto Cues & Grid Editor agent). Everything is read from and written to Summit's own
// database (`SummitCore`): grids through `grid.set / activate / reset / lock` (a hand edit is a `user` grid and
// locks the track, SCHEMA.md "Manual tempo, grid and key"), keys through `key.*`, cues through `cues.*`.
// Grid maths (shift, set BPM, ×½/×2, set downbeat, tempo markers, tap tempo) is summit_analysis's
// (`grid.edit` / `grid.tap`, perform/analysis/src/core_adapter.rs), so the editor and the analyzer agree.
// Undo / redo: every change records the state before it (grid, locks, key, cues) and undo writes it back.

/// One beat of the active grid.
struct GEBeat: Decodable, Hashable { var t: Double; var b: Int }

/// A tempo marker as the grid maths sees it (seconds).
struct GEMarker: Decodable, Hashable { var t: Double; var bpm: Double; var beatInBar: Int }

/// A phrase / section (`segments`).
struct GESegment: Decodable, Hashable {
    var level: String
    var startMs: Double
    var endMs: Double
    var kind: String?
    var label: String?
    var energy: Double?
    var source: String
}

/// What undo / redo restore.
struct GEState: Equatable {
    /// The grid the decks play ([onebar] `CorePlayedGrid`), which is what the editor shows and edits.
    var grid: CoreBeatgrid?
    /// Which stored grid is the active one: undo puts it back (an imported BPM can be active while `grid` is analysed).
    var activeSource: String?
    var gridLocked: Bool
    var key: String?
    var keySource: String?
    var keyLocked: Bool
    var cues: [CoreCue]
}

/// rgb3band_u8 waveform: low / mid / high byte per bin.
struct GEWave {
    var bps: Double
    var bytes: [UInt8]
    var bins: Int { bytes.count / 3 }
}

@MainActor @Observable
final class GridEditorModel {
    let uid: String
    @ObservationIgnored let core: SummitCore
    private(set) var trackID: Int64 = 0
    private(set) var title = ""
    private(set) var artist = ""
    private(set) var path: String?
    private(set) var duration: Double = 0
    private(set) var state = GEState(grid: nil, activeSource: nil, gridLocked: false, key: nil, keySource: nil, keyLocked: false, cues: [])
    private(set) var analyzedGrid: CoreBeatgrid?
    /// [gridcues] The grid imported from rekordbox (or another app), kept next to the others: "Revert" can go back to it.
    private(set) var importedGrid: CoreBeatgrid?
    /// [onebar] Why the shown grid is the one, and whether it still needs checking.
    private(set) var gridPlayed: CorePlayedGrid?
    /// The BPM the library shows (the active row's; the played grid can be measured a hair apart).
    @ObservationIgnored private var libraryBPM: Double?
    private(set) var analyzedKey: String?
    private(set) var beats: [GEBeat] = []
    private(set) var markers: [GEMarker] = []
    private(set) var segments: [GESegment] = []
    /// [beatlab] Why the analysed grid is what it is (tracker, class, static fit); nil = nothing stored.
    private(set) var gridWhy: BeatGridWhy?
    /// [accents] The track's accent markers (lane under the waveform, legend, signature line).
    let accents = AccentMarkersModel()
    /// [breakdown] Tension per bar and what changes where (lane under the overview).
    let breakdown = BreakdownModel()
    private(set) var detail: GEWave?
    private(set) var overview: GEWave?
    private(set) var busy: String?
    private(set) var error: String?
    private(set) var loaded = false

    // view state
    var playhead: Double = 0
    var viewStart: Double = 0
    /// Seconds across the zoomed waveform (follows `zoomBars` once the grid's tempo is known).
    var span: Double = 8
    /// [gridcues] Bars across the zoomed waveform (1…32, remembered). Opens at 4 bars around the first downbeat.
    var zoomBars: Double = GridEditorModel.savedZoomBars {
        didSet { UserDefaults.standard.set(zoomBars, forKey: GridEditorModel.zoomKey) }
    }
    nonisolated static let zoomKey = "summit.ge.zoomBars"
    static var savedZoomBars: Double {
        let v = UserDefaults.standard.double(forKey: zoomKey)
        return v >= 1 && v <= 32 ? v : 4
    }
    /// [gridcues] Quantize: new and moved cues land on the nearest beat (remembered; rekordbox's Quantize).
    var quantize: Bool = UserDefaults.standard.object(forKey: "summit.ge.quantize") as? Bool ?? true {
        didSet { UserDefaults.standard.set(quantize, forKey: "summit.ge.quantize") }
    }
    /// While dragging the grid: preview offset in seconds.
    var dragShift: Double = 0
    var selectedMarker: Int?
    var selectedCue: Int64?
    var metronome = true

    /// [swperf] A step keeps both sides: undo takes back only what the step changed. Writing the whole old state back
    /// deleted pads and memory cues a deck had saved since (nudge the grid, set a hot cue on the deck, ⌘Z).
    private struct Step { var before: GEState; var after: GEState }
    @ObservationIgnored private var undoStack: [Step] = []
    @ObservationIgnored private var redoStack: [Step] = []
    private(set) var canUndo = false
    private(set) var canRedo = false
    @ObservationIgnored private var taps: [Double] = []
    @ObservationIgnored let audition = GridEditorAudition()

    init(uid: String, core: SummitCore) {
        self.uid = uid
        self.core = core
        GridEditRefresh.shared.start()   // decks, library and lighting follow every saved edit
    }

    // MARK: loading

    func load() {
        guard let t = try? core.track(uid: uid) else { error = GES.noTrack; return }
        trackID = t.id
        title = t.title ?? ""
        artist = t.artist ?? ""
        path = t.path
        duration = Double(t.durationMs ?? 0) / 1000
        if detail == nil {
            detail = core.waveform(trackID: t.id, resolution: "detail").map { GEWave(bps: $0.binsPerSecond, bytes: [UInt8]($0.data)) }
            overview = core.waveform(trackID: t.id, resolution: "overview").map { GEWave(bps: $0.binsPerSecond, bytes: [UInt8]($0.data)) }
        }
        gridPlayed = t.played
        libraryBPM = t.bpm
        analyzedGrid = t.grids.first { $0.source == "analyzed" }
        importedGrid = t.grids.first { $0.source == "imported" }
        analyzedKey = t.keys.first { $0.source == "analyzed" }?.key
        state = GEState(grid: t.played?.grid, activeSource: t.grids.first { $0.isActive }?.source, gridLocked: t.gridLocked, key: t.key, keySource: t.keySource, keyLocked: t.keyLocked,
                        cues: t.cues.sorted(by: GridEditorModel.cueOrder))
        segments = (try? core.call("segments.list", ["id": CoreJSON.int(t.id)], as: [GESegment].self)) ?? []
        sectionsWhy = core.sectionsWhy(uid: uid)   // [fuse]
        gridWhy = core.beatGridWhy(trackID: t.id)   // [beatlab]
        refreshBeats()
        if !loaded {
            loaded = true
            applyZoom(keepCentre: false)
            if let first = beats.first(where: { $0.b == 1 })?.t { playhead = first; viewStart = max(0, first - span * 0.25) }
            // [gridcues] Opening the editor never writes: no analysis, no grid change. A track that's missing its
            // grid, waveform or sections shows "Analyse" (needsAnalysis) and the user decides.
        }
        if busy == nil, accentsWanted { loadMarks() }   // [accents] [breakdown] only when the analysis marks are shown
    }

    /// [gridcues] The analysis marks (sections, accents, vocals, the grid's "why") are shown: only then are the
    /// accents read (their first read analyses the track).
    var accentsWanted = false {
        didSet { if accentsWanted, !oldValue, loaded, busy == nil { loadMarks() } }
    }

    private func loadMarks() {
        accents.load(core: core, trackID: trackID)
        breakdown.load(core: core, trackID: trackID)
    }

    /// Something Summit's analysis would fill in is missing (grid, waveform, sections): the header offers "Analyse".
    var needsAnalysis: Bool { loaded && (state.grid == nil || analyzedGrid == nil || detail == nil || segments.isEmpty) }

    /// [gridcues] Cues as stored now (a deck may have saved its pads meanwhile): taken without an undo step, so an
    /// edit made here never writes an older copy over the deck's.
    func refreshCues() {
        guard loaded, trackID != 0, let t = try? core.track(uid: uid) else { return }
        let cues = t.cues.sorted(by: GridEditorModel.cueOrder)
        if cues != state.cues { state.cues = cues }
    }

    static func cueOrder(_ a: CoreCue, _ b: CoreCue) -> Bool {
        if a.startMs != b.startMs { return a.startMs < b.startMs }
        return (a.slot ?? -1) < (b.slot ?? -1)
    }

    private struct EditReply: Decodable { var grid: CoreBeatgrid; var beats: [GEBeat]; var markers: [GEMarker] }

    /// The grid maths in Rust: `op` applied to `grid` (nil op = just the beats).
    private func edit(_ grid: CoreBeatgrid, _ op: String, _ extra: [String: CoreJSON] = [:]) -> EditReply? {
        struct P: Encodable { var grid: CoreBeatgrid; var op: String; var durationS: Double; var extra: [String: CoreJSON]
            enum K: String, CodingKey { case grid, op, durationS }
            func encode(to e: Encoder) throws {
                var c = e.container(keyedBy: K.self)
                try c.encode(grid, forKey: .grid); try c.encode(op, forKey: .op); try c.encode(durationS, forKey: .durationS)
                try extra.encode(to: e)
            }
        }
        do {
            return try core.call("grid.edit", P(grid: grid, op: op, durationS: max(duration, 1), extra: extra), as: EditReply.self)
        } catch {
            self.error = "\(error)"
            return nil
        }
    }

    private func refreshBeats() {
        guard let g = state.grid, let r = edit(g, "none") else { beats = []; markers = []; return }
        beats = r.beats
        markers = r.markers
    }

    // MARK: derived

    var bpm: Double? { state.grid?.bpm }
    var gridIsUser: Bool { state.grid?.source == "user" }
    var sections: [GESegment] { segments.filter { $0.level == "section" } }
    /// [fuse] The track's fusion report (did the structure model listen, or why not yet), for the sections' tooltips.
    var sectionsWhy: SectionWhyReport?
    var autoCues: [CoreCue] { state.cues.filter { $0.source == "analyzed" } }
    var userCues: [CoreCue] { state.cues.filter { $0.source != "analyzed" } }

    /// Why an auto cue is where it is, when the analysis said more than its name (Drop 1: the scorer's reasons and
    /// the runner-up bar, stored on the section label by the "structure" analyzer).
    func autoWhy(_ c: CoreCue) -> String? {
        guard c.source == "analyzed", c.kind == "hot", c.slot == 3 else { return nil }
        for s in sections {
            guard let l = s.label, let r = l.range(of: "Drop 1 at bar ") else { continue }
            return String(l[r.lowerBound...])
        }
        return nil
    }

    func bpmAt(_ t: Double) -> Double? {
        if let m = markers.last(where: { $0.t <= t }) { return m.bpm }
        return markers.first?.bpm ?? bpm
    }

    /// Bar number (1-based) of the downbeat at or before `t`.
    func barNumber(_ t: Double) -> Int? {
        let downs = beats.filter { $0.b == 1 }
        guard let i = downs.lastIndex(where: { $0.t <= t + 0.002 }) else { return nil }
        return i + 1
    }

    func nearestBeat(_ t: Double) -> GEBeat? { beats.min { abs($0.t - t) < abs($1.t - t) } }

    // MARK: undo

    /// Record the current state, write `next` and reload what the database says.
    private func commit(_ next: GEState, label: String? = nil) {
        let before = state
        guard next != before else { return }
        write(next, from: before)
        undoStack.append(Step(before: before, after: next))
        if undoStack.count > 200 { undoStack.removeFirst() }
        redoStack.removeAll()
        syncUndo()
        reloadAfterWrite()
    }

    func undo() {
        guard let step = undoStack.popLast() else { return }
        redoStack.append(step)
        let now = cueBase
        write(Self.moved(now, from: step.after, to: step.before), from: now)
        syncUndo()
        reloadAfterWrite()
    }

    func redo() {
        guard let step = redoStack.popLast() else { return }
        undoStack.append(step)
        let now = cueBase
        write(Self.moved(now, from: step.before, to: step.after), from: now)
        syncUndo()
        reloadAfterWrite()
    }

    /// Record a change made by an API call (accept / clear / regenerate): undo writes `before` back.
    private func recorded(_ before: GEState) {
        undoStack.append(Step(before: before, after: state))
        redoStack.removeAll()
        syncUndo()
    }

    /// `now` with the change `a` → `b` applied: fields the step left alone, and cues it didn't touch, stay as they are.
    /// A pad set since the step keeps its newer cue.
    static func moved(_ now: GEState, from a: GEState, to b: GEState) -> GEState {
        var s = now
        if a.grid != b.grid || a.activeSource != b.activeSource || a.gridLocked != b.gridLocked { s.grid = b.grid; s.activeSource = b.activeSource; s.gridLocked = b.gridLocked }
        if a.key != b.key || a.keySource != b.keySource || a.keyLocked != b.keyLocked { s.key = b.key; s.keySource = b.keySource; s.keyLocked = b.keyLocked }
        if a.cues != b.cues {
            func same(_ x: CoreCue, _ y: CoreCue) -> Bool { x.kind == y.kind && x.slot == y.slot && abs(x.startMs - y.startMs) < 0.5 && x.endMs == y.endMs }
            let gone = a.cues.filter { !b.cues.contains($0) }, back = b.cues.filter { !a.cues.contains($0) }
            s.cues.removeAll { c in gone.contains { same($0, c) } }
            for c in back where !s.cues.contains(where: { same($0, c) || (c.kind == "hot" && $0.kind == "hot" && $0.slot == c.slot) || (c.kind == "load" && $0.kind == "load") }) { s.cues.append(c) }
            s.cues.sort(by: cueOrder)
        }
        return s
    }

    private func syncUndo() {
        canUndo = !undoStack.isEmpty
        canRedo = !redoStack.isEmpty
    }

    private func reloadAfterWrite() {
        load()
        audition.updateBeats(beats, metronome: metronome)
        postEdited()
    }

    /// Tell decks, the library and lighting (GridEditRefresh) what the track's grid and key are now.
    private func postEdited() {
        var info: [String: Any] = ["uid": uid]
        if let b = libraryBPM ?? state.grid?.bpm { info["bpm"] = b }
        if let k = state.key { info["key"] = k }
        info["cues"] = state.cues   // [gridcues] decks holding the track take the editor's pads and memory cues
        NotificationCenter.default.post(name: .summitGridEdited, object: nil, userInfo: info)
    }

    private func write(_ s: GEState, from old: GEState) {
        do {
            let id = trackID
            if s.grid != old.grid || s.activeSource != old.activeSource || s.gridLocked != old.gridLocked, let g = s.grid {
                if g.source == "user" {
                    try core.setGrid(trackID: id, g)
                    if !s.gridLocked { try core.lockGrid(trackID: id, false) }
                } else {
                    try core.lockGrid(trackID: id, false)
                    try core.activateGrid(trackID: id, source: s.activeSource ?? g.source)
                    if s.gridLocked { try core.lockGrid(trackID: id, true) }
                }
            }
            if s.key != old.key || s.keySource != old.keySource || s.keyLocked != old.keyLocked {
                if s.keySource == "user", let k = s.key {
                    try core.setKey(trackID: id, k)
                    if !s.keyLocked { try core.lockKey(trackID: id, false) }
                } else if let src = s.keySource {
                    try core.lockKey(trackID: id, false)
                    _ = try core.call("key.activate", ["id": CoreJSON.int(id), "source": CoreJSON.string(src)], as: CoreJSON.self)
                    if s.keyLocked { try core.lockKey(trackID: id, true) }
                } else {
                    // back to "no key": the user's key goes
                    try core.resetKey(trackID: id, discardUser: true)
                }
            }
            if s.cues != old.cues {
                try core.setCues(trackID: id, s.cues)
            }
            error = nil
        } catch {
            self.error = "\(error)"
        }
    }

    // MARK: grid edits

    private func gridOp(_ op: String, _ extra: [String: CoreJSON] = [:]) {
        guard let g = state.grid, let r = edit(g, op, extra) else { return }
        var s = state
        s.grid = r.grid
        s.activeSource = "user"
        s.gridLocked = true
        commit(s)
    }

    func nudge(ms: Double) { gridOp("shift", ["seconds": .double(ms / 1000)]) }
    static func isDrag(_ dx: CGFloat) -> Bool { abs(dx) >= 3 }
    func commitDrag() {
        let d = dragShift
        dragShift = 0
        if abs(d) > 0.0005 { gridOp("shift", ["seconds": .double(d)]) }
    }
    func setBPM(_ v: Double) {
        guard v > 20, v < 400 else { return }
        if let b = bpm, markers.count <= 1, abs(b - v) < 0.005 { return }   // [gridcues] same tempo: nothing to change
        gridOp("set_bpm", ["bpm": .double(v), "anchor_s": .double(playhead)])
    }
    func halve() { gridOp("halve") }
    func double() { gridOp("double") }
    func setDownbeatHere() { gridOp("set_downbeat", ["at_s": .double(playhead)]) }
    /// "Tempo marker": a marker at the beat nearest the playhead, waiting for its tempo (a marker that keeps the
    /// same tempo changes nothing, so it's only stored once its BPM is entered).
    var pendingMarker: Double?
    func addMarkerHere() {
        pendingMarker = nearestBeat(playhead)?.t ?? playhead
        selectedMarker = nil
    }
    func addMarker(at t: Double, bpm: Double) {
        pendingMarker = nil
        gridOp("add_marker", ["at_s": .double(t), "bpm": .double(bpm)])
        selectedMarker = markers.firstIndex { abs($0.t - t) < 0.01 }
    }
    func moveMarker(_ i: Int, to t: Double) { gridOp("move_marker", ["index": .int(Int64(i)), "at_s": .double(t)]) }
    func setMarkerBPM(_ i: Int, _ v: Double) { gridOp("set_marker_bpm", ["index": .int(Int64(i)), "bpm": .double(v)]) }
    func removeMarker(_ i: Int) {
        gridOp("remove_marker", ["index": .int(Int64(i))])
        selectedMarker = nil
    }
    func makeConstant() { gridOp("make_constant") }

    func setGridLocked(_ on: Bool) {
        var s = state
        s.gridLocked = on
        if on, var g = s.grid, g.source != "user" { g.source = "user"; s.grid = g; s.activeSource = "user" }
        commit(s)
    }

    /// Back to Summit's analysis (the hand-made grid stays stored: undo brings it back).
    func resetGrid() {
        guard let a = analyzedGrid else { return }
        var s = state
        s.grid = a
        s.activeSource = a.source
        s.gridLocked = false
        commit(s)
    }

    /// [gridcues] Back to the imported (rekordbox) grid; undo brings the current one back.
    func revertToImported() {
        guard let g = importedGrid else { return }
        var s = state
        s.grid = g
        s.activeSource = g.source
        s.gridLocked = false
        commit(s)
    }

    /// Tap tempo: after 4 taps within 2 s of each other, the BPM follows the taps.
    func tap() {
        let now = CACurrentMediaTime()
        if let last = taps.last, now - last > 2 { taps.removeAll() }
        taps.append(now)
        if taps.count > 16 { taps.removeFirst() }
        tapCount = taps.count
        guard taps.count >= 4 else { return }
        let base = taps[0]
        if let v = try? core.call("grid.tap", ["taps": CoreJSON.array(taps.map { .double($0 - base) })], as: Double?.self) {
            tapBPM = v
        }
    }
    private(set) var tapCount = 0
    private(set) var tapBPM: Double?
    func applyTap() {
        if let v = tapBPM { setBPM((v * 100).rounded() / 100) }
        taps.removeAll(); tapCount = 0; tapBPM = nil
    }

    // MARK: key

    func setKey(_ k: String) {
        var s = state
        s.key = k
        s.keySource = "user"
        s.keyLocked = true
        commit(s)
    }
    func setKeyLocked(_ on: Bool) {
        var s = state
        s.keyLocked = on
        if on, s.keySource != "user" { s.keySource = "user" }
        commit(s)
    }
    func resetKey() {
        var s = state
        s.key = analyzedKey ?? s.key
        s.keySource = "analyzed"
        s.keyLocked = false
        commit(s)
    }

    // MARK: cues

    private func snapped(_ t: Double) -> Double { quantize ? (nearestBeat(t)?.t ?? t) : t }

    /// Cue edits start from what's stored now (see refreshCues).
    private var cueBase: GEState { refreshCues(); return state }

    func addMemoryCue(at t: Double? = nil) {
        var s = cueBase
        let ms = snapped(t ?? playhead) * 1000
        guard !s.cues.contains(where: { $0.kind == "memory" && $0.endMs == nil && abs($0.startMs - ms) < 20 }) else { return }
        s.cues.append(CoreCue(kind: "memory", startMs: ms, name: nil, color: nil))
        s.cues.sort(by: GridEditorModel.cueOrder)
        commit(s)
    }

    func setLoadCue(at t: Double? = nil) {
        var s = cueBase
        s.cues.removeAll { $0.kind == "load" }
        s.cues.append(CoreCue(kind: "load", startMs: snapped(t ?? playhead) * 1000))
        s.cues.sort(by: GridEditorModel.cueOrder)
        commit(s)
    }

    /// Hot cue `slot` (0…7, pad 1…8 = rekordbox A…H) at `t` (default: the playhead). Replaces what the pad held;
    /// a pad's name and colour stay when it is only moved.
    func setHotCue(_ slot: Int, at t: Double? = nil) {
        guard (0..<8).contains(slot) else { return }
        var s = cueBase
        let old = s.cues.first { $0.kind == "hot" && $0.slot == slot }
        s.cues.removeAll { $0.kind == "hot" && $0.slot == slot }
        var c = CoreCue(kind: "hot", slot: slot, startMs: snapped(t ?? playhead) * 1000, color: old?.color ?? GridEditorModel.slotColor(slot))
        if old?.source != "analyzed" { c.name = old?.name }
        s.cues.append(c)
        s.cues.sort(by: GridEditorModel.cueOrder)
        commit(s)
    }

    /// The hot cue on pad `slot`, if set.
    func hotCue(_ slot: Int) -> CoreCue? { state.cues.first { $0.kind == "hot" && $0.slot == slot } }

    /// A pad press (click, key 1–8): an empty pad saves the playhead, a set pad jumps there (rekordbox).
    func padPressed(_ slot: Int) {
        if let c = hotCue(slot) { jump(to: c) } else { setHotCue(slot) }
    }

    /// Jump to a cue: playhead there (audition follows), the view brought to it.
    func jump(to c: CoreCue) {
        let t = c.startMs / 1000
        seek(t)
        if t < viewStart || t > viewStart + span * 0.9 { viewStart = max(0, t - span * 0.25) }
    }

    func recolorCue(_ c: CoreCue, _ hex: String) {
        var s = cueBase
        guard let i = s.cues.firstIndex(where: { $0.kind == c.kind && $0.slot == c.slot && abs($0.startMs - c.startMs) < 0.5 }) else { return }
        s.cues[i].color = hex
        s.cues[i].source = "user"   // [swperf] like a rename: placing the auto cues again threw the colour away
        commit(s)
    }

    /// The cue drawn at time `t` within `tolerance` seconds (hot cues first), for clicks and the context menu.
    func cue(near t: Double, tolerance: Double) -> CoreCue? {
        let near = state.cues.filter { abs($0.startMs / 1000 - t) <= tolerance }
        return near.first { $0.kind == "hot" } ?? near.min { abs($0.startMs / 1000 - t) < abs($1.startMs / 1000 - t) }
    }

    /// Memory cues, memory loops and the load cue (the list under the pads).
    var listCues: [CoreCue] { state.cues.filter { $0.kind != "hot" } }

    func deleteCue(_ c: CoreCue) {
        var s = cueBase
        s.cues.removeAll { $0.kind == c.kind && $0.slot == c.slot && abs($0.startMs - c.startMs) < 0.5 && $0.endMs == c.endMs }
        commit(s)
    }

    func renameCue(_ c: CoreCue, _ name: String) {
        var s = cueBase
        guard let i = s.cues.firstIndex(where: { $0.kind == c.kind && $0.slot == c.slot && abs($0.startMs - c.startMs) < 0.5 }) else { return }
        let n = name.trimmingCharacters(in: .whitespaces)
        s.cues[i].name = n.isEmpty ? nil : n
        s.cues[i].source = "user"
        commit(s)
    }

    /// Move a cue to `t` (snapped to the nearest beat): a moved auto cue becomes the user's.
    func moveCue(_ c: CoreCue, to t: Double) {
        var s = cueBase
        guard let i = s.cues.firstIndex(of: c) else { return }
        let st = snapped(t)
        let len = s.cues[i].endMs.map { $0 - s.cues[i].startMs }
        s.cues[i].startMs = st * 1000
        if let len { s.cues[i].endMs = st * 1000 + len }
        s.cues[i].source = "user"
        s.cues.sort(by: GridEditorModel.cueOrder)
        commit(s)
    }

    func acceptCue(_ c: CoreCue) {
        var s = cueBase
        guard let i = s.cues.firstIndex(of: c) else { return }
        s.cues[i].source = "user"
        commit(s)
    }

    func acceptAllAuto() {
        var s = cueBase
        for i in s.cues.indices where s.cues[i].source == "analyzed" { s.cues[i].source = "user" }
        commit(s)
    }

    func clearAuto() {
        var s = cueBase
        s.cues.removeAll { $0.source == "analyzed" }
        commit(s)
    }

    /// Place auto cues again (sections + cues, on the current grid). The user's cues are never touched.
    func regenerate() { runAnalysis(kinds: ["structure"], label: GES.placing) }

    /// Analyse what's missing (grid, waveform, sections + auto cues), e.g. a track that was just added.
    func analyse() {
        var kinds = ["structure"]
        if state.grid == nil || analyzedGrid == nil { kinds.insert("beatgrid", at: 0) }
        if detail == nil { kinds.append("waveform") }
        if state.key == nil || analyzedKey == nil { kinds.append("key") }
        runAnalysis(kinds: kinds, label: GES.analysing)
    }

    private func runAnalysis(kinds: [String], label: String) {
        guard busy == nil else { return }
        busy = label
        let before = state
        let core = core
        let id = trackID
        Task.detached {
            let r = Result { try core.call("analysis.run_now", ["id": CoreJSON.int(id), "kinds": CoreJSON.array(kinds.map { .string($0) })], as: CoreJSON.self) }
            await MainActor.run {
                self.busy = nil
                if case .failure(let e) = r { self.error = "\(e)" }
                self.detail = nil
                self.load()
                if self.state != before { self.recorded(before) }
                PerformModel.shared.analysisChanged(core: core)   // [swperf] decks holding the track show the new sections
                if self.state.grid != before.grid || self.state.key != before.key { self.postEdited() }
                self.audition.updateBeats(self.beats, metronome: self.metronome)
            }
        }
    }

    nonisolated static func slotColor(_ slot: Int) -> String {
        ["#28E214", "#A48BFF", "#FFD200", "#E62828", "#FF8C00", "#305AFF", "#E62828", "#10B1B0"][max(0, min(slot, 7))]
    }

    // MARK: audition

    func togglePlay() {
        if audition.playing {
            playhead = audition.position
            audition.stop()
        } else if let path {
            audition.play(path: path, from: playhead, beats: beats, metronome: metronome)
            if GridEditorAudition.blocked { error = GES.decksPlaying } else if error == GES.decksPlaying { error = nil }
        }
    }

    func setMetronome(_ on: Bool) {
        metronome = on
        audition.updateBeats(beats, metronome: on)
    }

    func seek(_ t: Double) {
        playhead = min(max(0, t), max(duration, 0))
        if audition.playing, let path { audition.play(path: path, from: playhead, beats: beats, metronome: metronome) }
    }

    /// Keep the playhead in view while playing.
    func tick() {
        guard audition.playing else { return }
        playhead = audition.position
        if duration > 0, playhead >= duration { audition.stop(); playhead = duration; return }   // [swperf] it ran on past the end for ever
        if playhead > viewStart + span * 0.8 || playhead < viewStart { viewStart = max(0, playhead - span * 0.25) }
    }

    /// Seconds per bar at the playhead (2 s when there's no grid yet).
    var secondsPerBar: Double {
        guard let b = bpmAt(playhead) ?? bpm, b > 0 else { return 2 }
        return 60 / b * Double(state.grid?.beatsPerBar ?? 4)
    }

    /// Zoom in (factor < 1) or out by powers of two in bars: 1, 2, 4, 8, 16, 32 bars across.
    func zoom(_ factor: Double) {
        zoomBars = min(max((zoomBars * (factor < 1 ? 0.5 : 2)).rounded(), 1), 32)
        applyZoom(keepCentre: true)
    }

    func applyZoom(keepCentre: Bool) {
        let c = keepCentre ? viewStart + span / 2 : playhead
        span = min(max(zoomBars * secondsPerBar, 1), 120)
        viewStart = max(0, c - span / (keepCentre ? 2 : 4))
    }

    /// Arrow keys: the playhead one beat (or one bar) back / forward, on the grid.
    func step(_ dir: Int, bar: Bool) {
        let tol = 0.002
        let list = bar ? beats.filter { $0.b == 1 } : beats
        let t: Double?
        if dir > 0 { t = list.first { $0.t > playhead + tol }?.t } else { t = list.last { $0.t < playhead - tol }?.t }
        guard let t else { return }
        seek(t)
        if t < viewStart || t > viewStart + span * 0.9 { viewStart = max(0, t - span * 0.25) }
    }

    /// "Bar 12 · beat 3" at the playhead.
    func barBeat(_ t: Double) -> (bar: Int, beat: Int)? {
        guard let i = beats.lastIndex(where: { $0.t <= t + 0.002 }), let bar = barNumber(t) else { return nil }
        return (bar, beats[i].b)
    }

    func close() { audition.stop() }
}

extension Notification.Name {
    /// A grid / key / cue edit was saved for `userInfo["uid"]` (+ "bpm" Double, "key" String as saved): decks,
    /// the library and lighting follow it (GridEditRefresh).
    static let summitGridEdited = Notification.Name("summit.gridEdited")
    /// [gridcues] A deck saved `userInfo["uid"]`'s pads / memory cues: an open editor re-reads them.
    static let summitDeckCuesSaved = Notification.Name("summit.deckCuesSaved")
}
