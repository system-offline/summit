import AppKit
import SummitKit
import SummitUI
import SwiftUI

// [tagpanel] The tag panel: every tag as a checkbox, by category, on the right of Library and Playlists. It tags the
// table's selection: one track → checked = has it; several → all / some (dash) / none, and a click on a dash or an
// empty box adds the tag to all of them, on a checked box removes it from all. Each click is one TagStore batch (the
// same path as the right-click menu and ⌘T): instant locally, one core write, one ⌘Z.
// Type to filter; ↩ on a name no tag has creates it (in the category picked on that row); ↓ moves into the list,
// where ↑↓ move and Space toggles; Esc clears the filter, then gives the table its focus back.
// Toggle: the header's tag-square button or ⌥⌘T. Open / width are remembered (TagPanelPrefs). Nothing is guessed:
// only the DJ's own clicks tag.

@MainActor enum TagPanelS {
    static var title: String { L("tp.title", en: "Tags") }
    static var toggleHelp: String { L("tp.toggle", en: "Tag panel: tick tags on the selected tracks") }
    static var menuItem: String { L("tp.menu", en: "Show Tag Panel") }
    static var close: String { L("tp.close", en: "Close the tag panel") }
    static var filterPh: String { L("tp.filterPh", en: "Filter or create a tag") }
    static var selectFirst: String { L("tp.selectFirst", en: "Select tracks to tag them") }
    static var selectHow: String { L("tp.selectHow", en: "Click a track in the list (⌘-click or ⇧-click for several), then tick its tags here.") }
    static func selected(_ n: Int) -> String { n == 1 ? L("tp.sel1", en: "1 track") : L("tp.selN", en: "{n} tracks", ["n": n.formatted()]) }
    static func create(_ name: String) -> String { L("tp.create", en: "Create tag “{t}” in", ["t": name]) }
    static var newCategory: String { L("tp.newCat", en: "New category") }
    static var newCategoryPh: String { L("tp.newCatPh", en: "Category name, ↩") }
    static var emptyCategory: String { L("tp.emptyCat", en: "No tags yet: type a name above, pick this category, ↩") }
    static var noMatch: String { L("tp.noMatch", en: "No tag matches") }
    static var hint: String { L("tp.hint", en: "↓ then Space ticks · ↩ creates · Esc back to the list") }
    static var actionAdd: String { L("tag.add", en: "Add Tag") }
    static var actionRemove: String { L("tag.remove", en: "Remove Tag") }
}

/// Remembered across launches, in `FastPrefs` (a write to UserDefaults.standard re-evaluates every @AppStorage view in
/// the window): `TagPanelPrefs.state` is observable; the old standard keys are read once and migrated.
enum TagPanelPrefs {
    static let openKey = "tagPanel.open"
    static let widthKey = "tagPanel.width"
    static let categoryKey = "tagPanel.createCategory"
    static let defaultWidth: Double = 280
    static let widthRange: ClosedRange<Double> = 220...420
    /// The track table keeps at least this much (index, title, artist, BPM, key, time stay visible: FitScrollView
    /// hides Artist under ~520 pt).
    static let tableMin: CGFloat = 560

    /// The panel's width for a stored width in `available` points (table + panel): never below the panel's minimum,
    /// and never so wide the table drops under `tableMin`.
    static func width(stored: Double, available: CGFloat) -> CGFloat {
        let w = CGFloat(min(max(stored, widthRange.lowerBound), widthRange.upperBound))
        return max(CGFloat(widthRange.lowerBound) - 40, min(w, available - tableMin - 1))
    }

    @MainActor @Observable final class State {
        var open: Bool { didSet { if open != oldValue { TagPanelPrefs.store(open, openKey) } } }
        var width: Double { didSet { if width != oldValue { TagPanelPrefs.store(width, widthKey) } } }
        init() {
            open = TagPanelPrefs.read(openKey) as? Bool ?? false
            width = TagPanelPrefs.read(widthKey) as? Double ?? TagPanelPrefs.defaultWidth
        }
        /// Tests (FastPrefs.reset): back to what's stored.
        func reload() {
            open = TagPanelPrefs.read(openKey) as? Bool ?? false
            width = TagPanelPrefs.read(widthKey) as? Double ?? TagPanelPrefs.defaultWidth
        }
    }
    @MainActor static let state = State()

