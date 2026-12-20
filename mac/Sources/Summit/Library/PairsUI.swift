import AppKit
import SummitKit
import SummitUI
import SwiftUI

// [library] "Mixes well with" pairs in the app: the track menu items, ⌥-drag one track onto another, the pair
// sheet (make one, edit notes and cue references, forget, confirm / dismiss suggestions from set history, and the
// "why" of every pair), the deck header's "Pairs with A", the Perform browser's Pairs filter and row marks, and
// one-tap "Remember this pair" while two decks play. Only the DJ makes pairs: no key / tempo guesses.

@MainActor enum PairS {
    static var title: String { L("pr.title", en: "Mixes Well With", ja: "相性のいい曲") }
    static var menu: String { L("pr.menu", en: "Mixes Well With…", ja: "相性のいい曲…") }
    static func menuN(_ n: Int) -> String { L("pr.menuN", en: "Pairs ({n})", ja: "ペア（{n}）", ["n": n]) }
    static var thisFirst: String { L("pr.thisFirst", en: "This → other", ja: "この曲 → 相手") }
    static var otherFirst: String { L("pr.otherFirst", en: "Other → this", ja: "相手 → この曲") }
    static var directionHelp: String { L("pr.dirHelp", en: "Pairs have a direction: the first track is playing, the second comes in over it.", ja: "ペアには向きがあります。先の曲が流れているところに、後の曲を重ねます。") }
    static var search: String { L("pr.search", en: "Find the other track", ja: "相手の曲を探す") }
    static var note: String { L("pr.note", en: "Note (e.g. B’s intro over A’s outro)", ja: "メモ（例：B のイントロを A のアウトロに重ねる）") }
    static var exitAt: String { L("pr.exitAt", en: "Mix out of the first at", ja: "先の曲を抜く位置") }
    static var entryAt: String { L("pr.entryAt", en: "Bring the second in at", ja: "後の曲を入れる位置") }
    static var noCue: String { L("pr.noCue", en: "—", ja: "—") }
    static var loadCue: String { L("pr.loadCue", en: "CUE point", ja: "CUE ポイント") }
    static func hot(_ s: String) -> String { L("pr.hot", en: "Hot cue {s}", ja: "ホットキュー {s}", ["s": s]) }
    static var remember: String { L("pr.remember", en: "Remember Pair", ja: "ペアを記憶") }
    static var save: String { L("pr.save", en: "Save", ja: "保存") }
    static var close: String { L("pr.close", en: "Done", ja: "完了") }
    static var pairsHead: String { L("pr.pairsHead", en: "Pairs", ja: "ペア") }
    static var noPairs: String { L("pr.noPairs", en: "No pairs yet. Pick a track above, or ⌥-drag one track onto another in any list, or tap Pair in Perform while two decks play.", ja: "まだペアはありません。上で曲を選ぶか、リストで曲を別の曲に ⌥ を押しながらドラッグするか、Perform で 2 台のデッキが鳴っているときに「ペア」を押します。") }
    static var suggestedHead: String { L("pr.suggestedHead", en: "Suggested from your sets", ja: "セットの履歴からの提案") }
    static var suggestedHelp: String { L("pr.suggestedHelp", en: "Transitions you played in recorded sets. They're only pairs once you confirm them.", ja: "録音したセットでかけたつなぎです。確定するまではペアになりません。") }
    static var confirm: String { L("pr.confirm", en: "Confirm", ja: "確定") }
    static var dismiss: String { L("pr.dismiss", en: "Dismiss", ja: "却下") }
    static var forget: String { L("pr.forget", en: "Forget this pair", ja: "このペアを削除") }
    static var editNote: String { L("pr.editNote", en: "Edit the note", ja: "メモを編集") }
    static func withDeck(_ d: Int) -> String { L("pr.withDeck", en: "Pairs with {d}", ja: "{d} とペア", ["d": performDeckLetter(d)]) }
    static var button: String { L("pr.button", en: "Pair", ja: "ペア") }
    static func rememberHelp(_ a: Int, _ b: Int) -> String {
        L("pr.rememberHelp", en: "Remember that {a} → {b} mix well (one tap; undo with ⌘Z). Lit: they're already a pair.", ja: "{a} → {b} の相性がいいことを記憶します（ワンタップ、⌘Z で取り消し）。点灯：すでにペア。",
          ["a": performDeckLetter(a), "b": performDeckLetter(b)])
    }
    static var needTwo: String { L("pr.needTwo", en: "Play two decks together to remember them as a pair.", ja: "2 台のデッキを同時に鳴らすとペアとして記憶できます。") }
    static var filter: String { L("pr.filter", en: "Pairs", ja: "ペア") }
    static var filterHelp: String { L("pr.filterHelp", en: "Only tracks you paired with a loaded track (⌥-drag a track onto another to pair them). The link mark shows them in every list.", ja: "読み込んだ曲とペアにした曲だけを表示します（曲を別の曲に ⌥ ドラッグでペア）。リンクの印がどのリストでも目印です。") }
    static var filterNoDeck: String { L("pr.filterNoDeck", en: "Load a track first: Pairs shows the tracks you paired with it.", ja: "先に曲を読み込んでください。その曲のペアを表示します。") }
    static var noPairsLoaded: String { L("pr.noPairsLoaded", en: "No pairs with the loaded tracks yet. Right-click a track › Mixes Well With…, or tap Pair while two decks play.", ja: "読み込んだ曲のペアはまだありません。曲を右クリック › 相性のいい曲…、または 2 台が鳴っているときに「ペア」を押します。") }
    static var noPairsTitle: String { L("pr.noPairsTitle", en: "No pairs", ja: "ペアなし") }
    static var filterOff: String { L("pr.filterOff", en: "Show all", ja: "すべて表示") }
    static func suggestions(_ n: Int) -> String { L("pr.sugN", en: "{n} pair suggestions from your sets", ja: "セットからのペア提案 {n} 件", ["n": n]) }
    static var help: String { L("pr.help", en: "Shortcuts: ⌥-drag a track onto another in any list to pair them; in Perform, tap Pair while both play. Summit never guesses pairs: only yours count.", ja: "近道：どのリストでも曲を別の曲に ⌥ ドラッグでペア。Perform では 2 曲が鳴っているときに「ペア」。Summit がペアを推測することはありません。") }
    static var self_: String { L("pr.self", en: "A track can’t pair with itself.", ja: "同じ曲どうしはペアにできません。") }

