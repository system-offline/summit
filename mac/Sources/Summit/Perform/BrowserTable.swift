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
        case .key: return (52, 50, 64)   // ("10A" to "12B" whole)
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
    var selectionRows: PerformBrowserJob.SelectionRows? = nil   // [swlib]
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
    /// [swperf] Played-tonight marks changed; what Next ranks against (the rows' "why" tooltip).
    var playedRev = 0
    var next: PerformNextQuery?
    /// [tagui] The Tags column (hidden in narrow panes and while Shift match shows).
    var showTags = true
    /// Bitmask of currently playing decks so visible LOAD buttons immediately reflect Load Lock state.
    var playingMask = 0

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeNSView(context: Context) -> NSScrollView { Self.makeScroll(context.coordinator, self) }

    /// [aklower] The scroll view + table for a coordinator (the AppKit browser pane builds it without SwiftUI).
    @MainActor static func makeScroll(_ c: Coordinator, _ p: PerformBrowserTable) -> NSScrollView {
        wrap(makeTable(c), c, p)
    }
    /// [warmups] The two halves of `makeScroll` (a sliced build makes them in separate run-loop turns).
    @MainActor static func makeTable(_ c: Coordinator) -> PerformBrowserNSTable {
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
        table.columnAutoresizingStyle = .noColumnAutoresizing   // [r32] PerformFitScrollView shares the width out (AppKit did it first, twice, on every resize)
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
        // [r32] AppKit's autosave wrote every column on each change of width we made ourselves (a 2 ⇄ 4 switch: several
        // plists on the main thread, each waking every settings observer). Its old widths are read once; then only what
        // the user drags is kept (PerformColumnWeights).
        table.autosaveName = "Perform.Browser2"
        table.autosaveTableColumns = true
        table.autosaveTableColumns = false
        PerformColumnWeights.restoreFixed(table)
        return table
    }
    @MainActor static func wrap(_ table: PerformBrowserNSTable, _ c: Coordinator, _ p: PerformBrowserTable, update: Bool = true) -> NSScrollView {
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
        if update { c.update(p, force: true) }   // [warmups] else the caller's next slice does it
        FastRowPrefetch.attach(table) { [weak c] row in c?.cells(row) ?? [] }   // [aklower] rows ahead, prepared while idle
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
        /// [swlib] The rows of a few ids: compared straight through a long list (well under 1 ms at 100,000 songs), where making
        /// `rowsOf` for one selected song took 14 ms and dropping it 3 ms.
        private func find(_ ids: Set<String>) -> [Int] {
            guard rowOfCache == nil, rows.count > 2_000, ids.count <= 4 else { return ids.flatMap { rowsOf[$0] ?? [] } }
            return ids.flatMap { id in rows.indices.filter { rows[$0].id == id } }
        }
        var onSelectionChanged: (() -> Void)?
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
            if let c = table.tableColumn(withIdentifier: .init("artist")), c.isHidden != merge { c.isHidden = merge }   // [margins]
            if !p.shiftColumn { table.tableColumn(withIdentifier: .init("title"))?.minWidth = merge ? Self.mergedTitleMin : PerformBrowserColumn.title.width.1 }
            table.reloadData()
        }

        private let notes = NoteObservers()   // [sw-bugs] gone with the list
        init(_ p: PerformBrowserTable) {
            self.p = p
            super.init()
            notes.on(TrackBadges.changed, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.reconfigureRows() }   // Lighting: show badges changed
            }
            notes.on(TrackTagChips.changed, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.reloadTags() }   // [tagui]
            }
            notes.on(PracticeMode.changedNotification, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.reconfigureRows()
                    self?.table?.reloadData()
                }
            }
        }

        /// [tagui] Tags changed: redraw the visible rows' Tags cells.
        func reloadTags() { reconfigureRows() }   // [aklower] the chips are drawn by the rows

        func update(_ np: PerformBrowserTable, force: Bool) {
            let old = p
            p = np
            guard let table else { return }
            // [margins] Only what changes: setting a column's isHidden re-tiles the table even when unchanged (the
            // Artist line alone was 4 ms in Perform's first update).
            func hide(_ id: String, _ h: Bool) { if let c = table.tableColumn(withIdentifier: .init(id)), c.isHidden != h { c.isHidden = h } }
            hide("index", !np.showIndex)
            hide("shift", !np.shiftColumn)   // [shift-match]
            hide("genre", np.shiftColumn)    // room for Shift
            hide("time", np.shiftColumn)
            (table.enclosingScrollView as? PerformFitScrollView)?.tagsWanted = np.showTags && !np.shiftColumn   // [tagui]
            hide("artist", artistMerged)     // [fixperf] only when it's in Title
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
            let samePtr = !force && np.rows.count == rows.count && (np.rows.isEmpty || np.rows.withUnsafeBufferPointer { a in rows.withUnsafeBufferPointer { b in a.baseAddress == b.baseAddress } })
            let rowsChanged = force || (!samePtr && np.rows != rows)
            if rowsChanged {
                rows = np.rows
                table.reloadData()
            } else if np.match != lastMatch || np.onDeck != lastDeck || old.genres.count != np.genres.count || old.shift != np.shift
                        || old.pairsRev != np.pairsRev || old.playedRev != np.playedRev || old.next?.refID != np.next?.refID {
                // [aklower] Text is drawn by the row views: re-configure them; only the Shift cells are views.
                reconfigureRows()
                if old.shift != np.shift, let sc = table.tableColumns.firstIndex(where: { $0.identifier.rawValue == "shift" }) {
                    let vis = table.rows(in: table.visibleRect)
                    if vis.length > 0 {
                        table.reloadData(forRowIndexes: IndexSet(integersIn: vis.location..<min(vis.location + vis.length + 1, rows.count)), columnIndexes: [sc])
                    }
                }
            }
            lastMatch = np.match
            lastDeck = np.onDeck
            if old.playingMask != np.playingMask, !rowsChanged, let col = table.tableColumns.firstIndex(where: { $0.identifier.rawValue == PerformBrowserColumn.load.rawValue }) {
                table.enumerateAvailableRowViews { rowView, _ in
                    (rowView.view(atColumn: col) as? PerformLoadButtonsCell)?.needsDisplay = true
                }
            }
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
            // [swlib] Where they are came with the rows (`selectionRows`): `rowsOf` walks every row, on the main thread.
            let isTracking = (table as? PerformBrowserNSTable)?.isTrackingMouse == true
            if rowsChanged || !isTracking {
                let currentIDs = Set(table.selectedRowIndexes.compactMap { rows.indices.contains($0) ? rows[$0].id : nil })
                if rowsChanged || currentIDs != np.selection {
                    let sel = np.selection.isEmpty ? IndexSet() : np.selectionRows.flatMap { $0.ids == np.selection ? IndexSet($0.rows) : nil }
                        ?? IndexSet(find(np.selection))
                    if sel != table.selectedRowIndexes { applying = true; table.selectRowIndexes(sel, byExtendingSelection: false); applying = false }
                }
            }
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

        /// [aklower] A column edge dragged by the user: its share is kept (PerformColumnWeights).
        func tableViewColumnDidResize(_ n: Notification) {
            guard let t = table, let hv = t.headerView, hv.resizedColumn >= 0 else { return }
            PerformColumnWeights.noteUserResize(t)
        }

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
            if col == .tags { return nil }   // [tagui] drawn by the row view (FastRowView) with the other text
            if col == .load {
                let id = NSUserInterfaceItemIdentifier("load")
                let v = (tv.makeView(withIdentifier: id, owner: nil) as? PerformLoadButtonsCell) ?? PerformLoadButtonsCell()
                v.identifier = id
                v.configure(decks: p.decks) { [weak self] d in self?.p.onLoad(t, d) }
                if row == 0 { v.anchorButtons() }   // [aklower] UI tests: br.load.<deck>
                return v
            }
            return nil   // [aklower] text columns: drawn by the row view (FastRowView), no cell view
        }

        /// [aklower] The row's text columns, drawn in one pass by its row view.
        static let numFont = NSFont.monospacedDigitSystemFont(ofSize: 12, weight: .regular)
        static let textFont = NSFont.systemFont(ofSize: 12.5, weight: .regular)
        static let titleFont = NSFont.systemFont(ofSize: 12.5, weight: .medium)
        func cells(_ row: Int) -> [FastRowView.Cell] {
            guard row < rows.count else { return [] }
            let t = rows[row]
            var out: [FastRowView.Cell] = []
            out.reserveCapacity(7)
            func add(_ col: PerformBrowserColumn, _ text: String, _ color: NSColor, badge: FastRowView.Cell.Badge? = nil,
                     trailing: [NSImage] = [], tip: String? = nil) {
                out.append(.init(column: .init(col.rawValue), text: text, font: col.numeric ? Self.numFont : col == .title ? Self.titleFont : Self.textFont,
                                 color: color, right: col.numeric, badge: badge, trailing: trailing, tip: tip))
            }
            if p.showIndex { add(.index, "\(row + 1)", NSTokens.muted) }
            let title = artistMerged && !t.artist.isEmpty ? "\(t.title)  ·  \(t.artist)" : t.title
            var badge: FastRowView.Cell.Badge?
            if let d = p.onDeck.firstIndex(of: t.id) { badge = .init(text: performDeckLetter(d), fill: NSColor(performDeckColor(d)), ink: NSColor(Tokens.ink)) }
            var marks: [NSImage] = []
            if TrackBadges.hasLights(t.id) { marks += Self.mark("lights") { TrackBadges.lightsSuffix() } }   // Lighting: has a light show
            if let b = TrackBadges.stems(t.id) { marks += Self.mark("stems \(b)") { TrackBadges.stemsSuffix(b) } }   // Stems: cached / preparing
            if let b = TrackBadges.pair(t.id) { marks += Self.mark("pair \(b)") { TrackBadges.pairSuffix(b) } }   // [library] pairs with a loaded track
            let played = PerformPlayed.shared.at[t.id] != nil   // [swperf] heard tonight: dimmed, with a tick
            if played { marks.insert(contentsOf: Self.playedMark, at: 0) }
            add(.title, title, played ? NSTokens.muted : NSTokens.text, badge: badge, trailing: marks, tip: ([title] + [PerformPlayed.shared.tip(t.id), nextWhy(t)].compactMap { $0 }).joined(separator: "\n"))   // a cut-off title shows in full on hover
            if !artistMerged { add(.artist, t.artist, NSTokens.muted) }
            let practice = PracticeMode.shared.enabled
            add(.bpm, practice ? PracticeMode.placeholder : (t.bpm.map(String.init) ?? "—"), !practice && bpmOK(t) ? NSColor(Tokens.green) : NSTokens.muted)
            add(.key, t.key ?? "—", keyOK(t) ? NSColor(Tokens.green) : shiftHit(t) != nil ? PerformShiftColor.ns : NSTokens.muted, tip: shiftTip(t))
            if !p.shiftColumn {
                add(.genre, p.genres[t.id] ?? "", NSTokens.muted)   // [swperf] muted: faint was under 4.5:1 on tinted rows
                add(.time, t.durationText, NSTokens.muted)
            }
            if p.showTags {   // [tagui] chips: coloured dots + names, as TagChipsCell drew them
                let chips = TrackTagChips.chips(t.id)
                if !chips.isEmpty {
                    out.append(.init(column: .init(PerformBrowserColumn.tags.rawValue), text: "", font: TrackTagChips.font, color: NSTokens.muted,
                                     tip: chips.map(\.name).joined(separator: ", "), textInset: 0,
                                     attributed: TrackTagChips.attributed(chips), centredBox: FastLabel.lineHeight(TrackTagChips.font)))
                }
            }
            return out
        }
        /// [swperf] Why Next lists this track.
        private func nextWhy(_ t: Track) -> String? {
            guard let q = p.next else { return nil }
            return PerformNextRank.fit(t, q, PerformNextRank.ref(q.refID, q.tags)).map(PerfNextS.why)
        }
        static let playedMark: [NSImage] = {
            let c = NSImage.SymbolConfiguration(pointSize: 9.5, weight: .semibold).applying(.init(paletteColors: [NSTokens.muted]))
            return [NSImage(systemSymbolName: "checkmark", accessibilityDescription: "Played tonight")?.withSymbolConfiguration(c)].compactMap { $0 }
        }()
        /// The marks' symbol images, made once per kind (not per row).
        private static var marks: [String: [NSImage]] = [:]
        static func mark(_ key: String, _ make: () -> NSAttributedString) -> [NSImage] {
            if let m = marks[key] { return m }
            let m = images(make()); marks[key] = m; return m
        }
        static func images(_ a: NSAttributedString) -> [NSImage] {
            var out: [NSImage] = []
            a.enumerateAttribute(.attachment, in: NSRange(location: 0, length: a.length)) { v, _, _ in
                if let img = (v as? NSTextAttachment)?.image { out.append(img) }
            }
            return out
        }

        func tableView(_ tv: NSTableView, rowViewForRow row: Int) -> NSTableRowView? {
            let v = (tv.makeView(withIdentifier: .init("row"), owner: nil) as? PerformBrowserRowView) ?? PerformBrowserRowView()
            v.identifier = .init("row")
            configure(v, row)
            return v
        }

        private func configure(_ v: PerformBrowserRowView, _ row: Int) {
            v.match = !PracticeMode.shared.enabled && row < rows.count && bpmOK(rows[row]) && keyOK(rows[row])
            // [shift-match] Lilac when it fits once shifted (and isn't already a plain match); the tooltip says why.
            v.shift = !v.match && row < rows.count && shiftHit(rows[row]) != nil
            v.rowTip = row < rows.count ? shiftTip(rows[row]) : nil
            v.cells = cells(row)
        }
        /// Every row view the table holds, re-configured (deck match, badges, genres changed: no reload).
        func reconfigureRows() {
            table?.enumerateAvailableRowViews { rv, row in
                if let rv = rv as? PerformBrowserRowView, row >= 0, row < rows.count { configure(rv, row) }
            }
        }

        func tableView(_ tv: NSTableView, typeSelectStringFor tc: NSTableColumn?, row: Int) -> String? {
            tc?.identifier.rawValue == "title" ? rows[row].title : nil
        }

        func tableViewSelectionDidChange(_ n: Notification) {
            guard !applying, let table else { return }
            onSelectionChanged?()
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

        func activateRow(_ r: Int) {
            guard let table, r >= 0, r < rows.count else { return }
            if !table.selectedRowIndexes.contains(r) {
                table.selectRowIndexes(IndexSet(integer: r), byExtendingSelection: false)
            }
            p.onActivate(rows[r])
        }

        @objc func doubleClicked(_ sender: Any?) {
            guard let table else { return }
            activateRow(table.clickedRow)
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
            if op == .on, TrackTable.pairDropAllowed(info), rows.indices.contains(row) { return .copy }   // [library] ⌥-drop = pair
            guard p.acceptsDrops, !TrackDrag.ids(from: info.draggingPasteboard).isEmpty else { return [] }
            let fromSelf = (info.draggingSource as? NSTableView) === tv
            if fromSelf && !p.reorderable { return [] }
            if !fromSelf, p.sort.column != nil { tv.setDropRow(-1, dropOperation: .on) }   // sorted: no place to point at, they go to the end
            else if op == .on { tv.setDropRow(row, dropOperation: .above) }
            return fromSelf ? .move : .copy
        }

        func tableView(_ tv: NSTableView, acceptDrop info: NSDraggingInfo, row: Int, dropOperation: NSTableView.DropOperation) -> Bool {
            let ids = TrackDrag.ids(from: info.draggingPasteboard)
            guard !ids.isEmpty else { return false }
            if dropOperation == .on, TrackTable.pairDropAllowed(info), rows.indices.contains(row), ids[0] != rows[row].id {   // [library]
                TrackTable.onPairDrop?(ids[0], rows[row].id)
                return true
            }
            if (info.draggingSource as? NSTableView) === tv, let from = dragRows {
                p.onReorder(from, row)
            } else {
                p.onDropIDs(ids, row < 0 || p.sort.column != nil ? rows.count : row)
            }
            return true
        }

        // MARK: menu

        func canShowMenu(forRow r: Int) -> Bool {
            guard let table else { return false }
            if r >= 0 && r < rows.count { return true }
            return !table.selectedRowIndexes.isEmpty || !p.selection.isEmpty
        }

        /// The context menu's items for the clicked row (or the selection when it holds the clicked row / no row).
        func menuItems() -> [TrackMenuItem] {
            guard let table else { ContextRing.hide(); return [] }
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
            guard !ids.isEmpty else { ContextRing.hide(); return [] }
            let built = p.menu(ids)
            if built.isEmpty { ContextRing.hide() }
            return built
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
        let r = row(at: convert(event.locationInWindow, from: nil))
        guard let m = menu, coordinator?.canShowMenu(forRow: r) == true else {
            menuRow = -1
            ContextRing.hide()
            return nil
        }
        menuRow = r
        if Self.nativeRing { return super.menu(for: event) }
        ContextRing.show(self, row: menuRow, menu: m) { [weak self] in self?.menuRow = -1 }
        return m
    }

    /// The rows draw their own text, so a press lands on the row view, which takes no focus: after a search the keys stayed
    /// in the search field.
    var isTrackingMouse = false
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) {
        menuRow = -1
        if let w = window, w.firstResponder !== self { w.makeFirstResponder(self) }
        let p = convert(e.locationInWindow, from: nil), r = row(at: p), c = column(at: p)
        if r >= 0, c >= 0, !e.modifierFlags.contains(.control),
           let v = view(atColumn: c, row: r, makeIfNecessary: false) as? PerformLoadButtonsCell, v.track(e) { return }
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

    override func keyDown(with e: NSEvent) {
        switch e.keyCode {
        case 36, 76: MainActor.assumeIsolated { coordinator?.activateSelection() }
        case 51, 117: MainActor.assumeIsolated { coordinator?.deleteSelection() }
        default: super.keyDown(with: e)
        }
    }

    override func cancelOperation(_ sender: Any?) { deselectAll(nil) }

    /// [aklower] Columns resized / hidden / moved: the row views re-lay their text (no reload).
    private var columnsKey: [CGFloat] = []
    override func tile() {
        super.tile()
        var k: [CGFloat] = []
        for c in tableColumns where !c.isHidden { k.append(CGFloat(c.identifier.rawValue.hashValue % 9973)); k.append(c.width) }
        if k != columnsKey { columnsKey = k; FastRowView.invalidate(self) }
    }

    // [aklower] No drawBackground(inClipRect:) override: with one, AppKit CPU-paints every strip a scroll uncovers into
    // the table's layer (CABackingStoreUpdate). `backgroundColor` (NSTokens.bg) gives the same look as a layer colour.
}

