import AppKit
import SummitKit
import SummitUI
import SwiftUI

// [library] The smart playlist rule editor: flat lines (no cards), nested AND / OR groups, NOT on any line, the
// whole thing readable as one sentence, a live count while you edit (the table below shows what matches), and
// ✓ / ✗ on every line for the selected track ("why is this here?"). Save is undoable (⌘Z).

@MainActor @Observable
final class SmartEditorModel {
    static let shared = SmartEditorModel()

    /// The smart playlist being edited (nil = editor closed).
    private(set) var playlistID: Int?
    var draft = SmartNode.group()
    private(set) var original = SmartNode.group()
    private(set) var preview: SmartPreview?
    private(set) var fields = SmartFields()
    /// ✓/✗ per line (draft.lines() order) for `explainTrack`.
    private(set) var hits: [Bool]?
    private(set) var explainTrack: String?
    private(set) var error: String?
    @ObservationIgnored private var task: Task<Void, Never>?
    @ObservationIgnored weak var app: AppModel?

    var dirty: Bool { !draft.sameRules(original) }
    func isEditing(_ id: Int?) -> Bool { id != nil && playlistID == id }

    func open(_ p: Playlist, app: AppModel) {
        self.app = app
        playlistID = p.id
        original = p.smartRules
        draft = original
        preview = nil; hits = nil; error = nil
        changed()
        if fields.categories.isEmpty {
            Task { if let f = try? await app.api.smartFields() { fields = f } }
        }
    }

    func close() { playlistID = nil; task?.cancel(); hits = nil }

    func save() {
        guard let id = playlistID, let app else { return }
        app.playlists.setRules(id, draft)
        original = draft
    }

    func revert() { draft = original; changed() }

    /// Edit the draft at a path; the count follows (debounced).
    func edit(_ path: [Int], _ f: (inout SmartNode) -> Void) { draft.update(path, f); changed() }
    func remove(_ path: [Int]) { draft.remove(path); changed() }
    func add(_ n: SmartNode, at path: [Int]) { draft.add(n, at: path); changed() }

    func changed() {
        task?.cancel()
        let rules = draft
        let track = explainTrack
        task = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(140))
            guard !Task.isCancelled, let self, let api = self.app?.api else { return }
            do {
                let p = try await api.smartPreview(rules)
                guard !Task.isCancelled else { return }
                self.preview = p; self.error = nil
                if let track { self.hits = try? await api.smartExplain(rules, track: track) }
            } catch {
                self.error = error.summitMessage
            }
        }
    }

    func explain(_ track: String?) {
        explainTrack = track
        hits = nil
        guard let track, let api = app?.api else { return }
        let rules = draft
        Task { [weak self] in self?.hits = try? await api.smartExplain(rules, track: track) }
    }
}

