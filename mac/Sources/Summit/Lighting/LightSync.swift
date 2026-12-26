import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

// [dropsync] The sync check (perform/DROPSYNC.md): is a show's drop on the music's drop?
// - `LightSyncModel`: per show, the engine's `dropsync.check` against what the library knows (stored drop
//   sections, drop cues / the user's hot cue D, the active deck grid: core `lighting.sync_refs`).
// - The timeline's Sync lane: the track's waveform with the show's drops, the analysis' drops and the drop cues.
// - The header badge: in sync, or "Drop 1 is 4.0 beats after hot cue D" with one-click Realign (the show is
//   generated again with its own variation, its drops anchored on the reference; Undo brings the old one back).
// - Shows panel: how many shows are off, and Realign shows for all of them.
// - `LightSyncBridge`: before any generation, the deck grid and the anchors go to the generator's sidecar.

/// `perform_lighting::dropsync::SyncReport`.
struct LightSyncReport: Decodable, Sendable, Equatable {
    struct Anchor: Codable, Sendable, Equatable { var ms: Double; var from: String }
    struct Applied: Decodable, Sendable, Equatable { var ms: Double; var from: String; var moved_beats: Double; var used: Bool }
    struct Drop: Decodable, Sendable, Equatable {
        var label: String
        var beat: Double
        var ms: Double
        var analysis_ms: Double?
        var analysis_off_ms: Double?
        var analysis_off_beats: Double?
        var cue_ms: Double?
        var cue_name: String?
        var cue_slot: Int?
        var cue_off_ms: Double?
        var cue_off_beats: Double?
    }
    struct GridRef: Decodable, Sendable, Equatable { var source: String; var bpm: Double; var first_beat_ms: Double; var dynamic: Bool; var unsure: Bool? }
    struct Grid: Decodable, Sendable, Equatable {
        var show_bpm: Double
        var show_beat0_ms: Double
        var grid: GridRef
        var phase_beats: Double
        var bar_beats: Int
        var drift_beats: Double
        var changed: Bool?
        /// [onebar] The show counts a confirmed grid's beats, the analysis' drops lie between them.
        var show_right: Bool?
    }
    var track_id: String
    var status: String
    var worst_beats: Double
    var worst_ms: Double
    var drops: [Drop]
    var grid: Grid?
    var anchors: [Applied]
    var analysis_version: Int?
    var generator: String
    var edited: Bool
    var to_analysis: [Anchor]
    var to_cues: [Anchor]
    // [buildfix] section starts the generator moved onto the beat the level steps at; a show from before that pass
    struct Settled: Decodable, Sendable, Equatable { var ms: Double; var from_ms: Double; var moved_beats: Double; var kind: String; var before: String }
    var settled: [Settled]?
    var old_analysis: Bool?

    /// A drop is off its reference (the analysis, or a drop cue).
    var isOff: Bool { status == "drop_off" || status == "cue_off" }
    /// [buildfix] Made before section starts were settled on the audio: a build may run into the next section.
    var isOld: Bool { status == "old" }
    var needsRealign: Bool { isOff || isOld }
    /// The anchors Realign uses: the analysis when the show is off it, else the drop cues.
    var realignAnchors: [Anchor] { status == "drop_off" ? to_analysis : status == "cue_off" ? to_cues : [] }
    /// The drop that is off the most.
    var worstDrop: Drop? {
        let off: (Drop) -> Double = { abs((status == "drop_off" ? $0.analysis_off_beats : $0.cue_off_beats) ?? 0) }
        return drops.max { off($0) < off($1) }
    }
}

/// What the library knows about a track's drops (`lighting.sync_refs`), for the lane.
struct LightSyncRef: Sendable, Equatable {
    struct Cue: Sendable, Equatable { var ms: Double; var name: String; var slot: Int?; var user: Bool }
    var analysisDrops: [Double] = []
    var cues: [Cue] = []
    var json: LightJSON = .null

