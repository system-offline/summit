import AppKit
import SummitKit
import SummitUI
import SwiftUI

// [tagui] Settings › Tags: the whole catalogue, lightly managed. Double-click a name to rename; the dot recolors;
// the row's menu moves a tag to another category, merges it into another tag, or deletes it. Everything undoes
// with ⌘Z (and the toast's Undo). No training, no review queues: tagging is the DJ's own.

@MainActor enum TagMS {
    static var title: String { L("tm2.title", en: "Tags") }
    static var sub: String { L("tm2.sub", en: "Your tags, by category. Double-click a name to rename it. Tag tracks anywhere: right-click › Add Tag, or select and press ⌘T.") }
    static var newPh: String { L("tm2.newPh", en: "New tag") }
    static var add: String { L("tm2.add", en: "Add") }
    static var moveTo: String { L("tm2.moveTo", en: "Move to") }
    static var mergeInto: String { L("tm2.mergeInto", en: "Merge into") }
    static var delete: String { L("tm2.delete", en: "Delete") }
    static var color: String { L("tm2.color", en: "Color") }
    static var noColor: String { L("tm2.noColor", en: "Automatic") }
    static func deleted(_ t: String, _ n: Int) -> String { L("tm2.deleted", en: "Deleted {t} (from {n} tracks)", ["t": t, "n": n]) }
    static func merged(_ a: String, _ b: String) -> String { L("tm2.merged", en: "Merged {a} into {b}", ["a": a, "b": b]) }
    static func renamed(_ a: String) -> String { L("tm2.renamed", en: "Renamed to {a}", ["a": a]) }
    static func moved(_ a: String, _ c: String) -> String { L("tm2.moved", en: "Moved {a} to {c}", ["a": a, "c": c]) }
    static var actionsHelp: String { L("tm2.actionsHelp", en: "Move, merge or delete (⌘Z undoes)") }
}

struct TagsSettingsSection: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        let s = app.tags
        VStack(alignment: .leading, spacing: Tokens.s3) {
            SyncHead(TagMS.title)
            Text(TagMS.sub).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            ForEach(s.categories) { c in
                TagCategoryBlock(category: c)
            }
        }
        .uiAnchor("settings.tags")
    }
}

private struct TagCategoryBlock: View {
    let category: TagCategory
    @Environment(AppModel.self) private var app
    @State private var newName = ""

    var body: some View {
        let s = app.tags
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(category.name).labelStyle(10, color: Tokens.muted, tracking: 1.4)
                Spacer()
                TextField(TagMS.newPh, text: $newName).textFieldStyle(.plain).font(Typo.body(12))
                    .frame(width: 140).padding(.horizontal, 6).frame(height: 22).background(Tokens.hover)
                    .onSubmit(create)
                FlatButton(TagMS.add, icon: "plus", compact: true, action: create).disabled(newName.trimmingCharacters(in: .whitespaces).isEmpty)
            }
            Hairline(color: Tokens.lineSoft)
            FlowLayout(spacing: 6) {
                ForEach(s.tags(in: category.id)) { t in TagManageChip(tag: t) }
            }
            .padding(.vertical, 4)
        }
    }

    private func create() {
        let n = newName
        newName = ""
        Task { _ = await app.tags.create(name: n, category: category.id) }
    }
}

private struct TagManageChip: View {
    let tag: TagInfo
    @Environment(AppModel.self) private var app
    @State private var editing = false
    @State private var colors = false
    @State private var name = ""
    @FocusState private var focus: Bool

    var body: some View {
        let s = app.tags
        HStack(spacing: 5) {
            Button { colors = true } label: {
                Circle().fill(Color(nsColor: TagsUI.color(tag))).frame(width: 9, height: 9).contentShape(Rectangle())
            }
            .buttonStyle(.plain).tip(TagMS.color)
            .popover(isPresented: $colors, arrowEdge: .bottom) {
                HStack(spacing: 6) {
                    ForEach(TrackTagChips.tagPalette, id: \.name) { c in
                        Button { recolor(String(format: "#%06X", c.hex)); colors = false } label: {
                            Circle().fill(Color(nsColor: TrackTagChips.color(hex: String(format: "%06X", c.hex), id: 0))).frame(width: 16, height: 16)
                        }
                        .buttonStyle(.plain).tip(c.name)
                    }
                    FlatButton(TagMS.noColor, kind: .ghost, compact: true) { recolor(""); colors = false }
                }
                .padding(Tokens.s2)
            }
            if editing {
                TextField("", text: $name).textFieldStyle(.plain).font(Typo.body(12)).frame(width: 130).focused($focus)
                    .onSubmit(rename).onExitCommand { editing = false }
            } else {
                Text(tag.name).font(Typo.body(12)).foregroundStyle(Tokens.text).lineLimit(1)
                    .onTapGesture(count: 2) { name = tag.name; editing = true; focus = true }
            }
            Text(s.count(of: tag.id).formatted()).font(Typo.mono(10)).foregroundStyle(Tokens.faint)
            Menu {
                Menu(TagMS.moveTo) {
                    ForEach(s.categories.filter { $0.id != tag.category }) { c in Button(c.name) { move(c) } }
                }
                Menu(TagMS.mergeInto) {
                    ForEach(s.categories) { c in
                        let others = s.tags(in: c.id).filter { $0.id != tag.id }
                        if !others.isEmpty {
                            Menu(c.name) { ForEach(others) { o in Button(o.name) { merge(into: o) } } }
                        }
                    }
                }
                Divider()
                Button(TagMS.delete, role: .destructive) { delete() }
            } label: {
                Image(systemName: "ellipsis").font(.system(size: 9, weight: .semibold)).foregroundStyle(Tokens.faint)
            }
            .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize().tip(TagMS.actionsHelp)
        }
        .padding(.horizontal, 6).frame(height: 24)
        .background(Tokens.hover)
    }

    private var undo: @MainActor () -> Void { { [weak app] in app?.undoManager.undo() } }

    private func recolor(_ hex: String) { Task { await app.tags.update(tag.id, color: hex) } }

    private func rename() {
        editing = false
        let n = name.trimmingCharacters(in: .whitespaces)
        guard !n.isEmpty, n != tag.name else { return }
        Task { if await app.tags.update(tag.id, name: n) { app.toasts.show(TagMS.renamed(n), undo: undo) } }
    }

    private func move(_ c: TagCategory) {
        Task { if await app.tags.update(tag.id, category: c.id) { app.toasts.show(TagMS.moved(tag.name, c.name), undo: undo) } }
    }

    private func merge(into o: TagInfo) {
        Task { if await app.tags.merge(tag.id, into: o.id) { app.toasts.show(TagMS.merged(tag.name, o.name), undo: undo) } }
    }

    private func delete() {
        let n = app.tags.count(of: tag.id)
        Task { if await app.tags.delete(tag.id) { app.toasts.show(TagMS.deleted(tag.name, n), undo: undo) } }
    }
}

extension NSColor {
    /// "#RRGGBB" (sRGB).
    var hexString: String {
        let c = usingColorSpace(.sRGB) ?? self
        return String(format: "#%02X%02X%02X", Int(c.redComponent * 255), Int(c.greenComponent * 255), Int(c.blueComponent * 255))
    }
}
