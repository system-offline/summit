import AppKit
import SummitKit
import SummitUI
import SwiftUI

// [aklower] Perform's playlists list in AppKit (was a SwiftUI ScrollView + LazyVStack: p99 10.2 ms main thread per
// scroll step with 200 playlists, MenuSmoothnessTests). A view-based NSTableView over the flat outline rows
// (PlaylistLogic.outline: folders open / close in place), cells reused, nothing re-rendered while scrolling or while
// decks play. Same rows, look and behaviour: All tracks, Liked (drop to like), New playlist (click or drop),
// folders (click to open / close), playlists (click to show, double-click to rename inline, × on hover to delete,
// drop tracks to add, right-click Open / Rename / Delete as a native menu built at open), rekordbox's own (read
// only). Model reads go through withObservationTracking; folder / rekordbox open state is in FastPrefs (a
// UserDefaults.standard write re-renders every @AppStorage view).

@MainActor
final class PerformSidebarView: RailBox, NSTableViewDataSource, NSTableViewDelegate, NSTextFieldDelegate {
    enum Row: Hashable {
        case all, liked, new, sep(Int), folder(id: Int, depth: Int, open: Bool), empty(folder: Int, depth: Int)
        case playlist(id: Int, depth: Int), rbHeader, rb(key: String)
        var height: CGFloat {
            switch self {
            case .sep: return 9
            case .folder, .rbHeader: return 24
            case .empty: return 20
            default: return 26
            }
        }
    }

    // MARK: inputs

    let state: PerformBrowserState
    let model: PerformModel
    var library: LibraryStore? { didSet { if library !== oldValue { scheduleRefresh() } } }
    var playlists: PlaylistStore? { didSet { if playlists !== oldValue { scheduleRefresh() } } }
    var toasts: ToastCenter?
    var undo: UndoManager?

    // MARK: views

    private let title = RailLabel()
    private let plus = SidebarIconButton(symbol: "plus")
    private let line = RailHairline()
    let scroll = NSScrollView()
    let table = SidebarTable()
    private(set) var rows: [Row] = []
    /// Tests.
    private(set) var refreshes = 0
    static weak var current: PerformSidebarView?

    private var hoverRow = -1 { didSet { if hoverRow != oldValue { reconfigure([oldValue, hoverRow]) } } }
    private var dropRow = -1 { didSet { if dropRow != oldValue { reconfigure([oldValue, dropRow]) } } }

    init(state: PerformBrowserState, model: PerformModel) {
        self.state = state
        self.model = model
        super.init(frame: .zero)
        title.set(RailText.attr(PerfS.playlistsTitle, RailText.label(10), NSTokens.sign, tracking: 2, upper: true))
        addSubview(title)
        plus.toolTip = PerfS.newPlaylistHelp
        plus.setAccessibilityLabel(PerfS.newPlaylistHelp)
        plus.action = { [weak self] in self?.create(self?.selectionIDs() ?? []) }
        addSubview(plus)
        addSubview(line)
        let col = NSTableColumn(identifier: .init("row"))
        col.resizingMask = .autoresizingMask
        table.addTableColumn(col)
        table.headerView = nil
        table.style = .plain
        table.intercellSpacing = .zero
        table.backgroundColor = .clear
        table.selectionHighlightStyle = .none
        table.gridStyleMask = []
        table.rowSizeStyle = .custom
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.focusRingType = .none
        table.usesAutomaticRowHeights = false
        table.dataSource = self
        table.delegate = self
        table.target = self
        table.action = #selector(clicked)
        table.doubleAction = #selector(doubleClicked)
        table.registerForDraggedTypes([TrackDrag.pasteboardType])
        table.setDraggingSourceOperationMask([], forLocal: true)
        table.owner = self
        table.menu = SummitMenu.lazy { [weak self] in self?.menuItems() ?? [] }
        table.setAccessibilityLabel(PerfS.playlistsTitle)
        scroll.documentView = table
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.scrollerStyle = .overlay
        scroll.automaticallyAdjustsContentInsets = false
        scroll.contentInsets = NSEdgeInsets(top: 4, left: 0, bottom: 4, right: 0)
        addSubview(scroll)
        Self.current = self
    }
    required init?(coder: NSCoder) { fatalError() }

