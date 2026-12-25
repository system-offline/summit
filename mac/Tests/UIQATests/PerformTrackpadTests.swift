import AppKit
import PerformEngine
import QuartzCore
import SummitKit
import SummitUI
import Testing
@testable import Summit

/// [r37] Two fingers and dropped tracks on Perform: real scroll and pinch events (as the trackpad's, with the window's
/// number in them) and real drops, sent through the app, so its event monitors, hit testing and hidden kept screens count.
extension UIQA {
@MainActor @Suite(.serialized) struct PerformTrackpadTests {
    typealias Hand = PerformDragTests.Hand
    static let sizes = [UIHost.fullScreen1512, CGSize(width: 1512, height: 982)]

    /// A window where the screen is: trackpad events have screen positions.
    static func perform(_ decks: Int, playing: Int? = nil, _ body: (UIHost, Hand, AppModel, PerformModel) async throws -> Void) async throws {
        let was = UIHost.onScreen
        UIHost.onScreen = true
        defer { UIHost.onScreen = was }
        try await PerformSetTests.onScreen { h, app, m in
            var lists = try UIQALibrary.payload(count: 200)
            lists.playlists = (1...60).map { Playlist(id: $0, name: "Set \($0)", ids: ["t0", "t1"], version: 3) }
            app.playlists.apply(lists)
            app.router.go(.perform); h.pump(0.5)
            try await PerformLayoutTests.load(decks)
            m.setDeckCount(decks); h.pump(0.8)
            let zoom = PerformWaveZoom.seconds
            defer { PerformWaveZoom.seconds = zoom; for d in 0..<decks where m.decks[d].playing { m.togglePlay(d) }; m.deckCount = 2 }
            for d in 0..<(playing ?? decks) where !m.decks[d].playing { m.togglePlay(d) }
            h.pump(0.3)
            // The very first click of a test process can get lost (its window was never clicked, the app isn't active).
            if let list = PerformDragTests.shown(h, PerformBrowserNSTable.self).first { press(Hand(h: h), Hand(h: h).middle(list.enclosingScrollView!)); h.pump(0.1) }
            try await FirstMouse.on { try await body(h, Hand(h: h), app, m) }
        }
    }

    /// The test window is never the key one, and AppKit keeps a first click on such a window from lists. In the app in
    /// front it doesn't: here every view takes it.
    @MainActor enum FirstMouse {
        static func on(_ body: () async throws -> Void) async throws {
            let m = try #require(class_getInstanceMethod(NSView.self, #selector(NSView.acceptsFirstMouse(for:))))
            let yes: @convention(block) (NSView, NSEvent?) -> Bool = { _, _ in true }
            let was = method_setImplementation(m, imp_implementationWithBlock(yes))
            defer { method_setImplementation(m, was) }
            try await body()
        }
    }

    // MARK: events

    @discardableResult static func send(_ h: UIHost, _ cg: CGEvent, _ p: CGPoint) throws -> NSEvent {
        cg.location = p
        cg.timestamp = CGEventTimestamp(ProcessInfo.processInfo.systemUptime * 1e9)
        cg.setIntegerValueField(CGEventField(rawValue: 51)!, value: Int64(h.window.windowNumber))   // the event's window
        // Where in the window: no public call sets it.
        typealias Locate = @convention(c) (CGEvent, CGPoint) -> Void
        let f = try #require(dlsym(UnsafeMutableRawPointer(bitPattern: -2), "CGEventSetWindowLocation"))
        unsafeBitCast(f, to: Locate.self)(cg, p)
        let e = try #require(NSEvent(cgEvent: cg))
        #expect(e.window === h.window, "the event has no window")
        #expect(abs(e.locationInWindow.x - p.x) < 1 && abs(e.locationInWindow.y - (h.host.bounds.height - p.y)) < 1, "the event is at \(e.locationInWindow), not \(p)")
        NSApp.sendEvent(e)
        return e
    }
    static func scroll(_ h: UIHost, _ p: CGPoint, _ dy: Int32, steps: Int = 4) throws {
        for _ in 0..<steps {
            let cg = try #require(CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2, wheel1: dy / Int32(steps), wheel2: 0, wheel3: 0))
            cg.setIntegerValueField(.scrollWheelEventIsContinuous, value: 1)
            try send(h, cg, p); h.pump(0.002)
        }
        h.pump(0.01)
    }
    static func pinch(_ h: UIHost, _ p: CGPoint, _ total: Double, steps: Int = 4) throws {
        for i in 0..<steps {
            let cg = try #require(CGEvent(source: nil))
            cg.type = CGEventType(rawValue: 29)!
            cg.setIntegerValueField(CGEventField(rawValue: 110)!, value: 8)
            cg.setDoubleValueField(CGEventField(rawValue: 113)!, value: total / Double(steps))
            cg.setIntegerValueField(CGEventField(rawValue: 132)!, value: i == 0 ? 1 : i == steps - 1 ? 4 : 2)
            // Through the app for its monitors (Tree's), then to the window: the app passes only the trackpad's own pinches on.
            let e = try send(h, cg, p)
            h.window.sendEvent(e)
            h.pump(0.002)
        }
        h.pump(0.01)
    }

