import AppKit
import Darwin
import Metal
import PerformEngine
import QuartzCore
import SwiftUI
import Testing
@testable import Summit

/// [swcpu] The whole process's footprint per screen and state: CPU of every thread (named), idle wake-ups, energy, and
/// waveform frames drawn. Numbers count the null-output audio engine and the harness's 60 Hz frame timer; the budgets are on
/// what this area owns (main thread, wake-ups, frames drawn).
@MainActor enum Footprint {
    struct Reading {
        var cpu = 0.0, main = 0.0, wakeups = 0.0, milliwatts = 0.0, waveFrames = 0.0, driverHz = 0.0
        var threads: [(name: String, cpu: Double)] = []
        var line: String {
            String(format: "cpu %5.1f %%  main %5.2f %%  wakeups %5.0f/s  %5.0f mW  wave frames %4.0f/s  driver %3.0f Hz | ", cpu, main, wakeups, milliwatts, waveFrames, driverHz)
                + threads.sorted { $0.cpu > $1.cpu }.prefix(5).map { String(format: "%@ %.1f", $0.name, $0.cpu) }.joined(separator: ", ")
        }
    }
    static func usage() -> rusage_info_v6 {
        var r = rusage_info_v6()
        withUnsafeMutablePointer(to: &r) { p in
            p.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { _ = proc_pid_rusage(getpid(), RUSAGE_INFO_V6, $0) }
        }
        return r
    }
    /// CPU seconds per live thread, by thread id.
    static func threads() -> [UInt64: (String, Double)] {
        var list: thread_act_array_t?; var n: mach_msg_type_number_t = 0
        guard task_threads(mach_task_self_, &list, &n) == KERN_SUCCESS, let list else { return [:] }
        defer { vm_deallocate(mach_task_self_, vm_address_t(UInt(bitPattern: list)), vm_size_t(Int(n) * MemoryLayout<thread_t>.stride)) }
        var out: [UInt64: (String, Double)] = [:]
        for i in 0..<Int(n) {
            var id = thread_identifier_info(); var c = mach_msg_type_number_t(MemoryLayout<thread_identifier_info>.size / 4)
            _ = withUnsafeMutablePointer(to: &id) { $0.withMemoryRebound(to: integer_t.self, capacity: Int(c)) { thread_info(list[i], thread_flavor_t(THREAD_IDENTIFIER_INFO), $0, &c) } }
            var b = thread_basic_info(); c = mach_msg_type_number_t(MemoryLayout<thread_basic_info>.size / 4)
            _ = withUnsafeMutablePointer(to: &b) { $0.withMemoryRebound(to: integer_t.self, capacity: Int(c)) { thread_info(list[i], thread_flavor_t(THREAD_BASIC_INFO), $0, &c) } }
            var name = [CChar](repeating: 0, count: 64)
            if let p = pthread_from_mach_thread_np(list[i]) { pthread_getname_np(p, &name, 64) }
            let s = i == 0 ? "main" : String(cString: name)
            let t = Double(b.user_time.seconds + b.system_time.seconds) + Double(b.user_time.microseconds + b.system_time.microseconds) / 1e6
            out[id.thread_id] = (s.isEmpty ? "(worker)" : s, t)
            mach_port_deallocate(mach_task_self_, list[i])
        }
        return out
    }
    static func measure(_ h: UIHost, seconds: Double = 4) -> Reading {
        var tb = mach_timebase_info_data_t(); mach_timebase_info(&tb)
        let ns = Double(tb.numer) / Double(tb.denom)
        let m = PerformModel.shared
        let sink = CountingSink(); m.addSink(sink)
        defer { m.removeSink(sink) }
        let stats = PerformWaveStats(); PerformWaveStats.active = stats
        defer { PerformWaveStats.active = nil }
        let a = usage(), ta = threads(), t0 = CACurrentMediaTime()
        let main = h.mainThreadCPU(over: seconds)
        let b = usage(), tb2 = threads(), dt = CACurrentMediaTime() - t0
        var r = Reading()
        r.main = main
        r.cpu = 100 * Double((b.ri_user_time + b.ri_system_time) - (a.ri_user_time + a.ri_system_time)) * ns / 1e9 / dt
        r.wakeups = Double(b.ri_pkg_idle_wkups + b.ri_interrupt_wkups - a.ri_pkg_idle_wkups - a.ri_interrupt_wkups) / dt
        r.milliwatts = Double(b.ri_energy_nj - a.ri_energy_nj) / 1e6 / dt
        r.waveFrames = Double(stats.read().frames.count) / dt
        r.driverHz = Double(sink.frames) / dt
        var by: [String: Double] = [:]
        for (id, x) in tb2 { by[x.0, default: 0] += 100 * (x.1 - (ta[id]?.1 ?? 0)) / dt }
        r.threads = by.map { ($0.key, $0.value) }
        return r
    }
}