@MainActor enum SmartS {
    static var newSmart: String { L("sm.new", en: "New Smart Playlist", ja: "新しいスマートプレイリスト") }
    static var smartButton: String { L("sm.button", en: "Smart", ja: "スマート") }
    static var smartTip: String { L("sm.buttonTip", en: "New smart playlist: tracks are chosen by rules (tags, BPM, key, plays, pairs…) and stay up to date", ja: "新しいスマートプレイリスト：ルール（タグ、BPM、キー、再生、ペアなど）で曲が選ばれ、常に最新です") }
    static var kicker: String { L("sm.kicker", en: "Smart", ja: "スマート") }
    static var editRules: String { L("sm.editRules", en: "Edit Rules", ja: "ルールを編集") }
    static var editRulesTip: String { L("sm.editRulesTip", en: "Change what this smart playlist picks; the list updates as you type", ja: "このスマートプレイリストの条件を変えます。入力に合わせて一覧が変わります") }
    static var convert: String { L("sm.convert", en: "Convert to Playlist", ja: "通常のプレイリストに変換") }
    static var convertTip: String { L("sm.convertTip", en: "Make a normal playlist with the tracks it has now (the smart one stays). Exports to rekordbox and USB take this snapshot automatically.", ja: "今の曲で通常のプレイリストを作ります（スマートの方は残ります）。rekordbox / USB への書き出しは自動でこのスナップショットになります。") }
    static var save: String { L("sm.save", en: "Save Rules", ja: "ルールを保存") }
    static var revert: String { L("sm.revert", en: "Revert", ja: "元に戻す") }
    static var done: String { L("sm.done", en: "Done", ja: "完了") }
    static var all: String { L("sm.allOf", en: "All of", ja: "すべて満たす") }
    static var any: String { L("sm.anyOf", en: "Any of", ja: "いずれかを満たす") }
    static var notToggle: String { L("sm.notToggle", en: "NOT", ja: "以外") }
    static var notTip: String { L("sm.notTip", en: "Invert this line: match tracks that don't fit it", ja: "この行を反転：当てはまらない曲を選びます") }
    static var addRule: String { L("sm.addRule", en: "Rule", ja: "ルール") }
    static var addGroup: String { L("sm.addGroup", en: "Group", ja: "グループ") }
    static var addRuleTip: String { L("sm.addRuleTip", en: "Add a rule here", ja: "ここにルールを追加") }
    static var addGroupTip: String { L("sm.addGroupTip", en: "Add a group (for OR inside AND, or the other way round)", ja: "グループを追加（AND の中に OR など）") }
    static var removeTip: String { L("sm.removeTip", en: "Remove this line", ja: "この行を削除") }
    static var ofThese: String { L("sm.ofThese", en: "of these", ja: "") }
    static var contains: String { L("sm.op.contains", en: "contains", ja: "を含む") }
    static var isOp: String { L("sm.op.is", en: "is", ja: "が一致") }
    static var min: String { L("sm.min", en: "min", ja: "最小") }
    static var max: String { L("sm.max", en: "max", ja: "最大") }
    static var days: String { L("sm.daysUnit", en: "days", ja: "日") }
    static var hours: String { L("sm.hoursUnit", en: "hours", ja: "時間") }
    static var inLast: String { L("sm.inLast", en: "in the last", ja: "直近") }
    static var never: String { L("sm.neverOpt", en: "never", ja: "一度もない") }
    static var within: String { L("sm.withinOpt", en: "within", ja: "以内") }
    static var anyPair: String { L("sm.anyPair", en: "any track", ja: "どの曲とでも") }
    static var pairWith: String { L("sm.pairWith", en: "with", ja: "相手") }
    static var pickTag: String { L("sm.pickTag2", en: "Pick a tag", ja: "タグを選ぶ") }
    static var pickKeys: String { L("sm.pickKeys", en: "Pick keys", ja: "キーを選ぶ") }
    static var pickTypes: String { L("sm.pickTypes", en: "Pick types", ja: "形式を選ぶ") }
    static func count(_ n: Int, _ ms: Double) -> String { L("sm.count", en: "{n} tracks match · {ms} ms", ja: "{n} 曲が一致 · {ms} ms", ["n": n.formatted(), "ms": String(format: "%.1f", ms)]) }
    static var help: String { L("sm.help", en: "All of = every line must fit (AND). Any of = at least one (OR). NOT turns a line around. Add a Group to put an OR inside an AND. Tags include the tags under them (House finds Deep House).", ja: "「すべて満たす」= 全行に当てはまる（AND）。「いずれかを満たす」= どれか 1 行（OR）。「以外」で行を反転。AND の中に OR を入れるにはグループを追加。タグは下位のタグも含みます（House で Deep House も）。") }
    static var whyHint: String { L("sm.whyHint", en: "Select a track below to see which lines it meets (✓ / ✗).", ja: "下の曲を選ぶと、どの行に当てはまるか（✓ / ✗）が見えます。") }
    static var keysHint: String { L("sm.keysHint", en: "⌘↩ saves · Esc closes · Tab moves between fields", ja: "⌘↩ で保存 · Esc で閉じる · Tab で項目を移動") }
    static var emptyTitle: String { L("sm.emptyTitle", en: "Nothing matches", ja: "一致する曲がありません") }
    static var emptyHow: String { L("sm.emptyHow", en: "No track meets these rules right now. Loosen a rule, or switch a group from All to Any.", ja: "今この条件に当てはまる曲はありません。条件をゆるめるか、グループを「すべて」から「いずれか」に変えてください。") }
    static var hint: String { L("sm.hint", en: "Smart playlist: tracks follow the rules and stay up to date. Drag-in and reordering are off; Convert to Playlist makes an editable copy.", ja: "スマートプレイリスト：曲はルールで決まり、常に最新です。ドラッグでの追加や並べ替えはできません。「通常のプレイリストに変換」で編集できるコピーを作ります。") }
}

