import AppKit
import SummitKit
import SwiftUI
import Testing
@testable import Summit
@testable import SummitUI

/// [swlib] The Library at the user's size (4,000 songs) and at 100,000: main-thread work per scroll step, the right-click
/// menu on 500 selected songs with every submenu, and memory: the whole app with the library screens open, and what
/// filtering, sorting and switching screens leaves behind.
extension UIQA {
@MainActor @Suite(.serialized) struct LibraryAtSizeTests {
    #if DEBUG
    static let scale = 4.0
    #else
    static let scale = 1.0
    #endif

    @Test(arguments: [4_000, 100_000])
    func scrollMenuAndMemory(_ n: Int) async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            TagsUITests.reset()
            let b = BrowseModel.shared, saved = b.trackFilter
            defer { TagsUITests.reset(); b.filter = ""; b.trackFilter = saved }
            b.trackFilter = TrackFilter(); b.likeSeed = nil; b.filter = ""
            b.forgetLists()   // the other size's rows (its library had the same revision)
            let empty = ScreenRevisitTests.footprintMB()
            let app = AppModel(route: Route(.library, "songs"), snapshot: true)
            var p = try ResponsivenessTests.payload(n)
            p.playlists = (1...300).map { i in Playlist(id: i, name: "Playlist \(i)", ids: (0..<(i == 1 ? 4_000 : 60)).map { "t\(($0 * 31 + i * 101) % n)" }) }
            await app.library.applyBuildingOffMain(p)
            ListsZeroLagTests.tags(app)
            let loaded = ScreenRevisitTests.footprintMB()
            let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
            defer { h.close() }
            h.pump(1.0)
            for _ in 0..<200 where ResponsivenessTests.table(h)?.numberOfRows != n { h.pump(0.02); try await Task.sleep(for: .milliseconds(20)) }

            // Scrolling: 40 pt per step, and a fling (600 pt per step: every row new).
            @MainActor func scroll(_ what: String) {
                _ = MenuSmoothnessTests.scrollAll(h, steps: 20)
                for s in MenuSmoothnessTests.scrollAll(h, steps: 240) {
                    print("[size] \(n) \(what) scroll \(s.name): p50 \(String(format: "%.2f", s.p50)) p99 \(String(format: "%.2f", s.p99)) max \(String(format: "%.2f", s.max)) ms main thread per step")
                    #expect(s.p99 < 8.3 * Self.scale, "\(n) \(what) · \(s.name): p99 \(s.p99) ms per step")
                }
            }
            scroll("songs")

            // 500 selected songs: the menu, then every submenu.
            let t = try #require(ResponsivenessTests.table(h))
            #expect(t.numberOfRows == n)
            t.selectRowIndexes(IndexSet((0..<500).map { $0 * 7 }), byExtendingSelection: false)
            h.pump(0.2)
            #expect(t.selectedRowIndexes.count == 500)
            let menu = try #require(t.menu)
            var opens: [Double] = []
            for _ in 0..<5 { menu.removeAllItems(); opens.append(ListsZeroLagTests.ms { menu.delegate?.menuNeedsUpdate?(menu) }) }
            #expect(menu.items.count > 5, "the menu has its items: \(menu.items.count)")
            var subs: [(String, Double)] = []
            for i in menu.items { if let s = i.submenu { subs.append((i.title, ListsZeroLagTests.ms { _ = ListsZeroLagTests.openAll(s) })) } }
            print("[size] \(n) menu on 500 songs: first \(String(format: "%.1f", opens[0])) ms, then \(opens.dropFirst().map { String(format: "%.1f", $0) }); submenus \(subs.map { "\($0.0) \(String(format: "%.1f", $0.1))" })")
            #expect(opens.max()! < 50 * Self.scale)
            for s in subs { #expect(s.1 < 50 * Self.scale, "submenu \(s.0) \(s.1) ms") }
            menu.removeAllItems()
            t.deselectAll(nil)

            // Memory: the screens open once, then the same work over and over.
            for (s, x) in [(Screen.playlists, "1"), (.search, "q:Test"), (.liked, nil), (.library, "songs")] as [(Screen, String?)] { app.router.go(s, x); h.pump(0.6) }
            @MainActor func work() async {
                for q in ["a", "ab", "track 1", "zzzqq", "124-128", ""] { b.filter = q; h.pump(0.05); try? await Task.sleep(for: .milliseconds(30)) }
                for s in [Screen.playlists, .search, .library] { app.router.go(s, s == .playlists ? "1" : s == .library ? "songs" : "q:Test"); h.pump(0.1) }
            }
            for _ in 0..<3 { await work() }
            h.pump(0.5)
            let warm = ScreenRevisitTests.footprintMB()
            for _ in 0..<20 { await work() }
            h.pump(0.5)
            let end = ScreenRevisitTests.footprintMB()
            print("[size] \(n) memory MB: test app \(Int(empty)), library loaded \(Int(loaded)), four screens used \(Int(warm)), after 20 more rounds \(Int(end))")
            #expect(end - warm < 60, "filtering, sorting and switching 20 times left \(Int(end - warm)) MB behind")
        }
    }
}
}
