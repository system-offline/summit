import AppKit
import AVFoundation
import Foundation
import PerformEngine
import SummitKit
import SummitUI
import SwiftUI
import Testing
@testable import Summit

/// [swperf] Playing a set on Perform: nothing cuts the music by one click, the browse knob keeps its row on screen, the
/// section countdown, Next (feeling, then groove, then tempo / key) and the played-tonight marks.
extension UIQA {
@MainActor @Suite(.serialized) struct PerformSetTests {
    static func onScreen(_ body: (UIHost, AppModel, PerformModel) async throws -> Void) async throws {
        try await SharedStateGate.run {
            try await PerformLayoutTests.withDefaults {
                UIQAEnv.setUp()
                try await PerformLayoutTests.load(2)
                let app = AppModel(route: Route(.perform), snapshot: true)
                app.library.apply(try UIQALibrary.payload(count: 200))
                let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
                defer { h.close() }
                h.pump(1)
                let m = PerformModel.shared
                defer { for d in 0..<PerformModel.maxDecks where m.decks[d].playing { m.togglePlay(d) }; h.pump(0.2) }
                if m.engine == nil { m.startAudio(); h.pump(0.3) }   // (an earlier suite pressed Stop Audio, which is remembered)
                // Every test starts from decks at rest: SYNC and the knobs stay as an earlier one left them (as they do for a DJ).
                for d in 0..<PerformModel.maxDecks {
                    if m.decks[d].synced { m.sync(d) }
                    m.setFilter(d, 0.5); m.setPitch(d, 0)
                }
                h.pump(0.1)
                try await body(h, app, m)
            }
        }
    }

    static func find<T: NSView>(_ v: NSView?, _ t: T.Type) -> [T] {
        guard let v else { return [] }
        return (v as? T).map { [$0] } ?? v.subviews.flatMap { find($0, t) }
    }

    @Test func ejectButtonAndStopAudioDontCutTheMusic() async throws {
        try await Self.onScreen { h, _, m in
            m.togglePlay(0); h.pump(0.3)
            #expect(m.decks[0].playing)
            m.ejectButton(0); h.pump(0.3)
            #expect(m.decks[0].loaded && m.decks[0].playing, "eject cut a playing deck")

            let head = try #require(Self.find(h.window.contentView, PKHeaderView.self).first)
            #expect(m.audioOn)
            head.audioPressed()
            #expect(head.stopArmed && m.audioOn && m.decks[0].playing, "one press stopped the music")
            h.pump(3.3)
            #expect(!head.stopArmed, "the question never went away")
            m.togglePlay(0); h.pump(0.3)
            m.ejectButton(0); h.pump(0.3)
            #expect(!m.decks[0].loaded, "a paused deck ejects at once")
        }
    }

    @Test func theDeckOfferedInsteadIsFree() async throws {
        try await Self.onScreen { h, _, m in
            m.togglePlay(0); h.pump(0.3)
            #expect(m.freeDeck(otherThan: 0) == 1)
            m.togglePlay(1); h.pump(0.3)
            #expect(m.freeDeck(otherThan: 0) == nil, "offered a playing deck")
            #expect(!PerfS.deckPlaying(0, free: nil).contains("onto deck"))
        }
    }

    @Test func deletedMemoryCueComesBackWithUndo() async throws {
        // Read back at 4 Hz through a main-actor hop, which a synchronous pump would hold up.
        func settle() async throws { try await Task.sleep(for: .milliseconds(900)) }
        try await Self.onScreen { _, app, m in
            m.memoryCue(0); try await settle()
            let before = m.decks[0].memoryCues
            let t = try #require(before.first)
            m.deleteMemoryCue(0, at: t); try await settle()
            #expect(m.decks[0].memoryCues.count == before.count - 1)
            #expect(app.toasts.current?.actionTitle != nil, "no Undo offered")
            app.toasts.runAction(); try await settle()
            #expect(m.decks[0].memoryCues == before)
            m.deleteMemoryCue(0, at: t); try await settle()
        }
    }

    @Test func browseKnobKeepsItsRowOnScreen() async throws {
        try await Self.onScreen { h, _, _ in
            let pane = try #require(PerformBrowserPaneView.current)
            pane.state.source = .all; h.pump(0.4)
            let t = try #require(PerformLayoutTests.browserTable(h))
            for r in [60, 61, 150, 3] {
                pane.reveal(pane.shownRowIDs[r]); h.pump(0.05)
                let vis = t.rows(in: t.visibleRect)
                #expect(NSLocationInRange(r, vis), "row \(r) is off screen (\(vis))")
            }
        }
    }

    @Test func headerFitsWithNext() async throws {
        for size in [UIHost.fullScreen1512, CGSize(width: 1512, height: 945)] {
            try await SharedStateGate.run {
                try await PerformLayoutTests.withDefaults {
                    UIQAEnv.setUp()
                    try await PerformLayoutTests.load(2)
                    let app = AppModel(route: Route(.perform), snapshot: true)
                    app.library.apply(try UIQALibrary.payload())
                    let h = UIHost(size: size) { RootView().environment(app) }
                    defer { h.close() }
                    h.pump(1)
                    PerformLayoutTests.checkHeader(h, "next \(size)", labels: true)
                    #expect((h.frame("br.next")?.width ?? 0) >= 50)
                }
            }
        }
    }

    /// SWPERF_SHOTS=<dir>: saves the states the snapshots don't show.
    static func shot(_ h: UIHost, _ name: String) {
        guard let dir = ProcessInfo.processInfo.environment["SWPERF_SHOTS"] else { return }
        h.savePNG("\(dir)/\(name).png")
    }

    /// Four-bar sections over the 90 s test track.
    static func sections() -> PerformSectionTimeline {
        PerformSectionTimeline((0..<11).map { .init(start: Double($0) * 8, end: Double($0 + 1) * 8, kind: ["intro", "build", "drop", "break"][$0 % 4]) })
    }

    // MARK: loops