struct SmartRuleEditor: View {
    @Bindable var m: SmartEditorModel
    /// Short windows: fewer lines show before the list scrolls (the track table keeps its room).
    var short = false
    @Environment(AppModel.self) private var app
    @Environment(LibraryStore.self) private var library

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .firstTextBaseline, spacing: Tokens.s3) {
                Text(m.draft.sentence(title: { library.track(id: $0)?.title }))
                    .font(Typo.body(13.5, .medium)).foregroundStyle(Tokens.hi)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
                    .uiAnchor("smart.sentence")
                Spacer(minLength: Tokens.s3)
                if let p = m.preview {
                    Text(SmartS.count(p.count, p.ms)).font(Typo.mono(11)).foregroundStyle(Tokens.tube).fixedSize()
                }
            }
            .padding(.bottom, Tokens.s2)
            HelpHint(SmartS.help).padding(.bottom, Tokens.s2)
            if let e = m.error { Text(e).font(Typo.small).foregroundStyle(Tokens.danger) }
            let lines = m.draft.lines()
            ScrollView(.vertical) {
                VStack(spacing: 0) {
                    ForEach(Array(lines.enumerated()), id: \.element.node.id) { i, l in
                        SmartLine(m: m, path: l.path, depth: l.depth, node: l.node, hit: m.hits.flatMap { $0.indices.contains(i) ? $0[i] : nil })
                        Hairline(color: Tokens.lineSoft)
                    }
                }
            }
            .frame(height: min(CGFloat(lines.count) * 31, short ? 124 : 250))
            HStack(spacing: Tokens.s2) {
                Text(m.explainTrack == nil ? SmartS.whyHint : SmartS.keysHint).font(Typo.body(10.5)).foregroundStyle(Tokens.faint).lineLimit(1)
                Spacer()
                FlatButton(SmartS.revert, kind: .ghost, compact: true) { m.revert() }.disabled(!m.dirty)
                FlatButton(m.dirty ? SmartS.save : SmartS.done, icon: m.dirty ? "checkmark" : nil, kind: m.dirty ? .primary : .outline, compact: true) {
                    if m.dirty { m.save() } else { m.close() }
                }
                .keyboardShortcut(.return, modifiers: .command)
                .tip(m.dirty ? SmartS.save : SmartS.done, key: "⌘↩")
            }
            .padding(.top, Tokens.s2)
        }
        .padding(.horizontal, Tokens.s4).padding(.vertical, Tokens.s3)
        .onExitCommand { if !m.dirty { m.close() } else { m.revert() } }
    }
}

struct SmartLine: View {
    @Bindable var m: SmartEditorModel
    let path: [Int]
    let depth: Int
    let node: SmartNode
    let hit: Bool?
    @Environment(AppModel.self) private var app
    @Environment(LibraryStore.self) private var library