    // MARK: 1. scrolling and pinching

    /// The track list, the playlists and every waveform, one after the other.
    static func everythingScrolls(_ h: UIHost, _ hand: Hand, _ decks: Int, _ tag: String) throws {
        let list = try #require(PerformDragTests.shown(h, PerformBrowserNSTable.self).first?.enclosingScrollView, "\(tag): no track list")
        let side = PerformDragTests.shown(h, SidebarTable.self).first?.enclosingScrollView
        #expect(side != nil, "\(tag): no playlists")
        for (name, sv) in [("the track list", list), ("the playlists", side)] {
            guard let sv else { continue }
            let clip = sv.contentView, room = (sv.documentView?.frame.height ?? 0) - clip.bounds.height
            guard room > 40 else { Issue.record("\(tag): \(name) has nothing to scroll (\(room))"); continue }
            let y0 = clip.bounds.minY, down = y0 < room / 2
            try scroll(h, hand.middle(sv), down ? -160 : 160)
            let moved = clip.bounds.minY - y0
            #expect(down ? moved > 30 : moved < -30, "\(tag): \(name) doesn't scroll: \(moved), room \(room)")
        }
        let waves = PerformDragTests.shown(h, PerformWaveView.self).filter { $0.kind == .zoom }
        #expect(waves.count == decks, "\(tag): \(waves.count) waveforms")
        for w in waves {
            let b = w.convert(w.bounds, to: nil), mid = hand.middle(w)
            for (x, z) in [(b.minX + 12, 16.0), (b.midX, 2), (b.midX, 256), (b.maxX - 12, 16)] {
                let p = CGPoint(x: x, y: mid.y)
                @MainActor func check(_ what: String, _ go: () throws -> Void, _ ok: (Double) -> Bool) rethrows {
                    PerformWaveZoom.seconds = z
                    try go()
                    let now = PerformWaveZoom.seconds
                    #expect(ok(now) && PerformWaveZoom.range.contains(now), "\(tag), deck \(w.deck) at x \(Int(x)), zoom \(z): \(what) gave \(now)")
                }
                try check("pinching out", { try pinch(h, p, 0.4) }) { z == 2 ? $0 == 2 : $0 < z * 0.8 }
                try check("pinching in", { try pinch(h, p, -0.4) }) { z == 256 ? $0 == 256 : $0 > z * 1.2 }
                try check("scrolling up", { try scroll(h, p, 64) }) { z == 2 ? $0 == 2 : $0 < z * 0.8 }
                try check("scrolling down", { try scroll(h, p, -64) }) { z == 256 ? $0 == 256 : $0 > z * 1.2 }
            }
        }
    }

