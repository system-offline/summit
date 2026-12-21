import AppKit
import SummitKit
import SummitUI
import SwiftUI

enum PerformBrowserColumn: String, CaseIterable {
    case index, load, title, artist, bpm, key, shift, genre, tags, time   // [tagui] tags: chips

    @MainActor var title: String {
        switch self {
        case .index: return "#"
        case .title: return PerfS.colTitle
        case .artist: return PerfS.colArtist
        case .bpm: return "BPM"
        case .key: return PerfS.colKey
        case .genre: return PerfS.colGenre
        case .time: return PerfS.colTime
        case .load: return PerfS.colLoad
        case .shift: return PerfShiftS.column   // [shift-match]
        case .tags: return L("tt.tags", en: "Tags")
        }
    }
    var width: (CGFloat, CGFloat, CGFloat) {
        switch self {
        case .index: return (46, 46, 60)   // [lightfit] fits "999" (cell insets 8 + 8, text 2 + 2): rows ≥ 10 showed "…"
        case .title: return (220, 110, 2000)
        case .artist: return (150, 70, 1000)
        case .bpm: return (50, 42, 70)
        case .key: return (42, 36, 60)
        case .genre: return (96, 62, 400)   // [fixperf] min fits the GENRE header
        case .time: return (54, 50, 70)
        case .load: return (58, 58, 58)
        case .shift: return (178, 92, 240)   // [shift-match]
        case .tags: return (150, 60, 500)
        }
    }
    var numeric: Bool { [.index, .bpm, .time].contains(self) }
}

struct PerformBrowserSort: Equatable, Codable {
    /// nil = playlist order (#).
    var column: String?
    var ascending = true
}

/// What the browser highlights: BPM within 6 %, PerformCamelot neighbours of the deck you're hearing.
struct PerformMatchRef: Equatable {
    var bpm: Double?
    var key: String?
}

/// The Perform browser list: an NSTableView (cell reuse, smooth at 4,000+ rows) with match highlighting, deck
/// badges, A/B load buttons, multi-select drag (to decks, playlists, Liked, New playlist), drag-reorder inside an
/// editable playlist, drops from elsewhere, Delete = remove from the playlist (undo).
struct PerformBrowserTable: NSViewRepresentable {
    var rows: [Track]
    var showIndex: Bool
    var reorderable: Bool
    var acceptsDrops: Bool
    @Binding var selection: Set<String>
    @Binding var sort: PerformBrowserSort
    var match: PerformMatchRef?
    var onDeck: [String?]
    var genres: [String: String]
    var onActivate: (Track) -> Void
    var onLoad: (Track, Int) -> Void
    var onReorder: (IndexSet, Int) -> Void
    var onDropIDs: ([String], Int) -> Void
    var onDelete: (Set<String>) -> Void
    var menu: ([String]) -> [TrackMenuItem]
    /// [xdjaz] 2 or 4: how many load buttons each row shows.
    var decks = 2
    /// [shift-match] Shift matches (lilac rows, tooltips) and whether the Shift column shows.
    var shift = PerformShiftTable()
    var shiftColumn = false
    /// [library] Pair marks changed (redraw the visible rows).
    var pairsRev = 0
    /// [tagui] The Tags column (hidden in narrow panes and while Shift match shows).
    var showTags = true

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeNSView(context: Context) -> NSScrollView { Self.makeScroll(context.coordinator, self) }

    /// [aklower] The scroll view + table for a coordinator (the AppKit browser pane builds it without SwiftUI).
    @MainActor static func makeScroll(_ c: Coordinator, _ p: PerformBrowserTable) -> NSScrollView {
        let table = PerformBrowserNSTable()
        table.coordinator = c
        table.style = .plain
        table.headerView = PerformHeaderView()
        table.rowHeight = 28
        table.intercellSpacing = NSSize(width: 0, height: 0)
        table.gridStyleMask = []
        table.backgroundColor = NSTokens.bg
        table.allowsMultipleSelection = true
        table.allowsEmptySelection = true
        table.allowsColumnReordering = false
        table.allowsColumnResizing = true
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.focusRingType = .none
        table.allowsTypeSelect = true
        table.target = c
        table.doubleAction = #selector(Coordinator.doubleClicked(_:))
        table.dataSource = c
        table.delegate = c
        table.setDraggingSourceOperationMask([.copy, .move], forLocal: true)
        table.setDraggingSourceOperationMask(.copy, forLocal: false)
        table.registerForDraggedTypes([TrackDrag.pasteboardType])
        table.draggingDestinationFeedbackStyle = .gap
        table.appearance = NSAppearance(named: .darkAqua)
        table.menu = SummitMenu.lazy { [weak c] in c?.menuItems() ?? [] }   // [aklower] built at open, no auto-enabling walk
        for col in PerformBrowserColumn.allCases {
            let tc = NSTableColumn(identifier: .init(col.rawValue))
            tc.title = col.title
            tc.headerCell = PerformHeaderCell(textCell: col.title)
            tc.headerCell.alignment = col.numeric ? .right : .left
            (tc.width, tc.minWidth, tc.maxWidth) = col.width
            tc.resizingMask = [.title, .artist, .genre, .tags].contains(col) ? [.userResizingMask, .autoresizingMask] : [.userResizingMask]
            if col != .load { tc.sortDescriptorPrototype = NSSortDescriptor(key: col.rawValue, ascending: true) }
            table.addTableColumn(tc)
        }
        table.autosaveName = "Perform.Browser2"
        table.autosaveTableColumns = true
        let scroll = PerformFitScrollView()
        scroll.documentView = table
        scroll.hasVerticalScroller = true
        scroll.hasHorizontalScroller = true   // [fixperf] columns wider than a very narrow pane scroll, not vanish
        scroll.autohidesScrollers = true
        scroll.scrollerStyle = .overlay
        scroll.drawsBackground = true
        scroll.backgroundColor = NSTokens.bg
        scroll.contentView.backgroundColor = NSTokens.bg
        scroll.appearance = NSAppearance(named: .darkAqua)
        c.table = table
        c.update(p, force: true)
        if ProcessInfo.processInfo.environment["SUMMIT_PERFORM_AUTOSCROLL"] != nil { c.startAutoScroll(scroll) }
        return scroll
    }

