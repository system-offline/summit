import AppKit
import SummitKit
import SwiftUI
import Testing
@testable import Summit
@testable import SummitUI

/// Library, Playlists, Tags, Export and Controllers: small things that went wrong once.
extension UIQA {
@MainActor @Suite(.serialized) struct LibraryBugsTests {
    typealias Drag = SamplerTests.Drag

    // MARK: export

    static func volume(_ name: String, library: Bool = false) throws -> ExpVolume {
        let d = JSONDecoder(); d.keyDecodingStrategy = .convertFromSnakeCase
        return try d.decode(ExpVolume.self, from: Data(#"{"name":"\#(name)","path":"/scratch/\#(name)","summit_stick":false,"foreign_rekordbox":false,"holds_library":\#(library)}"#.utf8))
    }

    /// D59: a drive with the music library on it is never the target.
    @Test func theLibrarysDriveIsNeverATarget() throws {
        let m = ExpModel(core: nil)
        m.volumes = [try Self.volume("Music", library: true)]
        #expect(!m.volumes[0].usable)
        m.usbPath = "/scratch/Music"
        m.volumesChanged()
        #expect(m.usbPath == nil)
        m.volumes.append(try Self.volume("STICK"))
        m.usbPath = "/scratch/STICK"
        m.volumesChanged()
        #expect(m.usbPath == "/scratch/STICK")
    }

    /// D65: a playlist unticked inside a ticked folder isn't exported (a ticked folder exports all of it).
    @Test func untickingInsideAFolder() {
        let m = ExpModel(core: nil)
        func p(_ id: Int64, _ parent: Int64?, folder: Bool = false, export: Bool = false) -> ExpPlaylist {
            ExpPlaylist(id: id, parentId: parent, kind: folder ? "folder" : "playlist", name: "\(id)", export: export, count: 1)
        }
        m.playlists = [p(1, nil, folder: true), p(2, 1, folder: true, export: true), p(3, 2), p(4, 2), p(5, 1)]
        m.toggle(m.playlists[0])
        #expect(m.selected == [1, 2, 3, 4, 5])
        m.toggle(m.playlists[2])
        #expect(m.selected == [4, 5])
        #expect(m.whole([2]) == [2, 3, 4])
        m.selectFlagged()
        #expect(m.selected == [2, 3, 4])
    }

    // MARK: tables

    static func table(sort: TrackSort?, reorder: ((IndexSet, Int) -> Void)?, drop: (([String], Int) -> Void)?) throws -> (NSTableView, TrackTable.Coordinator) {
        let tracks = try UIQALibrary.payload(count: 6).tracks
        let c = TrackTable(tracks: tracks, selection: .constant([]), sort: .constant(sort), onReorder: reorder, onDropIDs: drop).makeCoordinator()
        c.rows = tracks
        let t = NSTableView(frame: NSRect(x: 0, y: 0, width: 300, height: 300))
        t.addTableColumn(NSTableColumn(identifier: .init("title")))
        t.dataSource = c; t.delegate = c; c.table = t
        t.reloadData()
        return (t, c)
    }

    /// D179: into a sorted list, songs go to the end (no line between two rows); unsorted, where the line is.
    @Test func dropsIntoASortedPlaylist() throws {
        for (sort, want) in [(TrackSort(.title), 6), (nil, 2)] as [(TrackSort?, Int)] {
            var got: [Int] = []
            let (t, c) = try Self.table(sort: sort, reorder: nil) { _, r in got.append(r) }
            let d = Drag(tracks: ["x"])
            #expect(c.tableView(t, validateDrop: d, proposedRow: 2, proposedDropOperation: .above) == .copy)
            #expect(c.tableView(t, acceptDrop: d, row: sort == nil ? 2 : -1, dropOperation: sort == nil ? .above : .on))
            #expect(got == [want])
        }
    }

    /// L66: the song dragged moves, whatever is selected.
    @Test func aDragMovesItsOwnSongs() throws {
        var got: [(IndexSet, Int)] = []
        let (t, c) = try Self.table(sort: nil, reorder: { got.append(($0, $1)) }, drop: nil)
        t.allowsMultipleSelection = true
        t.selectRowIndexes([0, 1], byExtendingSelection: false)
        let d = Drag(tracks: ["t4"]); d.source = t
        #expect(c.tableView(t, acceptDrop: d, row: 2, dropOperation: .above))
        #expect(got.count == 1 && got.first?.0 == IndexSet([4]) && got.first?.1 == 2)
    }

    /// D125: the row under the pointer goes dark when the songs leave the list.
    @Test func thePlaylistRowGoesDark() async throws {
        try await SharedStateGate.run {
            let (_, h, r) = try PlaylistRenameTests.setUp()
            defer { h.close() }
            let c = r.treeCoordinator
            c.dropRow = 1
            let t = try #require(ControllersAppKitTests.find(h.host, PLTreeTable.self))
            t.draggingExited(Drag(tracks: ["x"]))
            #expect(c.dropRow == -1)
        }
    }

    // MARK: tags

    /// D124: Return on a half-typed name adds the match, and never takes it off.
    @Test func returnOnAHalfTypedTagOnlyAdds() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = try TagsUITests.app(Route(.library, "songs"))
            let m = TagPanelModel(), s = app.tags
            m.query = "Driv"
            #expect(s.coverage(["t0", "t3"])[10] == 2)
            m.handle(.submit, ids: ["t0", "t3"], store: s)
            #expect(s.coverage(["t0", "t3"])[10] == 2, "Driving was taken off")
            m.handle(.submit, ids: ["t0", "t1"], store: s)
            #expect(s.coverage(["t0", "t1"])[10] == 2, "Driving goes on the one without it")
            m.cursor = 0
            m.handle(.toggle, ids: ["t0", "t1"], store: s)
            #expect((s.coverage(["t0", "t1"])[10] ?? 0) == 0, "picked with the arrows, it still toggles")
        }
    }

