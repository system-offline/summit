import PerformEngine
import SummitUI
import SwiftUI

// [vocals] Vocal regions on the waveforms (perform/VOCALS.md): where a voice is, drawn as a translucent band under
// the waveform: colour = kind, opacity = confidence, dashed edges = guessed from the mix (no stems prepared).
// One setting (Perform's toggle, ⌥⌘V) for the Perform lanes and the Grid & Cue editor; on by default.

struct VRSpan: Decodable, Sendable, Equatable {
    var startMs: Double
    var endMs: Double
    var kind: String
    var confidence: Double
    var source: String
}

struct VRVocals: Decodable, Sendable, Equatable {
    var source: String
    var durationMs: Double
    var spans: [VRSpan]
    var coverage: Double
    var elapsedMs: Double
    var detector: String
}

struct VRResult: Decodable {
    var vocals: VRVocals?
    var status: String
    var stemsReady: Bool?
    var error: String?
}

/// What the Metal lanes draw for one deck (copied into WaveInput).
struct VRBand: Sendable {
    var start: Double
    var end: Double
    var rgb: SIMD3<Float>
    var alpha: Float
    var guess: Bool
}

enum VRKinds {
    static let order = ["lead", "rap", "spoken", "backing"]
    static func hex(_ kind: String) -> UInt32 {
        switch kind {
        case "rap": return 0xFF9A3D
        case "spoken": return 0xB8F27C
        case "backing": return 0xE8B4CF
        default: return 0xFF6FB5   // lead
        }
    }
    static func color(_ kind: String) -> Color { Color(hex: hex(kind)) }
    static func rgb(_ kind: String) -> SIMD3<Float> {
        let v = hex(kind)
        return SIMD3(Float((v >> 16) & 0xFF) / 255, Float((v >> 8) & 0xFF) / 255, Float(v & 0xFF) / 255)
    }
    /// Band opacity from confidence (0.5 → faint, 1 → clear).
    static func alpha(_ confidence: Double) -> Float { Float(0.35 + 0.65 * min(max((confidence - 0.4) / 0.6, 0), 1)) }
}

/// Vocal regions of the tracks on the decks and in the editor. Nothing is read (or analysed) while off.
@MainActor @Observable
final class VocalRegionStore {
    static let shared = VocalRegionStore()
    static let key = "summit.vocals.show"

    private(set) var enabled: Bool = {
        let d = UserDefaults.standard
        return d.object(forKey: VocalRegionStore.key) == nil ? true : d.bool(forKey: VocalRegionStore.key)   // default on
    }()
    private(set) var byUID: [String: VRVocals] = [:]
    private(set) var failed: [String: String] = [:]
    private var bands: [String: [VRBand]] = [:]
    private var loading: Set<String> = []
    @ObservationIgnored private var queued: Set<String> = []
    /// uid → the deck whose stems were ready when we last asked (no repeated upgrade asks).
    private var askedWithStems: Set<String> = []
    /// The library core (set by Perform's toggle and the editor; the app's otherwise).
    @ObservationIgnored private var attached: SummitCore?
    func attach(_ core: SummitCore?) {
        guard let core, attached == nil else { return }
        attached = core
        DispatchQueue.main.async { self.gen += 1 }   // readers that found no core ask again
    }

    /// Changes whenever what would be drawn changes (part of the lanes' redraw signature).
    private(set) var gen = 0

    func setEnabled(_ on: Bool) {
        enabled = on
        UserDefaults.standard.set(on, forKey: VocalRegionStore.key)
        gen += 1
    }

    func toggle() { setEnabled(!enabled) }

    /// The bands of a track (nil while off / not there yet; starts the read on first ask).
    func bands(uid: String?) -> [VRBand]? {
        guard enabled, let uid else { return nil }
        if let b = bands[uid] { return b }
        load(uid)
        return nil
    }

    /// The stored result (nil while off / loading).
    func vocals(uid: String?) -> VRVocals? {
        guard enabled, let uid else { return nil }
        if let v = byUID[uid] { return v }
        load(uid)
        return nil
    }

    func isLoading(_ uid: String?) -> Bool { uid.map { loading.contains($0) } ?? false }