    init(_ j: LightJSON) {
        json = j
        if case .array(let a)? = j["analysis_drops"] { analysisDrops = a.compactMap { if case .number(let n) = $0 { n } else { nil } } }
        if case .array(let a)? = j["cues"] {
            cues = a.compactMap { c in
                guard case .number(let ms)? = c["ms"] else { return nil }
                var name = ""
                if case .string(let s)? = c["name"] { name = s }
                var slot: Int?
                if case .number(let n)? = c["slot"] { slot = Int(n) }
                var user = false
                if case .string(let s)? = c["source"] { user = s == "user" }
                return Cue(ms: ms, name: name, slot: slot, user: user)
            }
        }
    }
}

/// Overview waveform bytes (3 bands per bin), as the grid editor draws them.
struct LightSyncWave: Sendable, Equatable {
    var bps: Double
    var bytes: [UInt8]
    var bins: Int { bytes.count / 3 }
}

@MainActor @Observable
final class LightSyncModel {
    static let shared = LightSyncModel()

    private(set) var reports: [String: LightSyncReport] = [:]
    private(set) var refs: [String: LightSyncRef] = [:]
    private(set) var waves: [String: LightSyncWave] = [:]
    /// The whole-library scan ran at least once (the Shows panel line appears then).
    private(set) var scanned = false
    private(set) var scanning = false
    /// Anchors for the next generation of a track (set by Realign, consumed by the bridge).
    @ObservationIgnored private var pending: [String: [LightSyncReport.Anchor]] = [:]
    @ObservationIgnored private var scanKey = ""

    private var core: SummitCore? { LightModel.shared.syncCore }

    /// Shows with a drop off the music, worst first.
    var affected: [LightSyncReport] { reports.values.filter(\.needsRealign).sorted { abs($0.worst_beats) > abs($1.worst_beats) } }   // [buildfix] + old shows

    // MARK: checking

    /// The engine to ask (`dropsync.*` works with lighting off): Perform's, else the generation worker.
    private func withLighting<T: Sendable>(_ f: @escaping @Sendable (Lighting) -> T) async -> T? {
        let m = LightModel.shared
        if let e = PerformModel.shared.engine {
            let l = e.lighting
            return await Task.detached(priority: .utility) { f(l) }.value
        }
        guard let w = try? m.acquireWorker() else { return nil }
        let l = w.lighting
        let r = await Task.detached(priority: .utility) { f(l) }.value
        m.releaseWorker()
        return r
    }

    /// Check these tracks' saved shows now (generated shows only; others have no drops to check).
    func check(_ ids: [String]) async {
        guard let core, !ids.isEmpty else { return }
        let got: [String: LightJSON] = await Task.detached(priority: .utility) { LightSyncBridge.refs(ids, core: core) }.value
        let refsJSON = LightJSON.object(got)
        let out: [LightSyncReport] = await withLighting { l in
            (try? l.call("dropsync.check_many", ["refs": refsJSON], as: [LightSyncReport].self)) ?? []
        } ?? []
        for id in ids {
            reports[id] = nil
            if let r = got[id] { refs[id] = LightSyncRef(r) }
        }
        for r in out where !r.drops.isEmpty || r.grid != nil { reports[r.track_id] = r }
        if ProcessInfo.processInfo.environment["SUMMIT_SYNC_DEBUG"] != nil {   // snapshot QA
            print("dropsync check: \(ids.count) ids, \(out.count) reports, off \(affected.map { "\($0.track_id) \($0.status) \(String(format: "%+.2f", $0.worst_beats))" })")
        }
    }

    /// Check every generated show (cheap: a file read each). Runs once per change of the show list.
    func scanAll() {
        let m = LightModel.shared
        let ids = m.shows.compactMap { id, st -> String? in if case .generated = st { id } else { nil } }.sorted()
        let key = "\(m.showsRevision)#\(ids.count)"
        guard m.showsLoaded, key != scanKey, !scanning, core != nil else { return }
        scanKey = key
        scanning = true
        Task {
            await check(ids)
            let gone = Set(reports.keys).subtracting(ids)
            for id in gone { reports[id] = nil }
            scanning = false
            scanned = true
        }
    }

