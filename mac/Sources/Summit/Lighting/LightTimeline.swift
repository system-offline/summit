import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

/// A saved show, decoded for the timeline (schema v1, perform/LIGHTING.md). Unknown fields ignored.
struct LightShowDoc: Decodable, Sendable {
    struct RGB: Decodable, Sendable { var r: Double = 0; var g: Double = 0; var b: Double = 0 }
    struct Meta: Decodable, Sendable {
        var track_id: String?   // [colorsets]
        var title: String?
        var duration_ms: Double?
        var bpm: Double?
        var beat_offset_ms: Double?
        var style: String?
        var generator: String?
        var seed: UInt64?
        var notes: [String]?
    }
    struct Section: Decodable, Sendable {
        var start: Double
        var end: Double
        var kind: String
        var label: String?
        var energy: Double?
        var why: String?
    }
    struct Effect: Decodable, Sendable {
        var type: String
        var colors: [RGB]?
        /// `{"type":"build",…}`: the Build look (LightBuild.swift).
        var build: Lighting.BuildParams?
        /// [rows] motif family ("chase", "pulse"…), motion shape ("comet"…) and how a move draws on the bars.
        var family: String?
        var shape: String?
        var bars: String?
        private enum K: String, CodingKey { case type, colors, family, shape, bars }
        init(from d: Decoder) throws {
            let c = try d.container(keyedBy: K.self)
            type = try c.decode(String.self, forKey: .type)
            colors = try? c.decodeIfPresent([RGB].self, forKey: .colors)
            family = try? c.decodeIfPresent(String.self, forKey: .family)
            shape = try? c.decodeIfPresent(String.self, forKey: .shape)
            bars = try? c.decodeIfPresent(String.self, forKey: .bars)
            build = type == "build" ? (try? Lighting.BuildParams(from: d)) ?? Lighting.BuildParams() : nil
        }
    }
    struct Cue: Decodable, Sendable {
        var start: Double
        var end: Double
        var color: RGB?
        var color_to: RGB?
        var intensity: Double?
        var intensity_to: Double?
        var effect: Effect?
        var strobe: AnyStrobe?
    }
    struct AnyStrobe: Decodable, Sendable {}
    struct Lane: Decodable, Sendable { var group: String; var cues: [Cue] }

    var meta: Meta
    var timebase: String?
    var sections: [Section]?
    var tracks: [Lane]?
    /// [blocks] building-block spans with their reasons (LightBlocks.swift).
    var blocks: [LightBlockSpan]?
    /// [blocks2] Per-section motif / level marks (Leitmotif, Pianissimo Drop: LIGHTING_BLOCKS_2.md).
    struct Mark: Decodable, Sendable { var start: Double; var end: Double; var motif: Int?; var occurrence: Int?; var level: Double? }
    var marks: [Mark]?
    /// [schemes] colour schemes over the show, with why (LightSchemes.swift).
    struct SchemeSpan: Decodable, Sendable { var start: Double; var end: Double; var scheme: String; var why: String }
    var schemes: [SchemeSpan]?
    /// [ideas] what Auto picked for this track (LightIdeas.swift)
    var ideas: LightIdeasReport?
    /// [motif] the track's motif and each section's variation (LightIdeas.swift)
    var motif: LightMotif?
    /// [accents] the track's accent markers and which got light (LightAccents.swift)
    var accents: LightAccentReport?

    /// Show time unit → track seconds.
    func seconds(_ x: Double) -> Double {
        if timebase == "beats" {
            let bpm = (meta.bpm ?? 0) > 0 ? meta.bpm! : 120
            return (meta.beat_offset_ms ?? 0) / 1000 + x * 60 / bpm
        }
        return x / 1000
    }

    /// Track seconds → show time unit (inverse of `seconds`).
    func units(_ sec: Double) -> Double {
        if timebase == "beats" {
            let bpm = (meta.bpm ?? 0) > 0 ? meta.bpm! : 120
            return (sec - (meta.beat_offset_ms ?? 0) / 1000) * bpm / 60
        }
        return sec * 1000
    }

    /// One bar in show units (4 beats; ms shows use the meta BPM, else 120).
    var bar: Double {
        let bpm = (meta.bpm ?? 0) > 0 ? meta.bpm! : 120
        return timebase == "beats" ? 4 : 4 * 60_000 / bpm
    }

    /// Show units snapped to the bar grid.
    func snap(_ u: Double) -> Double {
        let o = timebase == "beats" ? 0 : (meta.beat_offset_ms ?? 0)
        return ((u - o) / bar).rounded() * bar + o
    }

    var duration: Double {
        if let d = meta.duration_ms, d > 0 { return d / 1000 }
        let ends = (sections ?? []).map { seconds($0.end) } + (tracks ?? []).flatMap { $0.cues.map { seconds($0.end) } }
        return max(1, ends.max() ?? 1)
    }
}

