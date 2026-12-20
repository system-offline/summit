import AppKit
import Foundation
import PerformEngine
import SummitUI

/// Live-safety measurements, from the app (Live mode popover) or a test launch (`SUMMIT_LIVE_TEST=1`):
/// - **UI hang**: freeze the main thread for 5 s and check audio and lights carried on (audio callbacks, dropouts,
///   engine clock advance, DMX frame count and the largest gap between frames, sampled from a background thread).
/// - **Device loss**: drop the output device (the engine's test hook) and time the recovery.
/// - **Dropouts under load**: count dropouts over a window while the map renders / analysis runs.
@MainActor
final class LiveSafety {
    static let shared = LiveSafety()

    struct HangReport: Codable, Equatable {
        var hangSeconds: Double
        var device: String?
        var audioCallbacks: Int64
        var audioDropouts: Int
        var audioStarved: Int
        var audioOverruns: Int
        /// Engine clock advance during the hang (should equal the hang).
        var engineAdvance: Double
        /// Longest time the engine clock didn't move, as seen from a background thread (ms).
        var maxEngineStallMs: Double
        var lightsMeasured: Bool
        var dmxFrames: Int64
        var expectedDmxFrames: Int
        var maxDmxGapMs: Double
        var mainThreadBlockedMs: Double
        var passed: Bool { audioDropouts == 0 && audioStarved == 0 && maxEngineStallMs < 100 && (!lightsMeasured || maxDmxGapMs < 100) }
    }

    struct RecoveryReport: Codable, Equatable {
        var kind: String
        var recoveryMs: Double?
        var deviceBefore: String?
        var deviceAfter: String?
        var decksKeptPosition: Bool
    }

    private(set) var lastHang: HangReport?
    private(set) var lastRecovery: RecoveryReport?
    private(set) var running = false

    /// Background sampler: engine clock and DMX frame counter every 2 ms (unaffected by the main thread).
    private final class Sampler: @unchecked Sendable {
        let engine: Engine
        let lights: Bool
        var stop = false
        var maxEngineStall = 0.0
        var maxDmxGap = 0.0
        var dmxFrames0: UInt64 = 0
        var dmxFrames1: UInt64 = 0
        let lock = NSLock()
        init(engine: Engine, lights: Bool) { self.engine = engine; self.lights = lights }
        func finish() { lock.lock(); stop = true; lock.unlock() }

        func run() {
            var lastT = engine.snapshot().time
            var lastTChange = CACurrentMediaTime()
            var lastF = lights ? engine.lighting.frame().frames : 0
            var lastFChange = CACurrentMediaTime()
            dmxFrames0 = lastF
            while true {
                lock.lock(); let s = stop; lock.unlock()
                if s { break }
                let now = CACurrentMediaTime()
                let t = engine.snapshot().time
                if t != lastT { maxEngineStall = max(maxEngineStall, now - lastTChange); lastT = t; lastTChange = now }
                if lights {
                    let f = engine.lighting.frame().frames
                    if f != lastF { maxDmxGap = max(maxDmxGap, now - lastFChange); lastF = f; lastFChange = now }
                    dmxFrames1 = f
                }
                usleep(2000)
            }
        }
    }

