import AppKit
import PerformEngine
import SummitKit
import SummitUI
import SwiftUI
import Testing
@testable import Summit

/// A set played from Perform with mouse and keyboard only: every step is a window event, the model and the engine are read
/// back after it. `SET_SHOTS=<dir>`: a picture after the steps worth a look.
extension UIQA {
@MainActor @Suite(.serialized) struct PerformScriptedSetTests {
    /// AppKit's way to a drop: the front-most shown view under the point that is registered for the type.
    static func dropTarget(_ v: NSView, _ p: NSPoint, _ t: NSPasteboard.PasteboardType) -> NSView? {
        guard !v.isHidden, v.alphaValue > 0.01, !NSView.isVeiled(v), v.bounds.contains(v.convert(p, from: nil)) || !v.clipsToBounds else { return nil }
        for s in v.subviews.reversed() { if let x = dropTarget(s, p, t) { return x } }
        return v.registeredDraggedTypes.contains(t) && v.bounds.contains(v.convert(p, from: nil)) ? v : nil
    }
    static func key(_ h: UIHost, _ d: Int, _ which: (PKKey) -> Bool) throws -> PKKey {
        let deck = try #require(PerformDragTests.shown(h, PKDeckView.self).first { $0.d == d })
        return try #require(PerformSetTests.find(deck, PKKey.self).first { !$0.isHiddenOrVeiled && $0.bounds.width > 4 && which($0) })
    }
    /// A list or a text field follows the press itself until the button comes up: the release waits in the queue.
    static func tableClick(_ hand: PerformDragTests.Hand, _ p: CGPoint) {
        NSApp.postEvent(hand.event(.leftMouseUp, p), atStart: false)
        hand.w.sendEvent(hand.event(.leftMouseDown, p))
        while let e = NSApp.nextEvent(matching: .leftMouseUp, until: nil, inMode: .default, dequeue: true) { hand.w.sendEvent(e) }   // (nobody waited for it)
        hand.h.pump(0.05)
    }
    static func shot(_ h: UIHost, _ n: String) {
        guard let dir = ProcessInfo.processInfo.environment["SET_SHOTS"] else { return }
        try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        h.savePNG("\(dir)/\(n).png")
    }