final class PerformBrowserRowView: FastRowView {
    var match = false { didSet { if match != oldValue { needsDisplay = true } } }
    var shift = false { didSet { if shift != oldValue { needsDisplay = true } } }   // [shift-match]
    override func drawBackground(in dirtyRect: NSRect) {
        NSTokens.bg.setFill()
        bounds.fill()
        if match {
            NSColor(Tokens.green.opacity(0.07)).setFill()
            bounds.fill(using: .sourceOver)
        } else if shift {
            NSColor(PerformShiftColor.color.opacity(0.08)).setFill()
            bounds.fill(using: .sourceOver)
        }
        NSTokens.lineSoft.setFill()
        NSRect(x: 0, y: bounds.maxY - 1, width: bounds.width, height: 1).fill(using: .sourceOver)
    }
    override func drawSelection(in dirtyRect: NSRect) {
        NSTokens.bg.setFill()
        bounds.fill()
        NSTokens.selection.setFill()
        bounds.fill(using: .sourceOver)
        NSTokens.sign.setFill()
        NSRect(x: 0, y: 0, width: 2, height: bounds.height).fill()
    }
    override var isEmphasized: Bool { get { false } set {} }
    /// [aklower] Every pixel is painted (background or selection): an opaque layer the compositor doesn't blend.
    override var isOpaque: Bool { true }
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
/// [aklower] One view drawing its buttons (no NSButton + layer per letter: 4 views and 4 layers fewer per row a
/// scroll brings on screen); a click on a letter loads, each letter has its tooltip.
final class PerformLoadButtonsCell: NSTableCellView {
    private var onLoad: ((Int) -> Void)?
    private var decks = 2
    private var pressed = -1
    static let font = NSFont.systemFont(ofSize: 10, weight: .bold)

