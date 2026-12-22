import PerformEngine
import SummitUI
import SwiftUI

// [breakdown] The song breakdown (perform/BREAKDOWN.md) in the Grid & Cue editor: one lane under the overview, the whole song on the
// overview's own time axis, with
// the tension curve (how strongly each bar leans on the next drop or chorus) and what changes where: the low end or
// the kick coming in or out, a lift, a pull-back, a fill, a stop, the second hit. Read through `breakdown.get`, which
// analyses the track on its first read (~0.3 s after the decode) and stores it. Hover for the words, click to jump.

struct BDBar: Decodable, Hashable {
    var t: Double
    var energy: Double
    var low: Double
    var tension: Double
    var toPeak: Int?
}

struct BDMoment: Decodable, Hashable {
    var kind: String
    var t: Double
    var end: Double
    var bar: Int
    var size: Double
    var onSection: Bool
}

struct BDBreakdown: Decodable, Hashable {
    var version: Int
    var bpm: Double
    var bars: [BDBar]
    var moments: [BDMoment]
}

struct BDResult: Decodable {
    var breakdown: BDBreakdown?
    var status: String
    var error: String?
}

@MainActor @Observable
final class BreakdownModel {
    enum Phase: Equatable { case idle, loading, ready, failed(String) }
    private(set) var phase: Phase = .idle
    private(set) var data: BDBreakdown?
    @ObservationIgnored private var loadedFor: Int64 = 0

    /// Off the main thread. Asked again after every grid or section change: a breakdown that still fits comes
    /// straight from the database.
    func load(core: SummitCore, trackID: Int64) {
        guard trackID != 0, phase != .loading else { return }
        if data == nil || loadedFor != trackID { phase = .loading; data = nil }
        loadedFor = trackID
        Task.detached {
            let r = Result { try core.call("breakdown.get", ["id": CoreJSON.int(trackID)], as: BDResult.self) }
            await MainActor.run {
                guard self.loadedFor == trackID else { return }
                switch r {
                case .success(let v):
                    self.data = v.breakdown
                    self.phase = v.breakdown != nil ? .ready : .failed(v.error ?? BDS.failed)
                case .failure(let e): self.phase = .failed("\(e)")
                }
            }
        }
    }
}

struct BDLane: View {
    @Bindable var model: GridEditorModel
    @Bindable var breakdown: BreakdownModel
    @State private var hoverX: CGFloat?

    static let height: CGFloat = 30

