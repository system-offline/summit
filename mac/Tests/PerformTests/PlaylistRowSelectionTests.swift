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
}
