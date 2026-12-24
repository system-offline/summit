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

    /// Anywhere on a set pad jumps, its top right corner under the pointer too.
    @Test func noCornerOfAPadDeletesTheCue() async throws {
        try await PerformDragTests.perform(2, playing: 2) { h, hand, m in
            let p = try #require(PerformDragTests.shown(h, PKPad.self).first { $0.d == 0 && $0.i == 0 }), e = try #require(m.engine)
            m.clearHotcue(0, 0); m.jump(0, to: 10); h.pump(0.2)
            hand.click(hand.middle(p)); h.pump(0.3)
            let at = try #require(m.decks[0].hotcues[0])
            let enter = try #require(NSEvent.enterExitEvent(with: .mouseEntered, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: h.window.windowNumber, context: nil, eventNumber: 0, trackingNumber: 0, userData: nil))
            for q in [CGPoint(x: p.bounds.maxX - 4, y: 4), CGPoint(x: p.bounds.maxX - 10, y: 10), CGPoint(x: 3, y: 3)] {
                m.jump(0, to: 40); h.pump(0.2)
                p.mouseEntered(with: enter)
                let w = p.convert(q, to: nil)
                hand.click(CGPoint(x: w.x, y: h.host.bounds.height - w.y)); h.pump(0.15)
                #expect(m.decks[0].hotcues[0] != nil, "a click at \(q) deleted the cue")
                #expect(abs(e.snapshot().deck(0).position - at) < 1, "a click at \(q) didn't jump")
                if m.decks[0].hotcues[0] == nil { m.jump(0, to: at); hand.click(hand.middle(p)); h.pump(0.2) }
            }
            // Clearing it on purpose: the menu, and Undo.
            let menu = try #require(p.menu(for: hand.event(.rightMouseDown, hand.middle(p)))), i = try #require(menu.items.first)
            #expect(i.title == PerfS.clearPad(1))
            _ = i.target?.perform(i.action); h.pump(0.2)
            #expect(m.decks[0].hotcues[0] == nil && m.toasts?.current?.actionTitle != nil, "no Undo")
        }
    }

    /// Six decks: the bottom bar names the ones that play.
    @Test func theBottomBarShowsThePlayingDecks() async throws {
        try await PerformDragTests.perform(6, playing: 0) { h, _, m in
            let bar = try #require(PerformSetTests.find(h.window.contentView, ShellPerformStripView.self).first)
            @MainActor func letters() -> [String] { Self.strings(bar).filter { $0.count == 1 } }
            #expect(letters() == ["A", "B"], "\(letters())")
            for d in [2, 4, 5] { m.togglePlay(d) }
            h.pump(0.5)
            #expect(letters() == ["C", "E", "F"], "\(letters())")
            for d in [0, 1, 3] { m.togglePlay(d) }
            h.pump(0.5)
            #expect(letters() == ["A", "B", "C", "D", "E", "F"], "\(letters())")
            for size in FXStripTests.sizes {
                h.resize(size); h.pump(0.3)
                let f = bar.subviews.filter { !$0.isHidden && $0.frame.width > 2 }.map(\.frame).sorted { $0.minX < $1.minX }
                for (a, b) in zip(f, f.dropFirst()) { #expect(a.maxX <= b.minX + 3, "\(size): \(a) over \(b)") }
                #expect(f.last!.maxX <= bar.bounds.width)
            }
            for d in 0..<6 where m.decks[d].playing { m.togglePlay(d) }
            h.pump(0.5)
            #expect(letters() == ["A", "B"], "\(letters())")
        }
    }

    /// The smallest full-screen size with six decks: tracks to see and to click, effects open or not.
    @Test func sixDecksLeaveRoomForTheList() async throws {
        try await PerformDragTests.perform(6, playing: 0) { h, _, _ in
            defer { PKPrefs.shared.sampler = false; PKPrefs.shared.fxOpen = true }
            for size in FXStripTests.sizes {
                h.resize(size)
                for (fx, smp, want) in [(false, false, 2.5), (true, false, 2), (true, true, 1)] {
                    PKPrefs.shared.fxOpen = fx; PKPrefs.shared.sampler = smp; h.pump(0.7)
                    let t = try #require(PerformLayoutTests.browserTable(h)), rows = (t.visibleRect.height - (t.headerView?.frame.height ?? 0)) / (t.rowHeight + t.intercellSpacing.height)
                    print("[hunt] 6 decks \(size) fx \(fx) sampler \(smp): \(String(format: "%.1f", rows)) rows")
                    #expect(rows >= want, "\(size) fx \(fx) sampler \(smp): \(rows) rows")
                }
            }
        }
    }

    /// Library and Playlists: after typing in a search, a click on a song (or Return, ↓ in the Library's own) gives the
    /// list the keys.
    @Test(arguments: ["library", "playlists"]) func aClickOnASongTakesTheKeys(_ screen: String) async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let b = BrowseModel.shared
            b.filter = ""; b.trackFilter = TrackFilter(); defer { b.filter = "" }
            let app = AppModel(route: screen == "library" ? Route(.library, "songs") : Route(.playlists, "1"), snapshot: true)
            var p = try ResponsivenessTests.payload(3_000)
            p.playlists = [Playlist(id: 1, name: "Playlist 1", ids: (0..<60).map { "t\($0)" })]
            app.library.apply(p)
            let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
            defer { h.close() }
            h.pump(1.5)
            let hand = PerformDragTests.Hand(h: h)
            let table = try #require(ResponsivenessTests.table(h)), field = try #require(
                PerformSetTests.find(h.window.contentView, NSTextField.self).first { $0.isEditable && !$0.isHiddenOrVeiled && $0.visibleRect.width > 20 && (screen == "library" ? $0 is LibFilterTextField : true) })
            @MainActor func type(_ s: String, _ k: UInt16) { NSApp.sendEvent(hand.key(s, k)); NSApp.sendEvent(hand.key(s, k, .keyUp)); h.pump(0.1) }
            @MainActor func click(row: Int) {
                let r = table.rect(ofRow: row), w = table.convert(CGPoint(x: r.minX + 260, y: r.midY), to: nil)
                PerformScriptedSetTests.tableClick(hand, CGPoint(x: w.x, y: h.host.bounds.height - w.y)); h.pump(0.2)
            }
            #expect(h.window.makeFirstResponder(field)); type("1", 18)
            h.pump(0.4)
            #expect(h.window.firstResponder is NSText)
            click(row: 1)
            #expect(h.window.firstResponder === table && table.selectedRow == 1, "\(String(describing: h.window.firstResponder.map { Swift.type(of: $0) })) row \(table.selectedRow)")
            guard screen == "library" else { return }
            for (c, k) in [("\r", 36), ("\u{F701}", 125)] as [(String, UInt16)] {
                table.deselectAll(nil)
                #expect(h.window.makeFirstResponder(field)); type("2", 19)
                type(c, k); h.pump(0.5)
                #expect(h.window.firstResponder === table && table.selectedRow == 0 && table.numberOfRows < 3_000, "key \(k): \(String(describing: h.window.firstResponder.map { Swift.type(of: $0) })) row \(table.selectedRow) of \(table.numberOfRows)")
            }
        }
    }
}
}