    override func layout() {
        super.layout()
        let w = bounds.width
        let tw = RailText.width(PerfS.playlistsTitle, RailText.label(10), tracking: 2, upper: true)
        title.frame = CGRect(x: Tokens.s3 - 2, y: 12, width: tw + 6, height: 14)
        plus.frame = CGRect(x: w - Tokens.s1 - 26, y: 6, width: 26, height: 26)
        line.frame = CGRect(x: 0, y: 38, width: w, height: 1 / (window?.backingScaleFactor ?? 2))
        scroll.frame = CGRect(x: 0, y: 38 + line.frame.height, width: w, height: max(0, bounds.height - 38 - line.frame.height))
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { refresh() }
    }

    // MARK: model → rows

    private var scheduled = false
    func scheduleRefresh() {
        guard !scheduled else { return }
        scheduled = true
        onMainLoop { [weak self] in self?.refresh() }
    }

    struct Shown: Equatable {
        var rows: [Row]
        var source: String
        var renaming: Int?
        var flash: Int?
        var demoDrag: Bool
        var counts: [Int]
        var names: [String]
    }
    private var shown: Shown?

    func refresh() {
        scheduled = false
        if let old = renamingID, old != state.renaming { commitRename() }   // before its row is reused or renumbered
        withObservationTracking { apply() } onChange: { [weak self] in
            onMainLoop { self?.scheduleRefresh() }
        }
    }

    private func apply() {
        guard let library, let playlists else { return }
        refreshes += 1
        var r: [Row] = [.all, .liked, .new, .sep(0)]
        let closed = SidebarPrefs.closed
        let out = PlaylistLogic.outline(playlists: playlists.playlists, folders: playlists.folders, closed: closed)
        for o in out {
            switch o {
            case let .folder(id, depth, count, open):
                r.append(.folder(id: id, depth: depth, open: open))
                if open && count == 0 && playlists.folders(in: id).isEmpty { r.append(.empty(folder: id, depth: depth)) }
            case let .playlist(id, depth): r.append(.playlist(id: id, depth: depth))
            default: break
            }
        }
        let showRB = (library.rekordbox?.mirror).map { $0.isNull } ?? true
        if showRB && !playlists.rbPlaylists.isEmpty {
            r.append(.sep(1)); r.append(.rbHeader)
            if SidebarPrefs.rbOpen { for p in playlists.rbPlaylists { r.append(.rb(key: p.key)) } }
        }
        // What the visible cells show (names, counts…): a change reconfigures them, a row-list change reloads.
        let s = Shown(rows: r, source: state.source.key, renaming: state.renaming, flash: state.flash, demoDrag: model.demoDrag,
                      counts: [library.tracks.count, library.liked.count] + playlists.playlists.map(\.ids.count),
                      names: playlists.playlists.map(\.name) + playlists.folders.map(\.name))
        _ = library.rekordbox?.mirrorState
        // Removed playlist shown: back to All tracks.
        if case .playlist(let id) = state.source, playlists.playlist(id) == nil { DispatchQueue.main.async { [state] in state.source = .all } }
        guard s != shown else { return }
        // [sw-bugs] A name is being typed: a count or a badge changing (a download landing, a like) used to put the old
        // name back over it. The rows catch up when the edit ends (it refreshes).
        if let id = state.renaming, editing(id) { return }
        let rowsChanged = shown?.rows != r
        shown = s
        rows = r
        if rowsChanged { table.reloadData() } else { reconfigure(Array(0..<rows.count).filter { isVisible($0) }) }
        if let id = state.renaming, let i = rows.firstIndex(where: { if case .playlist(id, _) = $0 { return true }; return false }) {
            table.scrollRowToVisible(i)
            DispatchQueue.main.async { [weak self] in self?.beginRename(row: i) }
        }
    }

    private func isVisible(_ i: Int) -> Bool { table.rows(in: table.visibleRect).contains(i) }

    private func reconfigure(_ indices: [Int]) {
        for i in indices where i >= 0 && i < rows.count {
            if let c = table.view(atColumn: 0, row: i, makeIfNecessary: false) as? SidebarCell { configure(c, i) }
        }
    }

    // MARK: table