/// The "why" view: a show's sections (with the auto-scripter's reasons) and looks per fixture group on a time
/// axis. A click only looks: it picks the section and the moment and shows why. Moving the deck that holds the track
/// is asked for by name ("Move deck 1 to 1:23", in the line under the lanes and in the right-click menu).
struct LightTimeline: View {
    var compact: Bool
    /// [aklight] Built ahead in two passes (each under the 4 ms prewarm step): the header first, then the rest.
    var headerOnly = false
    /// [r38] Before that, an empty 30 pt row: the view's own set-up without the header's texts.
    var frameOnly = false
    /// [aklight] The empty state drawn by AppKit (LightScreenView's `LKEmptyState` over this space): what it should say,
    /// nil when it isn't shown. Nil here: the SwiftUI EmptyState (the SwiftUI screen).
    var appKitEmpty: ((LightTimelineEmpty?) -> Void)? = nil
    @Environment(LibraryStore.self) private var library
    @State private var doc: LightShowDoc?
    @State private var loadedKey = ""
    @State private var picked: Int?
    // [aklight] hover and drag live in the AppKit lanes view (LightTimelineLanes): no SwiftUI update per mouse move
    /// The show as rendered (lanes); nil while it renders or when the engine can't.
    @State private var strip: LightStrip?
    /// A clicked moment (track seconds): the why line lists what's active there.
    @State private var pickedT: Double?
    /// [rows] "Why is this here?": the clicked spot's explanation (popover) and where it was asked.
    @State private var why: LightWhyTarget?
    /// [aklight] bumped whenever `doc` or `strip` is replaced: the lanes view redraws its image then
    @State private var gen = 0
    @State private var whyX: CGFloat = 0
    @State private var whyY: CGFloat = 0
    private var m: LightModel { LightModel.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(alignment: .leading, spacing: 0) {
            if frameOnly { Color.clear.frame(height: 30) } else { header }
            if headerOnly || frameOnly {
            } else if let id = m.selectedID, let doc {
                VStack(alignment: .leading, spacing: 0) {
                    lanes(doc, id: id)
                    whyLine(doc)
                    // [rig] Always there: the lanes used to shrink under the pointer at the first click.
                    if let t = pickedT { momentLine(doc, t: t).frame(height: Self.momentHeight) } else {
                        Text(L("light.tl.moment.hint", en: "Click a moment to see what each light does there; right-click for why")).font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1)
                            .padding(.horizontal, Tokens.s4).padding(.bottom, 4).frame(height: Self.momentHeight, alignment: .leading)
                            .uiAnchor("light.tl.moment")
                    }
                }
                .overlay(alignment: .top) {
                    if let job = m.jobs[id] {
                        GeometryReader { g in
                            ZStack(alignment: .leading) {
                                Rectangle().fill(Tokens.violet.opacity(0.18))
                                Rectangle().fill(Tokens.violet).frame(width: g.size.width * min(1, max(0, job.progress)))
                            }
                        }
                        .frame(height: 2)
                        .allowsHitTesting(false)
                    }
                }
            } else if let id = m.selectedID, let job = m.jobs[id] {
                generatingView(job)
                    .onAppear { appKitEmpty?(nil) }
            } else if let report = appKitEmpty {
                let e = LightTimelineEmpty(pick: m.selectedID == nil, message: m.selectedID.map { noShowWhy($0) })
                Color.clear.frame(maxHeight: .infinity)
                    .onAppear { report(e) }
                    .onChange(of: e) { _, v in report(v) }
                    .onDisappear { report(nil) }
            } else {
                EmptyState(m.selectedID == nil ? L("light.tl.pick", en: "Pick a track on the right to see its show")
                                               : L("light.tl.noshow", en: "This track has no light show yet"),
                           symbol: "timeline.selection",
                           message: m.selectedID == nil ? L("light.tl.pickMsg", en: "Sections, looks and the reasons behind them appear here.")
                                                        : noShowWhy(m.selectedID!),
                           actionTitle: m.selectedID == nil ? nil : L("light.generate", en: "Generate…")) {
                    if let id = m.selectedID { m.askGenerate([id]) }
                }
                .frame(maxHeight: .infinity)
            }
        }
        .task(id: "\(m.selectedID ?? "")#\(m.showRevision(m.selectedID))") { await load() }
        .overlay(alignment: .topTrailing) { if let id = m.selectedID { LightSyncWhySnapshot(id: id) } }   // [dropsync]
        .overlay(alignment: .topTrailing) {
            // Snapshots can't capture popovers: the build inspector is drawn above the timeline instead.
            if LightModel.isSnapshot, let id = m.selectedID, let doc, let seg = doc.builds.first(where: { $0.start == m.pickedBuild }) {
                LightBuildInspector(id: id, seg: seg, doc: doc)
                    .fixedSize()
                    .background(Tokens.panel)
                    .overlay(Rectangle().strokeBorder(Tokens.line, lineWidth: 1))
                    .frame(height: 0, alignment: .bottom)   // grows upward from the timeline's top edge
                    .padding(.trailing, Tokens.s4)
            }
        }
    }

    /// Why the selected track has no show: its SoundSwitch import error, how its script was matched, or what to do.
    private func noShowWhy(_ id: String) -> String {
        if let e = m.importErrors[id] {
            return L("light.tl.ssFailed", en: "SoundSwitch import failed: {e}. Generate one instead, or try Use SoundSwitch Script again.", ["e": e])
        }
        if let how = m.ssMatch[id] {
            let by: String = switch how {
            case "path": L("light.match.path", en: "the same file path")
            case "file": L("light.match.file", en: "the same file name")
            default: L("light.match.title", en: "artist and title (no path match)")
            }
            return L("light.tl.ssWaiting", en: "SoundSwitch has a script for this track (matched by {by}), not imported yet. Import it from the Light shows tab.", ["by": by])
        }
        return L("light.tl.noshowMsg", en: "Generate one, or tracks without a show get an autoloop that follows the beat.")
    }

    /// [lightfit] UI QA: the section and moment a layout test "clicks" (a section's why line + the At line).
    static var testPick: (section: Int, at: Double)?

    /// Tests: how often a show was read, which clears what was picked in it.
    static var loads = 0

    private func load() async {
        Self.loads += 1
        picked = LightModel.isSnapshot ? ProcessInfo.processInfo.environment["SUMMIT_LIGHT_SECTION"].flatMap(Int.init) : Self.testPick?.section   // [ideas] snapshot QA
        guard let id = m.selectedID else { doc = nil; return }
        let d: LightShowDoc? = await Task.detached(priority: .userInitiated) {
            guard let s = Lighting.showJSON(trackId: id) else { return nil }
            return try? JSONDecoder().decode(LightShowDoc.self, from: Data(s.utf8))
        }.value
        guard m.selectedID == id else { return }
        doc = d
        gen &+= 1
        // [rows] snapshot QA: SUMMIT_LIGHT_WHY=<wedges|bars|blocks|builds|accents|sections>:<0…1> opens "Why is this here?"
        if LightModel.isSnapshot, let d, let v = ProcessInfo.processInfo.environment["SUMMIT_LIGHT_WHY"] {
            let f = v.split(separator: ":").map(String.init)
            let at = Double(f.dropFirst().first ?? "") ?? 0.5
            let lane: LightWhy.Lane = switch f.first ?? "" {
            case "blocks": .blocks
            case "builds": .builds
            case "accents": .accents
            case "sections": .sections
            case let g: .group(g)
            }
            let u = d.units(at * d.duration)
            why = LightWhy.target(d, lane: lane, u: u)
            whyX = CGFloat(at) * 600
        }
        pickedT = LightModel.isSnapshot ? ProcessInfo.processInfo.environment["SUMMIT_LIGHT_AT"].flatMap(Double.init) : Self.testPick?.at   // snapshot QA: a clicked moment (seconds)
        strip = nil
        guard d != nil else { return }
        await LightSyncModel.shared.check([id])   // [dropsync]
        await LightSyncModel.shared.loadWave(id)
        let st = await m.loadStrip(id)
        guard m.selectedID == id else { return }
        strip = st
        gen &+= 1
    }

    private var deck: Int? { m.selectedID.flatMap { PerformModel.shared.trackIDs.firstIndex(of: $0) } }

    private var header: some View {
        HStack(spacing: Tokens.s2) {
            Text(L("light.tl.title", en: "Show")).labelStyle(10.5, color: Tokens.text)
            if let id = m.selectedID, let t = library.track(id: id) {
                Text(t.title).font(Typo.body(12, .medium)).foregroundStyle(Tokens.hi).lineLimit(1)
                Text(LightNames.state(m.shows[id], available: m.ssAvailable.contains(id))).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1)
                if let doc, let bpm = doc.meta.bpm, bpm > 0 {
                    Text(String(format: "%.1f BPM", bpm)).font(Typo.mono(10)).foregroundStyle(Tokens.faint)
                }
            }
            if let id = m.selectedID, doc != nil { LightSyncBadge(id: id) }   // [dropsync]
            Spacer()
            if let id = m.selectedID, let job = m.jobs[id] {
                HStack(spacing: 6) {
                    WhenScreenActive { ProgressView().controlSize(.mini).tint(Tokens.violet) }
                        .frame(width: 11, height: 11)
                    Text(job.label)
                        .font(Typo.small)
                        .foregroundStyle(Tokens.violet)
                        .lineLimit(1)
                        .truncationMode(.tail)
                    Text("\(Int((min(1, max(0, job.progress)) * 100).rounded()))%")
                        .font(Typo.mono(10))
                        .foregroundStyle(Tokens.violet)
                        .monospacedDigit()
                        .fixedSize()
                    Button { m.cancelGenerating() } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 8.5, weight: .semibold))
                            .foregroundStyle(Tokens.violet)
                            .frame(width: 16, height: 16)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .help(L("light.jobs.stop", en: "Stop (shows already made stay)"))
                }
                .padding(.leading, 8)
                .padding(.trailing, 4)
                .frame(height: 20)
                .background(Capsule().fill(Tokens.violet.opacity(0.14)))
                .overlay(Capsule().strokeBorder(Tokens.violet.opacity(0.32), lineWidth: 1))
                .layoutPriority(1)
            } else {
                if let id = m.selectedID, LightSyncModel.shared.reports[id]?.isOff != true {   // [dropsync] the offset line takes this room
                    Text(deck.map { L("light.tl.seek", en: "Right-click to move deck {d}", ["d": performDeckLetter($0)]) }
                         ?? L("light.tl.load", en: "Load it on a deck to jump from here"))
                        .font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1)
                }
                if let id = m.selectedID, let done = m.lastGenerateDone, done.trackID == id || (done.trackID == nil && !done.isError) {
                    let accent = done.isError ? Tokens.danger : Tokens.green
                    HStack(spacing: 4) {
                        Image(systemName: done.isError ? "exclamationmark.triangle.fill" : "checkmark.circle.fill")
                            .font(.system(size: 10))
                        Text(done.isError ? L("light.tl.failed", en: "Failed") : L("light.tl.ready", en: "Show ready"))
                            .font(Typo.label(9.5))
                            .tracking(0.6)
                    }
                    .foregroundStyle(accent)
                    .padding(.horizontal, 8)
                    .frame(height: 20)
                    .background(Capsule().fill(accent.opacity(0.14)))
                    .overlay(Capsule().strokeBorder(accent.opacity(0.32), lineWidth: 1))
                    .fixedSize()
                }
                if let id = m.selectedID, m.shows[id] != nil {
                    Button { m.askGenerate([id]) } label: { Text(L("light.regen", en: "Regenerate…")) }
                        .buttonStyle(FlatButtonStyle(.ghost, compact: true)).fixedSize()
                }
            }
        }
        .padding(.horizontal, Tokens.s4)
        .frame(height: 30)
        .uiAnchor("light.tl.header")
    }

    @ViewBuilder private func generatingView(_ job: LightJobUI) -> some View {
        let clamped = min(1, max(0, job.progress))
        VStack(spacing: compact ? 5 : 8) {
            if !compact {
                Image(systemName: "light.beacon.max")
                    .font(.system(size: 18, weight: .light))
                    .foregroundStyle(Tokens.violet)
                    .shadow(color: Tokens.violet.opacity(0.45), radius: 10)
            }
            HStack(spacing: 6) {
                if compact {
                    Image(systemName: "light.beacon.max")
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(Tokens.violet)
                }
                Text(L("light.tl.generating", en: "Generating light show"))
                    .labelStyle(11, color: Tokens.tube)
            }
            HStack(spacing: Tokens.s2) {
                Text(job.label)
                    .font(Typo.small)
                    .foregroundStyle(Tokens.muted)
                    .lineLimit(1)
                Text("\(Int((clamped * 100).rounded()))%")
                    .font(Typo.mono(10.5))
                    .foregroundStyle(Tokens.violet)
                    .monospacedDigit()
            }
            ProgressView(value: clamped, total: 1)
                .controlSize(.small)
                .tint(Tokens.violet)
                .frame(width: 240)
            Button { m.cancelGenerating() } label: {
                Text(L("light.gen.stopBtn", en: "Stop"))
            }
            .buttonStyle(FlatButtonStyle(.outline, compact: true))
            .fixedSize()
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Tokens.violet.opacity(0.035))
        .uiAnchor("light.tl.generating")
    }

    private struct LaneSpec {
        var label: String; var group: String?; var builds = false; var blocks = false; var accents = false; var sync = false
        /// [rows] the lane kind "Why is this here?" explains.
        var whyLane: LightWhy.Lane {
            if builds { return .builds }
            if blocks { return .blocks }
            if accents { return .accents }
            if let g = group { return .group(g) }
            return .sections
        }
    }

    /// A drag on the Sections / Builds lanes: draw a new build, move one, or drag its edges (LightLanesDragMode).
    private typealias DragMode = LightLanesDragMode
    private typealias DragState = LightLanesDrag

    @ViewBuilder private func lanes(_ doc: LightShowDoc, id: String) -> some View {
        let groups = (doc.tracks ?? []).map(\.group)
        let lanesHead: [LaneSpec] = [LaneSpec(label: L("light.tl.sections", en: "Sections"), group: nil),
                                     LaneSpec(label: L("light.tl.builds", en: "Builds"), group: nil, builds: true)]
        let blockLane: [LaneSpec] = (doc.blocks ?? []).isEmpty ? [] : [LaneSpec(label: L("light.tl.blocks", en: "Blocks"), group: nil, blocks: true)]   // [blocks]
        let accentLane: [LaneSpec] = (doc.accents?.marks ?? []).isEmpty ? [] : [LaneSpec(label: L("light.tl.accents", en: "Accents"), group: nil, accents: true)]   // [accents]
        let groupLanes: [LaneSpec] = laneSpecs(groups)
        // [dropsync] the waveform with the show's drops, the analysis' drops and the drop cues
        let sync = LightSyncModel.shared
        let syncLane: [LaneSpec] = (sync.reports[id]?.drops ?? []).isEmpty ? [] : [LaneSpec(label: L("light.tl.sync", en: "Drops"), group: nil, sync: true)]
        let specs: [LaneSpec] = lanesHead + syncLane + blockLane + accentLane + groupLanes
        let dur = doc.duration
        let builds = doc.builds
        HStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 2) {
                ForEach(specs.indices, id: \.self) { i in
                    Text(specs[i].label).font(Typo.label(9)).foregroundStyle(specs[i].builds ? LightBuildLook.color.opacity(0.8) : Tokens.faint).lineLimit(1)
                        .frame(maxHeight: .infinity, alignment: .center)
                }
            }
            .frame(width: 64, alignment: .leading)
            GeometryReader { g in
                let w = g.size.width, h = g.size.height
                let laneH = (h - CGFloat(specs.count - 1) * 2) / CGFloat(specs.count)
                let buildsY = laneH + 2
                let picked = builds.first { $0.start == m.pickedBuild }
                let deck = self.deck
                let syncKey = LightTimelineLanes.Content(
                    key: "\(id)#\(gen)#\(m.showRevision(id))#\(specs.count)",
                    report: sync.reports[id], wave: sync.waves[id], ref: sync.refs[id], pickedBuild: m.pickedBuild)
                ZStack(alignment: .topLeading) {
                    // [aklight] AppKit: lane image drawn once per content change; hover line, draft, picked outline,
                    // hint and playhead are layers; click / drag / right-click handled in AppKit
                    LightTimelineLanes(
                        content: syncKey,
                        draw: { ctx, size in
                            let w = size.width
                            for (i, s) in specs.enumerated() {
                                let y = CGFloat(i) * (laneH + 2)
                                if s.sync {   // [dropsync]
                                    LightSyncLane.draw(ctx, wave: sync.waves[id], report: sync.reports[id], ref: sync.refs[id], y: y, h: laneH, w: w, dur: dur)
                                } else if s.blocks {   // [blocks]
                                    LightBlockLane.draw(ctx, spans: doc.blocks ?? [], seconds: doc.seconds, y: y, h: laneH, w: w, dur: dur)
                                } else if s.accents, let rep = doc.accents {   // [accents]
                                    LightAccentLane.draw(ctx, report: rep, seconds: doc.seconds, y: y, h: laneH, w: w, dur: dur)
                                } else if s.builds {
                                    drawBuilds(ctx, doc: doc, builds: builds, y: y, h: laneH, w: w, dur: dur, hint: false)
                                } else if let grp = s.group {
                                    if let st = strip, let img = st.images[grp] {
                                        // what the renderer plays: one row per fixture
                                        ctx.fill(Path(CGRect(x: 0, y: y, width: w, height: laneH)), with: .color(Color.black))
                                        let x0 = CGFloat(st.startS / dur) * w, x1 = CGFloat((st.startS + st.duration) / dur) * w
                                        ctx.draw(Image(decorative: img, scale: 1), in: CGRect(x: x0, y: y, width: x1 - x0, height: laneH))
                                    } else {
                                        drawLane(ctx, doc: doc, group: grp, y: y, h: laneH, w: w, dur: dur)
                                    }
                                } else {
                                    drawSections(ctx, doc: doc, y: y, h: laneH, w: w, dur: dur)
                                }
                            }
                        },
                        // [fixlight] the empty lane's hint: no playhead, or you're pointing at it
                        hint: builds.isEmpty && w > 160 ? { ctx, size in drawBuildsHint(ctx, doc: doc, y: buildsY, h: laneH, w: size.width) } : nil,
                        hintAlways: deck == nil,
                        pickedRect: { size in
                            guard let p = self.picked, let sec = doc.sections?[safe: p] else { return nil }
                            let x0 = CGFloat(doc.seconds(sec.start) / dur) * size.width, x1 = CGFloat(doc.seconds(sec.end) / dur) * size.width
                            return CGRect(x: x0, y: 0.5, width: max(1, x1 - x0), height: size.height - 1)
                        },
                        deck: deck, duration: dur, deckColor: deck.map(performDeckColor) ?? .white,
                        press: { p, size in mode(at: p, doc: doc, builds: builds, laneH: laneH, w: size.width, dur: dur) },
                        draftX: { d, size in
                            draft(d, doc, w: size.width, dur: dur).map { (xOf($0.0, doc, size.width, dur), xOf($0.1, doc, size.width, dur)) }
                        },
                        end: { st, p, size in
                            if abs(p.x - st.x0) < Self.dragStart {
                                tap(p, doc: doc, builds: builds, laneH: laneH, w: size.width, dur: dur)
                                return
                            }
                            var d = st; d.x = p.x
                            guard let r = draft(d, doc, w: size.width, dur: dur) else { return }
                            switch st.mode {
                            case .create: m.addBuild(id, start: r.0, end: r.1, doc: doc)
                            case .move(let s), .resizeStart(let s): m.moveBuild(id, s, start: r.0, end: r.1)
                            case .resizeEnd(let s): m.moveBuild(id, s, start: r.0, end: r.1)
                            case .tap: break
                            }
                        },
                        menu: { p, size in
                            var items: [TrackMenuItem] = []
                            if let deck {
                                let t = Double(p.x / max(1, size.width)) * dur
                                items.append(.action(moveTitle(deck, t), symbol: "arrow.right.to.line") { move(deck, t) })
                                items.append(.divider)
                            }
                            let u = doc.units(Double(p.x / max(1, size.width)) * dur)
                            // [rows] which lane was right-clicked, and what's there
                            if let spec = specs[safe: Int(p.y / (laneH + 2))], !spec.sync, let t = LightWhy.target(doc, lane: spec.whyLane, u: u) {
                                items.append(.action(L("lw.menu", en: "Why is this here?")) {
                                    whyX = p.x; whyY = p.y
                                    why = t
                                })
                                items.append(.divider)
                            }
                            if let seg = builds.first(where: { $0.start <= u && u < $0.end }) {
                                items.append(.action(L("light.build.edit", en: "Edit Build…")) { m.pickedBuild = seg.start })
                                items.append(.action(L("light.build.del", en: "Delete Build")) { m.deleteBuild(id, seg) })
                            } else {
                                items.append(.action(L("light.build.addHere", en: "Add Build Here")) {
                                    let r = buildHere(u, doc: doc)
                                    m.addBuild(id, start: r.0, end: r.1, doc: doc)
                                })
                            }
                            return items
                        })
                    .modifier(ScreenActiveLeaf())
                        .frame(width: w, height: h)
                    if let seg = picked, !LightModel.isSnapshot {
                        // Anchor for the inspector popover (layout position, so the popover points at the segment).
                        let x0 = xOf(seg.start, doc, w, dur), x1 = xOf(seg.end, doc, w, dur)
                        Color.clear.frame(width: max(2, x1 - x0), height: laneH)
                            .padding(.leading, max(0, x0)).padding(.top, buildsY)
                            .allowsHitTesting(false)
                            .popover(isPresented: Binding(get: { m.pickedBuild == seg.start }, set: { if !$0 { m.pickedBuild = nil } }),
                                     arrowEdge: .top) {
                                LightBuildInspector(id: id, seg: seg, doc: doc)
                            }
                    }
                }
                .overlay(alignment: .topLeading) {
                    // [rows] the "Why is this here?" popover, pointing at where you right-clicked
                    if let t = why {
                        if LightModel.isSnapshot {
                            LightWhyCard(target: t).background(Tokens.panel).overlay(Rectangle().strokeBorder(Tokens.line, lineWidth: 1))
                                .fixedSize().offset(x: min(max(0, whyX - 160), max(0, w - 320)), y: -330)
                                .allowsHitTesting(false)
                        } else {
                            Color.clear.frame(width: 2, height: 2).offset(x: whyX, y: whyY)
                                .allowsHitTesting(false)
                                .popover(isPresented: Binding(get: { why != nil }, set: { if !$0 { why = nil } }), arrowEdge: .top) {
                                    LightWhyCard(target: t, act: { change, everywhere in
                                        why = nil
                                        m.leaveOut(id, change, everywhere: everywhere)
                                    }, close: { why = nil })
                                }
                        }
                    }
                }
            }
        }
        .padding(.horizontal, Tokens.s4).padding(.vertical, 4)
        .frame(maxHeight: .infinity)
    }

    /// Group lanes: the venue's groups when the rendered strip is in, else the show's own tracks.
    private func laneSpecs(_ groups: [String]) -> [LaneSpec] {
        if let st = strip { return st.groups.map { LaneSpec(label: laneName($0.name), group: $0.name) } }
        let known: [LaneSpec] = ["wedges", "bars", "all"].filter(groups.contains).map { LaneSpec(label: laneName($0), group: $0) }
        let other: [LaneSpec] = groups.filter { !["wedges", "bars", "all"].contains($0) }.uniqued().prefix(3).map { LaneSpec(label: $0, group: $0) }
        return known + other
    }

    private func xOf(_ u: Double, _ doc: LightShowDoc, _ w: CGFloat, _ dur: Double) -> CGFloat { CGFloat(doc.seconds(u) / dur) * w }
    private func uOf(_ x: CGFloat, _ doc: LightShowDoc, _ w: CGFloat, _ dur: Double) -> Double { doc.units(Double(x / max(1, w)) * dur) }

    static let momentHeight: CGFloat = 20
    /// A press must travel this far to draw or move a build; anything less is a click.
    static let dragStart: CGFloat = 10

    /// [rig] A dragged span inside the track: a build pulled past either end kept its length but began before 0:00 (or
    /// dropped after the track had ended), where it could never play and could hardly be grabbed again.
    static func inside(_ a: Double, _ b: Double, lo: Double, hi: Double, bar: Double) -> (Double, Double) {
        var shift = 0.0
        if a < lo { shift = ((lo - a) / bar).rounded(.up) * bar }
        else if b > hi { shift = -((b - hi) / bar).rounded(.up) * bar }
        return a + shift < lo ? (a, b) : (a + shift, b + shift)
    }

    /// What a press at `p` will do: on a build (Builds lane): move or resize; on the Sections / Builds lanes: draw a
    /// new build; elsewhere: a click (look).
    private func mode(at p: CGPoint, doc: LightShowDoc, builds: [LightBuildSeg], laneH: CGFloat, w: CGFloat, dur: Double) -> DragMode {
        let lane = Int(p.y / (laneH + 2))
        guard lane <= 1 else { return .tap }
        if lane == 1 {
            for s in builds {
                let x0 = xOf(s.start, doc, w, dur), x1 = xOf(s.end, doc, w, dur)
                guard p.x >= x0 - 4, p.x <= x1 + 4 else { continue }
                if p.x - x0 < 6 { return .resizeStart(s) }
                if x1 - p.x < 6 { return .resizeEnd(s) }
                return .move(s)
            }
        }
        return .create
    }

    /// The span the current drag would produce (show units, bar-snapped). For a resize/move it is the whole cue
    /// (hit included); for a new build it is [start, drop) (the engine adds the hit after).
    private func draft(_ d: DragState, _ doc: LightShowDoc, w: CGFloat, dur: Double) -> (Double, Double)? {
        guard abs(d.x - d.x0) >= Self.dragStart else { return nil }
        let bar = doc.bar
        switch d.mode {
        case .tap: return nil
        case .create:
            let a = doc.snap(uOf(min(d.x0, d.x), doc, w, dur)), b = doc.snap(uOf(max(d.x0, d.x), doc, w, dur))
            return (a, max(b, a + bar))
        case .move(let s):
            let delta = ((uOf(d.x, doc, w, dur) - uOf(d.x0, doc, w, dur)) / bar).rounded() * bar
            return Self.inside(s.start + delta, s.end + delta, lo: doc.units(0), hi: doc.units(dur), bar: bar)
        case .resizeStart(let s):
            return (min(doc.snap(uOf(d.x, doc, w, dur)), s.end - s.hit(doc) - bar), s.end)
        case .resizeEnd(let s):
            let drop = max(doc.snap(uOf(d.x, doc, w, dur)), s.start + bar)
            return (s.start, drop + s.hit(doc))
        }
    }

    private func tap(_ p: CGPoint, doc: LightShowDoc, builds: [LightBuildSeg], laneH: CGFloat, w: CGFloat, dur: Double) {
        let t = Double(p.x / max(1, w)) * dur
        if Int(p.y / (laneH + 2)) == 1, let s = builds.first(where: { xOf($0.start, doc, w, dur) - 4 <= p.x && p.x <= xOf($0.end, doc, w, dur) + 4 }) {
            m.pickedBuild = s.start
            return
        }
        m.pickedBuild = nil
        pickedT = t
        picked = doc.sections?.firstIndex { doc.seconds($0.start) <= t && t < doc.seconds($0.end) }
    }

    private func moveTitle(_ d: Int, _ t: Double) -> String {
        L("light.tl.move", en: "Move deck {d} to {t}", ["d": performDeckLetter(d), "t": time(t)])
    }
    private func move(_ d: Int, _ t: Double) { PerformModel.shared.send(.seek(deck: d, seconds: max(0, t))) }

    /// "Add Build Here": into the next section change (the whole section if it is a build, else its last 4 bars);
    /// with no sections, 4 bars from the bar under the pointer.
    private func buildHere(_ u: Double, doc: LightShowDoc) -> (Double, Double) {
        if let s = doc.sections?.first(where: { $0.start <= u && u < $0.end }) {
            if s.kind == "build" { return (s.start, s.end) }
            return (max(s.start, s.end - 4 * doc.bar), s.end)
        }
        let a = doc.snap(u)
        return (a, a + 4 * doc.bar)
    }

    /// Builds: a rising ramp to the drop, then the hit (white). The selected one is outlined.
    /// [fixlight] The empty lane's hint shows while there's no playhead to run under it, or while you point at the
    /// timeline (QA lighting.md 12: it sat under the moving playhead), and it never runs past the lane: a shorter
    /// line when the full one doesn't fit.
    private func drawBuilds(_ ctx: GraphicsContext, doc: LightShowDoc, builds: [LightBuildSeg], y: CGFloat, h: CGFloat, w: CGFloat, dur: Double,
                            hint: Bool = true) {
        ctx.fill(Path(CGRect(x: 0, y: y, width: w, height: h)), with: .color(Color.black.opacity(0.35)))
        if builds.isEmpty, hint, w > 160 { drawBuildsHint(ctx, doc: doc, y: y, h: h, w: w) }
        drawBuildSegs(ctx, doc: doc, builds: builds, y: y, h: h, w: w, dur: dur)
    }

    /// [aklight] The empty Builds lane's hint text (its own layer: shown while pointing, without redrawing the lanes).
    private func drawBuildsHint(_ ctx: GraphicsContext, doc: LightShowDoc, y: CGFloat, h: CGFloat, w: CGFloat) {
        do {
            let stale = doc.meta.generator?.hasPrefix("summit") == true && (doc.sections ?? []).contains { $0.kind == "build" }
            let t = ctx.resolve(Text(stale
                ? L("light.tl.buildsStale", en: "This show has build sections but no builds (made before builds existed): Regenerate… adds them · or drag here")
                : L("light.tl.buildsHint", en: "Drag here to add a build · right-click › Add Build Here"))
                .font(Typo.label(9)).foregroundColor(Tokens.faint))
            let fits = t.measure(in: CGSize(width: .greatestFiniteMagnitude, height: h)).width <= w - 12
            let short = ctx.resolve(Text(L("light.tl.buildsHintShort", en: "Drag here to add a build"))
                .font(Typo.label(9)).foregroundColor(Tokens.faint))
            ctx.draw(fits ? t : short, at: CGPoint(x: 6, y: y + h / 2), anchor: .leading)
        }
    }

    private func drawBuildSegs(_ ctx: GraphicsContext, doc: LightShowDoc, builds: [LightBuildSeg], y: CGFloat, h: CGFloat, w: CGFloat, dur: Double) {
        for s in builds {
            let x0 = xOf(s.start, doc, w, dur), x1 = xOf(s.end, doc, w, dur), xd = xOf(s.end - s.hit(doc), doc, w, dur)
            var ramp = Path()
            ramp.move(to: CGPoint(x: x0, y: y + h))
            ramp.addLine(to: CGPoint(x: xd, y: y + 1))
            ramp.addLine(to: CGPoint(x: xd, y: y + h))
            ramp.closeSubpath()
            ctx.fill(ramp, with: .linearGradient(Gradient(colors: [LightBuildLook.color.opacity(0.25), LightBuildLook.color]),
                                                 startPoint: CGPoint(x: x0, y: 0), endPoint: CGPoint(x: xd, y: 0)))
            ctx.fill(Path(CGRect(x: xd, y: y, width: max(1.5, x1 - xd), height: h)), with: .color(.white.opacity(0.9)))
            let box = CGRect(x: x0, y: y + 0.5, width: max(2, x1 - x0), height: h - 1)
            ctx.stroke(Path(box), with: .color(s.start == m.pickedBuild ? Tokens.hi : LightBuildLook.color.opacity(0.5)), lineWidth: 1)
        }
    }

    private func laneName(_ g: String) -> String {
        switch g {
        case "wedges": L("light.tl.wedges", en: "Wedges")
        case "bars": L("light.tl.bars", en: "Bars")
        case "all": L("light.tl.accents", en: "Accents")
        default: g
        }
    }

    private func drawSections(_ ctx: GraphicsContext, doc: LightShowDoc, y: CGFloat, h: CGFloat, w: CGFloat, dur: Double) {
        for s in doc.sections ?? [] {
            let x0 = CGFloat(doc.seconds(s.start) / dur) * w, x1 = CGFloat(doc.seconds(s.end) / dur) * w
            let e = CGFloat(min(1, max(0.15, s.energy ?? 0.5)))
            let c = LightNames.sectionColor(s.kind)
            ctx.fill(Path(CGRect(x: x0, y: y, width: max(1, x1 - x0 - 1), height: h)), with: .color(c.opacity(0.18)))
            ctx.fill(Path(CGRect(x: x0, y: y + h * (1 - e), width: max(1, x1 - x0 - 1), height: h * e)), with: .color(c.opacity(0.55)))
            // [rig] The letter goes first: a name that would run into it is cut before it, or left out ("Drop 2" and
            // "C·3" were printed over each other). The name is in the tooltip and the Why line either way.
            var right = x1 - 3
            if let mk = doc.marks?.first(where: { abs($0.start - s.start) < 0.01 }), x1 - x0 > 24 {
                var tag = mk.motif.map { String(UnicodeScalar(UInt8(65 + $0 % 26))) + (mk.occurrence.map { $0 > 1 ? "·\($0)" : "" } ?? "") } ?? ""
                if let lv = mk.level, lv < 0.999 { tag += (tag.isEmpty ? "" : " ") + "\(Int((lv * 100).rounded()))%" }
                if !tag.isEmpty {
                    let t = ctx.resolve(Text(tag).font(Typo.mono(9)).foregroundColor(Tokens.text))
                    ctx.draw(t, at: CGPoint(x: x1 - 5, y: y + h - 2), anchor: .bottomTrailing)
                    right = x1 - 5 - t.measure(in: CGSize(width: 200, height: 40)).width - 5
                }
            }
            if right - x0 > 24 {
                let t = ctx.resolve(Text(LightNames.sectionTitle(s.kind, s.label)).font(Typo.label(9)).foregroundColor(Tokens.hi))
                var c = ctx   // [lightfit] a long name stays inside its section (it ran over the next ones)
                c.clip(to: Path(CGRect(x: x0, y: y, width: max(1, right - x0), height: h)))
                c.draw(t, at: CGPoint(x: x0 + 4, y: y + 2), anchor: .topLeading)
            }
        }
    }

    private func drawLane(_ ctx: GraphicsContext, doc: LightShowDoc, group: String, y: CGFloat, h: CGFloat, w: CGFloat, dur: Double) {
        ctx.fill(Path(CGRect(x: 0, y: y, width: w, height: h)), with: .color(Color.black.opacity(0.35)))
        for lane in doc.tracks ?? [] where lane.group == group {
            for c in lane.cues where c.effect?.build == nil {   // builds: their own lane
                let x0 = CGFloat(doc.seconds(c.start) / dur) * w, x1 = CGFloat(doc.seconds(c.end) / dur) * w
                guard x1 > x0 else { continue }
                let i = CGFloat(min(1, max(0, c.intensity ?? 1)))
                let rect = CGRect(x: x0, y: y + h * (1 - max(0.12, i)), width: max(1, x1 - x0), height: h * max(0.12, i))
                if let cols = c.effect?.colors, cols.count > 1 {
                    // Effect: stripes of its colours.
                    let n = cols.count, step = rect.width / CGFloat(n)
                    for (k, col) in cols.enumerated() {
                        ctx.fill(Path(CGRect(x: rect.minX + CGFloat(k) * step, y: rect.minY, width: max(0.5, step), height: rect.height)),
                                 with: .color(rgb(col)))
                    }
                } else if let a = c.color ?? c.effect?.colors?.first {
                    if let b = c.color_to {
                        ctx.fill(Path(rect), with: .linearGradient(Gradient(colors: [rgb(a), rgb(b)]),
                                                                    startPoint: CGPoint(x: rect.minX, y: 0), endPoint: CGPoint(x: rect.maxX, y: 0)))
                    } else {
                        ctx.fill(Path(rect), with: .color(rgb(a)))
                    }
                }
                if c.strobe != nil {
                    ctx.fill(Path(CGRect(x: x0, y: y, width: max(1, x1 - x0), height: 2)), with: .color(.white))
                }
            }
        }
    }

    private func rgb(_ c: LightShowDoc.RGB) -> Color { Color(red: c.r / 255, green: c.g / 255, blue: c.b / 255) }

    /// The picked (or hovered) section's reason, plus the generator's notes.
    /// What's active at a clicked moment: each lane's cues (look, colours, level, strobe), and what the renderer
    /// actually outputs there (from the strip).
    @ViewBuilder private func momentLine(_ doc: LightShowDoc, t: Double) -> some View {
        let u = doc.units(t)
        let parts: [String] = (doc.tracks ?? []).compactMap { lane in
            let on = lane.cues.filter { $0.start <= u && u < $0.end }
            guard !on.isEmpty else { return nil }
            let d = on.map { c -> String in
                var s = c.effect?.type ?? L("light.tl.solid", en: "solid")
                let cols = (c.effect?.colors?.isEmpty == false ? c.effect!.colors! : c.color.map { [$0] } ?? [])
                if !cols.isEmpty { s += " " + cols.prefix(3).map(hex).joined(separator: "/") }
                s += " \(Int(((c.intensity ?? 1) * 100).rounded()))%"
                if c.strobe != nil { s += " " + L("light.tl.strobe", en: "STROBE") }
                return s
            }.joined(separator: " + ")
            return "\(laneName(lane.group)): \(d)"
        }
        let out: String = strip.map { st in
            st.groups.map { g in
                let cs = g.rows.compactMap { st.color(row: $0, at: t) }
                let n = Double(max(1, cs.count))
                let avg = cs.reduce((0.0, 0.0, 0.0)) { ($0.0 + $1.0 / n, $0.1 + $1.1 / n, $0.2 + $1.2 / n) }
                return "\(laneName(g.name)) " + String(format: "#%02X%02X%02X", Int(avg.0), Int(avg.1), Int(avg.2))
            }.joined(separator: " · ")
        } ?? ""
        let text = (parts.isEmpty ? [L("light.tl.nothing", en: "no cues")] : parts).joined(separator: "  ·  ")
        HStack(alignment: .firstTextBaseline, spacing: Tokens.s2) {
            Text(L("light.tl.at", en: "At {t}", ["t": time(t)])).labelStyle(9.5, color: Tokens.tube).fixedSize()
            Text(text).font(Typo.mono(10)).foregroundStyle(Tokens.text).lineLimit(1).truncationMode(.tail).help(text + (out.isEmpty ? "" : "\n→ " + out))
            Spacer(minLength: 0)
            if let d = deck {
                Button { move(d, t) } label: { Text(moveTitle(d, t)).font(Typo.small).foregroundStyle(Tokens.sign).contentShape(Rectangle()) }
                    .buttonStyle(.plain).fixedSize().layoutPriority(2)
                    .help(L("light.tl.move.help", en: "The deck jumps there, playing or not. Clicking the timeline only shows what the lights do."))
            }
            if !out.isEmpty {
                Text("→ " + out).font(Typo.mono(10)).foregroundStyle(Tokens.muted).lineLimit(1).layoutPriority(1)   // [lightfit] was fixedSize: wider than a narrow column
                    .help(L("light.tl.outHelp", en: "What the lights actually output here (average per group)"))
            }
        }
        .padding(.horizontal, Tokens.s4).padding(.bottom, 4)
        .uiAnchor("light.tl.moment")
    }

    private func hex(_ c: LightShowDoc.RGB) -> String { String(format: "#%02X%02X%02X", Int(c.r), Int(c.g), Int(c.b)) }

    /// [ideas] "  ·  Ideas: Freeze Frame · Unfurl …" (else the first note).
    private func ideasLine(_ doc: LightShowDoc) -> String {
        // [motif] said once: a show without Ideas brings its motif as its first note too, with the reason
        let motif = LightMotif.inNotes(doc.motif, doc.ideas?.picked.isEmpty ?? true ? doc.meta.notes : nil) ? "" : doc.motif.map { "  ·  " + $0.title } ?? ""
        // [seeds] the variation number (Generate keeps it; type it in the sheet to get it back)
        let variation = doc.meta.generator == "summit-autoscript"
            ? doc.meta.seed.map { "  ·  " + L("lv.n", en: "Variation {n}", ["n": String($0)]) } ?? "" : ""
        return variation + motif + ideasPart(doc)
    }

    private func ideasPart(_ doc: LightShowDoc) -> String {
        if let r = doc.ideas, !r.picked.isEmpty {
            return "  ·  " + L("light.tl.ideas", en: "Ideas: {l}",
                               ["l": r.picked.map { L("li.name", en: $0.name) }.joined(separator: " · ")])
        }
        return doc.meta.notes?.first.map { "  ·  " + $0 } ?? ""
    }

    @ViewBuilder private func whyLine(_ doc: LightShowDoc) -> some View {
        let w = doc.seconds(0) >= 0 ? doc : doc
        let sec: LightShowDoc.Section? = picked.flatMap { doc.sections?[safe: $0] }
        // [accents] what the picked section's accent markers got, on its own line (tooltip: lit / left out and why)
        if let rep = doc.accents, let i = picked, let sec, rep.line(i) != nil {
            HStack(spacing: Tokens.s2) {
                LAccentWhy(report: rep, index: i, start: sec.start, end: sec.end)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, Tokens.s4).padding(.bottom, 2)
            .uiAnchor("light.tl.accents")
        }
        // [lightfit] Nothing here is fixed-size: the line used to be wider than its column (title, motif, block chips
        // all fixed) and pushed the whole timeline left over the sidebar. The section title keeps its room first,
        // then the scheme and source, then the motif; the reason takes what is left; blocks fold into "+N".
        HStack(alignment: .firstTextBaseline, spacing: Tokens.s2) {
            Text(L("light.tl.why", en: "Why")).labelStyle(9.5, color: Tokens.tube).fixedSize().layoutPriority(4)
            if let id = doc.meta.track_id { LColorThemeTag(trackId: id).layoutPriority(3) }   // [colorsets] the night's theme: generated or derived
            if let sec {
                Text("\(LightNames.sectionTitle(sec.kind, sec.label)) · \(time(w.seconds(sec.start)))–\(time(w.seconds(sec.end)))")
                    .font(Typo.body(11.5, .medium)).foregroundStyle(LightNames.sectionColor(sec.kind)).lineLimit(1).layoutPriority(4)
                // [schemes] the section's scheme as chips + name (its why in the tooltip)
                if let sp = doc.schemes?.first(where: { $0.start <= sec.start + 1e-6 && sec.start < $0.end }) { LSchemeTag(span: sp).layoutPriority(3) }
                // [fuse] who decided this section and how sure ("Model 84%"; the track-level line in the tooltip)
                if let t = SecfuseWhy.parse(sec.why) {
                    Text(SecfuseWhy.short(t)).font(Typo.label(9)).foregroundStyle(Tokens.tube).lineLimit(1).layoutPriority(3)
                        .help(SecfuseWhy.sentence(t) + (doc.meta.notes?.first(where: { $0.hasPrefix("Sections: ") }).map { "\n" + $0 } ?? ""))
                }
                // [motif] which variation of the track's motif this section plays
                if let m = doc.motif, let i = picked, let v = m.variation(i) {
                    Text(v).font(Typo.small.weight(.medium)).foregroundStyle(Tokens.tube).lineLimit(1).layoutPriority(1)
                        .help(m.explanation + "\n" + EGStrings.clickAbout)   // (the explanation starts with the motif's name)
                        .onTapGesture { EGWindow.shared.open(entry: EGSource.shared?.entry(motif: m.id)?.id) }   // [guide]
                        .onHover { $0 ? NSCursor.pointingHand.push() : NSCursor.pop() }
                }
                Text(sec.why.map { LightMotif.stripped(LSchemeTag.stripped(doc.accents?.stripped($0, picked) ?? $0), doc.motif, picked) } ?? "—").font(Typo.small).foregroundStyle(Tokens.text).lineLimit(compact ? 1 : 2)
                    .frame(maxWidth: 340, alignment: .leading).layoutPriority(2)   // [lightfit] never a sliver: the motif and blocks give way first
                    .help(([picked.flatMap { doc.motif?.variation($0) }, sec.why].compactMap { $0 }).joined(separator: "\n"))   // the motif too, when it had no room
                // [blocks] the blocks shaping this section (each name's tooltip = its reason); what doesn't fit → "+N"
                let blocks = LightBlockLane.within(doc.blocks ?? [], sec.start, sec.end)
                if !blocks.isEmpty { LBlockChips(blocks: blocks) }
            } else if doc.sections?.isEmpty ?? true {
                Text(doc.meta.generator?.hasPrefix("soundswitch") == true
                     ? L("light.tl.ssWhy", en: "Imported from your SoundSwitch script as it was; it has no section analysis.")
                     : (doc.meta.notes?.first ?? "—"))
                    .font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(2)
            } else {
                Text(L("light.tl.whyHint", en: "Click a section to see why it looks the way it does.")
                     + ideasLine(doc))
                    .font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(compact ? 1 : 2)
                    .help(([doc.motif?.explanation].compactMap { $0 } + (doc.ideas?.picked ?? []).map { L("li.why", en: $0.why) }).joined(separator: "\n"))
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Tokens.s4).padding(.bottom, 6)
        .uiAnchor("light.tl.why")
    }

    private func time(_ s: Double) -> String { String(format: "%d:%02d", Int(s) / 60, Int(s) % 60) }
}