    override init(frame: NSRect) {
        super.init(frame: frame)
        setAccessibilityRole(.group)
    }
    required init?(coder: NSCoder) { fatalError() }

    func configure(decks: Int, _ load: @escaping (Int) -> Void) {
        onLoad = load
        if decks != self.decks { self.decks = decks; setFrameSize(frame.size); needsDisplay = true; tipsFor = .zero; needsLayout = true; axButtons = nil }
    }

    /// [r36] As wide as its buttons, always: the table gave the cells on screen the old count's width until a scroll, and
    /// clicks beyond it missed the new letters.
    override func setFrameSize(_ s: NSSize) { super.setFrameSize(NSSize(width: Self.width(decks), height: s.height)) }

    /// The first row's cell names its buttons for UI tests ("br.load.0" … "br.load.5": deck A … F).
    func anchorButtons() {
        for k in 0..<PerformModel.maxDecks {
            uiAnchor("br.load.\(k)") { [weak self] in
                guard let self, k < self.decks else { return .zero }
                return self.buttonRect(k)
            }
        }
    }

    // Accessibility: each drawn letter is a button ("Load onto deck A"; press loads), its letter a static text.
    private var axButtons: [LoadAXButton]?
    override func accessibilityChildren() -> [Any]? {
        if axButtons == nil { axButtons = (0..<decks).map { LoadAXButton(cell: self, deck: $0) } }
        return axButtons
    }
    override func isAccessibilityElement() -> Bool { false }
    fileprivate func press(_ k: Int) { onLoad?(k) }