    @Test func countdownHoldsWhileLoopingAndResumes() async throws {
        try await Self.onScreen { h, _, m in
            let deck = try #require(Self.find(h.window.contentView, PKDeckView.self).first { $0.d == 0 })
            m.jump(0, to: 1); h.pump(0.3)
            PerformSectionStore.shared.store("t0", Self.sections()); h.pump(0.3)
            let c = deck.countdown
            #expect(c.current.hasPrefix("INTRO · BUILD in"), "\(c.current)")
            @MainActor func live() -> String {
                let t = PerformSectionCountdown(); t.timeline = Self.sections()
                return t.text(at: m.playhead[0], bpm: m.decks[0].bpm).0
            }
            for slip in [false, true] {
                try m.engine?.send(json: #"{"type":"slip","deck":0,"on":\#(slip)}"#)
                m.jump(0, to: 1); h.pump(0.2)
                if !m.decks[0].playing { m.togglePlay(0) }
                h.pump(0.3)
                m.loop(0, beats: 4); h.pump(0.5)
                #expect(m.decks[0].loopBeats == 4)
                #expect(c.current == "INTRO", "a looping deck counted: \(c.current)")
                #expect(deck.section.textColor == PKColor.muted, "a looping deck warned")
                h.pump(2.5)
                #expect(c.current == "INTRO")
                let inLoop = m.playhead[0]
                m.loop(0, beats: 4); h.pump(0.3)   // the same key lets go
                #expect(m.decks[0].loopBeats == nil)
                if slip { #expect(m.playhead[0] > inLoop + 1, "slip goes on where the song would be") }
                #expect(c.current.contains(" in ") && c.current == live(), "\(c.current) vs \(live())")
            }
            try m.engine?.send(json: #"{"type":"slip","deck":0,"on":false}"#)
        }
    }

    // MARK: the real browse knob: MIDI bytes → mapping → engine → Perform

    @Test func browseKnobMIDIScrollsTheList() async throws {
        try await Self.onScreen { h, _, m in
            let e = try #require(m.engine)
            let pane = try #require(PerformBrowserPaneView.current)
            pane.state.source = .all; pane.state.selection = []; h.pump(0.4)
            let old = try ControllerAPI.call(e, "map.get", as: ControllerMapDoc.self)
            var map = old
            let knob = try JSONDecoder().decode(ControllerBinding.self, from: Data(#"{"midi":"BE 70","enc":"rel_twos","action":"app.browse"}"#.utf8))
            map.inputs.append(knob)
            _ = try ControllerAPI.call(e, "map.set", key: "map", value: map, as: Bool.self)
            defer { _ = try? ControllerAPI.call(e, "map.set", key: "map", value: old, as: Bool.self) }
            let t = try #require(PerformLayoutTests.browserTable(h))
            for _ in 0..<40 { e.midiIn([0xBE, 0x70, 0x01]) }
            for _ in 0..<12 { m.renderSinks(); h.pump(0.05) }
            let id = try #require(pane.state.selection.first)
            let r = try #require(pane.shownRowIDs.firstIndex(of: id))
            #expect(r == 39, "40 clicks down from nothing selected: row \(r)")
            #expect(NSLocationInRange(r, t.rows(in: t.visibleRect)), "row \(r) is off screen (\(t.rows(in: t.visibleRect)))")
            for _ in 0..<38 { e.midiIn([0xBE, 0x70, 0x7F]) }
            for _ in 0..<12 { m.renderSinks(); h.pump(0.05) }
            #expect(pane.state.selection.first == pane.shownRowIDs[1])
            #expect(NSLocationInRange(1, t.rows(in: t.visibleRect)))
        }
    }

    // MARK: drags

    static func mouse(_ t: NSEvent.EventType, _ v: NSView, _ p: CGPoint, clicks: Int = 1, mods: NSEvent.ModifierFlags = []) throws -> NSEvent {
        try #require(NSEvent.mouseEvent(with: t, location: v.convert(p, to: nil), modifierFlags: mods, timestamp: 0, windowNumber: v.window?.windowNumber ?? 0,
                                        context: nil, eventNumber: 0, clickCount: clicks, pressure: 1))
    }

    @Test func doubleClickResetSurvivesAShakyHand() throws {
        let v = PerformLiveFaderView(frame: CGRect(x: 0, y: 0, width: 26, height: 100))
        var x = 0.2
        v.get = { x }; v.set = { x = $0 }; v.defaultValue = 1
        v.mouseDown(with: try Self.mouse(.leftMouseDown, v, CGPoint(x: 13, y: 78))); v.mouseUp(with: try Self.mouse(.leftMouseUp, v, CGPoint(x: 13, y: 78)))
        v.mouseDown(with: try Self.mouse(.leftMouseDown, v, CGPoint(x: 13, y: 78), clicks: 2))
        v.mouseDragged(with: try Self.mouse(.leftMouseDragged, v, CGPoint(x: 13, y: 79), clicks: 2))
        v.mouseUp(with: try Self.mouse(.leftMouseUp, v, CGPoint(x: 13, y: 79), clicks: 2))
        #expect(x == 1, "the reset was undone by a 1 px move: \(x)")
        // Two quick drags: the second goes on where the first ended (it threw the fader to its default and died).
        x = 0.2
        for n in 1...2 {
            v.mouseDown(with: try Self.mouse(.leftMouseDown, v, CGPoint(x: 13, y: 100 - 100 * x), clicks: n))
            for i in 1...10 { v.mouseDragged(with: try Self.mouse(.leftMouseDragged, v, CGPoint(x: 13, y: 100 - 20 * Double(n) - Double(i)), clicks: n)) }
            v.mouseUp(with: try Self.mouse(.leftMouseUp, v, CGPoint(x: 13, y: 90 - 20 * Double(n)), clicks: n))
            if n == 1 { x = 0.4 }   // (somewhere else meanwhile)
        }
        #expect(abs(x - 0.5) < 1e-9, "the second drag: \(x)")
        // Catching the cap a little off its middle moves nothing; a press well beside it puts it there, the tempo's never.
        v.mouseDown(with: try Self.mouse(.leftMouseDown, v, CGPoint(x: 13, y: 45))); v.mouseUp(with: try Self.mouse(.leftMouseUp, v, CGPoint(x: 13, y: 45)))
        #expect(abs(x - 0.5) < 1e-9, "touching the cap moved it: \(x)")
        v.jumps = false
        v.mouseDown(with: try Self.mouse(.leftMouseDown, v, CGPoint(x: 13, y: 90))); v.mouseUp(with: try Self.mouse(.leftMouseUp, v, CGPoint(x: 13, y: 90)))
        #expect(abs(x - 0.5) < 1e-9, "a stray click moved the tempo: \(x)")
        v.jumps = true
        v.mouseDown(with: try Self.mouse(.leftMouseDown, v, CGPoint(x: 13, y: 90))); v.mouseUp(with: try Self.mouse(.leftMouseUp, v, CGPoint(x: 13, y: 90)))
        #expect(abs(x - 0.1) < 1e-9)
    }

    /// D95: a double click at the bottom of a level, or at the end of the crossfader, leaves it there.
    @Test func aDoubleClickNeverMakesAnythingLoud() throws {
        var x = 0.6
        @MainActor func double(_ v: NSView, _ p: CGPoint) throws {
            for n in 1...2 { v.mouseDown(with: try Self.mouse(.leftMouseDown, v, p, clicks: n)); v.mouseUp(with: try Self.mouse(.leftMouseUp, v, p, clicks: n)) }
        }
        let v = PerformLiveFaderView(frame: CGRect(x: 0, y: 0, width: 26, height: 100))
        v.get = { x }; v.set = { x = $0 }; v.defaultValue = 0.8; v.reset = .lowersOnly
        try double(v, CGPoint(x: 13, y: 99))
        #expect(x < 0.02, "beside the cap: it goes to the bottom and stays: \(x)")
        x = 0; try double(v, CGPoint(x: 13, y: 99))
        #expect(x == 0, "on the cap at the bottom: \(x)")
        x = 0.4; try double(v, CGPoint(x: 13, y: 60))
        #expect(x == 0.4, "never up: \(x)")
        x = 1; try double(v, CGPoint(x: 13, y: 1))
        #expect(x == 0.8, "down to its default: \(x)")
        let c = PerformLiveFaderView(frame: CGRect(x: 0, y: 0, width: 100, height: 26))
        c.vertical = false; c.get = { x }; c.set = { x = $0 }; c.defaultValue = 0.5; c.reset = .notFromEnds
        x = 0.5; try double(c, CGPoint(x: 1, y: 13)); #expect(x < 0.02, "one side: \(x)")
        try double(c, CGPoint(x: 1, y: 13)); #expect(x < 0.02, "again: \(x)")
        x = 0.3; try double(c, CGPoint(x: 30, y: 13)); #expect(x == 0.5, "on the cap: the middle: \(x)")
        let k = PerformKnobView(); k.frame = CGRect(x: 0, y: 0, width: 60, height: 60)
        k.configure(label: "t", get: { x }, set: { x = $0 }, defaultValue: 0.8, size: 40, color: .white, format: { "\($0)" })
        k.reset = .lowersOnly
        x = 0; try double(k, CGPoint(x: 20, y: 30)); #expect(x == 0, "master at 0: \(x)")
        x = 1; try double(k, CGPoint(x: 20, y: 30)); #expect(x == 0.8)
    }

    @Test func quickSecondGrabDoesntResetTheKnob() throws {
        let v = PerformKnobView(); v.frame = CGRect(x: 0, y: 0, width: 60, height: 60)
        var x = 0.2
        v.configure(label: "t", get: { x }, set: { x = $0 }, defaultValue: 0.5, size: 40, color: .white, format: { "\($0)" })
        for n in 1...2 {
            v.mouseDown(with: try Self.mouse(.leftMouseDown, v, CGPoint(x: 20, y: 30), clicks: n))
            v.mouseDragged(with: try Self.mouse(.leftMouseDragged, v, CGPoint(x: 20, y: 14), clicks: n))
            v.mouseUp(with: try Self.mouse(.leftMouseUp, v, CGPoint(x: 20, y: 14), clicks: n))
        }
        #expect(abs(x - 0.4) < 1e-9, "two quick drags of a tenth each: \(x)")
        for n in 1...2 {
            v.mouseDown(with: try Self.mouse(.leftMouseDown, v, CGPoint(x: 20, y: 30), clicks: n)); v.mouseUp(with: try Self.mouse(.leftMouseUp, v, CGPoint(x: 20, y: 30), clicks: n))
        }
        #expect(x == 0.5, "a double click resets: \(x)")
    }

    /// Any way a hand turns it: up or right raises, down or left lowers; caught by the dial's corner or the number too.
    @Test func knobTurnsUpwardsAndSideways() throws {
        let v = PerformKnobView(); v.frame = CGRect(x: 0, y: 0, width: 60, height: 60)
        let parent = NSView(frame: v.frame); parent.addSubview(v)
        var x = 0.5
        v.configure(label: "t", get: { x }, set: { x = $0 }, defaultValue: 0.5, size: 40, color: .white, format: { "\($0)" })
        for (dx, dy, want) in [(0.0, -16.0, 0.6), (16, 0, 0.6), (0, 16, 0.4), (-16, 0, 0.4), (8, -16, 0.6), (-14, -16, 0.6)] {
            x = 0.5
            v.mouseDown(with: try Self.mouse(.leftMouseDown, v, CGPoint(x: 30, y: 20)))
            #expect(x == 0.5, "the press moved it")
            v.mouseDragged(with: try Self.mouse(.leftMouseDragged, v, CGPoint(x: 30 + dx, y: 20 + dy)))
            v.mouseUp(with: try Self.mouse(.leftMouseUp, v, CGPoint(x: 30 + dx, y: 20 + dy)))
            #expect(abs(x - want) < 1e-9, "dragged by (\(dx), \(dy)): \(x), not \(want)")
        }
        for p in [CGPoint(x: 30, y: 20), CGPoint(x: 13, y: 3), CGPoint(x: 30, y: 50)] { #expect(v.hitTest(parent.convert(p, from: v)) === v, "can't be caught at \(p)") }
    }

    /// The pointer stops at the edge of the screen; the knob goes on turning. And a late report from the engine doesn't pull it back.
    @Test func knobGoesOnAtTheScreensEdge() throws {
        let v = PerformKnobView(); v.frame = CGRect(x: 0, y: 0, width: 60, height: 60)
        var sent = 0.2
        v.configure(label: "t", get: { 0.2 }, set: { sent = $0 }, defaultValue: 0.5, size: 40, color: .white, format: { "\($0)" })
        func drag(_ y: CGFloat, _ dy: Double) throws {
            let e = try Self.mouse(.leftMouseDragged, v, CGPoint(x: 30, y: y))
            let c = try #require(e.cgEvent?.copy()); c.setDoubleValueField(.mouseEventDeltaY, value: dy)
            let real = try #require(NSEvent(cgEvent: c))
            let read = Double(real.deltaY)
            try #require(abs(read - dy) < 1e-6, "\(read)")
            var r = PerformReach(); r.begin(real)
            #expect(r.travel(real) == -dy)
        }
        try drag(4, -16)
        v.mouseDown(with: try Self.mouse(.leftMouseDown, v, CGPoint(x: 30, y: 20)))
        v.mouseDragged(with: try Self.mouse(.leftMouseDragged, v, CGPoint(x: 30, y: 4)))
        #expect(abs(sent - 0.3) < 1e-9)
        #expect(v.accessibilityValue() as? String == "\(sent)", "the dial follows the hand, not the engine's last report")
        v.mouseUp(with: try Self.mouse(.leftMouseUp, v, CGPoint(x: 30, y: 4)))
        #expect(v.accessibilityValue() as? String == "0.2")
    }

    /// The whole way a real drag goes: events posted to the app, through the window, to every knob in the mixer, with
    /// decks playing. (The tests above call the knob itself: they passed while a drag in the app died after a few points.)
    @Test(arguments: [2, 4, 6]) func everyKnobFollowsAWholeDrag(_ decks: Int) async throws {
        try await Self.onScreen { h, app, m in
            app.router.go(.perform); h.pump(0.8)
            try await PerformLayoutTests.load(decks)
            m.setDeckCount(decks); h.pump(1)
            defer { for d in 0..<decks where m.decks[d].playing { m.togglePlay(d) }; m.deckCount = 2 }
            for d in 0..<2 where !m.decks[d].playing { m.togglePlay(d) }
            let root = try #require(h.window.contentView)
            let knobs = Self.find(root, PerformKnobView.self).filter { !$0.isHiddenOrVeiled && $0.knobEnabled && $0.visibleRect.height > 10 }
            #expect(knobs.count >= 5 * decks)
            let w = h.window, high = root.bounds.height
            func ev(_ t: NSEvent.EventType, _ p: CGPoint) throws -> NSEvent {
                try #require(NSEvent.mouseEvent(with: t, location: NSPoint(x: p.x, y: high - p.y), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                                windowNumber: w.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
            }
            let real = PerformHold.buttonDown
            defer { PerformHold.buttonDown = real }
            for k in knobs {
                if [PerfS.master, PerfS.phones].contains(k.accessibilityLabel() ?? "") { continue }   // (kept silent in tests)
                let name = k.accessibilityLabel() ?? "?", box = k.convert(k.bounds, to: nil)
                let p = CGPoint(x: box.midX, y: high - box.midY)
                #expect(w.contentView?.hitTest(w.contentView?.superview?.convert(NSPoint(x: p.x, y: high - p.y), from: nil) ?? .zero) === k, "\(name): something lies over it")
                var up: NSView? = k
                while let v = up { if !v.gestureRecognizers.isEmpty { print("[knobdrag] recognizers on \(type(of: v)): \(v.gestureRecognizers)") }; up = v.superview }
                // Once with the knob holding the mouse, once event by event through the window.
                for holds in [true, false] {
                    let was = k.shownValue, way: CGFloat = was > 0.5 ? 60 : -60   // up or down, drifting left like a hand does
                    let path = (1...20).map { CGPoint(x: p.x - 12 * CGFloat($0) / 20, y: p.y + way * CGFloat($0) / 20) }
                    PerformHold.buttonDown = { holds }
                    if holds {
                        for q in path { NSApp.postEvent(try ev(.leftMouseDragged, q), atStart: false) }
                        NSApp.postEvent(try ev(.leftMouseUp, path[19]), atStart: false)
                        w.sendEvent(try ev(.leftMouseDown, p))
                    } else {
                        w.sendEvent(try ev(.leftMouseDown, p))
                        for q in path { w.sendEvent(try ev(.leftMouseDragged, q)); h.pump(0.012) }
                        w.sendEvent(try ev(.leftMouseUp, path[19]))
                    }
                    let moved = abs(k.shownValue - was)
                    print("[knobdrag] \(decks) decks, \(name), \(holds ? "held" : "by event"): \(was) moved \(moved)")
                    #expect(abs(moved - 0.375) < 0.02, "\(decks) decks, \(name), holds \(holds): a 60 pt drag turned it by \(moved)")
                    #expect(!k.isHeld, "\(name): still held after the release")
                    h.pump(0.02)
                }
            }
        }
    }

    @Test func shiftMidDragDoesntJumpTheKnob() throws {
        let v = PerformKnobView()
        v.frame = CGRect(x: 0, y: 0, width: 60, height: 60)
        var x = 0.5
        v.configure(label: "t", get: { x }, set: { x = $0 }, defaultValue: 0.5, size: 40, color: .white, format: { "\($0)" })
        v.mouseDown(with: try Self.mouse(.leftMouseDown, v, CGPoint(x: 20, y: 20)))
        v.mouseDragged(with: try Self.mouse(.leftMouseDragged, v, CGPoint(x: 20, y: -28)))
        let at = x
        #expect(abs(at - 0.5) > 0.2)
        v.mouseDragged(with: try Self.mouse(.leftMouseDragged, v, CGPoint(x: 20, y: -29), mods: .shift))
        #expect(abs(x - at) < 0.02, "Shift threw the knob from \(at) to \(x)")
    }

    @Test func slowScrollLeavesTheCentre() {
        var x = 0.5, s = PerformScrollTravel()
        func set(_ v: Double) { x = abs(v - 0.5) < 0.012 ? 0.5 : v }   // the EQ's detent (setEQ)
        for i in 0..<20 { set(s.next(from: x, by: 1.0 / 300, time: 10 + Double(i) * 0.03)) }
        #expect(abs(x - 0.5 - 20.0 / 300) < 1e-6, "stuck in the detent at \(x)")
        x = 0.1   // a controller moved it
        #expect(abs(s.next(from: x, by: 0.01, time: 10.7) - 0.11) < 1e-9)
    }

    // MARK: recording

    @Test func closingTheRecordingsListStopsTheFastPoll() {
        let r = RecModel.shared
        r.wantFast(seconds: 3600)
        #expect(r.wantsFast)
        r.stopFast()
        #expect(!r.wantsFast, "polled for an hour after the list closed")
    }

    @Test func stoppingTheAudioEndsARecordingOutLoud() async throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("swperf-rec-\(UUID().uuidString)")
        let old = ProcessInfo.processInfo.environment["SUMMIT_RECORDINGS_DIR"]
        setenv("SUMMIT_RECORDINGS_DIR", dir.path, 1)
        defer { if let old { setenv("SUMMIT_RECORDINGS_DIR", old, 1) } else { unsetenv("SUMMIT_RECORDINGS_DIR") }; try? FileManager.default.removeItem(at: dir) }
        try await Self.onScreen { h, app, m in
            guard RecModel.folder.path == dir.path else { Issue.record("not the test folder"); return }
            let r = RecModel.shared
            r.toasts = app.toasts
            r.start()
            for _ in 0..<40 where !r.isRecording { try await Task.sleep(for: .milliseconds(50)) }
            #expect(r.isRecording)
            let head = try #require(Self.find(h.window.contentView, PKHeaderView.self).first)
            head.audioPressed()
            #expect(head.stopArmed && m.audioOn, "one press ended the audio under a recording")
            h.pump(0.2)
            head.audioPressed()
            #expect(!m.audioOn)
            #expect(app.toasts.current?.message == PerfS.audioStoppedRec && app.toasts.current?.actionTitle != nil, "Undo went missing")
            for _ in 0..<100 where r.isRecording || r.recordings.isEmpty { try await Task.sleep(for: .milliseconds(50)) }
            #expect(r.recordings.first?.complete == true, "the file wasn't finished and listed")
            m.startAudio(); try await Task.sleep(for: .milliseconds(300))
        }
    }

    @Test func metronomeClicksPastNinetySeconds() async throws {
        GridEditorAudition.offlineForTests = false   // what an earlier test may have left: still no audio hardware here
        guard GridEditorAudition.offline else { Issue.record("would open the real output"); return }
        let a = GridEditorAudition()
        a.play(path: TestAudio.wav(seconds: 150, bpm: 120), from: 0, beats: (0..<300).map { GEBeat(t: Double($0) / 2, b: $0 % 4 + 1) }, metronome: true)
        defer { a.stop() }
        let e = try #require(a.engine)
        let buf = try #require(AVAudioPCMBuffer(pcmFormat: e.manualRenderingFormat, frameCapacity: 4096))
        var done = 0.0
        while done < 95 {
            for _ in 0..<50 { _ = try e.renderOffline(4096, to: buf); done += 4096 / e.manualRenderingFormat.sampleRate }
            try await Task.sleep(for: .milliseconds(5))
        }
        #expect(a.clicksTo >= 120, "clicks only up to \(a.clicksTo) s")
    }

    // MARK: the mouse on a playing deck's waveform

    static func wave(_ h: UIHost, _ d: Int) throws -> PerformWaveView {
        try #require(find(h.window.contentView, PerformWaveView.self).first { $0.kind == .zoom && $0.deck == d })
    }

    @Test func holdingTheWaveformHoldsTheMusic() async throws {
        let real = PerformWaveGrab.buttonDown
        defer { PerformWaveGrab.buttonDown = real }
        PerformWaveGrab.buttonDown = { true }
        try await Self.onScreen { h, _, m in
            let e = try #require(m.engine)
            let v = try Self.wave(h, 0)
            func pos() -> Double { e.snapshot().deck(0).position }
            func held() -> Bool { e.snapshot().deck(0).scratching }
            m.jump(0, to: 20); h.pump(0.2)
            m.togglePlay(0); h.pump(0.4)
            #expect(m.decks[0].playing)
            let mid = CGPoint(x: v.bounds.midX, y: v.bounds.midY)
            // press and hold without moving
            v.mouseDown(with: try Self.mouse(.leftMouseDown, v, mid)); h.pump(0.6)
            #expect(held(), "holding still didn't take the platter")
            let a = pos(); h.pump(1)
            #expect(abs(pos() - a) < 0.02, "the music ran on under a still hand: \(pos() - a) s")
            // drag a quarter of the lane to the right: the music goes back by that much, and stays there
            let dx = (v.bounds.width / 4).rounded()
            for i in 1...10 { v.mouseDragged(with: try Self.mouse(.leftMouseDragged, v, CGPoint(x: mid.x + dx * CGFloat(i) / 10, y: mid.y))); h.pump(0.03) }
            h.pump(0.6)
            let want = Double(dx) * PerformWaveZoom.seconds / Double(v.bounds.width)
            #expect(abs((a - pos()) - want) < 0.05, "moved \(a - pos()) s for \(want) s of waveform")
            let b = pos()
            v.mouseUp(with: try Self.mouse(.leftMouseUp, v, CGPoint(x: mid.x + dx, y: mid.y))); h.pump(1)
            #expect(!held() && m.decks[0].playing && pos() > b + 0.5, "it didn't play on from there")
            #expect(pos() < b + 1.5, "letting go jumped")
            // a quick click still jumps (to where it was clicked), no touch
            let c = pos()
            v.mouseDown(with: try Self.mouse(.leftMouseDown, v, mid))
            v.mouseUp(with: try Self.mouse(.leftMouseUp, v, CGPoint(x: v.bounds.width - 4, y: mid.y))); h.pump(0.2)
            #expect(pos() > c + PerformWaveZoom.seconds / 4 && !held())
        }
    }

    @Test func aLostMouseUpNeverLeavesTheDeckHeld() async throws {
        let real = PerformWaveGrab.buttonDown
        defer { PerformWaveGrab.buttonDown = real }
        try await Self.onScreen { h, _, m in
            let e = try #require(m.engine)
            let v = try Self.wave(h, 0)
            func held() -> Bool { e.snapshot().deck(0).scratching }
            m.jump(0, to: 5); h.pump(0.2); m.togglePlay(0); h.pump(0.4)
            let mid = CGPoint(x: v.bounds.midX, y: v.bounds.midY)
            let esc = try #require(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                                    windowNumber: h.window.windowNumber, context: nil, characters: "\u{1b}", charactersIgnoringModifiers: "\u{1b}",
                                                    isARepeat: false, keyCode: 53))
            let nc = NotificationCenter.default
            let ways: [(String, () -> Void)] = [
                ("window loses focus", { nc.post(name: NSWindow.didResignKeyNotification, object: h.window) }),
                ("app switch", { nc.post(name: NSApplication.didResignActiveNotification, object: NSApp) }),
                ("Esc", { NSApp.sendEvent(esc) }),
                ("no mouse-up", { PerformWaveGrab.buttonDown = { false } }),
                ("screen hidden", { v.isHidden = true }),
            ]
            for (name, lose) in ways {
                PerformWaveGrab.buttonDown = { true }
                v.mouseDown(with: try Self.mouse(.leftMouseDown, v, mid)); h.pump(0.5)
                #expect(held(), "\(name): not held to begin with")
                lose(); h.pump(0.4)
                #expect(!held() && m.decks[0].playing, "\(name): the deck stayed held")
                v.isHidden = false
                let p = e.snapshot().deck(0).position
                v.mouseDragged(with: try Self.mouse(.leftMouseDragged, v, CGPoint(x: mid.x + 200, y: mid.y))); h.pump(0.3)
                #expect(!held() && e.snapshot().deck(0).position > p, "\(name): the rest of the drag still moved it")
                v.mouseUp(with: try Self.mouse(.leftMouseUp, v, mid)); h.pump(0.2)
                #expect(e.snapshot().deck(0).position > p, "\(name): the late mouse-up jumped")
            }
        }
    }

    // MARK: Rec, sections, text

    @Test func oneClickNeverEndsARecording() async throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("swperf-rec-\(UUID().uuidString)")
        let old = ProcessInfo.processInfo.environment["SUMMIT_RECORDINGS_DIR"]
        setenv("SUMMIT_RECORDINGS_DIR", dir.path, 1)
        defer { if let old { setenv("SUMMIT_RECORDINGS_DIR", old, 1) } else { unsetenv("SUMMIT_RECORDINGS_DIR") }; try? FileManager.default.removeItem(at: dir) }
        try await Self.onScreen { h, app, m in
            guard RecModel.folder.path == dir.path else { Issue.record("not the test folder"); return }
            let r = RecModel.shared
            r.toasts = app.toasts
            r.toggle()
            for _ in 0..<40 where !r.isRecording { try await Task.sleep(for: .milliseconds(50)) }
            #expect(r.isRecording, "starting takes one click")
            h.pump(0.5); Self.shot(h, "rec-running")
            let head = try #require(Self.find(h.window.contentView, PKHeaderView.self).first)
            #expect(head.recSize != nil && head.recFrames.rec.size == head.recSize && head.recFrames.rec.maxX + 8 <= head.recFrames.decks.minX,
                    "the record controls overlap: \(head.recFrames) for \(String(describing: head.recSize))")
            let t = ProcessInfo.processInfo.systemUptime
            r.toggle(now: t); h.pump(0.3); Self.shot(h, "rec-asks")
            #expect(r.isRecording && r.stopArmed, "one click ended the recording")
            r.toggle(now: t + 0.12); try await Task.sleep(for: .milliseconds(300))
            #expect(r.isRecording, "a double-click ended the recording")
            for _ in 0..<70 where r.stopArmed { try await Task.sleep(for: .milliseconds(50)) }
            #expect(!r.stopArmed, "the question never went away")
            r.toggle(now: t + 10); r.toggle(now: t + 11)
            for _ in 0..<100 where r.isRecording { try await Task.sleep(for: .milliseconds(50)) }
            #expect(!r.isRecording && !r.stopArmed, "the second click didn't stop it")
        }
    }