    static func why(_ p: TrackPair) -> String {
        let date = Date(timeIntervalSince1970: Double(p.created_at) / 1000).formatted(date: .abbreviated, time: .omitted)
        switch p.source {
        case "perform": return L("pr.whyPerform", en: "Remembered in Perform, {d}", ja: "Perform で記憶（{d}）", ["d": date])
        case "history": return L("pr.whyHistory", en: "Confirmed from a set you played, {d}", ja: "かけたセットから確定（{d}）", ["d": date])
        default: return L("pr.whyUser", en: "You paired these, {d}", ja: "あなたがペアにしました（{d}）", ["d": date])
        }
    }

    static func evidence(_ p: TrackPair) -> String {
        let e = p.evidence
        let at = (e?["b_at"]?.double).map { Date(timeIntervalSince1970: $0 / 1000).formatted(date: .abbreviated, time: .shortened) } ?? ""
        let set = e?["set_name"]?.string.flatMap { $0.isEmpty ? nil : $0 }
        let overlap = e?["overlap_s"]?.double.map { Int($0) }
        var s = set.map { L("pr.evSet", en: "In “{s}”, {at}", ja: "「{s}」で（{at}）", ["s": $0, "at": at]) }
            ?? L("pr.evAt", en: "Played {at}", ja: "{at} にかけました", ["at": at])
        if let overlap, overlap > 0 { s += L("pr.evOverlap", en: ": the second came in with {n} s of overlap", ja: "：{n} 秒重ねて入れました", ["n": overlap]) }
        return s
    }

    static func cueName(_ c: String?) -> String? {
        guard let c, !c.isEmpty else { return nil }
        if c == "load" { return loadCue }
        if c.hasPrefix("hot:") { return hot(String(c.dropFirst(4))) }
        return c
    }
}

/// The glue: installed once at launch (stores, badges, ⌥-drop).
@MainActor @Observable
final class PairsUI {
    static let shared = PairsUI()
    @ObservationIgnored weak var model: AppModel?
    @ObservationIgnored private var sheet: NSWindow?

    var pairs: PairStore? { model?.pairs }

