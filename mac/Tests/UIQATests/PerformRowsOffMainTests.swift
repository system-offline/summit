import AppKit
import SummitKit
import SummitUI
import Testing
@testable import Summit

/// [warmups] In the app (Prewarm on) every recompute of Perform's browser rows runs off the main thread (the last list
/// stays up until the new one lands). Sort, search and source changes on the real pane, Prewarm enabled:
/// - the change goes off main (the old rows are still shown right after it; `isComputing`);
/// - the new rows land within two 60 Hz pumps, in the right order (checked against an independent filter / sort);
/// - typing fast: a stale result never replaces a newer one (the shown list only moves forward through the queries);
/// - the selection survives a sort and a search (a source change clears it, as before).
extension UIQA {
@MainActor @Suite(.serialized) struct PerformRowsOffMainTests {
    static let count = 600

    static func payload() throws -> LibraryPayload {
        let tracks = (0..<count).map { i in
            #"{"id":"t\#(i)","artist":"Artist \#(i % 7)","title":"Song \#(i) \#(["alpha", "beta", "gamma", "delta"][i % 4])","album":"Album \#(i % 3)","dur":\#(180 + (i * 37) % 600),"ext":"wav","bpm":\#(120 + i % 10),"key":"\#(1 + i % 12)A","audition":60,"liked":false,"added":1792302055,"no":null}"#
        }.joined(separator: ",")
        let liked = (0..<count).filter { $0 % 5 == 0 }.map { #""t\#($0)""# }.joined(separator: ",")
        let json = #"{"tracks":[\#(tracks)],"spaces":{},"clusters":{},"families":{},"spaceList":[],"defaultSpace":"","playlists":[],"folders":[],"liked":[\#(liked)],"rbPlaylists":[],"rekordbox":{}}"#
        return try JSONDecoder().decode(LibraryPayload.self, from: Data(json.utf8))
    }

    /// Independent of PerformBrowserJob: the same documented rules written plainly (words all in title / artist /
    /// album; "time" by duration then library order, descending = reversed).
    static func expected(_ src: [Track], query: String, byTime ascending: Bool?) -> [String] {
        let words = PerformBrowserState.fold(query).split(separator: " ").map(String.init)
        var ts = src.filter { t in
            let h = PerformBrowserState.fold("\(t.title) \(t.artist) \(t.album) ")
            return words.allSatisfy { h.contains($0) }
        }
        if let asc = ascending {
            ts.sort { ($0.dur, $0.index) < ($1.dur, $1.index) }
            if !asc { ts.reverse() }
        }
        return ts.map(\.id)
    }

    @Test func rowsLandOffMainInOrder() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            UIQAEnv.setUp()
            try await PerformLayoutTests.load(2)
            Prewarm.reset(); Prewarm.enabled = true
            defer { Prewarm.reset() }
            let app = AppModel(route: Route(.perform), snapshot: true)
            app.library.apply(try Self.payload())
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
            defer { h.close() }
            h.pump(1.0)
            let pane = try #require(PerformBrowserPaneView.onScreen)
            let st = pane.state
            let lib = app.library
            #expect(lib.tracks.count == Self.count)
            st.source = .all; st.appliedQuery = ""; st.query = ""
            st.sorts["all"] = PerformBrowserSort(column: "time", ascending: true)
            h.pump(0.3)
            #expect(pane.shownRowIDs == Self.expected(lib.tracks, query: "", byTime: true), "the first list")

            /// A change, then: off main (old rows still up), landed within two 60 Hz pumps, correct.
            @MainActor func check(_ what: String, _ w: [String], _ change: () -> Void) {
                let before = pane.shownRowIDs
                change()
                pane.refresh()   // the pane's own observation would do this in the same run-loop turn
                if w != before {
                    #expect(pane.shownRowIDs == before, "\(what): rows changed on the main thread (not off main)")
                    #expect(st.isComputing, "\(what): no row job running")
                }
                var pumps = 0
                while pane.shownRowIDs != w, pumps < 2 { h.pump(1.0 / 60); pumps += 1 }
                #expect(pane.shownRowIDs == w, "\(what): rows wrong or not landed after \(pumps) pumps (\(pane.shownRowIDs.count) vs \(w.count))")
                print("[warmups] \(what): landed after \(pumps) pump(s), \(w.count) rows")
            }

            // Selection kept across a sort and a search.
            let sel: Set<String> = ["t5", "t40", "t41"]
            st.selection = sel
            check("sort time descending", Self.expected(lib.tracks, query: "", byTime: false)) {
                st.sorts["all"] = PerformBrowserSort(column: "time", ascending: false)
            }
            #expect(st.selection == sel, "the selection didn't survive the sort")
            check("search beta", Self.expected(lib.tracks, query: "beta", byTime: false)) { st.appliedQuery = "beta" }
            #expect(st.selection == sel, "the selection didn't survive the search")
            check("search beta artist 3", Self.expected(lib.tracks, query: "beta artist 3", byTime: false)) { st.appliedQuery = "beta artist 3" }
            check("source liked, sort time", Self.expected(lib.likedTracks, query: "beta artist 3", byTime: true)) {
                st.sorts["liked"] = PerformBrowserSort(column: "time", ascending: true)
                st.source = .liked
            }
            check("liked, by title", Self.expected(lib.likedTracks, query: "beta", byTime: true).sorted {
                (lib.track(id: $0)?.title ?? "").localizedStandardCompare(lib.track(id: $1)?.title ?? "") == .orderedAscending
            }) {
                st.appliedQuery = "beta"
                st.sorts["liked"] = PerformBrowserSort(column: "title", ascending: true)
            }
            #expect(st.selection.isEmpty, "a source change clears the selection (as before)")

            // Typing fast: one query per run-loop turn (no time for most jobs to finish); the shown list may skip
            // queries but never goes back to an older one, and ends on the last.
            st.source = .all; st.appliedQuery = ""; h.pump(0.3)
            let typed = ["s", "so", "son", "song", "song 1", "song 12", "song 12 g", "song 12 ga", "song 12 gam", "song 1 del", "song 1 delta artist"]
            let wants = typed.map { Self.expected(lib.tracks, query: $0, byTime: false) }
            var last = -1
            for (i, q) in typed.enumerated() {
                st.appliedQuery = q
                pane.refresh()
                RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.0005))
                // Queries with the same rows (every title has "song") are interchangeable: the newest one counts.
                let shown = pane.shownRowIDs
                if let k = wants.indices.last(where: { wants[$0] == shown }) {
                    if k < last { Issue.record("typing: after \"\(q)\" (\(i)) the list went back to \"\(typed[k])\"") }
                    last = max(last, k)
                }
            }
            var pumps = 0
            while pane.shownRowIDs != wants.last!, pumps < 2 { h.pump(1.0 / 60); pumps += 1 }
            #expect(pane.shownRowIDs == wants.last!, "typing: the last query's rows didn't land (\(pumps) pumps)")
            h.pump(0.3)
            #expect(pane.shownRowIDs == wants.last!, "typing: a stale result replaced the last query's rows")
        }
        }
    }
}
}
