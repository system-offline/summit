import AppKit
import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

/// Stems in Perform (perform/STEMS.md): per-deck VOCAL / DRUM / BASS / INST pads (like the XDJ-AZ's STEMS pad mode),
/// "Prepare stems" with progress, auto-prepare on load, batch from the browser, and a "why" view (model, timings,
/// sizes, cache).
@MainActor @Observable
final class PerformStemsModel {
    static let shared = PerformStemsModel()

    /// One slot per engine deck (4), whatever the layout shows: 4-deck mode loads onto C and D.
    static let decks = 4
    private(set) var deck = [StemsDeckState](repeating: .empty, count: decks)
    private(set) var track = [StemsTrackStatus](repeating: .none, count: decks)
    private(set) var status: StemsStatus?
    @ObservationIgnored private(set) var paths = [String?](repeating: nil, count: decks)
    @ObservationIgnored private var gens = [UInt64](repeating: 0, count: decks)
    @ObservationIgnored private var timer: Timer?
    @ObservationIgnored private var busy = false

    var autoPrepare: Bool {
        get { access(keyPath: \.autoPrepareTick); return UserDefaults.standard.bool(forKey: "perform.stems.auto") }
        set { UserDefaults.standard.set(newValue, forKey: "perform.stems.auto"); autoPrepareTick += 1 }
    }
    private var autoPrepareTick = 0

    private var engine: Engine? { PerformModel.shared.engine }

    /// Called by PerformModel after a track is live on a deck.
    func deckLoaded(_ d: Int, path: String, gen: UInt64) {
        guard paths.indices.contains(d) else { return }
        paths[d] = path
        gens[d] = gen
        engine?.stemsDeckLoaded(deck: d, path: path, gen: gen, autoPrepare: autoPrepare)
        start()
        poll()
    }

    func deckEjected(_ d: Int) { guard paths.indices.contains(d) else { return }; paths[d] = nil; poll() }

    /// "Prepare stems" for the track on a deck: separate now (front of the queue), attach when done.
    func prepareDeck(_ d: Int) {
        guard let p = paths[d] else { return }
        Stems.prepare(p, front: true)
        engine?.stemsDeckLoaded(deck: d, path: p, gen: gens[d], autoPrepare: true)
        poll()
    }

    /// Browser: one track goes to the front, several queue in the background.
    func prepare(ids: [String]) {
        guard let api = PerformModel.shared.api else { return }
        let toasts = PerformModel.shared.toasts
        Task { [weak self] in
            var paths: [String] = []
            for id in ids {
                if let info = try? await api.performTrack(id), info.exists { paths.append(info.path) }
            }
            if paths.count == 1 {
                Stems.prepare(paths[0], front: true)
                toasts?.show(StemS.preparingOne)
            } else {
                let n = Stems.prepareBatch(paths)
                toasts?.show(StemS.preparingMany(n, already: paths.count - n))
            }
            self?.start()
            self?.poll()
        }
    }

    func toggle(_ d: Int, _ k: StemKind) {
        if NSEvent.modifierFlags.contains(.option) { solo(d, k); return }
        engine?.stem(deck: d, k, action: "toggle")
        poll()
    }
    func solo(_ d: Int, _ k: StemKind) { engine?.stem(deck: d, k, action: "solo"); poll() }
    func reset(_ d: Int) { engine?.stem(deck: d, .vocals, action: "reset"); poll() }

    func start() {
        guard timer == nil else { return }
        let t = Timer(timeInterval: 0.25, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.poll() } }
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }

    /// Snapshot QA only (`--snapshot perform` with SUMMIT_STEMS_DEMO=1): deck A ready with vocals muted, deck B separating.
    static let demo = PerformModel.isSnapshot && ProcessInfo.processInfo.environment["SUMMIT_STEMS_DEMO"] != nil

    func poll() {
        if Self.demo {
            deck = [StemsDeckState(ready: true, active: true, on: [false, true, true, true], level: [1, 1, 1, 1]), .empty]
            track = [StemsTrackStatus(state: "ready", progress: 1, stage: nil, error: nil, meta: nil),
                     StemsTrackStatus(state: "running", progress: 0.42, stage: "separate", error: nil, meta: nil)]
            return
        }
        guard !busy else { return }
        busy = true
        let engine = engine
        let paths = paths
        Task.detached(priority: .utility) {
            let decks = (0..<Self.decks).map { engine?.stemsState(deck: $0) ?? .empty }
            let tracks = paths.map { $0.map { Stems.track($0) } ?? .none }
            let st = Stems.status()
            await MainActor.run { [weak self] in
                guard let self else { return }
                self.busy = false
                if decks != self.deck { self.deck = decks }
                if tracks != self.track { self.track = tracks }
                if st != self.status { self.status = st }
            }
        }
    }

    /// The deck's attach state from the service ("waiting", "loading", "attached", "error").
    func attachState(_ d: Int) -> StemsStatus.DeckWant? {
        guard let p = paths[d] else { return nil }
        return status?.decks.first { $0.deck == d && $0.path == p }
    }

    /// How many jobs are ahead of this deck's track.
    func ahead(_ d: Int) -> Int {
        guard let p = paths[d], let st = status else { return 0 }
        return (st.queue.firstIndex(of: p) ?? 0) + (st.running == nil ? 0 : 1)
    }
}

