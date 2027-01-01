import AppKit
import SummitKit
import SwiftUI
import Testing
@testable import Summit
@testable import SummitUI

@Suite(.serialized)
@MainActor
struct LightBatchMenuTests {
    private static func makeTracks() -> [Track] {
        [
            Track(id: "t0", artist: "Artist 0", title: "Track 0", dur: 180, bpm: 124, key: "8A"),
            Track(id: "t1", artist: "Artist 1", title: "Track 1", dur: 180, bpm: 126, key: "8A"),
            Track(id: "t2", artist: "Artist 2", title: "Track 2", dur: 180, bpm: 128, key: "9A"),
        ]
    }

    private static func makeApp(route: Route) throws -> AppModel {
        let app = AppModel(route: route, snapshot: true)
        let json = """
        {
          "tracks": [
            {"id":"t0","i":0,"artist":"Artist 0","title":"Track 0","dur":180,"bpm":124,"key":"8A"},
            {"id":"t1","i":1,"artist":"Artist 1","title":"Track 1","dur":180,"bpm":126,"key":"8A"},
            {"id":"t2","i":2,"artist":"Artist 2","title":"Track 2","dur":180,"bpm":128,"key":"9A"}
          ],
          "spaces": {},
          "clusters": {},
          "families": {},
          "spaceList": [],
          "defaultSpace": "",
          "playlists": [],
          "folders": [],
          "liked": [],
          "rbPlaylists": []
        }
        """
        let payload = try JSONDecoder().decode(LibraryPayload.self, from: Data(json.utf8))
        app.library.apply(payload)
        return app
    }

    private static func titles(_ items: [TrackMenuItem]) -> [String] {
        items.compactMap {
            switch $0 {
            case .divider: return nil
            case .action(let title, _, _, _, _): return title
            case .submenu(let title, _, _): return title
            }
        }
    }

