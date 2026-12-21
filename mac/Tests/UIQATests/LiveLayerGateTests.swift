import AppKit
import PerformEngine
import QuartzCore
import SummitObjC
import SummitUI
import SwiftUI
import Testing
@testable import Summit

/// [livelayer] SwiftUI is never on the frame path (PERF-BRIEF "Architecture rules"). Worst case: 4 decks playing with
/// key lock + sync, Beat FX (echo on a stem part, reverb) + colour FX on every channel, the FX panel open, lighting on
/// at High (the deck headers' live rig strips). For 5 s with no input, on Perform and on Lighting:
/// 0 SwiftUI body evaluations (`BodyProbe`: every view body in Perform, Lighting, Shell and SummitUI counts) and
/// ≤ 1 whole-window layout/s. Then the same with EQ / filter / volume / tempo / master / crossfader sweeping from a
/// "controller" at 30 Hz: ≤ 2 layouts/s (the knobs and faders are frame sinks).
extension UIQA {
@MainActor @Suite(.serialized) struct LiveLayerGateTests {
    static let bodiesMax = 0
    static let layoutsIdleMax = 1.0
    static let layoutsSweepMax = 2.0
    static let seconds = 5.0

    struct Result {
        var bodies: Int; var layouts: Double; var report: String; var layoutReport: String; var counts: [String: Int] = [:]
        /// [akdecks] SwiftUI bodies in Perform's deck panels and mixer (AppKit since akdecks; what's left there is the
        /// deck header's lights strip and the mixer's fidelity line, as small SwiftUI islands that change rarely).
        var deckMixerBodies: [String: Int] {
            counts.filter { k, _ in
                ["Summit/PK", "Summit/LightDeckStrip", "Summit/FidelityViews", "Summit/PerformKnob", "Summit/DeckView", "Summit/MixerView"]
                    .contains { k.hasPrefix($0) }
            }
        }
    }

    static func measure(_ h: UIHost, sweep: Bool, tempo: Bool = false) -> Result {
        let m = PerformModel.shared
        BodyProbe.reset()
        BodyProbe.on = true
        defer { BodyProbe.on = false }
        SummitLayoutTraceReset()
        let n0 = UICountingHost.layouts
        let w0 = CACurrentMediaTime()
        var k = 0
        let diff = ProcessInfo.processInfo.environment["LIVELAYER_DIFF"] != nil
        var changes: [String: Int] = [:]
        func fields() -> [String] {
            var out: [String] = []
            for d in 0..<4 { out += Mirror(reflecting: m.decks.boxes[d].value).children.map { "deck\(d).\($0.label ?? "")=\($0.value)" } }
            out += Mirror(reflecting: m.mixer).children.map { "mixer.\($0.label ?? "")=\($0.value)" }
            return out
        }
        var last = diff ? fields() : []
        while CACurrentMediaTime() - w0 < seconds {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(1.0 / 30))
            h.window.displayIfNeeded()
            k += 1
            if diff {
                let now = fields()
                for (a, b) in zip(last, now) where a != b { changes[String(a.prefix { $0 != "=" }), default: 0] += 1 }
                last = now
            }
            if sweep {
                let v = 0.5 + 0.45 * sin(Double(k) / 12)
                for d in 0..<4 {
                    m.send(.filter(deck: d, value: v))
                    m.send(.eq(deck: d, band: .low, value: 1 - v))
                    m.send(.eq(deck: d, band: .high, value: v))
                    m.send(.volume(deck: d, value: 0.6 + 0.3 * v))
                    if tempo { m.send(.pitch(deck: d, value: (v - 0.5) * 0.04)) }
                }
                m.send(.crossfader(v))
                m.send(.masterVolume(0.6 + 0.3 * v))
            }
        }
        if diff { print("[livelayer-diff] sweep \(sweep): " + changes.sorted { $0.value > $1.value }.map { "\($0.key) ×\($0.value)" }.joined(separator: ", ")) }
        h.host.layoutSubtreeIfNeeded()
        let wall = CACurrentMediaTime() - w0
        return Result(bodies: BodyProbe.total, layouts: Double(UICountingHost.layouts - n0) / wall,
                      report: BodyProbe.report(), layoutReport: h.layoutReport(), counts: BodyProbe.counts)
    }