    @Test func newSectionsReachALoadedDeckWithoutAReload() async throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("swperf-sec-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: dir) }
        let music = dir.appendingPathComponent("music")
        try FileManager.default.createDirectory(at: music, withIntermediateDirectories: true)
        try FileManager.default.copyItem(atPath: TestAudio.wav(), toPath: music.appendingPathComponent("t.wav").path)
        let core = try SummitCore(path: dir.appendingPathComponent("core.db").path)
        _ = try core.addWatchFolder(path: music.path)
        try core.scan(force: true)
        for _ in 0..<100 where (try? core.tracks())?.isEmpty != false { try await Task.sleep(for: .milliseconds(50)) }
        let t = try #require(try core.tracks().first)
        try await Self.onScreen { h, _, m in
            let e = try #require(m.engine)
            try await m.loadFileForTesting(TestAudio.wav(), deck: 0, id: t.uid); h.pump(0.3)
            _ = PerformSectionStore.shared.timeline(deck: 0, uid: t.uid, gen: 1, core: core)
            for _ in 0..<40 where PerformSectionStore.shared.byUID[t.uid] == nil { try await Task.sleep(for: .milliseconds(25)) }
            #expect(PerformSectionStore.shared.byUID[t.uid]?.sections.isEmpty == true, "nothing analyzed yet")
            m.jump(0, to: 10); h.pump(0.2)
            m.togglePlay(0); h.pump(0.3); m.loop(0, beats: 4); h.pump(0.3)
            let a = e.snapshot().deck(0)
            _ = try core.callRaw("analysis.run_now", "{\"id\": \(t.id), \"kinds\": [\"beatgrid\", \"structure\"]}")
            let t0 = CACurrentMediaTime()
            m.analysisChanged(core: core)
            for _ in 0..<80 where PerformSectionStore.shared.byUID[t.uid]?.sections.isEmpty != false { try await Task.sleep(for: .milliseconds(25)) }
            print(String(format: "sections on the deck %.0f ms after the analysis", (CACurrentMediaTime() - t0) * 1000))
            #expect(PerformSectionStore.shared.byUID[t.uid]?.sections.isEmpty == false, "the deck kept the old sections")
            let b = e.snapshot().deck(0)
            #expect(b.loadGen == a.loadGen && b.isPlaying && b.beatOffset == a.beatOffset && b.bpm == a.bpm)
            #expect(m.decks[0].loopBeats == 4 && !m.canTakeGrid(0), "a playing, looping deck keeps its grid")
            m.loop(0, beats: 4); h.pump(0.2)
            m.togglePlay(0); h.pump(0.3)
            #expect(m.canTakeGrid(0), "a deck standing still takes the new grid")
            try await m.loadFileForTesting(TestAudio.wav(), deck: 0, id: "t0"); h.pump(0.2)
        }
    }

