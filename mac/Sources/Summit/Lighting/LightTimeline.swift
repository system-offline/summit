import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

/// A saved show, decoded for the timeline (schema v1, perform/LIGHTING.md). Unknown fields ignored.
struct LightShowDoc: Decodable, Sendable {
    struct RGB: Decodable, Sendable { var r: Double = 0; var g: Double = 0; var b: Double = 0 }
    struct Meta: Decodable, Sendable {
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
    struct Effect: Decodable, Sendable { var type: String; var colors: [RGB]? }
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

    /// Show time unit → track seconds.
    func seconds(_ x: Double) -> Double {
        if timebase == "beats" {
            let bpm = (meta.bpm ?? 0) > 0 ? meta.bpm! : 120
            return (meta.beat_offset_ms ?? 0) / 1000 + x * 60 / bpm
        }
        return x / 1000
    }

    var duration: Double {
        if let d = meta.duration_ms, d > 0 { return d / 1000 }
        let ends = (sections ?? []).map { seconds($0.end) } + (tracks ?? []).flatMap { $0.cues.map { seconds($0.end) } }
        return max(1, ends.max() ?? 1)
    }
}

/// The "why" view: a show's sections (with the auto-scripter's reasons) and looks per fixture group on a time
/// axis. Click jumps the deck holding the track there; otherwise click picks a section and shows why.
struct LightTimeline: View {
    var compact: Bool
    @Environment(LibraryStore.self) private var library
    @State private var doc: LightShowDoc?
    @State private var loadedKey = ""
    @State private var picked: Int?
    @State private var hoverX: CGFloat?
    private var m: LightModel { LightModel.shared }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            header
            if let id = m.selectedID, let doc {
                lanes(doc, id: id)
                whyLine(doc)
            } else {
                EmptyState(m.selectedID == nil ? L("light.tl.pick", en: "Pick a track on the right to see its show", ja: "右の曲を選ぶとショーが表示されます")
                                               : L("light.tl.noshow", en: "This track has no light show yet", ja: "この曲にはまだライトショーがありません"),
                           symbol: "timeline.selection",
                           message: m.selectedID == nil ? L("light.tl.pickMsg", en: "Sections, looks and the reasons behind them appear here.", ja: "セクション・ルック・その理由がここに表示されます。")
                                                        : noShowWhy(m.selectedID!),
                           actionTitle: m.selectedID == nil ? nil : L("light.generate", en: "Generate…", ja: "生成…")) {
                    if let id = m.selectedID { m.askGenerate([id]) }
                }
                .frame(maxHeight: .infinity)
            }
        }
        .task(id: "\(m.selectedID ?? "")#\(m.showsRevision)") { await load() }
    }

    /// Why the selected track has no show: its SoundSwitch import error, how its script was matched, or what to do.
    private func noShowWhy(_ id: String) -> String {
        if let e = m.importErrors[id] {
            return L("light.tl.ssFailed", en: "SoundSwitch import failed: {e}. Generate one instead, or try Use SoundSwitch Script again.",
                     ja: "SoundSwitch の取り込みに失敗しました：{e}。代わりに生成するか、もう一度お試しください。", ["e": e])
        }
        if let how = m.ssMatch[id] {
            let by: String = switch how {
            case "path": L("light.match.path", en: "the same file path", ja: "同じファイルパス")
            case "file": L("light.match.file", en: "the same file name", ja: "同じファイル名")
            default: L("light.match.title", en: "artist and title (no path match)", ja: "アーティスト名と曲名（パス一致なし）")
            }
            return L("light.tl.ssWaiting", en: "SoundSwitch has a script for this track (matched by {by}), not imported yet. Import it from the Light shows tab.",
                     ja: "SoundSwitch にこの曲のスクリプトがあります（{by}で一致）。未取り込みです。ライトショーのタブから取り込めます。", ["by": by])
        }
        return L("light.tl.noshowMsg", en: "Generate one, or tracks without a show get an autoloop that follows the beat.",
                 ja: "生成するか、ショーのない曲はビートに合わせた自動ループで照らされます。")
    }

    private func load() async {
        picked = nil
        guard let id = m.selectedID else { doc = nil; return }
        let d: LightShowDoc? = await Task.detached(priority: .userInitiated) {
            guard let s = Lighting.showJSON(trackId: id) else { return nil }
            return try? JSONDecoder().decode(LightShowDoc.self, from: Data(s.utf8))
        }.value
        guard m.selectedID == id else { return }
        doc = d
    }

    private var deck: Int? { m.selectedID.flatMap { PerformModel.shared.trackIDs.firstIndex(of: $0) } }

    private var header: some View {
        HStack(spacing: Tokens.s2) {
            Text(L("light.tl.title", en: "Show", ja: "ショー")).labelStyle(10.5, color: Tokens.text)
            if let id = m.selectedID, let t = library.track(id: id) {
                Text(t.title).font(Typo.body(12, .medium)).foregroundStyle(Tokens.hi).lineLimit(1)
                Text(LightNames.state(m.shows[id], available: m.ssAvailable.contains(id))).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1)
                if let doc, let bpm = doc.meta.bpm, bpm > 0 {
                    Text(String(format: "%.1f BPM", bpm)).font(Typo.mono(10)).foregroundStyle(Tokens.faint)
                }
            }
            Spacer()
            if m.selectedID != nil {
                Text(deck.map { L("light.tl.seek", en: "Click to jump deck {d}", ja: "クリックでデッキ {d} を移動", ["d": performDeckLetter($0)]) }
                     ?? L("light.tl.load", en: "Load it on a deck to click-seek", ja: "デッキにロードするとクリックで移動できます"))
                    .font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1)
            }
            if let id = m.selectedID, m.shows[id] != nil {
                Button { m.askGenerate([id]) } label: { Text(L("light.regen", en: "Regenerate…", ja: "再生成…")) }
                    .buttonStyle(FlatButtonStyle(.ghost, compact: true)).fixedSize()
            }
        }
        .padding(.horizontal, Tokens.s4)
        .frame(height: 30)
    }

    private struct LaneSpec { var label: String; var group: String? }

    @ViewBuilder private func lanes(_ doc: LightShowDoc, id: String) -> some View {
        let groups = (doc.tracks ?? []).map(\.group)
        let specs = [LaneSpec(label: L("light.tl.sections", en: "Sections", ja: "セクション"), group: nil)]
            + ["wedges", "bars", "all"].filter(groups.contains).map { LaneSpec(label: laneName($0), group: $0) }
            + groups.filter { !["wedges", "bars", "all"].contains($0) }.uniqued().prefix(3).map { LaneSpec(label: $0, group: $0) }
        let dur = doc.duration
        HStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 2) {
                ForEach(specs.indices, id: \.self) { i in
                    Text(specs[i].label).font(Typo.label(9)).foregroundStyle(Tokens.faint).lineLimit(1)
                        .frame(maxHeight: .infinity, alignment: .center)
                }
            }
            .frame(width: 64, alignment: .leading)
            GeometryReader { g in
                let w = g.size.width, h = g.size.height
                let laneH = (h - CGFloat(specs.count - 1) * 2) / CGFloat(specs.count)
                ZStack(alignment: .topLeading) {
                    Canvas { ctx, size in
                        for (i, s) in specs.enumerated() {
                            let y = CGFloat(i) * (laneH + 2)
                            if let grp = s.group {
                                drawLane(ctx, doc: doc, group: grp, y: y, h: laneH, w: w, dur: dur)
                            } else {
                                drawSections(ctx, doc: doc, y: y, h: laneH, w: w, dur: dur)
                            }
                        }
                        if let p = picked, let sec = doc.sections?[safe: p] {
                            let x0 = CGFloat(doc.seconds(sec.start) / dur) * w, x1 = CGFloat(doc.seconds(sec.end) / dur) * w
                            ctx.stroke(Path(CGRect(x: x0, y: 0.5, width: max(1, x1 - x0), height: size.height - 1)), with: .color(Tokens.hi), lineWidth: 1)
                        }
                    }
                    if let x = hoverX {
                        Rectangle().fill(Tokens.text.opacity(0.35)).frame(width: 1, height: h).offset(x: x)
                    }
                    if let d = deck {
                        TimelineView(.animation(minimumInterval: 1.0 / 30)) { _ in
                            let pos = PerformModel.shared.playhead[d]
                            Rectangle().fill(performDeckColor(d)).frame(width: 2, height: h)
                                .shadow(color: performDeckColor(d), radius: 3)
                                .offset(x: CGFloat(pos / dur) * w - 1)
                        }
                        .allowsHitTesting(false)
                    }
                }
                .contentShape(Rectangle())
                .onContinuousHover { ph in
                    if case .active(let p) = ph { hoverX = p.x } else { hoverX = nil }
                }
                .gesture(SpatialTapGesture().onEnded { e in
                    let t = Double(e.location.x / max(1, w)) * dur
                    picked = doc.sections?.firstIndex { doc.seconds($0.start) <= t && t < doc.seconds($0.end) }
                    if let d = deck { PerformModel.shared.send(.seek(deck: d, seconds: max(0, t))) }
                })
            }
        }
        .padding(.horizontal, Tokens.s4).padding(.vertical, 4)
        .frame(maxHeight: .infinity)
    }

    private func laneName(_ g: String) -> String {
        switch g {
        case "wedges": L("light.tl.wedges", en: "Wedges", ja: "ウェッジ")
        case "bars": L("light.tl.bars", en: "Bars", ja: "バー")
        case "all": L("light.tl.accents", en: "Accents", ja: "アクセント")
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
            if x1 - x0 > 34 {
                let t = ctx.resolve(Text(LightNames.sectionTitle(s.kind, s.label)).font(Typo.label(9)).foregroundColor(Tokens.hi))
                ctx.draw(t, at: CGPoint(x: x0 + 4, y: y + 2), anchor: .topLeading)
            }
        }
    }

    private func drawLane(_ ctx: GraphicsContext, doc: LightShowDoc, group: String, y: CGFloat, h: CGFloat, w: CGFloat, dur: Double) {
        ctx.fill(Path(CGRect(x: 0, y: y, width: w, height: h)), with: .color(Color.black.opacity(0.35)))
        for lane in doc.tracks ?? [] where lane.group == group {
            for c in lane.cues {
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
    @ViewBuilder private func whyLine(_ doc: LightShowDoc) -> some View {
        let w = doc.seconds(0) >= 0 ? doc : doc
        let sec: LightShowDoc.Section? = picked.flatMap { doc.sections?[safe: $0] }
        HStack(alignment: .firstTextBaseline, spacing: Tokens.s2) {
            Text(L("light.tl.why", en: "Why", ja: "理由")).labelStyle(9.5, color: Tokens.tube)
            if let sec {
                Text("\(LightNames.sectionTitle(sec.kind, sec.label)) · \(time(w.seconds(sec.start)))–\(time(w.seconds(sec.end)))")
                    .font(Typo.body(11.5, .medium)).foregroundStyle(LightNames.sectionColor(sec.kind)).fixedSize()
                Text(sec.why ?? "—").font(Typo.small).foregroundStyle(Tokens.text).lineLimit(compact ? 1 : 2)
            } else if doc.sections?.isEmpty ?? true {
                Text(doc.meta.generator?.hasPrefix("soundswitch") == true
                     ? L("light.tl.ssWhy", en: "Imported from your SoundSwitch script as it was; it has no section analysis.",
                         ja: "SoundSwitch のスクリプトをそのまま取り込みました。セクション解析はありません。")
                     : (doc.meta.notes?.first ?? "—"))
                    .font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(2)
            } else {
                Text(L("light.tl.whyHint", en: "Click a section to see why it looks the way it does.", ja: "セクションをクリックすると、そのルックの理由が表示されます。")
                     + (doc.meta.notes?.first.map { "  ·  " + $0 } ?? ""))
                    .font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(compact ? 1 : 2)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Tokens.s4).padding(.bottom, 6)
    }

    private func time(_ s: Double) -> String { String(format: "%d:%02d", Int(s) / 60, Int(s) % 60) }
}

private extension Array {
    subscript(safe i: Int) -> Element? { indices.contains(i) ? self[i] : nil }
}

private extension Sequence where Element: Hashable {
    func uniqued() -> [Element] { var seen = Set<Element>(); return filter { seen.insert($0).inserted } }
}
