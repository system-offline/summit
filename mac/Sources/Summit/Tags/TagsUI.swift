import AppKit
import SummitKit
import SummitUI
import SwiftUI

// [tagui] Tagging in the app: the right-click Add Tag ▸ / Remove Tag ▸ / More Like This (one builder, used by every
// track surface through AppModel.trackMenu and the deck headers), ⌘T's palette, chips in the tables, the Library /
// Perform filters and the Grouped view. Tagging is the DJ's own: nothing is guessed. Applying is instant (no dialog, no save); one ⌘Z undoes a whole batch; a
// toast confirms with Undo. User actions write source 'user' (confirmed; a removal is 'rejected' so it never
// comes back). Nothing is ever written to rekordbox.

@MainActor enum TagS {
    static var addTag: String { L("tag.add", en: "Add Tag") }
    static var removeTag: String { L("tag.remove", en: "Remove Tag") }
    static var moreLike: String { L("tag.moreLike", en: "More Like This") }
    static var findTag: String { L("tag.find", en: "Find Tag…") }
    static var newTag: String { L("tag.new", en: "New Tag…") }
    static var recent: String { L("tag.recent", en: "Recent") }
    static var noTags: String { L("tag.none", en: "No tags on these tracks") }
    static var noTagsYet: String { L("tag.noneYet", en: "No tags yet: New Tag… makes one") }
    static func nOfM(_ n: Int, _ m: Int) -> String { L("tag.nOfM", en: "{n} of {m}", ["n": n, "m": m]) }
    static func added(_ name: String, _ n: Int) -> String {
        n == 1 ? L("tag.added1", en: "Added {t} to 1 track", ["t": name]) : L("tag.addedN", en: "Added {t} to {n} tracks", ["t": name, "n": n])
    }
    static func removed(_ name: String, _ n: Int) -> String {
        n == 1 ? L("tag.removed1", en: "Removed {t} from 1 track", ["t": name]) : L("tag.removedN", en: "Removed {t} from {n} tracks", ["t": name, "n": n])
    }
    static func already(_ name: String) -> String { L("tag.already", en: "They all have {t} already", ["t": name]) }
    static var tagSelection: String { L("tag.menuItem", en: "Tag Selection…") }
    static var selectFirst: String { L("tag.selectFirst", en: "Select tracks first, then ⌘T tags them.") }
    static var columnHelp: String { L("tag.colHelp", en: "Show the Tags column in the track lists") }
}

/// Which surfaces exposed the tag menu (UI tests assert every track surface builds it).
@MainActor enum TagMenuProbe {
    static var built: [String: Int] = [:]
    static func note(_ surface: String, _ n: Int) { built[surface] = n }
}

@MainActor @Observable
final class TagsUI {
    static let shared = TagsUI()
    @ObservationIgnored weak var model: AppModel?
    var store: TagStore? { model?.tags }

    func install(_ m: AppModel, load: Bool = true) {
        model = m
        let s = m.tags
        s.undoManager = m.undoManager
        s.onError = { [weak m] e in m?.toasts.error(e) }
        s.onChange = [{ NotificationCenter.default.post(name: TrackTagChips.changed, object: nil) }]
        TrackTagChips.chips = { [weak s] id in
            guard let s else { return [] }
            return s.display(id).map { TrackChip(name: $0.name, color: TagsUI.color($0)) }
        }
        if load { Task { await s.load() } }
    }

    static func color(_ t: TagInfo) -> NSColor { TrackTagChips.color(hex: t.color, id: t.category * 7 + t.id, name: t.name) }

    // MARK: the menu (one builder for every surface)