    func updateNSView(_ v: NSScrollView, context: Context) { context.coordinator.update(self, force: false) }

    @MainActor
    final class Coordinator: NSObject, NSTableViewDataSource, NSTableViewDelegate, NSMenuDelegate, TrackRowsProviding {
        func trackID(at row: Int) -> String? { rows.indices.contains(row) ? rows[row].id : nil }
        var p: PerformBrowserTable
        weak var table: NSTableView?
        var rows: [Track] = [] { didSet { rowOfCache = nil } }
        /// [perf100k] Rows of each id (a playlist may hold a track twice), built when a selection needs it (not a
        /// scan of every row per update).
        private var rowOfCache: [String: [Int]]?
        var rowsOf: [String: [Int]] {
            if let m = rowOfCache { return m }
            var m = [String: [Int]](minimumCapacity: rows.count)
            for (k, t) in rows.enumerated() { m[t.id, default: []].append(k) }
            rowOfCache = m
            return m
        }
        private var lastMatch: PerformMatchRef?
        private var lastDeck: [String?] = [nil, nil]
        private var loadDecks = 2
        private var applying = false
        /// [shift-match] Until the first update, sort changes come from the column autosave restoring the last
        /// sort; they must not overwrite the current source's (or Shift match's) own sort.
        private var ready = false
        private var autoTimer: Timer?
        /// [fixperf] A narrow list (the Lighting panel, 4 decks' wider LOAD column) folds Artist into the Title
        /// column ("Title · Artist") so BPM, KEY, GENRE and TIME stay fully visible.
        private(set) var artistMerged = false
        static let mergedTitleMin: CGFloat = 90

        /// Called by the scroll view on every width change: fold Artist into Title when the columns' minimums don't
        /// fit, unfold when they fit again (with room to spare, so it doesn't flip at the edge).
        func fitColumns(width: CGFloat) {
            guard let table else { return }
            let visible = table.tableColumns.filter { !$0.isHidden && $0.identifier.rawValue != "artist" }
            // What the columns can shrink to: Title to its folded minimum, Genre to its minimum, the rest (fixed
            // widths: BPM, KEY, TIME, LOAD) stay as wide as they are.
            let mins = visible.reduce(0) { sum, c in
                if c.identifier.rawValue == "title" { return sum + Self.mergedTitleMin }
                return sum + (c.resizingMask.contains(.autoresizingMask) ? c.minWidth : c.width)
            }
            let need = mins + (PerformBrowserColumn.title.width.1 - Self.mergedTitleMin) + PerformBrowserColumn.artist.width.1
            let merge = artistMerged ? width < need + 32 : width < need + 8   // margin: never flush at the edge
            guard merge != artistMerged else { return }
            artistMerged = merge
            table.tableColumn(withIdentifier: .init("artist"))?.isHidden = merge
            if !p.shiftColumn { table.tableColumn(withIdentifier: .init("title"))?.minWidth = merge ? Self.mergedTitleMin : PerformBrowserColumn.title.width.1 }
            table.reloadData()
        }