    @Test(arguments: [2, 4, 6]) func scrollAndPinchWorkEverywhere(_ decks: Int) async throws {
        try await Self.perform(decks) { h, hand, app, m in
            for size in Self.sizes {
                h.resize(size); h.pump(0.5)
                for hidden in [false, true] {
                    try Self.sidebar(h, hand, hidden: hidden)
                    try Self.everythingScrolls(h, hand, decks, "\(decks) decks \(Int(size.height)), sidebar \(hidden ? "hidden" : "shown")")
                }
            }
            // every other screen built, kept and hidden in the window
            app.router.go(.tree); h.pump(2)   // (it fits itself to the window first)
            let tree = try #require(PerformSetTests.find(h.window.contentView, StageEvents.CatcherView.self).first { !$0.isHiddenOrVeiled }?.tree)
            var z = tree.state.cam.s
            try Self.pinch(h, CGPoint(x: 800, y: 450), -0.4); h.pump(0.3)   // (with few songs it starts at its largest)
            if tree.state.cam.s == z { try Self.pinch(h, CGPoint(x: 800, y: 450), 0.4); h.pump(0.3) }   // (it started at its smallest)
            #expect(tree.state.cam.s != z, "Tree doesn't take its own pinches: the check below proves nothing")
            z = tree.state.cam.s
            defer { #expect(tree.state.cam.s == z, "the hidden Tree takes Perform's pinches") }
            for s in [Screen.tree, .map, .lighting, .library, .playlists, .search, .liked] { app.router.go(s); h.pump(0.6) }
            app.router.go(.perform); h.pump(0.6)
            try Self.sidebar(h, hand, hidden: false)
            try Self.everythingScrolls(h, hand, decks, "\(decks) decks, back from the other screens")
        }
    }

    /// By its own button.
    static func sidebar(_ h: UIHost, _ hand: Hand, hidden: Bool) throws {
        if ShellPrefs.collapsed != hidden {
            let f = try #require(h.frame("sidebar.toggle"), "no sidebar button")
            press(hand, CGPoint(x: f.midX, y: f.midY)); h.pump(0.6)
        }
        #expect(ShellPrefs.collapsed == hidden, "the sidebar button did nothing")
        #expect(PerformDragTests.shown(h, ShellSidebar.self).contains { $0.convert($0.visibleRect, to: nil).maxX > 40 } != hidden, "the sidebar is \(hidden ? "still there" : "missing")")
    }

    /// A click through the app. Both events wait in its queue, as in the app: lists follow the mouse until the release, popovers watch the queue.
    static func press(_ hand: Hand, _ p: CGPoint, clicks: Int = 1) {
        for t in [NSEvent.EventType.leftMouseDown, .leftMouseUp] { NSApp.postEvent(hand.event(t, p, clicks: clicks), atStart: false) }
        while let e = NSApp.nextEvent(matching: .any, until: nil, inMode: .default, dequeue: true) { NSApp.sendEvent(e) }
    }

    // MARK: 2. loading a track

    final class Source: NSObject, NSDraggingSource {
        func draggingSession(_ s: NSDraggingSession, sourceOperationMaskFor c: NSDraggingContext) -> NSDragOperation { .copy }
    }
    /// All views AppKit may give a track dropped at `p`: registered for it and over the point, whatever hit testing says.
    static func targets(_ h: UIHost, _ p: CGPoint) -> [NSView] {
        let q = NSPoint(x: p.x, y: h.host.bounds.height - p.y)
        func all(_ v: NSView) -> [NSView] {
            guard !v.isHidden else { return [] }
            let own = v.registeredDraggedTypes.contains(TrackDrag.pasteboardType) && v.bounds.contains(v.convert(q, from: nil))
            return (own ? [v] : []) + v.subviews.flatMap(all)
        }
        return h.window.contentView.map(all) ?? []
    }
    /// A track dragged from the list and dropped at `p`: the topmost target takes it.
    @discardableResult static func drop(_ h: UIHost, _ hand: Hand, _ id: String, _ p: CGPoint, _ tag: String) throws -> NSView {
        // The press on a row the drag starts with.
        let list = try #require(PerformDragTests.shown(h, PerformBrowserNSTable.self).first)
        press(hand, hand.middle(list.enclosingScrollView!))
        let all = targets(h, p)
        for v in all where v.isHiddenOrVeiled { Issue.record("\(tag): a hidden \(type(of: v)) may take the drop") }
        let v = try #require(all.last, "\(tag): nothing takes the drop")
        let pb = NSPasteboard.withUniqueName()
        defer { pb.releaseGlobally() }
        pb.writeObjects([TrackDrag.pasteboardItem(ids: [id], titles: id)])
        let info = UIDraggingInfo(pasteboard: pb, source: Source(), location: NSPoint(x: p.x, y: h.host.bounds.height - p.y), window: h.window)
        let op = v.draggingEntered(info)
        #expect(op == .copy, "\(tag): \(type(of: v)) says no")
        h.pump(0.02)
        #expect(v.prepareForDragOperation(info) && v.performDragOperation(info), "\(tag): \(type(of: v)) didn't take it")
        v.concludeDragOperation(info); v.draggingEnded(info)
        return v
    }

    /// `load` with a data source that knows no track: which deck is asked to load is seen, and nothing else changes.
    static func watchingLoads(_ m: PerformModel, _ body: () async throws -> Void) async throws {
        let api = m.api
        m.api = APIClient()
        defer { m.api = api }
        try await body()
    }

    @Test(arguments: [2, 4, 6]) func aTrackCanBeDroppedAnywhereOnADeck(_ decks: Int) async throws {
        try await Self.perform(decks, playing: 1) { h, hand, app, m in
            try await Self.watchingLoads(m) {
                let id = try #require(app.library.tracks.first?.id)
                for s in [Screen.library, .playlists, .liked, .search, .tree, .lighting] { app.router.go(s); h.pump(0.6) }
                app.router.go(.perform); h.pump(0.6)
                #expect(PerformSetTests.find(h.window.contentView, NSTableView.self).contains { $0.isHiddenOrVeiled && $0.window != nil }, "no hidden list in the window: this proves nothing")
                for size in Self.sizes {
                    h.resize(size); h.pump(0.5)
                    for d in 0..<decks {
                        let f = try #require(h.frame("perf.deck.\(d)"))
                        let lane = try #require(PerformDragTests.shown(h, PerformWaveView.self).first { $0.kind == .zoom && $0.deck == d })
                        var points = [("the waveform", hand.middle(lane))]
                        for (y, half) in [(0.08, "top"), (0.3, "top half"), (0.5, "middle"), (0.75, "bottom half"), (0.95, "bottom")] {
                            for x in [0.04, 0.5, 0.96] { points.append((half, CGPoint(x: f.minX + f.width * x, y: f.minY + f.height * y))) }
                        }
                        for (name, p) in points {
                            let tag = "\(decks) decks \(Int(size.height)), deck \(d), \(name) \(Int(p.x)),\(Int(p.y))"
                            let was = m.trackIDs[d], shake = m.shake[d], plays = m.decks[d].playing
                            try Self.drop(h, hand, id, p, tag)
                            if plays {   // a playing deck keeps its track, and says so
                                #expect(m.loadingIDs[d] == nil && m.trackIDs[d] == was && m.shake[d] == shake + 1, "\(tag): a playing deck")
                                h.pump(0.02); #expect(m.decks[d].playing, "\(tag): the drop stopped the music")
                            } else {
                                #expect(m.loadingIDs[d] == id, "\(tag): not loaded")
                            }
                            #expect((0..<decks).allSatisfy { $0 == d || m.loadingIDs[$0] == nil }, "\(tag): another deck loads")
                            for _ in 0..<100 where m.loadingIDs.contains(where: { $0 != nil }) { try await Task.sleep(for: .milliseconds(5)); h.pump(0.005) }
                        }
                    }
                }
                // The other screens' lists take drops again once shown.
                app.router.go(.playlists); h.pump(0.6)
                let shown = Self.registered(h)
                #expect(shown.contains { !$0.isHiddenOrVeiled }, "Playlists lost its drop targets")
            }
        }
    }
    static func registered(_ h: UIHost) -> [NSView] {
        func all(_ v: NSView) -> [NSView] { (v.registeredDraggedTypes.contains(TrackDrag.pasteboardType) ? [v] : []) + v.subviews.flatMap(all) }
        return h.window.contentView.map(all) ?? []
    }

    @Test(arguments: [2, 4, 6]) func loadButtonsDoubleClickAndReturn(_ decks: Int) async throws {
        try await Self.perform(decks, playing: 0) { h, hand, app, m in
            try await Self.watchingLoads(m) {
                let list = try #require(PerformDragTests.shown(h, PerformBrowserNSTable.self).first)
                let rows = list.rows(in: list.visibleRect)
                let row = rows.location + min(1, rows.length - 1)
                @MainActor func settle() async throws { for _ in 0..<50 where m.loadingIDs.contains(where: { $0 != nil }) { try await Task.sleep(for: .milliseconds(5)); h.pump(0.01) }
                    app.toasts.dismiss(); h.pump(0.4)   // (its "wouldn't load" lies on the short list of 6 decks)
                }
                @MainActor func at(_ v: NSView, _ r: NSRect) -> CGPoint { let b = v.convert(r, to: nil); return CGPoint(x: b.midX, y: h.host.bounds.height - b.midY) }
                let cell = try #require(PerformSetTests.find(list.rowView(atRow: row, makeIfNecessary: true), PerformLoadButtonsCell.self).first)
                for d in 0..<decks {
                    Self.press(hand, at(cell, cell.buttonRect(d)))
                    #expect(m.loadingIDs[d] != nil && m.loadingIDs.compactMap { $0 }.count == 1, "\(decks) decks: button \(performDeckLetter(d)) loads \(m.loadingIDs)")
                    try await settle()
                }
                let title = list.column(withIdentifier: .init("title"))
                let p = at(list, list.frameOfCell(atColumn: title, row: row))
                if let v = hand.hit(p) { 
                    var c: [String] = [], r: NSResponder? = v
                    while let x = r { c.append("\(type(of: x))"); r = x.nextResponder }
                    print("[trackpad] a press on the title, \(p), reaches \(c.prefix(12)), row \(row) of \(list.numberOfRows), visible \(rows), lists \(PerformDragTests.shown(h, PerformBrowserNSTable.self).count), same \(v.isDescendant(of: list)), rect \(list.visibleRect)")
                }
                Self.press(hand, p)
                #expect(list.selectedRow == row, "a click doesn't select")
                #expect(m.loadingIDs.allSatisfy { $0 == nil }, "one click loads")
                Self.press(hand, p, clicks: 2)
                let first = m.loadingIDs.compactMap { $0 }
                #expect(first.count == 1, "a double click loads \(first)")
                try await settle()
                NSApp.sendEvent(hand.key("\r", 36))
                #expect(m.loadingIDs.compactMap { $0 } == first, "Return loads \(m.loadingIDs)")
                try await settle()
                NSApp.sendEvent(hand.key(String(UnicodeScalar(NSDownArrowFunctionKey)!), 125))
                #expect(list.selectedRow == row + 1, "the down arrow")
                NSApp.sendEvent(hand.key("\r", 36))
                #expect(m.loadingIDs.compactMap { $0 }.count == 1 && m.loadingIDs.compactMap { $0 } != first, "Return on the next track")
                try await settle()
            }
        }
    }

    // MARK: 3. buttons and popovers

    @Test(arguments: [2, 4, 6]) func loopsAndJumps(_ decks: Int) async throws {
        try await Self.perform(decks) { h, hand, _, m in
            for size in Self.sizes {
                h.resize(size); h.pump(0.5)
                for d in 0..<decks {
                    let deck = try #require(PerformDragTests.shown(h, PKDeckView.self).first { $0.d == d })
                    let keys = PerformDragTests.shown(h, PKKey.self).filter { $0.isDescendant(of: deck) }
                    @MainActor func click(_ k: PKKey) { Self.press(hand, hand.middle(k)) }
                    for b in [1.0, 2, 4, 8] {
                        let k = try #require(keys.first { $0.face.title == "\(Int(b))" }, "\(decks) decks \(Int(size.height)), deck \(d): no loop \(Int(b))")
                        click(k)
                        #expect(h.soon { m.decks[d].loopBeats == b }, "\(decks) decks, deck \(d): loop \(b) gave \(String(describing: m.decks[d].loopBeats))")
                        if b == 4 || b == 8 {
                            if b == 8, let x = keys.first(where: { $0.face.title == PerfS.exitTitle }) { click(x) } else { click(k) }
                            #expect(h.soon { m.decks[d].loopBeats == nil }, "\(decks) decks, deck \(d): the loop stays")
                        }
                    }
                    for (id, sign) in [("fwd", 1.0), ("back", -1.0)] {
                        let f = try #require(h.frame("perf.jump.\(id).\(d)"), "no \(id) button")
                        let was = m.playhead[d], t = CACurrentMediaTime()
                        Self.press(hand, CGPoint(x: f.midX, y: f.midY))
                        let want = sign * m.jumpBeats[d] * 0.5
                        #expect(h.soon { abs(m.playhead[d] - was - (CACurrentMediaTime() - t) - want) < min(0.4, abs(want) / 2) }, "\(decks) decks, deck \(d): jump \(id) by \(m.playhead[d] - was), not \(want)")
                    }
                }
            }
        }
    }

    /// FILTER's popover: opens at its title, closes on Esc and on a click outside; what's under it scrolls meanwhile.
    @Test func theFilterPopoverOpensAndCloses() async throws {
        try await Self.perform(4) { h, hand, _, m in
            var pop: NSPopover?
            let see = NotificationCenter.default.addObserver(forName: NSPopover.didShowNotification, object: nil, queue: nil) { n in
                MainActor.assumeIsolated { pop = n.object as? NSPopover; pop?.contentViewController?.view.window?.alphaValue = 0 }
            }
            defer { NotificationCenter.default.removeObserver(see); pop?.close() }
            PerformFXModel.shared.colourSelect("filter"); h.pump(0.2)
            for d in 0..<4 {
                let cell = try #require(PerformDragTests.shown(h, PKKnobCell.self).filter { $0.onTitle != nil }.dropFirst(d).first)
                let title = try #require(PerformSetTests.find(cell, PKLabel.self).first)
                for how in ["scroll", "Esc", "outside"] {
                    pop = nil
                    Self.press(hand, hand.middle(title)); _ = h.soon { pop != nil }; h.pump(0.2)
                    let p = try #require(pop, "deck \(d): no popover"), w = try #require(p.contentViewController?.view.window)
                    #expect(p.isShown)
                    if how == "scroll" {
                        try Self.everythingScrolls(h, hand, 4, "with a popover open")
                        p.close(); h.pump(0.4)
                    } else if how == "Esc" {
                        print("[trackpad] popover key \(w.isKeyWindow), can be \(w.canBecomeKey)")
                        w.sendEvent(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: w.windowNumber,
                                                     context: nil, characters: "\u{1b}", charactersIgnoringModifiers: "\u{1b}", isARepeat: false, keyCode: 53)!)
                        h.pump(0.6)
                        #expect(!p.isShown, "deck \(d): Esc doesn't close it")
                    } else {
                        let lane = try #require(PerformDragTests.shown(h, PerformWaveView.self).first { $0.kind == .zoom })
                        Self.press(hand, hand.middle(lane)); h.pump(0.6)
                        #expect(!p.isShown, "deck \(d): a click outside doesn't close it")
                    }
                    if p.isShown { p.close(); h.pump(0.3) }
                }
            }
        }
    }

