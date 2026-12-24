import AppKit
import Foundation
import PerformEngine
import QuartzCore
import SummitKit
import SummitUI
import Testing
@testable import Summit

/// [r37] The mouse on Perform, through the window: events posted to the app and sent to the window with decks playing, never
/// a call of a view's own method (such tests passed while a drag in the app died).
extension UIQA {
@MainActor @Suite(.serialized) struct PerformDragTests {
    /// A hand in one window: presses, drags and releases at window points (y down).
    @MainActor struct Hand {
        let h: UIHost
        var w: NSWindow { h.window }
        func event(_ t: NSEvent.EventType, _ p: CGPoint, clicks: Int = 1, mods: NSEvent.ModifierFlags = []) -> NSEvent {
            NSEvent.mouseEvent(with: t, location: NSPoint(x: p.x, y: h.host.bounds.height - p.y), modifierFlags: mods, timestamp: ProcessInfo.processInfo.systemUptime,
                               windowNumber: w.windowNumber, context: nil, eventNumber: 1, clickCount: clicks, pressure: 1)!
        }
        func key(_ c: String, _ code: UInt16, _ t: NSEvent.EventType = .keyDown) -> NSEvent {
            NSEvent.keyEvent(with: t, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: w.windowNumber,
                             context: nil, characters: c, charactersIgnoringModifiers: c, isARepeat: false, keyCode: code)!
        }
        /// Press at the first point and go through the others, letting the app run in between.
        func drag(_ ps: [CGPoint], clicks: Int = 1, mods: NSEvent.ModifierFlags = [], step: Double = 0.008) {
            w.sendEvent(event(.leftMouseDown, ps[0], clicks: clicks, mods: mods))
            for p in ps.dropFirst() { w.sendEvent(event(.leftMouseDragged, p, clicks: clicks, mods: mods)); h.pump(step) }
            w.sendEvent(event(.leftMouseUp, ps[ps.count - 1], clicks: clicks, mods: mods))
        }
        /// The same with the control holding the mouse, as in the app: a timer plays the hand while the press is held.
        func hold(_ ps: [CGPoint], clicks: Int = 1, step: Double = 0.008, between: @escaping (Int) -> Void = { _ in }) {
            var down = true, i = 0
            let real = PerformHold.buttonDown
            PerformHold.buttonDown = { down }
            defer { PerformHold.buttonDown = real }
            let t = Timer(timeInterval: step, repeats: true) { t in
                MainActor.assumeIsolated {
                    i += 1
                    if i < ps.count { NSApp.postEvent(event(.leftMouseDragged, ps[i], clicks: clicks), atStart: false); between(i) }
                    else { t.invalidate(); down = false; NSApp.postEvent(event(.leftMouseUp, ps[ps.count - 1], clicks: clicks), atStart: false) }
                }
            }
            RunLoop.main.add(t, forMode: .common)
            w.sendEvent(event(.leftMouseDown, ps[0], clicks: clicks))
            t.invalidate()
        }
        func click(_ p: CGPoint, clicks: Int = 1) { w.sendEvent(event(.leftMouseDown, p, clicks: clicks)); w.sendEvent(event(.leftMouseUp, p, clicks: clicks)) }
        func middle(_ v: NSView) -> CGPoint { let b = v.convert(v.bounds, to: nil); return CGPoint(x: b.midX, y: h.host.bounds.height - b.midY) }
        /// The view a press at `p` reaches.
        func hit(_ p: CGPoint) -> NSView? {
            let q = NSPoint(x: p.x, y: h.host.bounds.height - p.y)
            return h.host.hitTest(h.host.superview?.convert(q, from: nil) ?? q)
        }
    }

    static func line(_ a: CGPoint, _ d: CGVector, _ n: Int = 20) -> [CGPoint] { (0...n).map { CGPoint(x: a.x + d.dx * CGFloat($0) / CGFloat(n), y: a.y + d.dy * CGFloat($0) / CGFloat(n)) } }
    static func shown<T: NSView>(_ h: UIHost, _ t: T.Type) -> [T] {
        PerformSetTests.find(h.window.contentView, t).filter { !$0.isHiddenOrVeiled && $0.visibleRect.height > 8 && $0.alphaValue > 0.3 }
    }
    static func perform(_ decks: Int, playing: Int = 2, _ body: (UIHost, Hand, PerformModel) async throws -> Void) async throws {
        try await PerformSetTests.onScreen { h, app, m in
            app.router.go(.perform); h.pump(0.5)
            try await PerformLayoutTests.load(decks)
            m.setDeckCount(decks); h.pump(0.8)
            defer { for d in 0..<decks where m.decks[d].playing { m.togglePlay(d) }; m.deckCount = 2 }
            for d in 0..<playing where !m.decks[d].playing { m.togglePlay(d) }
            h.pump(0.3)
            try await body(h, Hand(h: h), m)
        }
    }