    /// [onebar] Many grids changed at once: check every show again.
    func rescan() {
        scanKey = ""
        scanAll()
    }

    /// The overview waveform for the lane (read once per track).
    func loadWave(_ id: String) async {
        guard waves[id] == nil, let core else { return }
        let w: LightSyncWave? = await Task.detached(priority: .utility) {
            guard let t = try? core.track(uid: id), let o = core.waveform(trackID: t.id, resolution: "overview") else { return nil }
            return LightSyncWave(bps: o.binsPerSecond, bytes: [UInt8](o.data))
        }.value
        if let w { waves[id] = w }
    }

    // MARK: realign

    enum Target { case auto, analysis, cues }

    /// Generate these shows again with their own variation and settings, their drops anchored on the
    /// reference. Undo (toast, ⌘Z) restores the shows they replace.
    func realign(_ ids: [String], to target: Target = .auto) {
        var todo: [String] = []
        for id in ids {
            guard let r = reports[id] else { continue }
            let a: [LightSyncReport.Anchor] = switch target {
            case .auto: r.realignAnchors
            case .analysis: r.to_analysis
            case .cues: r.to_cues
            }
            guard !a.isEmpty || r.isOld else { continue }   // [buildfix] an old show is generated again as it is: the generator settles its section starts
            pending[id] = a
            todo.append(id)
        }
        guard !todo.isEmpty else { return }
        realigning.formUnion(todo)
        LightModel.shared.generate(todo)
    }

    /// Shows generated by Realign, until their result is checked.
    @ObservationIgnored private var realigning: Set<String> = []

    /// Of the shows just made by Realign, those whose drop is still off: a drop is moved 8 beats at most
    /// (dropsync.rs ANCHOR_REACH_BEATS), the check looks 16 beats around.
    func stillOff(_ ids: [String]) async -> [String] {
        let mine = realigning.intersection(ids)
        realigning.subtract(ids)
        guard !mine.isEmpty else { return [] }
        await check(Array(mine))
        return mine.filter { reports[$0]?.isOff == true }
    }

    static func tooFar(_ n: Int) -> String {
        n == 1 ? L("lsync.far1", en: "1 show's drop is still off: Realign moves a drop 8 beats at most. Move its drop cue, or place the build by hand.")
               : L("lsync.farN", en: "{n} shows still have a drop off: Realign moves a drop 8 beats at most. Move their drop cues, or place the builds by hand.", ["n": n])
    }

    /// The anchors the next generation of `id` uses: Realign's, else the reference the show was last
    /// anchored on (its current values, so a moved cue or a re-analysis carries through), else none.
    func takeAnchors(_ id: String) -> [LightSyncReport.Anchor] {
        if let p = pending.removeValue(forKey: id) { return p }
        guard let r = reports[id], let from = r.anchors.first(where: \.used)?.from else { return [] }
        return from == "analysis" ? r.to_analysis : r.to_cues
    }
}

extension LightModel {
    /// The library core (lighting ids are library uids).
    var syncCore: SummitCore? { app?.core.core }
}

enum LightSyncBridge {
    /// `lighting.sync_refs` for these uids: `{uid: {grid, analysis_drops, cues}}`.
    nonisolated static func refs(_ ids: [String], core: SummitCore) -> [String: LightJSON] {
        let list = ids.map { "\"" + $0.replacingOccurrences(of: "\\", with: "").replacingOccurrences(of: "\"", with: "") + "\"" }.joined(separator: ",")
        guard let d = try? core.callRaw("lighting.sync_refs", "{\"uids\":[\(list)]}"), let j = try? JSONDecoder().decode(LightJSON.self, from: d) else { return [:] }
        if case .object(let o) = j["ok"] ?? j { return o }
        return [:]
    }