    /// Called from the lanes' signature: when a deck's stems have become ready and its spans are still a guess
    /// from the mix, ask again (the analyzer redoes them from the stem). Cheap: two lookups.
    func checkUpgrade(uid: String?, stemsReady: Bool) {
        guard enabled, stemsReady, let uid, byUID[uid]?.source == "mix", !askedWithStems.contains(uid), !loading.contains(uid) else { return }
        askedWithStems.insert(uid)
        load(uid, force: true)
    }

    /// Starts a read on the next main-loop turn (this is called while views and lanes are being drawn).
    private func load(_ uid: String, force: Bool = false) {
        guard !loading.contains(uid), !queued.contains(uid) else { return }
        queued.insert(uid)
        DispatchQueue.main.async { [self] in
            queued.remove(uid)
            guard !loading.contains(uid), force || failed[uid] == nil else { return }
            guard let core = attached ?? GridEditorWindows.shared.core else {
                if PerformModel.isSnapshot { FileHandle.standardError.write("vocals: no core yet for \(uid)\n".data(using: .utf8)!) }
                return
            }
            loading.insert(uid)
            gen += 1
            Task.detached {
                let r = Result { try core.call("vocals.get", ["uid": CoreJSON.string(uid)], as: VRResult.self) }
                await MainActor.run { self.store(uid, r) }
            }
        }
    }

    private func store(_ uid: String, _ r: Result<VRResult, Error>) {
        loading.remove(uid)
        switch r {
        case .success(let res) where res.vocals != nil:
            let v = res.vocals!
            byUID[uid] = v
            bands[uid] = v.spans.map {
                VRBand(start: $0.startMs / 1000, end: $0.endMs / 1000, rgb: VRKinds.rgb($0.kind), alpha: VRKinds.alpha($0.confidence), guess: $0.source != "stem")
            }
            failed[uid] = nil
        case .success(let res):
            failed[uid] = res.error ?? res.status
        case .failure(let e):
            failed[uid] = e.localizedDescription
        }
        // keep a handful of tracks
        if byUID.count > 16, let drop = byUID.keys.first(where: { $0 != uid }) { byUID[drop] = nil; bands[drop] = nil }
        gen += 1
        if PerformModel.isSnapshot {
            if case .failure(let e) = r { FileHandle.standardError.write("vocals: \(uid): \(e)\n".data(using: .utf8)!) }
            if let f = failed[uid] { FileHandle.standardError.write("vocals: \(uid): \(f)\n".data(using: .utf8)!) }
            NotificationCenter.default.post(name: VocalRegionStore.changed, object: nil)   // offscreen lanes redraw
        }
    }

    /// Posted (snapshot mode only) when regions arrive: the offscreen lanes have no display link to notice.
    static let changed = Notification.Name("summit.vocals.changed")
}

// MARK: - Metal lanes

enum VRLane {
    /// The rectangles of the vocal bands in one lane (drawn under the waveform): a translucent band, a strip along
    /// the top and the two edges; strip and edges dashed (shader kinds 4 / 5) when the span is a guess from the mix.
    /// `bands` nil (toggled off, nothing loaded) → nothing. Pure: no state, so a lane that doesn't redraw costs nothing.
    static func rects(_ bands: [VRBand]?, zoom: Bool, tStart: Double, secPerPx: Double, width W: Float, top: Float, height H: Float,
                      scale s: Float) -> [PerformGPURect] {
        guard let bands, !bands.isEmpty, secPerPx > 0 else { return [] }
        let tEnd = tStart + Double(W) * secPerPx
        func x(_ t: Double) -> Float { Float((t - tStart) / secPerPx) }
        let strip: Float = (zoom ? 3 : 2) * s
        let dash: Float = 5 * s
        var out: [PerformGPURect] = []
        for b in bands where b.end > tStart && b.start < tEnd {
            let x0 = max(x(b.start), -1), x1 = min(x(b.end), W + 1)
            guard x1 > x0 else { continue }
            let c = SIMD4<Float>(b.rgb.x, b.rgb.y, b.rgb.z, 1)
            out.append(PerformGPURect(SIMD4(x0, top, x1, top + H), c.alpha(0.13 * b.alpha)))
            let dashUV = SIMD4<Float>(dash * 2, x(b.start), top, 0)   // dashes move with the band
            out.append(PerformGPURect(SIMD4(x0, top, x1, top + strip), c.alpha(0.9 * b.alpha), kind: b.guess ? 4 : 0, uv: b.guess ? dashUV : .zero))
            if zoom {
                for ex in [x0, x1 - s] where ex > 0 && ex < W {
                    out.append(PerformGPURect(SIMD4(ex, top, ex + s, top + H), c.alpha(0.6 * b.alpha), kind: b.guess ? 5 : 0, uv: b.guess ? dashUV : .zero))
                }
            }
        }
        return out
    }
}