/// [lightfit] The blocks shaping a section, as many as fit in one line; the rest fold into a "+N" menu (name: why).
private struct LBlockChips: View {
    let blocks: [LightBlockSpan]

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        ViewThatFits(in: .horizontal) {
            ForEach(Array((0...blocks.count).reversed()), id: \.self) { k in
                HStack(spacing: Tokens.s2) {
                    ForEach(0..<k, id: \.self) { i in
                        Text(Self.name(blocks[i])).font(Typo.label(9)).foregroundStyle(LightBlockLook.color(blocks[i].block))
                            .lineLimit(1).fixedSize().help(blocks[i].why + "\n" + EGStrings.clickAbout)
                            .onTapGesture { EGWindow.shared.open(entry: EGSource.shared?.entry(block: blocks[i].block)?.id) }   // [guide]
                            .onHover { $0 ? NSCursor.pointingHand.push() : NSCursor.pop() }
                    }
                    if k < blocks.count { more(Array(blocks[k...]), all: k == 0) }
                }
            }
        }
    }

    private func more(_ rest: [LightBlockSpan], all: Bool) -> some View {
        // [aklight] native menu, built when it opens
        LMenuButton(items: { rest.map { LMenu.note("\(Self.name($0)): \($0.why)") } }) {
            Text(all ? L("light.tl.blocksN", en: "{n} blocks", ["n": rest.count]) : "+\(rest.count)")
                .font(Typo.label(9)).foregroundStyle(Tokens.muted)
        }
        .fixedSize()
        .help(rest.map { Self.name($0) }.joined(separator: " · "))
    }

    @MainActor static func name(_ b: LightBlockSpan) -> String {
        LightBlockCatalog.shared.info(b.block).map(LightBlockCatalog.name) ?? LightMotionMoves.name(b.block) ?? LightAccentLook.name(b.block)
            ?? b.block.replacingOccurrences(of: "_", with: " ")
    }
}

