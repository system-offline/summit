import AppKit
import SummitKit
import SwiftUI
import Testing
@testable import Summit
@testable import SummitUI

@Suite(.serialized)
@MainActor
struct PlaylistRowSelectionTests {
    private static func makeTracks() -> [Track] {
        [
            Track(id: "t0", artist: "Artist 0", title: "Track 0", dur: 180, bpm: 124, key: "8A"),
            Track(id: "t1", artist: "Artist 1", title: "Track 1", dur: 180, bpm: 126, key: "8A"),
            Track(id: "t2", artist: "Artist 2", title: "Track 2", dur: 180, bpm: 128, key: "9A"),
        ]
    }

    private static func makeWindow(content: NSView) -> NSWindow {
        _ = NSApplication.shared
        let rect = NSRect(x: 0, y: 0, width: 800, height: 400)
        content.frame = rect
        let w = NSWindow(contentRect: rect, styleMask: [.titled], backing: .buffered, defer: false)
        w.isReleasedWhenClosed = false
        w.contentView = content
        content.layoutSubtreeIfNeeded()
        return w
    }

    /// Runs `NSApp.postEvent` + `mouseDown` inside a nested run loop so AppKit's internal
    /// `CFRunLoopStop` does not stop swift-testing's outer `CFRunLoopRun` (see `UIQAEvents.nested`).
    private static func runInNestedLoop(_ body: @escaping @MainActor () -> Void) {
        var done = false
        CFRunLoopPerformBlock(CFRunLoopGetMain(), CFRunLoopMode.defaultMode.rawValue) {
            MainActor.assumeIsolated {
                body()
                done = true
            }
        }
        CFRunLoopWakeUp(CFRunLoopGetMain())
        while !done { _ = CFRunLoopRunInMode(.defaultMode, 0.01, true) }
    }

    private static func pointInWindow(of table: NSTableView, row: Int, x: CGFloat = 120) -> NSPoint {
        let r = table.rect(ofRow: row)
        return table.convert(NSPoint(x: x, y: r.midY), to: nil)
    }

    private static func mouseEvent(_ type: NSEvent.EventType, window: NSWindow, location: NSPoint,
                                   modifiers: NSEvent.ModifierFlags = [], clickCount: Int = 1) -> NSEvent {
        NSEvent.mouseEvent(
            with: type,
            location: location,
            modifierFlags: modifiers,
            timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber,
            context: nil,
            eventNumber: 1,
            clickCount: clickCount,
            pressure: type == .leftMouseUp ? 0 : 1
        )!
    }

    private static func makePerformTable(rows: [Track], selection: Binding<Set<String>>,
                                         sort: Binding<PerformBrowserSort>) -> PerformBrowserTable {
        PerformBrowserTable(
            rows: rows,
            showIndex: true,
            reorderable: true,
            acceptsDrops: true,
            selection: selection,
            sort: sort,
            match: nil,
            onDeck: [nil, nil],
            genres: [:],
            onActivate: { _ in },
            onLoad: { _, _ in },
            onReorder: { _, _ in },
            onDropIDs: { _, _ in },
            onDelete: { _ in },
            menu: { _ in [] }
        )
    }

    @Test func allFiveTablesAcceptFirstMouse() {
        #expect(PerformBrowserNSTable().acceptsFirstMouse(for: nil))
        #expect(LightShowsTableView().acceptsFirstMouse(for: nil))
        #expect(PLTreeTable().acceptsFirstMouse(for: nil))
        #expect(SidebarTable().acceptsFirstMouse(for: nil))
        let ctrl = TrackTableController(TrackTableSpec(tracks: Self.makeTracks()))
        #expect(ctrl.tableView.acceptsFirstMouse(for: nil))
    }