    /// Deck A's FILTER knob: the one that follows it (the first in the view tree can be another deck's).
    static func filterKnob(_ h: UIHost, _ m: PerformModel) -> PerformKnobView? {
        let was = m.decks[0].filter
        m.setFilter(0, 0.83); h.pump(0.05)
        defer { m.setFilter(0, was); h.pump(0.05) }
        return shown(h, PerformKnobView.self).first { $0.accessibilityLabel() == PerfS.filter && abs($0.shownValue - 0.83) < 0.005 }
    }

    @Test(arguments: [2, 4, 6]) func everyFaderFollowsAWholeDrag(_ decks: Int) async throws {
        try await Self.perform(decks) { h, hand, m in
            let faders = Self.shown(h, PerformLiveFaderView.self)
            #expect(faders.count >= 2 * decks + 1, "\(faders.count) faders for \(decks) decks")
            for f in faders {
                let len = f.vertical ? f.bounds.height : f.bounds.width, by = Double(len * 0.3)
                @MainActor func frac() -> Double { (f.get() - f.range.lowerBound) / (f.range.upperBound - f.range.lowerBound) }
                for holds in [true, false] {
                    let was = frac(), up = was < 0.5
                    // the cap, caught a little off its middle
                    let cap = f.convert(f.vertical ? CGPoint(x: f.bounds.midX + 3, y: (1 - was) * f.bounds.height + 3) : CGPoint(x: was * f.bounds.width + 3, y: f.bounds.midY), to: nil)
                    let p = CGPoint(x: cap.x, y: h.host.bounds.height - cap.y)
                    guard hand.hit(p) === f else { if holds { print("[faderdrag] the cap's edge isn't reachable: \(f.frame)") }; continue }
                    let d = f.vertical ? CGVector(dx: 6, dy: up ? -by : by) : CGVector(dx: up ? by : -by, dy: 5)
                    if holds { hand.hold(Self.line(p, d)) } else { hand.drag(Self.line(p, d)) }
                    let moved = frac() - was
                    #expect(abs(abs(moved) - 0.3) < 0.02 && (moved > 0) == up, "\(decks) decks, fader \(f.accessibilityLabel() ?? "") \(f.frame), holds \(holds): moved \(moved) from \(was)")
                }
            }
        }
    }

    /// Straight, slanted, in a curve, in many small pulls, quickly caught again: the knob goes all the way with the hand.
    @Test func aKnobGoesAlongWithAnyHand() async throws {
        try await Self.perform(4) { h, hand, m in
            let k = try #require(Self.filterKnob(h, m))
            let p = hand.middle(k)
            @MainActor func at(_ x: Double) { m.setFilter(0, x); h.pump(0.02) }
            at(0.5); hand.hold(Self.line(p, CGVector(dx: -40, dy: -60)))
            #expect(abs(k.shownValue - 0.875) < 0.02, "slanted: \(k.shownValue), ended \(String(describing: PerformHold.last))")
            // out of the middle very slowly, a third of a point at a time
            at(0.5); hand.hold(Self.line(p, CGVector(dx: 0, dy: -20), 60), step: 0.004)
            #expect(abs(k.shownValue - 0.625) < 0.01, "slowly out of the middle: \(k.shownValue)")
            // a wrist's curve: up and over to the left
            at(0.2); hand.hold((0...30).map { let a = Double($0) / 30 * 0.9; return CGPoint(x: p.x - 90 * (1 - cos(a)), y: p.y - 90 * sin(a)) })
            #expect(k.shownValue > 0.55, "a curve: \(k.shownValue)")
            // five quick small pulls, each counted as a double click
            at(0.1)
            for n in 1...5 { hand.hold(Self.line(p, CGVector(dx: 1, dy: -16), 8), clicks: min(n, 2)) }
            #expect(abs(k.shownValue - 0.6) < 0.02, "five small pulls: \(k.shownValue)")
            // half a second still in the middle of a drag, while a controller moves the same knob
            at(0.3)
            var pulls = Self.line(p, CGVector(dx: 0, dy: -32), 16)
            pulls.insert(contentsOf: Array(repeating: pulls[8], count: 70), at: 8)
            hand.hold(pulls) { if $0 == 40 { m.setFilter(0, 0.9) } }
            #expect(abs(k.shownValue - 0.5) < 0.02, "a controller took the knob out of the hand: \(k.shownValue)")
            // scrolling over it, and a double click
            at(0.3)
            hand.click(p); hand.click(p, clicks: 2)
            #expect(k.shownValue == 0.5, "a double click: \(k.shownValue)")
        }
    }

