import AppKit
import Darwin
import PerformEngine
import QuartzCore
import SwiftUI
import Testing
@testable import Summit

/// [swcpu] Work per drawn frame, in instructions and cycles of the whole process (`proc_pid_rusage`): unlike CPU %, it can
/// be compared between runs on a busy Mac. The engine's own work is taken out by measuring the same 4 playing decks with
/// the Library shown (no Perform drawing) and subtracting it. `[work]` lines are machine-readable for A/B scripts.
extension UIQA {
@MainActor @Suite(.serialized) struct FootprintWorkTests {
    struct Reading { var instr = 0.0, cycles = 0.0, wake = 0.0, frames = 0.0, wave = 0.0 }

    static func usage() -> rusage_info_v6 {
        var r = rusage_info_v6()
        withUnsafeMutablePointer(to: &r) { p in
            p.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { _ = proc_pid_rusage(getpid(), RUSAGE_INFO_V6, $0) }
        }
        return r
    }

    static func read(_ h: UIHost, seconds: Double) -> Reading {
        let m = PerformModel.shared, sink = CountingSink()
        m.addSink(sink)
        let stats = PerformWaveStats(); PerformWaveStats.active = stats
        defer { m.removeSink(sink); PerformWaveStats.active = nil }
        let a = usage(), t0 = CACurrentMediaTime()
        h.pump(seconds)
        let b = usage(), dt = CACurrentMediaTime() - t0
        return Reading(instr: Double(b.ri_instructions &- a.ri_instructions) / dt, cycles: Double(b.ri_cycles &- a.ri_cycles) / dt,
                       wake: Double(b.ri_pkg_idle_wkups + b.ri_interrupt_wkups - a.ri_pkg_idle_wkups - a.ri_interrupt_wkups) / dt,
                       frames: Double(sink.frames) / dt, wave: Double(stats.read().frames.count) / dt)
    }

    @Test func workPerFrame() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            UIQAEnv.setUp()
            let m = PerformModel.shared
            let app = AppModel(route: Route(.perform), snapshot: true)
            app.library.apply(try UIQALibrary.payload())
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
            defer { h.close() }
            h.pump(1)
            PerformWaveZoom.seconds = 8
            m.deckCount = 4
            try await PerformLayoutTests.load(4)
            @MainActor func show(_ s: Screen) { app.router.go(s); h.pump(1.5) }
            for round in 0..<3 {
                for d in 0..<4 { m.send(.seek(deck: d, seconds: 0)); m.send(.play(deck: d)) }
                show(.library); let base = Self.read(h, seconds: 3)
                show(.perform); let r = Self.read(h, seconds: 3)
                await Task.yield()
                print(String(format: "[work] round %d ui_kinstr_per_frame %.1f ui_kcycles_per_frame %.1f engine_minstr_s %.1f ui_minstr_s %.1f wave_frames_s %.0f driver_hz %.0f wakeups_s %.0f base_wakeups_s %.0f",
                             round, (r.instr - base.instr) / r.frames / 1e3, (r.cycles - base.cycles) / r.frames / 1e3, base.instr / 1e6, (r.instr - base.instr) / 1e6,
                             r.wave, r.frames, r.wake, base.wake))
            }
            for d in 0..<4 { m.eject(d) }
            h.pump(0.3)
            // The engine off: what is left are Swift's own timers.
            m.stopAudio(); h.pump(0.5)
            let off = Self.read(h, seconds: 3)
            m.startAudio(); h.pump(1)
            let on = Self.read(h, seconds: 3)
            print(String(format: "[work] wake-ups/s: engine off %.0f, engine on (null output, empty decks) %.0f", off.wake, on.wake))
        }
        }
    }
}
}
