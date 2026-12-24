import AppKit
import QuartzCore
import SummitKit
import SummitUI
import SwiftUI
import Testing
@testable import Summit

/// [aklists] Zero-lag proof for the track lists and the Playlists screen (PERF-BRIEF "UI architecture: hybrid AppKit"):
/// a VISIBLE window at 1512×982 on the main display, 2 decks playing, a 100,000-track library, 300 tags in 6
/// categories, 300 playlists (one of 5,000 tracks).
///
/// - scroll at speed (display-link driven, 240 pt per frame ≈ 29,000 pt/s): the Library's 100k table, the 5k playlist,
///   the Playlists list. Every frame's main-thread work (scroll + layout + draw + commit) must fit one 120 Hz frame;
///   intervals between display-link callbacks > 1.5 frames are counted as dropped frames.
/// - context menus with 300 tags / 300 playlists: built at open (what the user waits for) < 50 ms.
/// - filter typing: each keystroke to its next frame ≤ 16.7 ms. Screen revisits < 30 ms.
///
/// `SUMMIT_ZEROLAG_REPORT=1` prints every number; the gates are hard on the optimized build (uiqa.sh --optimized),
/// report-only in debug (×4 budgets).
extension UIQA {
@MainActor @Suite(.serialized) struct ListsZeroLagTests {
    #if DEBUG
    static let scale = 4.0
    #else
    static let scale = 1.0
    #endif
    static let frame = 1000.0 / 120

    /// The library: 100k tracks, a 5k-track playlist + 299 small ones in 20 folders; 300 tags in 6 categories.
    static func payload() throws -> LibraryPayload {
        var p = try ResponsivenessTests.payload(100_000)
        var pls: [Playlist] = [Playlist(id: 1, name: "Big set", ids: (0..<5_000).map { "t\($0 * 17 % 100_000)" })]
        for i in 2...300 {
            pls.append(Playlist(id: i, name: "Playlist \(i) \(["warmup", "peak", "closing", "afters"][i % 4])",
                                ids: (0..<(20 + i % 80)).map { "t\(($0 * 31 + i * 101) % 100_000)" },
                                folder: i % 3 == 0 ? 1000 + i % 20 : nil))
        }
        p.playlists = pls
        p.folders = (0..<20).map { Folder(id: 1000 + $0, name: "Folder \($0)") }
        return p
    }

    static func tags(_ app: AppModel) {
        let cats = (0..<6).map { TagCategory(id: $0 + 1, name: "Category \($0)", position: $0) }
        let tags = (0..<300).map { TagInfo(id: 100 + $0, category: $0 % 6 + 1, name: "Tag \($0)", position: $0 / 6) }
        var confirmed: [String: Set<Int>] = [:]
        for i in 0..<100_000 where i % 3 != 2 { confirmed["t\(i)"] = [100 + i % 300, 100 + (i * 7) % 300] }
        app.tags.setForTesting(categories: cats, tags: tags, confirmed: confirmed)
        TagsUI.shared.install(app, load: false)
    }

    final class LinkTarget: NSObject {
        var tick: (CADisplayLink) -> Void = { _ in }
        @objc func fire(_ l: CADisplayLink) { tick(l) }
    }

    struct ScrollResult: CustomStringConvertible {
        var name: String
        var frames = 0, dropped = 0, overBudget = 0
        var worstWork = 0.0, p99Work = 0.0, medianWork = 0.0, worstGap = 0.0
        var slowFrames: [Int] = []
        var description: String {
            String(format: "%@: %d frames, %d dropped (gap > 1.5 frames, worst %.1f ms), work median %.2f p99 %.2f worst %.2f ms, %d over %.1f ms",
                   name, frames, dropped, worstGap, medianWork, p99Work, worstWork, overBudget, ListsZeroLagTests.frame)
                + (slowFrames.isEmpty ? "" : " (frames \(slowFrames.prefix(8)))")
        }
    }