    private static func submenuItems(_ items: [TrackMenuItem], named name: String) -> [TrackMenuItem]? {
        for item in items {
            if case let .submenu(title, _, sub) = item, title == name { return sub }
        }
        return nil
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

    @Test func quickGenerateCoversAllSelectionStatesAndDeduplicates() {
        #expect(LightModel.quickGenerateMenuItems(ids: [], shows: [:], jobs: [:]) { _ in }.isEmpty)

        var called: [[String]] = []
        let record: @MainActor ([String]) -> Void = { called.append($0) }

        // Single missing
        let singleMissing = LightModel.quickGenerateMenuItems(ids: ["t0"], shows: [:], jobs: [:], generate: record)
        #expect(Self.titles(singleMissing) == ["Auto-Generate Light Show"])
        if case let .action(_, _, _, enabled, run) = singleMissing[0] {
            #expect(enabled)
            run()
        }
        #expect(called == [["t0"]])

        // Single existing
        let singleExisting = LightModel.quickGenerateMenuItems(
            ids: ["t0"],
            shows: ["t0": .generated("club")],
            jobs: [:],
            generate: record
        )
        #expect(Self.titles(singleExisting) == ["Auto-Generate Light Show"])

        // Batch all missing with duplicates deduplicated in order
        called = []
        let batchMissing = LightModel.quickGenerateMenuItems(
            ids: ["t0", "t1", "t0", "t2", "t1"],
            shows: [:],
            jobs: [:],
            generate: record
        )
        #expect(Self.titles(batchMissing) == ["Auto-Generate 3 Light Shows"])
        if case let .action(_, _, _, _, run) = batchMissing[0] { run() }
        #expect(called == [["t0", "t1", "t2"]])

        // Batch all existing
        let batchAll = LightModel.quickGenerateMenuItems(
            ids: ["t0", "t1"],
            shows: ["t0": .generated("club"), "t1": .soundswitch],
            jobs: [:],
            generate: record
        )
        #expect(Self.titles(batchAll) == ["Auto-Generate All 2 Light Shows"])

        // Batch mixed with 1 missing
        called = []
        let mixed1 = LightModel.quickGenerateMenuItems(
            ids: ["t0", "t1", "t0"],
            shows: ["t0": .generated("club")],
            jobs: [:],
            generate: record
        )
        #expect(Self.titles(mixed1) == ["Auto-Generate All 2 Light Shows", "Auto-Generate 1 Missing Light Show"])
        if case let .action(_, _, _, _, run) = mixed1[0] { run() }
        if case let .action(_, _, _, _, run) = mixed1[1] { run() }
        #expect(called == [["t0", "t1"], ["t1"]])

        // Batch mixed with multiple missing
        called = []
        let mixedN = LightModel.quickGenerateMenuItems(
            ids: ["t0", "t1", "t2"],
            shows: ["t0": .generated("club")],
            jobs: [:],
            generate: record
        )
        #expect(Self.titles(mixedN) == ["Auto-Generate All 3 Light Shows", "Auto-Generate 2 Missing Light Shows"])
        if case let .action(_, _, _, _, run) = mixedN[1] { run() }
        #expect(called == [["t1", "t2"]])

        // Busy batch
        let busy = LightModel.quickGenerateMenuItems(
            ids: ["t0", "t1"],
            shows: [:],
            jobs: ["t1": LightJobUI(progress: 0.42, label: "Working")],
            generate: record
        )
        #expect(Self.titles(busy) == ["Generating light show… 42%"])
        if case let .action(_, _, _, enabled, _) = busy[0] { #expect(!enabled) }
    }

    @Test func trackMenuPlacesQuickGenerateAtTopLevelWithoutDuplicatingInPrepare() throws {
        let lightItemsNoQuick = LightModel.shared.menuItems(["t0", "t1"], includeQuickGenerate: false)
        let noQuickTitles = Self.titles(lightItemsNoQuick)
        #expect(!noQuickTitles.contains { $0.hasPrefix("Auto-Generate") })
        #expect(!noQuickTitles.contains { $0.hasPrefix("Generating light show") })
        #expect(noQuickTitles.contains("Generate 2 Light Shows with Options…"))

        // On Lighting: quick auto-generate sits at the very top (before Play), not inside Prepare ▸.
        let lightingApp = try Self.makeApp(route: Route(.lighting))
        let lightingMenu = lightingApp.trackMenu(["t0", "t1", "t2"])
        let lightingTitles = Self.titles(lightingMenu)
        let quickIdx = try #require(lightingTitles.firstIndex(of: "Auto-Generate 3 Light Shows"))
        let playIdx = try #require(lightingTitles.firstIndex(of: "Play 3 Tracks"))
        #expect(quickIdx < playIdx)
        let lightingPrepare = try #require(Self.submenuItems(lightingMenu, named: "Prepare"))
        #expect(!Self.titles(lightingPrepare).contains { $0.hasPrefix("Auto-Generate") })

        // On Playlists: quick auto-generate sits at top level directly before Prepare ▸, not inside it.
        let playlistsApp = try Self.makeApp(route: Route(.playlists))
        let playlistsMenu = playlistsApp.trackMenu(["t0", "t1", "t2"])
        let playlistsTitles = Self.titles(playlistsMenu)
        let pQuickIdx = try #require(playlistsTitles.firstIndex(of: "Auto-Generate 3 Light Shows"))
        let pPrepIdx = try #require(playlistsTitles.firstIndex(of: "Prepare"))
        #expect(pQuickIdx == pPrepIdx - 1)
        let playlistsPrepare = try #require(Self.submenuItems(playlistsMenu, named: "Prepare"))
        #expect(!Self.titles(playlistsPrepare).contains { $0.hasPrefix("Auto-Generate") })
    }

    @Test func lightShowsTableSupportsSelectAllAndBatchRightClick() throws {
        let m = LightModel.shared
        let priorID = m.selectedID
        let priorIDs = m.selectedIDs
        defer {
            m.selectedID = priorID
            m.selectedIDs = priorIDs
        }

        let app = try Self.makeApp(route: Route(.lighting))
        let rows = Self.makeTracks()
        let ctrl = LightShowsTableController()
        ctrl.app = app
        let w = Self.makeWindow(content: ctrl.scroll)
        defer { w.close() }
        ctrl.update(rows: rows, version: 1)
        ctrl.table.layoutSubtreeIfNeeded()

        #expect(ctrl.table.allowsMultipleSelection)

        // Materialize row views first so selectAll verifies live refreshVisible() updates, not only fresh rows.
        let materialized = (0..<3).compactMap { ctrl.table.rowView(atRow: $0, makeIfNecessary: true) as? LightShowRowView }
        #expect(materialized.count == 3)
        #expect(materialized.allSatisfy { !$0.isPicked })

        // Select all updates selectedIDs and marks every visible row view as picked.
        ctrl.table.selectAll(nil)
        #expect(ctrl.table.selectedRowIndexes == IndexSet(integersIn: 0..<3))
        #expect(m.selectedIDs == Set(["t0", "t1", "t2"]))
        for r in 0..<3 {
            let rv = ctrl.table.rowView(atRow: r, makeIfNecessary: true) as? LightShowRowView
            #expect(rv?.isPicked == true)
        }

        // Right-clicking row 1 inside the multi-selection yields the batch menu for all 3 tracks.
        ctrl.table.menuRow = 1
        let batchMenu = ctrl.menuItems()
        #expect(Self.titles(batchMenu).first == "Auto-Generate 3 Light Shows")

        // Right-clicking an unselected row when only row 0 is selected yields a single-track menu.
        ctrl.table.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false)
        ctrl.table.menuRow = 2
        let singleMenu = ctrl.menuItems()
        #expect(Self.titles(singleMenu).first == "Auto-Generate Light Show")
    }

    @Test func lightShowsTableHandlesShiftCmdEscAndExternalSelectedID() throws {
        let m = LightModel.shared
        let priorID = m.selectedID
        let priorIDs = m.selectedIDs
        defer { m.setSelection(primary: priorID, all: priorIDs) }

        let rows = Self.makeTracks()
        let ctrl = LightShowsTableController()
        let w = Self.makeWindow(content: ctrl.scroll)
        defer { w.close() }
        ctrl.update(rows: rows, version: 1)
        ctrl.table.layoutSubtreeIfNeeded()
        _ = (0..<3).compactMap { ctrl.table.rowView(atRow: $0, makeIfNecessary: true) as? LightShowRowView }

        func clickRow(_ row: Int, modifiers: NSEvent.ModifierFlags = []) {
            let r = ctrl.table.rect(ofRow: row)
            let p = ctrl.table.convert(NSPoint(x: 80, y: r.midY), to: nil)
            var done = false
            CFRunLoopPerformBlock(CFRunLoopGetMain(), CFRunLoopMode.defaultMode.rawValue) {
                MainActor.assumeIsolated {
                    let up = NSEvent.mouseEvent(
                        with: .leftMouseUp, location: p, modifierFlags: modifiers,
                        timestamp: ProcessInfo.processInfo.systemUptime,
                        windowNumber: w.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 0
                    )!
                    let down = NSEvent.mouseEvent(
                        with: .leftMouseDown, location: p, modifierFlags: modifiers,
                        timestamp: ProcessInfo.processInfo.systemUptime,
                        windowNumber: w.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1
                    )!
                    NSApp.postEvent(up, atStart: false)
                    ctrl.table.mouseDown(with: down)
                    done = true
                }
            }
            CFRunLoopWakeUp(CFRunLoopGetMain())
            while !done { _ = CFRunLoopRunInMode(.defaultMode, 0.01, true) }
        }

        // No trailing single-click action exists to collapse Shift/Cmd multi-selection on mouseUp.
        #expect(ctrl.table.action == nil)

        var onSelectCalls = 0
        let prevOnSelect = ctrl.table.onSelectRow
        ctrl.table.onSelectRow = { r in
            onSelectCalls += 1
            prevOnSelect?(r)
        }

        // Plain click on unselected row 0 triggers onSelectRow once and selects row 0.
        clickRow(0)
        #expect(onSelectCalls == 1)
        #expect(ctrl.table.selectedRowIndexes == IndexSet(integer: 0))
        #expect(m.selectedIDs == Set(["t0"]))

        // Modified clicks (.shift and .command) must not trigger onSelectRow; AppKit handles extension/toggle.
        onSelectCalls = 0
        clickRow(2, modifiers: [.shift])
        #expect(onSelectCalls == 0)
        clickRow(1, modifiers: [.command])
        #expect(onSelectCalls == 0)

        // Extend to 0..<3 and verify selectedIDs + all visible row views stay in sync.
        ctrl.table.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false)
        ctrl.table.selectRowIndexes(IndexSet(integersIn: 0..<3), byExtendingSelection: true)
        #expect(ctrl.table.selectedRowIndexes == IndexSet(integersIn: 0..<3))
        #expect(m.selectedIDs == Set(["t0", "t1", "t2"]))
        for r in 0..<3 {
            #expect((ctrl.table.rowView(atRow: r, makeIfNecessary: true) as? LightShowRowView)?.isPicked == true)
        }

        // Narrow to [0, 2] and verify row 1 unhighlights.
        ctrl.table.selectRowIndexes(IndexSet([0, 2]), byExtendingSelection: false)
        #expect(ctrl.table.selectedRowIndexes == IndexSet([0, 2]))
        #expect(m.selectedIDs == Set(["t0", "t2"]))
        #expect((ctrl.table.rowView(atRow: 0, makeIfNecessary: true) as? LightShowRowView)?.isPicked == true)
        #expect((ctrl.table.rowView(atRow: 1, makeIfNecessary: true) as? LightShowRowView)?.isPicked == false)
        #expect((ctrl.table.rowView(atRow: 2, makeIfNecessary: true) as? LightShowRowView)?.isPicked == true)

        // External write to m.selectedID resets selectedIDs and syncs table selection on update.
        m.selectedID = "t1"
        #expect(m.selectedIDs == Set(["t1"]))
        ctrl.update(rows: rows, version: 2)
        #expect(ctrl.table.selectedRowIndexes == IndexSet(integer: 1))
        #expect((ctrl.table.rowView(atRow: 0, makeIfNecessary: true) as? LightShowRowView)?.isPicked == false)
        #expect((ctrl.table.rowView(atRow: 1, makeIfNecessary: true) as? LightShowRowView)?.isPicked == true)

        // Esc clears both selectedID and selectedIDs with no ghost highlight.
        ctrl.table.cancelOperation(nil)
        #expect(ctrl.table.selectedRowIndexes.isEmpty)
        #expect(m.selectedID == nil)
        #expect(m.selectedIDs.isEmpty)
        for r in 0..<3 {
            #expect((ctrl.table.rowView(atRow: r, makeIfNecessary: true) as? LightShowRowView)?.isPicked == false)
        }
        ctrl.update(rows: rows, version: 3)
        #expect(ctrl.table.selectedRowIndexes.isEmpty)
    }

