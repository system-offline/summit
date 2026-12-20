import Foundation
import Testing
@testable import SummitKit

// Playlists agent: the folder outline, drag-to-file rules, mirror detection, stats, edits that keep off-map
// tracks, and Tree mode's state (planting, growing, pruning, layout, persistence).

private let F = [Folder(id: 1, name: "Gig"), Folder(id: 2, name: "warmup", parent: 1), Folder(id: 3, name: "Afters", parent: 1),
                 Folder(id: 4, name: "Deep", parent: 2)]
private let P = [Playlist(id: 10, name: "b-side", folder: 2), Playlist(id: 11, name: "A list", folder: 2),
                 Playlist(id: 12, name: "Top", folder: nil), Playlist(id: 13, name: "Lost", folder: 99),
                 Playlist(id: 14, name: "Deepest", folder: 4)]

@Suite struct PlaylistOutline {
    @Test func subfoldersFirstThenPlaylistsByName() {
        let rows = PlaylistLogic.outline(playlists: P, folders: F, closed: [])
        #expect(rows == [
            .folder(id: 1, depth: 0, count: 3, open: true),
            .folder(id: 3, depth: 1, count: 0, open: true),
            .folder(id: 2, depth: 1, count: 3, open: true),
            .folder(id: 4, depth: 2, count: 1, open: true),
            .playlist(id: 14, depth: 3),
            .playlist(id: 11, depth: 2),
            .playlist(id: 10, depth: 2),
            .playlist(id: 13, depth: 0),   // dangling folder id → top level
            .playlist(id: 12, depth: 0),
        ])
    }

    @Test func closedFoldersHideContents() {
        let rows = PlaylistLogic.outline(playlists: P, folders: F, closed: [2])
        #expect(rows.contains(.folder(id: 2, depth: 1, count: 3, open: false)))
        #expect(!rows.contains(.playlist(id: 10, depth: 2)))
        #expect(!rows.contains { if case .folder(4, _, _, _) = $0 { return true } else { return false } })
    }

    @Test func folderMovesRefuseCycles() {
        #expect(PlaylistLogic.descendants(of: 1, folders: F) == [1, 2, 3, 4])
        #expect(!PlaylistLogic.canMove(folder: 1, into: 4, folders: F))   // into its own grandchild
        #expect(!PlaylistLogic.canMove(folder: 2, into: 2, folders: F))   // into itself
        #expect(!PlaylistLogic.canMove(folder: 2, into: 1, folders: F))   // already there
        #expect(PlaylistLogic.canMove(folder: 4, into: 3, folders: F))
        #expect(PlaylistLogic.canMove(folder: 2, into: nil, folders: F))
        #expect(!PlaylistLogic.canMove(folder: 1, into: nil, folders: F))
        #expect(PlaylistLogic.ancestors(of: 4, folders: F) == [4, 2, 1])
    }

    @Test func rekordboxTree() {
        let rb = [RBPlaylist(id: "rb:0", key: "a", name: "One", folders: ["Gig", "Warm"], total: 3, kind: "rekordbox", ids: []),
                  RBPlaylist(id: "rb:1", key: "b", name: "Two", folders: [], total: 1, kind: "rekordbox", ids: []),
                  RBPlaylist(id: "rb:2", key: "c", name: "Three", folders: ["Gig"], total: 1, kind: "rekordbox", ids: [])]
        let rows = PlaylistLogic.rbOutline(rb, closed: [])
        #expect(rows == [
            .rbFolder(key: "rb", name: "rekordbox", depth: 0, count: 3, open: true),
            .rbFolder(key: "rb/Gig", name: "Gig", depth: 1, count: 2, open: true),
            .rbFolder(key: "rb/Gig/Warm", name: "Warm", depth: 2, count: 1, open: true),
            .rbPlaylist(id: "rb:0", depth: 3),
            .rbPlaylist(id: "rb:2", depth: 2),
            .rbPlaylist(id: "rb:1", depth: 1),
        ])
        #expect(PlaylistLogic.rbOutline(rb, closed: ["rb/Gig"]).count == 3)
    }
}