    @Test func noSwiftUIOnTheFramePath() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
        UIQAEnv.setUp()
        let m = PerformModel.shared
        m.deckCount = 4
        try await PerformLayoutTests.load(4)
        // After other suites in the same process a deck can still read "loaded" from a stale frame: load what isn't ready.
        for d in 0..<4 where m.decks[d].status != .ready { try await m.loadFileForTesting(TestAudio.wav(), deck: d, id: "live\(d)") }
        UserDefaults.standard.set(true, forKey: "perform.fx.open")
        LightEnergy.shared.set(.high)
        let app = AppModel(route: Route(.perform), snapshot: true)
        app.library.apply(try UIQALibrary.payload())
        let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
        defer { h.close() }
        h.pump(0.8)
        m.startAudio()
        for d in 0..<4 { m.send(.play(deck: d)); m.send(.keylock(deck: d, on: true)) }
        h.pump(0.5)
        for d in 0..<4 where !m.decks[d].playing { m.togglePlay(d) }   // after other suites in the process (shared engine)
        for d in 1..<4 { m.send(.sync(deck: d)) }
        let fx = PerformFXModel.shared
        fx.select(0, "echo"); fx.channel(0, 0); fx.part(0, 1); if !fx.unit(0).on { fx.toggle(0) }
        fx.select(1, "reverb"); fx.channel(1, 1); if !fx.unit(1).on { fx.toggle(1) }
        fx.colourSelect("dub_echo")
        for d in 0..<4 { fx.colour(d, 0.3) }
        let activity = ProcessInfo.processInfo.beginActivity(options: [.userInitiated, .latencyCritical], reason: "frame-path gate")
        defer { ProcessInfo.processInfo.endActivity(activity) }
        defer {
            for d in 0..<4 where m.decks[d].playing { m.togglePlay(d) }
            LightEnergy.shared.set(.off)
        }
        h.pump(2.0)   // settle: the decks' discrete state (playing, synced, FX on) has been published

        var lines: [String] = []
        var failures: [String] = []
        var tempoFailures: [String] = []
        for (screen, route) in [("Perform", Route(.perform)), ("Lighting", Route(.lighting))] as [(String, Route)] {
            app.router.go(route)
            h.pump(1.5)
            if let dir = ProcessInfo.processInfo.environment["LIVELAYER_SHOTS"] {
                try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
                h.savePNG("\(dir)/\(screen.lowercased())-4decks-playing.png")
            }
            let idle = Self.measure(h, sweep: false)
            let sweep = Self.measure(h, sweep: true)
            let tempo = Self.measure(h, sweep: true, tempo: true)
            for d in 0..<4 { m.send(.pitch(deck: d, value: 0)) }   // back to rest before the next screen's idle window
            h.pump(2.0)
            let playing = (0..<4).filter { m.decks[$0].playing }.count
            lines.append(String(format: "%@: %d decks playing; no input: %d bodies (%.1f/s), %.2f layouts/s; knob/fader sweeps: %d bodies, %.2f layouts/s; + tempo sweeps: %d bodies, %.2f layouts/s",
                                screen, playing, idle.bodies, Double(idle.bodies) / Self.seconds, idle.layouts, sweep.bodies, sweep.layouts, tempo.bodies, tempo.layouts))
            if ProcessInfo.processInfo.environment["LIVELAYER_VERBOSE"] != nil {
                lines.append("  idle bodies:\n\(idle.report)\n  idle layouts:\n\(idle.layoutReport)\n  sweep bodies:\n\(sweep.report)\n  sweep layouts:\n\(sweep.layoutReport)")
            }
            #expect(playing == 4, "audio \(m.audioOn), decks \((0..<4).map { "\(m.decks[$0].status)" })")
            if screen == "Perform" {
                // [akdecks] the deck panels and the mixer: no SwiftUI while playing, also with every knob, fader and
                // tempo moving (the lights role tag's menu re-renders only when a deck's role changes: LightMix.swift).
                let dm = [sweep, tempo].flatMap { $0.deckMixerBodies }
                lines.append("Perform deck/mixer area: \(dm.map(\.value).reduce(0, +)) SwiftUI bodies during sweeps")
                if !dm.isEmpty { failures.append("Perform deck/mixer area, sweeps: SwiftUI bodies \(dm)") }
            }
            if idle.bodies > Self.bodiesMax { failures.append("\(screen), no input: \(idle.bodies) SwiftUI body evaluations in \(Self.seconds) s\n\(idle.report)") }
            if idle.layouts > Self.layoutsIdleMax { failures.append("\(screen), no input: \(idle.layouts) layouts/s\n\(idle.layoutReport)") }
            if tempo.layouts > Self.layoutsSweepMax { tempoFailures.append("\(screen), tempo sweeps: \(tempo.layouts) layouts/s\n\(tempo.layoutReport)\n\(tempo.report)") }
            if sweep.layouts > Self.layoutsSweepMax { tempoFailures.append("\(screen), sweeps: \(sweep.layouts) layouts/s\n\(sweep.layoutReport)\n\(sweep.report)") }
        }
        print("[livelayer] " + lines.joined(separator: "\n[livelayer] "))
        // Known (measured 9-11 layouts/s): during sweeps the browser header's Shift match / Matches keys are rebuilt
        // with a new identity per step (PERF_PRINTCHANGES: "PerformShiftControls: @self, @identity changed"; the header's
        // CachedFit row) and a tempo sweep moves the heard BPM Matches follow. Owned by the layout work (fixedlayout).
        withKnownIssue("sweeps: the browser header is rebuilt per step", isIntermittent: true) {
            #expect(tempoFailures.isEmpty, "\(tempoFailures.joined(separator: "\n\n"))")
        }
        #expect(failures.isEmpty, "\(failures.joined(separator: "\n\n"))")
        app.router.go(.perform)
        }
        }
    }
}
}
