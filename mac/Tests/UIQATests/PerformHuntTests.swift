import AppKit
import PerformEngine
import SummitKit
import SummitUI
import SwiftUI
import Testing
@testable import Summit

/// What a set runs into beside the main controls: effects on a deck no longer shown, a sampler sounding behind a closed
/// strip, hot cues hit in a hurry, the bottom bar with six decks, right-click menus, typing beside playing decks.
extension UIQA {
@MainActor @Suite(.serialized) struct PerformHuntTests {
    static func strings(_ v: NSView) -> [String] {
        PerformSetTests.find(v, NSTextField.self).filter { !$0.isHiddenOrHasHiddenAncestor && $0.bounds.width > 4 && $0.superview!.bounds.width > 20 }.map(\.stringValue)
    }

    /// An effect on deck D, then two decks: D still says it is there, nothing heard changes, one click brings it to A.
    @Test func anEffectOnAHiddenDeckIsShown() async throws {
        try await FXStripTests.onStrip(4) { hand, strip, e, m in
            let h = hand.h, fx = PerformFXModel.shared
            @MainActor func lit() -> [String] {
                PerformDragTests.shown(h, RailKey.self).filter { $0.isDescendant(of: strip) && $0.face.lit && ["A", "B", "C", "D", "E", "F"].contains($0.face.title) }.compactMap(\.face.title)
            }
            fx.channel(0, 3); fx.channel(1, FXChannel.master); fx.setOn(0, true); h.pump(0.3)
            #expect(lit() == ["D"])
            @MainActor func end() throws -> CGFloat { let k = try FXStripTests.key(strip, "M"); return k.convert(k.bounds, to: nil).maxX }
            fx.channel(0, 0); m.setDeckCount(2); h.pump(0.6)
            let shape = strip.mode, all = try end()
            fx.channel(0, 3); h.pump(0.3)
            let now = try end()
            #expect(strip.mode == shape && now == all, "the strip moved: \(shape) \(strip.mode), \(all) \(now)")
            #expect(m.deckCount == 2 && lit() == ["D"], "lit: \(lit())")
            #expect(e.fxState().units[0].channel == 3 && e.fxState().units[0].on, "the sound changed")
            #expect(PerformSweepTests.problems(h).isEmpty, "\(PerformSweepTests.problems(h).prefix(4))")
            try hand.click(try FXStripTests.key(strip, "A"), 0.3)
            #expect(h.soon { e.fxState().units[0].channel == 0 } && lit() == ["A"], "\(lit())")
            #expect(!PerformDragTests.shown(h, RailKey.self).contains { $0.isDescendant(of: strip) && $0.face.title == "D" }, "D stays")
            fx.setOn(0, false); fx.channel(1, 1); h.pump(0.1)
        }
    }

    /// The strip closed over a running loop: the header says so and stops it.
    @Test func aClosedSamplerStillStops() async throws {
        try await SamplerTests.onSampler { hand, view, e, m in
            let h = hand.h, s = SamplerModel.shared
            let key = try #require(PerformSetTests.find(h.window.contentView, PKFlatButton.self).first { $0.title == SamplerS.title })
            try hand.click(key, 0.5)
            #expect(SamplerTests.drop(SamplerTests.Drag(files: [try SamplerTests.sounds()[3]]), view.pads[0]))
            #expect(h.soon { s.sounds[0].status == .ready })
            try SamplerTests.pick(view.pads[0], SamplerS.modeItem(.loop)); h.pump(0.1)
            @MainActor func stop() -> PKFlatButton? {
                PerformDragTests.shown(h, PKFlatButton.self).first { $0.help == SamplerS.stopHelp && !$0.isDescendant(of: view) }
            }
            try hand.click(view.pads[0], 0.4)
            #expect(h.soon { e.samplerNow().playing & 1 != 0 })
            #expect(stop() == nil, "the strip has its own")
            try hand.click(key, 0.5)
            #expect(view.isHidden && e.samplerNow().playing & 1 != 0, "closing the strip changed the sound")
            let b = try #require(stop(), "no sign of the sound")
            #expect(PerformSweepTests.problems(h).isEmpty, "\(PerformSweepTests.problems(h).prefix(4))")
            try hand.click(b, 0.3)
            #expect(h.soon { e.samplerNow().playing == 0 })
            #expect(h.soon { stop() == nil }, "still there with nothing sounding")
        }
    }
}
}
