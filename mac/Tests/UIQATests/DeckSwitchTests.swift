import AppKit
import QuartzCore
import SwiftUI
import SummitUI
import Testing
@testable import Summit

/// [deckswitch] Switching Perform between 2 and 4 decks (header 2 | 4) must feel instant: the user saw it take a
/// couple of seconds. Measures the main-thread wall time from `setDeckCount` until the window has laid out and drawn
/// the new layout, with decks A and B loaded, at 1512×982, both directions.
extension UIQA {
@MainActor @Suite(.serialized) struct DeckSwitchTests {
    static let budget = 0.15   // seconds: the target (known issue until met)
    #if DEBUG
    /// [perfui] Regression guard (debug): ~430 ms measured after the deck rows' CachedFit, ~730 ms before.
    static let medianGuard = 0.65
    #else
    /// [fixedlayout] Optimized build (uiqa.sh --optimized): 162-218 ms after KeptScreensHost + the browser header's
    /// CachedFit (first switch to 4 decks ~350 ms), ~415 ms before.
    static let medianGuard = 0.35
    #endif

    /// Wall time of one switch: the model change, then run-loop turns + layout + display until nothing is pending.
    static func switchTime(_ h: UIHost, to n: Int) -> Double {
        let t0 = CACurrentMediaTime()
        PerformModel.shared.setDeckCount(n)
        for _ in 0..<3 {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.001))
            h.host.layoutSubtreeIfNeeded()
            h.window.displayIfNeeded()
            CATransaction.flush()
        }
        return CACurrentMediaTime() - t0
    }

    @Test func switchingDeckCountIsFast() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
        UIQAEnv.setUp()
        let m = PerformModel.shared
        defer { m.deckCount = 2 }
        m.deckCount = 2
        try await PerformLayoutTests.load(2)
        let app = AppModel(route: Route(.perform), snapshot: true)
        app.library.apply(try UIQALibrary.payload())
        let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
        defer { h.close() }
        await Task.yield()
        h.pump(0.8)
        if let out = ProcessInfo.processInfo.environment["DECKSWITCH_SAMPLE"] {   // profiling aid: `sample` this process while switching
            let p = Process()
            p.executableURL = URL(fileURLWithPath: "/usr/bin/sample")
            p.arguments = ["\(getpid())", "6", "-f", out]
            try p.run()
            let end = Date().addingTimeInterval(15)
            var n = 4
            while Date() < end { _ = Self.switchTime(h, to: n); n = 6 - n }
        }
        var times: [(Int, Double)] = []
        for n in [4, 2, 4, 2] {
            let t = Self.switchTime(h, to: n)
            times.append((n, t))
            h.pump(0.3)
            #expect(m.deckCount == n)
            #expect(h.frame("perfrow.decks.1") != nil || n == 2, "4 decks: second deck row missing")
        }
        let report = times.map { "→\($0.0): \(Int($0.1 * 1000)) ms" }.joined(separator: ", ")
        print("[deckswitch] \(report)")
        // [perfui] Hard guard on the gain so far (CachedFit in the deck rows / header: ~730 -> ~430 ms median): the
        // median switch must stay under `medianGuard` while the 150 ms target is still open.
        let median = times.map(\.1).sorted()[times.count / 2]
        #expect(median < Self.medianGuard, "median switch \(Int(median * 1000)) ms (guard \(Int(Self.medianGuard * 1000)) ms): \(report)")
        // The first switch each way may build views for the first time; every one must stay inside the budget.
        // Known issue until the deck panels' nested ViewThatFits / stack probing is cut (~650-750 ms today):
        // the switch re-measures every deck panel (each ViewThatFits candidate, probed twice per enclosing stack).
        // [perfui] Left: the browser header's and the FX row's ViewThatFits (~200 ms together, measured by removing them).
        withKnownIssue("2 ⇄ 4 deck switch 160-360 ms optimized: the deck panels' CachedFit rows and the FX row", isIntermittent: true) {
            for (n, t) in times {
                #expect(t < Self.budget, "switch to \(n) decks took \(Int(t * 1000)) ms (budget \(Int(Self.budget * 1000)) ms): \(report)")
            }
        }
        }
        }
    }
}
}
