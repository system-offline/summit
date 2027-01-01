import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// [aklists] The Playlists screen's list (the tree's body): an NSTableView of the flattened folder outline
/// (`PlaylistLogic.outline`, depth = indent). Replaces a SwiftUI LazyVStack of rows (each with hover / drop / drag /
/// context-menu modifiers) that re-laid out on every scroll step and hover. Rows are reused AppKit views; hover,
/// selection and drop highlights are drawn by the row view; menus are native NSMenus built when they open, the
/// "Move to" folder list as a lazy submenu; rename is a native NSTextField edited in place.
///
/// Rows: "New playlist" (click, or drop songs), the outline, the "top level" strip while a playlist / folder is
/// dragged, rekordbox's read-only playlists after a hairline, the hints.
struct PlaylistTreeList: NSViewRepresentable {
    let rows: [PlaylistLogic.Row]
    let rbRows: [PlaylistLogic.Row]
    let selected: String?
    let select: (String) -> Void
    let model: AppModel
    /// What the rows show, so SwiftUI calls `updateNSView` when it changes (the store / UI state are read here).
    let renaming: RenameTarget?
    let dragging: PlaylistDragItem?
    let stamp: Int
    let showFolderHint: Bool

    func makeCoordinator() -> PLTreeCoordinator { PLTreeCoordinator() }

    func makeNSView(context: Context) -> DetachedHostView {
        DetachedHostView(Self.makeScroll(context.coordinator, self))   // outside SwiftUI's hierarchy (see DetachedHostView)
    }

    /// [akplaylists] The list's scroll view + table for a coordinator (the AppKit Playlists screen builds it directly).
    @MainActor static func makeScroll(_ c: PLTreeCoordinator, _ p: PlaylistTreeList) -> NSScrollView {
        let table = PLTreeTable()
        table.coordinator = c
        table.headerView = nil
        table.style = .plain
        table.intercellSpacing = .zero
        table.backgroundColor = NSTokens.panel
        table.gridStyleMask = []
        table.focusRingType = .none
        table.selectionHighlightStyle = .none   // drawn by the row view (selected = the route's playlist)
        table.allowsEmptySelection = true
        table.allowsTypeSelect = true
        table.usesAutomaticRowHeights = false
        let col = NSTableColumn(identifier: .init("pl"))
        col.resizingMask = .autoresizingMask
        table.addTableColumn(col)
        table.columnAutoresizingStyle = .firstColumnOnlyAutoresizingStyle
        table.dataSource = c
        table.delegate = c
        table.target = c
        table.action = #selector(PLTreeCoordinator.clicked(_:))
        table.doubleAction = #selector(PLTreeCoordinator.doubleClicked(_:))
        table.registerForDraggedTypes([TrackDrag.pasteboardType, PLTreeCoordinator.itemType])
        table.setDraggingSourceOperationMask(.move, forLocal: true)
        table.draggingDestinationFeedbackStyle = .none   // the row view lights up instead
        table.appearance = NSAppearance(named: .darkAqua)
        let menu = NSMenu(); menu.delegate = c; menu.autoenablesItems = false; table.menu = menu
        table.setAccessibilityLabel(L("playlists"))

        let scroll = NSScrollView()
        scroll.documentView = table
        scroll.hasVerticalScroller = true
        scroll.hasHorizontalScroller = false
        scroll.autohidesScrollers = true
        scroll.scrollerStyle = .overlay
        scroll.drawsBackground = true
        scroll.backgroundColor = NSTokens.panel
        scroll.automaticallyAdjustsContentInsets = false
        scroll.contentInsets = NSEdgeInsets(top: 0, left: 0, bottom: Tokens.s3, right: 0)
        scroll.appearance = NSAppearance(named: .darkAqua)
        c.table = table
        c.update(p, first: true)
        PlaylistRowMenuProbe.menu = { [weak c] id in c?.menuForPlaylist(id) }
        return scroll
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView: DetachedHostView, context: Context) -> CGSize? {
        proposal.replacingUnspecifiedDimensions(by: CGSize(width: 280, height: 300))
    }

    func updateNSView(_ scroll: DetachedHostView, context: Context) {
        context.coordinator.update(self, first: false)
    }
}

/// [aklists] Track tables and the Playlists list live in the kept screens' AppKit container, not under SwiftUI.
extension KeptScreensHost.Container: DetachedContentContainer {}

/// [aklists] Tests reach the Playlists list's row menu through this (playlist id → its menu, built as on open).
@MainActor enum PlaylistRowMenuProbe {
    static var menu: ((Int) -> NSMenu?)?
}

enum PLTreeItem: Hashable {
    case new
    case row(PlaylistLogic.Row)
    case topStrip
    case separator
    case hints

    var height: CGFloat {
        switch self {
        case .new: return 40 + 2 * Tokens.s1
        case .row: return 28
        case .topStrip: return 34 + Tokens.s2
        case .separator: return 2 * Tokens.s2 + 1
        case .hints: return 0   // measured
        }
    }
}

final class PLTreeTable: NSTableView {
    weak var coordinator: PLTreeCoordinator?
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func validateProposedFirstResponder(_ responder: NSResponder, for event: NSEvent?) -> Bool { true }
    override func keyDown(with e: NSEvent) {
        if e.keyCode == 36 || e.keyCode == 76, let c = coordinator, selectedRow >= 0 {   // Return: rename
            c.rename(row: selectedRow); return
        }
        super.keyDown(with: e)
    }
    override func draggingExited(_ sender: NSDraggingInfo?) { super.draggingExited(sender); coordinator?.draggingExited() }
    override func draggingEnded(_ sender: NSDraggingInfo) { super.draggingEnded(sender); coordinator?.draggingExited() }
    var clickedOrSelected: Int { clickedRow >= 0 ? clickedRow : selectedRow }
    /// [akplaylists] The right-clicked row. NSTableView's own `menu(for:)` draws the contextual highlight ring by
    /// re-displaying the whole table (a 16 ms frame on right-click); the ring is a small overlay on that row instead.
    var menuRow = -1
    override func menu(for event: NSEvent) -> NSMenu? {
        let r = row(at: convert(event.locationInWindow, from: nil))
        guard let m = menu, coordinator?.canShowMenu(forRow: r) == true else {
            menuRow = -1
            TableMenuRing.hide()
            return nil
        }
        menuRow = r
        TableMenuRing.show(self, row: menuRow, menu: m) { [weak self] in self?.menuRow = -1 }
        return m
    }
    var menuOrClickedRow: Int { menuRow >= 0 ? menuRow : clickedRow }
    private var tiledWidth: CGFloat = -1
    override func tile() {
        super.tile()
        if abs(bounds.width - tiledWidth) > 0.5, let c = coordinator, let last = c.items.indices.last {
            tiledWidth = bounds.width
            let h = PLHintsCell.measure(folders: c.parent?.showFolderHint ?? false, width: bounds.width)
            if abs(h - c.hintsHeight) > 0.5 { c.hintsHeight = h; noteHeightOfRows(withIndexesChanged: [last]) }
        }
        if coordinator?.pendingCenter != nil { DispatchQueue.main.async { [weak self] in self?.coordinator?.centerPending() } }
    }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if coordinator?.pendingCenter != nil { DispatchQueue.main.async { [weak self] in self?.coordinator?.centerPending() } }
    }
}

@MainActor
final class PLTreeCoordinator: NSObject, NSTableViewDataSource, NSTableViewDelegate, NSMenuDelegate, NSTextFieldDelegate {
    static let itemType = NSPasteboard.PasteboardType("com.willlauer.summit.playlist-item")
    weak var table: PLTreeTable?
    var parent: PlaylistTreeList?
    var items: [PLTreeItem] = []
    var playlistByID: [Int: Playlist] = [:]
    var folderByID: [Int: Folder] = [:]
    var lastSelected: String?
    var lastStamp = -1
    var lastRenaming: RenameTarget?
    var hintsHeight: CGFloat = 60
    /// Made (and its text laid out) with the list, not when a fast scroll first reaches the bottom.
    let hintsCell: PLHintsCell = { let c = PLHintsCell(); c.frame = NSRect(x: 0, y: 0, width: 280, height: 60); return c }()
    /// Row to centre once the list has its size (the selected playlist on first show).
    var pendingCenter: Int?
    func centerPending() {
        guard let r = pendingCenter, let table, let clip = table.enclosingScrollView?.contentView, clip.bounds.height > 0, r < items.count else { return }
        pendingCenter = nil
        let rect = table.rect(ofRow: r)
        let y0 = max(0, min(rect.midY - clip.bounds.height / 2, table.frame.height - clip.bounds.height))
        // On a whole device pixel: rows drawn at a quarter-point scroll keep that offset baked in after the next scroll.
        let scale = table.window?.backingScaleFactor ?? 2
        let y = (y0 * scale).rounded() / scale
        clip.scroll(to: NSPoint(x: 0, y: y)); table.enclosingScrollView?.reflectScrolledClipView(clip)
    }
    /// The row a drag is over (lit up by its row view).
    var dropRow = -1 { didSet { if oldValue != dropRow { refreshRowViews([oldValue, dropRow]) } } }
    var hoverRow = -1 { didSet { if oldValue != hoverRow { refreshRowViews([oldValue, hoverRow]) } } }