        init(_ p: PerformBrowserTable) {
            self.p = p
            super.init()
            NotificationCenter.default.addObserver(forName: TrackBadges.changed, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.table?.reloadData() }   // Lighting: show badges changed
            }
            NotificationCenter.default.addObserver(forName: TrackTagChips.changed, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.reloadTags() }   // [tagui]
            }
        }

        /// [tagui] Tags changed: redraw the visible rows' Tags cells.
        func reloadTags() {
            guard let table, let col = table.tableColumns.firstIndex(where: { $0.identifier.rawValue == PerformBrowserColumn.tags.rawValue }) else { return }
            let vis = table.rows(in: table.visibleRect)
            guard vis.length > 0 else { return }
            table.reloadData(forRowIndexes: IndexSet(integersIn: vis.location..<min(vis.location + vis.length, rows.count)), columnIndexes: [col])
        }

        func update(_ np: PerformBrowserTable, force: Bool) {
            let old = p
            p = np
            guard let table else { return }
            table.tableColumn(withIdentifier: .init("index"))?.isHidden = !np.showIndex
            table.tableColumn(withIdentifier: .init("shift"))?.isHidden = !np.shiftColumn   // [shift-match]
            table.tableColumn(withIdentifier: .init("genre"))?.isHidden = np.shiftColumn   // room for Shift
            table.tableColumn(withIdentifier: .init("time"))?.isHidden = np.shiftColumn
            (table.enclosingScrollView as? PerformFitScrollView)?.tagsWanted = np.showTags && !np.shiftColumn   // [tagui]
            table.tableColumn(withIdentifier: .init("artist"))?.isHidden = artistMerged   // [fixperf] only when it's in Title
            if np.shiftColumn { DispatchQueue.main.async { [weak self] in self?.fitShiftColumn() } }
            else {
                for col in [PerformBrowserColumn.title, .artist] {
                    let m = col == .title && artistMerged ? Self.mergedTitleMin : col.width.1   // [fixperf]
                    if let c = table.tableColumn(withIdentifier: .init(col.rawValue)), c.minWidth != m {
                        c.minWidth = m
                        c.width = max(c.width, c.minWidth)
                    }
                }
            }
            let rowsChanged = force || np.rows != rows
            if rowsChanged {
                rows = np.rows
                table.reloadData()
            } else if np.match != lastMatch || np.onDeck != lastDeck || old.genres.count != np.genres.count || old.shift != np.shift
                        || old.pairsRev != np.pairsRev {
                table.reloadData(forRowIndexes: IndexSet(integersIn: table.rows(in: table.visibleRect).lowerBound..<min(table.rows(in: table.visibleRect).upperBound + 1, rows.count)),
                                 columnIndexes: IndexSet(integersIn: 0..<table.numberOfColumns))
                if np.match != lastMatch || old.shift != np.shift {
                    table.enumerateAvailableRowViews { rv, row in
                        if let rv = rv as? PerformBrowserRowView, row < rows.count { configure(rv, row) }   // [shift-match]
                        rv.needsDisplay = true
                    }
                }
            }
            lastMatch = np.match
            lastDeck = np.onDeck
            if np.decks != loadDecks || force {   // [xdjaz] A B ↔ A B C D
                loadDecks = np.decks
                if let tc = table.tableColumn(withIdentifier: .init(PerformBrowserColumn.load.rawValue)) {
                    let w = PerformLoadButtonsCell.width(np.decks)
                    // [aklower] Widen the max first (a min above the max was clamped to it: the column stayed at its
                    // 2-deck width and the D button overlapped Title), then the min, then the width.
                    if w > tc.maxWidth { tc.maxWidth = w; tc.minWidth = w } else { tc.minWidth = w; tc.maxWidth = w }
                    tc.width = w
                    // Only the LOAD cells change: re-made for the visible rows, no full reload.
                    // Every row view the table holds (visible or not: a hidden screen keeps them for its return).
                    if !rowsChanged, let col = table.tableColumns.firstIndex(of: tc) {
                        var held = IndexSet()
                        table.enumerateAvailableRowViews { _, row in if row >= 0, row < rows.count { held.insert(row) } }
                        if !held.isEmpty { table.reloadData(forRowIndexes: held, columnIndexes: IndexSet(integer: col)) }
                    }
                    (table.enclosingScrollView as? PerformFitScrollView)?.needsLayout = true   // re-fit the other columns
                }
            }
            // Sort indicator.
            let want: [NSSortDescriptor] = np.sort.column.map { [NSSortDescriptor(key: $0, ascending: np.sort.ascending)] } ?? []
            if table.sortDescriptors != want { applying = true; table.sortDescriptors = want; applying = false }
            // Selection.
            let sel = np.selection.isEmpty ? IndexSet() : IndexSet(np.selection.flatMap { rowsOf[$0] ?? [] })
            if sel != table.selectedRowIndexes { applying = true; table.selectRowIndexes(sel, byExtendingSelection: false); applying = false }
            ready = true
        }

        /// [shift-match] Keep the Shift column on screen in a narrow pane (the Lighting browser): take the width it
        /// needs from Title, then Artist, down to their minimums.
        private func fitShiftColumn() {
            guard let table, let clip = table.enclosingScrollView?.contentView.bounds.width, clip > 0 else { return }
            var e = table.tableColumns.filter { !$0.isHidden }.reduce(0) { $0 + $1.width } - clip
            // Room to spare (the widths are shared with the narrow Lighting browser): Shift grows back first,
            // taking from Title above its own minimum.
            if let sc = table.tableColumn(withIdentifier: .init("shift")), let tc = table.tableColumn(withIdentifier: .init("title")),
               sc.width < PerformBrowserColumn.shift.width.0 {
                let want = PerformBrowserColumn.shift.width.0 - sc.width
                let give = min(want, max(0, -e) + max(0, tc.width - PerformBrowserColumn.title.width.0))
                if give > 1 {
                    let fromTitle = max(0, give - max(0, -e))
                    tc.width -= fromTitle
                    sc.width += give
                    e += give - fromTitle
                }
            }
            guard e > 1 else { return }
            // Narrower minimums while Shift match shows (restored when it's off).
            let mins: [String: CGFloat] = ["title": 80, "artist": 50, "shift": PerformBrowserColumn.shift.width.1]
            for id in ["title", "artist", "shift"] where e > 0 {
                guard let c = table.tableColumn(withIdentifier: .init(id)) else { continue }
                c.minWidth = mins[id] ?? c.minWidth
                let take = min(e, c.width - c.minWidth)
                if take > 0 { c.width -= take; e -= take }
            }
        }

        func numberOfRows(in tableView: NSTableView) -> Int { rows.count }

        func bpmOK(_ t: Track) -> Bool { p.match.map { performBPMMatches(t.bpm.map(Double.init), $0.bpm) } ?? false }
        func keyOK(_ t: Track) -> Bool { p.match.map { PerformCamelot.compatible(t.key, $0.key) } ?? false }
        /// [shift-match]
        func shiftHit(_ t: Track) -> PerformShiftHit? { p.shift.hits[t.id] }
        func shiftTip(_ t: Track) -> String? { shiftHit(t).flatMap { h in p.shift.ref.map { PerfShiftS.tooltip(h, $0) } } }

        func tableView(_ tv: NSTableView, viewFor tc: NSTableColumn?, row: Int) -> NSView? {
            guard let tc, row < rows.count, let col = PerformBrowserColumn(rawValue: tc.identifier.rawValue) else { return nil }
            let t = rows[row]
            if col == .shift {   // [shift-match]
                let id = NSUserInterfaceItemIdentifier("shift")
                let v = (tv.makeView(withIdentifier: id, owner: nil) as? PerformShiftCell) ?? PerformShiftCell()
                v.identifier = id
                v.set(shiftHit(t), tip: shiftTip(t))
                return v
            }
            if col == .tags {   // [tagui]
                let id = NSUserInterfaceItemIdentifier("tags")
                let v = (tv.makeView(withIdentifier: id, owner: nil) as? TagChipsCell) ?? TagChipsCell(identifier: id)
                v.set(t.id)
                return v
            }
            if col == .load {
                let id = NSUserInterfaceItemIdentifier("load")
                let v = (tv.makeView(withIdentifier: id, owner: nil) as? PerformLoadButtonsCell) ?? PerformLoadButtonsCell()
                v.identifier = id
                v.configure(decks: p.decks) { [weak self] d in self?.p.onLoad(t, d) }
                return v
            }
            let id = NSUserInterfaceItemIdentifier("text")
            let cell = (tv.makeView(withIdentifier: id, owner: nil) as? PerformBrowserTextCell) ?? PerformBrowserTextCell()
            cell.identifier = id
            var color = NSTokens.text
            var text = ""
            var badge: (String, NSColor)?
            switch col {
            case .index: text = "\(row + 1)"; color = NSTokens.faint
            case .title:
                text = artistMerged && !t.artist.isEmpty ? "\(t.title)  ·  \(t.artist)" : t.title
                if let d = p.onDeck.firstIndex(of: t.id) { badge = (performDeckLetter(d), NSColor(performDeckColor(d))) }
            case .artist: text = t.artist; color = NSTokens.muted
            case .bpm: text = t.bpm.map(String.init) ?? "—"; color = bpmOK(t) ? NSColor(Tokens.green) : NSTokens.muted
            case .key: text = t.key ?? "—"; color = keyOK(t) ? NSColor(Tokens.green) : shiftHit(t) != nil ? PerformShiftColor.ns : NSTokens.muted
            case .genre: text = p.genres[t.id] ?? ""; color = NSTokens.faint
            case .time: text = t.durationText; color = NSTokens.faint
            case .load, .shift, .tags: break
            }
            cell.set(text, color: color, right: col.numeric, badge: badge, bold: col == .title)
            cell.toolTip = col == .key ? shiftTip(t) : col == .title ? text : nil   // [shift-match]; a cut-off title shows in full on hover
            if col == .title, TrackBadges.hasLights(t.id) { cell.appendLights() }   // Lighting: has a light show
            if col == .title, let b = TrackBadges.stems(t.id) { cell.appendStems(b) }   // Stems: cached / preparing
            if col == .title, let b = TrackBadges.pair(t.id) { cell.appendPair(b) }   // [library] pairs with a loaded track
            return cell
        }

        func tableView(_ tv: NSTableView, rowViewForRow row: Int) -> NSTableRowView? {
            let v = (tv.makeView(withIdentifier: .init("row"), owner: nil) as? PerformBrowserRowView) ?? PerformBrowserRowView()
            v.identifier = .init("row")
            configure(v, row)
            return v
        }

        private func configure(_ v: PerformBrowserRowView, _ row: Int) {
            v.match = row < rows.count && bpmOK(rows[row]) && keyOK(rows[row])
            // [shift-match] Lilac when it fits once shifted (and isn't already a plain match); the tooltip says why.
            v.shift = !v.match && row < rows.count && shiftHit(rows[row]) != nil
            v.toolTip = row < rows.count ? shiftTip(rows[row]) : nil
        }

        func tableView(_ tv: NSTableView, typeSelectStringFor tc: NSTableColumn?, row: Int) -> String? {
            tc?.identifier.rawValue == "title" ? rows[row].title : nil
        }

        func tableViewSelectionDidChange(_ n: Notification) {
            guard !applying, let table else { return }
            let ids = Set(table.selectedRowIndexes.compactMap { $0 < rows.count ? rows[$0].id : nil })
            if ids != p.selection { p.selection = ids }
            TrackSelectionHub.note(table.selectedRowIndexes.compactMap { $0 < rows.count ? rows[$0].id : nil })   // [tagui] ⌘T
        }

        func tableView(_ tv: NSTableView, sortDescriptorsDidChange old: [NSSortDescriptor]) {
            guard !applying, ready else { return }
            let s = tv.sortDescriptors.first
            let new = PerformBrowserSort(column: s?.key == "index" ? nil : s?.key, ascending: s?.ascending ?? true)
            if new != p.sort { p.sort = new }
        }

        @objc func doubleClicked(_ sender: Any?) {
            guard let table, table.clickedRow >= 0, table.clickedRow < rows.count else { return }
            p.onActivate(rows[table.clickedRow])
        }

        func activateSelection() {
            guard let table, let r = table.selectedRowIndexes.first, r < rows.count else { return }
            p.onActivate(rows[r])
        }

        func deleteSelection() {
            guard !p.selection.isEmpty else { return }
            p.onDelete(p.selection)
        }

        // MARK: drag source

        func tableView(_ tv: NSTableView, pasteboardWriterForRow row: Int) -> NSPasteboardWriting? {
            let sel = tv.selectedRowIndexes.contains(row) ? tv.selectedRowIndexes : IndexSet(integer: row)
            // One item carries every id (in list order) so drops see the whole selection once.
            guard row == (sel.first ?? row) || !tv.selectedRowIndexes.contains(row) else { return nil }
            let ts = sel.compactMap { $0 < rows.count ? rows[$0] : nil }
            return TrackDrag.pasteboardItem(ids: ts.map(\.id), titles: ts.map { "\($0.artist) - \($0.title)" }.joined(separator: "\n"))
        }

        func tableView(_ tv: NSTableView, draggingSession session: NSDraggingSession, willBeginAt p: NSPoint, forRowIndexes rows: IndexSet) {
            let rows = rows.first.map { tv.selectedRowIndexes.contains($0) } == true ? tv.selectedRowIndexes : rows
            dragRows = rows
            let n = rows.count
            let first = rows.first.flatMap { $0 < self.rows.count ? self.rows[$0] : nil }
            let label = n == 1 ? (first?.title ?? "") : PerfS.dragGhost(n, first?.title ?? "")
            let img = PerformDragGhost.image(label)
            session.enumerateDraggingItems(options: [], for: tv, classes: [NSPasteboardItem.self], searchOptions: [:]) { item, k, _ in
                if k == 0 {
                    item.setDraggingFrame(NSRect(origin: NSPoint(x: p.x - 10, y: p.y - img.size.height + 8), size: img.size), contents: img)
                } else {
                    item.imageComponentsProvider = nil
                }
            }
            session.draggingFormation = .none
        }

        func tableView(_ tv: NSTableView, draggingSession session: NSDraggingSession, endedAt p: NSPoint, operation: NSDragOperation) {
            dragRows = nil
        }

        var dragRows: IndexSet?

        // MARK: drops

        func tableView(_ tv: NSTableView, validateDrop info: NSDraggingInfo, proposedRow row: Int,
                       proposedDropOperation op: NSTableView.DropOperation) -> NSDragOperation {
            if op == .on, TrackTable.pairDropAllowed(info), row < rows.count { return .copy }   // [library] ⌥-drop = pair
            guard p.acceptsDrops, !TrackDrag.ids(from: info.draggingPasteboard).isEmpty else { return [] }
            let fromSelf = (info.draggingSource as? NSTableView) === tv
            if fromSelf && !p.reorderable { return [] }
            if op == .on { tv.setDropRow(row, dropOperation: .above) }
            return fromSelf ? .move : .copy
        }

        func tableView(_ tv: NSTableView, acceptDrop info: NSDraggingInfo, row: Int, dropOperation: NSTableView.DropOperation) -> Bool {
            let ids = TrackDrag.ids(from: info.draggingPasteboard)
            guard !ids.isEmpty else { return false }
            if dropOperation == .on, TrackTable.pairDropAllowed(info), row < rows.count, ids[0] != rows[row].id {   // [library]
                TrackTable.onPairDrop?(ids[0], rows[row].id)
                return true
            }
            if (info.draggingSource as? NSTableView) === tv, let from = dragRows {
                p.onReorder(from, row)
            } else {
                p.onDropIDs(ids, row)
            }
            return true
        }

        // MARK: menu

        /// The context menu's items for the clicked row (or the selection when it holds the clicked row / no row).
        func menuItems() -> [TrackMenuItem] {
            guard let table else { return [] }
            let clicked = (table as? PerformBrowserNSTable).map { t in defer { t.menuRow = -1 }; return t.menuRow } ?? table.clickedRow
            var ids: [String] = []
            if clicked >= 0 && clicked < rows.count {
                if table.selectedRowIndexes.contains(clicked) {
                    ids = table.selectedRowIndexes.compactMap { $0 < rows.count ? rows[$0].id : nil }
                } else {
                    ids = [rows[clicked].id]
                }
            } else if clicked < 0 {   // [tagui] menu without a clicked row (keyboard / ⌃-click on the selection): the selection
                ids = table.selectedRowIndexes.compactMap { $0 < rows.count ? rows[$0].id : nil }
            }
            // The table's selection can lag the state's for a moment (rows landing from the background job re-apply
            // it): the state's selection, in row order, is the same thing.
            if ids.isEmpty, clicked < 0, !p.selection.isEmpty { ids = rows.map(\.id).filter { p.selection.contains($0) } }
            guard !ids.isEmpty else { return [] }
            return p.menu(ids)
        }

        static func nsItem(_ item: TrackMenuItem) -> NSMenuItem { TrackMenuItem.nsMenuItem(item) }   // [menus] lazy submenus, cached symbols

        // MARK: perf harness: continuous scrolling

        func startAutoScroll(_ scroll: NSScrollView) {
            var dir: CGFloat = 1
            autoTimer = Timer.scheduledTimer(withTimeInterval: 1.0 / 120, repeats: true) { [weak scroll] _ in
                MainActor.assumeIsolated {
                    guard let scroll, let doc = scroll.documentView else { return }
                    let clip = scroll.contentView
                    var o = clip.bounds.origin
                    o.y += 9 * dir
                    let maxY = doc.frame.height - clip.bounds.height
                    if o.y >= maxY { o.y = maxY; dir = -1 } else if o.y <= 0 { o.y = 0; dir = 1 }
                    clip.scroll(to: o)
                    scroll.reflectScrolledClipView(clip)
                }
            }
        }
    }
}