// MARK: - Perform toggle

/// The toggle next to Perform's zoom buttons (⌥⌘V). Its help is the "why": where each deck's regions came from.
struct PerformVocalToggle: View {
    let model: PerformModel
    @Environment(AppModel.self) private var app
    @State private var store = VocalRegionStore.shared

    var body: some View {
        IconButton("music.mic", size: 10, active: store.enabled, help: help) { store.toggle() }
            .keyboardShortcut("v", modifiers: [.command, .option])
            .accessibilityLabel(VRS.title)
            .uiAnchor("perf.vocals")
            .onAppear { store.attach(app.core.core) }
    }

    private var help: String {
        var lines = [store.enabled ? VRS.hide : VRS.show]
        guard store.enabled else { return lines.joined() }
        for d in 0..<model.deckCount {
            guard let uid = model.trackIDs[d] else { continue }
            lines.append(VRS.deckLine(d, store.vocals(uid: uid), loading: store.isLoading(uid), failed: store.failed[uid]))
        }
        lines.append(VRS.legend)
        return lines.joined(separator: "\n")
    }
}

// MARK: - Grid & Cue editor (SwiftUI Canvas)

enum VRDraw {
    /// The band under the editor's waveform, for track time [t0, t1) in `rect`.
    static func band(_ ctx: inout GraphicsContext, _ v: VRVocals?, _ rect: CGRect, _ t0: Double, _ t1: Double, overview: Bool = false) {
        guard let v, t1 > t0 else { return }
        let pxPerSec = rect.width / (t1 - t0)
        for s in v.spans {
            let a = s.startMs / 1000, b = s.endMs / 1000
            guard b > t0, a < t1 else { continue }
            let x0 = rect.minX + max(0, (a - t0) * pxPerSec), x1 = rect.minX + min(rect.width, (b - t0) * pxPerSec)
            let c = VRKinds.color(s.kind)
            let al = Double(VRKinds.alpha(s.confidence))
            ctx.fill(Path(CGRect(x: x0, y: rect.minY, width: max(1, x1 - x0), height: rect.height)), with: .color(c.opacity(0.16 * al)))
            let strip = overview ? 2.0 : 3.0
            let guess = s.source != "stem"
            let dash: [CGFloat] = guess ? [4, 3] : []
            ctx.stroke(Path { p in p.move(to: CGPoint(x: x0, y: rect.minY + strip / 2)); p.addLine(to: CGPoint(x: x1, y: rect.minY + strip / 2)) },
                       with: .color(c.opacity(0.85 * al)), style: StrokeStyle(lineWidth: strip, dash: dash))
            if !overview {
                for x in [x0, x1] where x > rect.minX && x < rect.maxX {
                    ctx.stroke(Path { p in p.move(to: CGPoint(x: x, y: rect.minY)); p.addLine(to: CGPoint(x: x, y: rect.maxY)) },
                               with: .color(c.opacity(0.55 * al)), style: StrokeStyle(lineWidth: 1, dash: guess ? [3, 3] : []))
                }
            }
        }
    }
}

/// The editor's small "Vocals" legend + toggle (same setting as Perform's), with the "why" in its help.
struct GEVocalLegend: View {
    let uid: String
    let core: SummitCore
    @State private var store = VocalRegionStore.shared