    var store: PlaylistStore? { parent?.model.playlists }
    var ui: PlaylistsUI { PlaylistsUI.shared }

    func update(_ p: PlaylistTreeList, first: Bool) {
        parent = p
        guard let table, let store else { return }
        var new: [PLTreeItem] = [.new]
        new += p.rows.map { .row($0) }
        if p.dragging != nil { new.append(.topStrip) }
        if !p.rbRows.isEmpty { new.append(.separator); new += p.rbRows.map { .row($0) } }
        new.append(.hints)
        playlistByID = Dictionary(store.playlists.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        folderByID = Dictionary(store.folders.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        // The hints' height is measured here (and on resize), never while a row is being made mid-scroll.
        hintsHeight = PLHintsCell.measure(folders: p.showFolderHint, width: table.bounds.width)
        if first { hintsCell.configure(folders: p.showFolderHint, width: 280) }   // drawn when it scrolls in (text pre-shaped by PLTextWarm)
        let structural = new != items
        // The row being renamed goes (deleted elsewhere, its folder closed) or the whole list reloads: save it first.
        if structural, let e = editingRow, !new.contains(where: { Self.isRow($0, of: items[e]) }) || new.difference(from: items).count >= 40 {
            finishEditing()
        }
        let old = items
        items = new
        if first || structural {
            if !first, old.count > 0, let diff = Optional(new.difference(from: old)), diff.count < 40 {
                // Folder open / close, a playlist added or removed: animate only the rows that changed.
                table.beginUpdates()
                for c in diff {
                    switch c {
                    case let .remove(offset, _, _): table.removeRows(at: [offset], withAnimation: [])
                    case let .insert(offset, _, _): table.insertRows(at: [offset], withAnimation: [])
                    }
                }
                table.endUpdates()
                reloadVisible()
            } else {
                table.reloadData()
            }
            if first, let s = p.selected, let r = row(forKey: s) { pendingCenter = r; table.needsLayout = true }   // centred, as before
        } else if p.stamp != lastStamp || p.selected != lastSelected || p.renaming != lastRenaming {
            reloadVisible()
        }
        lastStamp = p.stamp; lastSelected = p.selected
        if p.renaming != lastRenaming {
            lastRenaming = p.renaming
            if let r = p.renaming { beginEditing(r) } else { finishEditing() }
        }
    }

    func reloadVisible() {
        guard let table else { return }
        let vis = table.rows(in: table.visibleRect)
        guard vis.length > 0 else { return }
        let range = vis.location..<min(vis.location + vis.length, items.count)
        var rows = IndexSet(integersIn: range)
        if let e = editingRow { rows.remove(e) }   // a new cell would close the field being typed into
        table.reloadData(forRowIndexes: rows, columnIndexes: [0])
        refreshRowViews(Array(range))
    }

    func refreshRowViews(_ rows: [Int]) {
        guard let table else { return }
        for r in rows where r >= 0 && r < items.count {
            if let v = table.rowView(atRow: r, makeIfNecessary: false) as? PLTreeRowView { configure(v, r) }
        }
    }

    func row(forKey key: String) -> Int? {
        items.firstIndex {
            if case .row(let r) = $0 { return Self.key(r) == key }
            return false
        }
    }

    static func key(_ r: PlaylistLogic.Row) -> String {
        switch r {
        case .folder(let id, _, _, _): return "folder:\(id)"
        case .playlist(let id, _): return String(id)
        case .rbFolder(let k, _, _, _, _): return k
        case .rbPlaylist(let id, _): return id
        }
    }

    // MARK: data source / delegate

    func numberOfRows(in tableView: NSTableView) -> Int { items.count }

    func tableView(_ tableView: NSTableView, heightOfRow row: Int) -> CGFloat {
        guard items.indices.contains(row) else { return 28 }
        return items[row] == .hints ? hintsHeight : items[row].height
    }

    func tableView(_ tableView: NSTableView, shouldSelectRow row: Int) -> Bool {
        if case .row = items[row] { return true }
        return false
    }

    func tableView(_ tableView: NSTableView, rowViewForRow row: Int) -> NSTableRowView? {
        let v = (tableView.makeView(withIdentifier: PLTreeRowView.id, owner: nil) as? PLTreeRowView) ?? PLTreeCellPool.row()
        v.coordinator = self
        configure(v, row)
        return v
    }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        guard items.indices.contains(row) else { return nil }
        switch items[row] {
        case .new:
            let v = (tableView.makeView(withIdentifier: PLNewRowCell.id, owner: nil) as? PLNewRowCell) ?? PLNewRowCell()
            v.configure(targeted: dropRow == row, hover: hoverRow == row)
            v.uiAnchor("pl.new")
            return v
        case .row(let r):
            let v = (tableView.makeView(withIdentifier: PLTreeCell.id, owner: nil) as? PLTreeCell) ?? PLTreeCellPool.cell()
            configure(v, r, row: row)
            return v
        case .topStrip:
            let v = (tableView.makeView(withIdentifier: PLStripCell.id, owner: nil) as? PLStripCell) ?? PLStripCell()
            v.configure(targeted: dropRow == row)
            return v
        case .separator:
            let v = (tableView.makeView(withIdentifier: PLSeparatorCell.id, owner: nil) as? PLSeparatorCell) ?? PLSeparatorCell()
            return v
        case .hints:
            hintsCell.configure(folders: parent?.showFolderHint ?? false, width: tableView.bounds.width)
            return hintsCell
        }
    }

    func configure(_ v: PLTreeRowView, _ row: Int) {
        guard items.indices.contains(row) else { return }
        var on = false, dim = false
        if case .row(let r) = items[row] {
            on = Self.key(r) == parent?.selected
            switch r {
            case .playlist(let id, _): dim = ui.dragging == .playlist(id)
            case .folder(let id, _, _, _): dim = ui.dragging == .folder(id)
            default: break
            }
            if case .rbFolder = r { on = false }
            if case .folder = r { on = false }
        }
        v.state = .init(selected: on, hover: hoverRow == row && items[row] != .new, targeted: dropRow == row && items[row] != .new
                        && items[row] != .topStrip, dimmed: dim)
    }

    func configure(_ v: PLTreeCell, _ r: PlaylistLogic.Row, row: Int) {
        guard let p = parent else { return }
        let ms = ui.mirrorState(p.model.library)
        let showButtons = hoverRow == row && ui.dragging == nil
        switch r {
        case let .folder(id, depth, count, open):
            guard let f = folderByID[id] else { v.clear(); return }
            let mirrored = PlaylistsUI.isMirrored(folder: id, ms)
            v.uiAnchor("pl.folder.\(id)")
            v.configureFolder(name: PlaylistsUI.displayName(f, ms), depth: depth, count: count, open: open, mirrored: mirrored,
                              mirrorRoot: mirrored && ms?.root == id, renaming: ui.renaming == .folder(id),
                              buttons: showButtons && ui.renaming != .folder(id) ? folderButtons(id) : [])
            v.toolTip = PLS.dropOnFolder(f.name)
        case let .playlist(id, depth):
            guard let pl = playlistByID[id] else { v.clear(); return }
            let on = p.selected == String(id)
            let mirror = PlaylistLogic.mirror(of: pl, rb: p.model.playlists.rbPlaylists)
            let short = mirror.map { $0.following && ($0.total ?? 0) > pl.ids.count } ?? false
            let countText = short ? "\(pl.ids.count.formatted())/\((mirror?.total ?? 0).formatted())" : pl.ids.count.formatted()
            v.uiAnchor("pl.row.\(id)")
            v.configurePlaylist(name: pl.name, depth: depth, smart: pl.isSmart, artID: pl.ids.first, art: p.model.art,
                                flow: pl.kind == "flow", following: mirror?.following == true, count: countText, on: on,
                                renaming: ui.renaming == .playlist(id))
            v.countTip = short ? L("rbPlTip", ["n": pl.ids.count.formatted(), "t": (mirror?.total ?? 0).formatted()]) : PLS.nTracks(pl.ids.count)
            v.toolTip = ui.dragging == nil ? PLS.dropOnPlaylist(pl.name) : nil
        case let .rbFolder(_, name, depth, count, open):
            v.configureRBFolder(name: name, depth: depth, count: count, open: open)
            v.toolTip = nil
        case let .rbPlaylist(id, depth):
            guard let rb = p.model.playlists.rbPlaylists.first(where: { $0.id == id }) else { v.clear(); return }
            let on = p.selected == id
            v.configureRBPlaylist(name: rb.name, depth: depth,
                                  count: rb.ids.count < rb.total ? "\(rb.ids.count.formatted())/\(rb.total.formatted())" : rb.ids.count.formatted(), on: on)
            v.toolTip = PLS.rbRowTipRO + " · " + L("rbPlTip", ["n": rb.ids.count.formatted(), "t": rb.total.formatted()])
        }
        v.coordinator = self
    }

    func folderButtons(_ id: Int) -> [(String, String, () -> Void)] {
        guard let model = parent?.model, let store else { return [] }
        return [
            ("plus", PLS.newPlaylistInside, { Task { await PlaylistActions.newPlaylist(model, folder: id) } }),
            ("folder.badge.plus", PLS.newSubfolder, { Task { await PlaylistActions.newFolder(model, parent: id) } }),
            ("pencil", PLS.rename, { [weak self] in self?.ui.renaming = .folder(id) }),
            ("xmark", PLS.deleteFolderTip, { store.deleteFolder(id) }),
        ]
    }

    // MARK: hover (row views report it)

    func hover(_ row: Int, _ inside: Bool) {
        if inside { hoverRow = row } else if hoverRow == row { hoverRow = -1 }
        guard let table, row >= 0, row < items.count, row != editingRow else { return }
        if case .row(.folder) = items[row] { table.reloadData(forRowIndexes: [row], columnIndexes: [0]) }   // hover buttons
        if items[row] == .new { table.reloadData(forRowIndexes: [row], columnIndexes: [0]) }
    }

    // MARK: clicks

    @objc func clicked(_ sender: Any?) {
        guard let table, let p = parent else { return }
        let row = table.clickedRow
        guard items.indices.contains(row) else { return }
        switch items[row] {
        case .new: Task { await PlaylistActions.newPlaylist(p.model) }
        case .row(let r):
            switch r {
            case let .folder(id, _, _, open):
                guard ui.renaming != .folder(id) else { return }
                if open { ui.closed.insert(id) } else { ui.closed.remove(id) }
            case let .playlist(id, _):
                if ui.renaming != .playlist(id) { p.select(String(id)) }
            case let .rbFolder(key, _, _, _, open):
                if open { ui.closedRB.insert(key) } else { ui.closedRB.remove(key) }
            case let .rbPlaylist(id, _): p.select(id)
            }
        default: break
        }
    }

    @objc func doubleClicked(_ sender: Any?) {
        guard let table, items.indices.contains(table.clickedRow), case .row(.playlist(let id, _)) = items[table.clickedRow] else { return }
        ui.renaming = .playlist(id)
    }

    func rename(row: Int) {
        guard items.indices.contains(row), case .row(let r) = items[row] else { return }
        switch r {
        case .playlist(let id, _): ui.renaming = .playlist(id)
        case .folder(let id, _, _, _): ui.renaming = .folder(id)
        default: break
        }
    }

    // MARK: inline rename (native NSTextField)

    var editing: (target: RenameTarget, initial: String)?

    static func key(_ t: RenameTarget) -> String {
        switch t {
        case .playlist(let id): return String(id)
        case .folder(let id): return "folder:\(id)"
        }
    }
    /// The row whose name is being typed: not reloaded meanwhile.
    var editingRow: Int? { editing.flatMap { row(forKey: Self.key($0.target)) } }
    /// Same playlist / folder (a folder row also holds its count and open state).
    private static func isRow(_ a: PLTreeItem, of b: PLTreeItem) -> Bool {
        guard case .row(let x) = a, case .row(let y) = b else { return false }
        return key(x) == key(y)
    }
    /// Ends the open edit, saving what was typed, as a click elsewhere does.
    func finishEditing() {
        guard editing != nil else { return }
        table?.window?.makeFirstResponder(table)
        editing = nil
    }

    func beginEditing(_ t: RenameTarget) {
        guard let table else { return }
        finishEditing()   // another row's: saved under its own name before this one starts
        if case .playlist(let id) = t, ui.headerRename == id { return }   // the header has it
        let initial: String
        switch t {
        case .playlist(let id): initial = playlistByID[id]?.name ?? ""
        case .folder(let id): initial = folderByID[id]?.name ?? ""
        }
        guard let r = row(forKey: Self.key(t)) else {
            // Not in the list (its folder is closed): the header takes the open playlist's; nothing else can show a field.
            DispatchQueue.main.async { [weak self] in
                guard let self, self.ui.renaming == t else { return }
                if case .playlist(let id) = t, self.parent?.selected == String(id) { self.ui.renameInHeader(id) } else { self.ui.renaming = nil }
            }
            return
        }
        table.scrollRowToVisible(r)
        editing = (t, initial)
        DispatchQueue.main.async { [weak self] in
            guard let self, let table = self.table, self.editing?.target == t, let r = self.editingRow,
                  let cell = table.view(atColumn: 0, row: r, makeIfNecessary: true) as? PLTreeCell else { return }
            cell.name.delegate = self
            cell.startEditing(initial)
        }
    }

    func controlTextDidEndEditing(_ obj: Notification) {
        guard let field = obj.object as? NSTextField, let e = editing else { return }
        editing = nil
        let movement = obj.userInfo?["NSTextMovement"] as? Int
        let cancelled = movement == NSTextMovement.cancel.rawValue
        let t = field.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        (field.superview as? PLTreeCell)?.endEditing()
        if !cancelled, !t.isEmpty, t != e.initial, let store {
            switch e.target {
            case .playlist(let id): store.rename(id, to: t)
            case .folder(let id): store.renameFolder(id, to: t)
            }
        }
        if ui.renaming == e.target { ui.renaming = nil }
        // Return: back to the list. A click in another field keeps the keyboard there.
        if movement == NSTextMovement.return.rawValue { table?.window?.makeFirstResponder(table) }
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy sel: Selector) -> Bool {
        if sel == #selector(NSResponder.cancelOperation(_:)) {
            // Esc: keep the old name.
            if let e = editing { (control as? NSTextField)?.stringValue = e.initial }
            control.window?.makeFirstResponder(table)
            return true
        }
        return false
    }