    /// The engine applies a pad press in its next audio block; the pad has to show it well within 100 ms.
    @Test func stemPadsLightPromptly() async throws {
        try await Self.onScreen { h, _, m in
            let s = PerformStemsModel.shared
            let calls = s.shownCalls; h.pump(1)
            #expect(s.shownCalls - calls < 4, "the row's observation fires itself: \(s.shownCalls - calls) times in 1 s")
            guard !s.autoPrepare else { Issue.record("would separate stems"); return }
            let gen = try #require(m.engine).snapshot().deck(0).loadGen
            s.deckLoaded(0, path: TestAudio.wav(), gen: gen)   // what a real load does; nothing else asks for the row's state
            defer { s.deckEjected(0) }
            try await Task.sleep(for: .milliseconds(400)); h.pump(0.1)
            var ms: [Double] = []
            for i in 0..<12 {
                try await Task.sleep(for: .milliseconds(300 + i * 23))   // anywhere in the 250 ms poll
                let was = s.deck[0].on[0], t0 = CACurrentMediaTime()
                s.toggle(0, .vocals)
                while s.deck[0].on[0] == was, CACurrentMediaTime() - t0 < 1 { try await Task.sleep(for: .milliseconds(2)) }
                ms.append((CACurrentMediaTime() - t0) * 1000)
            }
            print(String(format: "stem pad lights after %.0f ms on average, %.0f ms at worst", ms.reduce(0, +) / Double(ms.count), ms.max()!))
            #expect(ms.max()! < 120, "\(ms.map { Int($0) }) ms")
        }
    }