    @Test func resolveParamsPreservesTrackLocksAndSeedOnSingleTrackQuickGenerate() {
        var storedParams = LightGenParams.fresh()
        storedParams.intensity = 0.5
        storedParams.locks.seed = true
        storedParams.locks.motif = "wash"
        storedParams.locks.schemes = ["sunset"]
        storedParams.ideas.recent = ["idea-a"]
        let stored = LightStoredVariation(params: storedParams, seed: 98765, motifID: "wash", sectionSchemes: ["sunset"])

        var freshDefaults = LightGenParams.fresh()
        freshDefaults.intensity = 1.0
        freshDefaults.seed = 1
        freshDefaults.locks = LightLocks()

        // Single-track quick generate applies new defaults while preserving per-track seed and locks.
        let quick = LightModel.resolveParams(
            given: freshDefaults,
            defaults: freshDefaults,
            stored: stored,
            todoCount: 1,
            newVariation: false,
            preserveTrackVariation: true,
            recent: [["idea-new"]],
            recentSchemes: [],
            recentMotifs: []
        )
        #expect(quick.intensity == 1.0)
        #expect(quick.seed == 98765)
        #expect(quick.locks.seed == true)
        #expect(quick.locks.motif == "wash")
        #expect(quick.locks.schemes == ["sunset"])
        #expect(quick.ideas.recent == ["idea-a"])

        // Sheet-style single-track generate (preserveTrackVariation: false) keeps the sheet's explicit seed/locks.
        var sheetParams = freshDefaults
        sheetParams.seed = 42
        let sheet = LightModel.resolveParams(
            given: sheetParams,
            defaults: freshDefaults,
            stored: stored,
            todoCount: 1,
            newVariation: false,
            preserveTrackVariation: false,
            recent: [],
            recentSchemes: [],
            recentMotifs: []
        )
        #expect(sheet.seed == 42)
        #expect(sheet.locks.seed == false)
    }

