import Foundation
import Testing
@testable import Summit

// [vocals] The lanes' vocal bands: nothing when toggled off, under-waveform rects when on, dashed when guessed.

@MainActor
@Suite(.serialized) struct VocalRegionTests {
    let bands = [
        VRBand(start: 1, end: 3, rgb: VRKinds.rgb("lead"), alpha: 1, guess: false),
        VRBand(start: 5, end: 6, rgb: VRKinds.rgb("rap"), alpha: 0.5, guess: true),
    ]

    @Test func offDrawsNothing() {
        // the lane gets nil bands when the toggle is off
        let store = VocalRegionStore.shared
        let was = store.enabled
        defer { store.setEnabled(was) }
        store.setEnabled(false)
        #expect(store.bands(uid: "anything") == nil)
        #expect(store.vocals(uid: "anything") == nil)
        #expect(VRLane.rects(nil, zoom: true, tStart: 0, secPerPx: 0.01, width: 1000, top: 0, height: 100, scale: 2).isEmpty)
        #expect(VRLane.rects([], zoom: false, tStart: 0, secPerPx: 0.01, width: 1000, top: 0, height: 100, scale: 2).isEmpty)
    }

    @Test func toggleIsRememberedAndBumpsTheSignature() {
        let store = VocalRegionStore.shared
        let was = store.enabled
        defer { store.setEnabled(was) }
        let g = store.gen
        store.setEnabled(!was)
        #expect(store.gen > g)
        #expect(UserDefaults.standard.object(forKey: VocalRegionStore.key) as? Bool == !was)
    }

    @Test func onDrawsBandsStripsAndEdges() {
        // 0..10 s across 1000 px: both bands visible
        let r = VRLane.rects(bands, zoom: true, tStart: 0, secPerPx: 0.01, width: 1000, top: 0, height: 100, scale: 1)
        #expect(r.count == 8)   // per band: fill, top strip, two edges
        // the stem band is solid, the guessed one dashed (kinds 4 / 5)
        #expect(r[0..<4].allSatisfy { $0.k.x == 0 })
        #expect(r[4].k.x == 0 && r[5].k.x == 4 && r[6].k.x == 5 && r[7].k.x == 5)
        // the fill spans 1–3 s = 100–300 px, translucent
        #expect(abs(r[0].r.x - 100) < 0.01 && abs(r[0].r.z - 300) < 0.01 && r[0].color.w < 0.2)
        // confidence → opacity
        #expect(r[4].color.w < r[0].color.w)
        // off screen → nothing; overview → no edges
        #expect(VRLane.rects(bands, zoom: true, tStart: 20, secPerPx: 0.01, width: 1000, top: 0, height: 100, scale: 1).isEmpty)
        #expect(VRLane.rects(bands, zoom: false, tStart: 0, secPerPx: 0.01, width: 1000, top: 0, height: 100, scale: 1).count == 4)
    }
}