    /// UILint failed on this label only when the render time happened to have the wrong three digits.
    @Test func renderTimeFitsWhateverTheDigits() {
        let f = NSTextField(labelWithString: "")
        f.font = LightRenderMicrosLabel.font
        let worst = (0..<1000).map { n -> (Int, CGFloat) in f.stringValue = "\(n) µs"; return (n, f.cell!.cellSize.width) }.max { $0.1 < $1.1 }!
        print("widest render time: \(worst.0) µs, \(worst.1) pt of \(LightRenderMicrosLabel.width)")
        #expect(worst.1 <= LightRenderMicrosLabel.width)
    }

    @Test func smallTextIsReadable() {
        let bg = PKContrast.rgb(PKColor.bg)
        for (n, c) in [("faint", PKColor.faint), ("muted", PKColor.muted), ("text", PKColor.text)] {
            let r = PKContrast.ratio(PKContrast.rgb(c), bg)
            print(String(format: "%@ on the background %.2f:1", n, r))
            #expect(r >= 4.5, "\(n) \(r)")
        }
        #expect(PKContrast.ratio(PKContrast.rgb(PKColor.muted), bg) > PKContrast.ratio(PKContrast.rgb(PKColor.faint), bg) + 1.5, "the hierarchy is gone")
        for (n, g, a) in [("match", NSColor(Tokens.green), 0.07), ("shift", PerformShiftColor.ns, 0.08), ("selected", NSTokens.sign, 0.24)] {
            let r = PKContrast.ratio(PKContrast.rgb(PKColor.muted), PKContrast.over(g, a))
            print(String(format: "muted on a %@ row %.2f:1", n, r))
            #expect(r >= 4.5, "\(n) row \(r)")
        }
        for i in 0..<8 {
            let c = NSColor(Color(hex: UInt32(GridEditorModel.slotColor(i).dropFirst(), radix: 16)!))
            let r = PKContrast.ratio(PKContrast.rgb(PKContrast.on(c, alpha: 0.82)), PKContrast.over(c, 0.82))
            print(String(format: "pad %d %.2f:1", i + 1, r))
            #expect(r >= 4.5, "pad \(i + 1) \(r)")
        }
        for k in ["intro", "build", "drop", "break", "outro", "verse", "chorus", "groove"] {
            let r = PKContrast.ratio(PKContrast.rgb(PerformSectionCountdown.color(k)), bg)
            print(String(format: "%@ %.2f:1", k, r))
            #expect(r >= 4.5, "\(k) \(r)")
        }
    }