    /// Add Tag ▸, Remove Tag ▸, More Like This for these tracks. `surface` names the caller (tests).
    func menuItems(_ ids: [String], surface: String = "tracks") -> [TrackMenuItem] {
        TagMenuProbe.note(surface, ids.count)
        guard let s = store, !ids.isEmpty else { return [] }
        let m = ids.count
        let cov = s.coverage(ids)
        func addItem(_ t: TagInfo, _ withCategory: Bool = false) -> TrackMenuItem {
            let n = cov[t.id] ?? 0
            let mark = n == m ? "✓ " : n > 0 ? "– " : ""
            let label = mark + t.name + (withCategory ? "  ·  " + (s.category(t.category)?.name ?? "") : "") + (n > 0 && n < m ? "  (\(TagS.nOfM(n, m)))" : "")
            return .action(label) { [weak self] in self?.add(t.id, to: ids) }
        }
        var add: [TrackMenuItem] = [.action(TagS.findTag, symbol: "magnifyingglass", key: nil) { [weak self] in self?.openPalette(ids) }]
        let recent = s.recent.compactMap { s.tag($0) }.prefix(6)
        if !recent.isEmpty {
            add.append(.divider)
            add += recent.map { addItem($0, true) }
        }
        add.append(.divider)
        for c in s.categories {
            let ts = s.tags(in: c.id)
            guard !ts.isEmpty else { continue }
            let have = ts.filter { (cov[$0.id] ?? 0) > 0 }.count
            add.append(.submenu(c.name + (have > 0 ? "  (\(have))" : ""), ts.map { addItem($0) }))
        }
        if s.tags.isEmpty { add.append(.action(TagS.noTagsYet, enabled: false) {}) }
        add.append(.divider)
        add.append(.action(TagS.newTag, symbol: "plus") { [weak self] in self?.openPalette(ids, create: true) })

        let present = s.tags.filter { (cov[$0.id] ?? 0) > 0 }
            .sorted { (s.category($0.category)?.position ?? 0, $0.position) < (s.category($1.category)?.position ?? 0, $1.position) }
        var rem: [TrackMenuItem] = present.map { t in
            let n = cov[t.id] ?? 0
            return .action("\(t.name)  ·  \(s.category(t.category)?.name ?? "")  (\(TagS.nOfM(n, m)))") { [weak self] in self?.remove(t.id, from: ids) }
        }
        if rem.isEmpty { rem = [.action(TagS.noTags, enabled: false) {}] }
        var out: [TrackMenuItem] = [
            .submenu(m == 1 ? TagS.addTag : TagS.addTag + " (\(m))", symbol: "tag", add),
            .submenu(TagS.removeTag, symbol: "tag.slash", rem),
        ]
        if m == 1, let id = ids.first, !(s.confirmed[id] ?? []).isEmpty {
            out.append(.action(TagS.moreLike, symbol: "square.stack.3d.down.right") { [weak self] in self?.moreLike(id) })
        }
        return out
    }

    // MARK: actions

    func add(_ tag: Int, to ids: [String]) {
        guard let s = store, let t = s.tag(tag), let m = model else { return }
        let n = s.add(tag, to: ids, actionName: TagS.addTag)
        if n == 0 { m.toasts.show(TagS.already(t.name)); return }
        m.toasts.show(TagS.added(t.name, n), undo: { [weak m] in m?.undoManager.undo() })
    }

    func remove(_ tag: Int, from ids: [String]) {
        guard let s = store, let t = s.tag(tag), let m = model else { return }
        let n = s.remove(tag, from: ids, actionName: TagS.removeTag)
        guard n > 0 else { return }
        m.toasts.show(TagS.removed(t.name, n), undo: { [weak m] in m?.undoManager.undo() })
    }

    /// Library › Songs, ranked by how many tags each track shares with this one.
    func moreLike(_ id: String) {
        guard let m = model else { return }
        let b = BrowseModel.shared
        b.likeSeed = id
        b.browseTab = .songs
        let r = ShellWindows.shared?.activeRouter ?? m.router
        r.go(.library, BrowseModel.Tab.songs.rawValue)
    }

    // MARK: ⌘T

    /// The tracks ⌘T acts on: the focused track list's selection, else the last selection made in any list.
    func currentSelection() -> [String] {
        if let w = NSApp.keyWindow, let t = w.firstResponder as? NSTableView, let p = t.delegate as? TrackRowsProviding {
            let ids = t.selectedRowIndexes.compactMap { p.trackID(at: $0) }
            if !ids.isEmpty { return ids }
        }
        return TrackSelectionHub.current
    }

    func openPalette(_ ids: [String]? = nil, create: Bool = false) {
        let ids = ids ?? currentSelection()
        guard !ids.isEmpty else { model?.toasts.show(TagS.selectFirst); return }
        TagPalette.shared.open(ids: ids, create: create)
    }
}