    @Test(arguments: [2, 4]) func aWholeSet(_ decks: Int) async throws {
        ControllerViewTests.reset(); defer { ControllerViewTests.reset() }
        try await PerformDragTests.perform(decks, playing: 0) { h, hand, m in
            let e = try #require(m.engine), fxHand = FXStripTests.Hand(h: h), fx = PerformFXModel.shared
            defer { PKPrefs.shared.sampler = false; PKPrefs.shared.fxOpen = true; ShellPrefs.collapsed = false }
            @MainActor func click(_ v: NSView, _ wait: Double = 0.15) { hand.click(hand.middle(v)); h.pump(wait) }
            let drag = TrackDrag.pasteboardType

            // Loading: a drop anywhere on a deck finds that deck.
            for v in PerformDragTests.shown(h, PKDeckView.self) {
                let b = v.bounds
                for p in [CGPoint(x: b.midX, y: b.midY), CGPoint(x: 5, y: 5), CGPoint(x: b.maxX - 5, y: 5), CGPoint(x: 5, y: b.maxY - 5), CGPoint(x: b.maxX - 5, y: b.maxY - 5)] {
                    let t = Self.dropTarget(h.window.contentView!, v.convert(p, to: nil), drag)
                    #expect(t === v, "a drop at \(p) of deck \(v.d) goes to \(t.map(PerformSweepTests.name) ?? "nothing")")
                }
            }
            for v in PerformDragTests.shown(h, PerformWaveView.self) where v.kind == .zoom {
                let t = Self.dropTarget(h.window.contentView!, v.convert(CGPoint(x: v.bounds.midX, y: v.bounds.midY), to: nil), drag)
                print("[set] \(decks): a drop on lane \(v.deck) goes to \(t.map(PerformSweepTests.name) ?? "nothing")")
            }
            // Loading: a row's deck letter.
            let table = try #require(PerformLayoutTests.browserTable(h))
            for d in 0..<decks {
                let cell = try #require(PerformDragTests.shown(h, PerformLoadButtonsCell.self).first)
                let r = cell.buttonRect(d), at = cell.convert(CGPoint(x: r.midX, y: r.midY), to: nil), was = m.loadToken(d)
                let q = CGPoint(x: at.x, y: h.host.bounds.height - at.y)
                let hit = hand.hit(q)   // the table tracks the press itself and hands it to the cell
                #expect(hit === cell || hit is PerformBrowserNSTable, "under the row's letter \(d): \(hit.map(PerformSweepTests.name) ?? "nothing")")
                Self.tableClick(hand, q); h.pump(0.3)
                #expect(m.loadToken(d) == was + 1, "the row's letter \(d) loaded nothing")
            }
            h.pump(0.5)
            for d in 0..<decks { m.eject(d) }   // (nobody answers the load here: it would stay "still loading")
            h.pump(0.5); m.toasts?.dismiss()
            try await PerformLayoutTests.load(decks); h.pump(0.5)
            for d in 0..<decks { #expect(m.decks[d].loaded, "a failed load emptied deck \(d)") }

            for d in 0..<decks {
                click(try Self.key(h, d) { $0.face.role == .play }, 0.3)
                #expect(m.decks[d].playing, "PLAY \(d)")
                // Tempo by its fader.
                let f = try #require(PerformSetTests.find(PerformDragTests.shown(h, PKDeckView.self).first { $0.d == d }, PerformLiveFaderView.self).first)
                let r0 = e.snapshot().deck(d).rate
                if !m.decks[d].synced {
                    let q = hand.middle(f); hand.drag(PerformDragTests.line(q, CGVector(dx: 0, dy: 20))); h.pump(0.2)
                    #expect(abs(e.snapshot().deck(d).rate - r0) > 0.003, "TEMPO \(d) did nothing")
                }
                // Loop, a jump inside it, out.
                let loop = try Self.key(h, d) { $0.face.title == "4" && $0.face.role == .toggle }
                click(loop); #expect(m.decks[d].loopBeats == 4 && loop.face.lit, "loop \(d)")
                click(try Self.key(h, d) { $0.face.icon == "chevron.forward.2" }, 0.3)
                #expect(m.decks[d].playing, "a jump in a loop stopped deck \(d)")
                let p0 = m.playhead[d]; h.pump(0.5)
                #expect(m.playhead[d] != p0)
                click(loop, 0.25); #expect(m.decks[d].loopBeats == nil && !loop.face.lit, "loop off \(d): \(String(describing: m.decks[d].loopBeats))")
            }
            Self.shot(h, "set-\(decks)-playing")
            // Sync follows the master.
            let synced = try Self.key(h, 1) { $0.face.title == PerfS.syncTitle }
            if m.decks[1].synced { click(synced, 0.3) }   // (left on by an earlier test)
            click(synced, 0.4)
            let one = e.snapshot().deck(0), two = e.snapshot().deck(1)
            #expect(m.decks[1].synced && abs(one.rate - two.rate) < 0.002, "SYNC: \(one.rate) \(two.rate)")
            // EQ and filter.
            for k in PerformDragTests.shown(h, PerformKnobView.self).filter({ $0.accessibilityLabel() == PerfS.filter }) {
                let v0 = k.shownValue; hand.drag(PerformDragTests.line(hand.middle(k), CGVector(dx: 0, dy: -30))); h.pump(0.05)
                #expect(abs(k.shownValue - v0) > 0.1, "filter"); hand.click(hand.middle(k)); hand.click(hand.middle(k), clicks: 2); h.pump(0.05)
                // The mixer's FILTER goes back to the middle; the reverb's own FILTER, in the effects strip, to where the reverb starts.
                let start = PerformFXStripView.current.map { k.isDescendant(of: $0) } == true ? PerformFXModel.defaultParam("reverb") : 0.5
                #expect(k.shownValue == start, "filter reset \(k.shownValue), starts at \(start)")
            }
            // Beat FX: on, another effect meanwhile, off.
            let on = try FXStripTests.key(PerformFXStripView.current!, PerformFXS.on)
            if fx.unit(0).on { click(on) }   // (left on by an earlier test)
            click(on); #expect(h.soon { e.fxState().units[0].on })
            for k in PerformFXS.kinds { fx.select(0, k); h.pump(0.05) }
            h.pump(0.2)
            #expect(e.fxState().units[0].kind == PerformFXS.kinds.last, "\(e.fxState().units[0].kind)")
            let on2 = try FXStripTests.key(PerformFXStripView.current!, PerformFXS.on)
            #expect(on2 === on && e.fxState().units[0].on == fx.unit(0).on, "screen and engine disagree")
            if fx.unit(0).on { click(on) }
            #expect(h.soon { !e.fxState().units[0].on && !fx.unit(0).on }, "FX stays on")
            fx.select(0, "echo")

            // Search while the decks play: letters go to the field, not to the decks, and back.
            let pane = try #require(PerformBrowserPaneView.current)
            @MainActor func type(_ s: String, _ code: UInt16 = 0) { NSApp.sendEvent(hand.key(s, code)); NSApp.sendEvent(hand.key(s, code, .keyUp)); h.pump(0.04) }
            Self.tableClick(hand, hand.middle(pane.search.field)); h.pump(0.1)
            let before = (0..<decks).map { d in "\(m.decks[d].playing) \(m.decks[d].hotcues.array.map { $0 != nil }) \(m.decks[d].synced) \(m.trackIDs[d] ?? "")" }
            for (c, k) in [("t", 17), ("r", 15), ("a", 0), ("c", 8), ("k", 40), (" ", 49), ("1", 18), ("9", 25)] as [(String, UInt16)] { type(c, k) }
            h.pump(0.5)
            #expect(pane.search.field.stringValue == "track 19", "typed: '\(pane.search.field.stringValue)'")
            #expect(before == (0..<decks).map { d in "\(m.decks[d].playing) \(m.decks[d].hotcues.array.map { $0 != nil }) \(m.decks[d].synced) \(m.trackIDs[d] ?? "")" }, "typing reached a deck")
            #expect(table.numberOfRows > 0 && table.numberOfRows < 200, "\(table.numberOfRows) rows")
            Self.shot(h, "set-\(decks)-search")
            // Return: from the field into the list; again: the track is loaded (or, all playing, refused aloud).
            type("\r", 36); h.pump(0.4)
            #expect(h.window.firstResponder === table && table.selectedRow == 0, "Return in the search: \(String(describing: h.window.firstResponder)), row \(table.selectedRow)")
            Self.tableClick(hand, hand.middle(pane.search.field)); h.pump(0.1)
            type("\u{1b}", 53); h.pump(0.4)
            #expect(pane.search.field.stringValue.isEmpty && table.numberOfRows == 200, "Esc: '\(pane.search.field.stringValue)', \(table.numberOfRows) rows")
            // A click on a row takes the keys back; a letter then does nothing to the decks.
            let row = table.rect(ofRow: 1), rp = table.convert(CGPoint(x: row.midX, y: row.midY), to: nil)
            Self.tableClick(hand, CGPoint(x: rp.x, y: h.host.bounds.height - rp.y)); h.pump(0.2)
            #expect(h.window.firstResponder === table && table.selectedRow == 1, "a row click: \(String(describing: h.window.firstResponder)) \(table.selectedRow)")
            type(" ", 49)
            #expect(m.decks[0].playing)
            if PerformFocus.shared.browseOn { type(" ", 49); h.pump(0.2) }

            // Deck counts and views in the middle of it.
            for n in [2, 4, 2, decks] {
                let seg = try #require(PerformDragTests.shown(h, PKSegmented.self).first { $0.options == PerformModel.deckCounts.map(String.init) })
                let k = PerformModel.deckCounts.firstIndex(of: n)!, c = seg.convert(CGPoint(x: seg.segmentCenters[k], y: seg.bounds.midY), to: nil), was = m.deckCount
                hand.click(CGPoint(x: c.x, y: h.host.bounds.height - c.y)); h.pump(0.6)
                let cut = (n..<max(decks, n)).contains { m.decks[$0].playing }
                #expect(m.deckCount == (cut ? was : n), "\(was) → \(n) decks: \(m.deckCount)")
                #expect(seg.selected == PerformModel.deckCounts.firstIndex(of: m.deckCount), "the switch shows \(seg.selected)")
                #expect(PerformDragTests.shown(h, PKDeckView.self).count == m.deckCount)
                for d in 0..<decks { #expect(m.decks[d].playing, "deck \(d) stopped at \(n)") }
            }
            m.toasts?.dismiss()
            CtlView.shared.pretend = "DDJ-FLX10"; h.pump(0.2)
            for k in [0, 1] { try ControllerViewTests.switchView(fxHand, k); for d in 0..<decks { #expect(m.decks[d].playing) } }
            m.setDeckCount(decks); h.pump(0.5)

            // Away and back, the window at other sizes, then every control again.
            let app = try #require(pane.app)
            for s in [Screen.library, .lighting, .perform] { app.router.go(s); h.pump(0.6) }
            for s in FXStripTests.sizes + [CGSize(width: 1100, height: 700), UIHost.fullScreen1512] { h.resize(s); h.pump(0.3) }
            h.pump(0.5)
            for d in 0..<decks {
                let play = try Self.key(h, d) { $0.face.role == .play }
                #expect(m.decks[d].playing && play.face.lit)
                click(play, 0.2); #expect(!m.decks[d].playing, "stop \(d) after coming back")
            }
            Self.shot(h, "set-\(decks)-end")
        }
    }

    /// The rest of a set, on a playing deck: CUE, hot cues, EQ, faders.
    @Test(arguments: [2, 4]) func cuesAndMixer(_ decks: Int) async throws {
        ControllerViewTests.reset(); defer { ControllerViewTests.reset() }
        try await PerformDragTests.perform(decks, playing: 1) { h, hand, m in
            let e = try #require(m.engine)
            for d in 0..<decks where m.decks[d].synced { m.sync(d) }   // (left on by an earlier test: a synced deck's jumps keep the beat)
            h.pump(0.2)
            for d in 1..<decks {
                // CUE on a stopped deck: sets the point; held it plays, let go it returns.
                let cue = try Self.key(h, d) { $0.face.title == PerfS.cueTitle }
                hand.click(hand.middle(cue)); h.pump(0.2)
                let at = e.snapshot().deck(d).position
                h.window.sendEvent(hand.event(.leftMouseDown, hand.middle(cue))); h.pump(0.4)
                #expect(e.snapshot().deck(d).position > at + 0.1, "CUE held on \(d) doesn't play")
                h.window.sendEvent(hand.event(.leftMouseUp, hand.middle(cue))); h.pump(0.3)
                #expect(abs(e.snapshot().deck(d).position - at) < 0.05 && !m.decks[d].playing, "CUE let go on \(d)")
                // Hot cues: every empty pad sets one, at different places; each jumps back; Shift-click clears it.
                m.togglePlay(d); h.pump(0.3)
                let pads = PerformDragTests.shown(h, PKPad.self).filter { $0.d == d }.sorted { $0.i < $1.i }
                #expect(pads.count == 8, "\(pads.count) pads on \(d)")
                for p in pads where m.decks[d].hotcues[p.i] == nil { hand.click(hand.middle(p)); h.pump(0.35) }
                let set = m.decks[d].hotcues.array
                #expect(set.allSatisfy { $0 != nil }, "pads \(d): \(set)")
                for p in pads {
                    hand.click(hand.middle(p)); h.pump(0.1)
                    let now = e.snapshot().deck(d).position, want = set[p.i] ?? -1
                    #expect(now > want - 0.05 && now < want + 0.8, "pad \(p.i) of \(d): \(now) for \(want)")
                }
                hand.drag([hand.middle(pads[7])], mods: .shift); h.pump(0.2)
                #expect(m.decks[d].hotcues[7] == nil && m.decks[d].hotcues[6] != nil && m.decks[d].playing, "Shift-click on pad 8 of \(d)")
            }
            // With SYNC on a jump keeps the master's beat: at once, and no more than half a beat (120 BPM: 0.25 s) beside the cue.
            m.sync(1); h.pump(0.3)
            #expect(m.decks[1].synced)
            let pad = try #require(PerformDragTests.shown(h, PKPad.self).first { $0.d == 1 && $0.i == 4 }), cue = try #require(m.decks[1].hotcues[4])
            for _ in 0..<4 {
                m.jump(1, to: 30.13); h.pump(0.25)
                #expect(abs(e.snapshot().deck(1).position - 30.13) < 0.8)
                let t = CACurrentMediaTime()
                h.window.sendEvent(hand.event(.leftMouseDown, hand.middle(pad)))
                while e.snapshot().deck(1).position > 20, CACurrentMediaTime() - t < 1 { usleep(500) }
                let took = CACurrentMediaTime() - t, at = e.snapshot().deck(1).position
                h.window.sendEvent(hand.event(.leftMouseUp, hand.middle(pad)))
                #expect(took < 0.05, "a synced deck's jump came after \(took) s")
                #expect(abs(at - cue) < 0.25 + took * 1.1 + 0.02, "a synced deck's jump: \(at) for \(cue)")
                h.pump(0.13)
            }
            m.sync(1); h.pump(0.1)
            // Every knob and fader follows the hand and comes back on a double-click.
            for k in PerformDragTests.shown(h, PerformKnobView.self) where [PerfS.hi, PerfS.mid, PerfS.low].contains(k.accessibilityLabel() ?? "") {
                let was = k.shownValue
                hand.drag(PerformDragTests.line(hand.middle(k), CGVector(dx: 0, dy: 40))); h.pump(0.05)
                #expect(k.shownValue < was - 0.1, "\(k.accessibilityLabel() ?? "") stays at \(k.shownValue)")
                hand.click(hand.middle(k)); hand.click(hand.middle(k), clicks: 2); h.pump(0.05)
                #expect(k.shownValue == 0.5, "\(k.accessibilityLabel() ?? "") reset: \(k.shownValue)")
            }
            #expect((0..<decks).allSatisfy { m.decks[$0].playing })
        }
    }

    /// A popover closes on the press outside it, its own button included: the release must not open it again.
    @Test func aPopoversButtonClosesIt() async throws {
        UIHost.onScreen = true; defer { UIHost.onScreen = false }
        try await PerformDragTests.perform(4, playing: 0) { h, hand, m in
            var tried = 0
            let app = AppDelegate()
            app.model = try #require(PerformBrowserPaneView.current?.app); app.window = h.window as? SummitWindow ?? SummitWindow(contentRect: .zero, styleMask: [.titled], backing: .buffered, defer: true)
            for (name, find) in [("…", { (v: NSView) in v.accessibilityLabel() == PerfS.moreDeckHelp }), ("the deck's sound dot", { $0 is PKFidelityDot }), ("the master's sound", { $0 is PKFidelityMaster }),
                                 ("FILTER", { _ in false })] as [(String, (NSView) -> Bool)] {
                var p = CGPoint.zero
                if name == "FILTER" {
                    let c = try #require(PerformDragTests.shown(h, PKKnobCell.self).first { $0.onTitle != nil }), b = c.convert(c.bounds, to: nil)
                    p = CGPoint(x: b.midX, y: h.host.bounds.height - b.maxY + 5)
                } else { p = hand.middle(try #require(PerformSweepTests.controls(h.window.contentView!).first(where: find), "no \(name)")) }
                var open: [NSPopover] = []
                let o = NotificationCenter.default.addObserver(forName: NSPopover.willShowNotification, object: nil, queue: nil) { n in MainActor.assumeIsolated { open.append(n.object as! NSPopover) } }
                defer { NotificationCenter.default.removeObserver(o) }
                hand.click(p); h.pump(0.5)
                #expect(open.count == 1 && open[0].isShown && open[0].behavior == .transient, "\(name): a click opened \(open.count)")
                guard open.count == 1 else { continue }
                open[0].performClose(nil); if open[0].isShown { open[0].close() }   // what AppKit does as the button goes down
                hand.click(p); h.pump(0.5)
                #expect(open.count == 1, "\(name): the click that closed it opened it again")
                open.last?.close(); h.pump(0.6)
                hand.click(p); h.pump(0.4)
                #expect(open.last?.isShown == true, "\(name): doesn't open a second time")
                // Esc closes it, wherever the keys are inside.
                if let left = app.handleKey(hand.key("\u{1b}", 53)) { h.window.sendEvent(left) }
                #expect(h.soon { open.last?.isShown == false }, "\(name): Esc leaves it open")
                open.last?.close(); h.pump(0.5)
                tried += 1
            }
            #expect(tried == 4)
        }
    }
}
}
