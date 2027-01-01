import AppKit
import SummitKit
import SwiftUI
import UniformTypeIdentifiers

// MARK: - Drag & drop of tracks

/// Tracks on the pasteboard: a JSON array of track ids under `TrackDrag.pasteboardType` (+ a plain-text list of titles).
/// Drop targets in SwiftUI: `.onDrop(of: [TrackDrag.utType], …)` and `TrackDrag.ids(from: providers) { ids in … }`.
public enum TrackDrag {
    public static let identifier = "com.willlauer.summit.track-ids"
    public static let pasteboardType = NSPasteboard.PasteboardType(identifier)
    /// Declared in Info.plist (UTExportedTypeDeclarations) by bundle.sh.
    public static let utType = UTType(exportedAs: identifier, conformingTo: .data)

    public static func pasteboardItem(ids: [String], titles: String) -> NSPasteboardItem {
        let item = NSPasteboardItem()
        item.setData((try? JSONEncoder().encode(ids)) ?? Data(), forType: pasteboardType)
        item.setString(titles, forType: .string)
        return item
    }

    public static func ids(from pasteboard: NSPasteboard) -> [String] {
        (pasteboard.pasteboardItems ?? []).flatMap { item -> [String] in
            guard let d = item.data(forType: pasteboardType) else { return [] }
            return (try? JSONDecoder().decode([String].self, from: d)) ?? []
        }
    }

    /// For SwiftUI drops: read ids from item providers and call back on the main actor.
    public static func ids(from providers: [NSItemProvider], _ done: @escaping @MainActor ([String]) -> Void) -> Bool {
        let ps = providers.filter { $0.hasItemConformingToTypeIdentifier(identifier) }
        guard !ps.isEmpty else { return false }
        for p in ps {
            p.loadDataRepresentation(forTypeIdentifier: identifier) { data, _ in
                let ids = data.flatMap { try? JSONDecoder().decode([String].self, from: $0) } ?? []
                Task { @MainActor in done(ids) }
            }
        }
        return true
    }

    /// Make a SwiftUI view a drag source for tracks.
    public static func provider(ids: [String]) -> NSItemProvider {
        let p = NSItemProvider()
        let data = (try? JSONEncoder().encode(ids)) ?? Data()
        p.registerDataRepresentation(forTypeIdentifier: identifier, visibility: .ownProcess) { done in done(data, nil); return nil }
        return p
    }
}

// MARK: - Columns, sort, menu

public enum TrackColumn: String, CaseIterable, Sendable {
    case index, liked, title, artist, album, bpm, key, time, added, format
    /// [tagui] Tag chips.
    case tags

    /// Header title in the interface language.
    @MainActor public var title: String {
        switch self {
        case .index: return "#"
        case .liked: return ""
        case .title: return L("title")
        case .artist: return L("artist")
        case .album: return L("album")
        case .bpm: return "BPM"
        case .key: return L("key")
        case .time: return L("tt.time", en: "Time")
        case .added: return L("added")
        case .format: return L("tt.format", en: "Format")
        case .tags: return L("tt.tags", en: "Tags")
        }
    }
    var width: (CGFloat, CGFloat, CGFloat) { // ideal, min, max
        switch self {
        case .index: return (40, 30, 60)
        case .liked: return (26, 26, 26)
        case .title: return (300, 120, 2000)
        case .artist: return (200, 80, 1000)
        case .album: return (200, 80, 1000)
        case .bpm: return (52, 40, 80)
        case .key: return (46, 44, 80)
        case .time: return (56, 44, 90)
        case .added: return (96, 90, 140)
        case .format: return (60, 44, 90)
        case .tags: return (220, 90, 700)
        }
    }
    var numeric: Bool { [.index, .bpm, .time, .added].contains(self) }
    /// "Unknown Album" / empty: shown as a faint dash instead of repeating down the column.
    static func isUnknownAlbum(_ a: String) -> Bool { a.isEmpty || a == "Unknown Album" }
}

public struct TrackSort: Equatable, Sendable {
    public var column: TrackColumn
    public var ascending: Bool
    public init(_ column: TrackColumn, ascending: Bool = true) { self.column = column; self.ascending = ascending }

    /// [perflib] Decorate-sort-undecorate: each row's key is computed once (Camelot parsed once, titles bridged to
    /// NSString once) instead of in every comparison. Same comparator, same input order, so the same result as
    /// sorting the tracks directly; 50,000 rows by Key went from ~780 ms to a fraction of that on the main thread.
    @MainActor public func apply(_ tracks: [Track]) -> [Track] {
        var tagKeys: [String]? = nil
        if column == .tags {
            var first: [String: String] = [:]
            tagKeys = tracks.map { t in
                if let f = first[t.id] { return f }
                let f = TrackTagChips.chips(t.id).first?.name ?? "~"
                first[t.id] = f
                return f
            }
        }
        return sorted(tracks, tagKeys: tagKeys)
    }

    /// [perflib] The sort itself, callable off the main actor (big tables sort in the background); `tagKeys` = each
    /// row's first tag name, needed only for the Tags column.
    public func sorted(_ tracks: [Track], tagKeys: [String]? = nil) -> [Track] {
        var order = Array(tracks.indices)
        func strings(_ f: (Track) -> String) -> [NSString] { tracks.map { f($0) as NSString } }
        func std(_ a: NSString, _ b: NSString) -> ComparisonResult { a.localizedStandardCompare(b as String) }
        let index = tracks.map(\.index)
        switch column {
        case .index: order.sort { index[$0] < index[$1] }
        case .liked:
            let l = tracks.map { $0.liked ? 0 : 1 }
            order.sort { (l[$0], index[$0]) < (l[$1], index[$1]) }
        case .title:
            let t = strings(\.title)
            order.sort { std(t[$0], t[$1]) == .orderedAscending }
        case .artist:
            let a = strings(\.artist), t = strings(\.title)
            order.sort {
                let r = std(a[$0], a[$1])
                return r == .orderedSame ? std(t[$0], t[$1]) == .orderedAscending : r == .orderedAscending
            }
        case .album:
            let al = strings(\.album), no = tracks.map { $0.no ?? 0 }
            order.sort {
                let r = std(al[$0], al[$1])
                return r == .orderedSame ? (no[$0], index[$0]) < (no[$1], index[$1]) : r == .orderedAscending
            }
        case .bpm:
            let k = tracks.map { $0.bpm ?? 0 }
            order.sort { (k[$0], index[$0]) < (k[$1], index[$1]) }
        case .key:
            let k = tracks.map { TrackSort.camelot($0.key) }
            order.sort { (k[$0], index[$0]) < (k[$1], index[$1]) }
        case .time:
            let k = tracks.map(\.dur)
            order.sort { (k[$0], index[$0]) < (k[$1], index[$1]) }
        case .added:
            let k = tracks.map(\.added)
            order.sort { (k[$0], index[$0]) < (k[$1], index[$1]) }
        case .format:
            let k = tracks.map(\.ext)
            order.sort { (k[$0], index[$0]) < (k[$1], index[$1]) }
        case .tags:
            let k: [NSString] = (tagKeys ?? Array(repeating: "~", count: tracks.count)).map { $0 as NSString }
            order.sort {
                let r = std(k[$0], k[$1])
                return r == .orderedSame ? index[$0] < index[$1] : r == .orderedAscending
            }
        }
        let s = order.map { tracks[$0] }
        return ascending ? s : s.reversed()
    }

    /// "8A" → 15 (sortable Camelot order), unknown → 99.
    static func camelot(_ k: String?) -> Int {
        guard let k, let n = Int(k.dropLast()), let l = k.last else { return 99 }
        return n * 2 + (l == "B" || l == "b" ? 1 : 0)
    }
}

/// Tables that show tracks by row (TrackTable, Perform's browser): the id on a displayed row (UI tests, tools).
@MainActor public protocol TrackRowsProviding: AnyObject {
    func trackID(at row: Int) -> String?
}

/// A right-click menu entry for TrackTable.
public enum TrackMenuItem {
    case action(String, symbol: String? = nil, key: String? = nil, enabled: Bool = true, @MainActor () -> Void)
    case submenu(String, symbol: String? = nil, [TrackMenuItem])
    case divider
}

// MARK: - TrackTable

/// A fast track list (AppKit NSTableView: smooth at 4,000+ rows). Sortable by header click, multi-select
/// (selection by track id), double-click / Return plays, drag source (track ids), optional drag-to-reorder and drops,
/// right-click menu, Delete key, type-select by title, playing-row highlight, column widths remembered.
public struct TrackTable: NSViewRepresentable {
    public var tracks: [Track]
    public var columns: [TrackColumn]
    @Binding public var selection: Set<String>
    @Binding public var sort: TrackSort?
    public var playingID: String?
    /// Scrolls this row into view when it changes.
    public var revealID: String?
    /// Column widths / order are saved under this name.
    public var autosaveName: String?
    /// Double-click / Return: the track and the displayed (sorted) list, e.g. to play it as a queue.
    public var onActivate: ((Track, [Track]) -> Void)?
    public var onToggleLike: ((Track) -> Void)?
    /// Delete / Backspace with a selection.
    public var onDelete: ((Set<String>) -> Void)?
    /// Right-click menu for the clicked/selected ids (in displayed order).
    public var menu: (([String]) -> [TrackMenuItem])?
    /// Enables drag-to-reorder inside this table: (from positions in `tracks`, to position) — only when unsorted.
    public var onReorder: ((IndexSet, Int) -> Void)?
    /// Track ids dropped from elsewhere, at a row position (in `tracks`).
    public var onDropIDs: (([String], Int) -> Void)?

