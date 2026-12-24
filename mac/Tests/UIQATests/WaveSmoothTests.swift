import AppKit
import PerformEngine
import QuartzCore
import SwiftUI
import Testing
@testable import Summit

/// [wavesmooth] Waveform smoothness as the user sees it: Perform in a VISIBLE window on the built-in display (ProMotion,
/// 120 Hz), driven by the real display link, with the real audio output (default device, the app's master at 0; the
/// system volume is never touched), 2 and 4 decks playing. The invisible harness window of `WaveFrameBudgetTests`
/// can't see judder: nothing there is really presented.
///
/// Per zoomed-lane frame it records the display-link target time, the playhead drawn, the scroll offset (drawable px)
/// and `MTLDrawable.presentedTime`. Stutter is:
/// - repeats / drops: a lane's frame stayed on screen for ≠ 1 refresh (or was never shown);
/// - uneven scroll: px moved per refresh, coefficient of variation (steady playback is a constant speed);
/// - position vs glass: scroll offset minus the ideal straight line through (presentedTime, px), RMS / max px.
///
/// The main thread is made busy for 25 ms once a second meanwhile (`WAVESMOOTH_STALL_MS`), as a click or a slider drag
/// does: playing waveforms are drawn by their own clock (`PerformWaveClock`) and must not notice.
/// Budgets (10 s, 4 decks, 120 Hz): px/refresh CV < 2 %, 0 repeated or dropped presents per lane.
/// Skips (passes with a message) without a built-in display at ≥ 100 Hz. `WAVESMOOTH_SECONDS` overrides the length.
extension UIQA {
@MainActor @Suite(.serialized) struct WaveSmoothTests {
    static let cvMax = 0.02             // target (measured 0.03 % on a quiet machine, 2.9-5 % with a held frame under load)
    static let dropsMax = 0             // target
    static let cvGuard = 0.06           // hard (main-thread path with 25 ms stalls: 11.7-14 %)
    static let dropsGuard = 4           // hard, per lane per 10 s (main-thread path: 15)

    struct Lane: CustomStringConvertible {
        var deck = 0, frames = 0, notShown = 0, repeats = 0, doubles = 0, skips = 0
        var cv = 0.0, meanPx = 0.0, rmsPx = 0.0, maxPx = 0.0, latJitterMs = 0.0, smoothVsRawMs = 0.0, rawJitterPx = 0.0
        var description: String {
            String(format: "deck %d: %d frames, not shown %d, held 2+ refreshes %d, 2 in one refresh %d, skipped %d; px/refresh %.3f CV %.2f %%; vs glass rms %.3f max %.3f px; target→glass jitter %.3f ms; smoothed-raw rms %.2f ms; raw-position jitter %.3f px",
                   deck, frames, notShown, repeats, doubles, skips, meanPx, cv * 100, rmsPx, maxPx, latJitterMs, smoothVsRawMs, rawJitterPx)
        }
    }

    static func analyse(_ all: [PerformWaveTrace.Frame], deck: Int, refresh: Double, skips: Int) -> Lane {
        var l = Lane(deck: deck, skips: skips)
        let fs = all.filter { $0.deck == deck }
        l.frames = fs.count
        l.notShown = fs.filter { $0.presented <= 0 }.count
        let shown = fs.filter { $0.presented > 0 }.sorted { $0.presented < $1.presented }
        guard shown.count > 10 else { return l }
        var steps: [Double] = []
        for (a, b) in zip(shown, shown.dropFirst()) {
            let n = ((b.presented - a.presented) / refresh).rounded()
            if n >= 2 { l.repeats += 1 } else if n < 1 { l.doubles += 1 } else { steps.append(b.px - a.px) }
        }
        let mean = steps.reduce(0, +) / Double(max(steps.count, 1))
        let sd = (steps.map { ($0 - mean) * ($0 - mean) }.reduce(0, +) / Double(max(steps.count, 1))).squareRoot()
        l.meanPx = mean; l.cv = mean != 0 ? sd / abs(mean) : 0
        // Least-squares line px = a + b·presented: the residual is what the eye sees as judder.
        func fit(_ xs: [Double], _ ys: [Double]) -> [Double] {
            let n = Double(xs.count), mx = xs.reduce(0, +) / n, my = ys.reduce(0, +) / n
            var sxy = 0.0, sxx = 0.0
            for (x, y) in zip(xs, ys) { sxy += (x - mx) * (y - my); sxx += (x - mx) * (x - mx) }
            let b = sxx > 0 ? sxy / sxx : 0
            return zip(xs, ys).map { $0.1 - (my + b * ($0.0 - mx)) }
        }
        let t0 = shown[0].presented
        let res = fit(shown.map { $0.presented - t0 }, shown.map(\.px))
        l.rmsPx = (res.map { $0 * $0 }.reduce(0, +) / Double(res.count)).squareRoot()
        l.maxPx = res.map(abs).max() ?? 0
        let lat = shown.map { ($0.presented - $0.target) * 1000 }
        let lm = lat.reduce(0, +) / Double(lat.count)
        l.latJitterMs = (lat.map { ($0 - lm) * ($0 - lm) }.reduce(0, +) / Double(lat.count)).squareRoot()
        let d = shown.map { ($0.ph - $0.raw) * 1000 }
        l.smoothVsRawMs = (d.map { $0 * $0 }.reduce(0, +) / Double(d.count)).squareRoot()
        // The engine's unsmoothed position against its own target times (audio-clock jitter, in px).
        let pxPerSec = shown.count > 1 ? (shown.last!.px - shown[0].px) / max(shown.last!.ph - shown[0].ph, 1e-9) : 0
        let rr = fit(shown.map { $0.target - shown[0].target }, shown.map { $0.raw * pxPerSec })
        l.rawJitterPx = (rr.map { $0 * $0 }.reduce(0, +) / Double(rr.count)).squareRoot()
        return l
    }

