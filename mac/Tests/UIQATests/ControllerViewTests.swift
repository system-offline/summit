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
        CtlView.shared.pretend = nil; CtlView.shared.pretendMixer = false; CtlView.shared.reload(); CtlPads.shared.reset(); PKPrefs.shared.sampler = false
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

    /// Real controller bytes, through rekordbox's own map of the unit (none installed: nothing to test).
    static func map(_ e: Engine, _ unit: String) throws -> Bool {
        let files = (try? ControllerAPI.call(nil, "rekordbox.list", as: [RekordboxCSVFile].self)) ?? []
        guard let f = files.first(where: { $0.name.uppercased().hasSuffix(unit) }) else { return false }
        let r = try ControllerAPI.call(nil, "rekordbox.import", ["path": f.path], as: RekordboxImport.self)
        _ = try ControllerAPI.call(e, "map.set", key: "map", value: r.map, as: Bool.self)
        return true
    }

    /// The pads on screen are the unit's: its mode buttons and the menu change them, a click plays what a pad says.
    @Test(arguments: ["DDJ-FLX10", "DDJ-FLX4", "XDJ-AZ"]) func padsFollowTheUnit(_ port: String) async throws {
        let l = try #require(CtlLayout.of(port: port))
        Self.reset(); defer { Self.reset() }
        try await FXStripTests.onStrip(2) { hand, _, e, m in
            let h = hand.h, root = hand.w.contentView!
            #expect(Self.shown(root, PKPadModeKey.self).isEmpty && Self.shown(root, PKPad.self).count == 16, "FULL: hot cues")
            CtlView.shared.pretend = port
            try Self.switchView(hand, 0)
            let key = try #require(Self.shown(root, PKPadModeKey.self).first { $0.d == 0 })
            #expect(key.menuNow().items.count == l.padModes.count)
            @MainActor func row() -> PKModePads? { Self.shown(root, PKModePads.self).first { $0.d == 0 } }
            // The unit's own button.
            defer { e.midiExternal(false); h.pump(0.6) }
            if l == .xdjaz { CtlPads.shared.follow(az: ["beat_loop", "hot_cue", "hot_cue", "hot_cue"]) }
            else if try Self.map(e, port) { e.midiIn([0x90, 0x6D, 0x7F]); e.midiIn([0x90, 0x6D, 0]) }
            else { CtlPads.shared.set(0, .beatLoop) }
            #expect(h.soon { CtlPads.shared.mode[0] == .beatLoop && row() != nil })
            #expect(CtlPads.shared.mode[1] == .hotCue && Self.shown(root, PKModePads.self).count == 1, "deck B keeps its own")
            var r = try #require(row())
            #expect(r.pads.map(\.text) == ["¼", "½", "1", "2", "4", "8", "16", "32"])
            try hand.click(r.pads[4])
            #expect(h.soon { m.decks[0].loopBeats == 4 && r.pads[4].lit }, "the pad loops 4 beats and lights")
            try hand.click(r.pads[4])
            #expect(h.soon { m.decks[0].loopBeats == nil && !r.pads[4].lit })
            // On screen: the menu. A held effect ends with the hand, whatever the pads are by then.
            @MainActor func choose(_ k: PadMode) { let menu = key.menuNow(); menu.performActionForItem(at: l.padModes.firstIndex(of: k)!); h.pump(0.2) }
            choose(.padFX1)
            r = try #require(row())
            #expect(r.pads[0].text == "ECHO ¼")
            let c = CGPoint(x: r.pads[0].bounds.midX, y: r.pads[0].bounds.midY)
            try hand.send(.leftMouseDown, r.pads[0], c)
            #expect(h.soon { let u = e.fxState().units[2]; return u.on && u.kind == "echo" && u.beats == 0.25 && u.channel == 0 })
            choose(.keyShift)
            try hand.send(.leftMouseUp, r.pads[0], c)
            #expect(h.soon { !e.fxState().units[2].on }, "let go")
            try hand.click(r.pads[1])
            #expect(h.soon { m.frame?.deck(0).keyShift == 2 && r.pads[1].lit })
            try hand.click(r.pads[1])
            #expect(h.soon { m.frame?.deck(0).keyShift == 0 && !r.pads[1].lit })
            choose(.stems)
            #expect(r.pads[0].reason == PadS.needStems, "says why it does nothing")
            choose(.beatJump)
            let at = m.frame?.deck(0).position ?? 0
            try hand.click(r.pads[7])
            #expect(h.soon { (m.frame?.deck(0).position ?? 0) > at + 2 }, "+8 beats")
            // SAMPLER: the strip comes with the pads and goes with them; × on the key closes it for this time.
            let strip = try #require(PerformSetTests.find(root, PKSamplerView.self).first)
            #expect(strip.isHiddenOrVeiled)
            choose(.sampler); h.pump(0.5)
            #expect(!strip.isHiddenOrVeiled)
            #expect(strip.banks.isHidden == !l.sampler.contains(.bank) && strip.level.isHidden == !l.sampler.contains(.level) && strip.stop.isHidden)
            CtlPads.shared.toggleStrip(); h.pump(0.5)
            #expect(strip.isHiddenOrVeiled && !PKPrefs.shared.sampler)
            choose(.sampler); h.pump(0.5)
            #expect(!strip.isHiddenOrVeiled)
            choose(.hotCue); h.pump(0.5)
            #expect(strip.isHiddenOrVeiled && Self.shown(root, PKPad.self).count == 16)
            // The ranges its button steps through; one that is none of them is shown too.
            let range = try #require(Self.shown(root, PKRangePicker.self).first)
            #expect(range.opts == [6, 8, 10, 16, 100], "\(range.opts)")
            m.setPitchRange(0, 10); h.pump(0.3)
            #expect(h.soon { range.opts == l.ranges && range.range == 10 })
            m.setPitchRange(0, 8)
            choose(.beatJump)
            try Self.switchView(hand, 1)
            #expect(Self.shown(root, PKModePads.self).isEmpty && Self.shown(root, PKPad.self).count == 16, "FULL again")
            #expect(m.decks[0].playing && m.decks[1].playing)
        }
    }

    /// The screen's table of pads is the engine's.
    @Test func padTablesAgree() async throws {
        try await FXStripTests.onStrip(2) { _, _, e, _ in
            struct T: Decodable { let modes: [String], beatJump: [Double], beatLoop: [Double], keyShift: [Double], azStems: [Int?], ranges: [Double], padFx1: [Fx], padFx2: [Fx] }
            struct Fx: Decodable { let k: String, b: Double; init(from d: Decoder) throws { var c = try d.unkeyedContainer(); k = try c.decode(String.self); b = try c.decode(Double.self) } }
            let t = try ControllerAPI.call(e, "pads.table", as: T.self)
            #expect(Set(t.modes) == Set(PadMode.allCases.map(\.rawValue)))
            #expect(t.beatJump == PadTable.jump && t.beatLoop == PadTable.loop && t.keyShift == PadTable.key)
            #expect(t.padFx1.map(\.k) == PadTable.fx1.map(\.0) && t.padFx1.map(\.b) == PadTable.fx1.map(\.1))
            #expect(t.padFx2.map(\.k) == PadTable.fx2.map(\.0) && t.padFx2.map(\.b) == PadTable.fx2.map(\.1))
            #expect(t.azStems == PadTable.azStems.map { $0?.rawValue })
            for l in CtlLayout.all { #expect(l.ranges == t.ranges) }
        }
    }

    /// "Green = fits deck …" names a deck that is on screen.
    @Test func theListFitsAShownDeck() async throws {
        Self.reset(); defer { Self.reset() }
        try await FXStripTests.onStrip(4) { hand, _, _, m in
            for d in 0..<4 where m.decks[d].playing { m.togglePlay(d) }
            hand.h.pump(0.3)
            m.setDeckCount(4)
            for n in [2, 4, 2] {
                m.setDeckCount(n); hand.h.pump(0.2)
                #expect(m.deckCount == n)
                #expect(try #require(m.reference) < n, "\(n) decks")
            }
            CtlView.shared.pretend = "DDJ-FLX4"
            m.setDeckCount(4)
            try Self.switchView(hand, 0)
            #expect(m.deckCount == 2 && m.reference.map { $0 < 2 } == true)
        }
    }

    /// The offer line's ×, the hollow cap, the unit that mixes itself.
    @Test func theOfferLineTheCapsAndTheOwnMixer() async throws {
        Self.reset(); defer { Self.reset(); CtlPickups.shared.clear() }
        try await FXStripTests.onStrip(2) { hand, _, _, m in
            let h = hand.h, root = hand.w.contentView!
            CtlView.shared.pretend = "XDJ-AZ"; h.pump(0.3)
            let notice = try #require(PerformSetTests.find(root, PKUnitNotice.self).first)
            #expect(!notice.isHiddenOrVeiled)
            try hand.click(try #require(Self.shown(notice, PKFlatButton.self).last), 0.3)
            #expect(notice.isHiddenOrVeiled && CtlView.shared.now == nil && CtlView.shared.hinted, "closed, still FULL")
            CtlView.shared.pretend = nil; h.pump(0.2); CtlView.shared.pretend = "XDJ-AZ"; h.pump(0.3)
            #expect(notice.isHiddenOrVeiled, "closed for good")

            // A fader of the unit that waits at a third: its place on the fader, until it takes over.
            let fader = try #require(Self.shown(root, PerformLiveFaderView.self).first { $0.hardware != nil })
            #expect(!fader.waits)
            for d in 0..<2 { CtlPickups.shared.set("deck.volume", d, 0.33) }
            m.wake()
            let any = { Self.shown(root, PerformLiveFaderView.self).filter(\.waits).count }
            #expect(h.soon { any() == 2 }, "\(any())")
            for d in 0..<2 { CtlPickups.shared.set("deck.volume", d, nil) }
            m.wake()
            #expect(h.soon { any() == 0 })

            // The XDJ-AZ mixes: Summit's mixer is out of the way, the decks take its room.
            try Self.switchView(hand, 0)
            let mixer = try #require(PerformSetTests.find(root, PKMixerView.self).first)
            #expect(!mixer.isHiddenOrVeiled)
            let deck = try #require(Self.shown(root, PKDeckView.self).first), w = deck.bounds.width
            CtlView.shared.pretendMixer = true; h.pump(0.4)
            #expect(mixer.isHiddenOrVeiled && deck.bounds.width > w + 100, "\(w) → \(deck.bounds.width)")
            #expect(m.decks[0].playing && m.decks[1].playing)
            CtlView.shared.pretendMixer = false; h.pump(0.4)
            #expect(!mixer.isHiddenOrVeiled)
        }
    }

    /// Controllers: each unit's own buttons, and the jog wheel's turn. A box without a jog isn't asked for one, and it
    /// doesn't change which unit the view follows.
    @Test func theUnitsButtonsAndTheJogTurn() async throws {
        Self.reset(); defer { Self.reset() }
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            UIQAEnv.setUp()
            defer { FastPrefs.store.removeObject(forKey: CtlUnits.key); CtlUnits.shared.reload() }
            let m = PerformModel.shared, c = CtlModel.shared
            m.startAudio()
            let e = try #require(m.engine)
            ShellScreens.registerDefaults()
            let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(AppModel(route: Route(.controllers), snapshot: true)) }
            defer { h.close() }
            h.pump(1); c.pollQueue.sync {}; h.pump(0.3)
            CtlView.shared.pretend = "XDJ-AZ"; CtlView.shared.set(true)
            c.demoUnits(e, ["MIDI Mix", "DDJ-FLX4", "DDJ-FLX10"])
            defer { for u in c.units where u.unit > 0 { _ = try? ControllerAPI.call(e, "unit.remove", ["unit": u.unit], as: Bool.self) }; c.select(0); c.poll() }
            h.pump(0.6)
            #expect(CtlView.shared.now == .xdjaz && m.midi.port == nil, "boxes beside it don't count: \(m.midi.port ?? "-") \(c.units.map { "\($0.unit) \($0.port ?? "-") \($0.connected)" })")
            CtlView.shared.pretend = nil; h.pump(0.3)
            #expect(CtlView.shared.connected == nil)
            let hand = FXStripTests.Hand(h: h), root = try #require(h.window.contentView)
            @MainActor func row(_ port: String) throws -> CKPortRow {
                try #require(PerformSetTests.find(root, CKPortRow.self).first { !$0.isHiddenOrVeiled && $0.item?.port == port }, "no row for \(port)")
            }
            @MainActor func titles(_ port: String) throws -> [String] { PerformSetTests.find(try row(port), PKFlatButton.self).filter { !$0.isHidden }.map(\.title) }
            @MainActor func button(_ port: String, _ t: String) throws -> PKFlatButton { try #require(PerformSetTests.find(try row(port), PKFlatButton.self).first { $0.title == t && !$0.isHidden }, "no \(t)") }
            @MainActor func pick(_ port: String) throws {
                let r = try row(port)
                try hand.send(.leftMouseDown, r, CGPoint(x: 40, y: 10)); try hand.send(.leftMouseUp, r, CGPoint(x: 40, y: 10)); h.pump(0.3)
            }
            try pick("MIDI Mix")
            #expect(try !titles("MIDI Mix").contains(CtlUnitS.jog), "no jog wheel, nothing to set")
            guard c.units.first(where: { $0.port == "DDJ-FLX10" })?.map.source == "rekordbox" else { return }   // no rekordbox here
            try pick("DDJ-FLX4")
            #expect(try titles("DDJ-FLX4").contains(CtlUnitS.jog) && titles("DDJ-FLX4").contains(CtlUnitS.levels))
            try hand.click(try button("DDJ-FLX4", CtlUnitS.levels))
            #expect(CtlUnits.shared.of("DDJ-FLX4").leaveLevels && !CtlUnits.shared.of("DDJ-FLX10").leaveLevels)
            try pick("DDJ-FLX10")
            #expect(try titles("DDJ-FLX10").contains(CtlUnitS.jog) && !titles("DDJ-FLX10").contains(CtlUnitS.levels), "only where the knobs are in doubt")

            @MainActor func box() -> NSWindow? { NSApp.windows.first { $0 !== h.window && $0.isVisible && String(describing: type(of: $0)).contains("Popover") } }
            @MainActor func press(_ x: CGFloat) throws {
                let w = try #require(box())
                for t in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                    w.sendEvent(try #require(NSEvent.mouseEvent(with: t, location: CGPoint(x: x, y: 40), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                                                windowNumber: w.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1)))
                }
                h.pump(0.5)
            }
            let unit = try #require(c.units.first { $0.port == "DDJ-FLX10" }?.unit)
            try hand.click(try button("DDJ-FLX10", CtlUnitS.jog), 0.6)
            try #require(box() != nil, "the box opens")
            // Too short a turn is refused, a whole one is kept.
            try TwoControllersTests.midi(e, unit, [0xB0, 0x22, 0x45]); h.pump(0.3)
            try press(45)
            #expect(CtlUnits.shared.of("DDJ-FLX10").jogTicks == nil && box() != nil)
            for _ in 0..<40 { try TwoControllersTests.midi(e, unit, [0xB0, 0x22, 0x40 + 25]) }
            h.pump(0.4)
            try press(45)
            #expect(CtlUnits.shared.of("DDJ-FLX10").jogTicks == 1000, "\(String(describing: CtlUnits.shared.of("DDJ-FLX10").jogTicks))")
            #expect(h.soon { box() == nil })
        }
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
                        if port != nil {
                            CtlPads.shared.set(0, .padFX1); CtlPads.shared.set(1, .sampler); CtlPads.shared.set(2, .keyShift); CtlPads.shared.set(3, .beatJump)
                            h.pump(0.6)
                            h.savePNG("\(dir)/\(id)-\(decks)decks-pads-\(Int(size.width))x\(Int(size.height)).png")
                        }
                        if id == "xdjaz" {
                            CtlPads.shared.reset(); CtlView.shared.pretendMixer = true; h.pump(0.6)
                            h.savePNG("\(dir)/\(id)-\(decks)decks-unit-mixes-\(Int(size.width))x\(Int(size.height)).png")
                        }
                        h.close()
                    }
                }
            }
        }
        }
    }
}
}