    func numberOfRows(in tableView: NSTableView) -> Int { rows.count }
    func tableView(_ tableView: NSTableView, heightOfRow row: Int) -> CGFloat { rows[row].height }
    func tableView(_ tableView: NSTableView, shouldSelectRow row: Int) -> Bool { false }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        let id = NSUserInterfaceItemIdentifier("cell")
        let c = (tableView.makeView(withIdentifier: id, owner: nil) as? SidebarCell) ?? {
            let c = SidebarCell(); c.identifier = id; c.name.delegate = self; return c
        }()
        configure(c, row)
        return c
    }

    func tableView(_ tableView: NSTableView, rowViewForRow row: Int) -> NSTableRowView? {
        let id = NSUserInterfaceItemIdentifier("rowv")
        if let v = tableView.makeView(withIdentifier: id, owner: nil) as? NSTableRowView { return v }
        let v = SidebarRowView(); v.identifier = id; return v
    }

    private func configure(_ c: SidebarCell, _ i: Int) {
        guard let library, let playlists else { return }
        let row = rows[i]
        let hover = hoverRow == i, target = dropRow == i
        var f = SidebarCell.Face()
        f.hover = hover; f.target = target
        switch row {
        case .all:
            f.icon = "square.stack"; f.name = PerfS.allTracks; f.count = library.tracks.count; f.selected = state.source == .all
            f.help = PerfS.allTracksHelp
        case .liked:
            f.icon = "heart"; f.name = PerfS.liked; f.count = library.liked.count; f.selected = state.source == .liked
            f.help = PerfS.likedHelp
        case .new:
            f.icon = "plus.rectangle.on.rectangle"; f.name = PerfS.newPlaylist; f.accent = true; f.target = target || model.demoDrag
            f.help = PerfS.newPlaylistDropHelp
        case .sep:
            f.kind = .separator
        case let .folder(id, depth, open):
            let mirror = library.rekordbox?.mirrorState
            let mirrored = id == mirror?.root || (mirror?.folders ?? []).contains(id)
            f.kind = .folder(open: open); f.depth = depth
            f.icon = mirrored ? MirrorIcon.folder : "folder"
            f.name = id == mirror?.root ? Strings.mirrorFolderName : playlists.folder(id)?.name ?? ""
            f.mirror = mirrored
            f.help = mirrored ? Strings.mirrorTip + " · " + PerfS.folderHelp : PerfS.folderHelp
        case let .empty(_, depth):
            f.kind = .note; f.depth = depth; f.name = PerfS.emptyFolder
        case let .playlist(id, depth):
            guard let p = playlists.playlist(id) else { break }
            let ro = p.isRekordboxMirror
            f.depth = depth
            f.icon = p.isSmart ? "line.3.horizontal.decrease.circle" : "music.note.list"
            f.iconColor = p.isSmart ? NSColor(Tokens.cyan) : nil
            f.name = p.name; f.count = p.ids.count; f.selected = state.source == .playlist(id)
            f.mirror = ro
            f.deletable = !ro
            f.flash = state.flash == id
            f.help = ro ? Strings.mirrorTip : p.isSmart ? p.smartRules.sentence() : PerfS.playlistRowHelp
        case .rbHeader:
            f.kind = .rbHeader(open: SidebarPrefs.rbOpen); f.name = PerfS.rekordboxRO
        case let .rb(key):
            guard let p = playlists.rbPlaylists.first(where: { $0.key == key }) else { break }
            f.icon = "lock"; f.name = p.name; f.count = p.ids.count; f.depth = 1; f.selected = state.source == .rekordbox(key)
            f.help = (p.folders + [p.name]).joined(separator: " › ")
        }
        c.onDelete = { [weak self] in if case let .playlist(id, _) = row { self?.delete(id) } }
        c.face = f
    }

    // MARK: hover (table-wide tracking: cells don't each track)

    func hover(_ p: NSPoint?) {
        guard let p else { hoverRow = -1; return }
        hoverRow = table.row(at: p)
    }

    // MARK: actions

    @objc private func clicked() {
        let i = table.clickedRow
        guard i >= 0, i < rows.count else { return }
        switch rows[i] {
        case .all: state.source = .all
        case .liked: state.source = .liked
        case .new: create(selectionIDs())
        case let .folder(id, _, _): SidebarPrefs.toggle(id); refresh()
        case let .playlist(id, _):
            // The × (on hover) deletes; anywhere else shows the playlist.
            if let c = table.view(atColumn: 0, row: i, makeIfNecessary: false) as? SidebarCell,
               c.deleteHit(table.convert(table.window?.mouseLocationOutsideOfEventStream ?? .zero, from: nil), in: table) {
                delete(id)
            } else { state.source = .playlist(id) }
        case .rbHeader: SidebarPrefs.rbOpen.toggle(); refresh()
        case let .rb(key): state.source = .rekordbox(key)
        default: break
        }
    }

    @objc private func doubleClicked() {
        let i = table.clickedRow   // `menuRow` is the right-clicked one
        guard i >= 0, i < rows.count, case let .playlist(id, _) = rows[i], let p = playlists?.playlist(id), !p.isRekordboxMirror else { return }
        state.renaming = id
    }

    func canShowMenu(forRow i: Int) -> Bool {
        guard i >= 0, i < rows.count else { return false }
        switch rows[i] {
        case .playlist, .rb: return true
        case let .folder(id, _, _):
            guard let playlists else { return false }
            let ids = PLTreeCoordinator.collectTrackIDs(inFolder: id, store: playlists)
            return !LightModel.shared.quickGenerateMenuItems(ids).isEmpty
        default: return false
        }
    }

    private func menuItems() -> [TrackMenuItem] {
        let i = table.menuRow
        table.menuRow = -1
        guard i >= 0, i < rows.count else { return [] }
        switch rows[i] {
        case let .playlist(id, _):
            guard let p = playlists?.playlist(id) else { return [] }
            var items: [TrackMenuItem] = [.action(PerfS.open) { [weak self] in self?.state.source = .playlist(id) }]
            let light = LightModel.shared.quickGenerateMenuItems(p.ids)
            if !light.isEmpty {
                items.append(.divider)
                items += light
                items.append(.action(L("light.menu.openEdit", en: "Open in Lighting Edit"), symbol: "square.and.pencil") {
                    LightModel.shared.openEdit(trackID: p.ids.first, tab: .patterns, playlistFilter: "pl:\(id)")
                })
            }
            if !p.isRekordboxMirror {
                if !light.isEmpty { items.append(.divider) }
                items.append(.action(PerfS.rename) { [weak self] in self?.state.renaming = id })
                items.append(.action(PerfS.delete) { [weak self] in self?.delete(id) })
            }
            return items
        case let .folder(id, _, _):
            guard let playlists else { return [] }
            let ids = PLTreeCoordinator.collectTrackIDs(inFolder: id, store: playlists)
            return LightModel.shared.quickGenerateMenuItems(ids)
        case let .rb(key):
            guard let p = playlists?.rbPlaylists.first(where: { $0.key == key }) else { return [] }
            var items: [TrackMenuItem] = [.action(PerfS.open) { [weak self] in self?.state.source = .rekordbox(key) }]
            let light = LightModel.shared.quickGenerateMenuItems(p.ids)
            if !light.isEmpty {
                items.append(.divider)
                items += light
                items.append(.action(L("light.menu.openEdit", en: "Open in Lighting Edit"), symbol: "square.and.pencil") {
                    LightModel.shared.openEdit(trackID: p.ids.first, tab: .patterns, playlistFilter: "rb:\(key)")
                })
            }
            return items
        default:
            return []
        }
    }

    private func selectionIDs() -> [String] {
        guard let library, let playlists, !state.selection.isEmpty else { return [] }
        return state.sourceTracks(library, playlists).map(\.id).filter { state.selection.contains($0) }
    }

    private func create(_ ids: [String]) {
        guard let playlists, let toasts else { return }
        let state = self.state
        Task { await PerformSidebar.createPlaylist(ids: ids, playlists: playlists, state: state, toasts: toasts) }
    }

    private func like(_ ids: [String]) {
        guard let library, let toasts else { return }
        let new = ids.filter { !library.isLiked($0) }
        guard !new.isEmpty else { toasts.show(PerfS.alreadyLiked); return }
        for id in new { library.setLiked(id, true, undoable: false) }
        let lib = library
        undo?.registerUndo(withTarget: lib) { l in MainActor.assumeIsolated { for id in new { l.setLiked(id, false, undoable: false) } } }
        undo?.setActionName(PerfS.like)
        toasts.show(PerfS.likedN(new.count), undoing: undo)
    }

    private func delete(_ id: Int) {
        if state.source == .playlist(id) { state.source = .all }
        playlists?.delete(id)
    }

    // MARK: rename (inline NSTextField)

    private var renamingRow = -1
    /// The playlist whose name the open field holds (`state.renaming` may already be the next one).
    private var renamingID: Int?
    /// Ends the open edit, saving what was typed.
    private func commitRename() {
        guard renamingID != nil else { return }
        table.window?.makeFirstResponder(table)
        renamingID = nil
    }
    private func editing(_ id: Int) -> Bool {
        guard renamingRow >= 0, renamingRow < rows.count, case .playlist(id, _) = rows[renamingRow],
              let c = table.view(atColumn: 0, row: renamingRow, makeIfNecessary: false) as? SidebarCell else { return false }
        return c.name.currentEditor() != nil
    }
    private func beginRename(row i: Int) {
        guard i < rows.count, case let .playlist(id, _) = rows[i], state.renaming == id,
              let c = table.view(atColumn: 0, row: i, makeIfNecessary: true) as? SidebarCell else { return }
        if renamingID == id, c.name.currentEditor() != nil { return }   // open already: keep what's typed
        commitRename()
        renamingRow = i
        renamingID = id
        c.beginEditing()
    }

    func controlTextDidEndEditing(_ obj: Notification) {
        guard let f = obj.object as? NSTextField, let id = renamingID else { return }
        renamingID = nil
        let cancelled = (obj.userInfo?["NSTextMovement"] as? Int) == NSTextMovement.cancel.rawValue
        let n = f.stringValue.trimmingCharacters(in: .whitespaces)
        if state.renaming == id { state.renaming = nil }
        renamingRow = -1
        if !cancelled, !n.isEmpty, n != playlists?.playlist(id)?.name { playlists?.rename(id, to: n) }
        f.isEditable = false
        f.isSelectable = false   // a label again (a selectable one answers a right-click with the text menu)
        refresh()
    }
    func control(_ control: NSControl, textView: NSTextView, doCommandBy sel: Selector) -> Bool {
        if sel == #selector(NSResponder.cancelOperation(_:)) {
            renamingID = nil
            state.renaming = nil
            renamingRow = -1
            (control as? NSTextField)?.abortEditing()
            control.isEnabled = true
            // [sw-bugs] A label again, with the old name: it stayed an editable field showing what was typed.
            (control.superview as? SidebarCell)?.cancelEditing()
            refresh()
            return true
        }
        return false
    }

    // MARK: drops (tracks onto Liked / New playlist / a playlist)

    private func dropAllowed(_ i: Int) -> Bool {
        guard i >= 0, i < rows.count else { return false }
        switch rows[i] {
        case .liked, .new: return true
        case let .playlist(id, _): if let p = playlists?.playlist(id) { return !p.isRekordboxMirror && !p.isSmart }; return false
        default: return false
        }
    }

    func tableView(_ tableView: NSTableView, validateDrop info: NSDraggingInfo, proposedRow row: Int,
                   proposedDropOperation op: NSTableView.DropOperation) -> NSDragOperation {
        let i = tableView.row(at: tableView.convert(info.draggingLocation, from: nil))
        guard dropAllowed(i) else { dropRow = -1; return [] }
        tableView.setDropRow(i, dropOperation: .on)
        dropRow = i
        return .copy
    }

    func tableView(_ tableView: NSTableView, acceptDrop info: NSDraggingInfo, row: Int, dropOperation: NSTableView.DropOperation) -> Bool {
        let i = dropRow
        dropRow = -1
        let ids = TrackDrag.ids(from: info.draggingPasteboard)
        guard !ids.isEmpty, dropAllowed(i) else { return false }
        switch rows[i] {
        case .liked: like(ids)
        case .new: create(ids)
        case let .playlist(id, _):
            playlists?.add(ids, to: id)
            state.flash = id
            let state = self.state
            Task { try? await Task.sleep(for: .milliseconds(600)); if state.flash == id { state.flash = nil } }
        default: return false
        }
        return true
    }

    func dragEnded() { dropRow = -1 }
}