    public init(tracks: [Track], columns: [TrackColumn] = [.liked, .title, .artist, .album, .bpm, .key, .time],
                selection: Binding<Set<String>>, sort: Binding<TrackSort?> = .constant(nil), playingID: String? = nil,
                revealID: String? = nil, autosaveName: String? = nil,
                onActivate: ((Track, [Track]) -> Void)? = nil, onToggleLike: ((Track) -> Void)? = nil,
                onDelete: ((Set<String>) -> Void)? = nil, menu: (([String]) -> [TrackMenuItem])? = nil,
                onReorder: ((IndexSet, Int) -> Void)? = nil, onDropIDs: (([String], Int) -> Void)? = nil) {
        self.tracks = tracks; self.columns = columns; _selection = selection; _sort = sort; self.playingID = playingID
        self.revealID = revealID; self.autosaveName = autosaveName; self.onActivate = onActivate; self.onToggleLike = onToggleLike
        self.onDelete = onDelete; self.menu = menu; self.onReorder = onReorder; self.onDropIDs = onDropIDs
    }

    public func makeCoordinator() -> Coordinator { Coordinator(self) }

    /// [perflib] Tables with at least this many rows sort off the main thread.
    @MainActor public static var backgroundSortRows = 8_000

    /// [library] ⌥-drop of one track onto another (any track table): the app remembers the pair (dragged → onto).
    @MainActor public static var onPairDrop: ((_ dragged: String, _ onto: String) -> Void)?
    /// Holding ⌥ with exactly one track on the pasteboard.
    @MainActor public static func pairDropAllowed(_ info: NSDraggingInfo) -> Bool {
        onPairDrop != nil && NSEvent.modifierFlags.contains(.option) && TrackDrag.ids(from: info.draggingPasteboard).count == 1
    }

    public func makeNSView(context: Context) -> DetachedHostView {
        DetachedHostView(Self.makeScroll(context.coordinator, columns: columns, autosaveName: autosaveName))   // [aklists] outside SwiftUI's hierarchy
    }

    /// [aklib] The scroll view + table for a coordinator (SwiftUI wrapper and `TrackTableController` share it).
    @MainActor static func makeScroll(_ coordinator: Coordinator, columns: [TrackColumn], autosaveName: String?) -> NSScrollView {
        let table = IceTableView()
        table.coordinator = coordinator
        table.style = .plain
        table.headerView = IceHeaderView()
        table.rowHeight = Tokens.rowHeight
        table.intercellSpacing = NSSize(width: 0, height: 0)
        table.gridStyleMask = []
        table.backgroundColor = NSTokens.bg
        table.usesAlternatingRowBackgroundColors = false
        table.allowsMultipleSelection = true
        table.allowsEmptySelection = true
        table.allowsColumnReordering = true
        table.allowsColumnResizing = true
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.focusRingType = .none
        table.allowsTypeSelect = true
        table.target = coordinator
        table.doubleAction = #selector(Coordinator.doubleClicked(_:))
        table.dataSource = coordinator
        table.delegate = coordinator
        table.setDraggingSourceOperationMask([.copy, .move], forLocal: true)
        table.setDraggingSourceOperationMask(.copy, forLocal: false)
        table.registerForDraggedTypes([TrackDrag.pasteboardType])
        table.draggingDestinationFeedbackStyle = .gap
        table.appearance = NSAppearance(named: .darkAqua)
        let m = NSMenu(); m.autoenablesItems = false; m.delegate = coordinator; table.menu = m

        for c in columns {
            let col = NSTableColumn(identifier: .init(c.rawValue))
            col.title = c.title
            col.headerCell = IceHeaderCell(textCell: c.title)
            col.headerCell.alignment = c.numeric ? .right : .left
            (col.width, col.minWidth, col.maxWidth) = c.width
            col.resizingMask = c == .liked ? [] : [.title, .artist, .album, .tags].contains(c) ? [.userResizingMask, .autoresizingMask] : [.userResizingMask]
            if c != .liked { col.sortDescriptorPrototype = NSSortDescriptor(key: c.rawValue, ascending: true) }
            table.addTableColumn(col)
        }
        if let autosaveName { TrackColumnPrefs.attach(table, name: autosaveName) }

        let scroll = FitScrollView()
        scroll.documentView = table
        scroll.hasVerticalScroller = true
        scroll.hasHorizontalScroller = false
        scroll.autohidesScrollers = true
        scroll.scrollerStyle = .overlay
        scroll.drawsBackground = true
        scroll.backgroundColor = NSTokens.bg
        scroll.contentView.drawsBackground = true
        scroll.contentView.backgroundColor = NSTokens.bg
        scroll.appearance = NSAppearance(named: .darkAqua)
        coordinator.table = table
        FastRowPrefetch.attach(table) { [weak coordinator] row in coordinator?.cells(row) ?? [] }   // [aklib]
        // [aklib] Column widths set by the fit (sizeToFit) / restore don't always pass through tile(): redraw the rows' text.
        for n in [NSTableView.columnDidResizeNotification, NSTableView.columnDidMoveNotification] {
            NoteObservers.of(table).on(n, object: table) { [weak table] _ in
                MainActor.assumeIsolated { if let table { FastRowView.invalidate(table) } }
            }
        }
        coordinator.update(coordinator.parent, force: true)
        return scroll
    }

    /// [aklists] Takes whatever SwiftUI offers: without this SwiftUI asks Auto Layout for the scroll view's fitting
    /// size, which loads the constraints of every visible cell into a temporary engine (most of a frame at speed).
    public func sizeThatFits(_ proposal: ProposedViewSize, nsView: DetachedHostView, context: Context) -> CGSize? {
        proposal.replacingUnspecifiedDimensions(by: CGSize(width: 400, height: 300))
    }

    public func updateNSView(_ scroll: DetachedHostView, context: Context) {
        scroll.parked = context.environment.detachedParked
        context.coordinator.update(self, force: false)
    }

    // MARK: coordinator

    @MainActor
    public final class Coordinator: NSObject, NSTableViewDataSource, NSTableViewDelegate, NSMenuDelegate, TrackRowsProviding {
        public func trackID(at row: Int) -> String? { rows.indices.contains(row) ? rows[row].id : nil }
        var parent: TrackTable
        weak var table: NSTableView?
        var rows: [Track] = []
        /// [perf100k] Row of each id: big tables build it (`rowOfCache`) off the main thread right after an install; until
        /// it is there, `places` looks for the few it needs.
        /// [r31] First row of each of these ids (ids not listed are left out). Without the map, a scan for just these: the
        /// map of every listed id took 10 ms on the main thread on each new list while a song was selected.
        func places(_ ids: some Collection<String>) -> [String: Int] {
            if let m = rowOfCache { return Dictionary(ids.compactMap { id in m[id].map { (id, $0) } }, uniquingKeysWith: { a, _ in a }) }
            return Self.places(ids, in: rows)
        }
        nonisolated static func places(_ ids: some Collection<String>, in rows: [Track]) -> [String: Int] {
            var out: [String: Int] = [:]
            var left = Set(ids)
            guard !left.isEmpty else { return out }
            if left.count <= 4 {   // comparing is cheaper than hashing every row
                var few = Array(left)
                for (k, t) in rows.enumerated() {
                    guard let i = few.firstIndex(of: t.id) else { continue }
                    out[t.id] = k
                    few.remove(at: i)
                    if few.isEmpty { break }
                }
                return out
            }
            for (k, t) in rows.enumerated() where left.remove(t.id) != nil {
                out[t.id] = k
                if left.isEmpty { break }
            }
            return out
        }
        var rowOfCache: [String: Int]?
        var rowsGeneration = 0
        nonisolated static func rowMap(_ rows: [Track]) -> [String: Int] {
            var m = [String: Int](minimumCapacity: rows.count)
            for (k, t) in rows.enumerated() where m[t.id] == nil { m[t.id] = k }
            return m
        }
        var lastSource: [Track] = []
        var lastSort: TrackSort?
        var lastPlaying: String?
        var lastReveal: String?
        var applyingSelection = false
        var sortGeneration = 0
        /// [aklib] Driven by a `TrackTableController` (no SwiftUI view update follows a binding write).
        var appKitHosted = false
        private let practiceNotes = NoteObservers()

