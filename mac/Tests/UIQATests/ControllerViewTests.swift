import AppKit
import PerformEngine
import QuartzCore
import SwiftUI
import SummitUI
import Testing
@testable import Summit

/// [ctlview] Perform's controller view: one table per unit, switched by real clicks while decks play. The same checks for
/// the DDJ-FLX10, the XDJ-AZ and the DDJ-FLX4. `CTLVIEW_SHOTS=<dir>`: pictures of every unit, deck count and size.
extension UIQA {
@MainActor @Suite(.serialized) struct ControllerViewTests {
    static func shown<T: NSView>(_ v: NSView, _ t: T.Type) -> [T] { PerformSetTests.find(v, t).filter { !$0.isHiddenOrVeiled && $0.bounds.width > 0 } }
    static func switchView(_ hand: FXStripTests.Hand, _ k: Int) throws {
        let s = try #require(PerformSetTests.find(hand.w.contentView!, PKViewSwitch.self).first)
        let seg = try #require(PerformSetTests.find(s, PKSegmented.self).first)
        let c = CGPoint(x: seg.segmentCenters[k], y: seg.bounds.midY)
        try hand.send(.leftMouseDown, seg, c); try hand.send(.leftMouseUp, seg, c); hand.h.pump(0.5)
    }
    static func reset() {
        for k in [CtlView.onKey, CtlView.unitKey, CtlView.hintKey] { FastPrefs.store.removeObject(forKey: k) }
        CtlView.shared.pretend = nil; CtlView.shared.reload()
    }

