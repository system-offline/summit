import AppKit
import PerformEngine
import SummitObjC
import SwiftUI
import SummitUI
import Testing
@testable import Summit

/// [uifix] CPU budget of the real screens: the whole app window (RootView) hosted at the user's full-screen size with a
/// real engine on the null output and a synthetic track. Counts whole-window SwiftUI layout passes per second (each is
/// a full layout + render of the window: the thing that burned 75 % of a core with two decks paused) and the rate at
/// which per-frame sinks (waveforms, times, meters) are fed while playing.
///
/// Budgets: idle (nothing playing) ≤ 4 layouts/s on every screen (the CDJ blink is 2 Hz), playing ≤ 4 layouts/s
/// (headers never re-render per frame), sinks ≥ 55 frames/s.
extension UIQA {
@MainActor @Suite(.serialized) struct IdleBudgetTests {
    /// One app window for the whole suite (PerformModel is a process-wide singleton, like in the app).
    @MainActor final class Fixture {
        let app: AppModel
        let host: UIHost
        init() throws {
            UIQAEnv.setUp()
            let a = AppModel(route: Route(.perform), snapshot: true)
            a.library.apply(try UIQALibrary.payload())
            app = a
            host = UIHost(size: UIHost.fullScreen1512) { RootView().environment(a) }
            host.pump(1.0)
        }
    }
    nonisolated(unsafe) static var shared: Fixture?
    static func fixture() throws -> Fixture {
        if let f = shared { return f }
        let f = try Fixture()
        shared = f
        return f
    }

    static let idleBudget = 0.5   // nothing redraws through SwiftUI when nothing moves
    /// Main-thread CPU (% of one core) when nothing moves: the "idle ≤ 3 %" target for the whole app, of which the
    /// main thread is most. Measured on the test's main thread (thread CPU time), so a busy machine doesn't fail it.
    static let idleCPUBudget = 3.0   // debug build, harness pump included (~0.6 %)
    static let playingBudget = 1.5   // the Controller panel's 1 Hz frame-loop stats (a "why" view)

    private func go(_ f: Fixture, _ s: Screen) {
        f.app.router.go(s)
        f.host.pump(1.2)   // appear, settle, let the frame driver drop to its idle rate
    }

    private func load(_ decks: Int) async throws {
        let m = PerformModel.shared
        let wav = TestAudio.wav()
        for d in 0..<decks where !m.decks[d].loaded {
            try await m.loadFileForTesting(wav, deck: d, id: "t\(d)")
        }
        for d in 0..<PerformModel.maxDecks where m.decks[d].playing { m.togglePlay(d) }
    }

    @Test func performEmptyIsQuiet() async throws {
        try await SharedStateGate.run(keeping: Self.shared?.host) {
        let f = try Self.fixture()
        go(f, .perform)
        await Task.yield()
        let r = f.host.layoutRate(over: 2)
        #expect(r <= Self.idleBudget, "Perform, empty decks: \(r) layouts/s\n\(f.host.layoutReport())")
            }
    }

    @Test func performTwoDecksPausedIsQuiet() async throws {
        try await SharedStateGate.run(keeping: Self.shared?.host) {
        let f = try Self.fixture()
        PerformModel.shared.deckCount = 2
        go(f, .perform)
        try await load(2)
        f.host.pump(2.0)
        await Task.yield()
        let r = f.host.layoutRate(over: 3)
        #expect(r <= Self.idleBudget, "Perform, 2 decks loaded + paused: \(r) layouts/s (budget \(Self.idleBudget))\n\(f.host.layoutReport())")
        #expect(PerformModel.shared.isIdleRate, "nothing moves: the frame driver should be at its idle rate")
        #expect(PerformBlinkView.live > 0, "paused decks blink their CUE / PLAY keys")
        #expect(PerformBlinkView.blinking == PerformBlinkView.live, "every blinker has its Core Animation blink")
        await Task.yield()
        let cpu = f.host.mainThreadCPU(over: 3)
        #expect(cpu <= Self.idleCPUBudget, "Perform, 2 decks loaded + paused: main thread \(cpu) % CPU (budget \(Self.idleCPUBudget))")
            }
    }