/// The stems row on a deck: four pads when ready; otherwise what's happening and how to get there.
struct PerformStemPads: View {
    let d: Int
    let model: PerformModel
    let emptyReason: String?
    @State private var stems = PerformStemsModel.shared
    @State private var showInfo = false

    static let colors: [Color] = [Color(hex: 0xFF6FB5), Color(hex: 0xFFB13B), Color(hex: 0x6FFFE0), Color(hex: 0x7CC8FF)]

    private var st: StemsDeckState { stems.deck[d] }
    private var tr: StemsTrackStatus { stems.track[d] }

    var body: some View {
        HStack(spacing: 4) {
            Text(StemS.title).font(Typo.label(9)).tracking(1.2).foregroundStyle(Tokens.faint).frame(width: 38, alignment: .leading)
            if st.ready {
                ForEach(StemKind.allCases, id: \.rawValue) { k in pad(k) }
                if st.active {
                    PerformDeckButton(title: StemS.allTitle, help: StemS.allHelp, height: 22) { stems.reset(d) }
                }
            } else {
                notReady
            }
            Spacer(minLength: 0)
            IconButton("info.circle", size: 11, help: StemS.infoHelp) { showInfo.toggle() }
                .popover(isPresented: $showInfo, arrowEdge: .bottom) { PerformStemsInfo(d: d).frame(width: 360) }
        }
        .onAppear { stems.start() }
        .uiAnchor("perf.stems.\(d)")
    }

    private func pad(_ k: StemKind) -> some View {
        PerformDeckButton(title: StemS.name(k), lit: st.on[k.rawValue], color: Self.colors[k.rawValue],
                          reason: PerformStemsModel.demo ? nil : emptyReason, help: StemS.padHelp(k), height: 22, onRefuse: { model.refuse(d, $0) }) {
            stems.toggle(d, k)
        }
        .contextMenu {
            Button(StemS.solo(k)) { stems.solo(d, k) }
            Button(StemS.allTitle) { stems.reset(d) }
        }
    }

    @ViewBuilder private var notReady: some View {
        if let why = PerformStemsModel.demo ? nil : emptyReason {
            Text(why).font(Typo.body(10.5)).foregroundStyle(Tokens.faint).lineLimit(1)
        } else {
            switch tr.state {
            case "running":
                ProgressView(value: tr.progress).progressViewStyle(.linear).tint(performDeckColor(d)).frame(width: 90)
                Text(StemS.separating(Int(tr.progress * 100), stage: tr.stage)).font(Typo.mono(10)).foregroundStyle(Tokens.muted)
                    .lineLimit(1)
            case "queued":
                Text(StemS.queued(stems.ahead(d))).font(Typo.body(10.5)).foregroundStyle(Tokens.muted).lineLimit(1)
                PerformDeckButton(title: StemS.now, help: StemS.nowHelp, height: 22) { stems.prepareDeck(d) }
            case "ready":
                Text(stems.attachState(d)?.state == "error" ? StemS.attachFailed(stems.attachState(d)?.error ?? "")
                     : StemS.attaching).font(Typo.body(10.5)).foregroundStyle(Tokens.muted).lineLimit(1)
            case "error":
                Text(StemS.failed(tr.error ?? "")).font(Typo.body(10.5)).foregroundStyle(Tokens.danger).lineLimit(1)
                    .help(tr.error ?? "")
                PerformDeckButton(title: StemS.retry, help: StemS.prepareHelp, height: 22) { stems.prepareDeck(d) }
            default:
                PerformDeckButton(title: StemS.prepare, icon: "waveform.path", help: StemS.prepareHelp, height: 22) {
                    stems.prepareDeck(d)
                }
                Text(StemS.prepareHint).font(Typo.body(10.5)).foregroundStyle(Tokens.faint).lineLimit(1)
            }
        }
    }
}