    // MARK: states to look at

    @Test func playedTickAndStopQuestion() async throws {
        try await Self.onScreen { h, _, m in
            let pane = try #require(PerformBrowserPaneView.current)
            pane.state.source = .all; h.pump(0.4)
            let ids = Array(pane.shownRowIDs[2...4])
            for _ in 0..<10 { PerformPlayed.shared.tick(ids, seconds: 4) }
            defer { PerformPlayed.shared.forgetAll() }
            m.togglePlay(0)
            h.pump(0.4)
            Self.shot(h, "stop-before")
            let head = try #require(Self.find(h.window.contentView, PKHeaderView.self).first)
            head.audioPressed(); h.pump(0.4)
            #expect(PerformPlayed.shared.tip(ids[0]) != nil)
            let bad = h.truncated(prefix: "perform.")
            #expect(bad.isEmpty, "\(bad)")
            Self.shot(h, "played-and-stop-question")
        }
    }

    // MARK: cost (optimized build: scripts/uiqa.sh --optimized)

    @Test func sectionLabelsCostNothingWithFourDecks() async throws {
        try await SharedStateGate.run {
            try await PerformLayoutTests.withDefaults {
                UIQAEnv.setUp()
                let m = PerformModel.shared
                m.deckCount = 4
                defer { for d in 0..<4 where m.decks[d].playing { m.togglePlay(d) }; m.deckCount = 2 }
                try await PerformLayoutTests.load(4)
                let app = AppModel(route: Route(.perform), snapshot: true)
                app.library.apply(try UIQALibrary.payload())
                let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
                defer { h.close() }
                h.pump(1)
                for d in 0..<4 { m.jump(d, to: 1); PerformSectionStore.shared.store("t\(d)", Self.sections()); m.send(.play(deck: d)) }
                h.pump(1)
                let decks = Self.find(h.window.contentView, PKDeckView.self).filter { !$0.isHidden }
                #expect(decks.count == 4 && decks.allSatisfy { $0.ribbon.count == 11 && !$0.countdown.current.isEmpty })
                func cpu() -> Double { var t = timespec(); clock_gettime(CLOCK_THREAD_CPUTIME_ID, &t); return Double(t.tv_sec) + Double(t.tv_nsec) / 1e9 }
                /// "Before" = the labels and strips out of the screen and the frame loop, as the code was.
                @MainActor func show(_ on: Bool) {
                    for k in decks {
                        if on { k.addSubview(k.section); k.addSubview(k.ribbon) } else { k.section.removeFromSuperview(); k.ribbon.removeFromSuperview() }
                    }
                }
                var frame: [Bool: [Double]] = [false: [], true: []], load: [Bool: [Double]] = [false: [], true: []]
                for block in 0..<16 {
                    let on = block % 2 == 1
                    show(on); h.pump(0.15)
                    let c0 = cpu(), n = 120
                    var next = CACurrentMediaTime()
                    let w0 = next
                    for _ in 0..<n {
                        next += 1.0 / 120
                        let a = cpu()
                        m.renderSinks()
                        frame[on]!.append((cpu() - a) * 1000)
                        WaveFrameBudgetTests.runLoop(until: next)
                    }
                    load[on]!.append(100 * (cpu() - c0) / (CACurrentMediaTime() - w0))
                }
                show(true)
                let off = frame[false]!, on = frame[true]!
                let mean = { (v: [Double]) in v.reduce(0, +) / Double(v.count) }
                print("[swperf-cost] frame main CPU before: mean \(String(format: "%.3f", mean(off))) \(WaveFrameBudgetTests.fmt(off))")
                print("[swperf-cost] frame main CPU after:  mean \(String(format: "%.3f", mean(on))) \(WaveFrameBudgetTests.fmt(on))")
                print("[swperf-cost] main thread before \(load[false]!.map { String(format: "%.1f", $0) }) after \(load[true]!.map { String(format: "%.1f", $0) }) %")
                #expect(mean(on) - mean(off) < 0.15, "the section countdown and strip cost \(mean(on) - mean(off)) ms a frame")
            }
        }
    }