    func install(_ m: AppModel) {
        model = m
        TrackBadges.pair = { [weak self] id in self?.badge(id) }
        TrackTable.onPairDrop = { [weak self] a, b in self?.dropped(a, onto: b) }
        Task {
            await m.pairs.load()
            if !m.snapshot { await m.pairs.scanHistory() }
            NotificationCenter.default.post(name: TrackBadges.changed, object: nil)
        }
        // Snapshots: SUMMIT_SNAPSHOT_PAIRS=perform pairs deck A → B once the Perform demo loaded them (scratch copy only).
        if m.snapshot, ProcessInfo.processInfo.environment["SUMMIT_SNAPSHOT_PAIRS"] == "perform" {
            Task {
                let pm = PerformModel.shared
                for _ in 0..<200 where pm.trackIDs[0] == nil || pm.trackIDs[1] == nil { try? await Task.sleep(for: .milliseconds(25)) }
                if let a = pm.trackIDs[0], let b = pm.trackIDs[1] {
                    await m.pairs.add(from: a, to: b, note: "B's intro over A's outro", exitCue: "hot:D", source: "perform", announce: false, undoable: false)
                    if let other = m.library.tracks.first(where: { $0.id != a && $0.id != b && $0.bpm == m.library.track(id: a)?.bpm }) {
                        await m.pairs.add(from: a, to: other.id, announce: false, undoable: false)
                    }
                }
            }
        }
    }

    /// Tracks on a deck now.
    var loaded: [String] { PerformModel.shared.trackIDs.compactMap { $0 } }

    func badge(_ id: String) -> TrackPairBadge? {
        guard let s = pairs, !s.pairs(of: id).isEmpty else { return nil }
        return loaded.contains { s.partners(of: $0).contains(id) } ? .partner : .paired
    }

    /// Partners of every loaded track (the Perform browser's Pairs filter).
    func partnersOfLoaded() -> Set<String> {
        guard let s = pairs else { return [] }
        var out = Set<String>()
        for t in loaded { out.formUnion(s.partners(of: t)) }
        return out
    }

    /// ⌥-drop: dragged → onto (the dragged track plays first, the one it lands on comes in).
    func dropped(_ a: String, onto b: String) {
        guard let m = model else { return }
        guard a != b else { m.toasts.show(PairS.self_); return }
        Task {
            await m.pairs.add(from: a, to: b)
            NotificationCenter.default.post(name: TrackBadges.changed, object: nil)
        }
    }

    /// Track menu: "Mixes Well With…" and, when it has some, a submenu of its pairs (load / forget).
    func menuItems(_ ids: [String]) -> [TrackMenuItem] {
        guard let first = ids.first, let m = model else { return [] }
        var items: [TrackMenuItem] = [
            .action(PairS.menu, symbol: "link", enabled: ids.count <= 2) { [weak self] in
                self?.open(first, partner: ids.count == 2 ? ids[1] : nil)
            },
        ]
        let mine = m.pairs.pairs(of: first)
        if ids.count == 1, !mine.isEmpty {
            var sub: [TrackMenuItem] = []
            for p in mine {
                guard let other = p.partner(of: first), let t = m.library.track(id: other) else { continue }
                let arrow = p.from == first ? "→" : "←"
                sub.append(.action("\(arrow) \(t.title) — \(t.artist)" + (p.note.map { "  · \($0)" } ?? "")) { [weak self] in
                    self?.open(first)
                })
            }
            items.append(.submenu(PairS.menuN(mine.count), symbol: "link.circle", sub))
        }
        return items
    }

    /// The pair sheet for a track (optionally with the partner already chosen).
    func open(_ uid: String, partner: String? = nil) {
        closeSheet()   // [crashaudit] end the open sheet properly (close() left it attached; keyWindow could be that sheet)
        guard let m = model, let window = m.window ?? NSApp.keyWindow, window.attachedSheet == nil else { return }
        let root = PairSheet(uid: uid, initialPartner: partner) { [weak self] in self?.closeSheet() }
            .environment(m).environment(m.library).environment(m.toasts)
        let w = NSWindow(contentViewController: NSHostingController(rootView: root))
        w.setContentSize(NSSize(width: 560, height: 600))
        w.styleMask = [.titled, .closable, .resizable]
        w.backgroundColor = NSTokens.panel
        sheet = w
        window.beginSheet(w)
    }

    func closeSheet() {
        guard let w = sheet else { return }
        w.sheetParent?.endSheet(w)
        w.orderOut(nil)
        sheet = nil
        NotificationCenter.default.post(name: TrackBadges.changed, object: nil)
    }