    /// Before generating: the track's deck grid (recorded in the show) and the drops to anchor on go to the
    /// generator's sidecar. No anchors = the section analysis decides alone.
    nonisolated static func sync(id: String, core: SummitCore?, lighting: Lighting, anchors: [LightSyncReport.Anchor]) {
        var hints: [String: LightJSON] = ["track_id": .string(id)]
        if let core, let g = refs([id], core: core)[id]?["grid"], case .object = g { hints["grid"] = g }
        hints["drops"] = .array(anchors.map { .object(["ms": .number($0.ms), "from": .string($0.from)]) })
        _ = try? lighting.call("dropsync.put", .object(hints))
    }
}

// MARK: - wording

enum LightSyncWords {
    /// [onebar] What to do about a grid that differs, in plain words; nil = nothing differs enough to matter.
    @MainActor static func gridAdvice(_ r: LightSyncReport) -> String? {
        guard let g = r.grid else { return nil }
        if g.show_right == true {
            return L("lsync.g.right", en: "Leave this show as it is. It is on the beats your deck counts; the analysis' drop marks lie between those beats.")
        }
        guard r.status == "grid" else { return nil }
        if g.grid.unsure == true {
            return L("lsync.g.first", en: "Leave the show for now. Summit isn't sure of this track's beats: answer it in File › Beat 1 Checks first.")
        }
        return L("lsync.g.listen", en: "Play a drop with the lights on. If they hit with the music, leave the show. If they are early or late, generate it again and it follows the deck's beats.")
    }

    @MainActor static func time(_ ms: Double) -> String {
        let s = ms / 1000
        return String(format: "%d:%05.2f", Int(s) / 60, s - Double(Int(s) / 60 * 60))
    }

    @MainActor static func beats(_ b: Double) -> String {
        let a = abs(b)
        let n = abs(a - a.rounded()) < 0.06 ? String(format: "%.0f", a) : String(format: "%.1f", a)
        return a.rounded() == 1 && abs(a - 1) < 0.06 ? L("lsync.beat1", en: "1 beat") : L("lsync.beatN", en: "{n} beats", ["n": n])
    }

    @MainActor static func cueName(_ d: LightSyncReport.Drop) -> String {
        if let s = d.cue_slot, (0..<8).contains(s) {
            return L("lsync.hot", en: "hot cue {l}", ["l": String(UnicodeScalar(UInt8(65 + s)))])
        }
        return L("lsync.cue", en: "the drop cue")
    }

    /// "Drop 1 is 4 beats (1.80 s) after hot cue D".
    @MainActor static func headline(_ r: LightSyncReport) -> String {
        if r.isOld { return L("lsync.old", en: "Build timing not checked against the audio") }   // [buildfix]
        guard r.isOff, let d = r.worstDrop else {
            return L("lsync.ok", en: "Drops on the music")
        }
        let onAnalysis = r.status == "drop_off"
        let b = (onAnalysis ? d.analysis_off_beats : d.cue_off_beats) ?? 0
        let ms = (onAnalysis ? d.analysis_off_ms : d.cue_off_ms) ?? 0
        let what = onAnalysis ? L("lsync.theAnalysis", en: "the analysis") : cueName(d)
        let p: [String: CustomStringConvertible] = ["d": d.label, "b": beats(b), "s": String(format: "%.2f", abs(ms) / 1000), "w": what]
        return b > 0
            ? L("lsync.late", en: "{d}: {b} ({s} s) after {w}", p)
            : L("lsync.early", en: "{d}: {b} ({s} s) before {w}", p)
    }
}

// MARK: - timeline lane

enum LightSyncLane {
    static let showColor = Tokens.tube
    static let analysisColor = Tokens.cyan
    static let cueColor = Tokens.green