    // MARK: context menus (built when they open)

    func canShowMenu(forRow r: Int) -> Bool {
        guard items.indices.contains(r), case .row(let row) = items[r] else { return false }
        switch row {
        case .playlist, .folder: return true
        default: return false
        }
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        guard let table, items.indices.contains(table.menuOrClickedRow), case .row(let r) = items[table.menuOrClickedRow] else {
            TableMenuRing.hide()
            return
        }
        let entries: [TrackMenuItem]
        switch r {
        case .playlist(let id, _): entries = playlistMenu(id)
        case .folder(let id, _, _, _): entries = folderMenu(id)
        default: entries = []
        }
        guard !entries.isEmpty else { TableMenuRing.hide(); return }
        for e in entries { menu.addItem(TrackMenuItem.nsMenuItem(e)) }
    }

    func menuForPlaylist(_ id: Int) -> NSMenu { SummitMenu.make(playlistMenu(id)) }

    /// [menus] Built when the menu opens; "Move to ▸" (every folder, nested) is a lazy submenu.
    func playlistMenu(_ id: Int) -> [TrackMenuItem] {
        guard let p = parent, let store, let pl = store.playlist(id) else { return [] }
        let model = p.model, select = p.select
        var out: [TrackMenuItem] = [
            .action(PLS.play) { model.player.play(ids: pl.ids, startAt: 0, label: pl.name) },
            .action(PLS.shuffle) { model.player.play(ids: pl.ids.shuffled(), startAt: 0, label: PLS.shuffled(pl.name)) },
        ]
        let light = LightModel.shared.quickGenerateMenuItems(pl.ids)
        if !light.isEmpty {
            out.append(.divider)
            out += light
            out.append(.action(L("light.menu.openEdit", en: "Open in Lighting Edit"), symbol: "square.and.pencil") {
                LightModel.shared.openEdit(trackID: pl.ids.first, tab: .patterns, playlistFilter: "pl:\(id)")
            })
        }
        out += [
            .divider,
            .action(PLS.rename) { PlaylistsUI.shared.renaming = .playlist(id) },
        ]
        if pl.isSmart {
            out.append(.action(SmartS.editRules) { SmartEditorModel.shared.open(pl, app: model); select(String(id)) })
            out.append(.action(SmartS.convert) { Task { if let n = await store.snapshot(id) { select(String(n)) } } })
        }
        let move: [TrackMenuItem] = [.action(L("topLevelShort"), enabled: pl.folder != nil) { store.move(playlist: id, toFolder: nil) }]
            + Self.folderLevel(parent: nil, store: store) { store.move(playlist: id, toFolder: $0) }
        out += [.submenu(PLS.moveTo, move), .divider, .action(PLS.delete) { store.delete(id) }]
        return out
    }

