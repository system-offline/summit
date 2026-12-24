import AppKit
import PerformEngine
import SwiftUI
import SummitUI
import Testing
@testable import Summit

/// The effects strip as it is played: real events through the window, the engine's own state read back, decks playing.
/// `FXSTRIP_SHOTS=<dir>`: pictures at every size and deck count.
extension UIQA {
@MainActor @Suite(.serialized) struct FXStripTests {
    static let sizes = [CGSize(width: 1512, height: 982), CGSize(width: 1512, height: 945), CGSize(width: 1440, height: 869)]

    @Test func shots() async throws {
        guard let dir = ProcessInfo.processInfo.environment["FXSTRIP_SHOTS"] else { return }
        try FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            UIQAEnv.setUp()
            SummitFonts.register()
            let m = PerformModel.shared
            defer { m.deckCount = 2 }
            for decks in [2, 4, 6] {
                try await PerformLayoutTests.load(decks)
                m.deckCount = decks
                PerformLowerTests.fxSetup()
                for size in Self.sizes {
                    let app = AppModel(route: Route(.perform), snapshot: true)
                    app.library.apply(try UIQALibrary.payload(count: 200))
                    let h = UIHost(size: size) { RootView().environment(app) }
                    h.pump(1.2)
                    for open in [true, false] {
                        PKPrefs.shared.fxOpen = open
                        h.pump(0.6)
                        h.savePNG("\(dir)/fx-\(decks)-\(Int(size.width))x\(Int(size.height))-\(open ? "open" : "closed").png")
                    }
                    PKPrefs.shared.fxOpen = true
                    let fx = PerformFXModel.shared   // [build] built up on A, and a PAD FX held; then waiting for the beat
                    if !m.decks[0].playing { m.togglePlay(0) }
                    fx.select(0, "flanger"); fx.setParam(0, 0.9); fx.select(1, "endless_phaser"); fx.setBeats(1, -8)
                    fx.buildKnobs(true); fx.turn(0, 0.9); fx.turn(1, 0.3)
                    m.engineForGrid?.fx("fx_pad", ["unit": 2, "deck": 0, "kind": "triplet_roll", "beats": 0.25, "part": 0, "down": true])
                    h.pump(0.6)
                    h.savePNG("\(dir)/fx-\(decks)-\(Int(size.width))x\(Int(size.height))-build.png")
                    m.engineForGrid?.fx("fx_pad", ["unit": 2, "deck": 0, "kind": "triplet_roll", "beats": 0.25, "part": 0, "down": false])
                    for _ in 0..<20 where !fx.state.build.waiting[0] { fx.turn(0, 0.9); h.pump(0.15); fx.letGo(); h.pump(0.12) }
                    h.savePNG("\(dir)/fx-\(decks)-\(Int(size.width))x\(Int(size.height))-drop.png")
                    fx.buildKnobs(false); fx.setParam(0, 0.5); PerformLowerTests.fxSetup()
                    ShellPrefs.collapsed = true
                    h.pump(0.8)
                    h.savePNG("\(dir)/fx-\(decks)-\(Int(size.width))x\(Int(size.height))-wide.png")
                    ShellPrefs.collapsed = false
                    h.close()
                }
            }
        }
        }
    }

    // MARK: real events in, the engine's state out

    @MainActor struct Hand {
        let h: UIHost
        var w: NSWindow { h.window }
        func ev(_ t: NSEvent.EventType, _ v: NSView, _ p: CGPoint) throws -> NSEvent {
            try #require(NSEvent.mouseEvent(with: t, location: v.convert(p, to: nil), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                            windowNumber: w.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
        }
        func send(_ t: NSEvent.EventType, _ v: NSView, _ p: CGPoint) throws { w.sendEvent(try ev(t, v, p)) }
        func click(_ v: NSView, _ wait: Double = 0.12) throws {
            let c = CGPoint(x: v.bounds.midX, y: v.bounds.midY)
            try send(.leftMouseDown, v, c); try send(.leftMouseUp, v, c); h.pump(wait)
        }
        /// Up by `dy` points, in steps.
        func turn(_ v: NSView, _ dy: CGFloat) throws {
            let c = CGPoint(x: v.bounds.midX, y: 10)
            try send(.leftMouseDown, v, c)
            for i in 1...10 { try send(.leftMouseDragged, v, CGPoint(x: c.x, y: c.y - (v.isFlipped ? 1 : -1) * dy * CGFloat(i) / 10)); h.pump(0.01) }
            try send(.leftMouseUp, v, CGPoint(x: c.x, y: c.y - (v.isFlipped ? 1 : -1) * dy)); h.pump(0.12)
        }
    }
    static func key(_ s: NSView, _ title: String, _ i: Int = 0) throws -> RailKey {
        let k = PerformSetTests.find(s, RailKey.self).filter { $0.face.title == title && !$0.isHiddenOrVeiled }
            .sorted { $0.convert($0.bounds, to: nil).minX < $1.convert($1.bounds, to: nil).minX }
        try #require(k.count > i, "no \(title) key \(i)")
        return k[i]
    }
    static func onStrip(_ decks: Int, _ body: (Hand, PerformFXStripView, Engine, PerformModel) throws -> Void) async throws {
        try await PerformSetTests.onScreen { h, _, m in
            try await PerformLayoutTests.load(decks)
            m.setDeckCount(decks); PKPrefs.shared.fxOpen = true; h.pump(1)
            let real = PerformHold.buttonDown
            PerformHold.buttonDown = { false }
            defer { PerformHold.buttonDown = real; m.deckCount = 2 }
            for d in 0..<2 where !m.decks[d].playing { m.togglePlay(d) }
            let fx = PerformFXModel.shared
            for u in 0..<2 {
                fx.select(u, "echo"); fx.setOn(u, false); fx.part(u, 0); fx.channel(u, u); fx.setParam(u, 0.5); fx.setBeats(u, 0.5)
                while fx.unit(u).bands != 7 { fx.toggleBand(u, 7 ^ fx.unit(u).bands) }
            }
            fx.quantize = true; fx.autoTempo()
            h.pump(0.2)
            try body(Hand(h: h), try #require(PerformFXStripView.current), try #require(m.engineForGrid), m)
        }
    }

    @Test(arguments: [2, 4, 6]) func theStripPlaysTheEngine(_ decks: Int) async throws {
        try await Self.onStrip(decks) { hand, strip, e, _ in
            let h = hand.h, fx = PerformFXModel.shared
            if decks < 6 { #expect(strip.mode < 3, "both units in reach") }
            let pads = PerformSetTests.find(strip, FXPadView.self).sorted { $0.u < $1.u }
            #expect(pads.count == 2)
            for (u, pad) in pads.enumerated() {
                let tabs = strip.mode == 3, i = tabs ? 0 : u   // six decks beside the side bar: one unit at a time
                if tabs { try hand.click(Self.key(strip, PerformFXS.unitName(u))) }
                #expect(!pad.isHiddenOrVeiled && pad.bounds.width > 180, "\(pad.bounds.width)")
                let cell = pad.bounds.width / CGFloat(PerformFXS.beatList("echo").count)
                func at(_ i: Int) -> CGPoint { CGPoint(x: (CGFloat(i) + 0.5) * cell, y: 12) }
                let l = PerformFXS.beatList("echo")
                // Hold, slide, let go far away.
                try hand.send(.leftMouseDown, pad, at(1)); h.pump(0.1)
                #expect(h.soon { e.fxState().units[u].on && e.fxState().units[u].beats == l[1] }, "press")
                for c in 2...6 { try hand.send(.leftMouseDragged, pad, at(c)); h.pump(0.02) }
                h.pump(0.1)
                #expect(h.soon { e.fxState().units[u].on && e.fxState().units[u].beats == l[6] }, "slide")
                try hand.send(.leftMouseUp, pad, CGPoint(x: at(6).x, y: -200)); h.pump(0.1)
                #expect(h.soon { !e.fxState().units[u].on && e.fxState().units[u].beats == l[6] }, "let go")
                #expect(!fx.unit(u).on && pad.face.at == 6)
                // A tap shorter than any poll: it must not stay on. (The pad holding the mouse, as in the app.)
                PerformHold.buttonDown = { true }
                NSApp.postEvent(try hand.ev(.leftMouseUp, pad, at(3)), atStart: false)
                try hand.send(.leftMouseDown, pad, at(3)); h.pump(0.2)
                PerformHold.buttonDown = { false }
                #expect(h.soon { !pad.held && !e.fxState().units[u].on && !fx.unit(u).on }, "a quick tap left the effect on")
                // On already: it stays on.
                try hand.click(Self.key(strip, PerformFXS.on, i))
                #expect(h.soon { e.fxState().units[u].on })
                try hand.click(pad)
                #expect(h.soon { e.fxState().units[u].on && fx.unit(u).on }, "the X-PAD turned off what was on before")
                try hand.click(Self.key(strip, PerformFXS.on, i))
                #expect(h.soon { !e.fxState().units[u].on })
                // Ranges.
                for (name, left) in [(PerformFXS.low, 6), (PerformFXS.mid, 4), (PerformFXS.hi, 7)] {
                    let k = try Self.key(strip, name, i), at = k.convert(CGPoint(x: k.bounds.midX, y: k.bounds.midY), to: nil)
                    let root = hand.w.contentView!, hit = root.hitTest(root.superview?.convert(at, from: nil) ?? at)
                    try hand.click(k)
                    #expect(h.soon { e.fxState().units[u].bands == left }, "\(name), unit \(u): \(e.fxState().units[u].bands), shown \(fx.unit(u).bands), under the pointer: \(hit.map { "\(type(of: $0))" } ?? "nothing"), same \(hit === k)")
                }
                // The second knob, each effect its own.
                let knob = try #require(PerformSetTests.find(strip, PerformKnobView.self).filter { $0.accessibilityLabel() == "TONE" && !$0.isHiddenOrVeiled }
                    .sorted { $0.convert($0.bounds, to: nil).minX < $1.convert($1.bounds, to: nil).minX }.first { i == 0 || $0.convert($0.bounds, to: nil).minX > pad.convert(pad.bounds, to: nil).minX })
                try hand.turn(knob, 48)
                #expect(h.soon { abs(e.fxState().units[u].param - 0.8) < 0.02 }, "\(e.fxState().units[u].param)")
                fx.select(u, "flanger"); h.pump(0.2)
                #expect(h.soon { e.fxState().units[u].param == 0.5 && knob.shownValue == 0.5 })
                fx.select(u, "echo"); h.pump(0.2)
                #expect(h.soon { abs(e.fxState().units[u].param - 0.8) < 0.02 && abs(knob.shownValue - 0.8) < 0.02 })
                fx.select(u, "pitch"); h.pump(0.2)
                try hand.click(pad)   // the middle: no shift
                #expect(h.soon { abs(e.fxState().units[u].depth - 0.5) < 1e-9 })
                fx.select(u, "echo"); fx.setDepth(u, 0.5); h.pump(0.2)
            }
            try hand.click(Self.key(strip, strip.mode < 2 ? PerformFXS.quantize : "Q"))
            #expect(h.soon { !e.fxState().units[0].quantize && !e.fxState().units[1].quantize })
            let tap = try Self.key(strip, PerformFXS.tap)
            for _ in 0..<4 { try hand.click(tap, 0.4) }
            #expect(h.soon { (110...150).contains(e.fxState().units[1].tempo) }, "\(e.fxState().units[1].tempo)")
            try hand.click(Self.key(strip, PerformFXS.auto))
            #expect(h.soon { e.fxState().units[0].tempo == 0 })
            // PARAM of every color effect that has one.
            let par = try #require(PerformSetTests.find(strip, PerformKnobView.self).filter { !$0.isHiddenOrVeiled }
                .max { $0.convert($0.bounds, to: nil).minX < $1.convert($1.bounds, to: nil).minX })
            let shape = AudioOutputModel.shared.filterShape
            defer { AudioOutputModel.shared.filterShape = shape }
            for k in PerformFXS.colours where PerformFXS.colourParam(k) != nil {
                fx.colourSelect(k); h.pump(0.15)
                let was = e.fxState().colour.param
                try hand.turn(par, was > 0.5 ? -32 : 32)
                #expect(h.soon { abs(abs(e.fxState().colour.param - was) - 0.2) < 0.02 }, "\(k): \(was) → \(e.fxState().colour.param)")
                #expect(h.soon { abs(par.shownValue - e.fxState().colour.param) < 1e-6 }, "\(k)")
            }
            #expect(h.soon { fx.colourParam == e.fxState().colour.param })
            // A controller's changes, straight to the engine.
            e.fx("fx_select", ["unit": 0, "kind": "mobius"]); e.fx("fx_bands", ["unit": 0, "bands": 1]); e.fx("fx_param", ["unit": 0, "value": 0.9])
            e.fx("fx_quantize", ["on": true]); e.fx("colour_select", ["kind": "filter"]); h.pump(0.4)
            e.fx("colour_param", ["kind": "filter", "value": 0.77]); h.pump(0.4)
            if strip.mode == 3 { strip.clickTab(0) }
            #expect(pads[0].face.labels.count == PerformFXS.beatList("mobius").count)
            #expect(fx.unit(0).bands == 1 && fx.unit(0).param == 0.9 && fx.quantize)
            #expect(abs(AudioOutputModel.shared.filterShape.resonance - 0.77) < 1e-6, "the controller's resonance: \(AudioOutputModel.shared.filterShape.resonance)")
            for k in PerformFXS.kinds {   // the cells are the engine's own steps
                fx.select(0, k); h.pump(0.1)
                guard k != "pitch" else { continue }
                for b in PerformFXS.beatList(k) { fx.setBeats(0, b); #expect(h.soon { abs(e.fxState().units[0].beats - b) < 1e-9 }, "\(k) \(b)") }
            }
        }
    }

    static func knob(_ strip: NSView, _ d: Int) throws -> PerformKnobView {
        let names = [PerformFXS.buildKnob(performDeckLetter(d)), PerformFXS.colourKnob(performDeckLetter(d))]
        return try #require(PerformSetTests.find(strip, PerformKnobView.self).first { names.contains($0.accessibilityLabel() ?? "") && !$0.isHiddenOrVeiled }, "knob \(d)")
    }

    /// [build] COLOR | BUILD, the flavor, a knob per deck, DROP: with the mouse alone, and what a controller does shows.
    @Test(arguments: [2, 4, 6]) func buildWithTheMouse(_ decks: Int) async throws {
        try await Self.onStrip(decks) { hand, strip, e, m in
            let h = hand.h, fx = PerformFXModel.shared
            fx.buildKnobs(false); fx.colourSelect("filter")
            for d in 0..<PerformModel.maxDecks { fx.colour(d, 0.5) }
            h.pump(0.3)
            let frames = { strip.subviews.filter { !$0.isHidden && !($0 is RailLabel) }.map(\.frame) }
            let before = frames().count, mode = strip.mode
            try hand.click(Self.key(strip, PerformFXS.build), 0.3)
            #expect(h.soon { e.fxState().build.knobs })
            #expect(frames().count == before && strip.mode == mode, "the strip changed shape")
            let drop = try Self.key(strip, PerformFXS.drop)
            #expect(!drop.face.enabled && !drop.face.lit)
            // The flavor, from the menu a click opens.
            let menu = try #require(PerformSetTests.find(strip, RailPullDownKey.self).first { $0.help == PerformFXS.buildPick }?.menu)
            #expect(menu.items.map(\.title) == PerformFXS.builds.map(PerformFXS.buildName))
            menu.performActionForItem(at: 3); h.pump(0.2)
            #expect(h.soon { e.fxState().build.kind == "pump" })
            // Up on deck A: only A is built, and its color knob stays home.
            let a = try Self.knob(strip, 0)
            try hand.turn(a, 60)
            #expect(h.soon { e.fxState().build.active[0] && e.fxState().build.value[0] > 0.8 }, "\(e.fxState().build)")
            #expect(!e.fxState().build.active[1] && e.fxState().colour.value[0] == 0.5)
            #expect(h.soon { drop.face.enabled })
            // DROP: seen waiting, home, gone within a beat and a bit; the music plays on.
            var waited = false
            for _ in 0..<8 where !waited {
                try hand.click(drop, 0.02)
                #expect(a.shownValue == 0.5 || h.soon { a.shownValue == 0.5 })
                waited = h.soon { drop.face.lit || !e.fxState().build.active[0] } && drop.face.lit
                #expect(h.soon { !e.fxState().build.active[0] || e.fxState().build.waiting[0] == false })
                if !waited { h.pump(0.6); try hand.turn(a, 60); _ = h.soon { e.fxState().build.active[0] } }
            }
            #expect(waited, "never seen waiting")
            h.pump(1)
            #expect(h.soon { !drop.face.lit && !drop.face.enabled && !e.fxState().build.active[0] && !e.fxState().build.spent[0] })
            #expect(m.decks[0].playing)
            // Again at once, the last deck, to the left; back to COLOR lets go by itself.
            let z = try Self.knob(strip, 1)
            try hand.turn(z, -60)
            #expect(h.soon { e.fxState().build.active[1] && e.fxState().build.value[1] < 0.2 })
            try hand.click(Self.key(strip, PerformFXS.colourFX), 0.3)
            #expect(h.soon { !e.fxState().build.knobs && e.fxState().build.value[1] == 0.5 && e.fxState().colour.kind == "filter" })
            h.pump(1)
            #expect(h.soon { !e.fxState().build.active[1] })
            try hand.turn(z, 30)
            #expect(h.soon { e.fxState().colour.value[1] > 0.6 }, "color again")
            fx.colour(1, 0.5)
            // A controller's switch shows.
            e.fx("build_select", ["kind": "roll"]); e.fx("build_knobs", ["on": true]); h.pump(0.3)
            #expect(h.soon { fx.state.build.knobs && fx.state.build.kind == "roll" && !drop.isHidden })
            // Stopped and started: the choice stays, nothing is built.
            m.stopAudio(); h.pump(0.4); m.startAudio(); h.pump(0.6)
            let e = try #require(m.engineForGrid), b = e.fxState().build   // (a new engine)
            #expect(b.knobs && b.kind == "roll" && b.value[0] == 0.5)
            fx.buildSelect("lift"); fx.buildKnobs(false); h.pump(0.2)
            // The flanger says JET where it goes through zero.
            if strip.mode == 3 { strip.clickTab(0) }
            fx.select(0, "flanger"); fx.setParam(0, 0.5); h.pump(0.2)
            let s = try #require(PerformSetTests.find(strip, PerformKnobView.self).first { $0.accessibilityLabel() == "SPREAD" && !$0.isHiddenOrVeiled })
            #expect(s.readout == "SPREAD", "\(s.readout)")
            try hand.turn(s, 64)
            #expect(h.soon { e.fxState().units[0].param > 0.8 && s.readout == "JET" }, "\(s.readout) \(e.fxState().units[0].param)")
            fx.setParam(0, 0.5); fx.select(0, "echo"); h.pump(0.1)
        }
    }

    /// The word FILTER in the mixer opens resonance, width and drive; what is turned there reaches the engine, and PARAM agrees.
    @Test func theFilterSoundOpensFromTheMixer() async throws {
        try await Self.onStrip(4) { hand, _, e, _ in
            let h = hand.h, out = AudioOutputModel.shared, was = out.filterShape
            var pop: NSPopover?
            let see = NotificationCenter.default.addObserver(forName: NSPopover.didShowNotification, object: nil, queue: nil) { n in
                MainActor.assumeIsolated { pop = n.object as? NSPopover; pop?.contentViewController?.view.window?.alphaValue = 0 }
            }
            defer { NotificationCenter.default.removeObserver(see); pop?.close(); out.filterShape = was; PerformFXModel.shared.colourSelect("filter") }
            PerformFXModel.shared.colourSelect("filter")
            let cell = try #require(PerformSetTests.find(hand.w.contentView!, PKKnobCell.self).first { $0.onTitle != nil && !$0.isHiddenOrVeiled })
            try hand.click(try #require(PerformSetTests.find(cell, PKLabel.self).first), 0.8)
            let p = try #require(pop, "no popover"), view = try #require(p.contentViewController?.view), w = try #require(view.window)
            #expect(p.behavior == .transient, "closes on Esc and a click outside")
            let screen = hand.w.convertToScreen(cell.convert(cell.bounds, to: nil))
            #expect(!w.frame.insetBy(dx: 14, dy: 14).intersects(NSRect(x: screen.midX - 10, y: screen.midY - 10, width: 20, height: 20)), "it covers its knob")
            let knobs = PerformSetTests.find(view, PerformKnobView.self).sorted { $0.convert($0.bounds, to: nil).minX < $1.convert($1.bounds, to: nil).minX }
            #expect(knobs.count == 3)
            if let dir = ProcessInfo.processInfo.environment["FXSTRIP_SHOTS"], let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) {
                view.cacheDisplay(in: view.bounds, to: rep)
                try rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: dir + "/filter-sound.png"))
            }
            for (i, k) in [\AudioOutputModel.FilterShape.resonance, \.width, \.drive].enumerated() {
                out.filterShape = .init(resonance: 0.5, width: 0.5, drive: 0.5); h.pump(0.1)
                let v = knobs[i], c = CGPoint(x: v.bounds.midX, y: v.bounds.midY)
                @MainActor func ev(_ t: NSEvent.EventType, _ dy: CGFloat) throws {
                    w.sendEvent(try #require(NSEvent.mouseEvent(with: t, location: v.convert(CGPoint(x: c.x, y: c.y + (v.isFlipped ? -dy : dy)), to: nil), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                                                windowNumber: w.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1)))
                    h.pump(0.01)
                }
                try ev(.leftMouseDown, 0)
                for j in 1...8 { try ev(.leftMouseDragged, CGFloat(j) * 5) }
                try ev(.leftMouseUp, 40)
                #expect(out.filterShape[keyPath: k] > 0.55, "knob \(i) did nothing")
            }
            out.filterShape = .init(resonance: 0.73)
            #expect(h.soon { abs(e.fxState().colour.param - 0.73) < 1e-6 && abs(PerformFXModel.shared.colourParam - 0.73) < 1e-6 })
        }
    }

    @Test func whatWasChosenSurvivesStoppingTheAudio() async throws {
        try await Self.onStrip(2) { hand, strip, e, m in
            let h = hand.h, fx = PerformFXModel.shared
            fx.select(0, "phaser"); fx.setParam(0, 0.3); h.pump(0.2)
            fx.select(0, "spiral"); fx.setParam(0, 0.9); fx.setDepth(0, 0.7); fx.setBeats(0, 0.75); fx.channel(0, 1); fx.toggleBand(0, 1)
            fx.quantize = false; fx.colourSelect("crush"); fx.colourParam = 0.8; fx.setOn(0, true); h.pump(0.3)
            #expect(e.fxState().units[0].on)
            m.stopAudio(); h.pump(0.4)
            #expect(!fx.unit(0).on && fx.unit(0).kind == "spiral")
            m.startAudio(); h.pump(0.6)
            let s = try #require(m.engineForGrid).fxState(), u = s.units[0]
            #expect(u.kind == "spiral" && u.param == 0.9 && u.depth == 0.7 && u.beats == 0.75 && u.channel == 1 && u.bands == 6 && !u.on && !u.quantize, "\(u)")
            #expect(s.colour.kind == "crush" && s.colour.param == 0.8)
            #expect(fx.state.units[0].param == 0.9 && fx.state.colour.param == 0.8)
            fx.select(0, "phaser"); h.pump(0.3)
            #expect(m.engineForGrid?.fxState().units[0].param == 0.3, "an effect's own knob after a restart")
            fx.quantize = true; fx.toggleBand(0, 1); fx.colourSelect("filter"); h.pump(0.2)
        }
    }

    /// [full] The step gate's steps and patterns, and FREEZE while held. `FXSTRIP_SHOTS`: pictures of both.
    @Test(arguments: [2, 4, 6]) func stepsAndFreeze(_ decks: Int) async throws {
        try await Self.onStrip(decks) { hand, strip, _, _ in
            let h = hand.h, fx = PerformFXModel.shared
            let shots = ProcessInfo.processInfo.environment["FXSTRIP_SHOTS"]
            fx.select(0, "gate"); fx.setSteps(0, 0x55)
            if strip.mode < 3 { fx.select(1, "reverb") }
            fx.setOn(0, true); h.pump(0.5)
            let steps = try #require(PerformSetTests.find(strip, FXStepsView.self).first { $0.u == 0 })
            #expect(!steps.isHiddenOrVeiled && steps.bounds.width > 130, "\(steps.bounds.width)")
            #expect(PerformSetTests.find(strip, FXPadView.self).first { $0.u == 0 }?.isHidden == true, "the X-PAD makes room")
            func at(_ i: Int) -> CGPoint { CGPoint(x: (CGFloat(i) + 0.5) * steps.bounds.width / 8, y: 12) }
            // One step off; then a paint over four of them.
            try hand.send(.leftMouseDown, steps, at(0)); try hand.send(.leftMouseUp, steps, at(0)); h.pump(0.1)
            #expect(fx.steps[0] == 0x54, "\(fx.steps[0])")
            try hand.send(.leftMouseDown, steps, at(1))
            for i in 2...4 { try hand.send(.leftMouseDragged, steps, at(i)) }
            try hand.send(.leftMouseUp, steps, at(4)); h.pump(0.1)
            #expect(fx.steps[0] == 0x5E, "\(fx.steps[0])")
            if let d = shots { h.savePNG("\(d)/new-\(decks)-gate.png") }
            // FREEZE: only while held, wherever the hand lets go.
            fx.select(0, "reverb"); h.pump(0.3)
            let fr = try #require(PerformSetTests.find(strip, FXFreezeView.self).first { $0.u == 0 })
            #expect(!fr.isHiddenOrVeiled && steps.isHidden)
            try hand.send(.leftMouseDown, fr, CGPoint(x: 10, y: 12)); h.pump(0.1)
            #expect(fx.frozen[0])
            if let d = shots { h.savePNG("\(d)/new-\(decks)-freeze.png") }
            try hand.send(.leftMouseUp, fr, CGPoint(x: -300, y: -200)); h.pump(0.1)
            #expect(!fx.frozen[0])
            // Another effect chosen while it is held (a controller): it lets go.
            try hand.send(.leftMouseDown, fr, CGPoint(x: 10, y: 12)); h.pump(0.1)
            fx.select(0, "flanger"); h.pump(0.2)
            #expect(!fx.frozen[0], "the view went away: let go")
            fx.setOn(0, false); fx.setSteps(0, 0x55)
        }
    }

    /// Nothing cut, nothing on top of something else; one screen's strip never changes shape while it is played.
    @Test func everythingFits() async throws {
        try await Self.onStrip(2) { hand, strip, _, m in
            let h = hand.h, fx = PerformFXModel.shared
            defer { fx.buildKnobs(false) }
            for (i, size) in Self.sizes.enumerated() {
                h.resize(size)
                for decks in [2, 4, 6] {
                    m.deckCount = decks; fx.buildKnobs((i + decks / 2) % 2 == 0); h.pump(0.8)   // [build] both jobs, by turns
                    var modes = Set<Int>()
                    for k in PerformFXS.kinds + ["stems", "pad"] {
                        if k == "stems" { fx.channel(0, 5); fx.part(0, 1) } else if k == "pad" {
                            m.engineForGrid?.fx("fx_pad", ["unit": 2, "deck": 0, "kind": "triplet_roll", "beats": 0.25, "part": 0, "down": true])
                        } else { fx.select(0, k); fx.select(1, k) }
                        h.pump(0.25)
                        modes.insert(strip.mode)
                        let v = strip.subviews.filter { !$0.isHidden && !($0 is RailHairline) }
                        for a in v {
                            #expect(strip.bounds.insetBy(dx: -4, dy: -1).contains(a.frame), "\(decks) decks \(size) \(k): \(type(of: a)) \(a.frame) outside \(strip.bounds)")
                            for b in v where a !== b && !(a is RailLabel) && !(b is RailLabel) {
                                let x = a.frame.intersection(b.frame)
                                #expect(x.isNull || x.width < 1 || x.height < 1, "\(decks) decks \(size) \(k): \(type(of: a)) \(a.frame) on \(type(of: b)) \(b.frame)")
                            }
                        }
                    }
                    m.engineForGrid?.fx("fx_pad", ["unit": 2, "deck": 0, "kind": "triplet_roll", "beats": 0.25, "part": 0, "down": false])
                    fx.part(0, 0); fx.channel(0, 0); fx.select(0, "echo"); fx.select(1, "echo")
                    print("[fxstrip] \(decks) decks \(size): mode \(modes), X-PADs \(PerformSetTests.find(strip, FXPadView.self).filter { !$0.isHidden }.map(\.bounds.width)), height \(strip.bounds.height)")
                    #expect(modes.count == 1, "\(decks) decks \(size): the strip changed shape: \(modes)")
                    if size.width >= 1512, decks < 6 { #expect(modes.max()! < 3) }
                }
            }
        }
    }
}
}

extension UIHost {
    /// Waits for the engine (at most a second: the machine may be busy).
    func soon(_ ok: () -> Bool) -> Bool {
        for _ in 0..<50 where !ok() { pump(0.02) }
        return ok()
    }
}
