import AppKit
import PerformEngine
import SummitCoreKit
import SummitKit
import SummitUI
import SwiftUI

// [swshell] Controls › Tonight's Set: pick a playlist and see what it still needs before a gig: files that are gone, tracks
// without a beat grid, stems, light shows. Each line has its own button, "Prepare Everything" presses them all. Nothing
// starts by itself. (The playlist screen's "Set check" is about the order: tempo jumps and repeats.)

/// What was read about the playlist (pure input of `items`).
struct TonightFacts: Equatable, Sendable {
    var total = 0
    var seconds = 0
    var missing: [String] = []      // titles
    var analysis: [Int64] = []      // core ids still to analyze
    var failed = 0                  // tried, couldn't be analyzed
    var noGrid = 0                  // of those, the ones left without a beat grid or a key
    var stems: [String] = []        // uids without stems
    var shows: [String] = []        // uids without a light show
    var stemsBusy = 0
    var showsBusy = 0
    var live = false                // Live mode pauses background work
}

struct TonightItem: Identifiable, Equatable {
    enum Kind: String { case files, analysis, stems, shows }
    var id: Kind
    var title: String
    var state: GigItem.State
    var text: String
    var button: String?
}

@MainActor enum Tonight {
    static func items(_ f: TonightFacts) -> [TonightItem] {
        let t = f.total
        func done(_ left: Int) -> String { L("tn.done", en: "{d} of {n}", ["d": (t - left).formatted(), "n": t.formatted()]) }
        var out: [TonightItem] = []
        let names = f.missing.prefix(3).joined(separator: ", ") + (f.missing.count > 3 ? "…" : "")
        out.append(TonightItem(id: .files, title: L("tn.files", en: "Music files"), state: f.missing.isEmpty ? .ok : .fail,
                               text: f.missing.isEmpty ? L("tn.filesOK", en: "All here.") : L("tn.filesBad", en: "Can't find {n} files: {x}", ["n": f.missing.count, "x": names])))
        let held = f.live ? " " + L("tn.held", en: "Live mode is on, so this waits.") : ""
        out.append(TonightItem(id: .analysis, title: L("tn.analysis", en: "Beat grid and key"),
                               state: !f.analysis.isEmpty ? .warn : f.noGrid > 0 ? .warn : f.failed > 0 ? .info : .ok,
                               text: !f.analysis.isEmpty ? done(f.analysis.count + f.failed) + " " + L("tn.analyzed", en: "analyzed.") + held
                                   : f.noGrid > 0 ? L("tn.anNoGrid", en: "{n} tracks have no beat grid or key: SYNC and key matching don't work on them.", ["n": f.noGrid])
                                   : f.failed > 0 ? L("tn.anFailed", en: "{n} tracks couldn't be analyzed.", ["n": f.failed]) : L("tn.anOK", en: "All analyzed."),
                               button: f.analysis.isEmpty || f.live ? nil : L("tn.doAnalysis", en: "Analyze")))
        out.append(TonightItem(id: .stems, title: L("tn.stems", en: "Stems"), state: f.stems.isEmpty ? .ok : .info,
                               text: f.stems.isEmpty ? L("tn.stemsOK", en: "Ready for every track.")
                                   : f.stemsBusy > 0 ? done(f.stems.count) + " " + L("tn.stemsBusy", en: "ready, {n} in the queue.", ["n": f.stemsBusy]) + held
                                   : done(f.stems.count) + " " + L("tn.stemsLeft", en: "ready. Only needed for stem mixing and stem effects.") + held,
                               button: f.stems.isEmpty || f.stemsBusy >= f.stems.count || f.live ? nil : L("tn.doStems", en: "Prepare Stems")))
        out.append(TonightItem(id: .shows, title: L("tn.shows", en: "Light shows"), state: f.shows.isEmpty ? .ok : .info,
                               text: f.shows.isEmpty ? L("tn.showsOK", en: "Made for every track.")
                                   : f.showsBusy > 0 ? done(f.shows.count) + " " + L("tn.showsBusy", en: "made, working on the rest…")
                                   : done(f.shows.count) + " " + L("tn.showsLeft", en: "made. Only needed if you play with lights."),
                               button: f.shows.isEmpty || f.showsBusy > 0 ? nil : L("tn.doShows", en: "Make Shows")))
        return out
    }