@Suite struct PlaylistEdits {
    @Test func mirrorFollowsUntilChanged() {
        let data: JSONValue = ["rekordbox": ["Gig", "Warm"], "key": "k1", "total": 12, "v": 3]
        let rb = [RBPlaylist(id: "rb:7", key: "k1", name: "Warm", folders: ["Gig"], total: 12, kind: "rekordbox", ids: [])]
        let m = PlaylistLogic.mirror(of: Playlist(id: 1, name: "Warm", data: data, version: 3), rb: rb)
        #expect(m == PlaylistLogic.Mirror(following: true, path: ["Gig", "Warm"], total: 12, rbID: "rb:7"))
        let changed = PlaylistLogic.mirror(of: Playlist(id: 1, name: "Warm", data: data, version: 4), rb: [])
        #expect(changed?.following == false && changed?.rbID == nil)
        #expect(PlaylistLogic.mirror(of: Playlist(id: 2, name: "Mine"), rb: rb) == nil)
    }

    @Test func statsUsePercentileBPM() {
        let ts = (0..<11).map { Track(id: "\($0)", artist: "", title: "", dur: 60, bpm: $0 == 0 ? 60 : $0 == 10 ? 180 : 120 + $0) }
        let s = PlaylistLogic.stats(ts)
        #expect(s.count == 11 && s.seconds == 660)
        #expect(s.bpm == 121...129)       // the 60 and 180 outliers are outside the 10th–90th percentile
        #expect(PlaylistLogic.stats([]).bpm == nil)
        #expect(PlaylistLogic.duration(3725) == "1:02:05")
        #expect(PlaylistLogic.duration(65) == "1:05")
    }

    @Test func reorderKeepsOffMapTracksAtTheEnd() {
        let ids = ["a", "x", "b", "c", "y"]          // x, y aren't on the map
        let vis: (String) -> Bool = { !["x", "y"].contains($0) }
        #expect(PlaylistLogic.reorder(ids, visible: vis, positions: [2], to: 0) == ["c", "a", "b", "x", "y"])
        #expect(PlaylistLogic.reorder(ids, visible: vis, positions: [0], to: 3) == ["b", "c", "a", "x", "y"])
    }

    @Test func insertAtVisibleRowSkipsDuplicates() {
        let ids = ["a", "x", "b"]
        let vis: (String) -> Bool = { $0 != "x" }
        #expect(PlaylistLogic.insert(["n", "a"], into: ids, visible: vis, at: 1) == ["a", "x", "n", "b"])
        #expect(PlaylistLogic.insert(["n"], into: ids, visible: vis, at: nil) == ["a", "x", "b", "n"])
        #expect(PlaylistLogic.insert(["a"], into: ids, visible: vis, at: 0) == nil)
        #expect(PlaylistLogic.insert(["n"], into: [], visible: vis, at: 0) == ["n"])
    }

    @Test func placeMovesOrInserts() {
        let vis: (String) -> Bool = { $0 != "x" }
        #expect(PlaylistLogic.place("c", in: ["a", "b", "c", "x"], visible: vis, at: 0) == ["c", "a", "b", "x"])
        #expect(PlaylistLogic.place("a", in: ["a", "b", "c"], visible: vis, at: 3) == ["b", "c", "a"])
        #expect(PlaylistLogic.place("n", in: ["a", "b"], visible: vis, at: 1) == ["a", "n", "b"])
    }

    @Test func names() {
        #expect(PlaylistLogic.uniqueName("New playlist", taken: ["Other"]) == "New playlist")
        #expect(PlaylistLogic.uniqueName("New playlist", taken: ["new playlist", "New playlist 2"]) == "New playlist 3")
    }

    @Test func ago() {
        let now = 1_000_000.0
        #expect(PlaylistLogic.ago(now - 30, now: now) == (1, .min))
        #expect(PlaylistLogic.ago(now - 7200, now: now) == (2, .h))
        #expect(PlaylistLogic.ago(now - 47 * 3600, now: now) == (47, .h))
        #expect(PlaylistLogic.ago(now - 5 * 86400, now: now) == (5, .d))
    }
}

@Suite struct TreeLogic {
    func grown() -> TreeState {
        var s = TreeState()
        let r = s.plant(index: 0, tid: "r")
        s.addChildren(r, [(1, "a"), (0, "r"), (2, "b"), (3, "c")], limit: 2)   // skips the root itself, stops at 2
        return s
    }

