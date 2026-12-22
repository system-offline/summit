import AppKit
import PerformEngine
import SwiftUI
import Testing
@testable import Summit

/// [perfwave] Knob values are observed apart from the rest of a deck (`PerformDecks.knobs(d)`), so a view that read
/// them through `decks[d]` would stop updating. Moving every knob through the engine (what a controller does: no UI
/// involved) must update every reader on screen: the EQ / filter knobs, the volume faders and readouts, the tempo
/// faders and the BPM, and on Lighting the deck tempo / volume sliders. Read through the accessibility tree (each
/// control's value comes from its own body), so it lives in the lint process (`UILint…`: accessibility on).
extension UIQA {
@MainActor @Suite(.serialized) struct UILintKnobReaderTests {
    static func all(_ o: NSObject, _ out: inout [(role: String, label: String, value: String)], depth: Int = 0) {
        guard depth < 60 else { return }
        let v = AX.kv(o, "accessibilityValue")
        let value = (v as? String) ?? (v as? NSNumber).map { String(format: "%.2f", $0.doubleValue) } ?? ""
        out.append((AX.role(o), AX.str(o, "accessibilityLabel"), value))
        for c in AX.children(o) { all(c, &out, depth: depth + 1) }
    }

    static func snapshot(_ h: UIHost) -> [(role: String, label: String, value: String)] {
        var out: [(role: String, label: String, value: String)] = []
        all(h.host, &out)
        return out
    }

    @Test func movingKnobsThroughTheEngineUpdatesEveryReader() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
        UIQAEnv.setUp()
        let m = PerformModel.shared
        m.deckCount = 4
        try await PerformLayoutTests.load(4)
        let app = AppModel(route: Route(.perform), snapshot: true)
        app.library.apply(try UIQALibrary.payload())
        let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
        defer { h.close() }
        AX.enable(h.host)
        h.pump(1.0)

        let vols = [0.11, 0.22, 0.33, 0.44]
        let his = [0.15, 0.25, 0.35, 0.45], mids = [0.62, 0.72, 0.82, 0.92], lows = [0.05, 0.18, 0.28, 0.38]
        let filters = [0.12, 0.31, 0.69, 0.88]
        let pitches = [0.3, 0.5, -0.4, -0.6]
        // What the on-screen readers bind to: each knob / fader / readout reads `decks.knobs(d).<value>` in its own
        // body; the BPM and tempo readouts are live labels (`peekBPM` / `peekRate`), tracked readers use `knobs(d).effectiveBPM`.
        final class Fired: @unchecked Sendable { var names = Set<String>() }
        let fired = Fired()
        // The decks must have a BPM to start from (an earlier suite may have left them empty or still loading).
        let ready = Date().addingTimeInterval(5)
        while (0..<4).contains(where: { m.decks[$0].effectiveBPM == nil }) && Date() < ready {
            for d in 0..<4 where !m.decks[d].loaded { try await m.loadFileForTesting(TestAudio.wav(), deck: d, id: "t\(d)") }
            m.wake(); h.pump(0.1)
        }
        try #require((0..<4).allSatisfy { m.decks[$0].effectiveBPM != nil },
                     "decks without a BPM before the test: \((0..<4).map { "\(m.decks[$0].loaded)/\(String(describing: m.decks[$0].effectiveBPM))" })")
        let bpm0 = (0..<4).map { m.decks[$0].effectiveBPM }
        for d in 0..<4 {
            let b = m.decks.knobs(d)
            let reads: [(String, () -> Double)] = [("vol", { b.volume }), ("hi", { b.eqHigh }), ("mid", { b.eqMid }),
                                                    ("low", { b.eqLow }), ("flt", { b.filter }), ("trim", { b.trim }), ("pitch", { b.pitch })]
            for (n, r) in reads {
                withObservationTracking { _ = r() } onChange: { fired.names.insert("\(n)\(d)") }
            }
            // [livelayer] the BPM / tempo readouts are live labels; SwiftUI readers of the heard BPM (Matches) track it apart
            withObservationTracking { _ = b.effectiveBPM } onChange: { fired.names.insert("deck\(d)") }
        }
        for d in 0..<4 {
            m.send(.volume(deck: d, value: vols[d]))
            m.send(.eq(deck: d, band: .high, value: his[d]))
            m.send(.eq(deck: d, band: .mid, value: mids[d]))
            m.send(.eq(deck: d, band: .low, value: lows[d]))
            m.send(.filter(deck: d, value: filters[d]))
            m.send(.trim(deck: d, db: Double(d) - 5))
            m.send(.pitch(deck: d, value: pitches[d]))
        }
        m.wake()
        h.pump(1.0)
        for d in 0..<4 {
            let b = m.decks.knobs(d), x = m.decks[d]
            for n in ["vol", "hi", "mid", "low", "flt", "trim", "pitch", "deck"] {
                #expect(fired.names.contains("\(n)\(d)"), "deck \(d): readers of \(n) were not told")
            }
            #expect(abs(b.volume - vols[d]) < 1e-6 && abs(x.volume - vols[d]) < 1e-6, "deck \(d) volume")
            #expect(abs(b.eqHigh - his[d]) < 1e-6 && abs(b.eqMid - mids[d]) < 1e-6 && abs(b.eqLow - lows[d]) < 1e-6, "deck \(d) EQ")
            #expect(abs(b.filter - filters[d]) < 1e-6 && abs(x.filter - filters[d]) < 1e-6, "deck \(d) filter")
            #expect(abs(b.trim - ((Double(d) - 5) / 24 + 0.5)) < 1e-5, "deck \(d) trim \(b.trim)")
            #expect(abs(b.pitch - pitches[d]) < 1e-5 && abs(x.pitch - pitches[d]) < 1e-5, "deck \(d) pitch \(b.pitch)")
            #expect(x.effectiveBPM != bpm0[d], "deck \(d) BPM didn't follow the pitch: \(String(describing: x.effectiveBPM))")
        }
        // Lighting's deck strips read the same boxes.
        app.router.go(.lighting)
        h.pump(0.6)
        var lightFired = false
        withObservationTracking { _ = m.decks.knobs(0).volume } onChange: { lightFired = true }
        m.send(.volume(deck: 0, value: 0.66)); m.wake(); h.pump(0.6)
        #expect(lightFired && abs(m.decks.knobs(0).volume - 0.66) < 1e-6, "Lighting: volume reader not told")
        // Shown on screen (AX): printed for the record; SwiftUI's custom elements read back empty in-process here.
        let ax = Self.snapshot(h)
        let sliders = ax.filter { $0.role == "AXSlider" }.map(\.value)
        print("[perfwave] AX sliders on Lighting: \(sliders)")
        #expect(sliders.contains("0.66"), "Lighting's deck A volume slider on screen: \(sliders)")
        #expect(sliders.contains("0.22"), "Lighting's deck B volume slider on screen: \(sliders)")
        for d in 0..<4 { m.send(.volume(deck: d, value: 0.8)); m.send(.pitch(deck: d, value: 0)); m.send(.trim(deck: d, db: 0)) }
        }
        }
    }
}
}