final class PerformBrowserNSTable: NSTableView {
    weak var coordinator: PerformBrowserTable.Coordinator?
    /// [aklower] The right-clicked row (-1: none / keyboard). NSTableView's own `menu(for:)` draws the contextual
    /// highlight ring, which re-displays the table (one dropped frame per right-click on a 100k list); skipped.
    var menuRow = -1
    /// Screenshots only: AppKit's own right-click path (to compare the ring).
    nonisolated(unsafe) static var nativeRing = false
    override func menu(for event: NSEvent) -> NSMenu? {
        menuRow = row(at: convert(event.locationInWindow, from: nil))
        if Self.nativeRing { return super.menu(for: event) }
        ContextRing.show(self, row: menuRow, menu: menu)
        return menu
    }

    override func keyDown(with e: NSEvent) {
        switch e.keyCode {
        case 36, 76: MainActor.assumeIsolated { coordinator?.activateSelection() }
        case 51, 117: MainActor.assumeIsolated { coordinator?.deleteSelection() }
        default: super.keyDown(with: e)
        }
    }

    override func cancelOperation(_ sender: Any?) { deselectAll(nil) }

    override func drawBackground(inClipRect clipRect: NSRect) {
        NSTokens.bg.setFill()
        clipRect.fill()
    }
}