    @Test func performBrowserSelectsBeforeTrackingAndBlocksMidClickRevert() {
        let rows = Self.makeTracks()
        var selection: Set<String> = ["t0"]
        var sort = PerformBrowserSort(column: nil, ascending: true)
        let selBinding = Binding(get: { selection }, set: { selection = $0 })
        let sortBinding = Binding(get: { sort }, set: { sort = $0 })

        let p = Self.makePerformTable(rows: rows, selection: selBinding, sort: sortBinding)
        let coord = PerformBrowserTable.Coordinator(p)
        let scroll = PerformBrowserTable.makeScroll(coord, p)
        let table = scroll.documentView as! PerformBrowserNSTable
        let w = Self.makeWindow(content: scroll)
        defer { w.close() }
        table.layoutSubtreeIfNeeded()
        #expect(table.selectedRowIndexes == IndexSet(integer: 0))

        // Mid-click refresh while isTrackingMouse is true must not revert selection to prior song.
        table.selectRowIndexes(IndexSet(integer: 1), byExtendingSelection: false)
        table.isTrackingMouse = true
        selection = ["t0"]
        coord.update(Self.makePerformTable(rows: rows, selection: selBinding, sort: sortBinding), force: false)
        #expect(table.selectedRowIndexes == IndexSet(integer: 1))
        table.isTrackingMouse = false

        // Reset to row 0, then verify plain mouseDown selects row 2 BEFORE entering super.mouseDown tracking.
        selection = ["t0"]
        coord.update(Self.makePerformTable(rows: rows, selection: selBinding, sort: sortBinding), force: false)
        #expect(table.selectedRowIndexes == IndexSet(integer: 0))

        var sawPreTrackingSelect = false
        let obs = NotificationCenter.default.addObserver(
            forName: NSTableView.selectionDidChangeNotification,
            object: table,
            queue: nil
        ) { _ in
            MainActor.assumeIsolated {
                if table.selectedRowIndexes == IndexSet(integer: 2) && !table.isTrackingMouse {
                    sawPreTrackingSelect = true
                }
            }
        }
        defer { NotificationCenter.default.removeObserver(obs) }

        let p2 = Self.pointInWindow(of: table, row: 2)
        Self.runInNestedLoop {
            NSApp.postEvent(Self.mouseEvent(.leftMouseUp, window: w, location: p2), atStart: false)
            table.mouseDown(with: Self.mouseEvent(.leftMouseDown, window: w, location: p2))
        }
        #expect(sawPreTrackingSelect)
        #expect(table.selectedRowIndexes == IndexSet(integer: 2))
        #expect(selection == ["t2"])

        // Already-selected multi-selection must not collapse on mouseDown of one of its rows.
        table.selectRowIndexes(IndexSet([0, 2]), byExtendingSelection: false)
        var sawCollapseWhileNotTracking = false
        let obs2 = NotificationCenter.default.addObserver(
            forName: NSTableView.selectionDidChangeNotification,
            object: table,
            queue: nil
        ) { _ in
            MainActor.assumeIsolated {
                if !table.isTrackingMouse && table.selectedRowIndexes != IndexSet([0, 2]) {
                    sawCollapseWhileNotTracking = true
                }
            }
        }
        defer { NotificationCenter.default.removeObserver(obs2) }

        let p0 = Self.pointInWindow(of: table, row: 0)
        Self.runInNestedLoop {
            NSApp.postEvent(Self.mouseEvent(.leftMouseUp, window: w, location: p0), atStart: false)
            table.mouseDown(with: Self.mouseEvent(.leftMouseDown, window: w, location: p0))
        }
        #expect(!sawCollapseWhileNotTracking)

        // Command-clicking an unselected row must not trigger the pre-tracking guard.
        table.selectRowIndexes(IndexSet([0, 2]), byExtendingSelection: false)
        var sawPreTrackingChange = false
        let obs3 = NotificationCenter.default.addObserver(
            forName: NSTableView.selectionDidChangeNotification,
            object: table,
            queue: nil
        ) { _ in
            MainActor.assumeIsolated {
                if !table.isTrackingMouse {
                    sawPreTrackingChange = true
                }
            }
        }
        defer { NotificationCenter.default.removeObserver(obs3) }

        let p1 = Self.pointInWindow(of: table, row: 1)
        Self.runInNestedLoop {
            NSApp.postEvent(Self.mouseEvent(.leftMouseUp, window: w, location: p1, modifiers: [.command]), atStart: false)
            table.mouseDown(with: Self.mouseEvent(.leftMouseDown, window: w, location: p1, modifiers: [.command]))
        }
        #expect(!sawPreTrackingChange)

        // Duplicate track ID in playlist keeps the clicked duplicate row across Coordinator.update
        // and still fires onSelectionChanged so stale controllerRow is cleared even when ids == p.selection.
        var selectionNotifications = 0
        coord.onSelectionChanged = { selectionNotifications += 1 }
        let dupRows = [rows[0], rows[1], rows[0]]
        selection = ["t0"]
        coord.update(Self.makePerformTable(rows: dupRows, selection: selBinding, sort: sortBinding), force: true)
        selectionNotifications = 0
        table.selectRowIndexes(IndexSet(integer: 2), byExtendingSelection: false)
        #expect(selection == ["t0"])
        #expect(selectionNotifications == 1)
        coord.update(Self.makePerformTable(rows: dupRows, selection: selBinding, sort: sortBinding), force: false)
        #expect(table.selectedRowIndexes == IndexSet(integer: 2))
    }