    var body: some View {
        HStack(spacing: Tokens.s2) {
            Group {
                if let hit {
                    Image(systemName: hit ? "checkmark" : "xmark").font(.system(size: 9.5, weight: .bold))
                        .foregroundStyle(hit ? Tokens.green : Tokens.danger)
                } else { Color.clear }
            }
            .frame(width: 12)
            Color.clear.frame(width: CGFloat(depth) * 18, height: 1)
            notToggle
            if node.isGroup { groupControls } else { ruleControls }
            Spacer(minLength: Tokens.s2)
            if node.isGroup {
                IconButton("plus", size: 10, help: SmartS.addRuleTip) { m.add(.rule(.tag), at: path) }
                    .overlay(alignment: .trailing) { EmptyView() }
                Button(SmartS.addGroup) { m.add(.group(any: !node.any, [.rule(.tag)]), at: path) }
                    .buttonStyle(FlatButtonStyle(.ghost, compact: true)).tip(SmartS.addGroupTip)
            }
            if !path.isEmpty {
                IconButton("xmark", size: 10, help: SmartS.removeTip) { m.remove(path) }
            }
        }
        .frame(minHeight: 30)
    }

    var notToggle: some View {
        Button { m.edit(path) { $0.not.toggle() } } label: {
            Text(SmartS.notToggle).font(Typo.label(10, node.not ? .bold : .medium)).tracking(1)
                .foregroundStyle(node.not ? Tokens.danger : Tokens.faint.opacity(0.7))
                .padding(.horizontal, 5).padding(.vertical, 2)
                .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(node.not ? Tokens.danger.opacity(0.6) : .clear, lineWidth: 1))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .tip(SmartS.notTip)
    }

    @ViewBuilder var groupControls: some View {
        Menu(node.any ? SmartS.any : SmartS.all) {
            Button(SmartS.all) { m.edit(path) { $0.any = false } }
            Button(SmartS.any) { m.edit(path) { $0.any = true } }
        }
        .menuStyle(.borderlessButton).fixedSize()
        .font(Typo.body(12, .semibold))
        if !SmartS.ofThese.isEmpty { Text(SmartS.ofThese).font(Typo.body(12)).foregroundStyle(Tokens.muted) }
    }

    @ViewBuilder var ruleControls: some View {
        Menu(node.field.label) {
            ForEach(Array(SmartField.menu.enumerated()), id: \.offset) { i, group in
                if i > 0 { Divider() }
                ForEach(group, id: \.self) { f in
                    Button(f.label) { m.edit(path) { n in let keepNot = n.not; n = .rule(f, not: keepNot); n.id = node.id } }
                }
            }
        }
        .menuStyle(.borderlessButton).fixedSize()
        .font(Typo.body(12, .medium))
        value
    }

    func number(_ get: Double?, _ placeholder: String, _ set: @escaping (Double?) -> Void) -> some View {
        TextField(placeholder, text: Binding(get: { get.map(SmartNodeFormat.n) ?? "" },
                                             set: { set(Double($0.replacingOccurrences(of: ",", with: ".")).map { $0 }) }))
            .textFieldStyle(.plain).font(Typo.mono(12)).frame(width: 52)
            .padding(.vertical, 2).overlay(alignment: .bottom) { Hairline() }
    }