    final class LoadAXButton: NSAccessibilityElement {
        weak var cell: PerformLoadButtonsCell?
        let deck: Int
        let text = NSAccessibilityElement()
        @MainActor init(cell: PerformLoadButtonsCell, deck: Int) {
            self.cell = cell; self.deck = deck
            super.init()
            setAccessibilityParent(cell)
            setAccessibilityRole(.button)
            setAccessibilityLabel(PerfS.loadOnHelp(deck))
            setAccessibilityTitle(performDeckLetter(deck))
            text.setAccessibilityRole(.staticText)
            text.setAccessibilityValue(performDeckLetter(deck))
            text.setAccessibilityParent(self)
        }
        override func accessibilityFrameInParentSpace() -> NSRect {
            MainActor.assumeIsolated { cell?.buttonRect(deck) ?? .zero }
        }
        override func accessibilityChildren() -> [Any]? {
            // The letter's box (for overlap checks), in this button's space.
            MainActor.assumeIsolated {
                guard let cell else { return [] }
                let f = PerformLoadButtonsCell.font
                let w = (performDeckLetter(deck) as NSString).size(withAttributes: [.font: f]).width
                let r = cell.buttonRect(deck)
                let h = (f.ascender - f.descender).rounded(.up)
                text.setAccessibilityFrameInParentSpace(NSRect(x: (r.width - w) / 2, y: (r.height - h) / 2, width: w, height: h))
                return [text]
            }
        }
        override func accessibilityPerformPress() -> Bool {
            MainActor.assumeIsolated { cell?.press(deck) }
            return true
        }
    }


