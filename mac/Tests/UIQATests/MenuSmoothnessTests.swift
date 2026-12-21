import AppKit
import SwiftUI
import Testing
import SummitKit
@testable import Summit
@testable import SummitUI

/// [menus] "Menu scrolling is laggy as hell" (release 26): every menu opens fast, is built once per open (never while
/// closed or while it's open and decks play), long submenus (Add Tag ▸ with 300 tags, Add to playlist ▸ with 200
/// playlists) fill lazily and quickly, and every scrolling list scrolls in well under a 120 Hz frame of main-thread work.
///
/// Fixture: 4,000 tracks, 300 tags in 10 categories, 200 playlists × 400 tracks in 20 folders; 2 decks playing.
/// Budgets hold on the optimized build (`scripts/uiqa.sh --optimized`); debug gets 3× (`#if DEBUG`).
/// `SUMMIT_MENUS_VISIBLE=1` shows the window (alpha 1, on screen) for measuring in a visible window.
/// Numbers are printed (`[menus] …`) for the report.
extension UIQA {
@MainActor @Suite(.serialized) struct MenuSmoothnessTests {
    #if DEBUG
    static let scale = 3.0
    #else
    static let scale = 1.0
    #endif
    static let openBudgetMS = 50.0 * scale        // build + first NSMenu for a right-click
    static let stepBudgetMS = 8.0 * scale         // one submenu filled / one scroll step
    static let scrollP99BudgetMS = 10.0 * scale   // main thread per scroll step, 2 decks playing (frame loop included)
    /// SwiftUI lists not converted to AppKit yet (owners: aklower = Perform's playlists list, aklists = Playlists screen):
    /// measured and printed, not failed. Remove an entry when its AppKit list lands.
    static let knownSlow: Set<String> = ["perform · DocumentView"]   // [aklists] Playlists: AppKit list now

    static func fixtureApp(_ route: Route) throws -> AppModel {
        let app = AppModel(route: route, snapshot: true)
        var p = try UIQALibrary.payload(count: 4000)
        p.folders = (0..<20).map { Folder(id: 1000 + $0, name: "Folder \($0)") }
        p.playlists = (0..<200).map { i in
            Playlist(id: i + 1, name: "Playlist \(i) for the long menu", ids: (0..<400).map { "t\((i * 17 + $0 * 7) % 4000)" },
                     folder: i % 3 == 0 ? nil : 1000 + i % 20)
        }
        app.library.apply(p)
        app.playlists.apply(p)
        let cats = (0..<10).map { TagCategory(id: $0 + 1, name: "Category \($0)", position: $0) }
        let tags = (0..<300).map { TagInfo(id: 100 + $0, category: 1 + $0 % 10, name: "Tag \($0)", position: $0 / 10) }
        var confirmed: [String: Set<Int>] = [:]
        for i in 0..<4000 { confirmed["t\(i)"] = [100 + i % 300, 100 + (i * 7) % 300] }
        app.tags.setForTesting(categories: cats, tags: tags, confirmed: confirmed)
        TagsUI.shared.install(app, load: false)
        return app
    }

    static func ms(_ body: () -> Void) -> Double {
        let t = CACurrentMediaTime(); body(); return (CACurrentMediaTime() - t) * 1000
    }
    static func threadCPU() -> Double { var t = timespec(); clock_gettime(CLOCK_THREAD_CPUTIME_ID, &t); return Double(t.tv_sec) + Double(t.tv_nsec) / 1e9 }

    static func host(_ app: AppModel) -> UIHost {
        let visible = ProcessInfo.processInfo.environment["SUMMIT_MENUS_VISIBLE"] == "1"
        UIHost.onScreen = visible
        let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
        UIHost.onScreen = false
        if visible { h.window.alphaValue = 1 }
        return h
    }