/// The sidebar's table: hover tracked once for the whole table; drag exit clears the drop row; no focus ring.
@MainActor
final class SidebarTable: NSTableView {
    weak var owner: PerformSidebarView?
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    /// [aklower] The right-clicked row; NSTableView's `menu(for:)` (its highlight ring re-displays the list) skipped.
    var menuRow = -1
    override func menu(for event: NSEvent) -> NSMenu? {
        let r = row(at: convert(event.locationInWindow, from: nil))
        guard let m = menu, owner?.canShowMenu(forRow: r) == true else {
            menuRow = -1
            ContextRing.hide()
            return nil
        }
        menuRow = r
        ContextRing.show(self, row: menuRow, menu: m) { [weak self] in self?.menuRow = -1 }
        return m
    }
    private var area: NSTrackingArea?
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let a = area { removeTrackingArea(a) }
        let a = NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect], owner: self)
        addTrackingArea(a); area = a
    }
    override func mouseMoved(with e: NSEvent) { owner?.hover(convert(e.locationInWindow, from: nil)) }
    override func mouseEntered(with e: NSEvent) { owner?.hover(convert(e.locationInWindow, from: nil)) }
    override func mouseExited(with e: NSEvent) { owner?.hover(nil) }
    override func scrollWheel(with e: NSEvent) {
        super.scrollWheel(with: e)
        if let w = window { owner?.hover(convert(w.mouseLocationOutsideOfEventStream, from: nil)) }
    }
    override func draggingExited(_ sender: NSDraggingInfo?) { super.draggingExited(sender); owner?.dragEnded() }
    override func draggingEnded(_ sender: NSDraggingInfo) { owner?.dragEnded() }   // (no super: NSTableView has no such method, calling it raised)
    override func drawFocusRingMask() {}
    override var acceptsFirstResponder: Bool { true }
}