    @Test func growSkipsAncestorsAndExistingChildren() {
        var s = grown()
        let r = s.roots[0]
        #expect(s.nodes[r]!.kids.compactMap { s.nodes[$0]?.tid } == ["a", "b"])
        #expect(s.nodes[r]!.open)
        let a = s.nodes[r]!.kids[0]
        #expect(s.lineage(a) == ["a", "r"])
        #expect(s.request(for: a, want: 8) == 10)
        s.addChildren(a, [(0, "r"), (1, "a"), (4, "d")], limit: 8)
        #expect(s.nodes[a]!.kids.compactMap { s.nodes[$0]?.tid } == ["d"])
        s.addChildren(r, [(2, "b"), (3, "c")], limit: 8)                      // "more like this"
        #expect(s.nodes[r]!.kids.compactMap { s.nodes[$0]?.tid } == ["a", "b", "c"])
        #expect(s.visible().map(\.tid) == ["r", "a", "d", "b", "c"])
        s.setOpen(a, false)
        #expect(s.visible().map(\.tid) == ["r", "a", "b", "c"])
    }

    /// [fixlib] QA bug 12: two files of one song ("Walk On · U2" twice) never show as two sibling rows, nor as a
    /// neighbour of itself.
    @Test func growSkipsDuplicateSongs() {
        let songs = ["r": TreeState.songKey(title: "Walk On", artist: "U2"), "a": TreeState.songKey(title: "walk  on", artist: "u2"),
                     "b": TreeState.songKey(title: "Wild Honey", artist: "U2"), "c": TreeState.songKey(title: "Wild Honey", artist: "U2"),
                     "d": TreeState.songKey(title: "One", artist: "U2")]
        var s = TreeState()
        let r = s.plant(index: 0, tid: "r")
        s.addChildren(r, [(1, "a"), (2, "b"), (3, "c"), (4, "d")], limit: 8, song: { songs[$0] })
        #expect(s.nodes[r]!.kids.compactMap { s.nodes[$0]?.tid } == ["b", "d"])
        let ids = s.nodes[r]!.kids
        #expect(Set(ids).count == ids.count)
    }

    @Test func removeSubtreeMovesFocus() {
        var s = grown()
        let r = s.roots[0], a = s.nodes[r]!.kids[0]
        s.addChildren(a, [(4, "d")], limit: 1)
        s.focus = s.nodes[a]!.kids[0]
        s.remove(a)
        #expect(s.nodes.count == 2)
        #expect(s.focus == r)
        s.remove(r)
        #expect(s.isEmpty && s.nodes.isEmpty && s.focus == nil)
    }

    @Test func pruneDropsMovedTracks() {
        var s = grown()
        s.prune { i, tid in !(i == 1 && tid == "a") }
        #expect(s.visible().map(\.tid) == ["r", "b"])
    }

    @Test func layoutCentresParentsOnChildren() {
        var s = grown()
        let L = s.layout()
        let r = s.roots[0], kids = s.nodes[r]!.kids
        let ya = L.pos[kids[0]]!.y + TreeState.cardH / 2, yb = L.pos[kids[1]]!.y + TreeState.cardH / 2
        #expect(abs((L.pos[r]!.y + TreeState.rootH / 2) - (ya + yb) / 2) < 0.001)
        #expect(L.pos[kids[0]]!.x == TreeState.column)
        #expect(L.more[r] != nil)
        let r2 = s.plant(index: 9, tid: "z")
        let L2 = s.layout()
        #expect(L2.pos[r2]!.y > L2.pos[kids[1]]!.y + TreeState.treeGap)   // the second tree goes below the first
    }

    @Test func roundTripsThroughJSON() throws {
        var s = grown()
        s.branch = 12; s.plId = 5; s.cam = TreeCamera(x: 10, y: -4, s: 0.5)
        let back = try JSONDecoder().decode(TreeState.self, from: JSONEncoder().encode(s))
        #expect(back == s)
        // A saved state with a dangling child id loads cleanly.
        let json = #"{"nodes":{"1":{"id":1,"i":0,"tid":"r","kids":[7],"open":true,"depth":0}},"roots":[1,3],"focus":7}"#
        let t = try JSONDecoder().decode(TreeState.self, from: Data(json.utf8))
        #expect(t.roots == [1] && t.nodes[1]!.kids.isEmpty && t.focus == nil && t.seq == 1 && t.branch == 8)
    }
}