    func folderMenu(_ id: Int) -> [TrackMenuItem] {
        guard let p = parent, let store, let f = store.folder(id) else { return [] }
        let model = p.model
        let folderTrackIDs = Self.collectTrackIDs(inFolder: id, store: store)
        var out: [TrackMenuItem] = [
            .action(PLS.newPlaylistInside) { Task { await PlaylistActions.newPlaylist(model, folder: id) } },
            .action(PLS.newSubfolder) { Task { await PlaylistActions.newFolder(model, parent: id) } },
        ]
        let light = LightModel.shared.quickGenerateMenuItems(folderTrackIDs)
        if !light.isEmpty {
            out.append(.divider)
            out += light
        }
        out += [
            .divider,
            .action(PLS.renameFolder) { PlaylistsUI.shared.renaming = .folder(id) },
        ]
        if f.parent != nil { out.append(.action(PLS.moveToTop) { store.moveFolder(id, to: nil) }) }
        out += [.divider, .action(PLS.deleteFolderTip) { store.deleteFolder(id) }]
        return out
    }

    static func collectTrackIDs(inFolder folderID: Int, store: PlaylistStore) -> [String] {
        var seen: Set<String> = []
        var out: [String] = []
        func visit(_ fid: Int) {
            for pl in store.playlists where pl.folder == fid {
                for tid in pl.ids where seen.insert(tid).inserted { out.append(tid) }
            }
            for sub in store.folders(in: fid) { visit(sub.id) }
        }
        visit(folderID)
        return out
    }

    /// "Move to": every folder, nested.
    static func folderLevel(parent: Int?, store: PlaylistStore, pick: @escaping @MainActor (Int) -> Void) -> [TrackMenuItem] {
        store.folders(in: parent).map { f in
            let subs = store.folders(in: f.id)
            if subs.isEmpty { return .action(f.name) { pick(f.id) } }
            return .submenu(f.name, [.action(f.name) { pick(f.id) }, .divider] + folderLevel(parent: f.id, store: store, pick: pick))
        }
    }

    // MARK: drag source (playlists and folders)

    func tableView(_ tableView: NSTableView, pasteboardWriterForRow row: Int) -> NSPasteboardWriting? {
        guard items.indices.contains(row), case .row(let r) = items[row], ui.renaming == nil else { return nil }
        let item = NSPasteboardItem()
        switch r {
        case .playlist(let id, _):
            item.setString("summit-playlist:\(id)", forType: Self.itemType)
            item.setString("summit-playlist:\(id)", forType: .string)
        case .folder(let id, _, _, _):
            item.setString("summit-folder:\(id)", forType: Self.itemType)
            item.setString("summit-folder:\(id)", forType: .string)
        default: return nil
        }
        return item
    }

    func tableView(_ tableView: NSTableView, draggingSession session: NSDraggingSession, willBeginAt screenPoint: NSPoint, forRowIndexes rowIndexes: IndexSet) {
        guard let row = rowIndexes.first, case .row(let r) = items[row] else { return }
        switch r {
        case .playlist(let id, _): ui.dragging = .playlist(id)
        case .folder(let id, _, _, _): ui.dragging = .folder(id)
        default: break
        }
    }

    func tableView(_ tableView: NSTableView, draggingSession session: NSDraggingSession, endedAt screenPoint: NSPoint, operation: NSDragOperation) {
        ui.dragging = nil
        dropRow = -1
    }

    // MARK: drops (songs → playlist / folder / new; playlist or folder → folder / top level)

    func accepts(_ info: NSDraggingInfo, row: Int) -> Bool {
        guard items.indices.contains(row), let store else { return false }
        let tracks = info.draggingPasteboard.types?.contains(TrackDrag.pasteboardType) == true
        switch items[row] {
        case .new: return ui.dragging == nil && tracks
        case .topStrip:
            switch ui.dragging {
            case .playlist(let id): return store.playlist(id)?.folder != nil
            case .folder(let id): return PlaylistLogic.canMove(folder: id, into: nil, folders: store.folders)
            case nil: return false
            }
        case .row(.folder(let id, _, _, _)):
            switch ui.dragging {
            case .playlist(let p): return store.playlist(p)?.folder != id
            case .folder(let g): return PlaylistLogic.canMove(folder: g, into: id, folders: store.folders)
            case nil: return tracks
            }
        case .row(.playlist(let id, _)):
            return ui.dragging == nil && tracks && playlistByID[id]?.kind == "playlist"
        default: return false
        }
    }

    func tableView(_ tableView: NSTableView, validateDrop info: NSDraggingInfo, proposedRow row: Int,
                   proposedDropOperation op: NSTableView.DropOperation) -> NSDragOperation {
        var r = row
        if op == .above { r = row }   // a gap between rows means the row under the pointer
        let p = tableView.convert(info.draggingLocation, from: nil)
        let under = tableView.row(at: p)
        if under >= 0 { r = under }
        guard accepts(info, row: r) else { dropRow = -1; return [] }
        tableView.setDropRow(r, dropOperation: .on)
        dropRow = r
        return ui.dragging != nil ? .move : .copy
    }

    func tableView(_ tableView: NSTableView, acceptDrop info: NSDraggingInfo, row: Int, dropOperation: NSTableView.DropOperation) -> Bool {
        defer { dropRow = -1 }
        guard accepts(info, row: row), let store, let model = parent?.model else { return false }
        let ids = TrackDrag.ids(from: info.draggingPasteboard)
        switch items[row] {
        case .new: Task { await PlaylistActions.newPlaylist(model, ids: ids) }
        case .topStrip:
            switch ui.dragging {
            case .playlist(let id): store.move(playlist: id, toFolder: nil)
            case .folder(let id): store.moveFolder(id, to: nil)
            case nil: return false
            }
            ui.dragging = nil
        case .row(.folder(let id, _, _, _)):
            switch ui.dragging {
            case .playlist(let p): store.move(playlist: p, toFolder: id)
            case .folder(let g): store.moveFolder(g, to: id)
            case nil: Task { await PlaylistActions.newPlaylist(model, ids: ids, folder: id) }
            }
            ui.dragging = nil
            ui.open([id])
        case .row(.playlist(let id, _)):
            PlaylistActions.add(ids, to: id, store: store, toasts: model.toasts)
        default: return false
        }
        return true
    }

    func draggingExited() { dropRow = -1 }
}

// MARK: - Row views

final class PLTreeRowView: FastRowView {
    static let id = NSUserInterfaceItemIdentifier("pl.rowview")
    struct State: Equatable { var selected = false, hover = false, targeted = false, dimmed = false }
    weak var coordinator: PLTreeCoordinator?
    var state = State() { didSet { if state != oldValue { needsDisplay = true; alphaValue = state.dimmed ? 0.4 : 1 } } }
    private var tracking: NSTrackingArea?

    init() { super.init(frame: .zero); identifier = Self.id }
    required init?(coder: NSCoder) { fatalError() }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let t = tracking { removeTrackingArea(t) }
        let t = NSTrackingArea(rect: bounds, options: [.mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect], owner: self, userInfo: nil)
        addTrackingArea(t); tracking = t
    }
    private var myRow: Int { (superview as? NSTableView)?.row(for: self) ?? -1 }
    override func mouseEntered(with event: NSEvent) { coordinator?.hover(myRow, true) }
    override func mouseExited(with event: NSEvent) { coordinator?.hover(myRow, false) }

    override func drawBackground(in dirtyRect: NSRect) {
        NSTokens.panel.setFill(); dirtyRect.fill()
        let fill: NSColor? = state.targeted ? NSColor(Tokens.sign.opacity(0.22)) : state.selected ? NSColor(Tokens.sign.opacity(0.14))
            : state.hover ? NSColor(Tokens.tint(0.035)) : nil
        if let fill { fill.setFill(); bounds.fill() }
        if state.selected {
            NSGraphicsContext.saveGraphicsState()
            let sh = NSShadow(); sh.shadowColor = NSTokens.sign; sh.shadowBlurRadius = 4; sh.set()
            NSTokens.sign.setFill(); NSRect(x: 0, y: 0, width: 2, height: bounds.height).fill()
            NSGraphicsContext.restoreGraphicsState()
        }
        if state.targeted {
            NSTokens.sign.setStroke()
            let p = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: Tokens.radius, yRadius: Tokens.radius)
            p.lineWidth = 1; p.stroke()
        }
    }
    override func drawSelection(in dirtyRect: NSRect) {}
}