extension UIQA {
@MainActor @Suite(.serialized) struct FootprintTests {
    @Test func footprintByState() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            UIQAEnv.setUp()
            let m = PerformModel.shared
            let app = AppModel(route: Route(.perform), snapshot: true)
            app.library.apply(try UIQALibrary.payload())
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
            defer { h.close() }
            h.pump(1)
            @MainActor func show(_ s: Screen) { app.router.go(s); h.pump(2.5) }
            var out: [String: Footprint.Reading] = [:]
            @MainActor func take(_ name: String) async {
                await Task.yield()
                let r = Footprint.measure(h)
                out[name] = r
                print("[footprint] \(name.padding(toLength: 26, withPad: " ", startingAt: 0)) \(r.line)")
            }
            m.deckCount = 4
            try await PerformLayoutTests.load(4)
            for d in 0..<4 where m.decks[d].playing { m.togglePlay(d) }
            for s in [Screen.library, .settings, .lighting] { show(s); await take("\(s.rawValue), idle") }
            show(.perform)
            await take("perform, 4 paused")
            LightEnergy.shared.set(.high)
            if !LightModel.shared.isOn { LightModel.shared.turnOn() }
            h.pump(2)
            await take("perform, paused + lights")
            if LightModel.shared.isOn { LightModel.shared.turnOff() }
            for d in 0..<4 { m.send(.seek(deck: d, seconds: 0)); m.send(.play(deck: d)) }
            h.pump(2)
            await take("perform, 4 playing")
            if let p = ProcessInfo.processInfo.environment["FOOTPRINT_SAMPLE"] {
                let s = Process(); s.executableURL = URL(fileURLWithPath: "/usr/bin/sample")
                s.arguments = ["\(getpid())", "4", "-f", p]
                try? s.run(); h.pump(5)
            }
            LightModel.shared.turnOn(); h.pump(2)
            await take("perform, 4 play + lights")
            LightModel.shared.turnOff()
            show(.library)
            await take("library, 4 playing")
            show(.perform)
            for d in 0..<4 { m.togglePlay(d); m.send(.seek(deck: d, seconds: 0)) }   // the next suite plays them again
            h.pump(0.3)
            // Budgets: 3-5x the measured values (busy machine).
            for (k, r) in out where k.contains("idle") || k.contains("paused") {
                #expect(r.main < 4, "\(k): main thread \(r.main) % of a core")
                #expect(r.driverHz < 35, "\(k): the frame loop runs at \(r.driverHz) Hz with nothing playing")
            }
            for (k, r) in out where k.contains("play") && k.hasPrefix("perform") {
                #expect(r.main < 12, "\(k): main thread \(r.main) % of a core")
            }
            if let r = out["library, 4 playing"] { #expect(r.waveFrames == 0 && r.main < 3, "Perform hidden behind the Library still draws: \(r.line)") }
        }
        }
    }

    // MARK: nothing runs when nothing shows

    /// The window can't be seen: no frames, no waveforms, but the decks' state still follows the engine (4 Hz).
    @Test func hiddenWindowDrawsNothingAndStaysCurrent() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            UIQAEnv.setUp()
            let m = PerformModel.shared
            m.deckCount = 4
            try await PerformLayoutTests.load(4)
            let app = AppModel(route: Route(.perform), snapshot: true)
            app.library.apply(try UIQALibrary.payload())
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
            defer { h.close() }
            h.pump(1)
            for d in 0..<4 { m.send(.seek(deck: d, seconds: 0)); m.send(.play(deck: d)) }
            h.pump(1)
            #expect(m.isDriving)
            m.setWindowHiddenForTesting(true)
            defer { m.setWindowHiddenForTesting(false) }
            h.pump(0.5)
            let r = Footprint.measure(h, seconds: 2)
            print("[footprint] window hidden, 4 playing   \(r.line)")
            #expect(r.driverHz == 0 && r.waveFrames == 0, "a hidden window still draws: \(r.line)")
            #expect(r.main < 4, "a hidden window costs \(r.main) % of a core on the main thread")
            #expect(m.isDriving, "still the driver: another screen must not take the frame loop over")
            m.engine?.trySend(.pause(deck: 0))   // as a controller would
            h.pump(1)
            #expect(!m.decks[0].playing, "deck state must follow the engine while the window is hidden")
            m.setWindowHiddenForTesting(false)
            h.pump(0.5)
            #expect(Footprint.measure(h, seconds: 1).driverHz > 50, "frames come back at once when the window shows")
            for d in 0..<4 { if m.decks[d].playing { m.togglePlay(d) }; m.send(.seek(deck: d, seconds: 0)) }
            h.pump(0.3)
        }
        }
    }

    @Test func lightsOverPausedDecksRunAtTheStripsRate() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            UIQAEnv.setUp()
            let m = PerformModel.shared
            try await PerformLayoutTests.load(2)
            let app = AppModel(route: Route(.perform), snapshot: true)
            app.library.apply(try UIQALibrary.payload())
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
            defer { h.close() }
            LightModel.shared.turnOn()
            defer { LightModel.shared.turnOff() }
            h.pump(4)
            #expect(m.frameRate == .ambient, "lights on, decks paused: \(String(describing: m.frameRate))")
            m.wake()
            #expect(m.frameRate == .full, "a touch brings the full rate back at once")
        }
        }
    }

    /// A controller's fader moves over paused decks: the full frame rate, not the idle 8 Hz.
    @Test func controllerMoveWakesTheIdleLoop() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            UIQAEnv.setUp()
            let m = PerformModel.shared
            try await PerformLayoutTests.load(2)
            let app = AppModel(route: Route(.perform), snapshot: true)
            app.library.apply(try UIQALibrary.payload())
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
            defer { h.close() }
            h.pump(4)
            #expect(m.frameRate == .idle)
            m.engine?.trySend(.volume(deck: 0, value: 0.31))
            h.pump(0.4)
            #expect(m.frameRate == .full, "a fader moved on the controller is drawn at \(String(describing: m.frameRate))")
            m.engine?.trySend(.volume(deck: 0, value: 1))
            h.pump(0.2)
        }
        }
    }

    @Test func recorderPollsOnceASecondWhenNothingRecords() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            try await PerformLayoutTests.load(1)
            let r = RecModel.shared
            r.wantFast(seconds: 60)
            #expect(r.pollInterval == 0.1)
            r.wantFast(seconds: 0)   // the list closed
            #expect(r.pollInterval == 1.0, "polls every \(r.pollInterval ?? 0) s with nothing recording")
        }
    }

    @Test func zoomingNeverWritesTheStandardDefaults() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let z = PerformWaveZoom.seconds
            defer { PerformWaveZoom.seconds = z }
            final class Count: @unchecked Sendable { var n = 0 }
            let c = Count()
            let o = NotificationCenter.default.addObserver(forName: UserDefaults.didChangeNotification, object: UserDefaults.standard, queue: nil) { _ in c.n += 1 }
            defer { NotificationCenter.default.removeObserver(o) }
            for _ in 0..<20 { PerformWaveZoom.zoom(by: 1.05) }
            #expect(c.n == 0, "zooming wrote UserDefaults.standard \(c.n) times (each re-evaluates every @AppStorage view)")
        }
    }

    @Test func meterAtRestCommitsNothing() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let m = PerformModel.shared
            try await PerformLayoutTests.load(1)
            let v = PerformLevelMeterView(frame: NSRect(x: 0, y: 0, width: 12, height: 120))
            v.model = m
            v.layoutSubtreeIfNeeded(); v.layout()
            for _ in 0..<200 { m.renderSinks(); v.render(m); try await Task.sleep(for: .milliseconds(8)) }
            let n = v.draws
            for _ in 0..<50 { m.renderSinks(); v.render(m) }
            #expect(v.draws == n, "a silent meter updated its layers \(v.draws - n) times in 50 frames")
        }
    }

    // MARK: waveform quality

    /// One waveform frame drawn offscreen: BGRA bytes.
    static func wave(_ kind: PerformWaveView.Kind, ph: Double, zoom: Double, w: Int, h: Int) throws -> [UInt8] {
        let r = try #require(PerformWaveRenderer.shared), m = PerformModel.shared
        let st = WaveRenderState()
        st.rectBuffers = [try #require(r.device.makeBuffer(length: MemoryLayout<PerformGPURect>.stride * PerformWaveView.maxRects, options: .storageModeShared))]
        let td = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: PerformWaveRenderer.pixelFormat, width: w, height: h, mipmapped: false)
        td.usage = [.renderTarget, .shaderRead]; td.storageMode = .shared
        let tex = try #require(r.device.makeTexture(descriptor: td)), cb = try #require(r.queue.makeCommandBuffer())
        var d = m.decks[0]
        d.hotcues[0] = 8.5; d.cuePoint = 7
        var inp = WaveInput(kind: kind, deck: 0, d: d, ph: ph, zoom: zoom, beatOffset: m.frame?.deck(0).beatOffset ?? 0, loop: nil,
                            gen: m.waveGen[0], wave: m.waveforms[0], hover: false, hoverX: nil, scale: 2)
        inp.offscreen = true
        PerformWaveView.encode(r, inp, st, cb: cb, target: tex, size: CGSize(width: w, height: h))
        cb.commit(); cb.waitUntilCompleted()
        var b = [UInt8](repeating: 0, count: w * h * 4)
        tex.getBytes(&b, bytesPerRow: w * 4, from: MTLRegionMake2D(0, 0, w, h), mipmapLevel: 0)
        return b
    }

    static func save(_ b: [UInt8], w: Int, h: Int, _ name: String) {
        guard let dir = ProcessInfo.processInfo.environment["FOOTPRINT_SHOTS"],
              let p = CGDataProvider(data: Data(b) as CFData),
              let img = CGImage(width: w, height: h, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: w * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                                bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue),
                                provider: p, decode: nil, shouldInterpolate: false, intent: .defaultIntent) else { return }
        try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        try? NSBitmapImageRep(cgImage: img).representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: "\(dir)/\(name).png"))
    }

    /// The picture must move by exactly the playhead's sub-pixel step each frame: the brightness centre of a beat line
    /// is followed over 40 steps of 0.23 px (whole-pixel edges hold it still for frames, then jump a pixel).
    @Test func waveformScrollsEvenlyBetweenPixels() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let m = PerformModel.shared
            try await PerformLayoutTests.load(1)
            for _ in 0..<100 where m.waveforms[0] == nil { m.renderSinks(); try await Task.sleep(for: .milliseconds(20)) }
            try #require(m.waveforms[0] != nil)
            let w = 1600, h = 240
            for z in [2.0, 8, 32] { Self.save(try Self.wave(.zoom, ph: 8.13, zoom: z, w: w, h: h), w: w, h: h, "zoom-\(Int(z))s") }
            Self.save(try Self.wave(.overview, ph: 30.2, zoom: 8, w: w, h: 80), w: w, h: 80, "overview")
            let secPerPx = 8.0 / Double(w), step = 0.23
            var centres: [Double] = []
            for k in 0..<40 {
                let b = try Self.wave(.zoom, ph: 8.13 + Double(k) * step * secPerPx, zoom: 8, w: w, h: h)
                // Top row: only beat lines and markers, no waveform. The first line right of x = 1000 at k = 0.
                let guess = k == 0 ? 1000.0..<1100.0 : (centres[k - 1] - step - 6)..<(centres[k - 1] - step + 6)
                let y = 3
                func lum(_ x: Int) -> Double { let i = (y * w + x) * 4; return max(0, Double(Int(b[i]) + Int(b[i + 1]) + Int(b[i + 2])) - Double(Int(b[y * w * 4 + 4 * 900]) + Int(b[y * w * 4 + 4 * 900 + 1]) + Int(b[y * w * 4 + 4 * 900 + 2]))) }
                var sum = 0.0, at = 0.0
                for x in Int(guess.lowerBound)..<Int(guess.upperBound) { let l = lum(x); sum += l; at += l * (Double(x) + 0.5) }
                try #require(sum > 0, "no beat line in the window at step \(k)")
                centres.append(at / sum)
            }
            let steps = zip(centres.dropFirst(), centres).map { $1 - $0 }
            let worst = steps.map { abs($0 - step) }.max() ?? 9
            print(String(format: "[footprint] beat line step per frame: want %.2f px, worst error %.3f px (min %.2f, max %.2f)", step, worst, steps.min()!, steps.max()!))
            #expect(worst < 0.06, "a beat line moved \(worst) px off its even step")
        }
    }
}
}