    @MainActor static func read(_ k: String) -> Any? { FastPrefs.store.object(forKey: k) ?? UserDefaults.standard.object(forKey: k) }
    @MainActor static func store(_ v: Any?, _ k: String) {
        if let v { FastPrefs.store.set(v, forKey: k) } else { FastPrefs.store.removeObject(forKey: k) }
        if UserDefaults.standard.object(forKey: k) != nil { UserDefaults.standard.removeObject(forKey: k) }
    }

    @MainActor static func toggle() { state.open.toggle() }
}

/// The panel's state (one panel is on screen at a time: Library or Playlists).
@MainActor @Observable
final class TagPanelModel {
    static let shared = TagPanelModel()

    var query = ""
    /// Index into `items` (nil: nothing highlighted).
    var cursor: Int?
    /// Categories made here that have no tag yet (the core creates a category with its first tag).
    var pending: [String] = []
    var addingCategory = false
    var newCategory = ""
    var createCategory: String = TagPanelPrefs.read(TagPanelPrefs.categoryKey) as? String ?? "" {
        didSet { TagPanelPrefs.store(createCategory, TagPanelPrefs.categoryKey) }
    }

    struct Section: Identifiable {
        var id: String { name }
        var name: String
        var category: Int?
        var tags: [TagInfo]
    }

    enum Item: Hashable { case tag(Int), create(String) }

    func sections(_ s: TagStore) -> [Section] {
        let words = BrowseModel.words(query)
        func hit(_ hay: String) -> Bool {
            let h = BrowseModel.words(hay).joined(separator: " ")
            return words.allSatisfy { h.contains($0) }
        }
        var out: [Section] = []
        for c in s.categories {
            let all = s.tags(in: c.id)
            let ts = words.isEmpty || hit(c.name) ? all : all.filter { hit($0.name) }
            if !ts.isEmpty || words.isEmpty { out.append(Section(name: c.name, category: c.id, tags: ts)) }
        }
        for p in pending where s.category(named: p) == nil && (words.isEmpty || hit(p)) {
            out.append(Section(name: p, category: nil, tags: []))
        }
        return out
    }

    /// The name ↩ would create, when the filter names no tag.
    func createName(_ s: TagStore) -> String? {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty, !s.tags.contains(where: { $0.name.caseInsensitiveCompare(q) == .orderedSame }) else { return nil }
        return q
    }

    /// What ↑↓ walk through, in screen order.
    func items(_ s: TagStore) -> [Item] { items(s, sections(s)) }
    func items(_ s: TagStore, _ sections: [Section]) -> [Item] {
        var out = sections.flatMap { $0.tags.map { Item.tag($0.id) } }
        if let n = createName(s) { out.append(.create(n)) }
        return out
    }

    /// The category a new tag goes in: the one picked last if it still exists (or is pending), else the first.
    func targetCategory(_ s: TagStore) -> String {
        if !createCategory.isEmpty, s.category(named: createCategory) != nil || pending.contains(createCategory) { return createCategory }
        return s.categories.first?.name ?? pending.first ?? "Sound"
    }

    // MARK: actions

    func activate(_ item: Item, ids: [String], store s: TagStore) {
        switch item {
        case .tag(let id):
            guard !ids.isEmpty else { return }
            let adds = TagCheck(s.coverage(ids)[id] ?? 0, of: Set(ids).count).clickAdds
            s.toggle(id, for: ids, actionName: adds ? TagPanelS.actionAdd : TagPanelS.actionRemove)
        case .create(let name):
            let cat = targetCategory(s)
            Task {
                guard let id = await s.create(name: name, categoryName: cat) else { return }
                if !ids.isEmpty { s.add(id, to: ids, actionName: TagPanelS.actionAdd) }
                self.pending.removeAll { s.category(named: $0) != nil }
                self.query = ""
                self.cursor = nil
            }
        }
    }

    func addCategory(_ s: TagStore) {
        let n = newCategory.trimmingCharacters(in: .whitespacesAndNewlines)
        newCategory = ""
        addingCategory = false
        guard !n.isEmpty else { return }
        if let c = s.category(named: n) { createCategory = c.name; return }
        if !pending.contains(where: { $0.caseInsensitiveCompare(n) == .orderedSame }) { pending.append(n) }
        createCategory = n
    }

    enum Key { case up, down, toggle, submit, escape }
    enum Outcome { case handled, focusList, focusField, focusTable, ignored }

