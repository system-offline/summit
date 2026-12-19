import AppKit
import PerformEngine
import SummitUI
import SwiftUI

// [accents] Accent markers (perform/ACCENTS.md): song-specific moments that are not the beat — off-beat synth
// stabs, impacts, dead stops, the last hit of a snare roll, sub drops, stutters, a recurring signature sound.
// Found by summit_analysis::accents and read through `accents.get` (lazy: the first read of a track analyses it,
// ~0.3 s after the decode). Shown in the Grid & Cue editor as a lane of ticks under the waveform, coloured by
// kind, with a legend, a hover read-out and the track's "Signature" line; on the Perform waveforms only when the
// accent button next to the zoom buttons is on.

struct AMAccent: Decodable, Hashable {
    var tMs: Double
    var durMs: Double
    var kind: String
    var strength: Double
    var confidence: Double
    var beatPhase: Double
    var offbeat: Bool
    var beat: Double
    var band: String
    var pitchClass: Int?
    var group: String?
    var sectionIdx: Int
    var leadMs: Double?
    var t: Double { tMs / 1000 }
}

struct AMSignature: Decodable, Hashable {
    var group: String
    var kind: String
    var count: Int
    var label: String
    var offbeatShare: Double
    var barPattern: String
}

struct AMSummary: Decodable, Hashable {
    var signature: [AMSignature]
    var counts: [String: Int]
    var line: String
}

struct AMAccents: Decodable, Hashable {
    var version: Int
    var stemsUsed: Bool
    var elapsedMs: Double
    var accents: [AMAccent]
    var summary: AMSummary
}

struct AMResult: Decodable {
    var accents: AMAccents?
    var status: String
    var error: String?
}

struct AMKind: Decodable, Hashable {
    var kind: String
    var label: String
    var labelJa: String
    var color: String
    var implemented: Bool
    var use: String
}

/// The taxonomy (labels and colours by kind), read once from `accents.kinds`.
@MainActor
enum AMKinds {
    private static var cache: [String: AMKind] = [:]
    static func load(_ core: SummitCore) {
        guard cache.isEmpty, let k = try? core.call("accents.kinds", as: [AMKind].self) else { return }
        cache = Dictionary(k.map { ($0.kind, $0) }, uniquingKeysWith: { a, _ in a })
    }
    static func color(_ kind: String) -> Color { GEColors.hex(cache[kind]?.color) ?? Tokens.muted }
    static func rgb(_ kind: String) -> SIMD3<Float> {
        guard let s = cache[kind]?.color, s.hasPrefix("#"), let v = UInt32(s.dropFirst(), radix: 16) else { return SIMD3(0.7, 0.7, 0.7) }
        return SIMD3(Float((v >> 16) & 0xFF) / 255, Float((v >> 8) & 0xFF) / 255, Float(v & 0xFF) / 255)
    }
    static func label(_ kind: String) -> String {
        guard let k = cache[kind] else { return kind.replacingOccurrences(of: "_", with: " ") }
        return Localizer.shared.lang == .ja ? k.labelJa : k.label
    }
    static func use(_ kind: String) -> String { cache[kind]?.use ?? "" }
}

/// One track's accents for the editor.
@MainActor @Observable
final class AccentMarkersModel {
    enum Phase: Equatable { case idle, loading, ready, failed(String) }
    private(set) var phase: Phase = .idle
    private(set) var data: AMAccents?
    /// Kinds the user has switched off in the legend (remembered).
    var hidden: Set<String> = Set((UserDefaults.standard.string(forKey: "summit.accents.hiddenKinds") ?? "").split(separator: ",").map(String.init)) {
        didSet { UserDefaults.standard.set(hidden.sorted().joined(separator: ","), forKey: "summit.accents.hiddenKinds") }
    }
    /// The lane is shown (remembered).
    var show: Bool = UserDefaults.standard.object(forKey: "summit.accents.editorShow") as? Bool ?? true {
        didSet { UserDefaults.standard.set(show, forKey: "summit.accents.editorShow") }
    }
    var hover: AMAccent?
    @ObservationIgnored private var loadedFor: Int64 = 0

    var visible: [AMAccent] { (data?.accents ?? []).filter { !hidden.contains($0.kind) } }