        init(_ p: TrackTable) {
            parent = p
            super.init()
            // Lighting: a show was added / removed → redraw the visible titles' badges.
            NotificationCenter.default.addObserver(self, selector: #selector(badgesChanged), name: TrackBadges.changed, object: nil)
            NotificationCenter.default.addObserver(self, selector: #selector(tagsChanged), name: TrackTagChips.changed, object: nil)   // [tagui]
            practiceNotes.on(PracticeMode.changedNotification, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.practiceModeChanged() }
            }
        }

        func practiceModeChanged() {
            guard let table else { return }
            cellsToken += 1
            table.reloadData()
        }

        /// [tagui] Tags changed: redraw the visible rows' Tags cells (and re-sort when sorted by them).
        @objc func tagsChanged() {
            guard let table else { return }
            if parent.sort?.column == .tags { update(parent, force: true); return }
            let cols = IndexSet(table.tableColumns.enumerated().filter { $0.element.identifier.rawValue == TrackColumn.tags.rawValue }.map(\.offset))
            let vis = table.rows(in: table.visibleRect)
            guard !cols.isEmpty, vis.length > 0 else { return }
            table.reloadData(forRowIndexes: IndexSet(integersIn: vis.location..<min(vis.location + vis.length, rows.count)), columnIndexes: cols)
        }

        @objc func badgesChanged() {
            refreshAvailableRows()
        }

        func refreshAvailableRows() {
            guard let table else { return }
            cellsToken += 1
            table.enumerateAvailableRowViews { v, r in
                if let rv = v as? IceRowView, self.rows.indices.contains(r) {
                    self.fillCells(rv, row: r)
                }
            }
        }

        func update(_ p: TrackTable, force: Bool) {
            parent = p
            guard let table else { return }
            if force || p.tracks != lastSource || p.sort != lastSort {
                lastSource = p.tracks
                lastSort = p.sort
                sortGeneration &+= 1
                if let sort = p.sort, sort.column != .tags, p.tracks.count >= TrackTable.backgroundSortRows {
                    // [perflib] A big table sorts in the background (title / artist sorts of 50,000 rows take
                    // hundreds of ms of collation); the current rows stay up and interactive until it lands.
                    let gen = sortGeneration, src = p.tracks
                    table.sortDescriptors = [NSSortDescriptor(key: sort.column.rawValue, ascending: sort.ascending)]
                    Task { @MainActor [weak self] in
                        let sorted = await Task.detached(priority: .userInitiated) { sort.sorted(src) }.value
                        guard let self, self.sortGeneration == gen else { return }
                        self.install(sorted)
                    }
                    return
                }
                install(p.sort?.apply(p.tracks) ?? p.tracks)
                table.sortDescriptors = p.sort.map { [NSSortDescriptor(key: $0.column.rawValue, ascending: $0.ascending)] } ?? []
                return
            } else if p.playingID != lastPlaying {
                lastPlaying = p.playingID
                refreshAvailableRows()
            }
            syncSelectionAndReveal(p)
        }

        /// [perflib] Show these rows, then put the selection / reveal / playing state back on them.
        func install(_ newRows: [Track]) {
            guard let table else { return }
            let previous = rows
            rows = newRows
            rowOfCache = nil
            typeIndexCache = nil
            rowsGeneration &+= 1
            if rows.count >= TrackTable.backgroundSortRows {
                let gen = rowsGeneration, src = rows
                Task { @MainActor [weak self] in
                    let m = await Task.detached(priority: .userInitiated) { Coordinator.rowMap(src) }.value
                    guard let self, self.rowsGeneration == gen, self.rowOfCache == nil else { return }
                    self.rowOfCache = m
                }
                Task { @MainActor [weak self] in   // [aklists] type-select index, off the main thread
                    let ix = await Task.detached(priority: .utility) { Coordinator.typeIndex(src) }.value
                    guard let self, self.rowsGeneration == gen, self.typeIndexCache == nil else { return }
                    self.typeIndexCache = ix
                }
            }
            Self.reload(table, from: previous, to: rows)
            lastPlaying = parent.playingID
            if DiffProbe.last == .full {
                table.enumerateAvailableRowViews { v, r in
                    if let rv = v as? IceRowView, (rv.cellsRow != r || rv.cellsToken != self.cellsToken), self.rows.indices.contains(r) {
                        self.fillCells(rv, row: r)
                    }
                }
            } else {
                refreshAvailableRows()
            }
            syncSelectionAndReveal(parent, rowsChanged: true)
        }

        /// [aklists] Reload only what changed: same ids in the same order (a like, an edit, a tag) reloads the changed
        /// rows; a few rows in or out (an unlike in Liked, a track added to a playlist) are removed / inserted in place.
        /// Anything else (a new filter, a sort) is a full reload. No animation: the list doesn't move under the mouse.
        static func reload(_ table: NSTableView, from old: [Track], to new: [Track]) {
            DiffProbe.last = .full
            guard !old.isEmpty, !new.isEmpty, table.numberOfRows == old.count else { table.reloadData(); return }
            let cols = IndexSet(integersIn: 0..<table.numberOfColumns)
            if old.count == new.count {
                var changed = IndexSet()
                for i in 0..<old.count {
                    if old[i].id != new[i].id { table.reloadData(); return }
                    if old[i] != new[i] { changed.insert(i) }
                }
                DiffProbe.last = .rows(changed.count)
                if !changed.isEmpty { table.reloadData(forRowIndexes: changed, columnIndexes: cols) }
                return
            }
            guard abs(old.count - new.count) <= 40, max(old.count, new.count) <= 20_000 else { table.reloadData(); return }
            let d = new.map(\.id).difference(from: old.map(\.id))
            guard d.count <= 40 else { table.reloadData(); return }
            var removed = IndexSet(), inserted = IndexSet()
            for c in d { switch c { case .remove(let o, _, _): removed.insert(o); case .insert(let o, _, _): inserted.insert(o) } }
            table.beginUpdates()
            if !removed.isEmpty { table.removeRows(at: removed, withAnimation: []) }
            if !inserted.isEmpty { table.insertRows(at: inserted, withAnimation: []) }
            table.endUpdates()
            DiffProbe.last = .moved(removed.count, inserted.count)
            // Rows kept but changed (their index may have shifted): reload the visible ones.
            let vis = table.rows(in: table.visibleRect)
            if vis.length > 0 { table.reloadData(forRowIndexes: IndexSet(integersIn: vis.location..<min(new.count, vis.location + vis.length)), columnIndexes: cols) }
        }

        func syncSelectionAndReveal(_ p: TrackTable, rowsChanged: Bool = false) {
            guard let table else { return }
            let isTracking = (table as? IceTableView)?.isTrackingMouse == true
            if rowsChanged || !isTracking {
                let currentIDs = Set(table.selectedRowIndexes.compactMap { rows.indices.contains($0) ? rows[$0].id : nil })
                if rowsChanged || currentIDs != p.selection {
                    let want = p.selection.isEmpty ? IndexSet() : IndexSet(places(p.selection).values)
                    if want != table.selectedRowIndexes {
                        applyingSelection = true
                        table.selectRowIndexes(want, byExtendingSelection: false)
                        applyingSelection = false
                    }
                }
            }
            if let r = p.revealID, r != lastReveal, let row = places([r])[r] {
                table.scrollRowToVisible(row)
            }
            lastReveal = p.revealID
        }

        // data source
        public func numberOfRows(in tableView: NSTableView) -> Int { rows.count }

        public func tableView(_ tableView: NSTableView, viewFor col: NSTableColumn?, row: Int) -> NSView? {
            guard let col, let c = TrackColumn(rawValue: col.identifier.rawValue), rows.indices.contains(row) else { return nil }
            if c == .tags {   // [tagui]
                let id = NSUserInterfaceItemIdentifier("tags")
                let v = (tableView.makeView(withIdentifier: id, owner: nil) as? TagChipsCell) ?? TagChipsCell(identifier: id)
                v.set(rows[row].id)
                return v
            }
            if let rv = tableView.rowView(atRow: row, makeIfNecessary: false) as? IceRowView, rv.cellsRow != row || rv.cellsToken != cellsToken {
                fillCells(rv, row: row)
            }
            return nil
        }

        public func tableView(_ tableView: NSTableView, rowViewForRow row: Int) -> NSTableRowView? {
            let id = NSUserInterfaceItemIdentifier("row")
            let v = (tableView.makeView(withIdentifier: id, owner: nil) as? IceRowView) ?? TrackCellPool.row()
            fillCells(v, row: row)
            return v
        }

        /// [aklib] Bumped when what rows show changes (reloads): a row view's cells are recomputed once per token.
        var cellsToken = 0
        /// [aklib] The heart of `row` was clicked: like / unlike (as LikeCell's button did).
        func toggleLike(row: Int) {
            guard rows.indices.contains(row) else { return }
            parent.onToggleLike?(rows[row])
        }
        /// Cached badge symbol images extracted from TrackBadges suffix attachments.
        private static var badgeMarks: [String: [NSImage]] = [:]
        private static func badgeMark(_ key: String, _ make: () -> NSAttributedString) -> [NSImage] {
            if let m = badgeMarks[key] { return m }
            var out: [NSImage] = []
            let a = make()
            a.enumerateAttribute(.attachment, in: NSRange(location: 0, length: a.length)) { v, _, _ in
                if let img = (v as? NSTextAttachment)?.image { out.append(img) }
            }
            badgeMarks[key] = out
            return out
        }
        /// The row's text cells (FastRowView), including marked and playing titles.
        func cells(_ row: Int) -> [FastRowView.Cell] {
            guard let table, rows.indices.contains(row) else { return [] }
            let t = rows[row]
            let playing = t.id == parent.playingID
            let practice = PracticeMode.shared.enabled
            var out: [FastRowView.Cell] = []
            for col in table.tableColumns {
                guard let c = TrackColumn(rawValue: col.identifier.rawValue), c != .tags else { continue }
                if c == .liked {   // no text: the column's tooltip (the heart itself is drawn by the row)
                    out.append(FastRowView.Cell(column: col.identifier, text: "", font: TextCell.bodyFont, color: NSTokens.faint, tip: t.liked ? "Unlike" : "Like"))
                    continue
                }
                let s: String
                switch c {
                case .index: s = String(row + 1)
                case .title: s = t.title
                case .artist: s = t.artist
                case .album: s = TrackColumn.isUnknownAlbum(t.album) ? "–" : t.album
                case .bpm: s = practice ? PracticeMode.placeholder : (t.bpm.map(String.init) ?? "")
                case .key: s = t.key ?? ""
                case .time: s = t.durationText
                case .added: s = t.added > 0 ? TextCell.date.string(from: Date(timeIntervalSince1970: Double(t.added))) : ""
                case .format: s = t.ext.uppercased()
                case .liked, .tags: s = ""
                }
                let num = c.numeric || c == .key || c == .format
                let faintDash = c == .album && s == "–"
                let bpmColor: NSColor = practice ? NSTokens.muted : NSTokens.cyan
                let color: NSColor = playing
                    ? (c == .title ? NSTokens.hi : c == .key ? NSTokens.amethystText : c == .bpm ? bpmColor : NSTokens.tube)
                    : (c == .title ? NSTokens.hi : c == .artist ? NSTokens.text : c == .key ? NSTokens.amethystText : c == .bpm ? bpmColor : faintDash ? NSTokens.faint : NSTokens.muted)
                if c == .title {
                    var marks: [NSImage] = []
                    if TrackBadges.hasLights(t.id) { marks += Self.badgeMark("lights") { TrackBadges.lightsSuffix() } }
                    if let b = TrackBadges.stems(t.id) { marks += Self.badgeMark("stems \(b)") { TrackBadges.stemsSuffix(b) } }
                    if let b = TrackBadges.pair(t.id) { marks += Self.badgeMark("pair \(b)") { TrackBadges.pairSuffix(b) } }
                    let attributed: NSAttributedString?
                    if playing {
                        let a = NSMutableAttributedString(string: "▶ ", attributes: [.foregroundColor: NSTokens.sign, .font: TextCell.markFont])
                        a.append(NSAttributedString(string: s, attributes: [.foregroundColor: color, .font: TextCell.playingFont]))
                        attributed = a
                    } else {
                        attributed = nil
                    }
                    out.append(FastRowView.Cell(column: col.identifier, text: s, font: playing ? TextCell.playingFont : TextCell.bodyFont,
                                                color: color, trailing: marks, textInset: 0, attributed: attributed, centredBox: nil))
                    continue
                }
                out.append(FastRowView.Cell(column: col.identifier, text: s, font: num ? TextCell.monoFont : TextCell.bodyFont, color: color, right: num, textInset: 0))   // TextCell: text 8 pt in (the label frame already carries its 2 pt)
            }
            return out
        }
        func fillCells(_ v: IceRowView, row: Int) {
            v.playing = rows.indices.contains(row) && rows[row].id == parent.playingID
            v.cells = cells(row)
            v.heart = rows.indices.contains(row) ? rows[row].liked : nil
            v.cellsRow = row
            v.cellsToken = cellsToken
        }

        public func tableView(_ tableView: NSTableView, typeSelectStringFor tableColumn: NSTableColumn?, row: Int) -> String? {
            tableColumn?.identifier.rawValue == TrackColumn.title.rawValue && rows.indices.contains(row) ? rows[row].title : nil
        }

        /// [aklists] Type-select through a title prefix index (binary search) instead of AppKit asking every row for its
        /// string: 108-122 ms per key over 100,000 rows before, microseconds now. Same match rule (case- and
        /// diacritic-insensitive title prefix, next match from the start row, wrapping).
        public func tableView(_ tableView: NSTableView, nextTypeSelectMatchFromRow startRow: Int, toRow endRow: Int, for searchString: String) -> Int {
            let n = rows.count
            guard n > 0, !searchString.isEmpty else { return -1 }
            let index: [(String, Int)]
            if let c = typeIndexCache { index = c } else { index = Self.typeIndex(rows); typeIndexCache = index }
            let q = Self.fold(searchString)
            var lo = 0, hi = index.count
            while lo < hi { let mid = (lo + hi) / 2; if index[mid].0 < q { lo = mid + 1 } else { hi = mid } }
            let s = max(0, min(startRow, n - 1))
            let span = endRow > startRow ? endRow - startRow : n - startRow + endRow
            var best = -1, bestD = Int.max
            var k = lo
            while k < index.count, index[k].0.hasPrefix(q) {
                let r = index[k].1
                let d = (r - s + n) % n
                if d < span || span <= 0, d < bestD { bestD = d; best = r }
                k += 1
            }
            return best
        }
        var typeIndexCache: [(String, Int)]?
        nonisolated static func fold(_ s: String) -> String { s.folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil) }
        nonisolated static func typeIndex(_ rows: [Track]) -> [(String, Int)] {
            var a = rows.enumerated().map { (fold($0.element.title), $0.offset) }
            a.sort { $0.0 < $1.0 || ($0.0 == $1.0 && $0.1 < $1.1) }
            return a
        }