    static func playTwoDecks() async throws {
        let m = PerformModel.shared
        m.deckCount = 2
        let wav = TestAudio.wav()
        for d in 0..<2 where !m.decks[d].loaded { try await m.loadFileForTesting(wav, deck: d, id: "t\(d)") }
        m.send(.play(deck: 0)); m.send(.play(deck: 1))
    }

    static func stopDecks() {
        let m = PerformModel.shared
        for d in 0..<PerformModel.maxDecks where m.decks[d].playing { m.togglePlay(d) }
    }

    /// Every NSMenuItem in a menu tree, filling lazy submenus (what AppKit does when the user opens them).
    static func walk(_ m: NSMenu, _ visit: (NSMenu) -> Void) {
        visit(m)
        for i in m.items { if let s = i.submenu { walk(s, visit) } }
    }

    // MARK: the track menu (every track surface: tables, browser, shows list, player bar, Loudness, Map …)

    @Test(arguments: [1, 100])
    func trackMenuOpensFastAndFillsLongSubmenusFast(_ n: Int) async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = try Self.fixtureApp(Route(.library, "songs"))
            let ids = (0..<n).map { "t\($0 * 3)" }
            _ = app.trackMenu(ids)   // warm (string tables, symbol cache)
            var opens: [Double] = []
            var menu = NSMenu()
            for _ in 0..<10 {
                opens.append(Self.ms {
                    menu = NSMenu()
                    for i in app.trackMenu(ids) { menu.addItem(TrackMenuItem.nsMenuItem(i)) }
                })
            }
            let open = opens.sorted()[opens.count / 2]
            // Long submenus: AppKit fills each when it's about to show it (Add to playlist ▸, Add Tag ▸ and its categories).
            var steps: [(String, Double)] = []
            for item in menu.items {
                guard let sub = item.submenu else { continue }
                steps.append((item.title, Self.ms { sub.update(); _ = sub.items.count }))
                for inner in sub.items { if let s2 = inner.submenu { steps.append((item.title + " ▸ " + inner.title, Self.ms { s2.update(); _ = s2.items.count })) } }
            }
            let worst = steps.max { $0.1 < $1.1 }
            print("[menus] track menu, \(n) track(s): open \(String(format: "%.2f", open)) ms; worst submenu fill \(worst.map { "\($0.0) \(String(format: "%.2f", $0.1)) ms" } ?? "-"); submenus \(steps.count)")
            #expect(open < Self.openBudgetMS, "track menu (\(n) tracks) opens in \(open) ms (budget \(Self.openBudgetMS))")
            #expect((worst?.1 ?? 0) < Self.stepBudgetMS, "submenu \(worst?.0 ?? "") fills in \(worst?.1 ?? 0) ms (budget \(Self.stepBudgetMS))")
            var total = 0
            Self.walk(menu) { total += $0.items.count }
            #expect(total > 500, "the fixture's long menus are there (\(total) items)")
        }
    }

    // MARK: the builder

    /// SummitMenu builds at open only, submenus at their own open only, once.
    @Test func summitMenuBuildsOnOpenOnly() async throws {
        try await SharedStateGate.run {
            var builds = 0
            let m = SummitMenu.lazy {
                builds += 1
                return [.action("A", symbol: "play.fill") {}, .submenu("Long", symbol: "tag", (0..<300).map { i in .action("Tag \(i)") {} })]
            }
            RunLoop.main.run(until: Date().addingTimeInterval(0.3))
            #expect(builds == 0, "built before it opened")
            m.delegate?.menuNeedsUpdate?(m)
            #expect(builds == 1)
            let sub = try #require(m.item(at: 1)?.submenu as? LazyItemsMenu)
            #expect(!sub.isFilled, "a submenu fills when it opens, not with its parent")
            let fill = Self.ms { sub.delegate?.menuNeedsUpdate?(sub) }
            #expect(sub.isFilled && sub.numberOfItems == 300)
            print("[menus] 300-item submenu fill: \(String(format: "%.2f", fill)) ms")
            #expect(fill < Self.stepBudgetMS)
        }
    }

    // MARK: playlists (the user's "Playlists menu": Perform's playlist list, Playlists screen, Add to playlist ▸)

    /// The playlist tree every playlists list renders, as the Perform sidebar used to compute it (recursive filter +
    /// sort per folder, linear id lookups per row) vs the store's index now. Same rows; the time per render.
    @Test func playlistTreeLookupsAreIndexed() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = try Self.fixtureApp(Route(.perform))
            let store = app.playlists
            @MainActor func oldWalk(_ parent: Int?, _ out: inout [Int]) {
                let fs = store.folders.filter { $0.parent == parent }.sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
                for f in fs { _ = store.folders.first { $0.id == f.id }; out.append(-f.id); oldWalk(f.id, &out) }
                let ps = store.playlists.filter { $0.folder == parent }.sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
                for p in ps { _ = store.playlists.first { $0.id == p.id }; out.append(p.id) }
            }
            @MainActor func newWalk(_ parent: Int?, _ out: inout [Int]) {
                for f in store.folders(in: parent) { _ = store.folder(f.id); out.append(-f.id); newWalk(f.id, &out) }
                for p in store.playlists(in: parent) { _ = store.playlist(p.id); out.append(p.id) }
            }
            var a: [Int] = [], b: [Int] = []
            oldWalk(nil, &a); newWalk(nil, &b)
            #expect(a == b, "same tree order")
            let before = (0..<5).map { _ in Self.ms { var o: [Int] = []; oldWalk(nil, &o) } }.sorted()[2]
            let after = (0..<5).map { _ in Self.ms { var o: [Int] = []; newWalk(nil, &o) } }.sorted()[2]
            print("[menus] playlist tree (200 playlists, 20 folders) per render: linear \(String(format: "%.2f", before)) ms → indexed \(String(format: "%.3f", after)) ms")
            #expect(after < 1.0 * Self.scale, "indexed playlist tree walk \(after) ms")
        }
    }

    /// Perform's playlists list with 200 playlists: no row re-renders while decks play, and scrolling it renders
    /// only the rows that come into view (lazy), each once.
    @Test func performPlaylistListIsQuietAndLazy() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = try Self.fixtureApp(Route(.perform))
            let h = Self.host(app)
            defer { h.close(); Self.stopDecks(); BodyProbe.on = false }
            try await Self.playTwoDecks()
            h.pump(1.5)
            BodyProbe.reset(); BodyProbe.on = true
            h.pump(3.0)
            let rows = { BodyProbe.counts.filter { $0.key.contains("PerformSidebar") }.values.reduce(0, +) }
            let playing = rows()
            BodyProbe.reset()
            let stats = Self.scrollAll(h, steps: 120)
            let scrolled = rows()
            BodyProbe.on = false
            print("[menus] Perform playlists list: sidebar bodies while playing 3 s: \(playing); while scrolling 120 steps: \(scrolled); lists \(stats.map(\.name))")
            #expect(playing == 0, "Perform playlists list re-rendered \(playing)× in 3 s of playback")
            #expect(scrolled < 400, "scrolling the playlists list rendered \(scrolled) row bodies")
        }
    }

    // MARK: menus are built on open only: never by a body update, a hover, a scroll, or decks playing

    @Test(arguments: [Screen.lighting, .library, .playlists, .perform, .search, .tagging])
    func noMenuBuildsWhileDecksPlayAndListsScroll(_ screen: Screen) async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = try Self.fixtureApp(Route(screen, screen == .playlists ? "1" : screen == .search ? "q:Test track" : nil))
            let h = Self.host(app)
            defer { h.close(); Self.stopDecks() }
            try await Self.playTwoDecks()
            h.pump(1.5)
            TrackMenuProbe.builds = 0
            TagMenuProbe.built = [:]
            h.pump(3.0)
            let idle = TrackMenuProbe.builds
            let scrolled = Self.scrollAll(h, steps: 120)
            let total = TrackMenuProbe.builds
            print("[menus] \(screen): track menu builds while playing 3 s: \(idle), while scrolling: \(total - idle); tag menus built: \(TagMenuProbe.built.keys.sorted())")
            #expect(idle == 0, "\(screen): the track menu was built \(idle)× in 3 s with no menu open")
            #expect(total - idle == 0, "\(screen): the track menu was built \(total - idle)× while scrolling (\(scrolled.count) lists)")
            #expect(TagMenuProbe.built.isEmpty, "\(screen): tag menus built with no menu open: \(TagMenuProbe.built)")
        }
    }

    // MARK: list scrolling

    struct ScrollStats { var name: String; var p50: Double; var p99: Double; var max: Double; var steps: Int }

    /// Scrolls every vertically scrollable list on screen down and back at 40 pt per step, one step per 120 Hz frame;
    /// main-thread CPU per step (scroll + layout + display).
    @discardableResult
    static func scrollAll(_ h: UIHost, steps: Int) -> [ScrollStats] {
        var out: [ScrollStats] = []
        for s in scrollViews(in: h.host) {
            guard let doc = s.documentView else { continue }
            let clip = s.contentView
            let range = doc.frame.height - clip.bounds.height
            guard range > 200 else { continue }
            var per: [Double] = []
            var y = clip.bounds.origin.y, dir: CGFloat = 1
            for _ in 0..<steps {
                let c0 = threadCPU()
                y += 40 * dir
                if y > range || y < 0 { dir = -dir; y = max(0, min(range, y)) }
                clip.scroll(to: NSPoint(x: clip.bounds.origin.x, y: y))
                s.reflectScrolledClipView(clip)
                h.window.displayIfNeeded()
                CATransaction.flush()
                RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(1.0 / 240))
                h.window.displayIfNeeded()
                per.append((threadCPU() - c0) * 1000)
            }
            let sorted = per.sorted()
            let name = String(describing: type(of: doc)) + " \(Int(doc.frame.height)) pt"
            out.append(ScrollStats(name: name, p50: sorted[sorted.count / 2], p99: sorted[min(sorted.count - 1, Int(Double(sorted.count) * 0.99))],
                                   max: sorted.last ?? 0, steps: per.count))
        }
        return out
    }

    static func scrollViews(in v: NSView) -> [NSScrollView] {
        var out: [NSScrollView] = []
        if let s = v as? NSScrollView, !s.isHidden, s.visibleRect.height > 80, s.window != nil { out.append(s) }
        for sub in v.subviews where !sub.isHidden { out += scrollViews(in: sub) }
        return out
    }

    @Test(arguments: [Route(.library, "songs"), Route(.liked), Route(.playlists, "1"), Route(.search, "q:Test track"),
                      Route(.perform), Route(.lighting), Route(.downloads), Route(.tagging)])
    func listsScrollUnderAFrame(_ route: Route) async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = try Self.fixtureApp(route)
            let h = Self.host(app)
            defer { h.close(); Self.stopDecks() }
            try await Self.playTwoDecks()
            h.pump(1.5)
            _ = Self.scrollAll(h, steps: 20)   // warm: rows realised once
            let stats = Self.scrollAll(h, steps: 240)
            for s in stats {
                print("[menus] scroll \(route.screen) · \(s.name): p50 \(String(format: "%.2f", s.p50)) ms, p99 \(String(format: "%.2f", s.p99)) ms, max \(String(format: "%.2f", s.max)) ms main thread per step")
                if Self.knownSlow.contains("\(route.screen) · " + (s.name.split(separator: " ").first.map(String.init) ?? "")) { continue }
                #expect(s.p99 < Self.scrollP99BudgetMS, "\(route.screen) · \(s.name): p99 \(s.p99) ms main thread per scroll step (budget \(Self.scrollP99BudgetMS))")
            }
        }
    }
}
}
