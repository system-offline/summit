import AppKit
import SummitObjC
import QuartzCore
import SummitKit
import SwiftUI
import Testing
@testable import Summit
@testable import SummitUI

/// [swlib] What the user can see never waits for the idle scheduler, which stops for 0.5 s after every input. The queue
/// is stopped at some point (`inputQuiet` without end: the user never stops clicking), every screen is visited and
/// photographed, then the queue runs dry and the pictures are taken again: nothing may appear only then.
extension UIQA {
@MainActor @Suite(.serialized) struct RowsWithoutIdleTests {
    static func tables(_ v: NSView) -> [NSTableView] {
        if v.isHidden || NSView.isVeiled(v) { return [] }
        return ((v as? NSTableView).map { [$0] } ?? []) + v.subviews.flatMap(tables)
    }
    struct Shot {
        var w = 0, h = 0
        var ink: [Bool] = []   // per 8 pt block: something drawn in it
        var rows = 0
    }
    /// Which 8 pt blocks have contrast in them (text, icons, lines), veiled screens left out as on a display.
    static func shot(_ h: UIHost) -> Shot {
        let v: NSView = h.host
        let veiled = NSView.veiledViews.filter { $0.isDescendant(of: v) && !$0.isHidden }
        veiled.forEach { $0.alphaValue = 0 }
        defer { veiled.forEach { $0.alphaValue = 1 } }
        var s = Shot()
        for t in tables(v) {
            let r = t.rows(in: t.visibleRect)
            for i in r.location..<(r.location + r.length) where t.rowView(atRow: i, makeIfNecessary: false) != nil { s.rows += 1 }
        }
        guard let rep = v.bitmapImageRepForCachingDisplay(in: v.bounds) else { return s }
        v.cacheDisplay(in: v.bounds, to: rep)
        let k = max(1, rep.pixelsWide / Int(v.bounds.width)), b = 8 * k, bpp = rep.bitsPerPixel / 8, bpr = rep.bytesPerRow
        guard let p = rep.bitmapData, bpp >= 3 else { return s }
        s.w = rep.pixelsWide / b; s.h = rep.pixelsHigh / b
        s.ink = [Bool](repeating: false, count: s.w * s.h)
        for by in 0..<s.h { for bx in 0..<s.w {
            var lo = 255, hi = 0
            for y in stride(from: by * b, to: (by + 1) * b, by: k) { for x in stride(from: bx * b, to: (bx + 1) * b, by: k) {
                let q = p + y * bpr + x * bpp
                let l = (Int(q[0]) + Int(q[1]) + Int(q[2])) / 3
                lo = min(lo, l); hi = max(hi, l)
            } }
            s.ink[by * s.w + bx] = hi - lo > 40
        } }
        return s
    }
    /// Blocks empty in `a` that have something in `b`, and where they are (points).
    static func missing(_ a: Shot, _ b: Shot) -> (Int, NSRect) {
        guard a.ink.count == b.ink.count else { return (0, .zero) }
        var n = 0, r = NSRect.null
        for i in a.ink.indices where b.ink[i] && !a.ink[i] {
            n += 1; r = r.union(NSRect(x: i % a.w * 8, y: i / a.w * 8, width: 8, height: 8))
        }
        return (n, n == 0 ? .zero : r)
    }