        public func tableViewSelectionDidChange(_ n: Notification) {
            guard !applyingSelection, let table else { return }
            let ids = Set(table.selectedRowIndexes.compactMap { rows.indices.contains($0) ? rows[$0].id : nil })
            if ids != parent.selection { parent.selection = ids }
            TrackSelectionHub.note(table.selectedRowIndexes.compactMap { rows.indices.contains($0) ? rows[$0].id : nil })   // [tagui] ⌘T
        }

        public func tableView(_ tableView: NSTableView, sortDescriptorsDidChange old: [NSSortDescriptor]) {
            guard let d = tableView.sortDescriptors.first, let key = d.key, let c = TrackColumn(rawValue: key) else { return }
            let s = TrackSort(c, ascending: d.ascending)
            if s != parent.sort {
                parent.sort = s
                if appKitHosted { update(parent, force: false) }   // [aklib] no SwiftUI update will come
            }
        }

        func activateRow(_ r: Int) {
            guard let table, rows.indices.contains(r) else { return }
            if !table.selectedRowIndexes.contains(r) {
                table.selectRowIndexes(IndexSet(integer: r), byExtendingSelection: false)
            }
            parent.onActivate?(rows[r], rows)
        }

        @objc func doubleClicked(_ sender: Any?) {
            guard let table else { return }
            activateRow(table.clickedRow)
        }

        func activateSelection() {
            guard let table, let r = table.selectedRowIndexes.first, rows.indices.contains(r) else { return }
            parent.onActivate?(rows[r], rows)
        }

        func deleteSelection() {
            // The rows highlighted on screen (the binding can trail a click made a moment ago).
            let shown = table.map { t in Set(t.selectedRowIndexes.compactMap { rows.indices.contains($0) ? rows[$0].id : nil }) } ?? []
            let ids = shown.isEmpty ? parent.selection : shown
            guard let onDelete = parent.onDelete, !ids.isEmpty else { Beep.play("delete with nothing to delete"); return }
            onDelete(ids)
        }

        // drag source
        public func tableView(_ tableView: NSTableView, pasteboardWriterForRow row: Int) -> NSPasteboardWriting? {
            let sel = tableView.selectedRowIndexes.contains(row) ? Array(tableView.selectedRowIndexes) : [row]
            let ts = sel.compactMap { rows.indices.contains($0) ? rows[$0] : nil }
            // One pasteboard item per dragged row would duplicate ids; put the whole selection on the clicked row's item.
            guard row == sel.first else { return nil }   // [crashaudit] no empty, typeless item per extra row
            return TrackDrag.pasteboardItem(ids: ts.map(\.id), titles: ts.map { "\($0.artist) – \($0.title)" }.joined(separator: "\n"))
        }

        // drop target
        public func tableView(_ tableView: NSTableView, validateDrop info: NSDraggingInfo, proposedRow row: Int,
                              proposedDropOperation op: NSTableView.DropOperation) -> NSDragOperation {
            // [library] ⌥-drag one track onto another: "these two mix well" (dragged → onto).
            if op == .on, TrackTable.pairDropAllowed(info), rows.indices.contains(row) {
                return .copy
            }
            let local = (info.draggingSource as? NSTableView) === tableView
            if local {
                guard parent.onReorder != nil, parent.sort == nil else { return [] }
                tableView.setDropRow(row, dropOperation: .above)
                return .move
            }
            guard parent.onDropIDs != nil, !TrackDrag.ids(from: info.draggingPasteboard).isEmpty else { return [] }
            // Sorted by a column, a line between two rows means nothing in the playlist's own order: the whole table
            // lights up and the songs go to the end.
            if parent.sort != nil { tableView.setDropRow(-1, dropOperation: .on) } else { tableView.setDropRow(row, dropOperation: .above) }
            return .copy
        }