/// Plain row view: the cell draws everything.
final class SidebarRowView: NSTableRowView {
    override func drawSelection(in dirtyRect: NSRect) {}
    override func drawBackground(in dirtyRect: NSRect) {}
    override var isEmphasized: Bool { get { false } set {} }
}

/// One row: PerformSourceRow / PerformPlaylistRow / folder / note / separator / rekordbox header, drawn with layers
/// and two labels.
@MainActor
final class SidebarCell: NSTableCellView {
    enum Kind: Equatable { case source, folder(open: Bool), note, separator, rbHeader(open: Bool) }
    struct Face: Equatable {
        var kind = Kind.source
        var icon = ""
        var iconColor: NSColor?
        var name = ""
        var count: Int?
        var selected = false
        var hover = false
        var target = false
        var accent = false
        var flash = false
        var mirror = false
        var deletable = false
        var depth = 0
        var help = ""
    }
    var face = Face() { didSet { if face != oldValue { restyle() } } }
    var onDelete: () -> Void = {}

    private let bg = CALayer(), bar = CALayer(), sep = CALayer()
    private let chevron = NSImageView(), icon = NSImageView(), mark = NSImageView(), xmark = NSImageView()
    let name = SmoothTextField(labelWithString: "")
    private let count = RailLabel()

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layerContentsRedrawPolicy = .never
        for l in [bg, bar, sep] { l.actions = ["position": NSNull(), "bounds": NSNull(), "backgroundColor": NSNull(), "hidden": NSNull()]; layer?.addSublayer(l) }
        bar.backgroundColor = NSTokens.sign.cgColor
        sep.backgroundColor = NSTokens.lineSoft.cgColor
        for v in [chevron, icon, mark, xmark] { v.imageScaling = .scaleNone; addSubview(v) }
        mark.image = RailKey.symbol("r.square", 9, .medium)
        mark.contentTintColor = NSTokens.tube.withAlphaComponent(0.8)
        mark.toolTip = Strings.mirrorTip
        xmark.image = RailKey.symbol("xmark", 8.5, .bold)
        xmark.contentTintColor = NSTokens.muted
        xmark.toolTip = PerfS.deletePlaylistHelp
        name.lineBreakMode = .byTruncatingTail
        name.maximumNumberOfLines = 1
        name.cell?.truncatesLastVisibleLine = true
        name.drawsBackground = false
        name.isBordered = false
        name.focusRingType = .none
        addSubview(name); addSubview(count)
        textField = name
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }

    private var indent: CGFloat { Tokens.s3 + CGFloat(face.depth) * 12 }

    private func restyle() {
        let f = face
        toolTip = f.help.isEmpty ? nil : f.help
        let lit = f.target
        CATransaction.begin(); CATransaction.setDisableActions(true)
        let isRow = f.kind == .source
        bg.backgroundColor = (!isRow ? NSColor.clear
                              : lit ? NSTokens.sign.withAlphaComponent(0.28)
                              : f.flash ? NSColor(Tokens.green.opacity(0.2))
                              : f.selected ? NSTokens.selection
                              : f.hover ? NSTokens.hover : .clear).cgColor
        bar.isHidden = !(isRow && (f.selected || lit))
        sep.isHidden = f.kind != .separator
        CATransaction.commit()
        switch f.kind {
        case .source:
            let iconC: NSColor = f.accent || lit ? NSTokens.sign : f.selected ? NSTokens.hi : f.iconColor ?? NSTokens.muted
            icon.image = RailKey.symbol(f.icon, 10.5, .regular); icon.contentTintColor = iconC; icon.isHidden = false
            let nameC: NSColor = lit || f.selected ? NSTokens.hi : f.accent ? NSTokens.tube : NSTokens.text
            name.font = RailText.body(12.5, f.selected ? .semibold : .regular)
            name.textColor = nameC
            chevron.isHidden = true
        case .folder(let open):
            chevron.image = RailKey.symbol(open ? "chevron.down" : "chevron.right", 8, .bold); chevron.contentTintColor = NSTokens.faint
            chevron.isHidden = false
            icon.image = RailKey.symbol(f.icon, 10.5, .regular); icon.contentTintColor = NSTokens.muted; icon.isHidden = false
            name.font = RailText.body(12); name.textColor = NSTokens.muted
        case .note:
            chevron.isHidden = true; icon.isHidden = true
            name.font = RailText.body(11); name.textColor = NSTokens.faint
        case .rbHeader(let open):
            chevron.image = RailKey.symbol(open ? "chevron.down" : "chevron.right", 8, .bold); chevron.contentTintColor = NSTokens.muted
            chevron.isHidden = false; icon.isHidden = true
        case .separator:
            chevron.isHidden = true; icon.isHidden = true
        }
        if case .rbHeader = f.kind {
            name.attributedStringValue = RailText.attr(f.name, RailText.label(9), NSTokens.muted, tracking: 1.2, upper: true)
        } else if !name.isEditable, name.stringValue != f.name || name.attributedStringValue.length == 0 {
            name.stringValue = f.name
        }
        name.isHidden = f.kind == .separator
        mark.isHidden = !f.mirror
        let showX = f.kind == .source && f.deletable && f.hover && !name.isEditable
        xmark.isHidden = !showX
        if let c = f.count, !showX {
            count.set(RailText.attr("\(c)", LiveFont.mono(10), NSTokens.faint)); count.isHidden = false
        } else { count.isHidden = true }
        setAccessibilityLabel(f.count.map { "\(f.name), \($0)" } ?? f.name)
        needsLayout = true
    }

    override func layout() {
        super.layout()
        let b = bounds, f = face
        CATransaction.begin(); CATransaction.setDisableActions(true)
        bg.frame = b
        bar.frame = CGRect(x: 0, y: 0, width: 2, height: b.height)
        sep.frame = CGRect(x: 0, y: (b.height / 2).rounded(.down), width: b.width, height: 1 / (window?.backingScaleFactor ?? 2))
        CATransaction.commit()
        let midY = b.height / 2
        func place(_ v: NSImageView, x: CGFloat, w: CGFloat) {
            let s = v.image?.size ?? .zero
            v.frame = CGRect(x: x + ((w - s.width) / 2).rounded(), y: (midY - s.height / 2).rounded(), width: s.width, height: s.height)
        }
        let trailing = b.width - Tokens.s2
        var right = trailing
        if !count.isHidden, let c = f.count {
            let w = RailText.width("\(c)", LiveFont.mono(10))
            count.frame = CGRect(x: right - w - 2, y: (midY - 7).rounded(), width: w + 4, height: 14)
            right -= w + 4
        }
        if !xmark.isHidden { place(xmark, x: right - 16, w: 16); right -= 16 + 4 }
        var x: CGFloat
        let nameFont = name.font ?? RailText.body(12.5)
        let nh = ceil(nameFont.ascender - nameFont.descender + nameFont.leading)
        switch f.kind {
        case .source:
            x = indent
            place(icon, x: x, w: 14); x += 14 + 7
        case .folder:
            x = indent
            place(chevron, x: x, w: 10); x += 10 + 6
            let s = icon.image?.size ?? .zero
            icon.frame = CGRect(x: x, y: (midY - s.height / 2).rounded(), width: s.width, height: s.height); x += s.width + 6
        case .note:
            x = indent + 12 + 16
        case .rbHeader:
            x = Tokens.s3
            place(chevron, x: x, w: (chevron.image?.size.width ?? 8)); x += (chevron.image?.size.width ?? 8) + 6
        case .separator:
            return
        }
        let nameW = min(ceil(name.attributedStringValue.size().width) + 4, max(right - 4 - x, 0) - (f.mirror ? 15 : 0))
        name.frame = CGRect(x: x - 2, y: (midY - nh / 2).rounded(), width: name.isEditable ? max(right - x - 4, 40) : nameW, height: nh)
        if f.mirror { place(mark, x: x - 2 + nameW + 6, w: 10) }
    }

    func deleteHit(_ p: NSPoint, in table: NSTableView) -> Bool {
        guard !xmark.isHidden else { return false }
        let r = convert(xmark.frame.insetBy(dx: -4, dy: -4), to: table)
        return r.contains(p)
    }

    func beginEditing() {
        name.isEditable = true
        name.isSelectable = true
        name.textColor = NSTokens.hi
        name.font = RailText.body(12.5)
        name.stringValue = face.name
        needsLayout = true
        layoutSubtreeIfNeeded()
        window?.makeFirstResponder(name)
        name.currentEditor()?.selectAll(nil)
    }
    func cancelEditing() {
        name.isEditable = false
        name.isSelectable = false
        name.stringValue = face.name
        restyle()
    }
}

