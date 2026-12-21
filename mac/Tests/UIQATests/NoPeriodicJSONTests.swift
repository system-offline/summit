import AppKit
import PerformEngine
import SwiftUI
import Testing
@testable import Summit

/// [zerocopy] No periodic engine path decodes JSON: the user's worst case (Lighting at High open, 4 decks playing, the
/// Perform FX strip polling) for 5 s after a 2 s settle must decode 0 engine JSON replies. Per-frame state and FX state
/// come from the shared frame region (fixed C structs); every remaining status poll goes through `JSONGate` (decoded
/// only when its bytes changed), so a steady mix decodes nothing. Prints main-thread CPU for the before/after table.
extension UIQA {
@MainActor @Suite(.serialized) struct NoPeriodicJSONTests {
    @Test func noJSONDecodesWhilePlayingWithFXAndLightingHigh() async throws {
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
        PerformFXModel.shared.appear()   // the FX strip's 10 Hz poll, as when it is on screen
        for d in 0..<4 where !m.decks[d].playing { m.send(.play(deck: d)) }
        if let e = m.engine {
            e.fx("fx_select", ["unit": 0, "kind": "echo"]); e.fx("fx_on", ["unit": 0, "on": true])
        }
        defer {
            PerformFXModel.shared.disappear()
            if let e = m.engine { e.fx("fx_on", ["unit": 0, "on": false]) }
            for d in 0..<PerformModel.maxDecks where m.decks[d].playing { m.togglePlay(d) }
            LightEnergy.shared.set(.off)
            light.turnOff()
            for d in 0..<4 where m.decks[d].loaded { m.eject(d) }
            m.deckCount = 2
            f.app.router.go(.perform)
            f.host.pump(0.5)
        }
        f.host.pump(2.0)   // settle: each poll decodes its first answer once
        let before = JSONGate.snapshotCounts()
        let cpu = f.host.mainThreadCPU(over: 5)
        let after = JSONGate.snapshotCounts()
        let n = after.total - before.total
        let keys = after.byKey.compactMap { k, v -> String? in
            let d = v - (before.byKey[k] ?? 0); return d > 0 ? "\(k) ×\(d)" : nil
        }.sorted()
        print("[zerocopy] Lighting High + FX strip + 4 decks playing, 5 s: \(n) JSON decodes \(keys), main thread \(cpu) % CPU")
        #expect(light.isOn, "lighting didn't start: \(light.lastError ?? "")")
        #expect(n == 0, "periodic JSON decodes in 5 s: \(keys)")
        }
    }
}
}
