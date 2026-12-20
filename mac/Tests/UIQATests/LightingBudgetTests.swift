import AppKit
import PerformEngine
import SummitObjC
import SwiftUI
import Testing
@testable import Summit

/// [perf] Lighting screen budget (perflight): the whole app window at the user's full-screen size (1512×982) on the
/// Lighting screen, lighting On at High, 4 decks playing. The stage visualizer is Metal and the timeline playhead and
/// deck strip are CALayers on Perform's display link, so the SwiftUI window must not re-lay out at frame rate, the
/// main thread must stay a small part of one core, and it must never stall longer than one 120 Hz frame.
extension UIQA {
@MainActor @Suite(.serialized) struct LightingBudgetTests {
    /// Whole-window layouts per second. Measured 19–45/s (perflight round 1), with SwiftUI Menu labels (AppKit popup
    /// buttons) re-measured on each pass while decks play; locked here so it can't get worse. Target: ≤ 6 (the 4 Hz poll).
    static let layoutBudget = 60.0
    /// Main-thread CPU % of one core (debug build, harness pump included).
    static let cpuBudget = 60.0
    /// Longest main-thread stall, ms (one 120 Hz frame is 8.3 ms; generous for a debug build under the test runner).
    static let stallBudgetMs = 50.0

    /// Switching to the Lighting screen: action + SwiftUI update + layout + draw, synchronously (like perflib's walk).
    /// Measured (perflight round 1, debug UIQA): first 719 ms, revisits median 488 ms, nearly all SwiftUI layout
    /// (StackLayout priority sorting under a GeometryReader). Locked so it can't get worse; target < 50 ms.
    static let revisitBudgetMs = 750.0

    @Test func switchToLightingIsFast() async throws {
        try await SharedStateGate.run {
        let f = try UIQA.IdleBudgetTests.fixture()
        var ms: [Double] = []
        let n = Int(ProcessInfo.processInfo.environment["LIGHT_SWITCH_N"] ?? "") ?? 6
        for _ in 0..<n {
            f.app.router.go(.perform)
            f.host.pump(0.3)
            let t0 = CACurrentMediaTime()
            f.app.router.go(.lighting)
            f.host.pump(0.0)
            ms.append((CACurrentMediaTime() - t0) * 1000)
            f.host.pump(0.3)
        }
        f.app.router.go(.perform)
        f.host.pump(0.3)
        let revisits = ms.dropFirst().sorted()
        let med = revisits.isEmpty ? 0 : revisits[revisits.count / 2]
        print("[perf] switch to Lighting: first \(ms.first ?? 0) ms, revisits \(revisits.map { Int($0) }) ms (median \(med))")
        #expect(med <= Self.revisitBudgetMs, "switching to Lighting takes \(med) ms (budget \(Self.revisitBudgetMs))")
            }
    }

    @Test func lightingHighFourDecksPlaying() async throws {
        try await SharedStateGate.run {
        let f = try UIQA.IdleBudgetTests.fixture()
        let m = PerformModel.shared
        m.deckCount = 4
        let wav = TestAudio.wav()
        for d in 0..<4 where !m.decks[d].loaded { try await m.loadFileForTesting(wav, deck: d, id: "t\(d)") }
        f.app.router.go(.lighting)
        f.host.pump(1.0)
        let light = LightModel.shared
        light.turnOn()
        LightEnergy.shared.set(.high)
        for d in 0..<4 where !m.decks[d].playing { m.send(.play(deck: d)) }
        f.host.pump(2.0)
        defer {
            for d in 0..<PerformModel.maxDecks where m.decks[d].playing { m.togglePlay(d) }
            LightEnergy.shared.set(.off)
            light.turnOff()
            m.deckCount = 2
            f.app.router.go(.perform)
            f.host.pump(0.5)
        }
        await Task.yield()
        let r = f.host.layoutRate(over: 3)
        await Task.yield()
        // stalls: a 1 ms main-run-loop heartbeat; the longest gap between beats is the longest the main thread was busy
        var last = CACurrentMediaTime(), worst = 0.0
        var gaps: [Double] = []
        let beat = Timer(timeInterval: 0.001, repeats: true) { _ in
            let t = CACurrentMediaTime(); let g = (t - last) * 1000; last = t
            gaps.append(g); worst = max(worst, g)
        }
        RunLoop.main.add(beat, forMode: .common)
        let cpu = f.host.mainThreadCPU(over: 3)
        beat.invalidate()
        gaps.sort()
        let p99 = gaps.isEmpty ? 0 : gaps[Int(Double(gaps.count - 1) * 0.99)]
        print("[perf] Lighting High, 4 decks playing @1512×982: \(r) layouts/s, main thread \(cpu) % CPU, stall p99 \(p99) ms, max \(worst) ms, lighting \(light.fps) fps \(light.renderMicros) µs")
        #expect(light.isOn, "lighting didn't start: \(light.lastError ?? "")")
        #expect(r <= Self.layoutBudget, "Lighting, 4 decks playing: \(r) whole-window layouts/s (budget \(Self.layoutBudget))\n\(f.host.layoutReport())")
        #expect(cpu <= Self.cpuBudget, "Lighting, 4 decks playing: main thread \(cpu) % CPU (budget \(Self.cpuBudget))")
        #expect(worst <= Self.stallBudgetMs, "Lighting, 4 decks playing: main thread stalled \(worst) ms (p99 \(p99) ms)")
            }
    }
}
}