    /// Perform: the two playing decks, the one further into its track first (it's on its way out).
    func playingPair(_ pm: PerformModel) -> (a: Int, b: Int)? {
        let on = (0..<pm.deckCount).filter { pm.decks[$0].playing && pm.trackIDs[$0] != nil }
        guard on.count >= 2 else { return nil }
        func frac(_ d: Int) -> Double { pm.decks[d].duration > 0 ? pm.playhead[d] / pm.decks[d].duration : 0 }
        let two = on.sorted { frac($0) > frac($1) }.prefix(2)
        return (two[two.startIndex], two[two.startIndex + 1])
    }

    /// One tap in Perform: remember A → B with where A was when B came in, and B's start.
    func rememberPlaying(_ pm: PerformModel) {
        guard let m = model, let (a, b) = playingPair(pm), let ta = pm.trackIDs[a], let tb = pm.trackIDs[b] else { return }
        let entry = pm.decks[b].cuePoint
        let exit = max(0, pm.playhead[a] - max(0, pm.playhead[b] - entry))
        Task {
            await m.pairs.add(from: ta, to: tb, exitMs: (exit * 1000).rounded(), entryMs: (entry * 1000).rounded(), source: "perform")
            NotificationCenter.default.post(name: TrackBadges.changed, object: nil)
        }
    }
}

// MARK: - the sheet

struct PairSheet: View {
    let uid: String
    var initialPartner: String?
    let done: () -> Void
    @Environment(AppModel.self) private var app
    @Environment(LibraryStore.self) private var library
    @State private var thisFirst = true
    @State private var query = ""
    @State private var partner: String?
    @State private var note = ""
    @State private var exitCue = ""
    @State private var entryCue = ""
    @State private var editing: Int?
    @State private var editText = ""
    @FocusState private var searchFocus: Bool