    /// Keys (the view maps key presses here; tests call it directly).
    @discardableResult
    func handle(_ k: Key, ids: [String], store s: TagStore) -> Outcome {
        let items = items(s)
        switch k {
        case .down:
            guard !items.isEmpty else { return .handled }
            cursor = min((cursor ?? -1) + 1, items.count - 1)
            return .focusList
        case .up:
            guard let c = cursor else { return .handled }
            if c == 0 { cursor = nil; return .focusField }
            cursor = c - 1
            return .focusList
        case .toggle:
            guard let c = cursor, items.indices.contains(c) else { return .ignored }
            activate(items[c], ids: ids, store: s)
            return .handled
        case .submit:
            if let c = cursor, items.indices.contains(c) { activate(items[c], ids: ids, store: s); return .handled }
            if let n = createName(s), items.count == 1 || !items.contains(where: { if case .tag = $0 { return true }; return false }) {
                activate(.create(n), ids: ids, store: s)
            } else if let first = items.first, !query.isEmpty {
                // A typed name only ever adds: the match may not be the tag meant, and taking it off every song must be
                // a choice (its tick, or ↓ and Space).
                if case .tag(let id) = first, !ids.isEmpty, !TagCheck(s.coverage(ids)[id] ?? 0, of: Set(ids).count).clickAdds { return .handled }
                activate(first, ids: ids, store: s)
            }
            return .handled
        case .escape:
            if !query.isEmpty { query = ""; cursor = nil; return .focusField }
            cursor = nil
            return .focusTable
        }
    }

    /// Give the focus back to the visible track table (the one with a selection first).
    static func focusTable() {
        guard let w = NSApp.keyWindow ?? NSApp.mainWindow, let root = w.contentView else { return }
        func tables(_ v: NSView) -> [NSTableView] {
            var out: [NSTableView] = []
            if let t = v as? NSTableView, t.delegate is TrackRowsProviding, !t.isHiddenOrVeiled, t.visibleRect.width > 0 { out.append(t) }
            for s in v.subviews { out += tables(s) }
            return out
        }
        let ts = tables(root)
        if let t = ts.first(where: { !$0.selectedRowIndexes.isEmpty }) ?? ts.first { w.makeFirstResponder(t) }
    }
}

/// Content (the track list) with the tag panel on its right when it's open. The panel takes its width from the
/// content (capped so the table keeps its essential columns); the divider resizes it.
struct TagPanelSplit<Content: View>: View {
    let ids: [String]
    @ViewBuilder let content: () -> Content
    @Bindable private var prefs = TagPanelPrefs.state

    var body: some View {
        let open = prefs.open
        GeometryReader { g in
            HStack(spacing: 0) {
                content().frame(maxWidth: .infinity, maxHeight: .infinity)
                if open {
                    PLPaneDivider(width: $prefs.width, range: TagPanelPrefs.widthRange, defaultWidth: TagPanelPrefs.defaultWidth, leftPane: false)
                        .uiAnchor("tagpanel.divider")
                    TagPanel(ids: ids)
                        .frame(width: TagPanelPrefs.width(stored: prefs.width, available: g.size.width))
                        .frame(maxHeight: .infinity)
                        .uiAnchor("tagpanel")
                }
            }
        }
    }
}

/// The header button that opens / closes it.
struct TagPanelButton: View {
    private var prefs = TagPanelPrefs.state
    var body: some View {
        IconButton("tag.square", size: 12, active: prefs.open, help: TagPanelS.toggleHelp + "  (⌥⌘T)") { prefs.open.toggle() }
            .uiAnchor("tagpanel.toggle")
    }
}

struct TagPanel: View {
    let ids: [String]
    @Environment(AppModel.self) private var app
    @State private var m = TagPanelModel.shared
    @State private var fieldFocus = SearchFocus()   // [aksearch] native field; arrows / Esc via onKey
    @FocusState private var listFocus: Bool
    @FocusState private var categoryFocus: Bool