    /// The track's waveform (dim) with three kinds of marks: the show's drops (full-height line with a flag),
    /// the analysis' drops (tick from the top) and the drop cues (tick from the bottom, hot cues lettered).
    /// A show drop that is off its reference gets a red bar from the one to the other.
    @MainActor static func draw(_ ctx: GraphicsContext, wave: LightSyncWave?, report: LightSyncReport?, ref: LightSyncRef?,
                                y: CGFloat, h: CGFloat, w: CGFloat, dur: Double) {
        ctx.fill(Path(CGRect(x: 0, y: y, width: w, height: h)), with: .color(Color.black.opacity(0.35)))
        guard dur > 0 else { return }
        if let wave, wave.bins > 0, wave.bps > 0 {
            var p = Path()
            let cols = max(1, Int(w))
            let mid = y + h / 2, half = h / 2 - 1
            for x in 0..<cols {
                var i0 = Int(dur * Double(x) / Double(cols) * wave.bps), i1 = Int(dur * Double(x + 1) / Double(cols) * wave.bps)
                if i1 <= i0 { i1 = i0 + 1 }
                i0 = max(0, i0); i1 = min(wave.bins, i1)
                guard i1 > i0 else { continue }
                var v: UInt8 = 0
                for i in i0..<i1 { v = max(v, wave.bytes[3 * i], wave.bytes[3 * i + 1]) }
                let hh = CGFloat(v) / 255 * half
                if hh > 0.3 { p.addRect(CGRect(x: CGFloat(x), y: mid - hh, width: 1, height: hh * 2)) }
            }
            ctx.fill(p, with: .color(Tokens.tint(0.2)))
        }
        let x = { (ms: Double) in CGFloat(ms / 1000 / dur) * w }
        // off: a red bar between the show's drop and where it should be
        if let report, report.isOff {
            let onAnalysis = report.status == "drop_off"
            for d in report.drops {
                guard let to = onAnalysis ? d.analysis_ms : d.cue_ms, abs(((onAnalysis ? d.analysis_off_beats : d.cue_off_beats) ?? 0)) >= 0.75 else { continue }
                let a = min(x(d.ms), x(to)), b = max(x(d.ms), x(to))
                ctx.fill(Path(CGRect(x: a, y: y + h / 2 - 2, width: max(3, b - a), height: 4)), with: .color(Tokens.danger))
            }
        }
        for ms in ref?.analysisDrops ?? [] {
            ctx.fill(Path(CGRect(x: x(ms) - 0.75, y: y, width: 1.5, height: h * 0.45)), with: .color(analysisColor))
        }
        for c in ref?.cues ?? [] {
            let cx = x(c.ms)
            ctx.fill(Path(CGRect(x: cx - 0.75, y: y + h * 0.55, width: 1.5, height: h * 0.45)), with: .color(cueColor))
            if let s = c.slot, (0..<8).contains(s), h >= 14 {
                ctx.draw(Text(String(UnicodeScalar(UInt8(65 + s)))).font(Typo.label(8)).foregroundStyle(cueColor), at: CGPoint(x: cx + 5, y: y + h - 5))
            }
        }
        for d in report?.drops ?? [] {
            let dx = x(d.ms)
            ctx.fill(Path(CGRect(x: dx - 0.5, y: y, width: 1, height: h)), with: .color(showColor))
            var flag = Path()
            flag.move(to: CGPoint(x: dx - 3.5, y: y)); flag.addLine(to: CGPoint(x: dx + 3.5, y: y)); flag.addLine(to: CGPoint(x: dx, y: y + 5)); flag.closeSubpath()
            ctx.fill(flag, with: .color(showColor))
        }
    }
}

// MARK: - header badge + why

