import AppKit
import SwiftUI
import Testing
import SummitKit
@testable import Summit
@testable import SummitUI

/// [tagpanel] The tag panel open on Library and Playlists at full-screen sizes, with 0 and 1 selected tracks: panel and
/// table inside the window, not overlapping, the table keeps Title / Artist / BPM; the panel shows the empty state or
/// the selection's checkboxes. Remembered panel state (open / width) is put back afterwards.
extension UIQA {
@MainActor @Suite(.serialized) struct TagPanelLayoutTests {

    static let sizes = [CGSize(width: 1512, height: 982), CGSize(width: 1512, height: 945),
                        CGSize(width: 1352, height: 841), CGSize(width: 1920, height: 1080)]

    static func columnVisible(_ t: NSTableView, _ c: TrackColumn, in scroll: NSScrollView, _ h: UIHost) -> Bool {
        guard let col = t.tableColumn(withIdentifier: .init(c.rawValue)), !col.isHidden else { return false }
        let i = t.column(withIdentifier: col.identifier)
        let x = LibraryShellLayoutTests.windowFrame(t, in: h).minX + t.rect(ofColumn: i).maxX
        return x <= LibraryShellLayoutTests.windowFrame(scroll, in: h).maxX + 0.5 && col.width >= 40
    }

    @Test(arguments: [Route(.library, "songs"), Route(.playlists, "1")])
    func panelFitsBesideTheTable(_ route: Route) async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            TagsUITests.reset()
            defer { TagsUITests.reset() }
            let tagPanelSaved = (TagPanelPrefs.state.open, TagPanelPrefs.state.width)
            defer { TagPanelPrefs.state.open = tagPanelSaved.0; TagPanelPrefs.state.width = tagPanelSaved.1 }
            try await LibraryShellLayoutTests.withDefaults(["sidebar.width", "sidebar.collapsed"]) {
                let d = UserDefaults.standard
                d.removeObject(forKey: "sidebar.collapsed")
                TagPanelPrefs.state.open = true
                for width in [TagPanelPrefs.defaultWidth, TagPanelPrefs.widthRange.upperBound] {
                    TagPanelPrefs.state.width = width
                    for size in Self.sizes {
                        let app = try TagsUITests.app(route)
                        let h = UIHost(size: size) { RootView().environment(app) }
                        await Task.yield()
                        h.pump(0.7)
                        let tag = "\(route) \(Int(size.width))×\(Int(size.height)) w\(Int(width))"
                        #expect(h.actualSize == size, "\(tag)")
                        let scroll = try #require(LibraryShellLayoutTests.tables(in: h.host).first { !$0.isHiddenOrHasHiddenAncestor && $0.visibleRect.width > 0 && LibraryShellLayoutTests.windowFrame($0, in: h).minX < 20_000 }, "\(tag): no table")
                        let table = try #require(scroll.documentView as? NSTableView)
                        for sel in [0, 1] {
                            table.selectRowIndexes(sel == 0 ? IndexSet() : IndexSet([0]), byExtendingSelection: false)
                            h.pump(0.25)
                            let t = "\(tag) sel \(sel)"
                            let panel = try #require(h.frame("tagpanel"), "\(t): no panel")
                            let tbox = LibraryShellLayoutTests.windowFrame(scroll, in: h)
                            let bounds = CGRect(origin: .zero, size: size)
                            #expect(UIGeometry.outside(["panel": panel, "table": tbox], bounds: bounds).isEmpty, "\(t): outside \(panel) \(tbox)")
                            #expect(tbox.maxX <= panel.minX + 0.5, "\(t): table \(tbox) overlaps panel \(panel)")
                            for c in [TrackColumn.title, .artist, .bpm] {
                                #expect(Self.columnVisible(table, c, in: scroll, h), "\(t): \(c) column not visible (table \(tbox.width) pt)")
                            }
                            #expect(LibraryShellLayoutTests.lastColumnProblems(scroll, h).isEmpty, "\(t): \(LibraryShellLayoutTests.lastColumnProblems(scroll, h))")
                            if sel == 0 {
                                #expect(h.frame("tagpanel.empty") != nil, "\(t): no teaching empty state")
                            } else {
                                #expect(h.frame("tagpanel.empty") == nil, "\(t): empty state with a selection")
                                #expect(h.frame("tagpanel.count") != nil, "\(t): no selection count")
                            }
                            for a in ["tagpanel.close", "tagpanel.filter", "tagpanel.newCategory", "tagpanel.toggle"] {
                                guard let f = h.frame(a) else { Issue.record("\(t): no \(a)"); continue }
                                #expect(UIGeometry.outside([a: f], bounds: bounds).isEmpty, "\(t): \(a) off screen \(f)")
                            }
                            if size == Self.sizes[0] && width == TagPanelPrefs.defaultWidth {
                                LibraryShellLayoutTests.shot(h, "tagpanel-\(route.screen.rawValue)-sel\(sel)")
                            }
                        }
                        h.close()
                    }
                }
                // Closed: no panel.
                TagPanelPrefs.state.open = false
                let app = try TagsUITests.app(route)
                let h = UIHost(size: Self.sizes[0]) { RootView().environment(app) }
                await Task.yield(); h.pump(0.5)
                #expect(h.frame("tagpanel") == nil, "\(route): panel shown while closed")
                #expect(h.frame("tagpanel.toggle") != nil, "\(route): no toggle button")
                h.close()
            }
        }
    }
}
}
