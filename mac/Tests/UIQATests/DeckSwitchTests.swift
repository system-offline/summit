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
    #if DEBUG
    /// Debug build: ~45 ms measured (first switch to 4 decks ~140 ms).
    static let budget = 0.15
    static let firstBudget = 0.3
    #else
    /// [akdecks] Optimized build (uiqa.sh --optimized): every switch < 50 ms (measured 40-43 ms; ~160-200 ms with the
    /// SwiftUI deck panels). The first switch to 4 decks shows decks C/D and the 4-deck FX / browser rows for the first
    /// time (measured 123 ms; 364 ms before).
    static let budget = 0.05
    static let firstBudget = 0.15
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

    /// [r32] The app does a switch in parts, one per frame: it must end exactly where the switch in one go ends.
    @Test func aStagedSwitchEndsTheSame() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
        UIQAEnv.setUp()
        let m = PerformModel.shared, was = RowStage.live
        defer { m.deckCount = 2; RowStage.live = was }
        m.deckCount = 2
        try await PerformLayoutTests.load(6)
        let app = AppModel(route: Route(.perform), snapshot: true)
        app.library.apply(try UIQALibrary.payload())
        let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
        defer { h.close() }
        await Task.yield()
        h.pump(0.8)
        @MainActor func views(_ v: NSView, _ path: String, _ out: inout [String]) {
            for (i, x) in v.subviews.enumerated() where !x.isHidden && !NSView.isVeiled(x) {
                let p = path + "/" + String(describing: type(of: x)) + String(i)
                out.append(p + " " + NSStringFromRect(x.frame)); views(x, p, &out)
            }
        }
        @MainActor func look(_ n: Int, _ name: String) -> (Set<String>, NSBitmapImageRep?) {
            m.setDeckCount(n); h.pump(0.6)
            var o: [String] = []; views(h.host, "", &o)
            h.window.displayIfNeeded()
            let rep = h.host.bitmapImageRepForCachingDisplay(in: h.host.bounds)
            if let rep { h.host.cacheDisplay(in: h.host.bounds, to: rep) }
            if let dir = ProcessInfo.processInfo.environment["SUMMIT_DECK_SHOTS"], let d = rep?.representation(using: .png, properties: [:]) {
                try? d.write(to: URL(fileURLWithPath: dir).appendingPathComponent(name + ".png"))
            }
            return (Set(o), rep)
        }
        RowStage.live = false
        _ = look(6, "x"); _ = look(4, "x"); _ = look(2, "x")
        let six = look(6, "one-go-6"), four = look(4, "one-go-4"), two = look(2, "one-go-2")
        RowStage.live = true
        for round in 0..<2 {
            for (n, ref) in [(4, four), (6, six), (4, four), (2, two), (6, six), (2, two)] {
                let got = look(n, "staged-\(n)")
                let gone = ref.0.subtracting(got.0).sorted(), new = got.0.subtracting(ref.0).sorted()
                #expect(gone.isEmpty && new.isEmpty, "round \(round), \(n) decks: only in one go \(gone.prefix(6)); only staged \(new.prefix(6))")
            }
        }
        // Changed its mind half way: 4 and back inside the same frames.
        m.setDeckCount(4); h.pump(0.012)
        let back = look(2, "staged-back")
        #expect(back.0 == two.0, "4 and back at once: \(back.0.symmetricDifference(two.0).sorted().prefix(6))")
        }
        }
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
        for n in [4, 2, 4, 2, 6, 2, 6, 4, 6, 2] {
            let t = Self.switchTime(h, to: n)
            times.append((n, t))
            h.pump(0.3)
            #expect(m.deckCount == n)
            #expect(h.frame("perfrow.decks.1") != nil || n == 2, "4 decks: second deck row missing")
        }
        let report = times.map { "→\($0.0): \(Int($0.1 * 1000)) ms" }.joined(separator: ", ")
        print("[deckswitch] \(report)")
        // [akdecks] Deck panels, lanes and mixers are AppKit views made once; a switch shows / hides them and lays
        // out once. Every switch after the first must be inside the budget.
        for (i, (n, t)) in times.enumerated() {
            let limit = i == 0 || i == 4 ? Self.firstBudget : Self.budget
            #expect(t < limit, "switch to \(n) decks took \(Int(t * 1000)) ms (budget \(Int(limit * 1000)) ms): \(report)")
        }
        }
        }
    }
}
}