final class PerformBrowserRowView: NSTableRowView {
    var match = false { didSet { if match != oldValue { needsDisplay = true } } }
    var shift = false { didSet { if shift != oldValue { needsDisplay = true } } }   // [shift-match]
    override func drawBackground(in dirtyRect: NSRect) {
        (match ? NSColor(Tokens.green.opacity(0.07)) : shift ? NSColor(PerformShiftColor.color.opacity(0.08)) : NSTokens.bg).setFill()
        bounds.fill()
        NSTokens.lineSoft.setFill()
        NSRect(x: 0, y: bounds.maxY - 1, width: bounds.width, height: 1).fill()
    }
    override func drawSelection(in dirtyRect: NSRect) {
        NSTokens.selection.setFill()
        bounds.fill()
        NSTokens.sign.setFill()
        NSRect(x: 0, y: 0, width: 2, height: bounds.height).fill()
    }
    override var isEmphasized: Bool { get { false } set {} }
}

final class PerformBrowserTextCell: NSTableCellView {
    private let label = NSTextField(labelWithString: "")
    private let badgeLabel = NSTextField(labelWithString: "")
    private var hasBadge = false

    override init(frame: NSRect) {
        super.init(frame: frame)
        label.lineBreakMode = .byTruncatingTail
        label.cell?.truncatesLastVisibleLine = true
        badgeLabel.font = .systemFont(ofSize: 9.5, weight: .heavy)
        badgeLabel.alignment = .center
        badgeLabel.wantsLayer = true
        badgeLabel.layer?.cornerRadius = 2
        addSubview(badgeLabel)
        addSubview(label)
        textField = label
    }
    required init?(coder: NSCoder) { fatalError() }