    /// Freeze the main thread for `seconds` (as a hung UI would) and measure what kept running.
    func runHang(seconds: Double = 5) async -> HangReport? {
        guard !running else { return nil }
        let perf = PerformModel.shared
        if perf.engine == nil { perf.startAudio() }
        guard let e = perf.engine else { return nil }
        running = true
        defer { running = false }
        // Lights: measure the real renderer. If lighting is off, run it for the test on Art-Net to localhost only.
        var tempLights = false
        if !e.lighting.isEnabled {
            if (try? e.lighting.enable(venue: nil)) != nil {
                try? e.lighting.setOutput(.artNet(target: "127.0.0.1"))
                tempLights = true
            }
        }
        let lights = e.lighting.isEnabled
        try? await Task.sleep(for: .milliseconds(400))
        let h0 = e.health()
        let t0 = e.snapshot().time
        let sampler = Sampler(engine: e, lights: lights)
        let th = Thread { sampler.run() }
        th.qualityOfService = .userInitiated
        th.start()
        try? await Task.sleep(for: .milliseconds(100))
        // The hang: the main thread does nothing else for `seconds`.
        let blocked = Self.blockMainThread(seconds)
        try? await Task.sleep(for: .milliseconds(100))
        sampler.finish()
        try? await Task.sleep(for: .milliseconds(20))
        let h1 = e.health()
        let t1 = e.snapshot().time
        let dev = (try? e.state())?.output.device
        let r = HangReport(
            hangSeconds: seconds, device: dev,
            audioCallbacks: (h1?.callbacks ?? 0) - (h0?.callbacks ?? 0),
            audioDropouts: (h1?.dropouts ?? 0) - (h0?.dropouts ?? 0),
            audioStarved: (h1?.starved ?? 0) - (h0?.starved ?? 0),
            audioOverruns: (h1?.overruns ?? 0) - (h0?.overruns ?? 0),
            engineAdvance: t1 - t0,
            maxEngineStallMs: sampler.maxEngineStall * 1000,
            lightsMeasured: lights,
            dmxFrames: Int64(sampler.dmxFrames1) - Int64(sampler.dmxFrames0),
            expectedDmxFrames: Int(((seconds + 0.2) * 44).rounded()),
            maxDmxGapMs: sampler.maxDmxGap * 1000,
            mainThreadBlockedMs: blocked)
        if tempLights { e.lighting.disable() }
        lastHang = r
        log("hang", r)
        return r
    }

    /// The simulated hang: the main thread does nothing else (no events, no drawing). Returns ms blocked.
    private static func blockMainThread(_ seconds: Double) -> Double {
        let m0 = CACurrentMediaTime()
        Thread.sleep(forTimeInterval: seconds)
        return (CACurrentMediaTime() - m0) * 1000
    }

    /// Drop the output device through the engine's test hook and time how long until audio runs again.
    func runDeviceLoss() async -> RecoveryReport? {
        guard !running, let e = PerformModel.shared.engine else { return nil }
        running = true
        defer { running = false }
        let before = (try? e.state())?.output.device
        let pos0 = e.snapshot().deck(0).position
        let rec0 = e.health()?.recoveries ?? 0
        e.healthTest(0)
        var ms: Double?
        for _ in 0..<500 {
            try? await Task.sleep(for: .milliseconds(10))
            if let h = e.health(), h.recoveries > rec0, !h.recovering { ms = h.lastRecoveryMs; break }
        }
        let after = (try? e.state())?.output.device
        let pos1 = e.snapshot().deck(0).position
        let r = RecoveryReport(kind: "stream error (device lost)", recoveryMs: ms, deviceBefore: before, deviceAfter: after,
                               decksKeptPosition: pos1 >= pos0)
        lastRecovery = r
        log("device-loss", r)
        return r
    }

    private func log<T: Encodable>(_ what: String, _ r: T) {
        let enc = JSONEncoder()
        enc.outputFormatting = [.sortedKeys]
        if let d = try? enc.encode(r) {
            FileHandle.standardError.write("live-safety \(what): \(String(decoding: d, as: UTF8.self))\n".data(using: .utf8)!)
        }
    }

    /// Crash-recovery rehearsal (SUMMIT_LIVE_TEST=demo): two demo tracks playing on Perform, lights on (output as
    /// saved: none or Art-Net to localhost), Live mode on, recording. Then it just runs until the test kills it (-9).
    static func runDemoSession(app: AppModel) {
        Task { @MainActor in
            app.router.go(.perform, "demo")
            for _ in 0..<400 {
                let p = PerformModel.shared
                if p.decks.count > 1, p.decks[0].playing, p.decks[1].loaded { break }
                try? await Task.sleep(for: .milliseconds(25))
            }
            LightModel.shared.turnOn()
            LiveMode.shared.set(true, announce: false)
            RecModel.shared.start()
            try? await Task.sleep(for: .seconds(3))
            let p = PerformModel.shared
            FileHandle.standardError.write("live-safety demo: running; decks \(p.trackIDs) at \(p.playhead.map { String(format: "%.2f", $0) }) playing \(p.decks.map(\.playing)); lights \(LightModel.shared.isOn); live \(LiveMode.shared.isOn); recording \(RecModel.shared.isRecording)\n".data(using: .utf8)!)
        }
    }