        public func tableView(_ tableView: NSTableView, acceptDrop info: NSDraggingInfo, row: Int,
                              dropOperation: NSTableView.DropOperation) -> Bool {
            let ids = TrackDrag.ids(from: info.draggingPasteboard)
            if dropOperation == .on, TrackTable.pairDropAllowed(info), rows.indices.contains(row), let first = ids.first, first != rows[row].id {
                TrackTable.onPairDrop?(first, rows[row].id)   // [library]
                return true
            }
            if (info.draggingSource as? NSTableView) === tableView, let reorder = parent.onReorder {
                // The songs in the drag, not the selection: a row that isn't selected can be dragged too.
                let dragged = Set(ids)
                let from = IndexSet(rows.indices.filter { dragged.contains(rows[$0].id) })
                guard !from.isEmpty else { return false }
                reorder(from, row)
                return true
            }
            guard let drop = parent.onDropIDs, !ids.isEmpty else { return false }
            drop(ids, row < 0 || parent.sort != nil ? rows.count : row)
            return true
        }

        // context menu
        func canShowMenu(forRow row: Int) -> Bool {
            guard let table, parent.menu != nil else { return false }
            if rows.indices.contains(row) { return true }
            return !table.selectedRowIndexes.isEmpty
        }

        public func menuNeedsUpdate(_ menu: NSMenu) {
            menu.removeAllItems()
            guard let table, let build = parent.menu else { TableMenuRing.hide(); return }
            let clicked = (table as? IceTableView)?.menuOrClickedRow ?? table.clickedRow
            if clicked >= 0, rows.indices.contains(clicked), !table.selectedRowIndexes.contains(clicked) {
                table.selectRowIndexes(IndexSet(integer: clicked), byExtendingSelection: false)
            }
            let ids = table.selectedRowIndexes.compactMap { rows.indices.contains($0) ? rows[$0].id : nil }
            guard !ids.isEmpty else { TableMenuRing.hide(); return }
            let built = build(ids)
            guard !built.isEmpty else { TableMenuRing.hide(); return }
            for item in built { menu.addItem(Self.nsItem(item)) }
        }

        public static func nsItem(_ item: TrackMenuItem) -> NSMenuItem { TrackMenuItem.nsMenuItem(item, plainKeys: true) }
    }
}

// MARK: - Menus built once per open, submenus filled lazily

extension TrackMenuItem {
    /// [menus] The NSMenuItem for an entry. Submenus are `LazyItemsMenu`s: their items (Add to playlist ▸ with every
    /// playlist, Add Tag ▸ with every tag) become NSMenuItems only when AppKit is about to show that submenu, once.
    /// SF Symbol images come from a cache (rendered once per symbol, not per item per open).
    @MainActor public static func nsMenuItem(_ item: TrackMenuItem, plainKeys: Bool = false) -> NSMenuItem {
        MenuProbe.items += 1
        switch item {
        case .divider: return .separator()
        case let .action(title, symbol, key, enabled, run):
            let m = ClosureMenuItem(title: title, key: key ?? "", action: run)
            if key != nil, plainKeys { m.keyEquivalentModifierMask = [] }
            if let symbol { m.image = MenuSymbols.image(symbol) }
            m.isEnabled = enabled
            return m
        case let .submenu(title, symbol, items):
            let m = NSMenuItem(title: title, action: nil, keyEquivalent: "")
            if let symbol { m.image = MenuSymbols.image(symbol) }
            m.submenu = LazyItemsMenu(title: title, items: items)
            return m
        }
    }

    /// An NSMenu for a list of entries (top level built now, submenus lazily).
    @MainActor public static func nsMenu(_ items: [TrackMenuItem]) -> NSMenu {
        let m = NSMenu()
        m.autoenablesItems = false
        for i in items { m.addItem(nsMenuItem(i)) }
        return m
    }
}

/// [menus] Counters for the smoothness tests: NSMenuItems made, lazy submenus filled.
@MainActor public enum MenuProbe {
    public static var items = 0
    public static var filled = 0
}

/// [menus] SF Symbol images for menu items, made once per symbol name.
@MainActor public enum MenuSymbols {
    private static var cache: [String: NSImage] = [:]
    public static func image(_ name: String) -> NSImage? {
        if let i = cache[name] { return i }
        guard let i = NSImage(systemSymbolName: name, accessibilityDescription: nil) else { return nil }
        cache[name] = i
        return i
    }
    /// [aklib] Every symbol the track menu uses, looked up (CoreUI asset catalog) and drawn once at idle: the first
    /// right-click spent ~22 ms in CUICatalog lookups. Call from the idle scheduler; true while more is to do.
    /// The app's track menu (Summit/Shell/TrackMenu.swift) symbols.
    public static var names: [String] = ["play", "minus.circle", "tag", "tag.slash", "arrow.up.and.down.text.horizontal", "circle.hexagongrid", "clock.arrow.circlepath", "doc.on.doc", "ear", "folder", "heart.slash", "heart", "info.circle", "light.beacon.max", "metronome", "play.fill", "plus", "point.3.connected.trianglepath.dotted", "text.append", "text.badge.plus", "text.line.first.and.arrowtriangle.forward", "waveform.path.ecg"]
    private static var warmed = 0
    public static func warmStep() -> Bool {
        let end = min(names.count, warmed + 6)
        for n in names[warmed..<end] {
            guard let i = image(n) else { continue }
            var r = NSRect(x: 0, y: 0, width: 16, height: 16)
            _ = i.cgImage(forProposedRect: &r, context: nil, hints: nil)   // resolves the symbol's representation
        }
        warmed = end
        return warmed < names.count
    }
}

/// [menus] A submenu whose items are made when it is first shown (or first read), then kept for this open.
public final class LazyItemsMenu: NSMenu, NSMenuDelegate {
    private var pending: [TrackMenuItem]?
    public init(title: String, items: [TrackMenuItem]) {
        pending = items
        super.init(title: title)
        autoenablesItems = false
        delegate = self
    }
    required init(coder: NSCoder) { fatalError() }
    /// Entries not made into NSMenuItems yet (nil once filled).
    public var isFilled: Bool { pending == nil }

    @MainActor public func fill() {
        guard let p = pending else { return }
        pending = nil
        MenuProbe.filled += 1
        // [aklib] The same entries as the last open (Add to playlist ▸ every playlist, Add Tag ▸ every tag): the
        // NSMenuItems made then are moved here with this open's actions; only a changed list is made again
        // (hundreds of NSMenuItems per open cost ~18 ms on a right-click with every submenu filled).
        let key = title + "\u{1}" + p.map(Self.signature).joined(separator: "\u{2}")
        if let c = Self.cache[key], c.items.count == p.count {
            c.owner?.removeAllItems()
            for (m, i) in zip(c.items, p) {
                switch i {
                case let .action(_, _, _, _, run): (m as? ClosureMenuItem)?.run = run
                case let .submenu(title, _, items): m.submenu = LazyItemsMenu(title: title, items: items)
                case .divider: break
                }
            }
            super.items = c.items
            Self.cache[key] = (c.items, self)
            return
        }
        let made = p.map { TrackMenuItem.nsMenuItem($0) }
        super.items = made
        if p.count >= 8 {
            if Self.cache.count > 16 { Self.cache.removeAll() }
            Self.cache[key] = (made, self)
        }
    }
    @MainActor private static var cache: [String: (items: [NSMenuItem], owner: LazyItemsMenu?)] = [:]
    private static func signature(_ i: TrackMenuItem) -> String {
        switch i {
        case .divider: return "-"
        case let .action(title, symbol, key, enabled, _): return "a\(title)|\(symbol ?? "")|\(key ?? "")|\(enabled)"
        case let .submenu(title, symbol, items): return "s\(title)|\(symbol ?? "")|\(items.count)"
        }
    }
    public func menuNeedsUpdate(_ menu: NSMenu) { MainActor.assumeIsolated { fill() } }
    public override var numberOfItems: Int { MainActor.assumeIsolated { fill() }; return super.numberOfItems }
    public override var items: [NSMenuItem] {
        get { MainActor.assumeIsolated { fill() }; return super.items }
        set { pending = nil; super.items = newValue }
    }
    public override func item(at index: Int) -> NSMenuItem? { MainActor.assumeIsolated { fill() }; return super.item(at: index) }
}

/// An NSMenuItem that runs a closure.
public final class ClosureMenuItem: NSMenuItem {
    var run: @MainActor () -> Void
    public init(title: String, key: String = "", action: @escaping @MainActor () -> Void) {
        run = action
        super.init(title: title, action: #selector(fire), keyEquivalent: key)
        target = self
    }
    required init(coder: NSCoder) { fatalError() }
    @objc func fire() { MainActor.assumeIsolated { run() } }
}

// MARK: - AppKit pieces

/// Keeps the columns exactly as wide as the visible area (no horizontal scroll at small window sizes).
final class FitScrollView: NSScrollView {
    private var lastWidth: CGFloat = -1
    /// [fixlib] Empty space right of the last column, so TIME's values and header never sit on the window's (in full
    /// screen: the display's) edge. The overlay scroller uses it.
    static let rightGutter: CGFloat = 10