    /// Kinds in this track, most frequent first.
    var kindCounts: [(kind: String, count: Int)] {
        (data?.summary.counts ?? [:]).map { (kind: $0.key, count: $0.value) }.sorted { $0.count != $1.count ? $0.count > $1.count : $0.kind < $1.kind }
    }

    func groupCount(_ g: String?) -> Int? { g.flatMap { g in data?.summary.signature.first { $0.group == g }?.count } }

    /// Read the track's accents (analysing it first if it has none: off the main thread). `again` forces a re-run.
    func load(core: SummitCore, trackID: Int64, again: Bool = false) {
        guard trackID != 0, phase != .loading else { return }
        AMKinds.load(core)
        if data == nil || again || loadedFor != trackID { phase = .loading }
        loadedFor = trackID
        Task.detached {
            if again {
                _ = try? core.call("analysis.run_now", ["id": CoreJSON.int(trackID), "kinds": CoreJSON.array([.string("accents")])], as: CoreJSON.self)
            }
            let r = Result { try core.call("accents.get", ["id": CoreJSON.int(trackID)], as: AMResult.self) }
            await MainActor.run {
                guard self.loadedFor == trackID else { return }
                switch r {
                case .success(let v):
                    self.data = v.accents
                    self.phase = v.accents != nil ? .ready : .failed(v.error ?? AMS.failed)
                case .failure(let e):
                    self.phase = .failed("\(e)")
                }
            }
        }
    }
}

// MARK: - the lane under the editor's waveform

/// Ticks for the accents in view: height = strength, opacity = confidence, a cap on off-beat ones, a bar for the
/// accent's length and a ramp for a lead-in (riser, swell, roll). Hover for the details; click to jump there.
struct AMLane: View {
    @Bindable var model: GridEditorModel
    @Bindable var accents: AccentMarkersModel
    @State private var hoverX: CGFloat?

    static let height: CGFloat = 26

    var body: some View {
        GeometryReader { geo in
            let w = max(geo.size.width, 1)
            let pxPerSec = w / model.span
            let t0 = model.viewStart, t1 = model.viewStart + model.span
            let x: (Double) -> CGFloat = { CGFloat(($0 - t0) * pxPerSec) }
            let list = accents.visible
            Canvas { ctx, size in
                let h = size.height
                for a in list {
                    let lead = (a.leadMs ?? 0) / 1000
                    guard a.t + a.durMs / 1000 >= t0, a.t - lead <= t1 else { continue }
                    let col = AMKinds.color(a.kind)
                    let o = 0.35 + 0.65 * a.confidence
                    let hot = accents.hover == a
                    let px = x(a.t)
                    if lead > 0 {   // the lead-in: a ramp up to the landing
                        var p = Path()
                        p.move(to: CGPoint(x: x(a.t - lead), y: h - 1)); p.addLine(to: CGPoint(x: px, y: 3)); p.addLine(to: CGPoint(x: px, y: h - 1)); p.closeSubpath()
                        ctx.fill(p, with: .color(col.opacity(0.18 * o)))
                    }
                    if a.durMs > 0 {
                        ctx.fill(Path(CGRect(x: px, y: h - 4, width: max(2, x(a.t + a.durMs / 1000) - px), height: 3)), with: .color(col.opacity(0.5 * o)))
                    }
                    let th = 6 + CGFloat(a.strength) * (h - 10)
                    ctx.fill(Path(CGRect(x: px - 1, y: h - th, width: hot ? 3 : 2, height: th)), with: .color(col.opacity(hot ? 1 : o)))
                    if a.offbeat {
                        ctx.fill(Path(CGRect(x: px - 3, y: h - th - 1, width: 6, height: 3)), with: .color(col.opacity(hot ? 1 : o)))
                    }
                    if let g = a.group, pxPerSec > 60 {
                        ctx.draw(Text(g).font(Typo.mono(8.5)).foregroundColor(col.opacity(0.9)), at: CGPoint(x: px + 4, y: 6), anchor: .leading)
                    }
                }
            }
            .background(Tokens.panel)
            .contentShape(Rectangle())
            .onContinuousHover { ph in
                switch ph {
                case .active(let p):
                    hoverX = p.x
                    let near = list.min { abs(x($0.t) - p.x) < abs(x($1.t) - p.x) }
                    accents.hover = near.flatMap { abs(x($0.t) - p.x) <= 7 ? $0 : nil }
                case .ended:
                    hoverX = nil
                    accents.hover = nil
                }
            }
            .onTapGesture { p in
                if let a = accents.hover { model.seek(a.t) } else { model.seek(t0 + Double(p.x) / pxPerSec) }
            }
            .overlay(alignment: .topLeading) {
                if let a = accents.hover, let hx = hoverX {
                    Text(AMS.readout(a, groupCount: accents.groupCount(a.group)))
                        .font(Typo.small).foregroundStyle(Tokens.hi).lineLimit(1).fixedSize()
                        .padding(.horizontal, 6).padding(.vertical, 3)
                        .background(Tokens.bg.opacity(0.94))
                        .overlay(Rectangle().strokeBorder(AMKinds.color(a.kind).opacity(0.7), lineWidth: 1))
                        .alignmentGuide(.leading) { d in -min(max(hx - d.width / 2, 2), w - d.width - 2) }
                        .offset(y: -24)
                        .allowsHitTesting(false)
                }
            }
            .accessibilityLabel(AMS.title)
        }
        .frame(height: AMLane.height)
        .help(AMS.laneHelp)
    }
}