    @Test func trackTableSelectsBeforeTrackingBlocksMidClickRevertAndKeepsDuplicateRow() {
        let rows = Self.makeTracks()
        let dupRows = [rows[0], rows[1], rows[0]]
        var selection: Set<String> = ["t0"]
        let ctrl = TrackTableController(TrackTableSpec(
            tracks: dupRows,
            selection: selection,
            onSelect: { selection = $0 }
        ))
        let w = Self.makeWindow(content: ctrl.view)
        defer { w.close() }
        let table = ctrl.tableView as! IceTableView
        table.layoutSubtreeIfNeeded()
        #expect(table.selectedRowIndexes == IndexSet(integer: 0))

        // Mid-click refresh while isTrackingMouse is true must not revert selection to prior song.
        table.selectRowIndexes(IndexSet(integer: 1), byExtendingSelection: false)
        table.isTrackingMouse = true
        selection = ["t0"]
        ctrl.update(TrackTableSpec(tracks: dupRows, selection: selection, onSelect: { selection = $0 }))
        #expect(table.selectedRowIndexes == IndexSet(integer: 1))
        table.isTrackingMouse = false

        // Reset to row 0, then verify plain mouseDown selects row 1 BEFORE super.mouseDown enters tracking.
        selection = ["t0"]
        ctrl.update(TrackTableSpec(tracks: dupRows, selection: selection, onSelect: { selection = $0 }))
        #expect(table.selectedRowIndexes == IndexSet(integer: 0))

        var sawPreTrackingSelect = false
        let obs = NotificationCenter.default.addObserver(
            forName: NSTableView.selectionDidChangeNotification,
            object: table,
            queue: nil
        ) { _ in
            MainActor.assumeIsolated {
                if table.selectedRowIndexes == IndexSet(integer: 1) && !table.isTrackingMouse {
                    sawPreTrackingSelect = true
                }
            }
        }
        defer { NotificationCenter.default.removeObserver(obs) }

        let p1 = Self.pointInWindow(of: table, row: 1)
        Self.runInNestedLoop {
            NSApp.postEvent(Self.mouseEvent(.leftMouseUp, window: w, location: p1), atStart: false)
            table.mouseDown(with: Self.mouseEvent(.leftMouseDown, window: w, location: p1))
        }
        #expect(sawPreTrackingSelect)
        #expect(table.selectedRowIndexes == IndexSet(integer: 1))
        #expect(selection == ["t1"])

        // Clicking duplicate row 2 keeps row 2 selected across TrackTableController.update.
        table.selectRowIndexes(IndexSet(integer: 2), byExtendingSelection: false)
        #expect(selection == ["t0"])
        ctrl.update(TrackTableSpec(
            tracks: dupRows,
            selection: selection,
            onSelect: { selection = $0 }
        ))
        #expect(table.selectedRowIndexes == IndexSet(integer: 2))
    }