    @ViewBuilder var value: some View {
        switch node.field.shape {
        case .tag:
            Menu(node.value.isEmpty ? SmartS.pickTag : (node.value.split(separator: ":", maxSplits: 1).last.map(String.init) ?? node.value)) {
                ForEach(m.fields.categories, id: \.name) { c in
                    Menu(c.name) {
                        ForEach(c.tags, id: \.name) { t in
                            Button("\(t.parent.map { "\($0) › " } ?? "")\(t.name)  (\(t.count))") { m.edit(path) { $0.value = "\(c.name):\(t.name)" } }
                        }
                    }
                }
            }
            .menuStyle(.borderlessButton).fixedSize().font(Typo.body(12))
        case .text:
            Picker("", selection: Binding(get: { node.op }, set: { v in m.edit(path) { $0.op = v } })) {
                Text(SmartS.contains).tag("contains"); Text(SmartS.isOp).tag("is")
            }
            .labelsHidden().fixedSize()
            TextField("", text: Binding(get: { node.value }, set: { v in m.edit(path) { $0.value = v } }))
                .textFieldStyle(.plain).font(Typo.body(12)).frame(minWidth: 120, maxWidth: 220)
                .padding(.vertical, 2).overlay(alignment: .bottom) { Hairline() }
        case .range:
            number(node.min, SmartS.min) { v in m.edit(path) { $0.min = v } }
            Text("–").foregroundStyle(Tokens.faint)
            number(node.max, SmartS.max) { v in m.edit(path) { $0.max = v } }
        case .keys:
            multi(node.values, all: m.fields.keys, empty: SmartS.pickKeys)
        case .types:
            multi(node.values, all: m.fields.types.map(\.name), empty: SmartS.pickTypes)
        case .days:
            Text(SmartS.inLast).font(Typo.body(12)).foregroundStyle(Tokens.muted)
            number(node.days, "30") { v in m.edit(path) { $0.days = v } }
            Text(SmartS.days).font(Typo.body(12)).foregroundStyle(Tokens.muted)
        case .lastPlayed:
            Picker("", selection: Binding(get: { node.never }, set: { v in m.edit(path) { $0.never = v } })) {
                Text(SmartS.within).tag(false); Text(SmartS.never).tag(true)
            }
            .labelsHidden().fixedSize()
            if !node.never {
                number(node.days, "30") { v in m.edit(path) { $0.days = v } }
                Text(SmartS.days).font(Typo.body(12)).foregroundStyle(Tokens.muted)
            }
        case .hours:
            Text(SmartS.inLast).font(Typo.body(12)).foregroundStyle(Tokens.muted)
            number(node.days, "12") { v in m.edit(path) { $0.days = v } }
            Text(SmartS.hours).font(Typo.body(12)).foregroundStyle(Tokens.muted)
        case .pair:
            Text(SmartS.pairWith).font(Typo.body(12)).foregroundStyle(Tokens.muted)
            Menu(node.value.isEmpty ? SmartS.anyPair : (library.track(id: node.value)?.title ?? node.value)) {
                Button(SmartS.anyPair) { m.edit(path) { $0.value = "" } }
                Divider()
                ForEach(pairedTracks, id: \.id) { t in
                    Button("\(t.title) — \(t.artist)") { m.edit(path) { $0.value = t.id } }
                }
            }
            .menuStyle(.borderlessButton).fixedSize().font(Typo.body(12))
        case .flag:
            EmptyView()
        }
    }

    var pairedTracks: [Track] {
        let ids = Set(app.pairs.pairs.flatMap { [$0.from, $0.to] })
        return library.tracks(ids: Array(ids)).sorted { $0.title.localizedStandardCompare($1.title) == .orderedAscending }.prefix(80).map { $0 }
    }

    func multi(_ chosen: [String], all: [String], empty: String) -> some View {
        Menu(chosen.isEmpty ? empty : chosen.map { $0.uppercased() }.joined(separator: " / ")) {
            ForEach(all, id: \.self) { k in
                Button { m.edit(path) { n in if let i = n.values.firstIndex(of: k) { n.values.remove(at: i) } else { n.values.append(k) } } } label: {
                    if chosen.contains(k) { Label(k.uppercased(), systemImage: "checkmark") } else { Text(k.uppercased()) }
                }
            }
        }
        .menuStyle(.borderlessButton).fixedSize().font(Typo.body(12))
    }
}

/// Number text for the editor's fields.
enum SmartNodeFormat {
    static func n(_ d: Double) -> String { d.rounded() == d ? String(Int(d)) : String(format: "%.1f", d) }
}
