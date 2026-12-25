import Foundation
import Testing
@testable import Summit

// [fourdeck] The engine has 4 decks; the 4-deck layout loads C and D. Every per-deck array must be 4 long, or
// loading a third track crashes (the P0 of 2026-12-18: stems arrays were sized for 2).

@MainActor
@Suite struct PerformDeckArraysTests {
    @Test func maxDecksIsSix() {
        #expect(PerformModel.maxDecks == 6)
        #expect(PerformStemsModel.decks == PerformModel.maxDecks)
    }

    @Test func modelArraysHoldFourDecks() {
        let m = PerformModel()
        let n = PerformModel.maxDecks
        #expect(m.decks.count == n)
        #expect(m.trackIDs.count == n)
        #expect(m.loadingIDs.count == n)
        #expect(m.deckErrors.count == n)
        #expect(m.shake.count == n)
        #expect(m.playhead.count == n)
        #expect(m.waveforms.count == n)
        #expect(m.waveGen.count == n)
        #expect(m.jumpBeats.count == n)
    }

    /// Any array stored on the model (private ones too) that is per-deck-sized must not be 2 long: a sweep over
    /// every stored property, so a new `[x, x]` per-deck array fails here before it crashes on deck C.
    @Test func noTwoDeckArraysOnTheModel() {
        let m = PerformModel()
        let labels = Mirror(reflecting: m).children.compactMap(\.label)
        #expect(labels.contains { $0.hasSuffix("decks") } && labels.contains { $0.hasSuffix("smoothers") }, "the sweep sees stored properties")
        for child in Mirror(reflecting: m).children {
            let v = Mirror(reflecting: child.value)
            guard v.displayStyle == .collection else { continue }
            #expect(v.children.count != 2, "\(child.label ?? "?") has 2 elements: size it with PerformModel.maxDecks")
        }
    }

    @Test func stemsArraysHoldFourDecks() {
        let s = PerformStemsModel.shared
        #expect(s.deck.count == PerformModel.maxDecks)
        #expect(s.track.count == PerformModel.maxDecks)
    }

    @Test func beatJumpSizeCycles() {
        let m = PerformModel()
        #expect(m.jumpBeats[3] == 4)
        m.cycleJump(3)
        #expect(m.jumpBeats[3] == 8)
        for _ in 0..<4 { m.cycleJump(3) } // 16 → 32 → 64 → 1/16
        #expect(m.jumpBeats[3] == 0.0625)
        for _ in 0..<6 { m.cycleJump(3) } // 1/8 → 1/4 → 1/2 → 1 → 2 → 4
        #expect(m.jumpBeats[3] == 4)
        #expect(m.jumpBeats[0] == 4)
    }
}
