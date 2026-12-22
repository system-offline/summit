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
    struct Reading { var instr = 0.0, cycles = 0.0, cpu = 0.0, wake = 0.0, frames = 0.0, wave = 0.0 }

    /// A/B runs: FOOTPRINT_ROUNDS=3 and more; the suite takes one round.
    static let rounds = Int(ProcessInfo.processInfo.environment["FOOTPRINT_ROUNDS"] ?? "") ?? 1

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
                       cpu: Double(b.ri_user_time + b.ri_system_time - a.ri_user_time - a.ri_system_time) * (125.0 / 3.0) / 1e7 / dt,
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
            for round in 0..<Self.rounds {
                for d in 0..<4 { m.send(.seek(deck: d, seconds: 0)); m.send(.play(deck: d)) }
                show(.library); let base = Self.read(h, seconds: 3)
                show(.perform); let r = Self.read(h, seconds: 3)
                await Task.yield()
                // Measured 2-3 % and 5-9 %; a view that re-runs itself for ever is 100 %.
                #expect((r.instr - base.instr) / r.frames < 2_500_000, "a playing frame takes \((r.instr - base.instr) / r.frames / 1e6) M instructions (measured 1.4-1.75, was 3.2)")
                #expect(base.cpu < 25, "4 decks playing behind the Library take \(base.cpu) % of a core")
                #expect(r.cpu < 40, "4 decks playing on Perform take \(r.cpu) % of a core")
                print(String(format: "[work] round %d ui_kinstr_per_frame %.1f ui_kcycles_per_frame %.1f engine_minstr_s %.1f ui_minstr_s %.1f wave_frames_s %.0f driver_hz %.0f wakeups_s %.0f base_wakeups_s %.0f engine_mcycles_s %.0f engine_cpu %.2f all_cpu %.2f",
                             round, (r.instr - base.instr) / r.frames / 1e3, (r.cycles - base.cycles) / r.frames / 1e3, base.instr / 1e6, (r.instr - base.instr) / 1e6,
                             r.wave, r.frames, r.wake, base.wake, base.cycles / 1e6, base.cpu, r.cpu))
            }
            if let out = ProcessInfo.processInfo.environment["FOOTPRINT_SAMPLE"] {   // profiling aid
                show(.library)
                let p = Process(); p.executableURL = URL(fileURLWithPath: "/usr/bin/sample")
                p.arguments = ["\(getpid())", "2", "-f", out]
                try? p.run(); h.pump(4)
            }
            for d in 0..<4 { m.eject(d) }
            h.pump(0.3)
            // The engine off: what is left are Swift's own timers.
            m.stopAudio()
            for _ in 0..<20 { try await Task.sleep(for: .milliseconds(50)) }
            let off = Self.read(h, seconds: 3)
            m.startAudio(); h.pump(1)
            let on = Self.read(h, seconds: 3)
            print(String(format: "[work] wake-ups/s: engine off %.0f, engine on (null output, empty decks) %.0f", off.wake, on.wake))
        }
        }
    }

    /// Stop Audio ends the engine: its threads (and the sound card it holds open) must go, not run on unseen.
    @Test func stopAudioEndsTheEngine() async throws {
        try await PerformSetTests.onScreen { h, _, m in
            m.togglePlay(0); h.pump(1); await Task.yield()
            weak var e = m.engine
            try #require(e != nil)
            @MainActor func names() -> [String] { Self.named().map(\.0).filter { $0.hasPrefix("perform-output") || $0.hasPrefix("perform-housekeeping") }.sorted() }
            let before = names()
            m.stopAudio()
            for _ in 0..<40 where e != nil { h.pump(0.05); await Task.yield() }
            #expect(e == nil, "something still holds the engine")
            for _ in 0..<40 where !names().isEmpty { h.pump(0.05) }
            #expect(names().isEmpty, "still running: \(names()) (was \(before))")
            m.startAudio(); h.pump(0.5)
            #expect(names() == before, "after Start Audio: \(names()), before \(before)")
        }
    }

    // MARK: which thread wakes the processor

    static func named() -> [(String, thread_act_t)] {
        var list: thread_act_array_t?, n = mach_msg_type_number_t(0)
        guard task_threads(mach_task_self_, &list, &n) == KERN_SUCCESS, let list else { return [] }
        let me = mach_thread_self()
        return (0..<Int(n)).compactMap { i in
            guard list[i] != me, let p = pthread_from_mach_thread_np(list[i]) else { return nil }
            var buf = [CChar](repeating: 0, count: 64)
            pthread_getname_np(p, &buf, 64)
            let s = String(cString: buf)
            return s.isEmpty ? nil : (s, list[i])
        }
    }

    /// Wake-ups per second with the main thread asleep (nothing of ours runs on it): all threads, then with one engine
    /// thread at a time stopped. What goes away is that thread's.
    @Test func wakeUpsByThread() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let m = PerformModel.shared
            m.startAudio()
            RunLoop.main.run(until: Date().addingTimeInterval(1))
            @MainActor func rate(_ s: Double = 2) -> Double {
                let a = Self.usage(), t = CACurrentMediaTime()
                usleep(UInt32(s * 1e6))
                let b = Self.usage()
                return Double(b.ri_pkg_idle_wkups + b.ri_interrupt_wkups - a.ri_pkg_idle_wkups - a.ri_interrupt_wkups) / (CACurrentMediaTime() - t)
            }
            let threads = Self.named().filter { $0.0.hasPrefix("perform") }
            print("[wakes] engine threads: \(threads.map(\.0).sorted())")
            var all: [Double] = [], cut: [String: [Double]] = [:]
            for _ in 0..<Self.rounds {
                all.append(rate())
                for (name, t) in threads {
                    thread_suspend(t)
                    let r = rate(1)
                    thread_resume(t)
                    cut[name, default: []].append(r)
                }
            }
            @MainActor func med(_ v: [Double]) -> Double { v.sorted()[v.count / 2] }
            print(String(format: "[wakes] all threads: median %.0f/s (%.0f-%.0f)", med(all), all.min()!, all.max()!))
            for (n, v) in cut.sorted(by: { med($0.value) < med($1.value) }) {
                print(String(format: "[wakes] %@ stopped: %.0f/s (%.0f-%.0f) → it makes %.0f/s", n, med(v), v.min()!, v.max()!, med(all) - med(v)))
            }
            m.stopAudio()
            // Really wait: a status read under way holds the engine until the main queue runs its reply.
            for _ in 0..<20 { try await Task.sleep(for: .milliseconds(50)) }
            var off: [Double] = []
            for _ in 0..<5 { off.append(rate(1)) }
            print(String(format: "[wakes] engine off: median %.0f/s (%.0f-%.0f)", med(off), off.min()!, off.max()!))
            m.startAudio()
            #expect(med(off) < 60, "with the engine off, something else wakes the Mac \(med(off)) times a second")
        }
    }
}
}
