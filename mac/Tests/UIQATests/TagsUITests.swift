import AppKit
import SwiftUI
import Testing
import SummitKit
@testable import Summit
@testable import SummitUI

/// [tagui] Tagging in the real screens:
/// - every track surface's right-click menu on a multi-selection has Add Tag ▸ (with the count) and Remove Tag ▸,
///   built by the one builder (AppKit tables: the real menu delegate; SwiftUI surfaces: their source uses it);
/// - ⌘T's palette opens on the selection, ↩ tags all of it, Esc closes it;
/// - the Tags column shows at full-screen sizes without truncating TIME or pushing anything off;
/// - the Library header's tag filter is on screen, untruncated, not overlapping, and filtering narrows every tab;
///   the BPM range combines with it; chips show what's active.
extension UIQA {
@MainActor @Suite(.serialized) struct TagsUITests {

    /// The user's kind of tags (rekordbox My Tag categories).
    static func tagged(_ app: AppModel) {
        let cats = [TagCategory(id: 1, name: "Beat", column: "Beat", position: 0), TagCategory(id: 2, name: "Sound", position: 1),
                    TagCategory(id: 3, name: "Components", column: "Components", position: 2)]
        let tags = [TagInfo(id: 10, category: 1, name: "Driving", position: 0), TagInfo(id: 11, category: 1, name: "Pressing", position: 1),
                    TagInfo(id: 12, category: 1, name: "Bouncing", position: 2), TagInfo(id: 20, category: 2, name: "Tight", position: 0),
                    TagInfo(id: 21, category: 2, name: "Spaced", position: 1), TagInfo(id: 22, category: 2, name: "Glued", position: 2),
                    TagInfo(id: 30, category: 3, name: "Male vox", position: 0), TagInfo(id: 31, category: 3, name: "Female vox", position: 1)]
        var confirmed: [String: Set<Int>] = [:]
        for i in 0..<60 {
            var s: Set<Int> = [10 + i % 3]
            if i % 2 == 0 { s.insert(20) } else if i % 3 == 0 { s.insert(21) }
            if i % 4 == 0 { s.insert(30) }
            confirmed["t\(i)"] = s
        }
        app.tags.setForTesting(categories: cats, tags: tags, confirmed: confirmed)
        TagsUI.shared.install(app, load: false)
    }

    static func app(_ route: Route) throws -> AppModel {
        let app = try LibraryShellLayoutTests.app(route)
        tagged(app)
        return app
    }

    static func reset() {
        BrowseModel.shared.trackFilter = TrackFilter()
        BrowseModel.shared.likeSeed = nil
        BrowseModel.shared.showTags = true
        BrowseModel.shared.songSort = .az
        BrowseModel.shared.browseTab = .songs
    }

    /// Track tables on screen (TrackTable and the Perform browser).
    static func trackTables(in v: NSView) -> [NSTableView] {
        var out: [NSTableView] = []
        if NSView.isVeiled(v) { return [] }   // [sw-bugs] a kept screen built at idle, not the one shown
        if let t = v as? NSTableView, t.delegate is TrackRowsProviding, t.numberOfRows > 0, t.visibleRect.width > 0 { out.append(t) }
        for sub in v.subviews { out += trackTables(in: sub) }
        return out
    }

    static func titles(_ m: NSMenu) -> [String] { m.items.map(\.title) }

    // MARK: menus