    /// `stop`: idle steps done before the user starts clicking.
    @Test(arguments: [0, 8, 40, 110])
    func nothingOnScreenWaitsForIdle(_ stop: Int) async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let quiet = Prewarm.inputQuiet
            defer { Prewarm.reset(); Prewarm.inputQuiet = quiet }
            let app = AppModel(route: Route(.library, "songs"), snapshot: true)
            var p = try UIQALibrary.payload(count: 4000)
            p.playlists = (1...120).map(PlaylistRowsDrawnTests.mirrored)
            app.library.apply(p); app.playlists.apply(p)
            Prewarm.reset(); Prewarm.startDelay = 0.05; Prewarm.enabled = true
            Prewarm.inputQuiet = stop == 0 ? .infinity : 0
            let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
            defer { h.close() }
            let t0 = CACurrentMediaTime()
            while Prewarm.log.count < stop, CACurrentMediaTime() - t0 < 6 { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.002)) }
            let ran = Prewarm.log.count, at = Prewarm.log.last?.0 ?? "-"
            Prewarm.inputQuiet = .infinity
            let screens: [Screen] = [.lighting, .liked, .playlists, .library, .search, .discover, .perform, .controllers, .map, .tree, .settings, .sync]
            @MainActor func visit(_ s: Screen) -> Shot {
                if s == .library { app.router.go(s, "songs") } else if s == .search { app.router.searchQuery = "a"; app.router.go(s, "q:a") } else { app.router.go(s) }
                h.pump(0.7)
                h.window.displayIfNeeded()
                return Self.shot(h)
            }
            var a: [Screen: Shot] = [:]
            for s in screens { a[s] = visit(s) }
            Prewarm.inputQuiet = 0
            let t1 = CACurrentMediaTime()
            while Prewarm.pending > 0, CACurrentMediaTime() - t1 < 12 { h.pump(0.05) }
            #expect(Prewarm.pending == 0, "the idle queue drains")
            var out: [String] = []
            for s in screens {
                let b = visit(s), (n, r) = Self.missing(a[s]!, b)
                out.append("\(s.rawValue) \(n) (\(a[s]!.rows)/\(b.rows))")
                // 60 blocks: about one line of text (a count or a clock that changed meanwhile is less).
                #expect(n < 60, "\(s.rawValue), idle stopped after \(ran) steps (\(at)): \(n) blocks only drawn once idle, in \(r)")
                #expect(a[s]!.rows >= b.rows - 1, "\(s.rawValue), idle stopped after \(ran) steps (\(at)): \(a[s]!.rows) rows, \(b.rows) once idle")
            }
            print("[noidle] stopped after \(ran) (\(at)); blocks missing (rows before/after idle): " + out.joined(separator: ", "))
        }
    }

    /// Perform's browser follows the text while the user types without a pause.
    @Test func performListFollowsSteadyTyping() async throws {
        try await SharedStateGate.run {
            let s = PerformBrowserState()
            s.setQuery("")
            var seen: [Double] = [], last = s.appliedQuery
            let t0 = CACurrentMediaTime()
            for i in 1...12 {
                s.setQuery(String(repeating: "a", count: i))
                let until = CACurrentMediaTime() + 0.08   // a key every 80 ms: never a 120 ms pause
                while CACurrentMediaTime() < until {
                    RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.005))
                    if s.appliedQuery != last { last = s.appliedQuery; seen.append(CACurrentMediaTime() - t0) }
                }
            }
            print("[typing] list updated at " + seen.map { String(format: "%.0f", $0 * 1000) }.joined(separator: " ") + " ms of 960")
            #expect(seen.count >= 2, "the list never followed the typing")
            for _ in 0..<40 where s.appliedQuery.count < 12 { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01)) }
            #expect(s.appliedQuery.count == 12)
        }
    }

    /// Liked opened straight from another screen shows the liked songs, not the Library's list it was left on.
    @Test func likedFromAnotherScreenShowsLiked() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = AppModel(route: Route(.library, "songs"), snapshot: true)
            app.library.apply(try UIQALibrary.payload(count: 200))
            let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
            defer { h.close() }
            h.pump(0.3)
            @MainActor func all(_ v: NSView) -> [LibSongsPane] {
                if v.isHidden || NSView.isVeiled(v) { return [] }
                return ((v as? LibSongsPane).map { [$0] } ?? []) + v.subviews.flatMap(all)
            }
            app.router.go(.settings); h.pump(0.3)
            app.router.go(.liked); h.pump(0.3)
            #expect(all(h.host).map(\.tab) == [.liked], "after Settings, Liked shows \(all(h.host).map(\.tab))")
            app.router.go(.settings); h.pump(0.3)
            app.router.go(.library, "songs"); h.pump(0.3)
            #expect(all(h.host).map(\.tab) == [.songs], "after Settings, Songs shows \(all(h.host).map(\.tab))")
        }
    }

    /// Steady typing (a key every 80 ms) into Perform's search, 4 decks playing, with Next off and on: a key press and each
    /// new list cost the main thread under 4 ms, the list follows, the selection stays, nothing outdated is left.
    @Test(arguments: [4_000, 100_000], [false, true])
    func typingInPerform(_ count: Int, _ next: Bool) async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            UIQAEnv.setUp()
            let m = PerformModel.shared
            m.deckCount = 4
            defer { m.deckCount = 2 }
            try await PerformLayoutTests.load(4)
            Prewarm.reset(); Prewarm.enabled = true
            defer { Prewarm.reset() }
            let app = AppModel(route: Route(.perform), snapshot: true)
            app.library.apply(try ResponsivenessTests.payload(count))
            // Feeling and groove tags on every song, so Next has a good part of the library to rank.
            app.tags.setForTesting(categories: [TagCategory(id: 1, name: "Sound", position: 0), TagCategory(id: 2, name: "Groove", position: 1)],
                                   tags: (0..<10).map { TagInfo(id: 100 + $0, category: 1, name: "S\($0)", position: $0) }
                                       + (0..<7).map { TagInfo(id: 200 + $0, category: 2, name: "G\($0)", position: $0) },
                                   confirmed: Dictionary(uniqueKeysWithValues: (0..<count).map { ("t\($0)", [100 + $0 % 10, 200 + $0 % 7]) }))
            TagsUI.shared.install(app, load: false)
            defer { TagsUITests.reset() }
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
            defer { h.close() }
            h.pump(1.5)
            for d in 0..<4 where !m.decks[d].playing { m.togglePlay(d) }
            defer { for d in 0..<4 where m.decks[d].playing { m.togglePlay(d) }; h.pump(0.2) }
            h.pump(0.5)
            #expect((0..<4).allSatisfy { m.decks[$0].playing })
            let pane = try #require(PerformBrowserPaneView.onScreen), st = pane.state
            st.source = .all; st.onlyMatches = false; st.onlyShift = false; st.onlyPairs = false; st.tagFilter = TrackFilter()
            st.onlyNext = next; st.setQuery("")
            var t = CACurrentMediaTime()
            while CACurrentMediaTime() - t < 15 { h.pump(0.1); if !st.isComputing, st.appliedQuery.isEmpty, CACurrentMediaTime() - t > 1.5 { break } }
            let all = pane.shownRowIDs
            try #require(all.count > 100, "\(all.count) rows to search in")
            // Text every one of a good part of the rows has, taken from a real row (so the list never runs empty).
            let track = try #require(app.library.track(id: all[all.count / 2]))
            let text = String("\(track.title) \(track.artist)".lowercased().prefix(12))
            var worstSelect = 0.0, seenRefresh = pane.refreshes
            st.selection = [track.id]
            for _ in 0..<40 {
                RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.005))
                if pane.refreshes != seenRefresh { seenRefresh = pane.refreshes; worstSelect = max(worstSelect, pane.lastRefreshMs) }
            }
            print(String(format: "[ptype] selecting a song among %d: %.2f ms", all.count, worstSelect))
            #if !DEBUG
            #expect(worstSelect > 0 && worstSelect < 4, "selecting a song: \(worstSelect) ms on the main thread")
            #endif
            h.window.makeFirstResponder(pane.search.field)
            let ed = try #require(pane.search.field.currentEditor() as? NSTextView)
            @MainActor func idle() -> [Double] {   // turns with nothing typed: the playing decks' own work
                (0..<40).map { _ in let c = Self.threadCPU(); RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.004)); return Self.threadCPU() - c }
            }
            let base = Self.median(idle())
            var keys: [Double] = [], refresh: [Double] = [], turns: [Double] = [], lands: [Double] = []
            var shown = pane.shownRowIDs.count
            if ProcessInfo.processInfo.environment["SUMMIT_PTYPE_SAMPLE"] != nil {   // for a profile: letters for 8 s
                try? "\(getpid())".write(toFile: ProcessInfo.processInfo.environment["SUMMIT_PTYPE_SAMPLE"]!, atomically: true, encoding: .utf8)
                let end = CACurrentMediaTime() + 8
                while CACurrentMediaTime() < end {
                    for ch in text { SummitVeilActing(0.35); ed.insertText(String(ch), replacementRange: NSRange(location: NSNotFound, length: 0)); h.window.displayIfNeeded(); h.pump(0.02) }
                    ed.selectAll(nil); ed.delete(nil); h.pump(0.05)
                }
                h.pump(0.5)
            }
            t = CACurrentMediaTime()
            for ch in text {
                SummitVeilActing(0.35)   // what a real key event says (`insertText` sends none): hidden screens wait
                let c0 = Self.threadCPU()
                ed.insertText(String(ch), replacementRange: NSRange(location: NSNotFound, length: 0))
                h.window.displayIfNeeded()
                keys.append(Self.threadCPU() - c0)
                let until = CACurrentMediaTime() + 0.08
                while CACurrentMediaTime() < until {
                    let r0 = pane.refreshes, c = Self.threadCPU()
                    RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.004))
                    let cost = Self.threadCPU() - c
                    if pane.refreshes != r0 { turns.append(cost - base); refresh.append(pane.lastRefreshMs) }
                    let n = pane.shownRowIDs.count
                    if n != shown { shown = n; lands.append((CACurrentMediaTime() - t) * 1000) }
                }
            }
            let typed = (CACurrentMediaTime() - t) * 1000
            var waited = CACurrentMediaTime()
            while st.appliedQuery != text || st.isComputing, CACurrentMediaTime() - waited < 5 { h.pump(0.01) }
            waited = (CACurrentMediaTime() - waited) * 1000
            h.pump(0.3)
            // The list is what a fresh filter of the whole list gives, in the same order.
            let words = PerformBrowserState.fold(text).split(separator: " ").map(String.init)
            let want = all.filter { id in
                guard let k = app.library.track(id: id) else { return false }
                let hay = PerformBrowserState.fold("\(k.title) \(k.artist) \(k.album) \(m.genres[k.id] ?? "")")
                return words.allSatisfy { hay.contains($0) }
            }
            #expect(pane.shownRowIDs == want, "\(pane.shownRowIDs.count) rows, want \(want.count)")
            #expect(st.selection == [track.id])
            let table = try #require(pane.scroll.documentView as? NSTableView)
            #expect(table.selectedRowIndexes.map { pane.shownRowIDs[$0] } == [track.id], "the selected row stays selected")
            print(String(format: "[ptype] %d songs, Next %@: key press median %.2f max %.2f ms; refresh median %.2f max %.2f ms (%d); whole turn over idle, slowest %@ ms; list changed at %@ of %.0f ms, last after %.0f ms; idle turn %.2f",
                         count, next ? "on" : "off", Self.median(keys), keys.max()!, refresh.isEmpty ? 0 : Self.median(refresh), refresh.max() ?? 0, refresh.count, turns.sorted(by: >).prefix(4).map { String(format: "%.1f", $0) }.joined(separator: " "),
                         lands.map { String(format: "%.0f", $0) }.joined(separator: " "), typed, waited, base))
            #expect(lands.count >= 2, "the list follows the typing")
            #if !DEBUG
            #expect(Self.median(keys) < 4 && (refresh.max() ?? 0) < 4, "main thread per key / per list")
            #endif
            st.onlyNext = false; st.selection = []; st.setQuery(""); h.pump(0.3)
        }
        }
    }

    static func threadCPU() -> Double { Double(clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)) / 1e6 }
    static func median(_ a: [Double]) -> Double { a.sorted()[a.count / 2] }

    /// Playlists, never prepared, on a first visit: time until both lists are full, medians of 7 fresh windows.
    @Test func playlistsFillFast() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let quiet = Prewarm.inputQuiet
            defer { Prewarm.reset(); Prewarm.inputQuiet = quiet }
            var show: [Double] = [], full: [Double] = [], cpu: [Double] = [], worst: [Double] = [], worstWall: [Double] = [], turns: [Double] = []
            for _ in 0..<8 {
                let app = AppModel(route: Route(.library, "songs"), snapshot: true)
                var p = try UIQALibrary.payload(count: 4000)
                p.playlists = (1...120).map(PlaylistRowsDrawnTests.mirrored)
                app.library.apply(p); app.playlists.apply(p)
                Prewarm.reset(); Prewarm.startDelay = 0.05; Prewarm.enabled = true; Prewarm.inputQuiet = .infinity
                let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
                h.pump(0.3)
                PLGrower.steps = 0; PLGrower.worstStepMs = 0
                let saves0 = TrackColumnPrefs.saves
                let t0 = CACurrentMediaTime(), c0 = Self.threadCPU()
                app.router.go(.playlists, "97")
                var first = 0.0, n = 0.0, w = 0.0, ww = 0.0
                while CACurrentMediaTime() - t0 < 3 {
                    let t = CACurrentMediaTime(), c = Self.threadCPU()
                    RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.004))
                    h.window.displayIfNeeded(); CATransaction.flush()
                    let r = PlaylistRowsDrawnTests.root(h.host)
                    guard let r, r.active else { continue }
                    n += 1
                    if first == 0 { first = (CACurrentMediaTime() - t0) * 1000 } else { w = max(w, Self.threadCPU() - c); ww = max(ww, (CACurrentMediaTime() - t) * 1000) }
                    if r.growLimit == nil, (r.detailView?.tableBox?.tableView.numberOfRows ?? 0) > 0 { break }
                }
                show.append(first); full.append((CACurrentMediaTime() - t0) * 1000); cpu.append(Self.threadCPU() - c0)
                worst.append(w); worstWall.append(PLGrower.worstStepMs); turns.append(n)
                #expect(TrackColumnPrefs.saves == saves0, "filling the list saved the column widths \(TrackColumnPrefs.saves - saves0)×")
                h.close()
            }
            // The first window pays for the process's cold caches: left out.
            let d = { (a: [Double]) in Self.median(Array(a.dropFirst())) }
            print(String(format: "[plfill] medians of 7: screen up %.1f ms, both lists full %.1f ms, main thread CPU %.1f ms; worst turn after the first %.1f ms CPU, worst grow step %.1f ms, %.0f turns; full (all): %@",
                         d(show), d(full), d(cpu), d(worst), d(worstWall), d(turns), full.map { String(format: "%.0f", $0) }.joined(separator: " ")))
        }
    }
}
}