/// Faint lines up into the waveform for the accents in view (never takes clicks).
struct AMWaveTicks: View {
    @Bindable var model: GridEditorModel
    @Bindable var accents: AccentMarkersModel

    var body: some View {
        Canvas { ctx, size in
            let pxPerSec = max(size.width, 1) / model.span
            let t0 = model.viewStart, t1 = model.viewStart + model.span
            for a in accents.visible where a.t >= t0 && a.t <= t1 {
                let px = CGFloat((a.t - t0) * pxPerSec)
                let hot = accents.hover == a
                let hh = hot ? size.height : size.height * 0.22
                ctx.fill(Path(CGRect(x: px - 0.5, y: size.height - hh, width: hot ? 1.5 : 1, height: hh)),
                         with: .color(AMKinds.color(a.kind).opacity(hot ? 0.9 : 0.25 + 0.45 * a.confidence)))
            }
        }
        .allowsHitTesting(false)
    }
}

/// The row under the lane: show / hide, the track's signature line, and the legend (click a kind to hide it).
struct AMLegendBar: View {
    @Bindable var model: GridEditorModel
    @Bindable var accents: AccentMarkersModel

    var body: some View {
        HStack(spacing: Tokens.s2) {
            IconButton(accents.show ? "eye" : "eye.slash", size: 11, active: accents.show, help: accents.show ? AMS.hide : AMS.showHelp) { accents.show.toggle() }
            Text(AMS.title).labelStyle().lineLimit(1).fixedSize()
            switch accents.phase {
            case .idle, .loading:
                ProgressView().controlSize(.small)
                Text(AMS.finding).font(Typo.small).foregroundStyle(Tokens.muted)
                Spacer(minLength: 0)
            case .failed(let e):
                Text(e).font(Typo.small).foregroundStyle(Tokens.danger).lineLimit(1)
                Spacer(minLength: 0)
            case .ready:
                Text(AMS.line(accents.data)).font(Typo.small).foregroundStyle(Tokens.text).lineLimit(1).truncationMode(.tail)
                    .help(AMS.lineHelp(accents.data))
                Spacer(minLength: Tokens.s2)
                if accents.show {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 10) {
                            ForEach(accents.kindCounts, id: \.kind) { k in
                                let off = accents.hidden.contains(k.kind)
                                Button {
                                    if off { accents.hidden.remove(k.kind) } else { accents.hidden.insert(k.kind) }
                                } label: {
                                    HStack(spacing: 4) {
                                        Rectangle().fill(AMKinds.color(k.kind)).frame(width: 3, height: 11)
                                        Text("\(AMKinds.label(k.kind)) \(k.count)").font(Typo.small).foregroundStyle(off ? Tokens.faint : Tokens.muted)
                                            .strikethrough(off)
                                    }
                                    .opacity(off ? 0.5 : 1)
                                    .contentShape(Rectangle())
                                }
                                .buttonStyle(.plain)
                                .help(AMS.kindHelp(k.kind, off: off))
                            }
                        }
                    }
                    .frame(minWidth: 220, maxWidth: 470)
                    .layoutPriority(1)
                    .fixedSize(horizontal: false, vertical: true)
                }
            }
            IconButton("arrow.clockwise", size: 10, help: AMS.again) { accents.load(core: model.core, trackID: model.trackID, again: true) }
                .disabled(accents.phase == .loading)
        }
        .padding(.horizontal, Tokens.s4)
        .frame(height: 26)
    }
}