    static func verdict(_ f: TonightFacts, _ items: [TonightItem]) -> (String, GigItem.State) {
        if f.total == 0 { return (L("tn.empty", en: "This playlist is empty"), .info) }
        if !f.missing.isEmpty { return (L("tn.v.files", en: "{n} files missing", ["n": f.missing.count]), .fail) }
        if !f.analysis.isEmpty { return (L("tn.v.analysis", en: "{n} tracks to analyze", ["n": f.analysis.count]), .warn) }
        if f.noGrid > 0 { return (L("tn.v.noGrid", en: "{n} tracks have no beat grid or key", ["n": f.noGrid]), .warn) }
        if f.failed > 0 { return (L("tn.v.failed", en: "Ready to mix, but {n} tracks aren't fully analyzed", ["n": f.failed]), .info) }
        return items.contains { $0.state == .info } ? (L("tn.v.play", en: "Ready to mix; stems or shows are missing"), .info) : (L("tn.v.ok", en: "Everything is ready"), .ok)
    }

    /// A track's analysis: the kinds decks and lights need. "failed" ones are not asked for again.
    nonisolated static let kinds = ["beatgrid", "key", "waveform", "structure"]
    nonisolated static func analysisState(_ a: [CoreAnalysisState]) -> (todo: Bool, failed: Bool) {
        let by = Dictionary(a.map { ($0.kind, $0.status) }, uniquingKeysWith: { x, _ in x })
        return (kinds.contains { by[$0] != "done" && by[$0] != "failed" }, kinds.contains { by[$0] == "failed" })
    }

    /// Tried, and there is no beat grid or no key.
    nonisolated static func noGrid(_ a: [CoreAnalysisState]) -> Bool { a.contains { ["beatgrid", "key"].contains($0.kind) && $0.status == "failed" } }

    /// Off the main thread: one list call, then the tracks' analysis states.
    nonisolated static func read(core: SummitCore, playlist: Int64) -> TonightFacts? {
        guard let rows = try? core.playlistTracks(id: playlist) else { return nil }
        let ready = StemsQueue.scanCache(StemsQueue.cacheDir)
        var f = TonightFacts(), seen = Set<Int64>()
        for r in rows where seen.insert(r.id).inserted {
            f.total += 1
            f.seconds += Int((r.durationMs ?? 0) / 1000)
            guard let path = r.path, !r.missing, FileManager.default.fileExists(atPath: path) else { f.missing.append(r.title ?? r.uid); continue }
            let st = (try? core.track(id: r.id))??.analysis ?? [], a = analysisState(st)
            if a.todo { f.analysis.append(r.id) } else if a.failed { f.failed += 1 }
            if !a.todo, noGrid(st) { f.noGrid += 1 }
            if !ready.contains(path) { f.stems.append(r.uid) }
            if !r.hasShow && !Lighting.hasShow(trackId: r.uid) { f.shows.append(r.uid) }
        }
        return f
    }
}

@MainActor @Observable final class TonightModel {
    static let key = "tonight.playlist"
    private(set) var facts: TonightFacts?
    private(set) var playlist: Int?
    @ObservationIgnored private weak var app: AppModel?
    @ObservationIgnored private var loop: Task<Void, Never>?
    init(_ app: AppModel) { self.app = app; playlist = LibPrefs.object(Self.key) as? Int }

    var items: [TonightItem] { facts.map(Tonight.items) ?? [] }
    var choices: [(id: Int, name: String)] { (app?.playlists.playlists ?? []).filter { $0.kind != "folder" }.map { ($0.id, $0.name) } }
    var name: String? { choices.first { $0.id == playlist }?.name }
    var canPrepare: Bool { items.contains { $0.button != nil } }

    func pick(_ id: Int?, save: Bool = true) {
        playlist = id; facts = nil
        if save, let id { LibPrefs.set(id, Self.key) }
        if loop != nil { Task { await read() } }
    }
    func start() {
        guard loop == nil else { return }
        loop = Task { [weak self] in
            while !Task.isCancelled { await self?.read(); try? await Task.sleep(for: .seconds(4)) }
        }
    }
    func stop() { loop?.cancel(); loop = nil }

    func read() async {
        guard let app, let core = app.core.core, let id = playlist, name != nil else { return }
        let r = await Task.detached(priority: .utility) { Tonight.read(core: core, playlist: Int64(id)) }.value
        guard !Task.isCancelled, id == playlist, var f = r else { return }
        let c = f.stems.isEmpty ? StemsMenuCounts(total: 0) : StemsQueue.shared.counts(f.stems)
        f.stemsBusy = c.queued + c.running
        f.showsBusy = f.shows.filter { LightModel.shared.jobs[$0] != nil }.count
        f.live = LiveMode.shared.isOn
        if f != facts { facts = f }
    }