    // MARK: rules

    @Test func countdownCountsBarsThenBeatsAndIsCheap() {
        let t = PerformSectionTimeline([.init(start: 0, end: 16, kind: "intro"), .init(start: 16, end: 32, kind: "break"),
                                        .init(start: 32, end: 48, kind: "break"), .init(start: 48, end: 80, kind: "drop")])
        #expect(t.sections.count == 3, "neighbours of one kind are one section")
        let c = PerformSectionCountdown(); c.timeline = t
        #expect(c.text(at: 32, bpm: 120).0 == "BREAK · DROP in 8 bars")
        #expect(c.text(at: 46.5, bpm: 120).0 == "BREAK · DROP in 3 beats")
        #expect(c.text(at: 47.6, bpm: 120).0 == "BREAK · DROP in 1 beat")
        #expect(c.text(at: 48, bpm: 120).0 == "DROP · ends in 16 bars")
        #expect(c.text(at: .nan, bpm: 120).0.isEmpty && c.text(at: 10, bpm: nil).0.isEmpty)

        // 32 s at 120 Hz: a string a bar (and a beat in the last bar), not a string a frame.
        let run = PerformSectionCountdown(); run.timeline = t
        let t0 = CFAbsoluteTimeGetCurrent()
        for f in 0..<3840 { _ = run.text(at: 16 + Double(f) / 120, bpm: 120) }
        let us = (CFAbsoluteTimeGetCurrent() - t0) / 3840 * 1e6
        print("[swperf] countdown \(String(format: "%.2f", us)) us a frame, \(run.builds) strings in 3840 frames")
        #expect(run.builds <= 20)
        #expect(us < 20)
    }

