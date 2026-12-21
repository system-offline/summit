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
    static let budget = 0.05   // seconds per revisit: the target, hard on the optimized build (uiqa.sh --optimized)
    /// Regression guard: median ~200 ms kept alive, ~500 ms when Perform was rebuilt on every visit.
    static let medianGuard = 0.35
    #if DEBUG
    static let optimized = false
    #else
    static let optimized = true
    #endif
    /// [fixedlayout] Every screen revisit, per screen: the target (known issue until met).
    static let everyBudget = 0.05
    /// Regression guards. Optimized build, Dec 2026, loaded machine, each kept screen in its own NSHostingView
    /// (KeptScreensHost): Playlists / Controllers / Sync / Downloads 42-54 ms, Liked ~80, Lighting 74-85, Perform 42-66
    /// after its first revisit (first 225-325), Library first revisit ~220. SwiftUI-stacked before: 100-160 / 350 / 700.
    static func everyGuard(_ s: Screen) -> Double {
        let heavy = s == .perform || s == .lighting || s == .library
        return (heavy ? 0.6 : 0.2) * (optimized ? 1 : 3)
    }
    /// Physical footprint (MB) with every screen alive: a guard (the 50k-track library isn't loaded here).
    static let footprintGuardMB = 2500.0

    static func footprintMB() -> Double {
        var info = task_vm_info_data_t()
        var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<integer_t>.size)
        let kr = withUnsafeMutablePointer(to: &info) {
            $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count) }
        }
        return kr == KERN_SUCCESS ? Double(info.phys_footprint) / 1_048_576 : 0
    }

    /// [fixedlayout] Every screen kept alive: coming back to any of them is a visibility change (< 50 ms on the
    /// optimized build), and with all of them alive behind a light screen nothing hidden does periodic work.
    @Test func revisitingEveryScreenIsInstantAndHiddenScreensAreIdle() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
        UIQAEnv.setUp()
        KeepAlive.screens = KeepAlive.defaultScreens
        if let only = ProcessInfo.processInfo.environment["REVISIT_KEEP"] {   // bisecting: e.g. perform,lighting
            KeepAlive.screens = Set(only.split(separator: ",").compactMap { Screen(rawValue: String($0)) })
        }
        defer { KeepAlive.screens = KeepAlive.defaultScreens }
        let m = PerformModel.shared
        defer { m.deckCount = 2 }
        m.deckCount = 4
        try await PerformLayoutTests.load(2)
        let app = AppModel(route: Route(.perform), snapshot: true)
        app.library.apply(try UIQALibrary.payload())
        let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
        defer { h.close() }
        UIAnchors.enabled = false
        defer { UIAnchors.enabled = true }
        await Task.yield()
        h.pump(0.8)
        let mb0 = Self.footprintMB()
        // Map: its own live Metal canvas; snapshot hosts use the static one. Every other sidebar screen.
        let screens = Screen.allCases
        for s in screens { app.router.go(s); _ = Self.settle(h); h.pump(0.4) }   // first visits: built once
        app.router.go(.settings); _ = Self.settle(h); h.pump(0.5)
        let mb1 = Self.footprintMB()
        print("[revisit] footprint: \(Int(mb0)) MB Perform only -> \(Int(mb1)) MB with all \(screens.count) screens alive")
        #expect(mb1 < Self.footprintGuardMB, "footprint with every screen alive \(Int(mb1)) MB")

        // Hidden screens idle: Settings shown, every other screen alive behind it.
        let rate = h.layoutRate(over: 2)
        print("[revisit] layouts/s on Settings with every screen alive: \(rate)")
        #expect(rate <= 0.5, "\(rate) whole-window layouts/s with every screen alive behind Settings\n\(h.layoutReport())")
        #expect(m.drivingView == nil, "a hidden screen drives frames behind Settings: \(String(describing: m.drivingView))")

        var worst: [(Screen, Double)] = []
        for s in screens where s != .settings && KeepAlive.screens.contains(KeepAlive.slot(s)) {
            var times: [Double] = []
            for away in [Screen.settings, .library, .settings] where away != s {
                app.router.go(away); _ = Self.settle(h); h.pump(0.15)
                app.router.go(s)
                times.append(Self.settle(h))
                h.pump(0.15)
            }
            worst.append((s, times.max() ?? 0))
        }
        let report = worst.map { "\($0.0.rawValue) \(Int($0.1 * 1000))" }.joined(separator: ", ")
        print("[revisit] every screen, worst revisit ms (\(Self.optimized ? "optimized" : "debug")): \(report)")
        for (s, t) in worst {
            #expect(t < Self.everyGuard(s), "\(s.rawValue) revisit took \(Int(t * 1000)) ms (guard \(Int(Self.everyGuard(s) * 1000)) ms): \(report)")
        }
        // Known: the first revisit of Perform / Library still re-lays out the shown screen (~220-320 ms); later ones
        // are ~40-80 ms, of which the test's layout tracer is a good part.
        withKnownIssue("screen revisit > 50 ms (optimized: first Perform / Library revisit ~220-320 ms, Lighting ~80)", isIntermittent: true) {
            for (s, t) in worst {
                #expect(t < Self.everyBudget, "\(s.rawValue) revisit took \(Int(t * 1000)) ms (budget \(Int(Self.everyBudget * 1000)) ms): \(report)")
            }
        }
        }
        }
    }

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
        defer { KeepAlive.screens = KeepAlive.defaultScreens }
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