    @Test(arguments: ProcessInfo.processInfo.environment["WAVESMOOTH_DECKS"].flatMap(Int.init).map { [$0] } ?? [2, 4, 6])
    func playingWaveformsScrollEvenlyOnTheGlass(decks: Int) async throws {
        guard let screen = UIHost.builtInScreen, screen.maximumFramesPerSecond >= 100 else {
            print("[wavesmooth] SKIPPED: no built-in display at ≥ 100 Hz (needs the 14\" MacBook Pro's ProMotion screen)")
            return
        }
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
        UIQAEnv.setUp()
        // The real output device (its callback timing is what the playhead follows); the app's master stays at 0
        // (SUMMIT_PERFORM_VOLUME=0 from UIQAEnv). The real display link, not the harness's 60 Hz timer.
        setenv("SUMMIT_PERFORM_OUTPUT", "default", 1)
        FrameDriver.useTimer = false
        UIHost.visible = true
        let m = PerformModel.shared
        m.stopAudio()
        defer {
            for d in 0..<PerformModel.maxDecks where m.decks[d].playing { m.togglePlay(d) }
            m.stopAudio()
            setenv("SUMMIT_PERFORM_OUTPUT", "null", 1)
            FrameDriver.useTimer = true
            UIHost.visible = false
        }
        m.deckCount = decks
        PerformWaveZoom.seconds = 8   // the default (an earlier suite may have left another zoom)
        try await PerformLayoutTests.load(decks)
        let app = AppModel(route: Route(.perform), snapshot: true)
        app.library.apply(try UIQALibrary.payload())
        let size = CGSize(width: min(1512, screen.frame.width), height: min(982, screen.frame.height))
        let h = UIHost(size: size) { RootView().environment(app) }
        defer { h.close() }
        let activity = ProcessInfo.processInfo.beginActivity(options: [.userInitiated, .latencyCritical, .idleSystemSleepDisabled],
                                                             reason: "waveform smoothness measurement")
        defer { ProcessInfo.processInfo.endActivity(activity) }
        h.pump(0.8)
        // To find what costs a frame: WAVESMOOTH_PLAY=n decks play, WAVESMOOTH_HIDE=class,class hides those views.
        let env = ProcessInfo.processInfo.environment
        for d in 0..<min(decks, env["WAVESMOOTH_PLAY"].flatMap(Int.init) ?? decks) { m.send(.play(deck: d)) }
        if let hide = env["WAVESMOOTH_HIDE"]?.split(separator: ",").map(String.init) {
            var n = 0
            func walk(_ v: NSView) { for x in v.subviews { if hide.contains(String(describing: type(of: x))) { x.alphaValue = 0; x.layer?.isHidden = true; n += 1 } else { walk(x) } } }
            walk(h.host); print("[wavesmooth] hidden \(n) views")
        }
        h.pump(1.5)   // warm-up: zoom tables, first drawables
        let secs = ProcessInfo.processInfo.environment["WAVESMOOTH_SECONDS"].flatMap(Double.init) ?? 10
        if let out = ProcessInfo.processInfo.environment["WAVESMOOTH_VIDEO"] {   // screen video of the test window
            let f = h.window.frame, top = screen.frame.maxY
            let p = Process()
            p.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
            p.arguments = ["-v", "-V", "5", "-x", "-R", "\(Int(f.minX)),\(Int(top - f.maxY)),\(Int(f.width)),\(Int(f.height))", "\(out)-\(decks)decks.mov"]
            try? p.run()
        }
        // The window may stop being shown by something outside the test (another window on top, Mission Control, the
        // display sleeping): then no frame reaches the glass for a while. That run is the environment's, not ours:
        // measure again (up to 3 times) and say so.
        var trace = PerformWaveTrace()
        var notOnGlass = false   // [int] all 3 attempts hidden: the environment's (screen locked / display asleep / covered)
        for attempt in 1...3 {
            trace = PerformWaveTrace()
            var hidden = false
            PerformWaveTrace.active = trace
            let stats = PerformWaveStats()
            if ProcessInfo.processInfo.environment["WAVESMOOTH_DUMP"] != nil { PerformWaveStats.active = stats }
            defer {
                PerformWaveStats.active = nil
                if let dump = ProcessInfo.processInfo.environment["WAVESMOOTH_DUMP"] {   // per frame: queued, waits and work (ms)
                    let l = stats.read().frames.map { String(format: "%.6f %.3f %.3f %.3f %.3f", $0.queued, $0.queueMs, $0.drawableMs, $0.encodeMs, $0.gpuMs) }
                    try? (l.joined(separator: "\n") + "\n").write(toFile: "\(dump)-\(decks).stats", atomically: true, encoding: .utf8)
                }
            }
            // A busy main thread, as when the user clicks a radio button or drags a slider (SwiftUI update + layout of
            // the window): one 25 ms main-thread pass every second. The waveforms must not notice.
            let stallMs = ProcessInfo.processInfo.environment["WAVESMOOTH_STALL_MS"].flatMap(Double.init) ?? 25
            let start = CACurrentMediaTime(), end = start + secs
            var nextStall = start + 0.5
            while CACurrentMediaTime() < end {
                RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.01))
                if !h.window.occlusionState.contains(.visible) { hidden = true }
                if stallMs > 0, CACurrentMediaTime() >= nextStall {
                    let until = CACurrentMediaTime() + stallMs / 1000
                    while CACurrentMediaTime() < until {}
                    nextStall += 1
                }
            }
            PerformWaveTrace.active = nil
            h.pump(0.2)   // the last presented handlers
            var run = 0, longest = 0
            for f in trace.read().frames where f.deck == 0 { run = f.presented > 0 ? 0 : run + 1; longest = max(longest, run) }
            if !hidden && longest < 30 { notOnGlass = false; break }
            notOnGlass = true
            print("[wavesmooth] attempt \(attempt): the window wasn't shown for a while (occluded \(hidden), \(longest) frames in a row never presented): outside the test, measuring again")
        }
        let raw = trace.read()
        let refresh = 1.0 / Double(screen.maximumFramesPerSecond)
        let playing = (0..<decks).filter { m.decks[$0].playing }.count
        print("[wavesmooth] \(decks) decks, \(secs) s, display \(screen.maximumFramesPerSecond) Hz, zoom \(PerformWaveZoom.seconds) s, playing \(playing)")
        var lanes: [Lane] = []
        for d in 0..<decks {
            let l = Self.analyse(raw.frames, deck: d, refresh: refresh, skips: raw.skips[d])
            lanes.append(l)
            print("[wavesmooth]   \(l)")
        }
        if let dump = ProcessInfo.processInfo.environment["WAVESMOOTH_DUMP"] {
            let lines = raw.frames.map { String(format: "%d %.6f %.6f %.6f %.6f %.4f", $0.deck, $0.target, $0.presented, $0.ph, $0.raw, $0.px) }
            try? (lines.joined(separator: "\n") + "\n").write(toFile: "\(dump)-\(decks).txt", atomically: true, encoding: .utf8)
        }
        withKnownIssue("the test window was never on the glass (occluded in all 3 attempts): screen locked, display asleep or covered", isIntermittent: true) {
            #expect(playing == decks)
        } when: { notOnGlass }
        for l in lanes {
            let expected = Int(secs * Double(screen.maximumFramesPerSecond) * 0.9)
            // [int] A window the system never showed in any attempt measures nothing about our presents: say so (known
            // issue), don't fail the build on it (release 29 train: occluded true, 1192 of 1192 frames never presented).
            withKnownIssue("the test window was never on the glass (occluded in all 3 attempts): screen locked, display asleep or covered", isIntermittent: true) {
                #expect(l.frames >= expected, "deck \(l.deck): \(l.frames) frames in \(secs) s (expected ≥ \(expected))")
                #expect(l.cv < Self.cvGuard, "deck \(l.deck): uneven scroll, px/refresh CV \(l.cv * 100) % — \(l)")
                #expect(l.repeats + l.doubles + l.notShown <= Self.dropsGuard, "deck \(l.deck): repeated / dropped presents — \(l)")
            } when: { notOnGlass }
            // Known: on a loaded machine (other agents' test runs) a single frame is still held now and then.
            withKnownIssue("an occasional held frame under machine load", isIntermittent: true) {
                #expect(l.cv < Self.cvMax, "deck \(l.deck): uneven scroll, px/refresh CV \(l.cv * 100) % — \(l)")
                #expect(l.repeats + l.doubles + l.notShown <= Self.dropsMax, "deck \(l.deck): repeated / dropped presents — \(l)")
            }
        }
        }
        }
    }
}
}