// MARK: - Perform: ticks on the zoomed deck waveforms (off unless toggled)

struct PerformAccentTick: Sendable {
    var t: Double
    var rgb: SIMD3<Float>
    var alpha: Float
}

/// Accents of the tracks on the decks, for the Perform waveforms. Nothing is read (or analysed) while the toggle
/// is off.
@MainActor
final class PerformAccentStore {
    static let shared = PerformAccentStore()
    static let key = "summit.accents.performShow"
    private(set) var enabled = UserDefaults.standard.bool(forKey: PerformAccentStore.key)
    private var byUID: [String: [PerformAccentTick]] = [:]
    private var loading: Set<String> = []
    /// Changes whenever what would be drawn changes (part of the waveform's redraw signature).
    private(set) var gen = 0

    func setEnabled(_ on: Bool) {
        enabled = on
        UserDefaults.standard.set(on, forKey: PerformAccentStore.key)
        gen += 1
    }

    /// The ticks for a deck's track, or nil while off / not there yet (starts the read on first ask).
    func ticks(uid: String?) -> [PerformAccentTick]? {
        guard enabled, let uid else { return nil }
        if let t = byUID[uid] { return t }
        guard !loading.contains(uid), let core = GridEditorWindows.shared.core else { return nil }
        loading.insert(uid)
        AMKinds.load(core)
        Task.detached {
            let r = try? core.call("accents.get", ["uid": CoreJSON.string(uid)], as: AMResult.self)
            await MainActor.run {
                let hidden = Set((UserDefaults.standard.string(forKey: "summit.accents.hiddenKinds") ?? "").split(separator: ",").map(String.init))
                let list = (r?.accents?.accents ?? []).filter { $0.confidence >= 0.4 && !hidden.contains($0.kind) }
                self.byUID[uid] = list.map { PerformAccentTick(t: $0.t, rgb: AMKinds.rgb($0.kind), alpha: Float(0.45 + 0.55 * $0.confidence)) }
                if self.byUID.count > 12, let drop = self.byUID.keys.first(where: { $0 != uid }) { self.byUID[drop] = nil }
                self.loading.remove(uid)
                self.gen += 1
            }
        }
        return nil
    }
}

/// The toggle next to Perform's zoom buttons.
struct PerformAccentToggle: View {
    @State private var on = PerformAccentStore.shared.enabled
    var body: some View {
        IconButton("burst.fill", size: 10, active: on, help: on ? AMS.performHide : AMS.performShow) {
            on.toggle()
            PerformAccentStore.shared.setEnabled(on)
        }
    }
}

// MARK: - strings

@MainActor
enum AMS {
    static var title: String { L("am.title", en: "Accents", ja: "アクセント") }
    static var finding: String { L("am.finding", en: "Finding accents…", ja: "アクセントを検出中…") }
    static var failed: String { L("am.failed", en: "Couldn't find accents for this track", ja: "この曲のアクセントを検出できませんでした") }
    static var hide: String { L("am.hide", en: "Hide the accent lane", ja: "アクセントのレーンを隠す") }
    static var showHelp: String { L("am.show", en: "Show the accent lane", ja: "アクセントのレーンを表示") }
    static var again: String { L("am.again", en: "Find this track's accents again", ja: "この曲のアクセントを検出し直す") }
    static var laneHelp: String { L("am.laneHelp", en: "Accent markers: moments off the beat worth a light cue. Taller = stronger, fainter = less sure, capped = off-beat. Hover for details, click to jump there.", ja: "アクセントマーカー：ビート以外の照明キュー向きの瞬間。高い＝強い、薄い＝不確か、上に帽子＝オフビート。ホバーで詳細、クリックで移動。") }
    static var performShow: String { L("am.performShow", en: "Show accent markers on the waveforms", ja: "波形にアクセントマーカーを表示") }
    static var performHide: String { L("am.performHide", en: "Hide accent markers on the waveforms", ja: "波形のアクセントマーカーを隠す") }
    static var none: String { L("am.none", en: "No accents found in this track", ja: "この曲にアクセントは見つかりませんでした") }
    static var offbeat: String { L("am.offbeat", en: "off-beat", ja: "オフビート") }
    static var onbeat: String { L("am.onbeat", en: "on the beat", ja: "オンビート") }
    static var signature: String { L("am.signature", en: "Signature", ja: "シグネチャ") }
    static func group(_ g: String) -> String { L("am.group", en: "group {g}", ja: "グループ {g}", ["g": g]) }

