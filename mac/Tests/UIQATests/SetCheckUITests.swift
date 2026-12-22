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
            let opts = PLSetCheckPrefs.options
            defer { PLSetCheckPrefs.options = opts }
            PLSetCheckPrefs.options = .init()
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
            @MainActor func said(_ a: Int, _ b: Int) -> String {
                let t = [app.library.tracks[3], app.library.tracks[4]].enumerated().map { k, x in var x = x; x.bpm = k == 0 ? a : b; x.artist = "\(k)"; return x }
                return SetCheckS.text(SetCheck.items(t)[0], t)
            }
            #expect(said(134, 85) == "134 → 85 BPM: 85 counts as 170, +27 %")
            #expect(said(140, 90) == "140 → 90 BPM: 90 counts as 180, +29 %")
            #expect(said(86, 151) == "86 → 151 BPM: 151 counts as 75.5, −12 %")
            // A bridge song lands between the two, as one undo step.
            let v = PLSetCheckView(app: app, tracks: app.library.tracks(ids: ["t0", "t1", "t2", "t3", "t4"]), playlist: 1)
            app.undoManager.removeAllActions()
            v.add(app.library.tracks[6], before: app.library.tracks[3])
            #expect(app.playlists.playlist(1)?.ids == ["t0", "t1", "t2", "t6", "t3", "t4"])
            #expect(v.items.count == 2, "129 → 140 is still a jump: \(v.items)")
            // The choices: remembered, and each works alone.
            v.limits.onSelect(16); #expect(v.items.map(\.row) == [2], "9 % isn't over 16")
            #expect(PLSetCheckView(app: app, tracks: app.library.tracks(ids: ["t0", "t1", "t2", "t6", "t3", "t4"]), playlist: 1).items.count == 1, "remembered")
            v.artistToggle.handler?(); #expect(v.items.isEmpty)
            v.limits.onSelect(8); #expect(v.items.map(\.row) == [4])
            v.tempoToggle.handler?(); #expect(v.items.isEmpty)
        }
    }

    /// Esc closes the popover, and it is transient (AppKit closes those on a click outside; the test app is never
    /// active, so that click itself can't be tested here).
    @Test func escAndOutsideClickClose() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let (app, _) = Self.small()
            let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
            defer { h.close() }
            h.pump(0.6)
            let d = try #require(Self.detail(h.window.contentView!))
            d.openSetCheck(); h.pump(0.1)
            let p = try #require(d.setCheckPopover), w = try #require(p.contentViewController?.view.window)
            #expect(p.isShown && p.behavior == .transient)
            #expect(w.firstResponder === p.contentViewController?.view, "keys reach it: \(String(describing: w.firstResponder))")
            let e = try #require(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: w.windowNumber, context: nil,
                                                  characters: "\u{1b}", charactersIgnoringModifiers: "\u{1b}", isARepeat: false, keyCode: 53))
            w.sendEvent(e); h.pump(0.1)
            #expect(!p.isShown, "Esc closes it")
        }
    }

    /// The bridge view of a playlist that follows rekordbox says so; a plain one doesn't.
    @Test func bridgeSaysItStopsFollowingRekordbox() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            for mirrored in [true, false] {
                let (app, _) = Self.small(data: mirrored ? ["rekordbox": ["Micros"], "key": "k", "v": 3] : nil)
                let v = PLSetCheckView(app: app, tracks: app.library.tracks(ids: ["t0", "t1", "t2", "t3", "t4"]), playlist: 1)
                #expect(v.warning.isHidden)
                v.showBridge(3)
                for _ in 0..<300 where v.rows.isEmpty { try await Task.sleep(for: .milliseconds(10)) }
                v.layoutSubtreeIfNeeded()
                #expect(!v.rows.isEmpty && v.warning.isHidden == !mirrored)
                if mirrored, let r = v.rows.first {
                    #expect(r.buttons.last?.toolTip?.contains("follows rekordbox") == true)
                    #expect(!v.warning.frame.intersects(r.convert(r.bounds, to: v)) && v.bounds.contains(v.warning.frame))
                }
            }
        }
    }

    /// A small library whose sound search answers from `Near` (rows 5 and 6, or what it is set to).
    static func small(route: Route = Route(.playlists, "1"), data: JSONValue? = nil) -> (AppModel, LibraryPayload) {
        let c = URLSessionConfiguration.ephemeral
        c.protocolClasses = [Near.self]
        Near.calls = 0; Near.answer = "[5,6]"
        let app = AppModel(api: APIClient(base: URL(string: "http://near.test/")!, configuration: c), route: route, snapshot: true)
        let bpm = [120, 122, 122, 140, 141, 128, 129]
        var p = LibraryPayload(tracks: (0..<7).map { Track(id: "t\($0)", artist: "Artist \($0)", title: "Song \($0)", dur: 200, bpm: bpm[$0], key: "8A", index: $0) })
        p.playlists = [Playlist(id: 1, name: "Gig", data: data, ids: ["t0", "t1", "t2", "t3", "t4"], version: 3)]
        app.library.apply(p); app.playlists.apply(p)
        return (app, p)
    }
    final class Near: URLProtocol {
        nonisolated(unsafe) static var answer = "[5,6]"
        nonisolated(unsafe) static var calls = 0
        nonisolated(unsafe) static var lists = 0
        nonisolated(unsafe) static var playlists = "[]"
        override class func canInit(with request: URLRequest) -> Bool { true }
        override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
        override func startLoading() {
            let path = request.url!.path
            var body = "{}"
            if path.contains("neighbor") { Self.calls += 1; body = Self.answer }
            if path.hasSuffix("/api/playlists") { Self.lists += 1; body = Self.playlists }
            if path.hasSuffix("/api/folders") { body = "[]" }
            client?.urlProtocol(self, didReceive: HTTPURLResponse(url: request.url!, statusCode: 200, httpVersion: nil, headerFields: nil)!, cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: Data(body.utf8))
            client?.urlProtocolDidFinishLoading(self)
        }
        override func stopLoading() {}
    }

    /// The Similar page and its answers belong to the song: a library reload that moves the rows keeps the page on it,
    /// and an answer (row numbers) from before the reload is not used again.
    @Test func similarStaysOnItsSongWhenRowsMove() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let (app, p) = Self.small(route: Route(.search))
            TagsUI.shared.install(app, load: false)
            BrowseModel.shared.clearNeighbours()
            LibraryActions(model: app).similar("t3")
            #expect(app.router.route.param == "similar:t3")
            let c = SearchViewController(app: app, router: app.router)
            _ = c.view
            @MainActor func settled(_ n: Int) async throws { for _ in 0..<300 { if Near.calls >= n && !c.sim.isEmpty { break }; try await Task.sleep(for: .milliseconds(10)) }; try await Task.sleep(for: .milliseconds(50)) }
            #expect(c.seedIndex == 3)
            c.shellScreenDidShow()
            try await settled(1)
            #expect(app.library.tracks(indices: c.sim).map(\.id) == ["t5", "t6"])
            Near.answer = "[6,7]"
            var q = p
            q.tracks = [Track(id: "new", artist: "N", title: "New", dur: 1, bpm: 100, key: "1A", index: 0)] + p.tracks.map { var t = $0; t.index += 1; return t }
            app.library.apply(q)
            #expect(c.seedIndex == 4, "still song t3")
            try await settled(2)
            #expect(Near.calls == 2, "asked again: the kept answer named other rows")
            #expect(app.library.tracks(indices: c.sim).map(\.id) == ["t5", "t6"])
            // Only rows after the song move: its own row number is the same, the answer isn't.
            Near.answer = "[7,8]"
            q.tracks.insert(Track(id: "new2", artist: "N", title: "New 2", dur: 1, bpm: 100, key: "1A", index: 5), at: 5)
            for i in q.tracks.indices { q.tracks[i].index = i }
            app.library.apply(q)
            #expect(c.seedIndex == 4)
            try await settled(3)
            #expect(Near.calls == 3, "the kept answer named other rows")
            #expect(app.library.tracks(indices: c.sim).map(\.id) == ["t5", "t6"])
            c.shellScreenDidHide()
        }
    }

    /// "Play from here" plays on in the order on screen (a sorted column), not the playlist's own.
    @Test func playFromHereFollowsTheOrderOnScreen() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let (app, _) = Self.small()
            let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
            defer { h.close() }
            h.pump(0.6)
            let d = try #require(Self.detail(h.window.contentView!))
            d.sort = TrackSort(.bpm, ascending: false); d.updateTable(); h.pump(0.2)
            let order = try #require(d.tableBox).displayedTracks.map(\.id)
            #expect(order == ["t4", "t3", "t2", "t1", "t0"] || order == ["t4", "t3", "t1", "t2", "t0"])
            var ran = false
            for case .action(let title, _, _, _, let run) in d.makeTable().menu?(["t3"]) ?? [] where title == PLS.playFromHere { run(); ran = true }
            #expect(ran && app.player.queue == order && app.player.currentID == "t3")
            app.player.pause()
        }
    }

    /// An open smart playlist asks the core again when tags or likes change (once per burst).
    @Test func openSmartPlaylistFollowsLikes() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let (app, p) = Self.small()
            func list(_ ids: String) -> String { #"[{"id":1,"name":"Liked ones","kind":"smart","data":{"rules":{"v":1,"root":{"all":[]}}},"ids":[\#(ids)],"version":1,"updated":1}]"# }
            var q = p
            q.playlists = try JSONDecoder().decode([Playlist].self, from: Data(list(#""t0""#).utf8))
            app.library.apply(q); app.playlists.apply(q)
            Near.playlists = list(#""t0""#); Near.lists = 0
            let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
            defer { h.close() }
            h.pump(0.8)
            let d = try #require(Self.detail(h.window.contentView!))
            #expect(d.isSmart && d.tracks.map(\.id) == ["t0"])
            // Selecting it asks once; that is over before the likes.
            for _ in 0..<60 { h.pump(0.01); try await Task.sleep(for: .milliseconds(10)) }
            #expect(Near.lists >= 1)
            let before = Near.lists
            Near.playlists = list(#""t0","t2""#)
            app.library.setLiked("t2", true); app.library.setLiked("t3", true)
            for _ in 0..<40 where d.tracks.count < 2 { h.pump(0.05); try await Task.sleep(for: .milliseconds(10)) }
            #expect(d.tracks.map(\.id) == ["t0", "t2"], "the list follows")
            #expect(Near.lists == before + 1, "one read for two likes")
        }
    }

    @Test func misspeltFilterShowsTheClosestSpelling() async throws {
        try await SharedStateGate.run {
            let lib = LibraryStore(api: AppModel(snapshot: true).api)
            lib.apply(LibraryPayload(tracks: [Track(id: "a", artist: "Beyoncé", title: "Halo", bpm: 80, key: "9B"), Track(id: "b", artist: "Jay-Z", title: "99 Problems", bpm: 85, index: 1)]))
            let b = BrowseModel.shared, saved = b.trackFilter
            defer { b.filter = ""; b.trackFilter = saved }
            b.trackFilter = TrackFilter(); b.likeSeed = nil
            b.filter = "beyonse"
            #expect(b.listResult(.songs, lib).spelled == "beyonce")
            #expect(b.list(.songs, lib).tracks.map(\.id) == ["a"])
            b.filter = "beyonce"
            #expect(b.listResult(.songs, lib).spelled == nil && b.list(.songs, lib).tracks.map(\.id) == ["a"])
            // [swlib] "80" then "80-90": a range isn't a part of what "80" matched as text.
            b.filter = "80"
            #expect(b.list(.songs, lib).tracks.map(\.id) == ["a"])
            b.filter = "80-90"
            #expect(Set(b.list(.songs, lib).tracks.map(\.id)) == ["a", "b"])
            b.filter = "jayz"
            #expect(b.list(.songs, lib).tracks.map(\.id) == ["b"])
        }
    }
}
}