    // MARK: scripted measurement run (SUMMIT_LIVE_TEST=1)

    /// Test launch: cold-start → playing time, dropouts over a window (optionally under load), the 5 s UI hang, device
    /// loss recovery. Env: SUMMIT_LIVE_TEST_FILE (a track to play, opened read-only), SUMMIT_LIVE_TEST_WINDOW (s, 20),
    /// SUMMIT_LIVE_TEST_SCREEN (a screen to show during the window, e.g. map). Plays at master volume 0 (silent).
    static func runScripted(app: AppModel) {
        let env = ProcessInfo.processInfo.environment
        if env["SUMMIT_LIVE_TEST"] == "demo" { runDemoSession(app: app); return }
        guard env["SUMMIT_LIVE_TEST"] == "1" else { return }
        Task { @MainActor in
            let perf = PerformModel.shared
            perf.startAudio()
            guard let e = perf.engine else { FileHandle.standardError.write("live-safety: no engine\n".data(using: .utf8)!); ProcessExit.leave(2) }
            e.trySend(.masterVolume(0)); e.trySend(.headphoneVolume(0))
            if let path = env["SUMMIT_LIVE_TEST_FILE"] {
                _ = try? await e.load(deck: 0, path: path, bpm: nil)
                e.trySend(.masterVolume(0)); e.trySend(.headphoneVolume(0))
                e.trySend(.seek(deck: 0, seconds: 30))
                e.trySend(.play(deck: 0))
                let p0 = e.snapshot().deck(0).position
                while e.snapshot().deck(0).position <= p0 + 0.001 { try? await Task.sleep(for: .milliseconds(1)) }
                let ms = Date().timeIntervalSince(processStart()) * 1000
                FileHandle.standardError.write(String(format: "live-safety cold-start: process start → deck playing %.0f ms\n", ms).data(using: .utf8)!)
            }
            if let s = env["SUMMIT_LIVE_TEST_SCREEN"], let screen = Screen(rawValue: s) { app.router.go(screen) }
            let window = Double(env["SUMMIT_LIVE_TEST_WINDOW"] ?? "") ?? 20
            try? await Task.sleep(for: .seconds(2))
            e.healthReset()
            let h0 = e.health()
            try? await Task.sleep(for: .seconds(window))
            let h1 = e.health()
            FileHandle.standardError.write(String(format: "live-safety window: %.0f s on %@: callbacks %lld, dropouts %d, starved %d, overruns %d, xruns %d, worst load %.2f\n",
                                                  window, env["SUMMIT_LIVE_TEST_SCREEN"] ?? "perform",
                                                  (h1?.callbacks ?? 0) - (h0?.callbacks ?? 0), h1?.dropouts ?? -1, h1?.starved ?? -1,
                                                  h1?.overruns ?? -1, h1?.xruns ?? -1, h1?.worstLoad ?? -1).data(using: .utf8)!)
            if env["SUMMIT_LIVE_TEST_HANG"] != "0" { _ = await LiveSafety.shared.runHang(seconds: 5) }
            if env["SUMMIT_LIVE_TEST_DEVICE"] != "0" {
                for _ in 0..<3 { _ = await LiveSafety.shared.runDeviceLoss(); try? await Task.sleep(for: .seconds(1)) }
            }
            perf.stopAudio()
            try? await Task.sleep(for: .milliseconds(200))
            ProcessExit.leave(0)
        }
    }
}