private extension Array {
    subscript(safe i: Int) -> Element? { indices.contains(i) ? self[i] : nil }
}

private extension Sequence where Element: Hashable {
    func uniqued() -> [Element] { var seen = Set<Element>(); return filter { seen.insert($0).inserted } }
}

/// [aklight] The timeline's empty state, as the AppKit `LKEmptyState` shows it: pick a track, or this track has no show
/// (why, and Generate…). Its first layout was most of the timeline's prebuild pass in SwiftUI.
struct LightTimelineEmpty: Equatable {
    var pick: Bool
    /// The no-show reason (`noShowWhy`); nil when no track is picked.
    var message: String?
}

/// [aklight] SummitUI `EmptyState` for the timeline in AppKit (drawn; the Generate… button an `LKButton`): the glowing
/// symbol, the uppercase title, the message (centred, up to 380 pt) and the action, 12 pt apart, centred in the view.
@MainActor final class LTimelineEmptyView: PKView {
    private var e: LightTimelineEmpty?
    private let button = LKButton(L("light.generate", en: "Generate…"), kind: .primary)
    private let titleFont = PKFont.label(13), msgFont = PKFont.body(12.5)
    /// Nudges measured against the SwiftUI EmptyState (100 % crops).
    static var tune: (title: CGFloat, message: CGFloat, glowA: CGFloat, glowR: CGFloat) = {
        let v = (ProcessInfo.processInfo.environment["LIGHT_TLE_TUNE"] ?? "").split(separator: ",").compactMap { Double($0) }.map { CGFloat($0) }
        return v.count == 4 ? (v[0], v[1], v[2], v[3]) : (0.5, 0.5, 0.6, 15)
    }()