    /// While a knob is held: frames, timers and keys go on, other buttons and scrolls don't reach anything, Esc puts it back,
    /// and losing the button, the view or the window lets go.
    @Test func theAppRunsOnWhileAKnobIsHeld() async throws {
        final class Counter: PerformFrameSink { var n = 0; func render(_ m: PerformModel) { n += 1 } }
        try await Self.perform(4) { h, hand, m in
            let k = try #require(Self.filterKnob(h, m))
            let p = hand.middle(k)
            let c = Counter(); m.addSink(c); defer { m.removeSink(c) }
            var keys = 0, rights = 0
            let mon = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .rightMouseDown]) { e in if e.type == .keyDown { keys += 1 } else { rights += 1 }; return nil }
            defer { if let mon { NSEvent.removeMonitor(mon) } }
            m.setFilter(0, 0.2); h.pump(0.1)
            let f0 = CACurrentMediaTime(); c.n = 0; h.pump(1.5)   // (what the machine manages just now with nothing held)
            let free = Double(c.n) / (CACurrentMediaTime() - f0); c.n = 0
            let from = m.playhead[0], t0 = CACurrentMediaTime()
            hand.hold(Self.line(p, CGVector(dx: 0, dy: -80), 100), step: 0.01) { i in
                if i == 30 { NSApp.postEvent(hand.key("q", 12), atStart: false) }
                if i == 40 { NSApp.postEvent(hand.event(.rightMouseDown, p), atStart: false); NSApp.postEvent(hand.event(.rightMouseUp, p), atStart: false) }
            }
            let s = CACurrentMediaTime() - t0
            print(String(format: "[hold] %.2f s, %.0f frames a second (%.0f with nothing held), playhead %.2f s on", s, Double(c.n) / s, free, m.playhead[0] - from))
            #expect(Double(c.n) / s > 0.6 * free, "the display slows down: \(c.n) frames in \(s) s, \(free) a second with nothing held")
            #expect(m.playhead[0] - from > 0.6 * s, "the playhead stood still")
            #expect(keys == 1 && rights == 0, "keys \(keys), right clicks \(rights)")
            #expect(abs(k.shownValue - 0.7) < 0.02 && !k.isHeld)
            // Esc
            m.setFilter(0, 0.3); h.pump(0.05)
            hand.hold(Self.line(p, CGVector(dx: 0, dy: -60), 30)) { if $0 == 15 { NSApp.postEvent(hand.key("\u{1b}", 53), atStart: true) } }
            #expect(abs(k.shownValue - 0.3) < 1e-6 && !k.isHeld, "Esc left it at \(k.shownValue)")
            NSApp.discardEvents(matching: .any, before: nil)
            // the button came up without a word, and the view went away
            for gone in [false, true] {
                var down = true
                let real = PerformHold.buttonDown
                PerformHold.buttonDown = { down }; defer { PerformHold.buttonDown = real }
                let parent = try #require(k.superview), t1 = CACurrentMediaTime()
                let t = Timer(timeInterval: 0.1, repeats: false) { _ in MainActor.assumeIsolated { if gone { k.removeFromSuperview() } else { down = false } } }
                RunLoop.main.add(t, forMode: .common)
                h.window.sendEvent(hand.event(.leftMouseDown, p))
                #expect(!k.isHeld && CACurrentMediaTime() - t1 < 1, "still held (gone \(gone))")
                if gone { parent.addSubview(k) }
            }
            #expect(!PerformHold.Pointer.hidden)
        }
    }

    /// A few minutes behind the decks: everything by real events.
    @Test(arguments: [2, 4, 6]) func aHandAroundTheScreen(_ decks: Int) async throws {
        try await Self.perform(decks, playing: 0) { h, hand, m in
            let e = try #require(m.engine)
            @MainActor func pos(_ d: Int) -> Double { e.snapshot().deck(d).position }
            let decksShown = Self.shown(h, PKDeckView.self)
            #expect(decksShown.count == decks)
            // every key takes a press where it is drawn
            for v in Self.shown(h, PKKey.self) + [] where v.bounds.width > 4 {
                let q = hand.middle(v), got = hand.hit(q)
                #expect(got === v, "\(decks) decks: '\(v.accessibilityLabel() ?? "?")' at \(q) is under \(got.map { String(describing: type(of: $0)) } ?? "nothing")")
            }
            for v in Self.shown(h, PKPad.self) { #expect(hand.hit(hand.middle(v)) === v, "\(decks) decks: pad \(v.d).\(v.i) is covered") }
            // play by its key
            for d in 0..<decks {
                let play = try #require(PerformSetTests.find(decksShown.first { $0.d == d }, PKKey.self).first { $0.face.role == .play })
                hand.click(hand.middle(play)); h.pump(0.15)
                #expect(m.decks[d].playing, "PLAY on \(d)")
                hand.click(hand.middle(play)); h.pump(0.15)
                #expect(!m.decks[d].playing, "PLAY again on \(d)")
                // cue: sounds while held
                m.jump(d, to: 2); h.pump(0.1)
                let cue = try #require(PerformSetTests.find(decksShown.first { $0.d == d }, PKKey.self).first { $0.hold != nil })
                hand.click(hand.middle(cue)); h.pump(0.1)
                h.window.sendEvent(hand.event(.leftMouseDown, hand.middle(cue))); h.pump(0.3)
                #expect(e.snapshot().deck(d).isPlaying, "CUE held on \(d) is silent")
                h.window.sendEvent(hand.event(.leftMouseUp, hand.middle(cue))); h.pump(0.2)
                #expect(!e.snapshot().deck(d).isPlaying, "CUE let go on \(d) plays on")
                // pads: set, move away, back
                if let pad = Self.shown(h, PKPad.self).first(where: { $0.d == d && $0.i == 1 }) {
                    m.clearHotcue(d, 1); m.jump(d, to: 3); h.pump(0.15)
                    hand.click(hand.middle(pad)); h.pump(0.2)
                    #expect(m.decks[d].hotcues[1] != nil, "a click set no hot cue on \(d)")
                    for _ in 0..<3 {
                        m.jump(d, to: 9); h.pump(0.12)
                        hand.click(hand.middle(pad)); h.pump(0.12)
                        #expect(abs(pos(d) - 3) < 0.5, "a pad click on \(d) went to \(pos(d))")
                    }
                }
                // scrub a standing deck's waveform
                if let w = Self.shown(h, PerformWaveView.self).first(where: { $0.deck == d && $0.kind == .zoom }) {
                    if m.decks[d].playing { m.togglePlay(d); h.pump(0.15) }   // (a pad on a standing deck plays from there)
                    m.jump(d, to: 10); h.pump(0.15)
                    let q = hand.middle(w), dx = 100.0
                    #expect(hand.hit(q) === w, "lane \(d) is covered")
                    hand.drag(Self.line(q, CGVector(dx: dx, dy: 30))); h.pump(0.25)
                    let want = 10 - dx * PerformWaveZoom.seconds / Double(w.bounds.width)
                    #expect(abs(pos(d) - want) < 0.1, "scrubbing \(d): \(pos(d)), not \(want)")
                }
                if let w = Self.shown(h, PerformWaveView.self).first(where: { $0.deck == d && $0.kind == .overview }) {
                    hand.drag(Self.line(hand.middle(w), CGVector(dx: Double(w.bounds.width) / 4, dy: 0))); h.pump(0.25)
                    #expect(abs(pos(d) - 0.75 * m.decks[d].duration) < 1.5, "the overview on \(d): \(pos(d)) of \(m.decks[d].duration)")
                }
            }
            // FILTER's name opens its sound; Esc and a click outside close it
            let cell = try #require(Self.shown(h, PKKnobCell.self).first { $0.onTitle != nil })
            let b = cell.convert(cell.bounds, to: nil), title = CGPoint(x: b.midX, y: h.host.bounds.height - b.maxY + 5)
            #expect(hand.hit(title) !== cell.knob)
            #expect(cell.menu(for: hand.event(.rightMouseDown, title)) == nil || !cell.eqMenu)
            let eq = try #require(Self.shown(h, PKKnobCell.self).first { $0.eqMenu })
            var v: NSView? = hand.hit(hand.middle(eq.knob)), menu: NSMenu?
            while let x = v, menu == nil { menu = x.menu(for: hand.event(.rightMouseDown, hand.middle(eq.knob))); v = x.superview }
            #expect(menu?.items.count == 2, "right-click on an EQ knob has no menu")
            // the FX strip's knobs, if any show, are reachable
            for k in Self.shown(h, PerformKnobView.self) where k.knobEnabled { #expect(hand.hit(hand.middle(k)) === k, "\(decks) decks: knob \(k.accessibilityLabel() ?? "?") \(k.convert(k.bounds, to: nil)) visible \(k.visibleRect) in \(k.superview.map { String(describing: type(of: $0)) } ?? "-") is covered by \(hand.hit(hand.middle(k)).map { "\(type(of: $0)) \($0.convert($0.bounds, to: nil))" } ?? "-")") }
            if let dir = ProcessInfo.processInfo.environment["SWPERF_SHOTS"] { h.savePNG("\(dir)/hand-\(decks).png") }
        }
    }
}
}