    func set(_ s: String, color: NSColor, right: Bool, badge: (String, NSColor)?, bold: Bool) {
        if label.stringValue != s { label.stringValue = s }
        label.textColor = color
        label.alignment = right ? .right : .left
        label.font = right ? .monospacedDigitSystemFont(ofSize: 12, weight: .regular) : .systemFont(ofSize: 12.5, weight: bold ? .medium : .regular)
        hasBadge = badge != nil
        badgeLabel.isHidden = badge == nil
        if let badge {
            badgeLabel.stringValue = badge.0
            badgeLabel.textColor = NSColor(Tokens.ink)
            badgeLabel.layer?.backgroundColor = badge.1.cgColor
        }
        needsLayout = true
    }

    /// Stems: the "stems cached / preparing" mark after the title.
    func appendStems(_ b: TrackStemsBadge) {
        let a = NSMutableAttributedString(attributedString: label.attributedStringValue)
        a.append(TrackBadges.stemsSuffix(b))
        label.attributedStringValue = a
    }

    /// [library] The pair link after the title.
    func appendPair(_ b: TrackPairBadge) {
        let a = NSMutableAttributedString(attributedString: label.attributedStringValue)
        a.append(TrackBadges.pairSuffix(b))
        label.attributedStringValue = a
    }

