import AppKit
import QuartzCore
import SwiftUI
import SummitUI
import Testing
@testable import Summit

/// [perfui] Coming back to Perform must be instant: it is kept alive (KeepAlive) instead of rebuilt (409–884 ms per
/// revisit before). While hidden behind another screen it must cost nothing per frame: no frame driver from its host,
/// its display-link sinks skipped, its anchors gone, its shortcuts not installed.
extension UIQA {
@MainActor @Suite(.serialized) struct ScreenRevisitTests {
    static let budget = 0.05   // seconds per revisit: the target
    /// Regression guard: median ~200 ms kept alive, ~500 ms when Perform was rebuilt on every visit.
    static let medianGuard = 0.35

    static func settle(_ h: UIHost) -> Double {
        let t0 = CACurrentMediaTime()
        for _ in 0..<3 {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.001))
            h.host.layoutSubtreeIfNeeded()
            h.window.displayIfNeeded()
            CATransaction.flush()
        }
        return CACurrentMediaTime() - t0
    }

    @Test func revisitingPerformIsInstantAndHiddenPerformIsIdle() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
        UIQAEnv.setUp()
        if ProcessInfo.processInfo.environment["REVISIT_NOKEEP"] != nil { KeepAlive.screens = [] }   // before / after
        defer { KeepAlive.screens = [.perform] }
        if ProcessInfo.processInfo.environment["REVISIT_KEEPALL"] != nil { KeepAlive.screens = Set(Screen.allCases) }
        let m = PerformModel.shared
        defer { m.deckCount = 2 }
        m.deckCount = 4
        try await PerformLayoutTests.load(2)
        let app = AppModel(route: Route(.perform), snapshot: true)
        app.library.apply(try UIQALibrary.payload())
        let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
        defer { h.close() }
        // Timed like the app: no test anchors (their probes are built and torn down on every show / hide, test-only cost).
        UIAnchors.enabled = false
        defer { UIAnchors.enabled = true }
        await Task.yield()
        h.pump(0.8)
        #expect(m.drivingView is PerformDisplayLinkHost.HostView, "Perform shown but not driving frames")
        if let out = ProcessInfo.processInfo.environment["REVISIT_SAMPLE"] {   // profiling aid: `sample` while switching
            let p = Process()
            p.executableURL = URL(fileURLWithPath: "/usr/bin/sample")
            p.arguments = ["\(getpid())", "6", "-f", out]
            try p.run()
            let end = Date().addingTimeInterval(8)
            let base = ProcessInfo.processInfo.environment["REVISIT_BASE"] != nil
            if base { app.router.go(.settings); _ = Self.settle(h) }
            while Date() < end {
                app.router.go(base ? .controllers : .library); _ = Self.settle(h)
                app.router.go(base ? .settings : .perform); _ = Self.settle(h)
            }
        }
        if ProcessInfo.processInfo.environment["REVISIT_BASE"] != nil {   // the shell's own cost: two light screens
            for s2 in [Screen.settings, .controllers, .settings, .controllers, .downloads, .settings] {
                app.router.go(s2); let t = Self.settle(h); h.pump(0.2)
                print("[revisit] base -> \(s2): \(Int(t * 1000)) ms")
            }
        }
        var times: [Double] = []
        for other in [Screen.library, .lighting, .settings, .library] {
            app.router.go(other)
            let away = Self.settle(h)
            print("[revisit] Perform -> \(other): \(Int(away * 1000)) ms")
            h.pump(0.3)
            // Hidden: Perform's host doesn't drive frames.
            if other != .lighting {   // Lighting drives frames from its own host
                #expect(m.drivingView == nil || !(m.drivingView is PerformDisplayLinkHost.HostView), "hidden Perform drives frames on \(other)")
            }
            app.router.go(.perform)
            let t = Self.settle(h)
            times.append(t)
            h.pump(0.3)
            #expect(m.drivingView is PerformDisplayLinkHost.HostView, "Perform back from \(other) but not driving frames")
        }
        let report = times.map { "\(Int($0 * 1000)) ms" }.joined(separator: ", ")
        print("[revisit] Perform revisit: \(report)")
        // Hard guard on the gain so far (~500 ms rebuilt -> ~200 ms kept alive, median of 4).
        let median = times.sorted()[times.count / 2]
        #expect(median < Self.medianGuard, "median Perform revisit \(Int(median * 1000)) ms (guard \(Int(Self.medianGuard * 1000)) ms): \(report)")
        // Known issue until the rest goes (the screen left behind is torn down in the same pass; Perform's remaining
        // ViewThatFits; @AppStorage notifications re-running PerformScreen's body).
        withKnownIssue("Perform revisit ~150-230 ms, target < 50 ms", isIntermittent: true) {
            for t in times { #expect(t < Self.budget, "Perform revisit took \(Int(t * 1000)) ms (budget \(Int(Self.budget * 1000)) ms): \(report)") }
        }
        }
        }
    }
}
}