    var body: some View {
        let v = store.vocals(uid: uid)
        Button { store.toggle() } label: {
            HStack(spacing: 4) {
                Image(systemName: "music.mic").font(.system(size: 9))
                Text(store.enabled ? VRS.short(v, loading: store.isLoading(uid)) : VRS.title).font(Typo.label(9))
                if store.enabled, v?.source == "mix" {
                    Rectangle().stroke(style: StrokeStyle(lineWidth: 1, dash: [2, 2])).frame(width: 10, height: 6)
                }
            }
            .foregroundStyle(store.enabled ? VRKinds.color("lead") : Tokens.faint)
            .padding(.horizontal, 6)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onAppear { store.attach(core) }
        .tip(store.enabled ? [VRS.hide, VRS.deckWhy(v, failed: store.failed[uid]), VRS.legend].joined(separator: "\n") : VRS.show)
    }
}

// MARK: - strings

@MainActor
enum VRS {
    static var title: String { L("vr.title", en: "Vocals", ja: "ボーカル") }
    static var show: String { L("vr.show", en: "Show vocal regions on the waveforms (⌥⌘V)", ja: "波形にボーカル区間を表示（⌥⌘V）") }
    static var hide: String { L("vr.hide", en: "Hide vocal regions on the waveforms (⌥⌘V)", ja: "波形のボーカル区間を隠す（⌥⌘V）") }
    static var legend: String {
        L("vr.legend", en: "Band colour: pink = lead · orange = rap · green = spoken · pale = backing / chops. Fainter = less sure. Dashed = guessed from the mix; prepare stems for exact regions.",
          ja: "帯の色：ピンク＝リード・オレンジ＝ラップ・緑＝語り・淡色＝バッキング／チョップ。薄いほど不確か。破線＝ミックスからの推定（ステムを準備すると正確に）。")
    }
    static func kind(_ k: String) -> String {
        switch k {
        case "rap": return L("vr.rap", en: "rap", ja: "ラップ")
        case "spoken": return L("vr.spoken", en: "spoken", ja: "語り")
        case "backing": return L("vr.backing", en: "backing", ja: "バッキング")
        default: return L("vr.lead", en: "lead", ja: "リード")
        }
    }
    static func source(_ v: VRVocals) -> String {
        v.source == "stem" ? L("vr.fromStem", en: "from the vocal stem", ja: "ボーカルステムから")
            : L("vr.fromMix", en: "guessed from the mix", ja: "ミックスから推定")
    }
    /// "Vocals 54% · stem"
    static func short(_ v: VRVocals?, loading: Bool) -> String {
        guard let v else { return loading ? L("vr.finding", en: "Finding vocals…", ja: "ボーカルを検出中…") : title }
        if v.spans.isEmpty { return L("vr.none", en: "No vocals", ja: "ボーカルなし") }
        return "\(title) \(Int((v.coverage * 100).rounded()))% · " + (v.source == "stem" ? L("vr.stem", en: "stem", ja: "ステム") : L("vr.guess", en: "guess", ja: "推定"))
    }
    /// The "why" for one track: regions, kinds, coverage, source, time.
    static func deckWhy(_ v: VRVocals?, failed: String?) -> String {
        if let failed { return L("vr.failed", en: "Couldn't find vocals: {e}", ja: "ボーカルを検出できませんでした：{e}", ["e": failed]) }
        guard let v else { return L("vr.finding", en: "Finding vocals…", ja: "ボーカルを検出中…") }
        if v.spans.isEmpty { return L("vr.noneLong", en: "No vocals found ({src})", ja: "ボーカルは見つかりませんでした（{src}）", ["src": source(v)]) }
        var counts: [String: Int] = [:]
        for s in v.spans { counts[s.kind, default: 0] += 1 }
        let kinds = VRKinds.order.compactMap { k in counts[k].map { "\(kind(k)) ×\($0)" } }.joined(separator: ", ")
        return L("vr.why", en: "{n} regions ({kinds}), {pct}% of the track, {src}, {ms} ms",
                 ja: "{n} 区間（{kinds}）、曲の {pct}%、{src}、{ms} ms",
                 ["n": v.spans.count, "kinds": kinds, "pct": Int((v.coverage * 100).rounded()), "src": source(v), "ms": Int(v.elapsedMs.rounded())])
    }
    static func deckLine(_ d: Int, _ v: VRVocals?, loading: Bool, failed: String?) -> String {
        L("vr.deck", en: "Deck {d}: ", ja: "デッキ {d}：", ["d": d + 1]) + (loading && v == nil ? L("vr.finding", en: "Finding vocals…", ja: "ボーカルを検出中…") : deckWhy(v, failed: failed))
    }
}