    /// Lighting agent: the "has a light show" mark after the title.
    func appendLights() {
        let a = NSMutableAttributedString(attributedString: label.attributedStringValue)
        a.append(TrackBadges.lightsSuffix())
        label.attributedStringValue = a
    }

    override func layout() {
        super.layout()
        let h: CGFloat = 16
        var x: CGFloat = 8
        if hasBadge {
            badgeLabel.frame = NSRect(x: x, y: (bounds.height - 14) / 2, width: 15, height: 14)
            x += 20
        }
        label.frame = NSRect(x: x, y: (bounds.height - h) / 2, width: bounds.width - x - 8, height: h)
    }
}

/// "A" / "B" (and "C" / "D" with 4 decks) load buttons in each row.
final class PerformLoadButtonsCell: NSTableCellView {
    private var buttons: [NSButton] = []
    private var onLoad: ((Int) -> Void)?

    override init(frame: NSRect) {
        super.init(frame: frame)
        for d in 0..<PerformModel.maxDecks {   // [perfui] not a literal 4
            let b = NSButton(title: performDeckLetter(d), target: nil, action: nil)
            b.isBordered = false
            b.font = .systemFont(ofSize: 10, weight: .bold)
            b.contentTintColor = NSColor(performDeckColor(d))
            b.attributedTitle = NSAttributedString(string: performDeckLetter(d), attributes: [
                .foregroundColor: NSColor(performDeckColor(d)), .font: NSFont.systemFont(ofSize: 10, weight: .bold)])
            b.wantsLayer = true
            b.layer?.borderWidth = 1
            b.layer?.borderColor = NSColor(performDeckColor(d)).withAlphaComponent(0.4).cgColor
            b.layer?.cornerRadius = 3
            b.tag = d
            b.target = self
            b.action = #selector(tap(_:))
            MainActor.assumeIsolated { b.toolTip = PerfS.loadOnHelp(d) }
            addSubview(b)
            buttons.append(b)
        }
    }
    required init?(coder: NSCoder) { fatalError() }

    func configure(decks: Int, _ load: @escaping (Int) -> Void) {
        onLoad = load
        for (d, b) in buttons.enumerated() { b.isHidden = d >= decks }
    }

    static func width(_ decks: Int) -> CGFloat { 6 + CGFloat(decks) * 24 + 8 }

    @objc private func tap(_ b: NSButton) { onLoad?(b.tag) }

    override func layout() {
        super.layout()
        for (k, b) in buttons.enumerated() {
            b.frame = NSRect(x: 6 + CGFloat(k) * 24, y: (bounds.height - 18) / 2, width: 20, height: 18)
        }
    }
}