/// The "why" view: this deck's stems (model, timings, sizes, how much each stem carries), the worker, the queue
/// and the cache, plus the auto-prepare switch.
struct PerformStemsInfo: View {
    let d: Int
    @State private var stems = PerformStemsModel.shared

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            Text(StemS.infoTitle).font(Typo.body(13, .semibold)).foregroundStyle(Tokens.hi)
            Toggle(StemS.auto, isOn: Binding(get: { stems.autoPrepare }, set: { stems.autoPrepare = $0 }))
                .toggleStyle(.checkbox).font(Typo.body(11.5)).help(StemS.autoHelp)
            Divider().overlay(Tokens.lineSoft)
            if let m = stems.track[d].meta {
                row(StemS.model, "\(m.model) · \(m.device ?? "")")
                row(StemS.time, String(format: "%.1f s (decode %.1f · separate %.1f · write %.1f) for %d:%02d of audio",
                                       m.total_ms / 1000, m.decode_ms / 1000, m.separate_ms / 1000, m.encode_ms / 1000,
                                       Int(m.duration) / 60, Int(m.duration) % 60))
                row(StemS.size, mb(m.bytes) + " (FLAC: " + ["vocals", "drums", "bass"].map { "\($0) \(mb(m.files[$0] ?? 0))" }
                    .joined(separator: ", ") + ")")
                row(StemS.levels, ["vocals", "drums", "bass", "inst"].map { k in
                    "\(k) \(m.levels_db[k].map { String(format: "%.0f", $0) } ?? "–") dB" }.joined(separator: " · "))
                row(StemS.residual, String(format: "%.1f dB", m.residual_db))
                if let a = stems.attachState(d), let ms = a.load_ms {
                    row(StemS.onDeck, String(format: "%@ · %.0f ms", a.state, ms))
                }
            } else {
                Text(StemS.noneYet).font(Typo.body(11.5)).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            }
            Divider().overlay(Tokens.lineSoft)
            if let s = stems.status {
                row(StemS.worker, "\(s.worker.state)" + (s.worker.runtime == "native" && !s.worker.mlx.isEmpty ? " · MLX \(s.worker.mlx) \(s.worker.device)" : "")
                    + (s.paused == true ? " · " + StemS.paused : "")
                    + (s.worker.error.map { " — \($0)" } ?? ""))
                if let r = s.running {
                    row(StemS.now, "\((r.path as NSString).lastPathComponent) · \(r.stage) \(Int(r.progress * 100))%")
                }
                row(StemS.queue, "\(s.queue.count)")
                row(StemS.cache, "\(s.cache.tracks) · \(mb(s.cache.bytes)) · \(s.cache.dir)")
                row(StemS.weights, "\(mb(s.worker.weights_bytes)) · \(s.worker.weights_dir)")
                row(StemS.memory, "\(s.memory.first ?? 0) · \(mb(s.memory.count > 1 ? s.memory[1] : 0))")
                if let last = s.recent.first {
                    row(StemS.last, "\((last.path as NSString).lastPathComponent) · " +
                        (last.ok ? String(format: "%.1f s", last.total_ms / 1000) : (last.error ?? "")))
                }
                HStack {
                    if s.running != nil || !s.queue.isEmpty {
                        FlatButton(StemS.cancelAll, kind: .ghost, compact: true) { Stems.cancel(); stems.poll() }
                    }
                    if stems.track[d].meta != nil, let p = stems.paths[d] {
                        FlatButton(StemS.remove, kind: .ghost, compact: true) { Stems.remove(p); stems.poll() }
                    }
                }
            }
        }
        .padding(Tokens.s3)
        .onAppear { stems.poll() }
    }

    private func mb(_ b: Int) -> String { b >= 1_000_000_000 ? String(format: "%.2f GB", Double(b) / 1e9) : String(format: "%.0f MB", Double(b) / 1e6) }

    private func row(_ k: String, _ v: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Tokens.s2) {
            Text(k).font(Typo.label(9)).tracking(1).foregroundStyle(Tokens.faint).frame(width: 70, alignment: .leading)
            Text(v).font(Typo.body(11)).foregroundStyle(Tokens.text).textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

/// Stems strings (EN / JA). Keys are `perform.stems.*`.
@MainActor
enum StemS {
    private static func t(_ k: String, _ en: String, _ ja: String, _ v: [String: CustomStringConvertible] = [:]) -> String {
        L("perform.stems." + k, en: en, ja: ja, v)
    }
    static var title: String { t("title", "STEMS", "ステム") }
    static func name(_ k: StemKind) -> String {
        switch k {
        case .vocals: return t("vocal", "VOCAL", "ボーカル")
        case .drums: return t("drum", "DRUM", "ドラム")
        case .bass: return t("bass", "BASS", "ベース")
        case .inst: return t("inst", "INST", "インスト")
        }
    }
    static func padHelp(_ k: StemKind) -> String {
        t("padHelp", "{s}: click to mute or unmute · Option-click to solo (again to bring all back) · right-click for more",
          "{s}：クリックでミュート／解除・Option+クリックでソロ（もう一度で全部に戻す）・右クリックでその他", ["s": name(k)])
    }
    static func solo(_ k: StemKind) -> String { t("solo", "Solo {s}", "{s}をソロ", ["s": name(k)]) }
    static var allTitle: String { t("all", "ALL", "全部") }
    static var allHelp: String { t("allHelp", "All stems back on at full level (the original mix)", "すべてのステムを元に戻す（元のミックス）") }
    static var prepare: String { t("prepare", "Prepare stems", "ステムを準備") }
    static var prepareHelp: String { t("prepareHelp", "Separate this track into vocals, drums, bass and instruments (about 7 seconds for a 6-minute track; kept for next time)", "この曲をボーカル・ドラム・ベース・インストに分離します（6分の曲で約7秒。次回のために保存）") }
    static var prepareHint: String { t("prepareHint", "Split into vocal / drum / bass / inst", "ボーカル／ドラム／ベース／インストに分離") }
    static func separating(_ p: Int, stage: String?) -> String {
        let s = stage == "decode" ? t("decoding", "reading", "読み込み中") : stage == "encode" ? t("writing", "saving", "保存中") : t("sep", "separating", "分離中")
        return "\(s) \(p)%"
    }
    static func queued(_ n: Int) -> String { t("queued", "Queued ({n} ahead)", "待機中（前に{n}件）", ["n": n]) }
    static var now: String { t("nowBtn", "NOW", "今すぐ") }
    static var nowHelp: String { t("nowHelp", "Move this track to the front of the queue", "この曲を待ち行列の先頭へ") }
    static var attaching: String { t("attaching", "Loading stems…", "ステムを読み込み中…") }
    static func attachFailed(_ e: String) -> String { t("attachFailed", "Stems didn't load: {e}", "ステムを読み込めませんでした：{e}", ["e": e]) }
    static func failed(_ e: String) -> String { t("failed", "Separation failed: {e}", "分離に失敗しました：{e}", ["e": e]) }
    static var retry: String { t("retry", "RETRY", "再試行") }
    static var infoHelp: String { t("infoHelp", "Stems: why and how (model, timings, sizes, queue, cache)", "ステムの詳細（モデル、時間、サイズ、待ち行列、キャッシュ）") }
    static var infoTitle: String { t("infoTitle", "Stems", "ステム") }
    static var auto: String { t("auto", "Prepare stems automatically when loading a deck", "デッキに読み込むとき自動でステムを準備") }
    static var autoHelp: String { t("autoHelp", "Separate each track as it loads (uses the GPU for a few seconds; stems are cached)", "読み込み時に毎回分離します（GPUを数秒使用。ステムは保存されます）") }
    static var model: String { t("model", "MODEL", "モデル") }
    static var time: String { t("time", "TIME", "時間") }
    static var size: String { t("size", "SIZE", "サイズ") }
    static var levels: String { t("levels", "LEVELS", "レベル") }
    static var residual: String { t("residual", "RESIDUAL", "残差") }
    static var onDeck: String { t("onDeck", "ON DECK", "デッキ") }
    static var noneYet: String { t("noneYet", "No stems for this track yet. Press Prepare stems on the deck, or right-click tracks in the list › Prepare stems.", "この曲のステムはまだありません。デッキの「ステムを準備」を押すか、リストで右クリック › 「ステムを準備」。") }
    static var worker: String { t("worker", "WORKER", "ワーカー") }
    static var paused: String { t("paused", "paused for live mode (only on-demand jobs run)", "ライブモード中は一時停止（手動の準備のみ実行）") }
    static var queue: String { t("queue", "QUEUE", "待ち行列") }
    static var cache: String { t("cache", "CACHE", "キャッシュ") }
    static var weights: String { t("weights", "WEIGHTS", "重み") }
    static var memory: String { t("memory", "MEMORY", "メモリ") }
    static var last: String { t("last", "LAST", "直近") }
    static var cancelAll: String { t("cancelAll", "Cancel all", "すべてキャンセル") }
    static var remove: String { t("remove", "Delete this track's stems", "この曲のステムを削除") }
    static var menuPrepare: String { t("menuPrepare", "Prepare stems", "ステムを準備") }
    static func menuPrepareMany(_ n: Int) -> String { t("menuPrepareMany", "Prepare stems for {n} tracks", "{n}曲のステムを準備", ["n": n]) }
    static var preparingOne: String { t("preparingOne", "Preparing stems…", "ステムを準備中…") }
    static func preparingMany(_ n: Int, already: Int) -> String {
        t("preparingMany", "Preparing stems for {n} tracks in the background ({a} already done)", "{n}曲のステムをバックグラウンドで準備中（{a}曲は準備済み）", ["n": n, "a": already])
    }
}