    @Test func nextRanksFeelingThenGrooveThenTempo() throws {
        let cats = [TagCategory(id: 1, name: "Sound"), TagCategory(id: 2, name: "Groove"), TagCategory(id: 3, name: "Genre")]
        let info = [10: TagInfo(id: 10, category: 1, name: "Blue"), 20: TagInfo(id: 20, category: 2, name: "Driving"), 30: TagInfo(id: 30, category: 3, name: "House")]
        let snap = TagSnapshot(confirmed: ["t0": [10, 20, 30], "t1": [20], "t2": [10], "t3": [30], "t4": [10, 20], "t5": [10, 20]], byID: info, categories: cats)
        let ts = try UIQALibrary.payload().tracks
        let q = PerformNextQuery(refID: "t0", refTitle: "", match: nil, tags: snap, partners: ["t9"], skip: ["t5"])
        // Paired, both, feeling, groove. Genre alone (t3), untagged tracks, the track itself and a played one stay out.
        #expect(PerformNextRank.rank(ts, q).map(\.id) == ["t9", "t4", "t2", "t1"])
    }

    @Test func playedAfterThirtySecondsHeard() {
        var now = 1000.0
        let p = PerformPlayed(persists: false, clock: { now })
        for _ in 0..<116 { p.tick(["a"], seconds: 0.25) }
        #expect(p.at.isEmpty, "29 s is a preview")
        for _ in 0..<4 { p.tick(["a"], seconds: 0.25) }
        p.tick(["b"], seconds: 4000)   // the Mac slept
        #expect(Set(p.at.keys) == ["a"])
        now = 2000
        p.forget(["a"])
        #expect(p.at.isEmpty)
    }

    @Test func fxFreeTimeKeepsTheBeatLength() {
        var s = FXUnitState.off   // off: the engine reports 0 ms
        #expect(PerformFXModel.freeMs(s, heard: 124) == 250, "1/2 beat at the unit's 120 BPM")
        s.bpm = 0
        #expect(PerformFXModel.freeMs(s, heard: 125) == 240)
        s.time_ms = 333.4
        #expect(PerformFXModel.freeMs(s, heard: 125) == 333)
        #expect(!PerformFXS.clock(120, 0, false).contains("no beat grid"))
    }
}
}