    // MARK: 4. the hidden pointer

    @Test func everyHiddenPointerComesBack() async throws {
        try await Self.perform(2) { h, hand, app, m in
            typealias P = PerformHold.Pointer
            let was = (P.allowed, P.onHide, P.onShow, PerformHold.buttonDown)
            defer { P.show(); (P.allowed, P.onHide, P.onShow, PerformHold.buttonDown) = was }
            var hides = 0, shows = 0, ok = true
            P.allowed = { ok }; P.onHide = { hides += 1 }; P.onShow = { shows += 1 }
            let k = try #require(PerformDragTests.filterKnob(h, m))
            let p = hand.middle(k), way = PerformDragTests.line(p, CGVector(dx: 0, dy: -30), 24), nc = NotificationCenter.default

            /// One drag, with something happening at its 8th move; the pointer afterwards, and right after that moment.
            @MainActor func drag(_ what: String, hidden: Int = 1, freeAt: Bool? = nil, _ at8: @escaping () -> Void = {}) {
                hides = 0; shows = 0
                var then: Bool?
                hand.hold(way) { i in if i == 8 { at8() }; if i == 10 { then = P.hidden } }
                while let e = NSApp.nextEvent(matching: [.leftMouseUp, .leftMouseDragged, .leftMouseDown], until: nil, inMode: .default, dequeue: true) { _ = e }
                #expect(hides == hidden && shows == hidden && !P.hidden, "\(what): hidden \(hides) times, shown \(shows), still hidden \(P.hidden)")
                if let freeAt { #expect(then == !freeAt, "\(what): during the rest of the drag the pointer was \(then == true ? "hidden" : "shown")") }
                h.pump(0.05)
            }
            drag("an ordinary drag", freeAt: false)
            hides = 0; shows = 0; hand.hold([p, p]); #expect(hides == shows, "a click: \(hides), \(shows)")
            drag("Esc") { NSApp.postEvent(hand.key("\u{1b}", 53), atStart: false) }
            #expect(PerformHold.last?.how == .cancelled)
            drag("a new press (the release got lost)") { NSApp.postEvent(hand.event(.leftMouseDown, p), atStart: false) }
            #expect(PerformHold.last?.how == .lost)
            ok = false; drag("not allowed", hidden: 0); ok = true
            drag("another app comes in front", freeAt: true) { nc.post(name: NSApplication.didResignActiveNotification, object: NSApp) }
            drag("a dialog or popover takes the keys", freeAt: true) { nc.post(name: NSWindow.didResignKeyNotification, object: h.window) }
            drag("another window lost the keys", freeAt: false) { nc.post(name: NSWindow.didResignKeyNotification, object: NSWindow()) }
            drag("a sheet", freeAt: true) { nc.post(name: NSWindow.willBeginSheetNotification, object: h.window) }
            drag("a menu", freeAt: true) { nc.post(name: NSMenu.didBeginTrackingNotification, object: NSMenu()) }
            drag("the window closes", freeAt: true) { nc.post(name: NSWindow.willCloseNotification, object: h.window) }
            drag("quitting", freeAt: true) { nc.post(name: NSApplication.willTerminateNotification, object: NSApp) }
            drag("the screen is switched", freeAt: nil) { app.router.go(.library) }
            #expect(PerformHold.last?.how == .lost)
            app.router.go(.perform); h.pump(0.5)

            // the button came up and nobody told us
            hides = 0; shows = 0
            var down = true, n = 0
            PerformHold.buttonDown = { down }
            let t = Timer(timeInterval: 0.01, repeats: true) { _ in MainActor.assumeIsolated {
                n += 1
                if n < 6 { NSApp.postEvent(hand.event(.leftMouseDragged, way[n]), atStart: false) } else { down = false }
            } }
            RunLoop.main.add(t, forMode: .common)
            hand.w.sendEvent(hand.event(.leftMouseDown, p)); t.invalidate()
            #expect(hides == 1 && shows == 1 && !P.hidden && PerformHold.last?.how == .lost, "a lost button: \(hides), \(shows)")

            // the control stops wanting it in the middle (as when it is torn down)
            hides = 0; shows = 0; down = true; n = 0
            let t2 = Timer(timeInterval: 0.01, repeats: true) { _ in MainActor.assumeIsolated { n += 1; NSApp.postEvent(hand.event(.leftMouseDragged, way[min(n, 20)]), atStart: false) } }
            RunLoop.main.add(t2, forMode: .common)
            var ended = 0
            PerformHold.follow(k, lock: true, active: { n < 8 }, drag: { _ in }, end: { _ in ended += 1 }); t2.invalidate()
            #expect(hides == 1 && shows == 1 && !P.hidden, "given up: \(hides), \(shows)")
            P.show(); #expect(shows == 1, "shown twice")

            // the drag is gone without a word (an exception): the button is up, so the pointer comes back by itself
            hides = 0; shows = 0; down = true
            P.hide(for: h.window); h.pump(0.7); #expect(P.hidden && hides == 1 && shows == 0, "shown while the button is down")
            down = false; h.pump(1.2); #expect(!P.hidden && shows == 1, "an abandoned drag keeps the pointer")
        }
    }
}
}