    override init(frame: NSRect) {
        super.init(frame: frame)
        button.action = { let m = LightModel.shared; if let id = m.selectedID { m.askGenerate([id]) } }
        button.isHidden = true
        addSubview(button)
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }

    func set(_ v: LightTimelineEmpty) {
        guard v != e else { return }
        e = v
        button.isHidden = v.pick
        setAccessibilityLabel(title)
        needsLayout = true; needsDisplay = true
    }
    private var title: String {
        e?.pick != false ? L("light.tl.pick", en: "Pick a track on the right to see its show") : L("light.tl.noshow", en: "This track has no light show yet")
    }
    private var message: String {
        e?.pick != false ? L("light.tl.pickMsg", en: "Sections, looks and the reasons behind them appear here.") : (e?.message ?? "")
    }
    private var msgAttr: NSAttributedString {
        let p = NSMutableParagraphStyle(); p.alignment = .center
        return NSAttributedString(string: message, attributes: [.font: msgFont, .foregroundColor: PKColor.muted, .paragraphStyle: p])
    }
    private var msgW: CGFloat { min(380, max(0, bounds.width - 64)) }
    private var msgH: CGFloat { message.isEmpty ? 0 : ceil(msgAttr.boundingRect(with: CGSize(width: msgW, height: 1000), options: [.usesLineFragmentOrigin]).height) }
    private var iconH: CGFloat { PKFont.symbol("timeline.selection", 26, .light)?.size.height ?? 26 }
    /// The column's top (y of the icon).
    private var top: CGFloat {
        let hasMsg = !message.isEmpty, act = !button.isHidden
        let total = iconH + 12 + PKFont.lineHeight(titleFont) + (hasMsg ? 12 + msgH : 0) + (act ? 12 + 4 + 28 : 0)
        return ((bounds.height - total) / 2).rounded()
    }

