import AppKit
import PerformEngine
import SummitObjC
import SummitUI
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
    /// Longest main-thread stall, ms. Round 2–3: ~71 ms, the main thread asleep in RenderBox's surface wait while three
    /// 2 Hz TimelineViews re-rendered (dark-reason line, stage stats, cue-stack test). Round 4: the first two are a
    /// model property and an AppKit text layer; measured 12.8 ms max (debug). Target one 120 Hz frame (8.3 ms).
    static let stallBudgetMs = 25.0

    /// Switching to the Lighting screen: action + SwiftUI update + layout + draw, synchronously (like perflib's walk).
    /// Measured from Perform (debug UIQA): round 1 488 ms; round 2 378 ms (control bar variant chosen from the width,
    /// not ViewThatFits). Most of what's left is Perform itself: Perform → Settings takes ~340 ms vs Settings →
    /// Lighting ~70 ms (`LightingProbeTests`, LIGHT_PROBE=1). Locked so it can't get worse; target < 50 ms.
    static let revisitBudgetMs = 500.0

    @Test func switchToLightingIsFast() async throws {
        try await SharedStateGate.run {
        // its own app window (closed after), like LightingLayoutTests: the shared fixture is left as it was
        UIQAEnv.setUp()
        let app = AppModel(route: Route(.perform), snapshot: true)
        app.library.apply(try UIQALibrary.payload())
        let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
        defer { h.close() }
        h.pump(1.0)
        struct F { let app: AppModel; let host: UIHost }
        let f = F(app: app, host: h)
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

    /// [perf] The control bar picks its row variant from the width (no ViewThatFits): each variant's real ideal width
    /// must fit within its threshold (else it would clip) and not be far under it (else a wider variant is lost).
    /// [aklight2] The bar is AppKit: its rows' ideal widths are computed by `LightControlBarView.rowWidth`.
    @Test func controlBarVariantWidths() async throws {
        try await SharedStateGate.run {
        _ = try UIQA.IdleBudgetTests.fixture()
        SummitFonts.register()
        let bar = LightControlBarView(ctx: LightRegionContext(app: nil, router: nil))
        var report: [String] = []
        for fit in LightControlBar.Fit.allCases {
            let w = bar.rowWidth(fit)
            let need = LightControlBar.needs[fit] ?? 0
            report.append("\(fit): ideal \(Int(w)) need \(Int(need)) [\(bar.rowReport(fit))]")
            #expect(w <= need, "\(fit) row is \(w) pt wide, over its threshold \(need): raise LightControlBar.needs")
            #expect(need - w <= 24, "\(fit) row is \(w) pt, threshold \(need) wastes room: lower LightControlBar.needs")
        }
        print("[perf] control bar variants: \(report.joined(separator: ", "))")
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
        // worst case: three Beat FX units (two on stem parts) + colour FX on every channel
        if let e = m.engine {
            e.fx("colour_select", ["kind": "space"])
            for (u, kind, ch, part) in [(0, "echo", 0, 1), (1, "roll", 1, 2), (2, "flanger", 2, 0)] {
                e.fx("fx_select", ["unit": u, "kind": kind])
                e.fx("fx_channel", ["unit": u, "channel": ch])
                if part != 0 { e.fx("fx_part", ["unit": u, "part": part]) }
                e.fx("fx_depth", ["unit": u, "value": 0.8])
                e.fx("fx_on", ["unit": u, "on": true])
            }
            for d in 0..<4 { e.fx("colour", ["deck": d, "value": 0.8]) }
        }
        f.host.pump(2.0)
        defer {
            if let e = m.engine {
                for u in 0..<3 { e.fx("fx_on", ["unit": u, "on": false]) }
                for d in 0..<4 { e.fx("colour", ["deck": d, "value": 0.5]) }
            }
            for d in 0..<PerformModel.maxDecks where m.decks[d].playing { m.togglePlay(d) }
            LightEnergy.shared.set(.off)
            light.turnOff()
            for d in 0..<4 where m.decks[d].loaded { m.eject(d) }   // leave the shared app as the next suite expects
            m.deckCount = 2
            f.app.router.go(.perform)
            f.host.pump(0.5)
        }
        await Task.yield()
        let r = f.host.layoutRate(over: 3)
        let diag = ProcessInfo.processInfo.environment["LIGHT_DIAG"] != nil   // layout-trigger stacks, stall stacks
        if diag { print("[perf] layout report:\n\(f.host.layoutReport())") }
        for (k, v) in SummitLayoutTraceStacks() where diag && (k.contains("UICountingHost") || k.contains("RBDrawing") || k.contains("ShapeHit")) { print("[stack] \(k)\n\(v)") }
        await Task.yield()
        // stalls: a 1 ms main-run-loop heartbeat; the longest gap between beats is the longest the main thread was busy
        var last = CACurrentMediaTime(), worst = 0.0
        var gaps: [Double] = []
        let beat = Timer(timeInterval: 0.001, repeats: true) { _ in
            let t = CACurrentMediaTime(); let g = (t - last) * 1000; last = t
            gaps.append(g); worst = max(worst, g)
        }
        RunLoop.main.add(beat, forMode: .common)
        let dog = MainHangWatchdog(threshold: 0.020)
        dog.label = "Lighting playing + FX"
        dog.start()
        let cpu = f.host.mainThreadCPU(over: 3)
        dog.stop()
        beat.invalidate()
        if diag { for s in dog.stalls { print("[perf-stall] \(s)\n" + s.stack.prefix(120).joined(separator: "\n")) } }
        print("[perf] stalls ≥ 20 ms: \(dog.stalls.map { String(format: "%.0f/%.0f", $0.ms, $0.cpuMs) })")
        gaps.sort()
        let p99 = gaps.isEmpty ? 0 : gaps[Int(Double(gaps.count - 1) * 0.99)]
        let fxOn = m.engine?.fxState().units.filter(\.on).count ?? 0
        print("[perf] Lighting High, 4 decks playing, \(fxOn) Beat FX on + colour FX @1512×982: \(r) layouts/s, main thread \(cpu) % CPU, stall p99 \(p99) ms, max \(worst) ms, lighting \(light.fps) fps \(light.renderMicros) µs")
        #expect(light.isOn, "lighting didn't start: \(light.lastError ?? "")")
        #expect(r <= Self.layoutBudget, "Lighting, 4 decks playing: \(r) whole-window layouts/s (budget \(Self.layoutBudget))\n\(f.host.layoutReport())")
        #expect(cpu <= Self.cpuBudget, "Lighting, 4 decks playing: main thread \(cpu) % CPU (budget \(Self.cpuBudget))")
        #expect(worst <= Self.stallBudgetMs, "Lighting, 4 decks playing: main thread stalled \(worst) ms (p99 \(p99) ms)")
            }
    }
}
}