    @Test func performFourDecksPausedIsQuiet() async throws {
        try await SharedStateGate.run(keeping: Self.shared?.host) {
        let f = try Self.fixture()
        PerformModel.shared.deckCount = 4
        go(f, .perform)
        try await load(4)
        f.host.pump(2.0)
        await Task.yield()
        let r = f.host.layoutRate(over: 3)
        #expect(r <= Self.idleBudget, "Perform, 4 decks loaded + paused: \(r) layouts/s\n\(f.host.layoutReport())")
        await Task.yield()
        let cpu = f.host.mainThreadCPU(over: 3)
        #expect(cpu <= Self.idleCPUBudget, "Perform, 4 decks loaded + paused: main thread \(cpu) % CPU (budget \(Self.idleCPUBudget))")
        PerformModel.shared.deckCount = 2
            }
    }

    @Test func performPlayingRelayoutsOnlyWhatMoves() async throws {
        try await SharedStateGate.run(keeping: Self.shared?.host) {
        let f = try Self.fixture()
        PerformModel.shared.deckCount = 2
        go(f, .perform)
        try await load(2)
        let m = PerformModel.shared
        let sink = CountingSink()
        m.addSink(sink)
        m.send(.play(deck: 0)); m.send(.play(deck: 1))
        f.host.pump(1.5)
        sink.frames = 0
        let t0 = CACurrentMediaTime()
        await Task.yield()
        let r = f.host.layoutRate(over: 3)
        let hz = Double(sink.frames) / (CACurrentMediaTime() - t0)
        m.removeSink(sink)
        m.togglePlay(0); m.togglePlay(1)
        #expect(r <= Self.playingBudget, "Perform, 2 decks playing: \(r) whole-window layouts/s (budget \(Self.playingBudget))\n\(f.host.layoutReport())")
        #expect(hz >= 55, "frame sinks (waveforms, times) fed at \(hz) Hz while playing; want ≥ 55")
        #expect(!m.isIdleRate)
        #expect(PerformBlinkView.live == 0, "nothing blinks while both decks play")
            }
    }

    @Test(arguments: [Screen.lighting, .library, .downloads, .settings])
    func screenIdleIsQuiet(_ s: Screen) async throws {
        try await SharedStateGate.run(keeping: Self.shared?.host) {
        let f = try Self.fixture()
        try await load(2)   // decks loaded + paused, like the user's app
        go(f, s)
        f.host.pump(1.0)
        await Task.yield()
        // Settled = a quiet half second with no view bodies: a screen's first async load (Downloads reloads its
        // accounts, jobs and batch on show) may land after the fixed pump; idle is what comes after that.
        for _ in 0..<10 {
            BodyProbe.reset(); BodyProbe.on = true
            f.host.pump(0.5)
            await Task.yield()
            BodyProbe.on = false
            if BodyProbe.total == 0 { break }
        }
        BodyProbe.reset(); BodyProbe.on = true
        let r = f.host.layoutRate(over: 2)
        BodyProbe.on = false
        #expect(r <= Self.idleBudget, "\(s.rawValue), idle: \(r) layouts/s\n\(f.host.layoutReport())\nbodies:\n\(BodyProbe.report())")
        await Task.yield()
        let cpu = f.host.mainThreadCPU(over: 2)
        #expect(cpu <= Self.idleCPUBudget, "\(s.rawValue), idle: main thread \(cpu) % CPU (budget \(Self.idleCPUBudget))")
        go(f, .perform)
            }
    }
}

}

/// Counts frames handed to sinks (what a waveform gets).
@MainActor final class CountingSink: PerformFrameSink {
    var frames = 0
    func render(_ m: PerformModel) { frames += 1 }
}