    /// One line's button (nil: all of them). Only ever from a click.
    func prepare(_ only: TonightItem.Kind? = nil) {
        guard let app, let core = app.core.core, let f = facts else { return }
        let open = Set(items.filter { $0.button != nil && (only == nil || only == $0.id) }.map(\.id))
        if open.contains(.analysis) {
            let ids = f.analysis, w = app.core.analysisWorkers
            Task.detached(priority: .utility) {
                _ = try? core.enqueueAnalysis(trackIDs: ids, kinds: Tonight.kinds, priority: 10)   // before the rest of the library
                try? core.startAnalysis(workers: w)
            }
        }
        if open.contains(.stems) { StemsQueue.shared.prepare(f.stems) }
        if open.contains(.shows) { LightModel.shared.generate(f.shows) }
        Task { try? await Task.sleep(for: .milliseconds(400)); await read() }
    }
}

@MainActor final class TonightPanel {
    static let shared = TonightPanel()
    static var menu: String { L("tn.menu", en: "Tonight's Set…") }
    let host = ShellPanelHost()
    func open(_ app: AppModel) {
        let m = TonightModel(app)
        m.start()
        host.open(TonightView(m: m, close: { [weak self] in self?.host.close() }), size: TonightView.size, over: NSApp.keyWindow ?? app.window, onClose: { m.stop() })
    }
}

struct TonightView: View {
    static let size = CGSize(width: 680, height: 320)
    let m: TonightModel
    let close: () -> Void

    var body: some View {
        let v = m.facts.map { Tonight.verdict($0, m.items) }
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: Tokens.s3) {
                Text(L("tn.title", en: "Tonight's set")).font(Typo.body(16, .semibold)).foregroundStyle(Tokens.hi).fixedSize()
                Menu {
                    ForEach(m.choices, id: \.id) { c in Button(c.name) { m.pick(c.id) } }
                } label: { Text(m.name ?? L("tn.pick", en: "Choose a playlist")).font(Typo.body(14)) }
                    .menuStyle(.borderlessButton).frame(maxWidth: 260, alignment: .leading).fixedSize(horizontal: true, vertical: false)
                    .tint(Tokens.sign)
                Spacer()
                IconButton("xmark", help: L("gig.close", en: "Close  (Esc)")) { close() }
            }
            .padding(.horizontal, Tokens.s4).frame(height: 52)
            Hairline()
            if let v, let f = m.facts {
                ForEach(m.items) { x in
                    HStack(spacing: Tokens.s3) {
                        Image(systemName: GigCheckView.symbol(x.state)).font(.system(size: 12, weight: .semibold)).foregroundStyle(GigCheckView.color(x.state)).frame(width: 16)
                        Text(x.title).font(Typo.body(12.5, .medium)).foregroundStyle(Tokens.text).frame(width: 118, alignment: .leading)
                        Text(x.text).font(Typo.body(12.5)).foregroundStyle(x.state == .ok ? Tokens.muted : Tokens.text).lineLimit(2).fixedSize(horizontal: false, vertical: true).layoutPriority(1)
                        Spacer(minLength: Tokens.s2)
                        if let b = x.button { FlatButton(b, compact: true) { m.prepare(x.id) }.fixedSize() }
                    }
                    .padding(.horizontal, Tokens.s4).frame(height: 50)
                    Hairline(color: Tokens.lineSoft).padding(.leading, Tokens.s4)
                }
                Spacer(minLength: 0)
                HStack(spacing: Tokens.s3) {
                    Image(systemName: GigCheckView.symbol(v.1)).foregroundStyle(GigCheckView.color(v.1))
                    Text(v.0).font(Typo.body(13, .medium)).foregroundStyle(Tokens.text)
                    Text(L("tn.len", en: "{n} tracks", ["n": f.total.formatted()]) + " · " + SyncTime.text(f.seconds)).font(Typo.small).foregroundStyle(Tokens.muted)
                    Spacer()
                    if m.canPrepare { FlatButton(L("tn.all", en: "Prepare Everything"), kind: .primary, compact: true) { m.prepare() }.fixedSize() }
                }
                .padding(.horizontal, Tokens.s4).frame(height: 56)
            } else {
                Spacer()
                Text(m.name == nil ? L("tn.hint", en: "Choose the playlist you'll play from. Summit then lists what it still needs.") : L("gig.reading", en: "Checking…"))
                    .font(Typo.body(13)).foregroundStyle(Tokens.muted).frame(maxWidth: .infinity)
                Spacer()
            }
        }
        .frame(width: Self.size.width, height: Self.size.height, alignment: .top)
        .background(Tokens.menuBg).background(Tokens.bg)
        .overlay(RoundedRectangle(cornerRadius: Tokens.radiusLarge).strokeBorder(Tokens.line, lineWidth: 1))
        .clipShape(RoundedRectangle(cornerRadius: Tokens.radiusLarge))
        .uiAnchor("tonight.set")
    }
}

enum SyncTime {
    /// "2 h 15 min"
    static func text(_ s: Int) -> String { s >= 3600 ? "\(s / 3600) h \(s % 3600 / 60) min" : "\(s / 60) min" }
}