/// One outline row: chevron / art / icon, the name (a native field for renaming), marks, the count, hover buttons.
final class PLTreeCell: NSTableCellView, NSViewToolTipOwner {
    nonisolated func view(_ view: NSView, stringForToolTip tag: NSView.ToolTipTag, point: NSPoint, userData data: UnsafeMutableRawPointer?) -> String {
        MainActor.assumeIsolated { lastTips.first { $0.rect.contains(point) }?.text ?? "" }
    }
    static let id = NSUserInterfaceItemIdentifier("pl.cell")
    weak var coordinator: PLTreeCoordinator?
    // [akplaylists] One view per row: the chevron, icon / art, name, "· flow", mirror mark, lock and count are drawn here
    // in one pass (text from RowTextCache's CTLines, symbols tinted once and cached), into the row's one layer. Views
    // only where a control is needed: the name field while renaming, the hover buttons while a folder shows them.
    // The fields below aren't subviews: they hold the text, font and colour that are drawn.
    let name = NSTextField(labelWithString: "")
    /// Made only for a flow playlist (a text field is a good part of what a row costs to make).
    private lazy var mark: NSTextField = {
        let f = NSTextField(labelWithString: "· flow")
        f.font = Self.smallFont
        f.textColor = NSTokens.faint
        return f
    }()
    let count = NSTextField(labelWithString: "")
    /// Hover buttons, 20 × 20, 2 apart (frames set here: no stack view and its constraints). A subview only when shown.
    let buttons = PLButtonRow()
    var countTip: String? { didSet { count.toolTip = countTip } }
    private var depth = 0
    private var kind = 0   // 0 folder, 1 playlist, 2 rb folder, 3 rb playlist
    private var artID: String?
    private var artTask: Task<Void, Never>?
    private var buttonActions: [() -> Void] = []

    // What's drawn besides the text (set by configure, placed by layout).
    private var chevronImg: NSImage?, iconImg: NSImage?, iconTint: NSColor?
    private var showArt = false, showMirror = false, showLock = false
    private var artImage: CGImage?, artPlaceholder = true
    private var chevronRect = NSRect.zero, iconRect = NSRect.zero, artRect = NSRect.zero, mirrorRect = NSRect.zero, lockRect = NSRect.zero