    @Test func lightShowsTableSelectsImmediatelyOnMouseDown() {
        let m = LightModel.shared
        let prior = m.selectedID
        defer { m.selectedID = prior }

        let rows = Self.makeTracks()
        let ctrl = LightShowsTableController()
        let w = Self.makeWindow(content: ctrl.scroll)
        defer { w.close() }
        ctrl.update(rows: rows, version: 1)
        ctrl.table.layoutSubtreeIfNeeded()
        m.selectedID = "t0"

        var selectedDuringCallback: String?
        var callbackCount = 0
        let prev = ctrl.table.onSelectRow
        ctrl.table.onSelectRow = { r in
            callbackCount += 1
            prev?(r)
            selectedDuringCallback = m.selectedID
        }

        let p2 = Self.pointInWindow(of: ctrl.table, row: 2, x: 80)
        Self.runInNestedLoop {
            NSApp.postEvent(Self.mouseEvent(.leftMouseUp, window: w, location: p2), atStart: false)
            ctrl.table.mouseDown(with: Self.mouseEvent(.leftMouseDown, window: w, location: p2))
        }
        #expect(callbackCount == 1)
        #expect(selectedDuringCallback == "t2")
        #expect(m.selectedID == "t2")
        #expect(!ctrl.table.didSelectOnMouseDown)

        // Calling click() explicitly after mouseDown sets didSelectOnMouseDown must not overwrite selection.
        m.selectedID = "t1"
        ctrl.table.onSelectRow = { _ in }
        let p0 = Self.pointInWindow(of: ctrl.table, row: 0, x: 80)
        Self.runInNestedLoop {
            NSApp.postEvent(Self.mouseEvent(.leftMouseUp, window: w, location: p0), atStart: false)
            ctrl.table.mouseDown(with: Self.mouseEvent(.leftMouseDown, window: w, location: p0))
        }
        #expect(m.selectedID == "t1")
    }

    @Test func trackTableControllerPartialUpdatePreservesSelectionAndSort() {
        let rows = Self.makeTracks()
        let ctrl = TrackTableController(TrackTableSpec(
            tracks: rows,
            columns: [.index, .liked, .title, .artist, .bpm, .key, .time],
            selection: ["t1"],
            sort: TrackSort(.title, ascending: false)
        ))
        let w = Self.makeWindow(content: ctrl.view)
        defer { w.close() }
        let table = ctrl.tableView as! IceTableView
        table.layoutSubtreeIfNeeded()
        #expect(ctrl.selection == ["t1"])
        #expect(ctrl.sort == TrackSort(.title, ascending: false))

        // Simulate user changing selection and sort through the table bindings.
        table.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false)
        let selectedID = ctrl.displayedTracks[0].id
        #expect(ctrl.selection == [selectedID])
        #expect(ctrl.spec.selection == [selectedID])

        table.sortDescriptors = [NSSortDescriptor(key: TrackColumn.bpm.rawValue, ascending: true)]
        #expect(ctrl.sort == TrackSort(.bpm, ascending: true))
        #expect(ctrl.spec.sort == TrackSort(.bpm, ascending: true))

        // Partial updates must preserve both selection and sort.
        ctrl.update { $0.playingID = selectedID }
        #expect(ctrl.selection == [selectedID])
        #expect(ctrl.sort == TrackSort(.bpm, ascending: true))
        #expect(table.selectedRowIndexes.count == 1)