    private var pairs: PairStore { app.pairs }
    private var track: Track? { library.track(id: uid) }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            header
            Hairline()
            ScrollView {
                VStack(alignment: .leading, spacing: Tokens.s3) {
                    maker
                    Hairline()
                    existing
                    suggestions
                }
                .padding(Tokens.s4)
            }
            Hairline()
            HStack {
                Spacer()
                FlatButton(PairS.close, kind: .ghost) { done() }.keyboardShortcut(.cancelAction)
            }
            .padding(.horizontal, Tokens.s4).frame(height: 44)
        }
        .frame(minWidth: 480, minHeight: 460)
        .background(Tokens.panel)
        .onAppear {
            partner = initialPartner
            searchFocus = initialPartner == nil
        }
    }

    var header: some View {
        HStack(spacing: Tokens.s3) {
            Art(id: uid, size: 40)
            VStack(alignment: .leading, spacing: 2) {
                Text(PairS.title).labelStyle(10, color: Tokens.faint, tracking: 1.6)
                Text(track.map { "\($0.title) — \($0.artist)" } ?? uid).font(Typo.body(14, .semibold)).foregroundStyle(Tokens.hi).lineLimit(1)
            }
            Spacer()
        }
        .padding(.horizontal, Tokens.s4).padding(.vertical, Tokens.s3)
    }

    // MARK: make one

    var results: [Track] {
        let q = query.trimmingCharacters(in: .whitespaces)
        guard !q.isEmpty else { return [] }
        return library.filter(q).prefix(8).compactMap { library.tracks.indices.contains($0) ? library.tracks[$0] : nil }.filter { $0.id != uid }
    }

    @ViewBuilder var maker: some View {
        HelpHint(PairS.help)
        HStack(spacing: Tokens.s2) {
            FlatButton(PairS.thisFirst, kind: .ghost, active: thisFirst, compact: true) { thisFirst = true }
            FlatButton(PairS.otherFirst, kind: .ghost, active: !thisFirst, compact: true) { thisFirst = false }
            Image(systemName: "info.circle").font(.system(size: 10)).foregroundStyle(Tokens.faint).help(PairS.directionHelp)
        }
        if let p = partner, let t = library.track(id: p) {
            HStack(spacing: Tokens.s2) {
                Art(id: p, size: 22)
                Text("\(thisFirst ? "→" : "←") \(t.title) — \(t.artist)").font(Typo.body(12.5, .medium)).foregroundStyle(Tokens.text).lineLimit(1)
                Text([t.bpm.map { "\($0) BPM" }, t.key].compactMap { $0 }.joined(separator: " · ")).font(Typo.mono(10.5)).foregroundStyle(Tokens.faint)
                Spacer()
                IconButton("xmark", size: 10, help: PairS.search) { partner = nil; searchFocus = true }
            }
        } else {
            FlatSearchField(PairS.search, text: $query, focus: $searchFocus) { if let f = results.first { partner = f.id } }
            ForEach(results) { t in
                Button { partner = t.id } label: {
                    HStack(spacing: Tokens.s2) {
                        Art(id: t.id, size: 18)
                        Text("\(t.title) — \(t.artist)").font(Typo.body(12)).foregroundStyle(Tokens.text).lineLimit(1)
                        Spacer()
                        if pairs.between(uid, t.id) != nil { Image(systemName: "link").font(.system(size: 10)).foregroundStyle(Tokens.cyan) }
                        Text([t.bpm.map { "\($0)" }, t.key].compactMap { $0 }.joined(separator: " · ")).font(Typo.mono(10.5)).foregroundStyle(Tokens.faint)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
        }
        TextField(PairS.note, text: $note).textFieldStyle(.plain).font(Typo.body(12.5))
            .padding(.vertical, 5).overlay(alignment: .bottom) { Hairline() }
        HStack(spacing: Tokens.s4) {
            cuePicker(PairS.exitAt, $exitCue)
            cuePicker(PairS.entryAt, $entryCue)
        }
        HStack {
            Spacer()
            FlatButton(PairS.remember, icon: "link", kind: .primary) { save() }
                .keyboardShortcut(.defaultAction)
                .disabled(partner == nil)
        }
    }

    func cuePicker(_ title: String, _ v: Binding<String>) -> some View {
        HStack(spacing: 6) {
            Text(title).font(Typo.small).foregroundStyle(Tokens.muted)
            Picker("", selection: v) {
                Text(PairS.noCue).tag("")
                Text(PairS.loadCue).tag("load")
                ForEach(["A", "B", "C", "D", "E", "F", "G", "H"], id: \.self) { s in Text(PairS.hot(s)).tag("hot:\(s)") }
            }
            .labelsHidden().fixedSize()
        }
    }

    func save() {
        guard let p = partner else { return }
        let (a, b) = thisFirst ? (uid, p) : (p, uid)
        let n = note.trimmingCharacters(in: .whitespaces)
        Task {
            await pairs.add(from: a, to: b, note: n.isEmpty ? nil : n, exitCue: exitCue.isEmpty ? nil : exitCue,
                            entryCue: entryCue.isEmpty ? nil : entryCue)
            partner = nil; query = ""; note = ""; exitCue = ""; entryCue = ""
        }
    }

    // MARK: existing pairs (the "why" view)

    @ViewBuilder var existing: some View {
        let mine = pairs.pairs(of: uid)
        Text("\(PairS.pairsHead) (\(mine.count))").labelStyle(10, color: Tokens.muted, tracking: 1.4)
        if mine.isEmpty {
            Text(PairS.noPairs).font(Typo.small).foregroundStyle(Tokens.faint).fixedSize(horizontal: false, vertical: true)
        }
        ForEach(mine) { p in pairRow(p) }
    }

    func names(_ p: TrackPair) -> String {
        let a = library.track(id: p.from)?.title ?? p.from, b = library.track(id: p.to)?.title ?? p.to
        return "\(a)  →  \(b)"
    }

    func pairRow(_ p: TrackPair) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: Tokens.s2) {
                Image(systemName: "link").font(.system(size: 10)).foregroundStyle(Tokens.cyan)
                Text(names(p)).font(Typo.body(12.5, .medium)).foregroundStyle(Tokens.text).lineLimit(1)
                Spacer()
                IconButton("square.and.pencil", size: 10, help: PairS.editNote) { editing = p.id; editText = p.note ?? "" }
                IconButton("trash", size: 10, help: PairS.forget) { pairs.remove(p) }
            }
            if editing == p.id {
                TextField(PairS.note, text: $editText).textFieldStyle(.plain).font(Typo.body(12))
                    .onSubmit { let t = editText; editing = nil; Task { await pairs.edit(p, note: t) } }
                    .onExitCommand { editing = nil }
                    .padding(.vertical, 3).overlay(alignment: .bottom) { Hairline() }
            } else if let n = p.note {
                Text(n).font(Typo.body(12)).foregroundStyle(Tokens.muted)
            }
            let cues = [PairS.cueName(p.exit_cue).map { "\(PairS.exitAt): \($0)" }, PairS.cueName(p.entry_cue).map { "\(PairS.entryAt): \($0)" },
                        p.exit_ms.map { "\(PairS.exitAt) ≈ \(Track.format(seconds: $0 / 1000))" }].compactMap { $0 }
            if !cues.isEmpty { Text(cues.joined(separator: " · ")).font(Typo.mono(10.5)).foregroundStyle(Tokens.faint) }
            Text(PairS.why(p)).font(Typo.body(10.5)).foregroundStyle(Tokens.faint)
        }
        .padding(.vertical, 4)
    }

    @ViewBuilder var suggestions: some View {
        let s = pairs.suggestions(of: uid)
        if !s.isEmpty {
            Hairline()
            HStack(spacing: 6) {
                Text("\(PairS.suggestedHead) (\(s.count))").labelStyle(10, color: Tokens.muted, tracking: 1.4)
                Image(systemName: "info.circle").font(.system(size: 10)).foregroundStyle(Tokens.faint).help(PairS.suggestedHelp)
            }
            ForEach(s) { p in
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: Tokens.s2) {
                        Text(names(p)).font(Typo.body(12.5)).foregroundStyle(Tokens.text).lineLimit(1)
                        Spacer()
                        FlatButton(PairS.confirm, kind: .outline, compact: true) { Task { await pairs.confirm(p) } }
                        FlatButton(PairS.dismiss, kind: .ghost, compact: true) { Task { await pairs.dismiss(p) } }
                    }
                    Text(PairS.evidence(p)).font(Typo.body(10.5)).foregroundStyle(Tokens.faint)
                }
                .padding(.vertical, 4)
            }
        }
    }
}