    static let nameFont = Typo.nsBody(12.5)
    static let nameFontMedium = Typo.nsBody(12.5, weight: .medium)
    static let nameFontBold = Typo.nsBody(12.5, weight: .medium)
    static let monoFont = Typo.nsMono(10.5)
    static let smallFont = Typo.nsBody(11)
    static let chevronDown = NSImage(systemSymbolName: "chevron.down", accessibilityDescription: nil)?
        .withSymbolConfiguration(.init(pointSize: 8.5, weight: .bold))
    static let chevronRight = NSImage(systemSymbolName: "chevron.right", accessibilityDescription: nil)?
        .withSymbolConfiguration(.init(pointSize: 8.5, weight: .bold))
    static func symbol(_ n: String, _ size: CGFloat, _ w: NSFont.Weight = .regular) -> NSImage? {
        NSImage(systemSymbolName: n, accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: size, weight: w))
    }
    static let folderOpen = symbol("folder", 11)
    static let folderClosed = symbol("folder.fill", 11)
    static let folderMirror = symbol(MirrorIcon.folder, 11)
    static let smart = symbol("line.3.horizontal.decrease.circle", 13, .medium)
    static let note = symbol("music.note", 18 * 0.32, .light)
    static let rMark = symbol("r.square", 9, .medium)
    static let disc = symbol("opticaldiscdrive", 11)
    static let lockImg = symbol("lock", 9)

    static var chevronTint: NSColor { NSTokens.faint }
    static var folderTint: NSColor { NSColor(Tokens.cyan.opacity(0.85)) }
    static var mirrorTint: NSColor { NSTokens.tube.withAlphaComponent(0.8) }

    init() {
        super.init(frame: .zero)
        identifier = Self.id
        for f in [name, count] { f.lineBreakMode = .byTruncatingTail; f.maximumNumberOfLines = 1; f.cell?.truncatesLastVisibleLine = true }
        name.cell?.isScrollable = false
        name.translatesAutoresizingMaskIntoConstraints = true
        count.alignment = .right
        count.font = Self.monoFont
        textField = name
    }
    required init?(coder: NSCoder) { fatalError() }

    // MARK: drawing

    private var texts: [(field: NSTextField, rect: NSRect)] = []
    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        effectiveAppearance.performAsCurrentDrawingAppearance {
            if let c = chevronImg { drawImage(c, tint: Self.chevronTint, in: chevronRect) }
            if let i = iconImg { drawImage(i, tint: iconTint, in: iconRect) }
            if showArt { drawArt(ctx) }
            if showMirror { drawImage(Self.rMark, tint: Self.mirrorTint, in: mirrorRect) }
            if showLock { drawImage(Self.lockImg, tint: NSTokens.faint, in: lockRect) }
            for (f, r) in texts where r.intersects(dirtyRect) {
                let font = f.font ?? Self.nameFont
                let avail = r.width - 4
                guard avail > 1, !f.stringValue.isEmpty else { continue }
                let line = RowTextCache.shared.line(f.stringValue, font: font, color: (f.textColor ?? NSTokens.text).cgColor, width: avail)
                let lw = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
                let x = f.alignment == .right ? r.maxX - 2 - lw : r.minX + 2
                let base = r.minY + font.ascender.rounded()
                ctx.saveGState()
                ctx.textMatrix = .identity
                if isFlipped { ctx.translateBy(x: x, y: base); ctx.scaleBy(x: 1, y: -1) }
                else { ctx.translateBy(x: x, y: bounds.height - base) }
                ctx.textPosition = .zero
                CTLineDraw(line, ctx)
                ctx.restoreGState()
            }
        }
    }
    /// Exactly what an NSImageView of `box`'s size shows for `img` tinted `tint` (its scaling, centring and tint), rendered
    /// once per image / tint / size / appearance / scale into a bitmap and drawn from there.
    private static var rendered: [String: NSImage] = [:]
    static func viewImage(_ img: NSImage?, tint: NSColor?, size: NSSize, appearance: NSAppearance, scale: CGFloat) -> NSImage? {
        guard let img else { return nil }
        let key = "\(ObjectIdentifier(img).hashValue)|\(tint.map { "\($0)" } ?? "-")|\(size)|\(appearance.name.rawValue)|\(scale)"
        if let r = rendered[key] { return r }
        let v = NSImageView(frame: NSRect(origin: .zero, size: size))
        v.image = img
        v.contentTintColor = tint
        v.appearance = appearance
        guard let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(size.width * scale), pixelsHigh: Int(size.height * scale),
                                         bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
                                         bytesPerRow: 0, bitsPerPixel: 0) else { return nil }
        rep.size = size
        v.cacheDisplay(in: v.bounds, to: rep)
        let out = NSImage(size: size)
        out.addRepresentation(rep)
        rendered[key] = out
        return out
    }
    private func drawImage(_ img: NSImage?, tint: NSColor?, in box: NSRect) {
        guard box.width > 0, let r = Self.viewImage(img, tint: tint, size: box.size, appearance: effectiveAppearance,
                                                    scale: window?.backingScaleFactor ?? 2) else { return }
        // On whole device pixels, like the image views' layers were (a bitmap drawn between pixels would resample).
        let b = backingAlignedRect(box, options: [.alignMinXNearest, .alignMinYNearest, .alignWidthNearest, .alignHeightNearest])
        r.draw(in: b, from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
    }
    /// The 18 pt cover: raised tile, the art filled (aspect-fill) or the faint note centred.
    private func drawArt(_ ctx: CGContext) {
        NSTokens.raised.setFill()
        artRect.fill()
        if let img = artImage, !artPlaceholder {
            let iw = CGFloat(img.width), ih = CGFloat(img.height)
            guard iw > 0, ih > 0 else { return }
            let k = max(artRect.width / iw, artRect.height / ih)
            let dw = iw * k, dh = ih * k
            let r = NSRect(x: artRect.midX - dw / 2, y: artRect.midY - dh / 2, width: dw, height: dh)
            ctx.saveGState()
            ctx.clip(to: artRect)
            if isFlipped { ctx.translateBy(x: 0, y: r.maxY + r.minY); ctx.scaleBy(x: 1, y: -1) }
            ctx.interpolationQuality = .high
            ctx.draw(img, in: r)
            ctx.restoreGState()
        } else if let n = Self.noteTinted {
            // As the layer drew it (contentsGravity .center): its own size, centred.
            n.draw(in: NSRect(x: artRect.midX - n.size.width / 2, y: artRect.midY - n.size.height / 2, width: n.size.width, height: n.size.height),
                   from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
        }
    }

    /// The drawn texts follow the fields' frames (set in `layout`).
    private func commitTexts() {
        var t: [(NSTextField, NSRect)] = []
        if !name.isEditable { t.append((name, name.frame)) }
        if markShown { t.append((mark, mark.frame)) }
        if countShown { t.append((count, count.frame)) }
        texts = t
        // Tooltips where the views had them (count, mirror mark, lock).
        var tips: [Tip] = []
        if countShown, let tip = count.toolTip { tips.append(Tip(rect: count.frame, text: tip)) }
        if showMirror { tips.append(Tip(rect: mirrorRect, text: Strings.mirrorTip)) }
        if showLock { tips.append(Tip(rect: lockRect, text: PLS.readOnly)) }
        if tips != lastTips {   // re-registered only when they change (a reused row re-laid out on scroll keeps them)
            lastTips = tips
            removeAllToolTips()
            for t in tips { addTip(t.rect) }
        }
        needsDisplay = true
    }
    private var markShown = false, countShown = true
    private struct Tip: Equatable { var rect: NSRect; var text: String }
    private var lastTips: [Tip] = []

    // MARK: accessibility (the image views' elements, kept)

    private lazy var mirrorElement: NSAccessibilityElement = {
        let e = NSAccessibilityElement()
        e.setAccessibilityRole(.image); e.setAccessibilityLabel(Strings.mirrorTip); e.setAccessibilityParent(self)
        return e
    }()
    private lazy var lockElement: NSAccessibilityElement = {
        let e = NSAccessibilityElement()
        e.setAccessibilityRole(.image); e.setAccessibilityHelp(PLS.readOnly); e.setAccessibilityParent(self)
        return e
    }()
    override func accessibilityChildren() -> [Any]? {
        var out = super.accessibilityChildren() ?? []
        if showMirror { mirrorElement.setAccessibilityFrameInParentSpace(mirrorRect); out.append(mirrorElement) }
        if showLock { lockElement.setAccessibilityFrameInParentSpace(lockRect); out.append(lockElement) }
        return out
    }

    // MARK: configure

    func clear() { name.stringValue = ""; count.stringValue = ""; chevronImg = nil; iconImg = nil; showArt = false; needsLayout = true }

    private func reset() {
        chevronImg = nil; iconImg = nil; showArt = false; showMirror = false; showLock = false
        countShown = true; markShown = false
    }

    func configureFolder(name n: String, depth: Int, count c: Int, open: Bool, mirrored: Bool, mirrorRoot: Bool, renaming: Bool,
                         buttons bs: [(String, String, () -> Void)]) {
        reset(); kind = 0; self.depth = depth
        chevronImg = open ? Self.chevronDown : Self.chevronRight
        iconImg = mirrored ? Self.folderMirror : open ? Self.folderOpen : Self.folderClosed
        iconTint = mirrored ? Self.mirrorTint : Self.folderTint
        name.font = Self.nameFontBold
        name.textColor = mirrored ? NSTokens.muted : NSTokens.text
        if !name.isEditable { name.stringValue = n }
        count.font = Self.monoFont
        count.stringValue = "· \(c.formatted())"
        count.textColor = NSTokens.faint
        count.alignment = .left
        count.toolTip = L("nPlaylists", ["n": c.formatted()])
        countShown = !renaming
        showMirror = mirrorRoot && !renaming
        setButtons(bs)
        setAccessibilityLabel(n)
        needsLayout = true
    }

    func configurePlaylist(name n: String, depth: Int, smart: Bool, artID a: String?, art cache: ArtCache, flow: Bool,
                           following: Bool, count c: String, on: Bool, renaming: Bool) {
        reset(); kind = 1; self.depth = depth
        if smart {
            iconImg = Self.smart; iconTint = NSTokens.cyanNS
        } else {
            showArt = true
            loadArt(a, cache)
        }
        name.font = on ? Self.nameFontMedium : Self.nameFont
        name.textColor = on ? NSTokens.hi : NSTokens.text
        if !name.isEditable { name.stringValue = n }
        markShown = flow && !renaming
        showMirror = following && !renaming
        count.alignment = .right
        count.stringValue = c
        count.textColor = on ? NSTokens.tube : NSTokens.faint
        setButtons([])
        setAccessibilityLabel(n)
        needsLayout = true
    }

    func configureRBFolder(name n: String, depth: Int, count c: Int, open: Bool) {
        reset(); kind = 2; self.depth = depth
        chevronImg = open ? Self.chevronDown : Self.chevronRight
        iconImg = depth == 0 ? Self.disc : Self.folderOpen; iconTint = NSTokens.faint
        name.font = Self.nameFontBold; name.textColor = NSTokens.muted; name.stringValue = n
        count.alignment = .left
        count.stringValue = "· \(depth == 0 ? L("nPlaylists", ["n": c]) : String(c))"
        count.textColor = NSTokens.faint
        count.toolTip = nil
        showLock = depth == 0
        setButtons([])
        setAccessibilityLabel(n)
        needsLayout = true
    }

    func configureRBPlaylist(name n: String, depth: Int, count c: String, on: Bool) {
        reset(); kind = 3; self.depth = depth
        name.font = Self.nameFont; name.textColor = on ? NSTokens.hi : NSTokens.muted; name.stringValue = n
        count.alignment = .right; count.stringValue = c; count.textColor = on ? NSTokens.tube : NSTokens.faint; count.toolTip = nil
        setButtons([])
        setAccessibilityLabel(n)
        needsLayout = true
    }

    private func setButtons(_ bs: [(String, String, () -> Void)]) {
        buttonActions = bs.map(\.2)
        if bs.isEmpty { buttons.removeFromSuperview(); return }
        if buttons.superview == nil { addSubview(buttons) }
        if buttons.arrangedSubviews.count != bs.count {
            buttons.arrangedSubviews.forEach { $0.removeFromSuperview() }
            for k in bs.indices {
                let b = NSButton(image: NSImage(), target: self, action: #selector(buttonTapped(_:)))
                b.isBordered = false; b.tag = k
                b.contentTintColor = NSTokens.muted
                buttons.addArrangedSubview(b)
            }
        }
        for (k, b) in bs.enumerated() {
            guard let btn = buttons.arrangedSubviews[k] as? NSButton else { continue }
            btn.image = Self.symbol(b.0, 11)
            btn.toolTip = b.1
            btn.setAccessibilityLabel(b.1)
        }
    }
    @objc func buttonTapped(_ b: NSButton) { if buttonActions.indices.contains(b.tag) { buttonActions[b.tag]() } }

    private func loadArt(_ id: String?, _ cache: ArtCache) {
        let scale = window?.backingScaleFactor ?? 2
        let px = Int(18 * scale)
        guard id != artID || (id != nil && artImage == nil && artTask == nil) else { return }
        artID = id
        artTask?.cancel(); artTask = nil
        artImage = nil; artPlaceholder = true
        guard let id else { needsDisplay = true; return }
        if let hit = cache.cached(id, pixels: px) { artImage = hit; artPlaceholder = false; needsDisplay = true; return }
        artTask = Task { @MainActor [weak self] in
            let img = await cache.image(id, pixels: px)
            guard !Task.isCancelled, let self, self.artID == id else { return }
            self.artTask = nil
            guard let img else { return }
            self.artImage = img; self.artPlaceholder = false
            self.needsDisplay = true
        }
    }
    static let noteTinted: NSImage? = note.map { i in
        NSImage(size: i.size, flipped: false) { r in i.draw(in: r); NSTokens.faint.set(); r.fill(using: .sourceAtop); return true }
    }

    // MARK: renaming (the one text view, added only while editing)

    func startEditing(_ initial: String) {
        if name.superview == nil { addSubview(name) }
        name.isEditable = true
        name.isSelectable = true
        name.isBordered = false
        name.drawsBackground = true
        name.backgroundColor = NSColor(Tokens.ink)
        name.textColor = NSTokens.hi
        name.font = Self.nameFontMedium
        name.focusRingType = .none
        name.wantsLayer = true
        name.layer?.borderColor = NSTokens.sign.cgColor
        name.layer?.borderWidth = 1
        name.layer?.cornerRadius = Tokens.radius
        name.stringValue = initial
        countShown = false; markShown = false; showMirror = false
        needsLayout = true
        layoutSubtreeIfNeeded()
        window?.makeFirstResponder(name)
        name.currentEditor()?.selectAll(nil)
    }

    func endEditing() {
        name.isEditable = false
        name.isSelectable = false
        name.drawsBackground = false
        name.layer?.borderWidth = 0
        name.removeFromSuperview()
        countShown = true
        needsLayout = true
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        if name.isEditable { endEditing() }
    }

    // MARK: layout (frames of what's drawn; the same places the views had)

    override func layout() {
        super.layout()
        let h = bounds.height, w = bounds.width
        var x = Tokens.s3 + CGFloat(depth) * 16
        let right = w - (kind == 1 || kind == 3 ? Tokens.s3 : kind == 0 ? Tokens.s2 : Tokens.s3)
        func place(_ width: CGFloat, _ height: CGFloat, gap: CGFloat) -> NSRect {
            let r = NSRect(x: x, y: (h - height) / 2, width: width, height: height); x += width + gap; return r
        }
        let gap: CGFloat = kind == 0 || kind == 2 ? 6 : 7
        if kind == 0 || kind == 2 {
            chevronRect = place(10, 12, gap: gap)
            iconRect = place(14, 14, gap: gap)
        } else {
            x += 10 + gap   // the chevron's column
            if iconImg != nil { iconRect = place(18, 18, gap: gap) }
            else if showArt { artRect = place(18, 18, gap: gap) }
        }
        var rightEdge = right
        if buttons.superview != nil {
            let bw = CGFloat(buttons.arrangedSubviews.count) * 22 - 2
            buttons.frame = NSRect(x: rightEdge - bw, y: (h - 20) / 2, width: bw, height: 20)
            rightEdge -= bw + 6
        }
        if showLock { lockRect = NSRect(x: rightEdge - 10, y: (h - 12) / 2, width: 10, height: 12); rightEdge -= 16 }
        if name.isEditable {
            name.frame = NSRect(x: x, y: (h - 20) / 2, width: max(40, rightEdge - x), height: 20)
            commitTexts()
            return
        }
        defer { commitTexts() }
        let countW = !countShown ? 0 : ceil((count.stringValue as NSString).size(withAttributes: [.font: count.font ?? Self.monoFont]).width) + 1
        let markW = !markShown ? 0 : ceil((mark.stringValue as NSString).size(withAttributes: [.font: Self.smallFont]).width) + 4 + 7
        let mirrorW: CGFloat = showMirror ? 12 + gap : 0
        let font = name.font ?? Self.nameFont
        let nameIdeal = ceil((name.stringValue as NSString).size(withAttributes: [.font: font]).width) + 1
        let nameH = FastLabel.lineHeight(font)
        if kind == 0 || kind == 2 {
            // name, "· n", (mirror mark) left to right; the name gives way first.
            let avail = rightEdge - x - countW - mirrorW - (countW > 0 ? gap : 0)
            let nw = max(0, min(nameIdeal, avail))
            name.frame = name.frame(forAlignmentRect: NSRect(x: x, y: (h - nameH) / 2, width: nw, height: nameH)); x += nw + gap
            if countW > 0 { count.frame = count.frame(forAlignmentRect: NSRect(x: x, y: (h - nameH) / 2, width: countW, height: nameH)); x += countW + gap }
            if showMirror { mirrorRect = NSRect(x: x, y: (h - 12) / 2, width: 12, height: 12) }
        } else {
            // name (· flow) (mirror) … count at the right.
            let countX = rightEdge - countW
            if countW > 0 { count.frame = count.frame(forAlignmentRect: NSRect(x: countX, y: (h - nameH) / 2, width: countW, height: nameH)) }
            let avail = countX - 4 - x - markW - mirrorW
            let nw = max(0, min(nameIdeal, avail))
            name.frame = name.frame(forAlignmentRect: NSRect(x: x, y: (h - nameH) / 2, width: nw, height: nameH)); x += nw + 7
            if markShown { mark.frame = NSRect(x: x, y: (h - nameH) / 2, width: markW - 7, height: nameH); x += markW }
            if showMirror { mirrorRect = NSRect(x: x, y: (h - 12) / 2, width: 12, height: 12) }
        }
    }
}

/// "New playlist" (click, or drop songs to start one with them): a ghost row, tinted only on hover / while targeted.
final class PLNewRowCell: NSTableCellView {
    static let id = NSUserInterfaceItemIdentifier("pl.newcell")
    let plus = NSImageView()
    let title = NSTextField(labelWithString: PLS.newPlaylistDrop)
    let hint = NSTextField(labelWithString: PLS.newPlaylistDropHint)
    let bar = NSView()
    let bg = NSView()
    init() {
        super.init(frame: .zero)
        identifier = Self.id
        for v in [bg, bar, plus, title, hint] { addSubview(v) }
        bg.wantsLayer = true; bar.wantsLayer = true
        bar.layer?.backgroundColor = NSTokens.sign.cgColor
        plus.image = PLTreeCell.symbol("plus", 11, .semibold)
        title.font = Typo.nsBody(12, weight: .medium)
        hint.font = Typo.nsBody(10.5)
        toolTip = PLS.newPlaylistDropTip + "  ⌘N"
        setAccessibilityRole(.button)
        setAccessibilityLabel(PLS.newPlaylistDrop)
    }
    required init?(coder: NSCoder) { fatalError() }
    func configure(targeted: Bool, hover: Bool) {
        let fg = targeted ? NSTokens.hi : hover ? NSTokens.text : NSTokens.muted
        plus.contentTintColor = fg; title.textColor = fg
        hint.textColor = targeted ? NSTokens.tube : NSTokens.faint
        bg.layer?.backgroundColor = (targeted ? NSColor(Tokens.sign.opacity(0.2)) : hover ? NSColor(Tokens.tint(0.04)) : .clear).cgColor
        bar.isHidden = !targeted
    }
    override func layout() {
        super.layout()
        let inner = bounds.insetBy(dx: 0, dy: Tokens.s1)
        bg.frame = inner
        bar.frame = NSRect(x: 0, y: inner.minY, width: 2, height: inner.height)
        let x = Tokens.s3
        plus.frame = NSRect(x: x, y: inner.midY - 7, width: 12, height: 14)
        let tx = x + 12 + Tokens.s2
        let th = ceil(title.intrinsicContentSize.height), hh = ceil(hint.intrinsicContentSize.height)
        let total = th + 1 + hh
        let top = inner.midY + total / 2
        title.frame = NSRect(x: tx, y: top - th, width: bounds.width - tx - Tokens.s3, height: th)
        hint.frame = NSRect(x: tx, y: top - th - 1 - hh, width: bounds.width - tx - Tokens.s3, height: hh)
    }
}

/// While dragging a playlist or folder: drop here to move it to the top level.
final class PLStripCell: NSTableCellView {
    static let id = NSUserInterfaceItemIdentifier("pl.strip")
    let label = NSTextField(labelWithString: L("topLevel"))
    let box = NSView()
    init() {
        super.init(frame: .zero)
        identifier = Self.id
        addSubview(box); addSubview(label)
        box.wantsLayer = true
        label.font = Typo.nsBody(11); label.alignment = .center
    }
    required init?(coder: NSCoder) { fatalError() }
    func configure(targeted: Bool) {
        label.textColor = targeted ? NSTokens.tube : NSTokens.muted
        box.layer?.backgroundColor = (targeted ? NSColor(Tokens.sign.opacity(0.16)) : .clear).cgColor
        let dash = CAShapeLayer()
        box.layer?.sublayers?.forEach { $0.removeFromSuperlayer() }
        dash.strokeColor = (targeted ? NSTokens.sign : NSTokens.line).cgColor
        dash.fillColor = nil; dash.lineDashPattern = [4, 3]; dash.lineWidth = 1
        box.layer?.addSublayer(dash)
        needsLayout = true
    }
    override func layout() {
        super.layout()
        box.frame = NSRect(x: Tokens.s2, y: 0, width: bounds.width - 2 * Tokens.s2, height: 34)
        if let dash = box.layer?.sublayers?.first as? CAShapeLayer {
            dash.frame = box.bounds
            dash.path = CGPath(roundedRect: box.bounds.insetBy(dx: 0.5, dy: 0.5), cornerWidth: Tokens.radius, cornerHeight: Tokens.radius, transform: nil)
        }
        let lh = ceil(label.intrinsicContentSize.height)
        label.frame = NSRect(x: box.frame.minX, y: box.frame.midY - lh / 2, width: box.frame.width, height: lh)
    }
}

final class PLSeparatorCell: NSTableCellView {
    static let id = NSUserInterfaceItemIdentifier("pl.sep")
    init() { super.init(frame: .zero); identifier = Self.id; wantsLayer = true }
    required init?(coder: NSCoder) { fatalError() }
    override var wantsUpdateLayer: Bool { true }
    override func updateLayer() {
        let line = layer?.sublayers?.first ?? { let l = CALayer(); layer?.addSublayer(l); return l }()
        line.backgroundColor = NSTokens.line.cgColor
        line.frame = NSRect(x: 0, y: floor(bounds.midY), width: bounds.width, height: 1)
    }
    override func layout() { super.layout(); needsDisplay = true }
}

final class PLHintsCell: NSTableCellView {
    static let id = NSUserInterfaceItemIdentifier("pl.hints")
    let label = NSTextField(wrappingLabelWithString: "")
    init() {
        super.init(frame: .zero); identifier = Self.id
        label.font = Typo.nsBody(10.5); label.textColor = NSTokens.faint; label.isSelectable = false
        addSubview(label)
    }
    required init?(coder: NSCoder) { fatalError() }
    static func text(folders: Bool) -> NSAttributedString {
        let p = NSMutableParagraphStyle(); p.paragraphSpacing = Tokens.s2
        let text = (folders ? [L("dragToFolder"), L("exportHint")] : [L("exportHint")]).joined(separator: "\n")
        return NSAttributedString(string: text, attributes: [.font: Typo.nsBody(10.5), .foregroundColor: NSTokens.faint, .paragraphStyle: p])
    }
    /// The height the row needs at this width.
    /// [akplaylists] Measured once per (folders, width): an update at a width seen before doesn't measure text.
    static var heights: [Int: CGFloat] = [:]
    static func key(_ folders: Bool, _ width: CGFloat) -> Int { Int(width.rounded()) * 2 + (folders ? 1 : 0) }
    static func measure(folders: Bool, width: CGFloat) -> CGFloat {
        if let h = heights[key(folders, width)] { return h }
        let h = compute(folders: folders, width: width, text: text(folders: folders))
        heights[key(folders, width)] = h
        return h
    }
    static func compute(folders: Bool, width: CGFloat, text: NSAttributedString) -> CGFloat {
        let w = max(40, width - 2 * Tokens.s3)
        let h = ceil(text.boundingRect(with: NSSize(width: w, height: 10_000), options: [.usesLineFragmentOrigin]).height)
        return h + 16 + 2   // Tokens.s4
    }
    @discardableResult func configure(folders: Bool, width: CGFloat) -> CGFloat {
        label.attributedStringValue = Self.text(folders: folders)
        label.preferredMaxLayoutWidth = max(40, width - 2 * Tokens.s3)
        return 0
    }
    override func layout() {
        super.layout()
        label.frame = NSRect(x: Tokens.s3, y: 0, width: bounds.width - 2 * Tokens.s3, height: bounds.height - Tokens.s4)
    }
    override var isFlipped: Bool { false }
}

extension NSTokens {
    static let cyanNS = NSColor(Tokens.cyan)
}

/// [akplaylists] The Playlists list's row / cell views (and their symbols, fonts, text rendering) made at idle after
/// launch, a few per run-loop turn, so the first visit doesn't build ~30 rows on its frame.
@MainActor enum PLTreeCellPool {
    private static var cells: [PLTreeCell] = []
    private static var rows: [PLTreeRowView] = []
    static private(set) var made = 0, missed = 0
    static func cell() -> PLTreeCell { if let c = cells.popLast() { return c }; missed += 1; return PLTreeCell() }
    static func row() -> PLTreeRowView { rows.popLast() ?? PLTreeRowView() }
    private static var warming = false
    static func prewarm(_ n: Int = 24, after: TimeInterval = 2.0) {
        guard !warming else { return }
        warming = true
        func step() -> Bool {
            if made == 0 {
                // Statics (symbols, fonts) and one cell drawn once: CoreText / symbol caches warm.
                _ = PLTreeCell.chevronDown; _ = PLTreeCell.chevronRight; _ = PLTreeCell.folderOpen; _ = PLTreeCell.folderClosed
                _ = PLTreeCell.folderMirror; _ = PLTreeCell.smart; _ = PLTreeCell.note; _ = PLTreeCell.noteTinted; _ = PLTreeCell.rMark
                _ = PLTreeCell.disc; _ = PLTreeCell.lockImg
                for f in [PLTreeCell.nameFont, PLTreeCell.nameFontMedium, PLTreeCell.monoFont, PLTreeCell.smallFont] { _ = FastLabel.lineHeight(f) }
                let c = PLTreeCell()
                c.frame = NSRect(x: 0, y: 0, width: 280, height: 28)
                c.name.stringValue = "Warm-up 0123"; c.count.stringValue = "123"
                c.layoutSubtreeIfNeeded()
                if let rep = c.bitmapImageRepForCachingDisplay(in: c.bounds) { c.cacheDisplay(in: c.bounds, to: rep) }
                cells.append(c); rows.append(PLTreeRowView()); made += 1
                return true
            }
            for _ in 0..<2 {
                guard made < n else { warming = false; return false }
                cells.append(PLTreeCell()); rows.append(PLTreeRowView()); made += 1
            }
            return true
        }
        // [int] Two rows per idle step of the one scheduler (`Prewarm`).
        Prewarm.idle("playlists rows") { step() }
    }
    static func drain() { cells = []; rows = []; warming = false }
}


/// [akplaylists] Every font the Playlists screen draws with, shaped once off the main thread at launch (CoreText's
/// glyph / shaping caches are process-wide), so its first update doesn't pay for cold font loading and GSUB shaping on
/// the main thread (the ZeroLag proof's 94 ms Playlists switch hang was that). CoreText only (`CTLine` is thread-safe;
/// TextKit measuring off the main thread is not, and hung a snapshot run). The list's hints height is measured on the
/// main thread, once per width (`PLHintsCell.heights`).
@MainActor enum PLTextWarm {
    private static var started = false
    static func start() {
        guard !started else { return }
        started = true
        let fonts: [CTFont] = ([Typo.nsBody(12.5), Typo.nsBody(12.5, weight: .medium), Typo.nsBody(12), Typo.nsBody(12, weight: .medium),
                                Typo.nsBody(11), Typo.nsBody(11.5), Typo.nsBody(10.5), Typo.nsMono(10.5), Typo.nsMono(11), Typo.nsLabel(10),
                                Typo.nsLabel(10.5), Typo.nsLabel(13), NSFont(name: "Michroma", size: 19)] as [NSFont?]).compactMap { $0 as CTFont? }
        let sample = "Playlists Warm-up · ABCDEFGHIJKLMNOPQRSTUVWXYZ abcdefghijklmnopqrstuvwxyz 0123456789 – › · " + PLHintsCell.text(folders: true).string
        nonisolated(unsafe) let fs = fonts
        Task.detached(priority: .utility) {
            for f in fs {
                let a = CFAttributedStringCreate(nil, sample as CFString, [kCTFontAttributeName: f] as CFDictionary)!
                let line = CTLineCreateWithAttributedString(a)
                _ = CTLineGetTypographicBounds(line, nil, nil, nil)
            }
        }
    }
}

/// [akplaylists] A row of fixed-size buttons laid out by frame (`NSStackView`'s API, none of its constraints).
final class PLButtonRow: NSView {
    private(set) var arrangedSubviews: [NSView] = []
    let side: CGFloat = 20, spacing: CGFloat = 2
    func addArrangedSubview(_ v: NSView) { arrangedSubviews.append(v); addSubview(v); needsLayout = true }
    override func willRemoveSubview(_ v: NSView) { super.willRemoveSubview(v); arrangedSubviews.removeAll { $0 === v } }
    override func layout() {
        super.layout()
        for (k, v) in arrangedSubviews.enumerated() {
            v.frame = NSRect(x: CGFloat(k) * (side + spacing), y: (bounds.height - side) / 2, width: side, height: side)
        }
    }
}