    static func width(_ decks: Int) -> CGFloat { 6 + CGFloat(decks) * 24 + 8 }

    func buttonRect(_ k: Int) -> NSRect { NSRect(x: 6 + CGFloat(k) * 24, y: ((bounds.height - 18) / 2).rounded(.down), width: 20, height: 18) }

    override var isFlipped: Bool { true }

    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        let m = PerformModel.shared
        for k in 0..<min(decks, PerformModel.maxDecks) {
            let r = buttonRect(k)
            let c = NSColor(performDeckColor(k))
            let locked = m.decks[k].playing
            if k == pressed && !locked {
                c.withAlphaComponent(0.25).setFill()
                r.fill()
            } else if locked {
                NSColor(Tokens.tint(0.04)).setFill()
                r.fill()
            }
            // Sharp 0px square outline: dimmed with top accent bar while ON AIR (Load Lock active).
            ctx.setFillColor((locked ? NSTokens.faint.withAlphaComponent(0.32) : c.withAlphaComponent(0.45)).cgColor)
            ctx.addRect(r)
            ctx.addRect(r.insetBy(dx: 1, dy: 1))
            ctx.fillPath(using: .evenOdd)
            if locked {
                ctx.setFillColor(c.withAlphaComponent(0.75).cgColor)
                ctx.fill(CGRect(x: r.minX, y: r.minY, width: r.width, height: 2))
            }
            let textColor = locked ? NSTokens.faint.withAlphaComponent(0.55) : c
            let line = RowTextCache.shared.line(performDeckLetter(k), font: Self.font, color: textColor.cgColor, width: nil)
            let w = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
            let x = r.minX + (r.width - w) / 2
            let base = r.minY + Self.baseline
            ctx.saveGState()
            ctx.textMatrix = .identity
            ctx.translateBy(x: x, y: base)
            ctx.scaleBy(x: 1, y: -1)
            ctx.textPosition = .zero
            CTLineDraw(line, ctx)
            ctx.restoreGState()
        }
    }
    /// The letter's baseline from the button's top (NSButton's centred title).
    nonisolated(unsafe) static var baseline: CGFloat = 12.5