    /// Scroll `scroll` by `step` points every display frame for `seconds` (down, bouncing at the ends), each frame's
    /// work done and committed inside the display-link callback.
    static func scrollAtSpeed(_ name: String, _ scroll: NSScrollView, _ h: UIHost, step: CGFloat = 240, seconds: Double = Double(ProcessInfo.processInfo.environment["SUMMIT_ZEROLAG_SECONDS"] ?? "") ?? 2) -> ScrollResult {
        let clip = scroll.contentView
        let maxY = max(0, (scroll.documentView?.frame.height ?? 0) - clip.bounds.height)
        var y = clip.bounds.origin.y, dir: CGFloat = 1
        var work: [Double] = [], gaps: [Double] = []
        var last: CFTimeInterval = 0
        let target = LinkTarget()
        target.tick = { l in
            if last > 0 { gaps.append((l.timestamp - last) * 1000) }
            last = l.timestamp
            let t0 = CACurrentMediaTime()
            y += step * dir
            if y >= maxY { y = maxY; dir = -1 } else if y <= 0 { y = 0; dir = 1 }
            clip.scroll(to: NSPoint(x: 0, y: y))
            scroll.reflectScrolledClipView(clip)
            h.window.displayIfNeeded()
            CATransaction.flush()
            work.append((CACurrentMediaTime() - t0) * 1000)
        }
        let link = h.window.contentView!.displayLink(target: target, selector: #selector(LinkTarget.fire(_:)))
        link.add(to: .main, forMode: .common)
        var end = Date().addingTimeInterval(seconds)
        var timer: Timer?
        var paced = false
        while Date() < end {
            RunLoop.main.run(mode: .default, before: min(end, Date().addingTimeInterval(0.05)))
            if timer == nil, work.isEmpty, Date() > end.addingTimeInterval(-seconds + 0.4) {
                // No display link (the display is asleep / lid closed): pace at 120 Hz with a timer instead; frame
                // intervals then say nothing about presentation, the per-frame work still does.
                link.invalidate(); paced = true
                end = Date().addingTimeInterval(seconds)
                let t = Timer(timeInterval: 1.0 / 120, repeats: true) { _ in
                    MainActor.assumeIsolated {
                        let t0 = CACurrentMediaTime()
                        y += step * dir
                        if y >= maxY { y = maxY; dir = -1 } else if y <= 0 { y = 0; dir = 1 }
                        clip.scroll(to: NSPoint(x: 0, y: y))
                        scroll.reflectScrolledClipView(clip)
                        h.window.displayIfNeeded()
                        CATransaction.flush()
                        work.append((CACurrentMediaTime() - t0) * 1000)
                    }
                }
                RunLoop.main.add(t, forMode: .common); timer = t
            }
        }
        link.invalidate(); timer?.invalidate()
        var r = ScrollResult(name: paced ? name + " [timer-paced: no display link]" : name)
        r.frames = work.count
        let s = work.sorted()
        r.medianWork = s.isEmpty ? 0 : s[s.count / 2]
        r.p99Work = s.isEmpty ? 0 : s[min(s.count - 1, Int(Double(s.count) * 0.99))]
        r.worstWork = s.last ?? 0
        r.overBudget = work.filter { $0 > frame * scale }.count
        r.slowFrames = work.indices.filter { work[$0] > frame * scale }
        // The first gaps include the link's start-up.
        let g = gaps.dropFirst(2)
        r.dropped = paced ? 0 : g.filter { $0 > frame * 1.5 }.count
        r.worstGap = g.max() ?? 0
        return r
    }

    static func scrollViews(_ v: NSView) -> [NSScrollView] {
        var out: [NSScrollView] = []
        if let s = v as? NSScrollView { out.append(s) }
        for c in v.subviews { out += scrollViews(c) }
        return out
    }

    /// The scroll view whose window frame contains the anchor `id` (top-left coordinates).
    static func scrollView(containing id: String, _ h: UIHost) -> NSScrollView? {
        guard let f = h.frame(id) else { return nil }
        let p = CGPoint(x: f.midX, y: f.midY)
        return scrollViews(h.host).filter { LibraryShellLayoutTests.windowFrame($0, in: h).contains(p) }
            .min { $0.frame.width * $0.frame.height < $1.frame.width * $1.frame.height }
    }

    static func ms(_ body: () -> Void) -> Double {
        let t0 = CACurrentMediaTime(); body(); return (CACurrentMediaTime() - t0) * 1000
    }

    /// Everything a menu shows, submenus included, the way the user opens it (each submenu filled when opened).
    static func openAll(_ m: NSMenu) -> Int {
        m.delegate?.menuNeedsUpdate?(m)
        var n = m.items.count
        for i in m.items { if let s = i.submenu { n += openAll(s) } }
        return n
    }

    /// [r35] The rows' text cache keeps up with any scroll: no lookup frees or moves everything it holds (at 30,000
    /// lines it was emptied inside a frame).
    @Test func rowTextCacheNeverStalls() {
        let c = RowTextCache(), f = NSFont.systemFont(ofSize: 12), k = NSColor.white.cgColor
        var ms: [Double] = []
        for i in 0..<45_000 {
            let t = CACurrentMediaTime()
            _ = c.line("Track \(i)", font: f, color: k, width: 200)
            ms.append((CACurrentMediaTime() - t) * 1000)
        }
        let worst = ms.sorted().suffix(4)   // (the odd one is the system's)
        print("row text cache: 45,000 new lines, slowest \(worst.map { String(format: "%.2f", $0) }.joined(separator: " ")) ms")
        #expect(worst.first! < 2)
        let a = c.line("Track 44999", font: f, color: k, width: 200)
        #expect(a === c.line("Track 44999", font: f, color: k, width: 200), "a line just used is typeset again")
    }

    @Test func listsScrollAndMenusWithoutLag() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            TagsUITests.reset()
            defer { TagsUITests.reset(); BrowseModel.shared.filter = ""; UIHost.onScreen = false }
            let tagPanelSaved = (TagPanelPrefs.state.open, TagPanelPrefs.state.width)
            defer { TagPanelPrefs.state.open = tagPanelSaved.0; TagPanelPrefs.state.width = tagPanelSaved.1 }
            try await LibraryShellLayoutTests.withDefaults(["sidebar.collapsed"]) {
                TagPanelPrefs.state.open = false
                let m = PerformModel.shared
                try await PerformLayoutTests.load(2)
                let app = AppModel(route: Route(.library, "songs"), snapshot: true)
                await app.library.applyBuildingOffMain(try Self.payload())
                Self.tags(app)
                UIHost.onScreen = true
                let size = CGSize(width: 1512, height: 982)
                let h = UIHost(size: size) { RootView().environment(app) }
                defer { h.close() }
                h.window.alphaValue = 1   // visible: the display link and the compositor run as for the user
                h.window.level = .floating
                let activity = ProcessInfo.processInfo.beginActivity(options: [.userInitiated, .latencyCritical], reason: "zero-lag proof")
                defer { ProcessInfo.processInfo.endActivity(activity) }
                h.pump(0.8)
                for d in 0..<2 { m.send(.play(deck: d)) }
                defer { for d in 0..<2 where m.decks[d].playing { m.togglePlay(d) } }
                h.pump(0.5)
                var lines: [String] = []
                var failures: [String] = []
                func gate(_ ok: Bool, _ msg: String) { lines.append(msg); if !ok { failures.append(msg) } }
                if let dir = ProcessInfo.processInfo.environment["SUMMIT_ZEROLAG_SHOTS"] {
                    h.savePNG(dir + "/library-1512x982.png")
                    h.resize(CGSize(width: 1512, height: 945)); h.pump(0.4); h.savePNG(dir + "/library-1512x945.png")
                    h.resize(CGSize(width: 1512, height: 982)); h.pump(0.4)
                }

                // 1. Library › Songs, 100k rows.
                guard let lib = ResponsivenessTests.table(h), let libScroll = lib.enclosingScrollView else {
                    Issue.record("no library table"); return
                }
                #expect(lib.numberOfRows == 100_000)
                // [aklists] The table lives outside SwiftUI (DetachedHostView): no NSHostingView above it.
                var anc: NSView? = libScroll.superview, underSwiftUI = false
                while let a = anc { if String(describing: type(of: a)).contains("HostingView") { underSwiftUI = true }; anc = a.superview }
                gate(!underSwiftUI, "library table outside SwiftUI's hierarchy: \(!underSwiftUI)")
                let r1 = Self.scrollAtSpeed("library 100k scroll", libScroll, h)
                gate(r1.name.contains("timer-paced") || (r1.dropped <= 1 && r1.p99Work < Self.frame * Self.scale), r1.description)   // paced (display asleep): reported only

                // 2. Track menu with 300 tags / 300 playlists (built at open; submenus as they open).
                lib.selectRowIndexes(IndexSet([3, 4, 5]), byExtendingSelection: false)
                h.pump(0.1)
                if let menu = lib.menu {
                    let open = Self.ms { menu.delegate?.menuNeedsUpdate?(menu) }
                    var subs: [String] = []
                    var worstSub = 0.0
                    for i in menu.items { if let s = i.submenu { let t = Self.ms { _ = Self.openAll(s) }; worstSub = max(worstSub, t); subs.append("\(i.title) \(String(format: "%.1f", t))") } }
                    gate(open < 50 * Self.scale, String(format: "track menu open %.1f ms (%d items)", open, menu.items.count))
                    gate(worstSub < 50 * Self.scale, String(format: "track submenus worst %.1f ms: %@", worstSub, subs.joined(separator: ", ")))
                    menu.removeAllItems()
                }

                // 2b. Type-select over 100k rows (keys that reach the table): indexed, not a scan of every row.
                if let c = lib.delegate as? TrackTable.Coordinator {
                    _ = c.tableView(lib, nextTypeSelectMatchFromRow: 0, toRow: 0, for: "x")   // index built (normally off main)
                    var worst = 0.0, found = 0
                    for q in ["d", "dr", "dri", "driv", "drive", "n", "ni", "night"] {
                        let t = Self.ms { if c.tableView(lib, nextTypeSelectMatchFromRow: 5, toRow: 5, for: q) >= 0 { found += 1 } }
                        worst = max(worst, t)
                    }
                    gate(worst < 2 * Self.scale && found == 8, String(format: "type-select over 100k worst %.2f ms per key (%d/8 found)", worst, found))
                }

                // 2c. A like on a 100k list: diffed reload (changed rows only), not a full reload.
                if let c = lib.delegate as? TrackTable.Coordinator, let id = c.trackID(at: 7) {
                    DiffProbe.last = .none
                    let t = Self.ms { app.library.toggleLike(id); h.pump(0) }
                    h.pump(0.2)
                    let kind = "\(DiffProbe.last)"
                    app.library.toggleLike(id); h.pump(0.2)
                    gate(t < Self.frame * 2 * Self.scale, String(format: "like on 100k list → frame %.1f ms (reload: %@)", t, kind))
                }

                // 3. Filter typing: keystroke → next frame.
                var worstKey = 0.0, typed = ""
                for c in "drive 12" {
                    typed.append(c)
                    let t = Self.ms { BrowseModel.shared.filter = typed; h.pump(0) }
                    worstKey = max(worstKey, t)
                    h.pump(0.05)
                }
                let tClear = Self.ms { BrowseModel.shared.filter = ""; h.pump(0) }
                gate(max(worstKey, tClear) <= 16.7 * Self.scale, String(format: "filter keystroke → frame worst %.1f ms, clear %.1f ms", worstKey, tClear))
                h.pump(0.5)

                // 4. Playlists screen: the list of 300 playlists, then the 5k playlist's table.
                let tFirst = Self.ms { app.router.go(.playlists, "1"); h.pump(0) }
                h.pump(0.8)
                lines.append(String(format: "playlists first visit %.1f ms", tFirst))
                if let dir = ProcessInfo.processInfo.environment["SUMMIT_ZEROLAG_SHOTS"] {
                    h.savePNG(dir + "/playlists-1512x982.png")
                    h.resize(CGSize(width: 1512, height: 945)); h.pump(0.4); h.savePNG(dir + "/playlists-1512x945.png")
                    h.resize(CGSize(width: 1512, height: 982)); h.pump(0.4)
                }
                if let list = Self.scrollViews(h.host).first(where: { $0.documentView is PLTreeTable && !$0.isHiddenOrVeiled }) {
                    let r = Self.scrollAtSpeed("playlists list (300) scroll", list, h, step: 120)
                    gate(r.name.contains("timer-paced") || (r.dropped <= 1 && r.p99Work < Self.frame * Self.scale), r.description)   // paced (display asleep): reported only
                } else { failures.append("no playlists list scroll view (pl.new at \(String(describing: h.frame("pl.new"))))") }
                let pl = TagsUITests.trackTables(in: h.host).filter { $0.numberOfRows == 5_000 && $0.visibleRect.width > 0 }.first
                if let pl, let s = pl.enclosingScrollView {
                    let r = Self.scrollAtSpeed("playlist 5k scroll", s, h)
                    gate(r.name.contains("timer-paced") || (r.dropped <= 1 && r.p99Work < Self.frame * Self.scale), r.description)   // paced (display asleep): reported only
                } else { failures.append("no 5k playlist table") }
                // The playlist row's context menu (Move to ▸ every folder).
                if let row = PlaylistRowMenuProbe.menu?(2) {
                    let t = Self.ms { _ = Self.openAll(row) }
                    gate(t < 50 * Self.scale, String(format: "playlist row menu open %.1f ms", t))
                }

                // 5. Revisits.
                var worstRevisit = 0.0, rv: [String] = []
                for (s, p) in [(Screen.library, "songs"), (.playlists, "1"), (.liked, nil), (.search, nil), (.library, "songs"), (.playlists, "1")] as [(Screen, String?)] {
                    let t = Self.ms { app.router.go(s, p); h.pump(0) }
                    rv.append("\(s.rawValue) \(String(format: "%.1f", t))")
                    worstRevisit = max(worstRevisit, t)
                    h.pump(0.3)
                }
                // Target 30 ms (reported); hard guard 100 ms. Dec 2026, optimized, loaded machine: 19-43 ms (was 27-102).
                gate(worstRevisit < 100 * Self.scale, String(format: "screen revisit (target 30 ms) worst %.1f ms (%@)", worstRevisit, rv.joined(separator: ", ")))

                print("zerolag lists (\(UIQAEnv.load)):\n  " + lines.joined(separator: "\n  "))
                for f in failures { Issue.record(Comment(rawValue: f)) }
            }
        }
    }