/// The timeline header's sync state for the selected track: a quiet check when the drops are on the music, the
/// offset and Realign when not. Click for the details (every drop, the grid, the anchors).
struct LightSyncBadge: View {
    let id: String
    @State private var open = false
    private var s: LightSyncModel { LightSyncModel.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        if let r = s.reports[id] {
            HStack(spacing: 6) {
                Button { open.toggle() } label: {
                    HStack(spacing: 4) {
                        Image(systemName: r.isOff ? "exclamationmark.triangle.fill" : r.isOld ? "arrow.triangle.2.circlepath" : r.status == "grid" ? "metronome" : "checkmark")
                            .font(.system(size: 9, weight: .semibold))
                        Text(r.status == "grid" ? L("lsync.grid", en: "Grid differs from the show's") : LightSyncWords.headline(r))
                            .font(Typo.small).lineLimit(1).fixedSize()
                    }
                    .foregroundStyle(r.isOff ? Tokens.danger : r.status == "grid" || r.isOld ? Tokens.text : Tokens.muted)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help(L("lsync.badge.h", en: "Sync check: the show's drops against the analysis and your drop cues. Click for details."))
                .framedPopover("light sync", isPresented: $open) { LightSyncWhy(report: r, ref: s.refs[id]) { open = false } }
                if r.needsRealign, LightModel.shared.jobs[id] == nil {
                    Button { s.realign([id]) } label: { Text(L("lsync.realign", en: "Realign")) }
                        .buttonStyle(FlatButtonStyle(.outline, compact: true)).fixedSize()
                        .help(r.isOld
                              ? L("lsync.realign.hO", en: "Generate this show again (same variation): every section start is put on the beat the music changes at, so a build ends where the chorus or drop starts. Undo brings this one back.")
                              : r.status == "drop_off"
                              ? L("lsync.realign.hA", en: "Generate this show again (same variation) with its drops on the analysis' drops. Undo brings this one back.")
                              : L("lsync.realign.hC", en: "Generate this show again (same variation) with its drops on your drop cues. Undo brings this one back."))
                }
            }
        }
    }
}

/// The "why" of the sync check: each drop of the show next to the analysis and the cue, the grid, the anchors.
struct LightSyncWhy: View {
    let report: LightSyncReport
    let ref: LightSyncRef?
    var close: () -> Void
    private var s: LightSyncModel { LightSyncModel.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(alignment: .leading, spacing: Tokens.s2) {
            Text(L("lsync.title", en: "Sync check")).labelStyle(10.5, color: Tokens.text)
            Text(LightSyncWords.headline(report)).font(Typo.body(12, .medium)).foregroundStyle(report.isOff ? Tokens.danger : Tokens.hi)
            Grid(alignment: .leading, horizontalSpacing: Tokens.s3, verticalSpacing: 3) {
                GridRow {
                    head(L("lsync.c.show", en: "Show"), LightSyncLane.showColor)
                    head(L("lsync.c.analysis", en: "Analysis"), LightSyncLane.analysisColor)
                    head(L("lsync.c.cue", en: "Drop cue"), LightSyncLane.cueColor)
                }
                ForEach(Array(report.drops.enumerated()), id: \.offset) { _, d in
                    GridRow {
                        Text("\(d.label)  \(LightSyncWords.time(d.ms))").font(Typo.mono(11)).foregroundStyle(Tokens.text)
                        cell(d.analysis_ms, d.analysis_off_beats, d.analysis_off_ms, name: nil, judged: report.status == "drop_off")
                        cell(d.cue_ms, d.cue_off_beats, d.cue_off_ms, name: d.cue_ms == nil ? nil : LightSyncWords.cueName(d), judged: report.status == "cue_off")
                    }
                }
            }
            if report.drops.isEmpty {
                Text(L("lsync.nodrops", en: "This show has no drop sections.")).font(Typo.small).foregroundStyle(Tokens.muted)
            }
            if let g = report.grid {
                Hairline(color: Tokens.lineSoft)
                if let todo = LightSyncWords.gridAdvice(report) {   // [onebar]
                    Text(todo).font(Typo.body(12)).foregroundStyle(Tokens.text).fixedSize(horizontal: false, vertical: true)
                }
                Text(gridLine(g)).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            }
            if report.anchors.contains(where: \.used) {
                Text(L("lsync.anchored", en: "Generated with its drops anchored on {w}.",
                       ["w": report.anchors.first(where: \.used)?.from == "analysis" ? L("lsync.theAnalysis", en: "the analysis") : L("lsync.cues", en: "the drop cues")]))
                    .font(Typo.small).foregroundStyle(Tokens.muted)
            }
            // [buildfix] what the audio moved, and old shows
            if let st = report.settled, !st.isEmpty {
                let ex = st.prefix(3).map { "\(LightSyncWords.time($0.ms)) (\($0.moved_beats > 0 ? "+" : "−")\(LightSyncWords.beats($0.moved_beats)))" }.joined(separator: ", ")
                Text(L("lsync.settled", en: "{n} section starts were moved onto the beat the music changes at: {x}{m}. Builds end there.",
                       ["n": st.count, "x": ex, "m": st.count > 3 ? "…" : ""]))
                    .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            }
            if report.old_analysis == true {
                Text(L("lsync.old.why", en: "This show was made before section starts were checked against the audio: a build's lighting may run into the chorus or drop after it. Realign generates it again with the same variation."))
                    .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
                if report.isOld, LightModel.shared.jobs[report.track_id] == nil {
                    Button { s.realign([report.track_id]); close() } label: { Text(L("lsync.realign", en: "Realign")) }
                        .buttonStyle(FlatButtonStyle(.primary, compact: true)).fixedSize()
                }
            }
            if LightModel.shared.jobs[report.track_id] == nil, !report.to_analysis.isEmpty || !report.to_cues.isEmpty {
                Hairline(color: Tokens.lineSoft)
                HStack(spacing: Tokens.s2) {
                    if !report.to_analysis.isEmpty {
                        Button { s.realign([report.track_id], to: .analysis); close() } label: { Text(L("lsync.toAnalysis", en: "Realign to the analysis")) }
                            .buttonStyle(FlatButtonStyle(report.status == "drop_off" ? .primary : .ghost, compact: true)).fixedSize()
                    }
                    if !report.to_cues.isEmpty {
                        Button { s.realign([report.track_id], to: .cues); close() } label: { Text(L("lsync.toCues", en: "Realign to the drop cues")) }
                            .buttonStyle(FlatButtonStyle(report.status == "cue_off" ? .primary : .ghost, compact: true)).fixedSize()
                    }
                }
                Text(L("lsync.realign.note", en: "The show is generated again with the same variation and settings; Undo brings this one back."))
                    .font(Typo.small).foregroundStyle(Tokens.faint).fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(Tokens.s4)
        .frame(width: 440, alignment: .leading)
    }

    private func head(_ t: String, _ c: Color) -> some View {
        HStack(spacing: 4) {
            Rectangle().fill(c).frame(width: 2, height: 9)
            Text(t).font(Typo.label(9)).foregroundStyle(Tokens.faint)
        }
    }

    /// `judged`: this column is what the show is off (red); a difference in the other one is just shown.
    @ViewBuilder private func cell(_ ms: Double?, _ offB: Double?, _ offMs: Double?, name: String?, judged: Bool) -> some View {
        if let ms {
            let off = abs(offB ?? 0) >= 0.75
            let b = offB ?? 0
            HStack(spacing: 4) {
                Text(LightSyncWords.time(ms)).font(Typo.mono(11)).foregroundStyle(Tokens.text)
                if off {
                    Text((b > 0 ? "+" : "−") + LightSyncWords.beats(b) + String(format: " · %+.0f ms", offMs ?? 0)).font(Typo.mono(10)).foregroundStyle(judged ? Tokens.danger : Tokens.muted)
                } else {
                    Image(systemName: "checkmark").font(.system(size: 8, weight: .semibold)).foregroundStyle(Tokens.muted)
                }
                if let name { Text(name).font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1) }
            }
        } else {
            Text("–").font(Typo.mono(11)).foregroundStyle(Tokens.faint)
        }
    }

    private func gridLine(_ g: LightSyncReport.Grid) -> String {
        let src: String = switch g.grid.source {
        case "user": L("lsync.g.user", en: "your grid")
        case "imported": L("lsync.g.imported", en: "the imported grid")
        default: L("lsync.g.analysed", en: "the analyzed grid")
        }
        var parts = [L("lsync.g.line", en: "Show clock {a} BPM from {b} ms; the deck plays {s}: {c} BPM from {d} ms.",
                       ["a": String(format: "%.2f", g.show_bpm), "b": String(format: "%.0f", g.show_beat0_ms), "s": src,
                        "c": String(format: "%.2f", g.grid.bpm), "d": String(format: "%.0f", g.grid.first_beat_ms)])]
        if g.bar_beats != 0 {
            parts.append(L("lsync.g.bar", en: "Their bar lines are {n} apart (the drop stays on the audio either way).", ["n": LightSyncWords.beats(Double(g.bar_beats))]))
        }
        if g.drift_beats >= 0.25 {
            parts.append(L("lsync.g.drift", en: "The tempos drift {n} apart over the track: regenerate to put the show on this grid.", ["n": LightSyncWords.beats(g.drift_beats)]))
        }
        if g.changed == true {
            parts.append(L("lsync.g.changed", en: "The grid changed since the show was made."))
        }
        return parts.joined(separator: " ")
    }
}

// MARK: - shows panel: batch realign

/// Under the SoundSwitch bar: how many generated shows have a drop off the music, and Realign shows.
/// Hidden when every show is in sync.
struct LightSyncBatchBar: View {
    @Environment(LibraryStore.self) private var library
    private var s: LightSyncModel { LightSyncModel.shared }
    private var m: LightModel { LightModel.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let off = s.affected
        VStack(spacing: 0) {   // (a container that exists while empty: the scan below starts from it)
            if !off.isEmpty {
                HStack(spacing: Tokens.s2) {
                    Image(systemName: "exclamationmark.triangle.fill").font(.system(size: 10)).foregroundStyle(Tokens.danger)
                    Text(off.allSatisfy(\.isOld)   // [buildfix]
                         ? L("lsync.batchOld", en: "{n} shows: build timing not checked against the audio", ["n": off.count])
                         : off.count == 1
                         ? L("lsync.batch1", en: "1 show has a drop off the music")
                         : L("lsync.batchN", en: "{n} shows have a drop off the music", ["n": off.count]))
                        .font(Typo.small).foregroundStyle(Tokens.text).lineLimit(2)
                        .help(off.prefix(12).map { r in "\(library.track(id: r.track_id)?.title ?? r.track_id): \(LightSyncWords.headline(r))" }.joined(separator: "\n"))
                    Spacer(minLength: 4)
                    Button { s.realign(off.map(\.track_id)) } label: { Text(L("lsync.batch.go", en: "Realign shows")) }
                        .buttonStyle(FlatButtonStyle(.outline, compact: true)).fixedSize()
                        .disabled(m.generateProgress != nil)
                        .help(L("lsync.batch.h", en: "Generate these shows again (same variations) with their drops on the analysis or your drop cues. Shows you edited by hand are left as they are. Undo brings them all back."))
                }
                .padding(.horizontal, Tokens.s3).padding(.vertical, Tokens.s2)
            }
        }
        .task(id: "\(m.showsRevision)#\(m.showsLoaded)") { if m.showsLoaded { s.scanAll() } }
    }
}

/// Snapshots can't capture popovers: with `SUMMIT_LIGHT_SYNCWHY` set, the why is drawn above the timeline.
struct LightSyncWhySnapshot: View {
    let id: String
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        if LightModel.isSnapshot, ProcessInfo.processInfo.environment["SUMMIT_LIGHT_SYNCWHY"] != nil, let r = LightSyncModel.shared.reports[id] {
            LightSyncWhy(report: r, ref: LightSyncModel.shared.refs[id]) {}
                .fixedSize()
                .background(Tokens.panel)
                .overlay(Rectangle().strokeBorder(Tokens.line, lineWidth: 1))
                .frame(height: 0, alignment: .bottom)
                .padding(.trailing, Tokens.s4)
        }
    }
}