    @Test(arguments: ["DDJ-FLX10", "XDJ-AZ", "DDJ-FLX4"]) func showsOnlyWhatTheUnitHas(_ port: String) async throws {
        let l = try #require(CtlLayout.of(port: port))
        Self.reset(); defer { Self.reset() }
        try await FXStripTests.onStrip(l.decks.last!) { hand, strip, e, m in
            let h = hand.h, root = hand.w.contentView!, fx = PerformFXModel.shared
            #expect(CtlView.shared.now == nil, "FULL until they switch")
            // Plugged in: one quiet line offers the view; × closes it for good.
            CtlView.shared.pretend = port; h.pump(0.3)
            let notice = try #require(PerformSetTests.find(root, PKUnitNotice.self).first)
            #expect(notice.shown && !notice.isHiddenOrVeiled)
            // What sounds before, sounds after.
            m.setFilter(0, 0.3); fx.setOn(1, true); h.pump(0.3)
            @MainActor func sound() -> [String] {
                let s = e.fxState()
                return (0..<2).map { "\(m.decks[$0].playing) \(m.decks[$0].filter) \(m.decks[$0].volume) \(s.units[$0].on) \(s.units[$0].kind) \(s.units[$0].channel)" }
            }
            let before = sound(), rows0 = h.frame("perf.fx")!.height
            try Self.switchView(hand, 0)
            #expect(CtlView.shared.now == l)
            #expect(sound() == before, "the switch changed the sound")
            #expect(m.deckCount == l.decks.last!)
            // Nothing the unit lacks.
            #expect(Self.shown(root, FXPadView.self).isEmpty, "X-PAD")
            for t in [PerformFXS.low, PerformFXS.mid, PerformFXS.hi] { #expect(!Self.shown(strip, RailKey.self).contains { $0.face.title == t }) }
            if l.fxNames.isEmpty { #expect(Self.shown(strip, RailKey.self).isEmpty) }
            else { #expect(Self.shown(strip, RailKey.self).filter { $0.face.title == PerformFXS.on }.count == l.fxNames.count) }
            #expect((h.frame("perf.fx")?.height ?? 0) < rows0 - 20, "row 2 is free")
            // Hidden but heard: said, and off with one click.
            let hidden = CtlView.shared.stillOn.map(\.0)
            #expect(l.fxNames.count > 1 || hidden.contains { $0.hasPrefix(PerformFXS.unitName(1)) }, "\(hidden)")
            #expect(l == .flx4 || hidden.contains { $0.hasPrefix(PerfS.filter) }, "\(hidden)")
            if !hidden.isEmpty {
                #expect(notice.shown)
                try hand.click(try #require(Self.shown(notice, PKFlatButton.self).first), 0.4)
                #expect(h.soon { CtlView.shared.stillOn.isEmpty }, "\(CtlView.shared.stillOn.map(\.0))")
                #expect(m.decks[0].playing && m.decks[1].playing)
            }
            // Its effect list.
            for (u, _) in l.fxNames.enumerated() {
                for p in l.picks {
                    fx.pick(u, p); h.pump(0.12)
                    #expect(h.soon { let s = e.fxState().units[u]; return s.kind == p.kind && s.bands == p.bands }, "\(p)")
                }
                fx.pick(u, l.picks.first { $0.kind == "echo" && $0.bands == 7 }!)
            }
            // Unplugged and another plugged in, mid-set: the view follows, the music doesn't care.
            CtlView.shared.pretend = nil; h.pump(0.3)
            #expect(CtlView.shared.now == l, "unplugged: the last one stays")
            CtlView.shared.pretend = l == .flx4 ? "DDJ-FLX10" : "DDJ-FLX4"; h.pump(0.4)
            #expect(CtlView.shared.now?.id != l.id)
            #expect(m.decks[0].playing && m.decks[1].playing)
            try Self.switchView(hand, 1)
            #expect(CtlView.shared.now == nil && !Self.shown(root, FXPadView.self).isEmpty, "back to FULL")
            #expect(m.decks[0].playing && m.decks[1].playing)
            fx.setOn(1, false); m.setFilter(0, 0.5)
        }
    }

    /// A deck that plays beyond the unit's decks stays on screen and playing.
    /// [build] The unit's color knobs have two jobs: both are in its view, inside the one row it has.
    @Test(arguments: ["DDJ-FLX10", "DDJ-FLX4"]) func buildIsInReach(_ port: String) async throws {
        let l = try #require(CtlLayout.of(port: port))
        Self.reset(); defer { Self.reset(); PerformFXModel.shared.buildKnobs(false) }
        try await FXStripTests.onStrip(l.decks.last!) { hand, strip, e, m in
            let h = hand.h, fx = PerformFXModel.shared
            CtlView.shared.pretend = port; h.pump(0.3)
            fx.colourSelect("filter"); for d in 0..<PerformModel.maxDecks { fx.colour(d, 0.5) }
            try Self.switchView(hand, 0)
            for size in FXStripTests.sizes {
                h.resize(size); fx.buildKnobs(false); h.pump(0.5)
                try hand.click(FXStripTests.key(strip, PerformFXS.build), 0.4)
                #expect(h.soon { e.fxState().build.knobs })
                let v = strip.subviews.filter { !$0.isHidden && !($0 is RailHairline) && !($0 is RailLabel) }
                for a in v {
                    #expect(strip.bounds.insetBy(dx: -4, dy: -1).contains(a.frame), "\(size): \(type(of: a)) \(a.frame) outside \(strip.bounds)")
                    for b in v where a !== b { let x = a.frame.intersection(b.frame); #expect(x.isNull || x.width < 1 || x.height < 1, "\(size): \(a.frame) on \(b.frame)") }
                }
                let root = hand.w.contentView!
                let knob = try #require(PerformSetTests.find(root, PerformKnobView.self).first {
                    !$0.isHiddenOrVeiled && $0.toolTip == (l.colorKnobs ? PerformFXS.colourKnob("A") : PerformFXS.buildKnob("A")) }, "\(size): no knob")
                try hand.turn(knob, 60)
                #expect(h.soon { e.fxState().build.active[0] && e.fxState().build.value[0] > 0.7 && e.fxState().colour.value[0] == 0.5 }, "\(e.fxState().build)")
                if let dir = ProcessInfo.processInfo.environment["FXSTRIP_SHOTS"] { h.savePNG("\(dir)/view-\(l.id)-\(Int(size.width))x\(Int(size.height))-build.png") }
                try hand.click(FXStripTests.key(strip, PerformFXS.drop), 1)
                #expect(h.soon { !e.fxState().build.active[0] && knob.shownValue == 0.5 })
            }
        }
    }

    @Test func aPlayingDeckIsNeverPutAway() async throws {
        Self.reset(); defer { Self.reset() }
        try await FXStripTests.onStrip(4) { hand, _, _, m in
            if !m.decks[2].playing { m.togglePlay(2) }
            hand.h.pump(0.3)
            CtlView.shared.pretend = "DDJ-FLX4"
            try Self.switchView(hand, 0)
            #expect(m.decks[2].playing && m.deckCount == 4)
            #expect(m.userError == nil)
            m.togglePlay(2)
        }
    }

    /// What a switch costs on the main thread while two decks play.
    @Test func theSwitchIsQuick() async throws {
        Self.reset(); defer { Self.reset() }
        try await FXStripTests.onStrip(2) { hand, _, _, _ in
            let was = RowStage.live
            RowStage.live = true; defer { RowStage.live = was }
            var worst: [Double] = [], idle: [Double] = []
            for _ in 0..<12 {
                var most = 0.0
                for _ in 0..<14 { let a = CACurrentMediaTime(); hand.h.pump(0.001); most = max(most, CACurrentMediaTime() - a) }
                idle.append(most * 1000)
            }
            idle.sort()
            print("[ctlview] no switch, longest turn ms: median \(idle[6]) worst \(idle[11])")
            for k in 0..<12 {
                let t = CACurrentMediaTime()
                CtlView.shared.set(k % 2 == 0)
                hand.h.window.contentView?.layoutSubtreeIfNeeded()
                var most = CACurrentMediaTime() - t
                for _ in 0..<14 { let a = CACurrentMediaTime(); hand.h.pump(0.001); most = max(most, CACurrentMediaTime() - a) }
                worst.append(most * 1000)
            }
            worst.sort()
            print("[ctlview] switch, longest turn ms: median \(worst[6]) worst \(worst[11])")
        }
    }

    @Test func shots() async throws {
        guard let dir = ProcessInfo.processInfo.environment["CTLVIEW_SHOTS"] else { return }
        try FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        defer { Self.reset() }
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            UIQAEnv.setUp()
            SummitFonts.register()
            let m = PerformModel.shared
            defer { m.deckCount = 2 }
            for size in [CGSize(width: 1512, height: 982), CGSize(width: 1440, height: 869)] {
                for (id, port) in [("full", nil), ("flx10", "DDJ-FLX10"), ("xdjaz", "XDJ-AZ"), ("flx4", "DDJ-FLX4")] as [(String, String?)] {
                    for decks in id == "flx4" ? [2] : [2, 4] {
                        Self.reset()
                        try await PerformLayoutTests.load(decks)
                        m.deckCount = decks
                        let app = AppModel(route: Route(.perform), snapshot: true)
                        app.library.apply(try UIQALibrary.payload(count: 200))
                        let h = UIHost(size: size) { RootView().environment(app) }
                        h.pump(1)
                        if let port {
                            CtlView.shared.pretend = port
                            CtlUnits.shared.change(port) { $0.jogAsked = true }
                            CtlView.shared.set(true)
                        }
                        h.pump(0.8)
                        h.savePNG("\(dir)/\(id)-\(decks)decks-\(Int(size.width))x\(Int(size.height)).png")
                        h.close()
                    }
                }
            }
        }
        }
    }
}
}