    var body: some View {
        let s = app.tags
        let _ = s.revision   // re-read the store after every change
        let checks = s.checks(ids)
        let items = m.items(s)
        VStack(spacing: 0) {
            header
            Hairline(color: Tokens.lineSoft)
            NativeSearchField(TagPanelS.filterPh, text: Binding(get: { m.query }, set: { m.query = $0; m.cursor = nil }), focus: fieldFocus,
                onSubmit: { run(.submit) },
                onKey: { k in
                    switch k {
                    case .up: return run(.up) == .handled
                    case .down: return run(.down) == .handled
                    case .escape: return run(.escape) == .handled
                    case .return: return false   // onSubmit
                    }
                })
            .padding(.horizontal, Tokens.s3).padding(.vertical, Tokens.s2)
            .uiAnchor("tagpanel.filter")
            if let n = m.createName(s) { createRow(n, s: s, on: m.cursor.map { items.indices.contains($0) && items[$0] == .create(n) } ?? false) }
            Hairline(color: Tokens.lineSoft)
            if ids.isEmpty {
                VStack(spacing: 6) {
                    Image(systemName: "cursorarrow.click").font(.system(size: 18)).foregroundStyle(Tokens.faint)
                    Text(TagPanelS.selectFirst).font(Typo.body(12.5, .medium)).foregroundStyle(Tokens.text)
                    Text(TagPanelS.selectHow).font(Typo.small).foregroundStyle(Tokens.muted).multilineTextAlignment(.center)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .padding(Tokens.s4).frame(maxWidth: .infinity)
                .uiAnchor("tagpanel.empty")
                Hairline(color: Tokens.lineSoft)
            }
            list(s, checks: checks, items: items)
            Hairline(color: Tokens.lineSoft)
            footer(s)
        }
        .background(Tokens.bg)
        .onKeyPress(phases: .down) { k in key(k) }
        .onChange(of: ids) { m.cursor = nil }
    }

    private var header: some View {
        HStack(spacing: Tokens.s2) {
            Text(TagPanelS.title).labelStyle(10, color: Tokens.muted, tracking: 1.4)
            if !ids.isEmpty {
                Text(TagPanelS.selected(Set(ids).count)).font(Typo.mono(10.5)).foregroundStyle(Tokens.tube).lineLimit(1)
                    .uiAnchor("tagpanel.count")
            }
            Spacer(minLength: 4)
            IconButton("xmark", size: 10, help: TagPanelS.close + "  (⌥⌘T)") { TagPanelPrefs.state.open = false }
                .uiAnchor("tagpanel.close")
        }
        .padding(.leading, Tokens.s3).padding(.trailing, Tokens.s1).frame(height: 34)
    }

    private func list(_ s: TagStore, checks: [Int: TagCheck], items: [TagPanelModel.Item]) -> some View {
        let sections = m.sections(s)
        let index = Dictionary(items.enumerated().map { ($1, $0) }, uniquingKeysWith: { a, _ in a })
        return ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if sections.allSatisfy({ $0.tags.isEmpty }) && !m.query.isEmpty {
                        Text(TagPanelS.noMatch).font(Typo.small).foregroundStyle(Tokens.faint)
                            .padding(.horizontal, Tokens.s3).padding(.vertical, Tokens.s2)
                    }
                    ForEach(sections) { sec in
                        Text(sec.name).labelStyle(9.5, color: Tokens.faint, tracking: 1.4).lineLimit(1)
                            .padding(.horizontal, Tokens.s3).padding(.top, Tokens.s3).padding(.bottom, 4)
                        if sec.tags.isEmpty && m.query.isEmpty {
                            Text(TagPanelS.emptyCategory).font(Typo.small).foregroundStyle(Tokens.faint)
                                .fixedSize(horizontal: false, vertical: true)
                                .padding(.horizontal, Tokens.s3).padding(.bottom, 4)
                        }
                        ForEach(sec.tags) { t in
                            let i = index[.tag(t.id)]
                            row(t, s: s, check: checks[t.id] ?? .off, on: i != nil && i == m.cursor).id(TagPanelModel.Item.tag(t.id))
                        }
                    }
                }
                .padding(.bottom, Tokens.s2)
            }
            .focusable()
            .focusEffectDisabled()
            .focused($listFocus)
            .onChange(of: m.cursor) { _, c in
                if let c, items.indices.contains(c) { proxy.scrollTo(items[c]) }
            }
        }
        .uiAnchor("tagpanel.list")
    }

    private func row(_ t: TagInfo, s: TagStore, check: TagCheck, on: Bool) -> some View {
        let enabled = !ids.isEmpty
        return HStack(spacing: Tokens.s2) {
            TagCheckBox(state: check)
            Circle().fill(Color(nsColor: TagsUI.color(t))).frame(width: 6, height: 6)
            Text(t.name).font(Typo.body(12.5)).foregroundStyle(check == .off ? Tokens.text : Tokens.hi).lineLimit(1)
            Spacer(minLength: 4)
            Text(s.count(of: t.id).formatted()).font(Typo.mono(10)).foregroundStyle(Tokens.faint)
        }
        .padding(.horizontal, Tokens.s3).frame(height: 26)
        .background(on && listFocus ? Tokens.selection : on ? Tokens.hover : .clear)
        .contentShape(Rectangle())
        .opacity(enabled ? 1 : 0.45)
        .onTapGesture {
            guard enabled else { return }
            m.cursor = m.items(s).firstIndex(of: .tag(t.id))
            m.activate(.tag(t.id), ids: ids, store: s)
        }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isButton)
        .accessibilityValue(check == .on ? "on" : check == .mixed ? "mixed" : "off")
    }

    private func createRow(_ name: String, s: TagStore, on: Bool) -> some View {
        HStack(spacing: 6) {
            Image(systemName: "plus").font(.system(size: 10, weight: .semibold)).foregroundStyle(Tokens.sign)
            Text(TagPanelS.create(name)).font(Typo.body(12)).foregroundStyle(Tokens.text).lineLimit(1).truncationMode(.middle)
                .onTapGesture { m.activate(.create(name), ids: ids, store: s) }
            Menu {
                ForEach(s.categories.map(\.name) + m.pending.filter { s.category(named: $0) == nil }, id: \.self) { c in
                    Button(c) { m.createCategory = c }
                }
            } label: {
                Text(m.targetCategory(s)).font(Typo.body(12, .medium))
            }
            .menuStyle(.borderlessButton).fixedSize()
            .uiAnchor("tagpanel.createCategory")
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Tokens.s3).frame(height: 28)
        .background(on ? Tokens.selection : .clear)
        .uiAnchor("tagpanel.create")
    }

    private func footer(_ s: TagStore) -> some View {
        HStack(spacing: Tokens.s2) {
            if m.addingCategory {
                TextField("", text: $m.newCategory, prompt: Text(TagPanelS.newCategoryPh).foregroundStyle(Tokens.faint))
                    .textFieldStyle(.plain).font(Typo.body(12)).focused($categoryFocus)
                    .onSubmit { m.addCategory(s); fieldFocus.focus() }
                    .onExitCommand { m.addingCategory = false; m.newCategory = "" }
                    .onAppear { categoryFocus = true }
                IconButton("xmark", size: 9, help: L("cancel")) { m.addingCategory = false; m.newCategory = "" }
            } else {
                Button { m.addingCategory = true } label: {
                    Label(TagPanelS.newCategory, systemImage: "plus").font(Typo.body(11.5))
                }
                .buttonStyle(.plain).foregroundStyle(Tokens.muted)
                .uiAnchor("tagpanel.newCategory")
                Spacer(minLength: 0)
            }
        }
        .padding(.horizontal, Tokens.s3).frame(height: 32)
        .help(TagPanelS.hint)
    }

    // MARK: keys

    private func key(_ k: KeyPress) -> KeyPress.Result {
        if m.addingCategory && categoryFocus { return .ignored }
        switch k.key {
        case .downArrow: return run(.down)
        case .upArrow: return run(.up)
        case .escape: return run(.escape)
        case .return: return listFocus ? run(.toggle) : .ignored   // the field's own ↩ is onSubmit
        case .space: return listFocus ? run(.toggle) : .ignored
        default:
            // Typing in the list goes to the filter.
            if listFocus, k.modifiers.isDisjoint(with: [.command, .control, .option]), let c = k.characters.first, c.isLetter || c.isNumber {
                m.query += k.characters
                m.cursor = nil
                fieldFocus.focus()
                return .handled
            }
            return .ignored
        }
    }

    @discardableResult
    private func run(_ k: TagPanelModel.Key) -> KeyPress.Result {
        switch m.handle(k, ids: ids, store: app.tags) {
        case .handled: return .handled
        case .ignored: return .ignored
        case .focusList: listFocus = true; return .handled
        case .focusField: fieldFocus.focus(); return .handled
        case .focusTable:
            fieldFocus.resign(); listFocus = false
            TagPanelModel.focusTable()
            return .handled
        }
    }
}

/// A flat checkbox: empty, mixed (a dash) or checked.
struct TagCheckBox: View {
    let state: TagCheck
    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: 3)
                .fill(state == .off ? Color.clear : Tokens.sign)
            RoundedRectangle(cornerRadius: 3)
                .stroke(state == .off ? Tokens.muted.opacity(0.7) : Tokens.sign, lineWidth: 1)
            switch state {
            case .on: Image(systemName: "checkmark").font(.system(size: 8.5, weight: .heavy)).foregroundStyle(Tokens.bg)
            case .mixed: Rectangle().fill(Tokens.bg).frame(width: 7, height: 1.6)
            case .off: EmptyView()
            }
        }
        .frame(width: 13, height: 13)
    }
}