/// A drag image: "N tracks · first title".
enum PerformDragGhost {
    static func image(_ text: String) -> NSImage {
        let font = NSFont.systemFont(ofSize: 12, weight: .semibold)
        let attr: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: NSColor.white]
        let s = (text as NSString).size(withAttributes: attr)
        let w = min(s.width + 24, 360), h: CGFloat = 26
        return NSImage(size: NSSize(width: w, height: h), flipped: false) { r in
            NSTokens.raised.withAlphaComponent(0.95).setFill()
            NSBezierPath(roundedRect: r, xRadius: 3, yRadius: 3).fill()
            NSTokens.sign.setStroke()
            let p = NSBezierPath(roundedRect: r.insetBy(dx: 0.5, dy: 0.5), xRadius: 3, yRadius: 3)
            p.lineWidth = 1
            p.stroke()
            (text as NSString).draw(with: NSRect(x: 12, y: (h - s.height) / 2, width: w - 24, height: s.height),
                                    options: [.truncatesLastVisibleLine, .usesLineFragmentOrigin], attributes: attr)
            return true
        }
    }
}

/// Keeps the columns fitting the visible width (no sideways scrolling).
final class PerformFitScrollView: NSScrollView {
    private var lastWidth: CGFloat = -1
    /// [tagui] Show the Tags column when there's room (it goes first when the pane narrows).
    var tagsWanted = true { didSet { if tagsWanted != oldValue { needsLayout = true } } }
    override func layout() {
        super.layout()
        guard let t = documentView as? NSTableView else { return }
        let w = contentView.bounds.width
        t.tableColumn(withIdentifier: .init(PerformBrowserColumn.tags.rawValue))?.isHidden = !tagsWanted || w < 860   // [tagui] Tags go first
        MainActor.assumeIsolated { (t as? PerformBrowserNSTable)?.coordinator?.fitColumns(width: w) }   // [fixperf]
        let total = t.tableColumns.filter { !$0.isHidden }.reduce(0) { $0 + $1.width }
        if abs(w - lastWidth) > 0.5 || abs(total - w) > 1 {
            lastWidth = w
            t.sizeToFit()
        }
    }
}

// MARK: - header (same look as SummitUI's TrackTable header: uppercase tracked labels, hairlines, no filled bar)

/// SummitUI's `IceHeaderView` / `IceHeaderCell` are internal to that module, so Perform draws the same thing here.
final class PerformHeaderView: NSTableHeaderView {
    override func draw(_ dirtyRect: NSRect) {
        NSTokens.bg.setFill(); bounds.fill()
        super.draw(dirtyRect)
        NSTokens.line.setFill()
        NSRect(x: 0, y: bounds.maxY - 1, width: bounds.width, height: 1).fill()
    }
}

final class PerformHeaderCell: NSTableHeaderCell {
    override init(textCell: String) { super.init(textCell: textCell) }
    required init(coder: NSCoder) { super.init(coder: coder) }

    override func draw(withFrame cellFrame: NSRect, in controlView: NSView) {
        NSTokens.bg.setFill(); cellFrame.fill()
        NSTokens.line.withAlphaComponent(0.5).setFill()
        NSRect(x: cellFrame.maxX - 1, y: cellFrame.minY + 6, width: 1, height: cellFrame.height - 12).fill()
        drawInterior(withFrame: cellFrame, in: controlView)
    }

    override func drawInterior(withFrame cellFrame: NSRect, in controlView: NSView) {
        let p = NSMutableParagraphStyle(); p.alignment = alignment; p.lineBreakMode = .byTruncatingTail
        let attrs: [NSAttributedString.Key: Any] = [.font: Typo.nsLabel(10), .foregroundColor: NSTokens.muted, .kern: 1.2, .paragraphStyle: p]
        let r = cellFrame.insetBy(dx: 8, dy: 0)
        let s = NSAttributedString(string: stringValue.uppercased(), attributes: attrs)
        let h = s.size().height
        s.draw(in: NSRect(x: r.minX, y: r.midY - h / 2, width: r.width, height: h))
    }

    override func drawSortIndicator(withFrame cellFrame: NSRect, in controlView: NSView, ascending: Bool, priority: Int) {
        guard priority == 0 else { return }
        let img = NSImage(systemSymbolName: ascending ? "chevron.up" : "chevron.down", accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: 8, weight: .bold))
        guard let img else { return }
        let tinted = NSImage(size: img.size, flipped: false) { r in
            img.draw(in: r); NSTokens.sign.set(); r.fill(using: .sourceAtop); return true
        }
        let x = alignment == .right ? cellFrame.minX + 4 : cellFrame.maxX - img.size.width - 6
        tinted.draw(in: NSRect(x: x, y: cellFrame.midY - img.size.height / 2, width: img.size.width, height: img.size.height))
    }
}