    @Test(arguments: [Route(.library, "songs"), Route(.liked), Route(.playlists, "1"), Route(.search, "q:Test track"), Route(.perform)])
    func multiSelectionMenuHasTagItems(_ route: Route) async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            Self.reset()
            defer { Self.reset() }
            let app = try Self.app(route)
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
            defer { h.close() }
            await Task.yield()
            h.pump(0.8)
            let tables = Self.trackTables(in: h.host)
            #expect(!tables.isEmpty, "\(route): no track table")
            for t in tables {
                t.selectRowIndexes(IndexSet([0, 1, 2]), byExtendingSelection: false)
                h.pump(0.1)
                let m = try #require(t.menu)
                m.delegate?.menuNeedsUpdate?(m)
                let ts = Self.titles(m)
                #expect(ts.contains(TagS.addTag + " (3)"), "\(route): no Add Tag (3) in \(ts)")
                #expect(ts.contains(TagS.removeTag), "\(route): no Remove Tag in \(ts)")
                // Remove Tag lists only tags the selection has, with "n of m".
                let rem = try #require(m.items.first { $0.title == TagS.removeTag }?.submenu)
                let remTitles = Self.titles(rem)
                #expect(!remTitles.isEmpty && remTitles.allSatisfy { $0.contains(" of 3") }, "\(route): \(remTitles)")
                // Add Tag: Find, categories ▸ tags, New Tag…
                let add = try #require(m.items.first { $0.title.hasPrefix(TagS.addTag) }?.submenu)
                #expect(Self.titles(add).first == TagS.findTag)
                #expect(Self.titles(add).last == TagS.newTag)
                #expect(add.items.contains { $0.title.hasPrefix("Beat") && $0.submenu != nil })
            }
        }
    }

    /// SwiftUI track surfaces (no NSTableView to drive) build their right-click menus with the same builder.
    @Test func swiftUISurfacesUseTheTagMenuBuilder() throws {
        let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../../Sources/Summit").standardized
        let surfaces = ["Perform/AppKit/PKDeckView.swift", "Perform/PerformBrowserPaneView.swift", "Tree/TreeStage.swift", "Search/SearchScreen.swift",
                        "Library/TrackRows.swift", "Shell/ShellPlayerBar.swift", "Lighting/LightShowsPanel.swift", "Tagging/LoudnessView.swift",
                        "Map/MapModel.swift", "Map/MapPanel.swift", "Tree/TreeScreen.swift", "Playlists/PlaylistDetail.swift",
                        "Perform/PerformBrowser.swift", "Library/LibraryScreen.swift", "Library/ArtistsPane.swift"]
        let builders = ["TagsUI.shared.menuItems(", "trackMenu(", "trackContextMenu(", "actions.menu(", "LibraryActions(model: model).menu("]
        for f in surfaces {
            let s = try String(contentsOf: root.appendingPathComponent(f), encoding: .utf8)
            #expect(builders.contains { s.contains($0) }, "\(f) shows tracks but doesn't build the shared track / tag menu")
        }
        // And the shared track menu includes the tag items.
        let tm = try String(contentsOf: root.appendingPathComponent("Shell/TrackMenu.swift"), encoding: .utf8)
        #expect(tm.contains("TagsUI.shared.menuItems(ids)"))
    }

    @Test func menuAddsAndRemovesWithOneUndo() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = try Self.app(Route(.library, "songs"))
            let s = app.tags
            let ids = ["t1", "t2", "t3"]   // Pressing: t... 1 % 3 == 1 → 11 for t1; Glued on none
            let items = TagsUI.shared.menuItems(ids)
            guard case let .submenu(_, _, add) = items[0] else { Issue.record("no Add Tag"); return }
            // Category ▸ Sound ▸ Glued
            guard let sound = add.first(where: { if case let .submenu(t, _, _) = $0 { return t.hasPrefix("Sound") }; return false }),
                  case let .submenu(_, _, soundTags) = sound,
                  let glued = soundTags.first(where: { if case let .action(t, _, _, _, _) = $0 { return t.hasSuffix("Glued") }; return false }),
                  case let .action(_, _, _, _, run) = glued else { Issue.record("no Sound ▸ Glued"); return }
            run()
            #expect(s.coverage(ids)[22] == 3, "applied instantly to the whole selection")
            #expect(app.toasts.current?.message == TagS.added("Glued", 3))
            #expect(app.toasts.current?.actionTitle != nil, "the toast offers Undo")
        }
    }

    // MARK: ⌘T palette

    @Test func paletteOpensTogglesAndClosesWithEsc() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = try Self.app(Route(.library, "songs"))
            app.undoManager.removeAllActions()
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
            defer { h.close(); TagPalette.shared.close() }
            app.window = h.window   // the palette opens over (and as invisibly as) the test window
            h.pump(0.4)
            let ids = ["t1", "t2", "t5"]
            TagsUI.shared.openPalette(ids)
            h.pump(0.3)
            #expect(TagPalette.shared.isOpen)
            let p = TagPalette.shared
            // Type to filter, ↩ adds to all.
            p.model.query = "glued"
            let rows = p.model.rows(app.tags)
            #expect(rows.first == .tag(22))
            p.handle(36)
            #expect(app.tags.coverage(ids)[22] == 3)
            // ↩ again: all have it → removes it from all.
            p.handle(36)
            #expect(app.tags.coverage(ids)[22] == nil)
            // A new name offers Create in each category.
            p.model.query = "Clockwork"
            #expect(p.model.rows(app.tags).contains(.create("Clockwork", category: 1)))
            // Esc closes (the key handler and the panel's cancel both do).
            p.handle(53)
            #expect(!p.isOpen)
            TagsUI.shared.openPalette(ids)
            h.pump(0.2)
            #expect(p.isOpen)
            p.panel?.cancelOperation(nil)
            #expect(!p.isOpen)
            // Nothing selected: a hint, no palette.
            TrackSelectionHub.note([])
            NSApp.keyWindow?.makeFirstResponder(nil)
            TagsUI.shared.openPalette()
            #expect(!p.isOpen)
        }
    }

    // MARK: Tags column + filter layout

    @Test func tagColumnAndFilterFitEveryFullScreenSize() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            Self.reset()
            defer { Self.reset() }
            for size in UIHost.fullScreenSizes {
                for route in [Route(.library, "songs"), Route(.liked), Route(.playlists, "1")] {
                    let app = try Self.app(route)
                    let h = UIHost(size: size) { RootView().environment(app) }
                    await Task.yield()
                    h.pump(0.7)
                    let tag = "\(route.screen.rawValue) \(Int(size.width))×\(Int(size.height))"
                    let scrolls = LibraryShellLayoutTests.tables(in: h.host).filter { !$0.isHidden && $0.bounds.width > 0 && $0.window != nil }
                    #expect(!scrolls.isEmpty, "\(tag): no table")
                    for sc in scrolls {
                        let t = sc.documentView as! NSTableView
                        let tags = t.tableColumn(withIdentifier: .init(TrackColumn.tags.rawValue))
                        if route.screen == .playlists { #expect(tags == nil, "\(tag): playlists have no Tags column"); continue }
                        do {
                            #expect(tags?.isHidden == false, "\(tag): Tags column hidden at full screen")
                            // Chips draw in the visible rows.
                            if let i = t.tableColumns.firstIndex(where: { $0.identifier.rawValue == TrackColumn.tags.rawValue }),
                               let cell = t.view(atColumn: i, row: 0, makeIfNecessary: false) as? TagChipsCell {
                                #expect(cell.label.attributedStringValue.string.contains("Driving") || cell.label.attributedStringValue.string.contains("Pressing")
                                        || cell.label.attributedStringValue.string.contains("Bouncing"), "\(tag): chips \(cell.label.stringValue)")
                            }
                            for name in [TrackColumn.title, .artist, .bpm, .key, .time] {
                                let c = t.tableColumn(withIdentifier: .init(name.rawValue))
                                #expect(c?.isHidden == false, "\(tag): \(name) hidden by the Tags column")
                            }
                        }
                        let p = LibraryShellLayoutTests.lastColumnProblems(sc, h)
                        #expect(p.isEmpty, "\(tag): \(p)")
                    }
                    if route.screen == .library {
                        let ids = ["lib.filter", "lib.tagFilter", "lib.tagsColumn"]
                        let fr = Dictionary(uniqueKeysWithValues: ids.compactMap { id in h.frame(id).map { (id, $0) } })
                        #expect(fr.count == 3, "\(tag): header controls missing \(fr.keys)")
                        #expect(UIGeometry.overlaps(fr).isEmpty, "\(tag): header overlaps \(UIGeometry.overlaps(fr))")
                        #expect(UIGeometry.outside(fr, bounds: CGRect(origin: .zero, size: size)).isEmpty)
                        // The filter button shows its label (not squashed).
                        if let b = fr["lib.tagFilter"] { #expect(b.width >= 60, "\(tag): tag filter \(b.width) pt wide") }
                        LibraryShellLayoutTests.shot(h, "tags-library-\(Int(size.width))x\(Int(size.height))")
                    }
                    h.close()
                }
            }
        }
    }

    @Test func libraryFilterNarrowsEveryTab() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            Self.reset()
            defer { Self.reset() }
            let app = try Self.app(Route(.library, "songs"))
            let b = BrowseModel.shared
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
            defer { h.close() }
            h.pump(0.6)
            @MainActor func rows() -> Int { Self.trackTables(in: h.host).first.map(\.numberOfRows) ?? 0 }
            #expect(rows() == 60)
            #expect(h.frame("tagfilter.chips") == nil, "no chips while no filter is on")
            // Include Pressing (t1, t4, …: 20 tracks).
            b.trackFilter = TrackFilter(include: [11])
            h.pump(0.3)
            #expect(rows() == 20)
            #expect(h.frame("tagfilter.chips") != nil, "active filters show as chips")
            // All of Pressing + Male vox (i % 3 == 1 and i % 4 == 0: 4, 16, 28, 40, 52).
            b.trackFilter = TrackFilter(include: [11, 30], mode: .all)
            h.pump(0.3)
            #expect(rows() == 5)
            // Exclude, plus a BPM range (bpm = 120 + i % 10).
            b.trackFilter = TrackFilter(exclude: [30], bpm: BPMRange(min: 120, max: 121))
            h.pump(0.3)
            let expect = (0..<60).filter { $0 % 4 != 0 && (120 + $0 % 10) <= 121 }.count
            #expect(rows() == expect)
            // Half / double time: 60–61 matches 120–122 at double (half of 122 is 61).
            b.trackFilter = TrackFilter(bpm: BPMRange(min: 60, max: 61, halfDouble: true))
            h.pump(0.3)
            #expect(rows() == 18)
            b.trackFilter = TrackFilter(bpm: BPMRange(min: 60, max: 61))
            h.pump(0.3)
            #expect(rows() == 0, "without half / double time nothing at 60 BPM")
            // Liked and Artists narrow too.
            b.trackFilter = TrackFilter(include: [11])
            let liked = BrowseModel.shared.list(.liked, app.library).tracks.count
            #expect(liked == app.library.liked.filter { Int($0.dropFirst())! % 3 == 1 }.count)
            let artists = b.filterArtists(app.library, "")
            #expect(artists.count <= app.library.artists.count)
            #expect(artists.allSatisfy { a in app.library.tracks(indices: a.tracks).contains { app.tags.matches($0, b.trackFilter) } })
            // Clear.
            b.trackFilter = TrackFilter()
            h.pump(0.3)
            #expect(rows() == 60)
            // The Grouped view groups by the user's tags.
            b.songSort = .grouped
            b.groupCategory = 1
            h.pump(0.4)
            #expect(h.frame("lib.groups") != nil)
            b.trackFilter = TrackFilter(group: "Bouncing", groupCategory: 1)
            h.pump(0.3)
            #expect(rows() == 20)
        }
    }

    @Test func performBrowserTagFilter() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = try Self.app(Route(.perform))
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
            defer { h.close() }
            h.pump(0.8)
            #expect(h.frame("perf.tagFilter") != nil, "the Perform browser has the tag filter")
            let st = PerformBrowserState()
            st.tagFilter = TrackFilter(include: [12])
            var r = st.rows(app.library, app.playlists, genres: [:], match: nil)
            if st.isComputing { h.pump(0.5); r = st.rows(app.library, app.playlists, genres: [:], match: nil) }   // [sw-bugs] off main in the app
            #expect(r.count == 20 && r.allSatisfy { Int($0.id.dropFirst())! % 3 == 2 })
            st.tagFilter = TrackFilter()
        }
    }
}
}