    private func hit(_ e: NSEvent) -> Int {
        let p = convert(e.locationInWindow, from: nil)
        for k in 0..<decks where buttonRect(k).contains(p) { return k }
        return -1
    }
    /// A press on a letter, followed to its release: loads when it comes up on the same letter. False: not on a letter.
    /// (The table calls it: AppKit gives a table's own cell view no mouse events, the table takes them.)
    func track(_ e: NSEvent) -> Bool {
        let k = hit(e)
        guard k >= 0 else { return false }
        pressed = k; needsDisplay = true
        var on = true
        while let n = window?.nextEvent(matching: [.leftMouseDragged, .leftMouseUp]) {
            on = hit(n) == k
            if pressed != (on ? k : -1) { pressed = on ? k : -1; needsDisplay = true }
            if n.type == .leftMouseUp { break }
        }
        pressed = -1; needsDisplay = true
        if on { onLoad?(k) }
        return true
    }

    private var tipsFor: CGSize = .zero
    override func layout() {
        super.layout()
        if tipsFor != bounds.size {
            tipsFor = bounds.size
            removeAllToolTips()
            for k in 0..<decks { addTip(buttonRect(k)) }
        }
    }
}

extension PerformLoadButtonsCell: NSViewToolTipOwner {
    func view(_ view: NSView, stringForToolTip tag: NSView.ToolTipTag, point: NSPoint, userData data: UnsafeMutableRawPointer?) -> String {
        for k in 0..<decks where buttonRect(k).contains(point) { return MainActor.assumeIsolated { PerfS.loadOnHelp(k) } }
        return ""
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
        if let tc = t.tableColumn(withIdentifier: .init(PerformBrowserColumn.tags.rawValue)), tc.isHidden != (!tagsWanted || w < 860) {
            tc.isHidden = !tagsWanted || w < 860   // [tagui] Tags go first ([margins] only when it changes: a set re-tiles)
        }
        let c = MainActor.assumeIsolated { (t as? PerformBrowserNSTable)?.coordinator }
        MainActor.assumeIsolated { c?.fitColumns(width: w) }   // [fixperf]
        let visible = t.tableColumns.filter { !$0.isHidden }
        let total = visible.reduce(0) { $0 + $1.width }
        let key = visible.map(\.identifier.rawValue).joined(separator: ",")
        if abs(w - lastWidth) > 0.5 || abs(total - w) > 1 || key != lastColumns {
            lastWidth = w; lastColumns = key
            if MainActor.assumeIsolated({ c?.p.shiftColumn ?? false }) {   // Shift match fits its own way
                t.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
                t.sizeToFit()
                t.columnAutoresizingStyle = .noColumnAutoresizing
            }
            else { Self.distribute(t, width: w) }
        }
    }
    private var lastColumns = ""