/// Folder / rekordbox open state (FastPrefs; read from the old standard keys once).
@MainActor enum SidebarPrefs {
    static var closed: Set<Int> {
        let raw = (FastPrefs.store.string(forKey: "perform.closedFolders")) ?? UserDefaults.standard.string(forKey: "perform.closedFolders") ?? ""
        return Set(raw.split(separator: ",").compactMap { Int($0) })
    }
    static func toggle(_ f: Int) {
        var c = closed
        if c.contains(f) { c.remove(f) } else { c.insert(f) }
        FastPrefs.store.set(c.sorted().map(String.init).joined(separator: ","), forKey: "perform.closedFolders")
    }
    static var rbOpen: Bool {
        get { (FastPrefs.store.object(forKey: "perform.rbOpen") as? Bool) ?? UserDefaults.standard.bool(forKey: "perform.rbOpen") }
        set { FastPrefs.store.set(newValue, forKey: "perform.rbOpen") }
    }
}

/// IconButton's look in AppKit (the header's +).
@MainActor
final class SidebarIconButton: RailBox {
    var action: () -> Void = {}
    private let img = NSImageView()
    private var hover = false { didSet { img.contentTintColor = hover ? NSTokens.hi : NSTokens.muted; layer?.backgroundColor = (hover ? NSTokens.hover : .clear).cgColor } }
    init(symbol: String) {
        super.init(frame: .zero)
        img.image = RailKey.symbol(symbol, 11, .regular)
        img.contentTintColor = NSTokens.muted
        img.imageScaling = .scaleNone
        addSubview(img)
        layer?.cornerRadius = Tokens.radius
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
    }
    required init?(coder: NSCoder) { fatalError() }
    override func layout() {
        super.layout()
        let s = img.image?.size ?? .zero
        img.frame = CGRect(x: ((bounds.width - s.width) / 2).rounded(), y: ((bounds.height - s.height) / 2).rounded(), width: s.width, height: s.height)
    }
    private var area: NSTrackingArea?
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let a = area { removeTrackingArea(a) }
        let a = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect], owner: self)
        addTrackingArea(a); area = a
    }
    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) {}
    override func mouseUp(with e: NSEvent) { if bounds.contains(convert(e.locationInWindow, from: nil)) { action() } }
    override func accessibilityPerformPress() -> Bool { action(); return true }
}

/// SwiftUI host (until PerformScreen's lower half is AppKit).
struct PerformSidebarHost: NSViewRepresentable {
    let state: PerformBrowserState
    let model: PerformModel
    @Environment(LibraryStore.self) private var library
    @Environment(PlaylistStore.self) private var playlists
    @Environment(AppModel.self) private var app
    func makeNSView(context: Context) -> PerformSidebarView {
        let v = PerformSidebarView(state: state, model: model)
        v.uiAnchor("perf.sidebar")
        return v
    }
    func updateNSView(_ v: PerformSidebarView, context: Context) {
        v.library = library
        v.playlists = playlists
        v.toasts = app.toasts
        v.undo = app.undoManager
    }
}