    var body: some View {
        GeometryReader { geo in
            let w = max(geo.size.width, 1)
            let t0 = 0.0, t1 = max(model.duration, 1)
            let pxPerSec = w / t1
            let x: (Double) -> CGFloat = { CGFloat(($0 - t0) * pxPerSec) }
            Canvas { ctx, size in
                guard let d = breakdown.data, let first = d.bars.first else { return }
                let h = size.height
                // tension: a filled curve, one step a bar
                var p = Path()
                p.move(to: CGPoint(x: x(first.t), y: h))
                for (i, b) in d.bars.enumerated() {
                    let end = i + 1 < d.bars.count ? d.bars[i + 1].t : b.t + 240 / max(d.bpm, 1)
                    let y = h - CGFloat(b.tension) * (h - 2)
                    p.addLine(to: CGPoint(x: x(b.t), y: y))
                    p.addLine(to: CGPoint(x: x(end), y: y))
                    if i + 1 == d.bars.count { p.addLine(to: CGPoint(x: x(end), y: h)) }
                }
                p.closeSubpath()
                ctx.fill(p, with: .color(Tokens.accent.opacity(0.28)))
                // moments: a line where it lands, a bar for a stretch, the words when they fit
                var free: CGFloat = -1
                for m in d.moments where m.end >= t0 - 8 && m.t <= t1 {
                    let px = x(m.end)
                    let hot = hoverX.map { abs($0 - px) <= 7 } ?? false
                    if m.end > m.t {
                        ctx.fill(Path(CGRect(x: x(m.t), y: h - 3, width: max(2, px - x(m.t)), height: 3)), with: .color(Tokens.text.opacity(0.45)))
                    }
                    let words = ctx.resolve(Text(BDS.label(m.kind)).font(Typo.small).foregroundColor(hot ? Tokens.hi : Tokens.muted))
                    let ww = words.measure(in: CGSize(width: 200, height: h)).width
                    let fits = px + 4 >= free && px + 4 + ww <= size.width
                    // a line without words stays under the words next to it
                    let top: CGFloat = fits || hot ? 0 : 16
                    ctx.fill(Path(CGRect(x: px - 0.5, y: top, width: hot ? 2 : 1, height: h - top)), with: .color(Tokens.hi.opacity(0.35 + 0.6 * m.size)))
                    if fits {
                        ctx.draw(words, at: CGPoint(x: px + 4, y: 8), anchor: .leading)
                        free = px + 4 + ww + 6
                    }
                }
            }
            .background(Tokens.panel)
            .contentShape(Rectangle())
            .onContinuousHover { ph in
                if case .active(let p) = ph { hoverX = p.x } else { hoverX = nil }
            }
            .onTapGesture { p in
                let near = breakdown.data?.moments.min { abs(x($0.end) - p.x) < abs(x($1.end) - p.x) }
                if let m = near, abs(x(m.end) - p.x) <= 7 { model.seek(m.end) } else { model.seek(Double(p.x) / pxPerSec) }
            }
            .overlay(alignment: .topLeading) {
                if let hx = hoverX, let line = BDS.readout(breakdown.data, at: t0 + Double(hx) / pxPerSec, within: 7 / pxPerSec) {
                    Text(line).font(Typo.small).foregroundStyle(Tokens.hi).lineLimit(1).fixedSize()
                        .padding(.horizontal, 6).padding(.vertical, 3)
                        .background(Tokens.bg.opacity(0.94))
                        .overlay(Rectangle().strokeBorder(Tokens.line, lineWidth: 1))
                        .alignmentGuide(.leading) { d in -min(max(hx - d.width / 2, 2), w - d.width - 2) }
                        .offset(y: BDLane.height + 2)
                        .allowsHitTesting(false)
                }
            }
            .overlay(alignment: .leading) {
                switch breakdown.phase {
                case .loading: Text(BDS.finding).font(Typo.small).foregroundStyle(Tokens.muted).padding(.leading, Tokens.s4)
                case .failed(let e): Text(e).font(Typo.small).foregroundStyle(Tokens.danger).lineLimit(1).padding(.leading, Tokens.s4)
                default: EmptyView()
                }
            }
            .accessibilityLabel(BDS.title)
        }
        .frame(height: Self.height)
        .zIndex(1)   // the hover line hangs over the waveform below
        .help(BDS.laneHelp)
        .uiAnchor("ge.breakdown")
    }
}

@MainActor
enum BDS {
    static var title: String { L("ge.bd.title", en: "Breakdown") }
    static var finding: String { L("ge.bd.finding", en: "Working out what changes where…") }
    static var failed: String { L("ge.bd.failed", en: "No breakdown for this track") }
    static var laneHelp: String { L("ge.bd.help", en: "What changes where. The filled curve is the tension: it climbs towards the next drop or chorus and lets go on it. Click a line to jump there.") }

    static func label(_ kind: String) -> String {
        switch kind {
        case "low_in": L("ge.bd.lowIn", en: "low end in")
        case "low_out": L("ge.bd.lowOut", en: "low end out")
        case "kick_in": L("ge.bd.kickIn", en: "kick in")
        case "kick_out": L("ge.bd.kickOut", en: "kick out")
        case "lift": L("ge.bd.lift", en: "lift")
        case "fall": L("ge.bd.fall", en: "fall")
        case "pull_back": L("ge.bd.pullBack", en: "pull-back")
        case "fill": L("ge.bd.fill", en: "fill")
        case "stop": L("ge.bd.stop", en: "stop")
        case "second_hit": L("ge.bd.secondHit", en: "second hit")
        default: kind.replacingOccurrences(of: "_", with: " ")
        }
    }

    /// The hover line: everything landing within `within` seconds of `t`, else the bar and what it leans on.
    static func readout(_ d: BDBreakdown?, at t: Double, within: Double) -> String? {
        guard let d, let i = d.bars.lastIndex(where: { $0.t <= t }) else { return nil }
        let near = d.moments.filter { abs($0.end - t) <= within }
        let bar = L("ge.bd.bar", en: "bar {n}", ["n": (near.first?.bar ?? i) + 1])
        if !near.isEmpty { return ([bar] + near.map { label($0.kind) }).joined(separator: " · ") }
        guard let k = d.bars[i].toPeak else { return bar }
        let lean = k == 0 ? L("ge.bd.now", en: "drop or chorus starts here")
            : k == 1 ? L("ge.bd.one", en: "1 bar to the next drop or chorus") : L("ge.bd.bars", en: "{k} bars to the next drop or chorus", ["k": k])
        return bar + " · " + lean
    }
}