    // MARK: screens the app uses

    /// D74: "Mix in Perform" opens Perform on the playlist.
    @Test func mixInPerform() async throws {
        try await SharedStateGate.run {
            let (app, h, r) = try PlaylistRenameTests.setUp()
            let had = PerformBrowserState.current?.source
            defer { if let had { PerformBrowserState.current?.source = had }; h.close() }
            _ = r
            #expect(h.frame("pl.mixInPerform") != nil)
            PlaylistActions.mixInPerform(ShownPlaylist(key: "1", name: "Warm-up", ids: [], summit: app.playlists.playlist(1), rb: nil, mirror: nil), router: app.router)
            #expect(app.router.route.screen == .perform)
            #expect(PerformBrowserState.current?.source ?? PerformBrowserSource(key: FastPrefs.read("perform.src") as String? ?? "") == .playlist(1))
        }
    }

    /// D74: with audio off, Controllers shows the maps and what each control does; a click on a map shows that one.
    @Test func controllersWithAudioOff() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            if PerformModel.shared.audioOn { PerformModel.shared.stopAudio() }
            try #require(!PerformModel.shared.audioOn)
            let app = AppModel(route: Route(.controllers), snapshot: true)
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
            defer { h.close(); CtlModel.shared.previewID = nil }
            h.pump(1.5)
            let m = CtlModel.shared
            let f = try #require(ControllersAppKitTests.find(h.host, CKFunctionsView.self)), hd = try #require(ControllersAppKitTests.find(h.host, CKMapHeader.self))
            #expect(!f.isHidden && !hd.isHidden && h.frame("ctl.audioOffBanner") != nil)
            let other = try #require(m.builtin.last)
            m.previewID = other.id
            #expect(m.shownMap?.id == other.id && m.map == nil)
            let b = try #require(other.inputs.first)
            #expect(!m.bindings(b.action, deck: nil).isEmpty)
        }
    }

    /// D69: a library reload that moves the rows leaves the Map on its song.
    @Test func theMapFollowsItsSong() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = AppModel(route: Route(.library), snapshot: true)
            app.library.apply(try UIQALibrary.payload(count: 10))
            let m = MapModel(app: app)
            m.sync()
            m.current = 7
            var p = try UIQALibrary.payload(count: 10)
            p.tracks.removeFirst(3)
            app.library.apply(p)
            m.sync()
            #expect(m.current.map { app.library.tracks[$0].id } == "t7")
        }
    }
}
}
