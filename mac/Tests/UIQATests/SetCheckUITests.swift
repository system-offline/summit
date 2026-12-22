import AppKit
import SummitKit
import SwiftUI
import Testing
@testable import Summit
@testable import SummitUI

/// [swlib] Playlists › Set check in the real screen: the button is there at both full-screen sizes, the popover lists the
/// jumps, a line selects its rows, a bridge song goes between the two (undoable), and a renamed filter shows its spelling.
extension UIQA {
@MainActor @Suite(.serialized) struct SetCheckUITests {
    static func detail(_ v: NSView) -> PLDetailView? {
        if let d = v as? PLDetailView { return d }
        for s in v.subviews { if let d = detail(s) { return d } }
        return nil
    }

    @Test func checkSelectAndBridge() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let bpm = [120, 122, 122, 140, 141, 128, 129]
            let app = AppModel(route: Route(.playlists, "1"), snapshot: true)
            var p = LibraryPayload(tracks: (0..<7).map { Track(id: "t\($0)", artist: "Artist \($0 == 2 ? 1 : $0)", title: "Song \($0)", dur: 200, bpm: bpm[$0], key: "8A", index: $0) })
            p.playlists = [Playlist(id: 1, name: "Gig", ids: ["t0", "t1", "t2", "t3", "t4"], version: 3)]
            app.library.apply(p)
            app.playlists.apply(p)
            for size in [CGSize(width: 1512, height: 982), CGSize(width: 1512, height: 945)] {
                let h = UIHost(size: size) { RootView().environment(app) }
                defer { h.close() }
                h.pump(0.6)
                let d = try #require(Self.detail(h.window.contentView!))
                let b = try #require(d.actionButtons.first { $0.title == SetCheckS.button })
                #expect(b.isEnabled && d.header.bounds.contains(b.frame), "Set check inside the header at \(size)")
                for (i, x) in d.actionButtons.enumerated() { for y in d.actionButtons.dropFirst(i + 1) { #expect(!x.frame.intersects(y.frame)) } }
                d.openSetCheck(); h.pump(0.1)
                let v = try #require(d.setCheckPopover?.contentViewController?.view as? PLSetCheckView)
                #expect(v.items == [.init(row: 2, note: .artist("Artist 1", 1)), .init(row: 3, note: .tempo((140.0 / 122 - 1) * 100))])
                #expect(v.rows[1].title.stringValue == "122 → 140 BPM, +15 %")
                v.rows[1].click?(); h.pump(0.05)
                #expect(d.selection == ["t2", "t3"])
                #expect(d.setCheckPopover?.isShown == true, "a click on a line keeps the list open")
                d.setCheckPopover?.close()
                d.setSelection([])
            }
            let two = [app.library.tracks[3], Track(id: "x", artist: "Q", title: "Slow", bpm: 90)]
            #expect(SetCheckS.text(SetCheck.items(two)[0], two) == "140 → 90 BPM, +29 % in double time")
            // A bridge song lands between the two, as one undo step.
            let v = PLSetCheckView(app: app, tracks: app.library.tracks(ids: ["t0", "t1", "t2", "t3", "t4"]), playlist: 1)
            app.undoManager.removeAllActions()
            v.add(app.library.tracks[6], before: app.library.tracks[3])
            #expect(app.playlists.playlist(1)?.ids == ["t0", "t1", "t2", "t6", "t3", "t4"])
            #expect(v.items.count == 2, "129 → 140 is still a jump: \(v.items)")
        }
    }

    @Test func misspeltFilterShowsTheClosestSpelling() async throws {
        try await SharedStateGate.run {
            let lib = LibraryStore(api: AppModel(snapshot: true).api)
            lib.apply(LibraryPayload(tracks: [Track(id: "a", artist: "Beyoncé", title: "Halo"), Track(id: "b", artist: "Jay-Z", title: "99 Problems", index: 1)]))
            let b = BrowseModel.shared, saved = b.trackFilter
            defer { b.filter = ""; b.trackFilter = saved }
            b.trackFilter = TrackFilter(); b.likeSeed = nil
            b.filter = "beyonse"
            #expect(b.listResult(.songs, lib).spelled == "beyonce")
            #expect(b.list(.songs, lib).tracks.map(\.id) == ["a"])
            b.filter = "beyonce"
            #expect(b.listResult(.songs, lib).spelled == nil && b.list(.songs, lib).tracks.map(\.id) == ["a"])
            b.filter = "jayz"
            #expect(b.list(.songs, lib).tracks.map(\.id) == ["b"])
        }
    }
}
}