    static let notes = ["C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B"]

    /// "Signature: off-beat synth stab ×14 (group A) · impact ×9 · dead stop ×8"
    static func line(_ d: AMAccents?) -> String {
        guard let d, !d.accents.isEmpty else { return none }
        var parts = d.summary.signature.prefix(3).map { s in
            "\(s.offbeatShare >= 0.6 ? offbeat + " " : "")\(AMKinds.label(s.kind)) ×\(s.count) (\(group(s.group)))"
        }
        let shown = Set(d.summary.signature.prefix(3).map(\.kind))
        for (k, n) in d.summary.counts.filter({ !shown.contains($0.key) }).sorted(by: { $0.value != $1.value ? $0.value > $1.value : $0.key < $1.key }).prefix(4) {
            parts.append("\(AMKinds.label(k)) ×\(n)")
        }
        return "\(signature): " + parts.joined(separator: " · ")
    }

    /// The "why": the signature groups' bar patterns, analysis time, whether stems were used.
    static func lineHelp(_ d: AMAccents?) -> String {
        guard let d else { return "" }
        var s = d.summary.signature.map { "\(group($0.group)): \(AMKinds.label($0.kind)) ×\($0.count)  \($0.barPattern)" }
        s.append(L("am.meta", en: "{n} accents · analysed in {ms} ms · {stems}", ja: "アクセント {n} 個 · 解析 {ms} ms · {stems}",
                   ["n": d.accents.count, "ms": Int(d.elapsedMs.rounded()),
                    "stems": d.stemsUsed ? L("am.stemsYes", en: "with stems", ja: "ステム使用") : L("am.stemsNo", en: "from the mix (no stems prepared)", ja: "ミックスから（ステム未準備）")]))
        return s.joined(separator: "\n")
    }

    static func kindHelp(_ kind: String, off: Bool) -> String {
        let use = AMKinds.use(kind)
        let act = off ? L("am.kindShow", en: "Click to show", ja: "クリックで表示") : L("am.kindHide", en: "Click to hide", ja: "クリックで隠す")
        return use.isEmpty ? act : "\(L("am.lights", en: "Lights", ja: "照明")): \(use)\n\(act)"
    }

    /// The hover read-out: kind, phase, strength, confidence, group, pitch, band, length.
    static func readout(_ a: AMAccent, groupCount: Int?) -> String {
        var p = [AMKinds.label(a.kind)]
        p.append(a.offbeat ? "\(offbeat) (\(String(format: "%.2f", a.beatPhase)))" : onbeat)
        p.append(L("am.strength", en: "strength {v}%", ja: "強さ {v}%", ["v": Int((a.strength * 100).rounded())]))
        p.append(L("am.confidence", en: "confidence {v}%", ja: "確度 {v}%", ["v": Int((a.confidence * 100).rounded())]))
        if let g = a.group { p.append(group(g) + (groupCount.map { " ×\($0)" } ?? "")) }
        if let pc = a.pitchClass, pc >= 0, pc < 12 { p.append(notes[pc]) }
        p.append(a.band)
        if a.durMs > 0 { p.append("\(Int(a.durMs)) ms") }
        if let l = a.leadMs, l > 0 { p.append(L("am.lead", en: "lead-in {s} s", ja: "助走 {s} 秒", ["s": String(format: "%.1f", l / 1000)])) }
        return p.joined(separator: " · ")
    }
}