// MARK: - Perform

/// Deck header: "⇄ Pairs with A" when the track on another deck pairs into this one (tooltip: note, cues, why).
struct PairDeckBadge: View {
    let d: Int
    let model: PerformModel
    @Environment(AppModel.self) private var app

    var body: some View {
        if let (o, p) = match {
            HStack(spacing: 3) {
                Image(systemName: "link").font(.system(size: 9, weight: .semibold))
                Text(PairS.withDeck(o)).font(Typo.body(10.5, .medium)).lineLimit(1)
            }
            .foregroundStyle(Tokens.cyan)
            .fixedSize()
            .help([PairS.withDeck(o), p.note, PairS.cueName(p.exit_cue).map { "\(PairS.exitAt): \($0)" },
                   PairS.cueName(p.entry_cue).map { "\(PairS.entryAt): \($0)" }, PairS.why(p)].compactMap { $0 }.joined(separator: "\n"))
            .onTapGesture { if let id = model.trackIDs[d] { PairsUI.shared.open(id) } }
        }
    }

    private var match: (Int, TrackPair)? {
        _ = app.pairs.revision
        guard let me = model.trackIDs[d] else { return nil }
        for o in 0..<model.deckCount where o != d {
            if let other = model.trackIDs[o], let p = app.pairs.pair(from: other, to: me) { return (o, p) }
        }
        return nil
    }
}

/// Browser header: one tap remembers the two playing decks as a pair (lit when they already are one).
struct PerformPairButton: View {
    let model: PerformModel
    var compact = false
    @Environment(AppModel.self) private var app

    var body: some View {
        let two = PairsUI.shared.playingPair(model)
        let lit = two.flatMap { t in model.trackIDs[t.a].flatMap { a in model.trackIDs[t.b].map { app.pairs.pair(from: a, to: $0) != nil } } } ?? false
        PerformDeckButton(title: compact ? "" : PairS.button, icon: "link", lit: lit, color: Tokens.cyan,
                          reason: two == nil ? PairS.needTwo : nil,
                          help: two.map { PairS.rememberHelp($0.a, $0.b) } ?? PairS.needTwo, height: 24,
                          onRefuse: { model.refuse(nil, $0) }) {
            if !lit { PairsUI.shared.rememberPlaying(model) }
            else if let t = two, let id = model.trackIDs[t.b] { PairsUI.shared.open(id) }
        }
        .uiAnchor("perform.pair")
    }
}

/// Browser header: the Pairs filter (partners of the loaded tracks).
struct PerformPairsFilter: View {
    let model: PerformModel
    @Bindable var state: PerformBrowserState
    var compact = false

    var body: some View {
        let any = model.trackIDs.contains { $0 != nil }
        PerformDeckButton(title: compact ? "" : PairS.filter, icon: "link.circle", lit: state.onlyPairs, color: Tokens.cyan,
                          reason: any || state.onlyPairs ? nil : PairS.filterNoDeck, help: PairS.filterHelp, height: 24,
                          onRefuse: { model.refuse(nil, $0) }) { state.onlyPairs.toggle() }
    }
}