    private var tiled: (size: NSSize, docHeight: CGFloat, clipWidth: CGFloat)?
    override func tile() {
        // [aklists] Showing a kept screen re-tiles every table: super.tile() widened the clip view to the full width
        // and the gutter narrowed it again, so every row and cell was resized twice on every show (~1/3 of a revisit).
        // Nothing changed → nothing to do.
        let doc = documentView?.frame.height ?? 0
        if let t = tiled, t.size == bounds.size, t.docHeight == doc, contentView.frame.width == t.clipWidth { return }
        // [swlib] The clip view goes wide and back (the gutter) in here, and AppKit refitted the columns both times and saved
        // them: two waits for the preferences daemon for every height step or resize frame. `layout` fits them, once.
        if let t = tiled, abs(t.size.width - bounds.width) > 50 { (documentView as? IceTableView)?.stage.begin() }   // a panel opened / closed
        let table = documentView as? NSTableView, style = table?.columnAutoresizingStyle
        if let table { table.columnAutoresizingStyle = .noColumnAutoresizing }
        super.tile()
        let g = Self.rightGutter
        defer {
            if let table, let style { table.columnAutoresizingStyle = style }
            tiled = (bounds.size, doc, contentView.frame.width)
            if abs(contentView.bounds.width - lastWidth) > 0.5 { needsLayout = true }
        }
        guard contentView.frame.width > g * 4 else { return }
        contentView.frame.size.width -= g
        if let header = (documentView as? NSTableView)?.headerView, let clip = header.superview as? NSClipView, clip !== contentView {
            clip.frame.size.width = contentView.frame.width
        }
    }
    override func layout() {
        super.layout()
        guard let t = documentView as? NSTableView else { return }
        let w = contentView.bounds.width
        // Narrow: drop ALBUM (then ARTIST) before the fixed columns (TIME, KEY, BPM) get clipped.
        let flexible = [TrackColumn.album.rawValue, TrackColumn.artist.rawValue, TrackColumn.title.rawValue, TrackColumn.tags.rawValue]
        let fixed = t.tableColumns.filter { !flexible.contains($0.identifier.rawValue) && !$0.isHidden }
            .reduce(0) { $0 + $1.width }
        let album = t.tableColumn(withIdentifier: .init(TrackColumn.album.rawValue))
        let artist = t.tableColumn(withIdentifier: .init(TrackColumn.artist.rawValue))
        // [tagui] Tags go first when the table narrows (before Album and Artist).
        let tags = t.tableColumn(withIdentifier: .init(TrackColumn.tags.rawValue))
        let room = w - fixed
        tags?.isHidden = room < (album != nil ? 760 : 560)
        album?.isHidden = room < 520
        artist?.isHidden = room < 300 && album != nil
        let total = t.tableColumns.filter { !$0.isHidden }.reduce(0) { $0 + $1.width }
        if abs(w - lastWidth) > 0.5 || abs(total - w) > 1 {
            lastWidth = w
            // [aklib] Fitting is layout, not a user change: not saved (TrackColumnPrefs).
            TrackColumnPrefs.fitting = true
            t.sizeToFit()
            TrackColumnPrefs.fitting = false
        }
    }
}

final class IceTableView: NSTableView {
    weak var coordinator: TrackTable.Coordinator?
    /// [akplaylists] The right-clicked row (-1: none / keyboard). NSTableView's own `menu(for:)` draws the contextual
    /// highlight ring by re-displaying the whole table (a 20+ ms frame after a right-click); the ring is an overlay.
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
    /// [aklib] A click on a row's heart likes / unlikes it (the heart is drawn by the row; LikeCell's button took the
    /// click the same way: no selection change).
    var isTrackingMouse = false
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) {
        stage.finish()
        menuRow = -1
        let p = convert(e.locationInWindow, from: nil)
        let r = row(at: p)
        // The rows draw their own text: the press lands on the row view, which takes no focus, and the keys stayed in a search field.
        if let w = window, w.firstResponder !== self { w.makeFirstResponder(self) }
        if r >= 0, !e.modifierFlags.contains(.control), let v = rowView(atRow: r, makeIfNecessary: false) as? IceRowView,
           v.heart != nil, let hit = IceRowView.heartHitRect(self, row: r), hit.contains(p) {
            if let c = coordinator, c.parent.onToggleLike != nil {
                v.heart = !(v.heart ?? false)
                c.toggleLike(row: r)
            }
            return
        }
        if r >= 0, e.clickCount == 2, e.modifierFlags.intersection([.shift, .command, .control, .option]).isEmpty {
            if selectedRowIndexes != IndexSet(integer: r) {
                selectRowIndexes(IndexSet(integer: r), byExtendingSelection: false)
            }
            coordinator?.activateRow(r)
            return
        }
        if r >= 0, e.modifierFlags.intersection([.shift, .command, .control, .option]).isEmpty, !selectedRowIndexes.contains(r) {
            selectRowIndexes(IndexSet(integer: r), byExtendingSelection: false)
        }
        isTrackingMouse = true
        defer { isTrackingMouse = false }
        super.mouseDown(with: e)
    }
    /// [r32] Its rows' redraws, a few per frame when all of them change at once.
    private(set) lazy var stage = RowStage(self)
    override func layout() {
        super.layout()
        stage.release()
    }
    override func viewWillMove(toWindow newWindow: NSWindow?) {
        stage.finish()
        super.viewWillMove(toWindow: newWindow)
    }
    override func viewDidHide() {
        stage.finish()
        super.viewDidHide()
    }
    /// [aklib] Reloaded rows: their drawn text (FastRowView cells) is made again.
    override func reloadData() {
        stage.begin()
        coordinator?.cellsToken += 1
        super.reloadData()
    }
    override func reloadData(forRowIndexes rows: IndexSet, columnIndexes columns: IndexSet) {
        stage.finish()
        coordinator?.cellsToken += 1
        super.reloadData(forRowIndexes: rows, columnIndexes: columns)
        if let c = coordinator {
            for r in rows { if let v = rowView(atRow: r, makeIfNecessary: false) as? IceRowView { c.fillCells(v, row: r) } }
        }
    }
    /// Columns resized / moved / hidden: the rows redraw their text (no reload).
    private var columnGeometry: [String] = []
    override func tile() {
        super.tile()
        let g = tableColumns.map { "\($0.identifier.rawValue):\($0.isHidden ? -1 : $0.width)" }
        if g != columnGeometry {
            let order = g.map { $0.split(separator: ":").first.map(String.init) ?? "" } != columnGeometry.map { $0.split(separator: ":").first.map(String.init) ?? "" }
            columnGeometry = g
            if order, let c = coordinator { c.cellsToken += 1; enumerateAvailableRowViews { v, r in if let v = v as? IceRowView { c.fillCells(v, row: r) } } }
            FastRowView.invalidate(self)
            enumerateAvailableRowViews { v, _ in (v as? IceRowView)?.columnsChanged() }
        }
    }
    override func keyDown(with e: NSEvent) {
        switch e.keyCode {
        case 36, 76: coordinator?.activateSelection()            // Return / Enter
        case 51, 117: coordinator?.deleteSelection()             // Delete / Fwd delete
        default: super.keyDown(with: e)
        }
    }
    // [aklib] No drawBackground override: `backgroundColor` (NSTokens.bg) is then the table layer's colour; overriding it
    // made the table paint its background into its layer for every strip a scroll uncovered (CPU raster in the commit).
}

/// Diagnostics (UI QA layer census): track-list row draws since launch.
public enum TrackRowStats { public nonisolated(unsafe) static var draws = 0 }

final class IceRowView: FastRowView {
    var playing = false { didSet { if playing != oldValue { needsDisplay = true } } }
    /// [aklib] Which row / reload the cells were made for.
    var cellsRow = -1
    var cellsToken = -1
    /// [aklists] The row and its cells draw into ONE layer (one backing store per row instead of one per label):
    /// scrolling at speed spent most of each frame preparing and syncing a text layer per cell.
    /// [aklib] Its text columns are drawn by FastRowView in one pass (no label view per cell).
    override init(frame: NSRect) {
        super.init(frame: frame)
        lineBox = FastLabel.lineHeight(TextCell.bodyFont)
        layer?.isOpaque = true   // [aklib] fills its bounds (background / selection): no blending in the commit
    }
    override var isOpaque: Bool { true }