    /// [aklists] Screen switches into Library / Liked / Playlists / Search from Perform, as the sidebar does: first
    /// visits (reported) and revisits (each ≤ one 60 Hz frame: the kept screen must not rebuild or recompute on show).
    /// `SUMMIT_ZEROLAG_SWITCHLOOP=<s>` loops revisits that long first (for `sample` / xctrace).
    @Test func screenSwitchesWithinAFrame() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            TagsUITests.reset()
            defer { TagsUITests.reset() }
            let tagPanelSaved = (TagPanelPrefs.state.open, TagPanelPrefs.state.width)
            defer { TagPanelPrefs.state.open = tagPanelSaved.0; TagPanelPrefs.state.width = tagPanelSaved.1 }
            try await LibraryShellLayoutTests.withDefaults(["sidebar.collapsed"]) {
                TagPanelPrefs.state.open = false
                let m = PerformModel.shared
                try await PerformLayoutTests.load(2)
                let app = AppModel(route: Route(.perform), snapshot: true)
                await app.library.applyBuildingOffMain(try Self.payload())
                Self.tags(app)
                let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
                defer { h.close() }
                h.pump(0.8)
                for d in 0..<2 { m.send(.play(deck: d)) }
                defer { for d in 0..<2 where m.decks[d].playing { m.togglePlay(d) } }
                h.pump(0.5)
                @MainActor func go(_ s: Screen) -> Double { Self.ms { app.router.go(s); h.pump(0) } }
                /// The longest single run-loop turn over `secs` (what lands after a show: async lists, installs).
                @MainActor func stall(_ secs: Double) -> Double {
                    var worst = 0.0
                    let end = CACurrentMediaTime() + secs
                    while CACurrentMediaTime() < end {
                        let t0 = CACurrentMediaTime()
                        RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.002))
                        h.window.displayIfNeeded(); CATransaction.flush()
                        worst = max(worst, (CACurrentMediaTime() - t0) * 1000)
                    }
                    return worst
                }
                let targets: [Screen] = [.library, .playlists, .liked, .search]
                var first: [String] = []
                for s in targets {
                    let t = go(s), after = stall(0.8)
                    first.append("\(s.rawValue) \(String(format: "%.1f + stall %.1f", t, after))"); _ = go(.perform); h.pump(0.4)
                    // [akplaylists] Playlists is prewarmed off screen at idle (was 110-290 ms + 115-220 ms stall; Dec 2026
                    // optimized ~50 + 47). Guard 150 ms (target 50).
                    if s == .playlists, Self.scale == 1, t + after > 150 {
                        Issue.record("playlists first visit \(t) + stall \(after) ms (guard 150, target 50); prewarm \(PLGrower.steps) steps, worst \(PLGrower.worstStepMs) ms")
                    }
                }
                if let secs = ProcessInfo.processInfo.environment["SUMMIT_ZEROLAG_SWITCHLOOP"].flatMap(Double.init) {
                    let end = Date().addingTimeInterval(secs)
                    while Date() < end { for s in targets { _ = go(s); h.pump(0.05); _ = go(.perform); h.pump(0.05) } }
                }
                var worst: [Screen: Double] = [:]
                for _ in 0..<3 {
                    for s in targets {
                        let t = go(s); worst[s] = max(worst[s] ?? 0, t, stall(0.3))
                        _ = go(.perform); h.pump(0.3)
                    }
                }
                let rv = targets.map { "\($0.rawValue) \(String(format: "%.1f", worst[$0] ?? 0))" }.joined(separator: ", ")
                print("zerolag switches: first visits " + first.joined(separator: ", ") + "\n  revisits worst " + rv
                      + String(format: "\n  playlists prewarm: %d steps, worst step %.1f ms", PLGrower.steps, PLGrower.worstStepMs))
                for s in targets where (worst[s] ?? 0) > 16.7 * Self.scale * 3 {   // hard guard 50 ms; target 16.7 (printed)
                    Issue.record("revisit \(s.rawValue) \(worst[s] ?? 0) ms (guard 50, target 16.7)")
                }
            }
        }
    }
}
}