    @Test func performBrowserTableSelectAllAndRightClickYieldsBatchAutoGenerate() throws {
        let app = try Self.makeApp(route: Route(.perform))
        let rows = Self.makeTracks()
        var selection: Set<String> = []
        var sort = PerformBrowserSort()
        let spec = PerformBrowserTable(
            rows: rows,
            showIndex: true,
            reorderable: true,
            acceptsDrops: true,
            selection: Binding(get: { selection }, set: { selection = $0 }),
            sort: Binding(get: { sort }, set: { sort = $0 }),
            match: nil,
            onDeck: [nil, nil],
            genres: [:],
            onActivate: { _ in },
            onLoad: { _, _ in },
            onReorder: { _, _ in },
            onDropIDs: { _, _ in },
            onDelete: { _ in },
            menu: { ids in app.trackMenu(ids) }
        )
        let coord = PerformBrowserTable.Coordinator(spec)
        let scroll = PerformBrowserTable.makeScroll(coord, spec)
        let w = Self.makeWindow(content: scroll)
        defer { w.close() }
        let table = try #require(coord.table as? PerformBrowserNSTable)
        table.layoutSubtreeIfNeeded()

        table.selectAll(nil)
        #expect(table.selectedRowIndexes == IndexSet(integersIn: 0..<3))
        table.menuRow = 1
        let menu = coord.menuItems()
        let titles = Self.titles(menu)
        #expect(titles.contains("Auto-Generate 3 Light Shows"))
        let prepare = try #require(Self.submenuItems(menu, named: "Prepare"))
        #expect(!Self.titles(prepare).contains { $0.hasPrefix("Auto-Generate") })
    }
}
