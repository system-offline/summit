import AppKit
import SummitKit
import SwiftUI
import Testing
@testable import Summit
@testable import SummitUI

/// [swlib] Playlists shows its rows, in the list of playlists and in the track table, down to the bottom of both: on a
/// first visit to a far-down playlist that follows rekordbox (a scrolled list, a taller header), with the Set check
/// popover open, and on later visits. With `Prewarm` as in the app, and with idle steps that never finish: rows on
/// screen must not wait for them (they did, and for 0.5 s after each input).
extension UIQA {
@MainActor @Suite(.serialized) struct PlaylistRowsDrawnTests {
    static func root(_ v: NSView) -> PlaylistsRootView? {
        if let r = v as? PlaylistsRootView { return r }
        for s in v.subviews { if let r = root(s) { return r } }
        return nil
    }
    static func mirrored(_ i: Int) -> Playlist {
        Playlist(id: i, name: String(format: "GS %03d", i), data: ["rekordbox": ["GS", .string("GS \(i)")], "key": .string("k\(i)"), "total": 60, "v": 1],
                 ids: (0..<60).map { "t\(($0 * 7 + i) % 4000)" }, version: 1)
    }

    /// Rows of `t` that are really there within `r` (window coordinates): a row view, in the window, with something
    /// bright drawn in its band of the picture.
    static func drawn(_ t: NSTableView, in rep: NSBitmapImageRep, host: NSView) -> Int {
        let vis = t.visibleRect
        guard vis.height > 1 else { return 0 }
        let k = CGFloat(rep.pixelsWide) / host.bounds.width
        var n = 0
        for row in IndexSet(integersIn: Range(t.rows(in: vis)) ?? 0..<0) {
            guard let v = t.rowView(atRow: row, makeIfNecessary: false), !v.isHiddenOrVeiled, v.frame.height > 0 else { continue }
            var b = t.convert(t.rect(ofRow: row).intersection(vis), to: host)
            if !host.isFlipped { b.origin.y = host.bounds.height - b.maxY }
            var bright = 0
            for y in stride(from: b.minY + 1, to: b.maxY - 1, by: 1) {
                for x in stride(from: b.minX + 30, to: min(b.maxX, b.minX + 260), by: 1) {
                    if let c = rep.colorAt(x: Int(x * k), y: Int(y * k)), c.brightnessComponent > 0.6 { bright += 1 }
                }
            }
            if bright > 10 { n += 1 }
        }
        return n
    }
    /// (rows drawn, rows that fit) of both lists. What fits is worked out from the screen's own lines, not from the
    /// scroll view's height (which is what was cut short).
    static func state(_ r: PlaylistsRootView, _ h: UIHost) -> (tree: (Int, Int), table: (Int, Int)) {
        let v: NSView = h.host
        guard let rep = v.bitmapImageRepForCachingDisplay(in: v.bounds), let d = r.detailView, let box = d.tableBox else { return ((0, 1), (0, 1)) }
        v.cacheDisplay(in: v.bounds, to: rep)
        let tree = r.treeScroll.documentView as! NSTableView, table = box.tableView
        func fit(_ t: NSTableView, _ s: NSScrollView, bottom: CGFloat) -> Int {
            let top = s.frame.minY + (t.headerView?.frame.height ?? 0)
            let left = t.bounds.height - max(0, t.visibleRect.minY)
            return Int(min(bottom - top, left) / t.rect(ofRow: max(0, t.rows(in: t.visibleRect).location)).height)   // the real rows (the list sets its own height)
        }
        return ((drawn(tree, in: rep, host: v), fit(tree, r.treeScroll, bottom: r.treeBottomLine.frame.minY)),
                (drawn(table, in: rep, host: v), fit(table, box.view as! NSScrollView, bottom: d.footerLine.frame.minY)))
    }

    @Test(arguments: [982.0, 945.0], [false, true])
    func rowsAreDrawnOnEveryVisit(_ height: Double, _ busy: Bool) async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            defer { Prewarm.reset() }
            let app = AppModel(route: Route(.library, "songs"), snapshot: true)
            var p = try UIQALibrary.payload(count: 4000)
            p.playlists = (1...120).map(Self.mirrored)
            app.library.apply(p); app.playlists.apply(p)
            Prewarm.reset(); Prewarm.startDelay = 0.1; Prewarm.enabled = true
            // The app right after launch: other idle work ahead in the queue (busy: for as long as the test runs, as
            // when the user keeps scrolling or clicking).
            if busy { Prewarm.idle("test: never done") { true } }
            let h = UIHost(size: CGSize(width: 1512, height: height)) { RootView().environment(app) }
            defer { h.close() }
            h.pump(0.3)
            app.router.go(.playlists, "97")
            let t0 = CACurrentMediaTime()
            var first = 0.0, full = 0.0
            while CACurrentMediaTime() - t0 < 3 {
                RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.004))
                h.window.displayIfNeeded()
                guard let r = Self.root(h.host), r.active, let t = r.detailView?.tableBox?.tableView else { continue }
                if first == 0, t.numberOfRows > 0, t.rows(in: t.visibleRect).length > 0, t.visibleRect.height > 1 { first = CACurrentMediaTime() - t0 }
                if r.growLimit == nil, first > 0 { full = CACurrentMediaTime() - t0; break }
            }
            print(String(format: "[rows] %.0f, idle queue %@: first song row after %.0f ms, both lists full after %.0f ms (0 = never)", height, busy ? "never done" : "as launched", first * 1000, full * 1000))
            #expect(full > 0 && full < 1.0 * (ProcessInfo.processInfo.environment["CI"] == nil ? 1 : 2), "both lists fill on screen: \(full) s")
            let r = try #require(Self.root(h.host))
            @MainActor func check(_ what: String) {
                h.pump(0.3)
                let s = Self.state(r, h)
                print("[rows] \(Int(height)) \(what): playlists \(s.tree.0) of \(s.tree.1), songs \(s.table.0) of \(s.table.1)")
                #expect(s.tree.1 > 15 && s.tree.0 >= s.tree.1, "\(what): playlists drawn \(s.tree.0) of \(s.tree.1)")
                #expect(s.table.1 > 8 && s.table.0 >= s.table.1, "\(what): songs drawn \(s.table.0) of \(s.table.1)")
            }
            check("first visit")
            r.detailView?.openSetCheck(); check("with the popover")
            r.detailView?.setCheckPopover?.close()
            app.router.go(.library, "songs"); h.pump(0.3)
            app.router.go(.playlists, "97"); check("second visit")
            app.router.go(.playlists, "12"); check("another playlist")
        }
    }

    /// The Library shows no count and no "no matches" until the songs are there, then the count.
    @Test func noFalseZeroBeforeTheSongsAreThere() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = AppModel(route: Route(.library, "songs"), snapshot: true)
            let vc = LibraryViewController(app: app, router: app.router)
            _ = vc.view
            BrowseModel.shared.forgetLists()
            vc.shellScreenDidShow()
            @MainActor func texts(_ v: NSView) -> [String] {
                (v.isHidden ? [] : ((v as? NSTextField).map { [$0.stringValue] } ?? []) + v.subviews.flatMap(texts))
            }
            #expect(!texts(vc.view).contains { $0.hasPrefix("0 tracks") || $0.localizedCaseInsensitiveContains("no match") }, "\(texts(vc.view))")
            app.library.apply(try UIQALibrary.payload(count: 50))
            for _ in 0..<20 { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01)) }
            #expect(texts(vc.view).contains { $0.hasPrefix("50 tracks") }, "\(texts(vc.view))")
            vc.shellScreenDidHide()
        }
    }
}
}