    /// [aklower] The flexible columns (Title, Artist, Genre, Tags) share the width left by the fixed ones in proportion
    /// to their weights (the defaults 220 : 150 : 96 : 150, or the user's last drag), each at least its minimum; Title
    /// takes the rounding. Never from saved widths: the browser's autosaved widths are shared with Lighting's narrow
    /// browser (and a pane built narrow) and left Title at its minimum with Artist taking everything.
    @MainActor static func distribute(_ t: NSTableView, width w: CGFloat) {
        let flexIDs: [PerformBrowserColumn] = [.title, .artist, .genre, .tags]
        let visible = t.tableColumns.filter { !$0.isHidden }
        let flex = visible.filter { c in flexIDs.contains { $0.rawValue == c.identifier.rawValue } }
        guard !flex.isEmpty else { return }
        let fixed = visible.filter { !flex.contains($0) }.reduce(0) { $0 + $1.width }
        let pool = max(0, w - fixed)
        let weights = flex.map { PerformColumnWeights.weight($0.identifier.rawValue) }
        let sum = max(1, weights.reduce(0, +))
        var widths = zip(flex, weights).map { c, wt in max(c.minWidth, (pool * wt / sum).rounded(.down)) }
        // Mins pushed the total over: take the excess back from the widest above their minimums.
        var over = widths.reduce(0, +) - pool
        while over > 0.5 {
            guard let i = widths.indices.filter({ widths[$0] > flex[$0].minWidth + 0.5 }).max(by: { widths[$0] < widths[$1] }) else { break }
            let take = min(over, widths[i] - flex[i].minWidth)
            widths[i] -= take; over -= take
        }
        // Rounding: Title (else the first) takes what's left.
        let rest = pool - widths.reduce(0, +)
        if rest > 0, let ti = flex.firstIndex(where: { $0.identifier.rawValue == "title" }) ?? flex.indices.first { widths[ti] += rest }
        for (c, wv) in zip(flex, widths) where abs(c.width - wv) > 0.25 { c.width = wv }
    }
}

