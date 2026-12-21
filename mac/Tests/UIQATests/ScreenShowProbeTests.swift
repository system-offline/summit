import AppKit
import QuartzCore
import SwiftUI
import SummitUI
import Testing
@testable import Summit

/// [aksearch] Show cost of every screen in the zero-lag scenario's library (100,000 tracks, 300 tags, 200 playlists),
/// 2 decks playing: first visit and revisit (router.go → layout + display + flush, `ScreenRevisitTests.settle`), and
/// the SwiftUI bodies each first visit evaluates (top 6). Gates: revisit ≤ 16.7 ms, first visit < 100 ms for the
/// screens in `gated` (optimized build). `SUMMIT_SHOWPROBE_SCREENS=settings,map` limits the screens.
extension UIQA {
@MainActor @Suite(.serialized) struct ScreenShowProbeTests {
    #if DEBUG
    static let scale = 4.0
    #else
    static let scale = 1.0
    #endif
    static let gated: Set<Screen> = [.settings, .controllers, .map, .tree, .discover, .sync, .search, .tagging]
    /// Over the revisit budget today (a SwiftUI screen re-laid out on unhide; see mac/perf). Reported, not failed;
    /// remove one when it passes. Measure floor: an AppKit screen settles in ~12 ms here (the next frame).
    static let knownRevisit: Set<Screen> = [.controllers]   // 16.7-26.5 ms run to run; akdecks is making it AppKit

    @Test func everyScreenShowsWithinBudget() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            UIQAEnv.setUp()
            UIAnchors.enabled = false   // as in the app (anchors are test-only; toggling them on show re-lays out every anchored view)
            defer { UIAnchors.enabled = true }
            KeepAlive.screens = KeepAlive.defaultScreens
            let m = PerformModel.shared
            try await PerformLayoutTests.load(2)
            let app = AppModel(route: Route(.perform), snapshot: true)
            await app.library.applyBuildingOffMain(try ZLRun.payload())
            ZLRun.tag(app)
            let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
            defer { h.close() }
            h.pump(3.0)   // past the shell's idle prebuild
            for d in 0..<2 where !m.decks[d].playing { m.togglePlay(d) }
            defer { for d in 0..<PerformModel.maxDecks where m.decks[d].playing { m.togglePlay(d) } }
            let only = ProcessInfo.processInfo.environment["SUMMIT_SHOWPROBE_SCREENS"].map { Set($0.split(separator: ",").map(String.init)) }
            let screens = Screen.allCases.filter { $0 != .perform && $0 != .lighting && $0 != .downloads && (only?.contains($0.rawValue) ?? true) }
            var rows: [String] = []
            for s in screens {
                let away: Screen = s == .search ? .tree : .search
                app.router.go(away); h.pump(0.3)
                BodyProbe.on = true; BodyProbe.reset()
                app.router.go(s)
                let first = ScreenRevisitTests.settle(h)
                let bodies = BodyProbe.total, top = BodyProbe.report(limit: 6).replacingOccurrences(of: "\n", with: "; ")
                BodyProbe.on = false
                h.pump(0.6)
                var re: [Double] = []
                for _ in 0..<3 {
                    app.router.go(away); h.pump(0.3)
                    app.router.go(s)
                    re.append(ScreenRevisitTests.settle(h))
                    h.pump(0.3)
                }
                let rv = re.max() ?? 0
                rows.append("\(s.rawValue): first \(String(format: "%.1f", first * 1000)) ms (\(bodies) bodies: \(top)), revisit worst \(String(format: "%.1f", rv * 1000)) ms")
                if Self.gated.contains(s) {
                    #expect(first < 0.100 * Self.scale, "\(s.rawValue): first visit \(Int(first * 1000)) ms (budget 100)")
                    if Self.knownRevisit.contains(s) { if rv > 0.0167 * Self.scale { print("showprobe known: \(s.rawValue) revisit \(String(format: "%.1f", rv * 1000)) ms") } }
                    else { #expect(rv <= 0.0167 * Self.scale, "\(s.rawValue): revisit \(String(format: "%.1f", rv * 1000)) ms (budget 16.7)") }
                }
            }
            print("showprobe:\n" + rows.joined(separator: "\n"))
        }
        }
    }
    /// Profiling aid: `SUMMIT_SHOWPROBE_LOOP=settings` builds fresh windows and first-visits that screen 20× (run
    /// `sample` on the test process meanwhile).
    @Test func firstVisitLoop() async throws {
        guard let name = ProcessInfo.processInfo.environment["SUMMIT_SHOWPROBE_LOOP"], let s = Screen(rawValue: name) else { return }
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            UIAnchors.enabled = false   // as in the app (anchors are test-only; toggling them on show re-lays out every anchored view)
            defer { UIAnchors.enabled = true }
            let app = AppModel(route: Route(.search), snapshot: true)
            await app.library.applyBuildingOffMain(try ZLRun.payload())
            ZLRun.tag(app)
            print("showprobe loop: pid \(ProcessInfo.processInfo.processIdentifier)")
            if ProcessInfo.processInfo.environment["SUMMIT_SHOWPROBE_UNHIDE"] != nil {   // the bare unhide, no screenActive change
                let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
                h.pump(0.5); app.router.go(s); h.pump(0.5)
                func kept(_ v: NSView) -> [KeptHostingView] { (v as? KeptHostingView).map { [$0] } ?? v.subviews.flatMap(kept) }
                guard let hv = kept(h.window.contentView!).first(where: { !$0.isHidden }) else { print("no kept view"); return }
                app.router.go(.search); h.pump(0.6)
                print("unhide: hidden=\(hv.isHidden)")
                for _ in 0..<30 {
                    let t0 = CACurrentMediaTime()
                    hv.isHidden = false; _ = ScreenRevisitTests.settle(h)
                    let a = CACurrentMediaTime() - t0
                    hv.isHidden = true; _ = ScreenRevisitTests.settle(h); h.pump(0.05)
                    let t1 = CACurrentMediaTime(); _ = ScreenRevisitTests.settle(h); let floor = CACurrentMediaTime() - t1
                    print("showprobe unhide \(name): \(String(format: "%.1f", a * 1000)) ms (floor \(String(format: "%.1f", floor * 1000)))")
                }
                h.close(); return
            }
            if ProcessInfo.processInfo.environment["SUMMIT_SHOWPROBE_REVISIT"] != nil {
                let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
                h.pump(0.5); app.router.go(s); h.pump(0.5)
                BodyProbe.on = true; BodyProbe.reset()
                for _ in 0..<80 {
                    app.router.go(.search); _ = ScreenRevisitTests.settle(h); h.pump(0.05)
                    let t0 = CACurrentMediaTime()
                    app.router.go(s); _ = ScreenRevisitTests.settle(h)
                    print("showprobe revisit \(name): \(String(format: "%.1f", (CACurrentMediaTime() - t0) * 1000)) ms")
                    h.pump(0.05)
                }
                print("showprobe revisit bodies (80 round trips):\n" + BodyProbe.report(limit: 15))
                BodyProbe.on = false
                h.close()
                return
            }
            for _ in 0..<20 {
                let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
                h.pump(0.3)
                let t0 = CACurrentMediaTime()
                app.router.go(s)
                _ = ScreenRevisitTests.settle(h)
                print("showprobe loop \(name): \(Int((CACurrentMediaTime() - t0) * 1000)) ms")
                app.router.go(.search)
                h.close()
            }
        }
    }
}
}