    /// [aklib] Liked state of the row's heart (nil: no heart), drawn where LikeCell's 20×20 button was.
    var heart: Bool? { didSet { if heart != oldValue { needsDisplay = true; heartAX?.update(); tipsDirty = true; needsLayout = true } } }
    /// The mouse is down inside the heart's box (drawn darkened, as LikeCell's button did while pressed).
    var heartPressed = false { didSet { if heartPressed != oldValue { needsDisplay = true } } }
    override func draw(_ dirtyRect: NSRect) {
        TrackRowStats.draws &+= 1
        super.draw(dirtyRect)
        guard let heart, let table = superview as? NSTableView, let r = Self.heartRect(table, row: self) else { return }
        guard r.intersects(dirtyRect), let img = heartPressed ? (heart ? Self.heartOnPressed : Self.heartOffPressed) : heart ? Self.heartOn : Self.heartOff else { return }
        let s = img.size
        img.draw(in: NSRect(x: r.minX + ((r.width - s.width) / 2).rounded(), y: r.minY + ((r.height - s.height) / 2).rounded(), width: s.width, height: s.height),
                 from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
    }
    /// The heart's 20×20 box in the row's coordinates (LikeCell centred its button in the Liked cell).
    static func heartRect(_ table: NSTableView, row v: NSView) -> NSRect? {
        let col = table.column(withIdentifier: NSUserInterfaceItemIdentifier(TrackColumn.liked.rawValue))
        guard col >= 0, !table.tableColumns[col].isHidden else { return nil }
        let r = table.row(for: v)
        guard r >= 0 else { return nil }
        let cell = table.frameOfCell(atColumn: col, row: r)
        let rowRect = table.rect(ofRow: r)
        let x = cell.minX + (cell.width - 20) / 2, y = cell.minY - rowRect.minY + (cell.height - 20) / 2
        return NSRect(x: x, y: y, width: 20, height: 20)
    }
    /// The full Liked column cell rect in table coordinates for reliable click targeting.
    static func heartHitRect(_ table: NSTableView, row r: Int) -> NSRect? {
        let col = table.column(withIdentifier: NSUserInterfaceItemIdentifier(TrackColumn.liked.rawValue))
        guard col >= 0, !table.tableColumns[col].isHidden, r >= 0, r < table.numberOfRows else { return nil }
        return table.frameOfCell(atColumn: col, row: r)
    }
    /// LikeCell's images in its tints (heart.fill in Seiko GMT crimson, heart in faint 60 %).
    static let heartOn: NSImage? = tinted(LikeCell.on, NSTokens.like)
    static let heartOff: NSImage? = tinted(LikeCell.off, NSTokens.faint.withAlphaComponent(0.6))
    /// Pressed: NSButton's highlight darkens the image (about a third toward black).
    static let heartOnPressed: NSImage? = tinted(LikeCell.on, NSTokens.like.blended(withFraction: 0.33, of: .black) ?? NSTokens.like)
    static let heartOffPressed: NSImage? = tinted(LikeCell.off, (NSTokens.faint.blended(withFraction: 0.33, of: .black) ?? NSTokens.faint).withAlphaComponent(0.6))

    // MARK: heart tooltip (its box only) and accessibility (a button per row)

    private var tipsDirty = true
    private var tipRect: NSRect = .null
    override func layout() {
        super.layout()   // FastRowView: a whole-row tooltip rect when the size changed
        guard let table = superview as? NSTableView else { return }
        let r = heart == nil ? .null : (Self.heartRect(table, row: self) ?? .null)
        if tipsDirty || r != tipRect || toolTipsReset {
            tipsDirty = false; tipRect = r; toolTipsReset = false
            RowTips.queue(self)
        }
    }
    /// The row's cells carry no tips except the Liked column's: the heart's box is the only tooltip rect.
    override func refreshTips() {
        removeAllToolTips()
        if !tipRect.isNull { addTip(tipRect) }
    }
    override var stage: RowStage? { (superview as? IceTableView)?.stage }
    private var toolTipsReset = false
    override func setFrameSize(_ newSize: NSSize) {
        if newSize != frame.size { toolTipsReset = true }
        super.setFrameSize(newSize)
    }
    /// Columns moved / resized: the heart's box moved.
    func columnsChanged() { tipsDirty = true; needsLayout = true }

    private var heartAX: HeartAX?
    override func accessibilityChildren() -> [Any]? {
        var kids = super.accessibilityChildren() ?? []
        if heart != nil {
            if heartAX == nil { heartAX = HeartAX(row: self) }
            heartAX?.update()
            kids.insert(heartAX!, at: 0)
        }
        return kids
    }
    func pressHeart() {
        guard let table = superview as? IceTableView else { return }
        let r = table.row(for: self)
        if r >= 0 { table.coordinator?.toggleLike(row: r) }
    }
    /// The drawn heart as an accessibility button ("Like" / "Unlike"; press toggles), as LikeCell's NSButton was.
    final class HeartAX: NSAccessibilityElement {
        weak var row: IceRowView?
        @MainActor init(row: IceRowView) {
            self.row = row
            super.init()
            setAccessibilityParent(row)
            setAccessibilityRole(.button)
        }
        @MainActor func update() { setAccessibilityLabel(row?.heart == true ? "Unlike" : "Like") }
        override func accessibilityFrameInParentSpace() -> NSRect {
            MainActor.assumeIsolated {
                guard let row, let t = row.superview as? NSTableView else { return .zero }
                return IceRowView.heartRect(t, row: row) ?? .zero
            }
        }
        override func accessibilityPerformPress() -> Bool {
            MainActor.assumeIsolated { row?.pressHeart() }
            return true
        }
        override func isAccessibilityEnabled() -> Bool { true }
    }
    private static func tinted(_ img: NSImage?, _ c: NSColor) -> NSImage? {
        guard let img else { return nil }
        return NSImage(size: img.size, flipped: false) { r in
            img.draw(in: r)
            c.set()
            r.fill(using: .sourceAtop)
            return true
        }
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isEmphasized: Bool { get { false } set {} }
    override func drawBackground(in dirtyRect: NSRect) {
        NSTokens.bg.setFill(); bounds.fill()
        if playing { NSTokens.sign.withAlphaComponent(0.1).setFill(); bounds.fill(using: .sourceOver) }
        NSTokens.lineSoft.setFill()
        NSRect(x: 0, y: bounds.maxY - 1, width: bounds.width, height: 1).fill(using: .sourceOver)
    }
    override func drawSelection(in dirtyRect: NSRect) {
        NSTokens.bg.setFill(); bounds.fill()
        NSTokens.selection.setFill(); bounds.fill(using: .sourceOver)
        NSTokens.sign.setFill()
        NSRect(x: 0, y: 0, width: 2, height: bounds.height).fill()
    }
}

enum TextCell {
    static let bodyFont = Typo.nsBody(12.5)
    static let monoFont = Typo.nsMono(11.5)
    static let markFont = Typo.nsBody(9)
    static let playingFont = Typo.nsBody(12.5, weight: .medium)
    static let date: DateFormatter = { let f = DateFormatter(); f.dateFormat = "yyyy-MM-dd"; return f }()
}

/// [aklists] A table label that never measures its text for Auto Layout: cells place it by frame, one line high.
public final class FastLabel: NSTextField {
    public override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
    public override var allowsVibrancy: Bool { false }
    /// One text line's alignment rect (what constraints placed), vertically centred, `inset` from the left and right:
    /// convert with `frame(forAlignmentRect:)`.
    @MainActor public static func centered(in b: NSRect, inset: CGFloat, font: NSFont?) -> NSRect {
        let h = lineHeight(font ?? NSFont.systemFont(ofSize: 12.5))
        return NSRect(x: b.minX + inset, y: b.midY - h / 2, width: max(0, b.width - 2 * inset), height: h)
    }
    /// The height a one-line label of this font takes (what its intrinsic size was).
    @MainActor static var heights: [String: CGFloat] = [:]
    @MainActor public static func lineHeight(_ f: NSFont) -> CGFloat {
        if let h = heights[f.fontName + "\(f.pointSize)"] { return h }
        let probe = NSTextField(labelWithString: "Ag"); probe.font = f
        let h = probe.intrinsicContentSize.height
        heights[f.fontName + "\(f.pointSize)"] = h
        return h
    }
}

final class LikeCell: NSTableCellView {
    let button = NSButton()
    var onToggle: (() -> Void)?
    init(identifier: NSUserInterfaceItemIdentifier) {
        super.init(frame: .zero)
        self.identifier = identifier
        button.isBordered = false
        button.bezelStyle = .regularSquare
        button.imagePosition = .imageOnly
        button.title = ""   // [aklib] NSButton() is titled "Button": every tooltip / alignment query measured that text
        button.target = self
        button.action = #selector(toggle)
        addSubview(button)
    }
    required init?(coder: NSCoder) { fatalError() }
    override func layout() {   // [aklists] frames, no constraints (see TextCell)
        super.layout()
        button.frame = NSRect(x: (bounds.width - 20) / 2, y: (bounds.height - 20) / 2, width: 20, height: 20)
    }
    func configure(liked: Bool, onToggle: @escaping () -> Void) {
        self.onToggle = onToggle
        // [aklib] Only what changed: a tooltip set re-registers a tracking rect (alignment metrics of the button).
        guard liked != state else { return }
        state = liked
        button.image = liked ? Self.on : Self.off
        button.contentTintColor = liked ? NSTokens.like : NSTokens.faint.withAlphaComponent(0.6)
        button.toolTip = liked ? "Unlike" : "Like"
    }
    private var state: Bool?
    @objc func toggle() { onToggle?() }
    static let cfg = NSImage.SymbolConfiguration(pointSize: 10, weight: .semibold)
    static let on = NSImage(systemSymbolName: "heart.fill", accessibilityDescription: "Unlike")?.withSymbolConfiguration(cfg)
    static let off = NSImage(systemSymbolName: "heart", accessibilityDescription: "Like")?.withSymbolConfiguration(cfg)
}

final class IceHeaderView: NSTableHeaderView {
    override func draw(_ dirtyRect: NSRect) {
        NSTokens.panel.setFill(); bounds.fill()
        super.draw(dirtyRect)
        NSTokens.line.setFill()
        NSRect(x: 0, y: bounds.maxY - 1, width: bounds.width, height: 1).fill()
    }
}

final class IceHeaderCell: NSTableHeaderCell {
    override init(textCell: String) { super.init(textCell: textCell) }
    required init(coder: NSCoder) { super.init(coder: coder) }

    override func draw(withFrame cellFrame: NSRect, in controlView: NSView) {
        NSTokens.panel.setFill(); cellFrame.fill()
        NSTokens.line.withAlphaComponent(0.5).setFill()
        NSRect(x: cellFrame.maxX - 1, y: cellFrame.minY + 6, width: 1, height: cellFrame.height - 12).fill()
        drawInterior(withFrame: cellFrame, in: controlView)
    }

    /// Width the header title needs as drawn (uppercase, 10 pt label font, 1.2 kern).
    static func titleWidth(_ title: String) -> CGFloat {
        NSAttributedString(string: title.uppercased(), attributes: [.font: Typo.nsLabel(10), .kern: 1.2]).size().width.rounded(.up)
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

// MARK: - SummitMenu: the one way to make a menu (AppKit screens and the SwiftUI ones still left)

/// [menus] Menus are built when they open, from a snapshot of the state at that moment, never by a view update:
/// - AppKit views: return `SummitMenu.make(items())` from `menu(for:)`, or set `view.menu = SummitMenu.lazy { … }`
///   (filled in `menuNeedsUpdate`, i.e. at each open);
/// - buttons that pop a menu: `SummitMenu.popUp(items(), in: view)` / `SummitMenu.popUpAtMouse(items())`;
/// - SwiftUI views: `.summitContextMenu { items }` (an AppKit right-click catcher: the closure runs only on right-click).
/// Submenus (`.submenu`) are `LazyItemsMenu`s: made into NSMenuItems only when AppKit is about to show them.
/// Item images are cached per SF Symbol name. Nothing here observes SwiftUI state, so an open menu never rebuilds.
@MainActor public enum SummitMenu {
    public static func make(_ items: [TrackMenuItem]) -> NSMenu { TrackMenuItem.nsMenu(items) }

    /// A menu that rebuilds its items from `build` each time it opens (assign to `NSView.menu`, `NSPopUpButton.menu`…).
    public static func lazy(_ build: @escaping @MainActor () -> [TrackMenuItem]) -> NSMenu { RebuildOnOpenMenu(build) }

    public static func popUp(_ items: [TrackMenuItem], in view: NSView, at point: NSPoint? = nil) {
        let m = make(items)
        m.popUp(positioning: nil, at: point ?? NSPoint(x: 0, y: view.isFlipped ? view.bounds.maxY : 0), in: view)
    }

    public static func popUpAtMouse(_ items: [TrackMenuItem]) {
        make(items).popUp(positioning: nil, at: NSEvent.mouseLocation, in: nil)
    }
}

/// [menus] An NSMenu filled from a closure at every open (`menuNeedsUpdate`), and only then.
public final class RebuildOnOpenMenu: NSMenu, NSMenuDelegate {
    private let build: @MainActor () -> [TrackMenuItem]
    public init(_ build: @escaping @MainActor () -> [TrackMenuItem]) {
        self.build = build
        super.init(title: "")
        autoenablesItems = false
        delegate = self
    }
    required init(coder: NSCoder) { fatalError() }
    public func menuNeedsUpdate(_ menu: NSMenu) {
        MainActor.assumeIsolated {
            removeAllItems()
            for i in build() { addItem(TrackMenuItem.nsMenuItem(i)) }
        }
    }
}

public extension View {
    /// [menus] A right-click menu built only when the user right-clicks (AppKit), from `items` at that moment.
    /// Unlike `.contextMenu { … }`, nothing is evaluated when the view updates, hovers or scrolls.
    func summitContextMenu(_ items: @escaping @MainActor () -> [TrackMenuItem]) -> some View {
        overlay(SummitContextMenuCatcher(build: items))
    }
}

struct SummitContextMenuCatcher: NSViewRepresentable {
    let build: @MainActor () -> [TrackMenuItem]
    func makeNSView(context: Context) -> CatcherView { let v = CatcherView(); v.build = build; return v }
    func updateNSView(_ v: CatcherView, context: Context) { v.build = build }

    /// Takes only right-clicks (and ⌃-clicks); every other event passes through to the SwiftUI view under it.
    final class CatcherView: NSView {
        var build: (@MainActor () -> [TrackMenuItem])?
        override func hitTest(_ point: NSPoint) -> NSView? {
            guard let e = NSApp.currentEvent else { return nil }
            switch e.type {
            case .rightMouseDown, .rightMouseUp: return super.hitTest(point)
            case .leftMouseDown where e.modifierFlags.contains(.control): return super.hitTest(point)
            default: return nil
            }
        }
        override func menu(for event: NSEvent) -> NSMenu? {
            guard let build else { return nil }
            let items = build()
            return items.isEmpty ? nil : SummitMenu.make(items)
        }
        override func mouseDown(with e: NSEvent) {
            if e.modifierFlags.contains(.control), let m = menu(for: e) { NSMenu.popUpContextMenu(m, with: e, for: self) }
            else { super.mouseDown(with: e) }
        }
    }
}

/// [aklists] What the last TrackTable reload did (tests).
@MainActor public enum DiffProbe {
    public enum Kind: Equatable { case none, full, rows(Int), moved(Int, Int) }
    public static var last: Kind = .full
}

/// [akplaylists] A table's right-clicked-row ring (AppKit's contextual-menu highlight: 2 pt, the selected-content
/// blue) as the border of that row view's own layer: no table redisplay, no view added to the table (inserting one
/// re-tiles it). Removed when the menu stops tracking. (aklower's ContextRing does the same idea for Perform's browser.)
@MainActor public enum TableMenuRing {
    private static weak var row: NSTableRowView?
    private static var token: NSObjectProtocol?
    private static var ended: (() -> Void)?
    public static func show(_ table: NSTableView, row r: Int, menu: NSMenu?, ended e: @escaping () -> Void) {
        hide()
        ended = e
        guard let menu else { return }
        token = NotificationCenter.default.addObserver(forName: NSMenu.didEndTrackingNotification, object: menu, queue: nil) { _ in
            CFRunLoopPerformBlock(CFRunLoopGetMain(), CFRunLoopMode.commonModes.rawValue) { MainActor.assumeIsolated { hide() } }
            CFRunLoopWakeUp(CFRunLoopGetMain())
        }
        guard r >= 0, r < table.numberOfRows, let v = table.rowView(atRow: r, makeIfNecessary: false), let l = v.layer else { return }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        l.borderColor = NSColor.selectedContentBackgroundColor.cgColor
        l.borderWidth = 2
        CATransaction.commit()
        row = v
    }
    public static func hide() {
        if let t = token { NotificationCenter.default.removeObserver(t); token = nil }
        if let l = row?.layer { CATransaction.begin(); CATransaction.setDisableActions(true); l.borderWidth = 0; CATransaction.commit() }
        row = nil
        let e = ended; ended = nil; e?()
    }
}

/// [aklib] Column widths / order per table, saved in the fast-prefs suite when the user resizes or moves a column.
/// AppKit's own autosave wrote UserDefaults.standard on every `sizeToFit` (each layout at a new width, rows appearing
/// while scrolling, a first visit): every defaults observer in the app re-ran (~60 ms on a first Liked visit, frames
/// dropped mid-scroll). AppKit's saved layout is read once, when a table has no saved layout of its own yet.
@MainActor public enum TrackColumnPrefs {
    static let store = UserDefaults(suiteName: (Bundle.main.bundleIdentifier ?? "summit") + ".fastprefs") ?? .standard
    static var fitting = false
    static func key(_ name: String) -> String { "tracks.columns.\(name)" }

    static func attach(_ t: NSTableView, name: String) {
        if store.dictionary(forKey: key(name)) == nil {
            // Migration: AppKit's autosaved layout (standard defaults), read once, then never written again.
            t.autosaveName = "TrackTable.\(name)"
            t.autosaveTableColumns = true
            t.autosaveTableColumns = false
            t.autosaveName = nil
        } else {
            restore(t, name)
        }
        let save: @Sendable (Notification) -> Void = { [weak t] _ in
            MainActor.assumeIsolated { if let t, !fitting, !restoring { TrackColumnPrefs.save(t, name) } }
        }
        let notes = NoteObservers.of(t)   // [sw-bugs] freed with the table (a dictionary by address kept them all)
        notes.on(NSTableView.columnDidResizeNotification, object: t, save)
        notes.on(NSTableView.columnDidMoveNotification, object: t, save)
    }
    private static var restoring = false
    static func restore(_ t: NSTableView, _ name: String) {
        guard let d = store.dictionary(forKey: key(name)) else { return }
        restoring = true; defer { restoring = false }
        let widths = d["widths"] as? [String: Double] ?? [:]
        for (id, w) in widths { t.tableColumn(withIdentifier: .init(id))?.width = w }
        for (i, id) in (d["order"] as? [String] ?? []).enumerated() where i < t.numberOfColumns {
            let cur = t.column(withIdentifier: .init(id))
            if cur >= 0, cur != i { t.moveColumn(cur, toColumn: i) }
        }
    }
    /// Layouts written (tests: a layout pass writes none).
    static private(set) var saves = 0
    static func save(_ t: NSTableView, _ name: String) {
        saves += 1
        let cols = t.tableColumns
        store.set(["order": cols.map(\.identifier.rawValue),
                   "widths": Dictionary(uniqueKeysWithValues: cols.map { ($0.identifier.rawValue, Double($0.width)) })], forKey: key(name))
    }
}