/// [aklower] Weights of the browser's flexible columns: the defaults, or the shares the user dragged them to.
@MainActor enum PerformColumnWeights {
    static let key = "perform.colWeights"
    static let defaults: [String: CGFloat] = ["title": 220, "artist": 150, "genre": 96, "tags": 150]
    private static var cache: [String: CGFloat]?
    static func weight(_ id: String) -> CGFloat {
        if cache == nil { cache = (FastPrefs.store.dictionary(forKey: key) as? [String: Double]).map { $0.mapValues { CGFloat($0) } } ?? [:] }
        return cache?[id] ?? defaults[id] ?? 100
    }
    /// The user dragged a column edge: the flexible columns' widths become the weights.
    static func noteUserResize(_ t: NSTableView) {
        var w = cache ?? [:]
        for c in t.tableColumns where !c.isHidden && defaults[c.identifier.rawValue] != nil { w[c.identifier.rawValue] = c.width }
        cache = w
        FastPrefs.store.set(w.mapValues { Double($0) }, forKey: key)
        var f: [String: Double] = [:]
        for c in t.tableColumns where defaults[c.identifier.rawValue] == nil && !["load", "shift"].contains(c.identifier.rawValue) { f[c.identifier.rawValue] = c.width }
        FastPrefs.store.set(f, forKey: fixedKey)
    }
    static let fixedKey = "perform.colFixed"
    /// The other columns (BPM, Key, Time…) at the widths the user left them.
    static func restoreFixed(_ t: NSTableView) {
        for (id, w) in (FastPrefs.store.dictionary(forKey: fixedKey) as? [String: Double]) ?? [:] { t.tableColumn(withIdentifier: .init(id))?.width = w }
    }
    static func reset() { cache = nil }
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