    override func layout() {
        super.layout()
        guard !button.isHidden else { return }
        let y = top + iconH + 12 + PKFont.lineHeight(titleFont) + (message.isEmpty ? 0 : 12 + msgH) + 12 + 4
        let bw = button.width
        button.frame = CGRect(x: ((bounds.width - bw) / 2).rounded(), y: y, width: bw, height: 28)
    }

    override func draw(_ r: NSRect) {
        guard e != nil else { return }
        let W = bounds.width
        var y = top
        NSGraphicsContext.saveGraphicsState()
        let sh = NSShadow(); sh.shadowColor = PKColor.sign.withAlphaComponent(Self.tune.glowA); sh.shadowBlurRadius = Self.tune.glowR; sh.shadowOffset = .zero; sh.set()
        // On the device-pixel grid (PKDraw rounds to whole points); measured: SwiftUI draws it 0.5 pt lower.
        let sc = window?.backingScaleFactor ?? 2
        func px(_ v: CGFloat) -> CGFloat { (v * sc).rounded() / sc }
        if let img = PKFont.symbol("timeline.selection", 26, .light) {
            let s = img.size
            PKDraw.tinted(img, PKColor.sign).draw(in: CGRect(x: px((W - s.width) / 2), y: px(y + (iconH - s.height) / 2 + 0.5), width: s.width, height: s.height))
        }
        NSGraphicsContext.restoreGraphicsState()
        y += iconH + 12
        let t = title.uppercased(), th = PKFont.lineHeight(titleFont)
        let tw = PKFont.width(t, titleFont, kern: 1.6)
        NSAttributedString(string: t, attributes: PKFont.attrs(titleFont, kern: 1.6, color: PKColor.tube))
            .draw(with: CGRect(x: ((W - tw) / 2).rounded(), y: px(y + Self.tune.title), width: 10_000, height: th), options: [.usesLineFragmentOrigin])
        y += th + 12
        if !message.isEmpty {
            msgAttr.draw(with: CGRect(x: ((W - msgW) / 2).rounded(), y: y + Self.tune.message, width: msgW, height: msgH + 4), options: [.usesLineFragmentOrigin])
        }
    }
}