        ctrl.update { $0.tracks = rows }
        #expect(ctrl.selection == [selectedID])
        #expect(ctrl.sort == TrackSort(.bpm, ascending: true))
        #expect(table.selectedRowIndexes.count == 1)
    }

    @Test func iceTableViewDoubleClickSelectsAndActivatesWithoutDragSwallow() {
        let rows = Self.makeTracks()
        var selection: Set<String> = ["t0"]
        var activated: Track?
        let ctrl = TrackTableController(TrackTableSpec(
            tracks: rows,
            columns: [.index, .liked, .title, .artist, .bpm, .key, .time],
            selection: selection,
            onSelect: { selection = $0 },
            onActivate: { t, _ in activated = t }
        ))
        let w = Self.makeWindow(content: ctrl.view)
        defer { w.close() }
        let table = ctrl.tableView as! IceTableView
        table.layoutSubtreeIfNeeded()

        // Double-click row 2 while row 0 is selected; no mouseUp queued (proves direct activation).
        let p2 = Self.pointInWindow(of: table, row: 2, x: 160)
        table.mouseDown(with: Self.mouseEvent(.leftMouseDown, window: w, location: p2, clickCount: 2))
        #expect(activated?.id == "t2")
        #expect(table.selectedRowIndexes == IndexSet(integer: 2))
        #expect(selection == ["t2"])

        // Double-click unselected row 1 when selection is empty.
        activated = nil
        selection = []
        ctrl.update(TrackTableSpec(
            tracks: rows,
            columns: [.index, .liked, .title, .artist, .bpm, .key, .time],
            selection: selection,
            onSelect: { selection = $0 },
            onActivate: { t, _ in activated = t }
        ))
        let p1 = Self.pointInWindow(of: table, row: 1, x: 160)
        table.mouseDown(with: Self.mouseEvent(.leftMouseDown, window: w, location: p1, clickCount: 2))
        #expect(activated?.id == "t1")
        #expect(table.selectedRowIndexes == IndexSet(integer: 1))
        #expect(selection == ["t1"])
    }

    @Test func performBrowserDoubleClickSelectsAndActivates() {
        let rows = Self.makeTracks()
        var selection: Set<String> = ["t0"]
        var sort = PerformBrowserSort(column: nil, ascending: true)
        var activated: Track?
        let p = PerformBrowserTable(
            rows: rows,
            showIndex: true,
            reorderable: true,
            acceptsDrops: true,
            selection: Binding(get: { selection }, set: { selection = $0 }),
            sort: Binding(get: { sort }, set: { sort = $0 }),
            match: nil,
            onDeck: [nil, nil],
            genres: [:],
            onActivate: { activated = $0 },
            onLoad: { _, _ in },
            onReorder: { _, _ in },
            onDropIDs: { _, _ in },
            onDelete: { _ in },
            menu: { _ in [] }
        )
        let coord = PerformBrowserTable.Coordinator(p)
        let scroll = PerformBrowserTable.makeScroll(coord, p)
        let table = scroll.documentView as! PerformBrowserNSTable
        let w = Self.makeWindow(content: scroll)
        defer { w.close() }
        table.layoutSubtreeIfNeeded()

        let p2 = Self.pointInWindow(of: table, row: 2, x: 240)
        table.mouseDown(with: Self.mouseEvent(.leftMouseDown, window: w, location: p2, clickCount: 2))
        #expect(activated?.id == "t2")
        #expect(table.selectedRowIndexes == IndexSet(integer: 2))
        #expect(selection == ["t2"])
    }

    @Test func iceTableViewHeartClickFullCellTogglesImmediatelyWithoutModalLoop() throws {
        let rows = Self.makeTracks()
        var toggled: [String] = []
        let ctrl = TrackTableController(TrackTableSpec(
            tracks: rows,
            columns: [.index, .liked, .title, .artist, .bpm, .key, .time],
            onToggleLike: { toggled.append($0.id) }
        ))
        let w = Self.makeWindow(content: ctrl.view)
        defer { w.close() }
        let table = ctrl.tableView as! IceTableView
        table.layoutSubtreeIfNeeded()

        let hit = try #require(IceRowView.heartHitRect(table, row: 1))
        let rv = try #require(table.rowView(atRow: 1, makeIfNecessary: false) as? IceRowView)
        #expect(rv.heart == false)

        // Click the outer edge of the Liked cell (outside the 20x20 center) with NO queued mouseUp.
        let edgeInTable = NSPoint(x: hit.minX + 1, y: hit.minY + 1)
        let edgeInWindow = table.convert(edgeInTable, to: nil)
        table.mouseDown(with: Self.mouseEvent(.leftMouseDown, window: w, location: edgeInWindow, clickCount: 1))
        #expect(toggled == ["t1"])
        #expect(rv.heart == true)
    }

    @Test func emptyContextMenusReturnNilAndClearRingsAndAutoenablesFalse() {
        let rows = Self.makeTracks()
        let ctrl = TrackTableController(TrackTableSpec(
            tracks: rows,
            columns: [.index, .liked, .title, .artist, .bpm, .key, .time],
            menu: { _ in [.action("Play") {}] }
        ))
        let w = Self.makeWindow(content: ctrl.view)
        defer { w.close() }
        let table = ctrl.tableView as! IceTableView
        table.layoutSubtreeIfNeeded()
        #expect(table.menu?.autoenablesItems == false)

        // Right-click empty area below all rows.
        let below = table.convert(NSPoint(x: 120, y: table.rect(ofRow: 2).maxY + 40), to: nil)
        let ev = Self.mouseEvent(.rightMouseDown, window: w, location: below)
        #expect(table.menu(for: ev) == nil)
        #expect(table.menuRow == -1)

        // PerformBrowserNSTable empty space returns nil and clears menuRow & ContextRing.
        var selection: Set<String> = []
        var sort = PerformBrowserSort(column: nil, ascending: true)
        let p = Self.makePerformTable(
            rows: rows,
            selection: Binding(get: { selection }, set: { selection = $0 }),
            sort: Binding(get: { sort }, set: { sort = $0 })
        )
        let pCoord = PerformBrowserTable.Coordinator(p)
        let pScroll = PerformBrowserTable.makeScroll(pCoord, p)
        let pTable = pScroll.documentView as! PerformBrowserNSTable
        let pw = Self.makeWindow(content: pScroll)
        defer { pw.close() }
        pTable.layoutSubtreeIfNeeded()
        let pBelow = pTable.convert(NSPoint(x: 120, y: pTable.rect(ofRow: 2).maxY + 40), to: nil)
        #expect(pTable.menu(for: Self.mouseEvent(.rightMouseDown, window: pw, location: pBelow)) == nil)
        #expect(pTable.menuRow == -1)
        #expect(ContextRing.shownLayer == nil)

        // PLTreeTable non-menu rows (.new / .hints) return nil and clear menuRow.
        let app = AppModel(snapshot: true)
        let tCoord = PLTreeCoordinator()
        let tScroll = PlaylistTreeList.makeScroll(tCoord, PlaylistTreeList(
            rows: [.playlist(id: 1, depth: 0)],
            rbRows: [],
            selected: nil,
            select: { _ in },
            model: app,
            renaming: nil,
            dragging: nil,
            stamp: 0,
            showFolderHint: false
        ))
        let tTable = tScroll.documentView as! PLTreeTable
        let tw = Self.makeWindow(content: tScroll)
        defer { tw.close() }
        tTable.layoutSubtreeIfNeeded()
        let newPoint = Self.pointInWindow(of: tTable, row: 0, x: 40)
        #expect(tTable.menu(for: Self.mouseEvent(.rightMouseDown, window: tw, location: newPoint)) == nil)
        #expect(tTable.menuRow == -1)
        let lastRow = tTable.numberOfRows - 1
        let hintsPoint = Self.pointInWindow(of: tTable, row: lastRow, x: 40)
        #expect(tTable.menu(for: Self.mouseEvent(.rightMouseDown, window: tw, location: hintsPoint)) == nil)
        #expect(tTable.menuRow == -1)
    }

    @Test func playlistDetailSingleSelectionHidesSelectionBarMultiShowsIt() {
        let app = AppModel(snapshot: true)
        let rows = Self.makeTracks()
        let pl = Playlist(id: 1, name: "Test", ids: rows.map(\.id))
        app.library.apply(LibraryPayload(tracks: rows, playlists: [pl]))
        let detail = PLDetailView(app: app, router: app.router)
        detail.show(ShownPlaylist(key: "1", name: pl.name, ids: pl.ids, summit: pl, rb: nil, mirror: nil), noPlaylists: false)
        #expect(detail.selectionBar.isHidden)
        detail.setSelection(["t0"])
        #expect(detail.selectionBar.isHidden)
        detail.setSelection(["t0", "t1"])
        #expect(!detail.selectionBar.isHidden)
        detail.setSelection([])
        #expect(detail.selectionBar.isHidden)
    }
}
