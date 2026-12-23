import AppKit
import SummitObjC
import Testing
@testable import Summit
@testable import SummitUI

/// [r31] AppKit's display walk skips kept, hidden screens (SummitObjC `SummitVeilWalk…`): what changed in one while it was
/// hidden is drawn when it is shown, and hidden ones still catch up by themselves.
extension UIQA {
@MainActor @Suite(.serialized) struct VeilWalkTests {
    final class Drawn: NSView {
        var draws = 0
        override var wantsUpdateLayer: Bool { false }
        override func draw(_ r: NSRect) { draws += 1; NSColor.red.setFill(); r.fill() }
    }

    final class Tracked: NSView {
        var updates = 0, rects = 0
        override func updateTrackingAreas() { super.updateTrackingAreas(); updates += 1 }
        override func resetCursorRects() { rects += 1; addCursorRect(bounds, cursor: .pointingHand) }
    }

    /// [r33] Tracking areas (hover, tooltips) and cursors of a hidden screen are not looked after until it is shown.
    @Test func trackingAreasOfAHiddenScreenFollowWhenShown() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 200), styleMask: .borderless, backing: .buffered, defer: false)
            w.isReleasedWhenClosed = false
            w.alphaValue = 0
            defer { w.close() }
            let root = NSView(frame: NSRect(x: 0, y: 0, width: 300, height: 200)); root.wantsLayer = true
            w.contentView = root
            func screen() -> (NSView, Tracked) {
                let s = NSView(frame: root.bounds), d = Tracked(frame: NSRect(x: 10, y: 10, width: 50, height: 50))
                s.wantsLayer = true; s.addSubview(d); root.addSubview(s)
                return (s, d)
            }
            let (a, inA) = screen(), (b, inB) = screen()
            w.orderFront(nil)
            func pass() { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.03)); w.displayIfNeeded(); CATransaction.flush() }
            func area(_ v: NSView) { v.setFrameOrigin(NSPoint(x: v.frame.minX + 1, y: 10)) }
            pass()
            defer { NSView.veiled(a, false); NSView.veiled(b, false) }
            NSView.veiled(a, true)
            pass()
            for _ in 0..<3 {
                let n = inA.updates, m = inB.updates, skipped = SummitVeilAreasSkipped
                area(inA); area(inB)
                pass()
                #expect(inB.updates > m, "the shown screen's areas")
                #expect(inA.updates == n && SummitVeilAreasSkipped > skipped, "the hidden screen was visited")
                NSView.veiled(a, false)
                pass()
                #expect(inA.updates > n, "shown with old tracking areas")
                NSView.veiled(a, true)
                pass()
            }
        }
    }

    /// [r33] A hidden screen's views marked out of date are not drawn while the user acts; once shown, at once; left
    /// alone, by themselves.
    /// The sidebar moves the main area: hidden screens aren't drawn again for it, except what was drawn while clipped.
    @Test func movingAHiddenScreenDrawsNothing() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 200), styleMask: .borderless, backing: .buffered, defer: false)
            w.isReleasedWhenClosed = false
            w.alphaValue = 0
            defer { w.close() }
            let root = NSView(frame: NSRect(x: 0, y: 0, width: 300, height: 200)); root.wantsLayer = true
            w.contentView = root
            let main = NSView(frame: root.bounds), s = NSView(frame: root.bounds)
            main.wantsLayer = true; s.wantsLayer = true; root.addSubview(main); main.addSubview(s)
            let left = Drawn(frame: NSRect(x: 10, y: 10, width: 50, height: 50)), right = Drawn(frame: NSRect(x: 240, y: 10, width: 50, height: 50))
            for v in [left, right] { v.wantsLayer = true; s.addSubview(v) }
            w.orderFront(nil)
            func pass() { w.displayIfNeeded(); CATransaction.flush() }
            func quiet() { let end = Date(timeIntervalSinceNow: 0.8); while Date() < end { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05)); pass() } }
            pass()
            defer { NSView.veiled(s, false) }
            NSView.veiled(s, true)
            quiet()
            let l = left.draws, r = right.draws, skipped = SummitVeilMovesSkipped
            for x in [100.0, 0, 100, 0] { main.setFrameOrigin(NSPoint(x: x, y: 0)); pass() }
            quiet()
            #expect(SummitVeilMovesSkipped > skipped, "the hook isn't in place")
            #expect(left.draws == l && right.draws == r, "moved and back: drawn \(left.draws - l) + \(right.draws - r) times")
            // Changed while half of it is outside the window: whole again once back.
            main.setFrameOrigin(NSPoint(x: 40, y: 0)); right.needsDisplay = true
            quiet()
            let half = right.draws
            #expect(half > r, "a hidden screen never caught up")
            main.setFrameOrigin(.zero); pass()
            NSView.veiled(s, false); pass()
            #expect(right.draws > half, "shown with half a picture")
        }
    }

    @Test func hiddenScreensDrawLater() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 200), styleMask: .borderless, backing: .buffered, defer: false)
            w.isReleasedWhenClosed = false
            w.alphaValue = 0
            defer { w.close() }
            let root = NSView(frame: NSRect(x: 0, y: 0, width: 300, height: 200)); root.wantsLayer = true
            w.contentView = root
            let s = NSView(frame: root.bounds), shown = Drawn(frame: NSRect(x: 100, y: 10, width: 50, height: 50))
            s.wantsLayer = true; shown.wantsLayer = true
            let many = (0..<40).map { Drawn(frame: NSRect(x: 5 * $0, y: 80, width: 5, height: 5)) }
            many.forEach { $0.wantsLayer = true; s.addSubview($0) }
            root.addSubview(s); root.addSubview(shown)
            w.orderFront(nil)
            func pass() { w.displayIfNeeded(); CATransaction.flush() }
            func drawn() -> Int { many.map(\.draws).reduce(0, +) }
            pass()
            defer { NSView.veiled(s, false) }
            NSView.veiled(s, true)
            pass()
            for _ in 0..<3 {
                SummitVeilActing(0.3)
                let n = drawn(), m = shown.draws
                many.forEach { $0.layer?.setNeedsDisplay() }; shown.needsDisplay = true
                pass()
                #expect(shown.draws == m + 1 && drawn() == n, "\(drawn() - n) hidden views drawn")
                NSView.veiled(s, false)
                pass()
                #expect(drawn() >= n + many.count, "shown with \(n + many.count - drawn()) old pictures")
                NSView.veiled(s, true)
                pass()
            }
            SummitVeilActing(0.2)
            let n = drawn()
            many.forEach { $0.layer?.setNeedsDisplay() }
            pass()
            let end = Date(timeIntervalSinceNow: 4)
            while drawn() < n + many.count, Date() < end { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05)) }
            #expect(drawn() >= n + many.count, "a hidden screen never caught up")
        }
    }

    /// The rows of selected songs, found without a map of the whole list: same answer as looking for each one.
    @Test func selectedSongsKeepTheirPlaces() async throws {
        try await SharedStateGate.run {
            let app = AppModel(route: Route(.library), snapshot: true)
            app.library.apply(try UIQALibrary.payload())
            let lib = app.library, n = lib.tracks.count
            try #require(n > 20)
            let listed = Array(stride(from: n - 1, through: 0, by: -2))   // every other song, backwards
            let ids = Set([lib.tracks[listed[0]].id, lib.tracks[listed[3]].id, lib.tracks[listed.last!].id, lib.tracks[n - 2].id, "gone"])
            let got = BrowseModel.places(ids, in: listed, lib)
            var want: [String: Int] = [:]
            for id in ids { if let r = listed.firstIndex(where: { lib.tracks[$0].id == id }) { want[id] = r } }
            #expect(got == want && got.count == 3)
            #expect(BrowseModel.places([], in: listed, lib).isEmpty)
            // The table's own look-up: few ids (compared) and many (hashed) answer like the full map.
            let rows = listed.map { lib.tracks[$0] }, map = TrackTable.Coordinator.rowMap(rows)
            for some in [ids, Set(rows.prefix(9).map(\.id) + ["gone"]), []] {
                #expect(TrackTable.Coordinator.places(some, in: rows) == map.filter { some.contains($0.key) })
            }
        }
    }

    @Test func changesInAHiddenScreenAreDrawnWhenShown() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 200), styleMask: .borderless, backing: .buffered, defer: false)
            w.isReleasedWhenClosed = false
            w.alphaValue = 0
            defer { w.close() }
            let root = NSView(frame: NSRect(x: 0, y: 0, width: 300, height: 200)); root.wantsLayer = true
            w.contentView = root
            func screen() -> (NSView, Drawn) {
                let s = NSView(frame: root.bounds), d = Drawn(frame: NSRect(x: 10, y: 10, width: 50, height: 50))
                s.wantsLayer = true; d.wantsLayer = true; s.addSubview(d); root.addSubview(s)
                return (s, d)
            }
            let (a, inA) = screen(), (b, inB) = screen()
            w.orderFront(nil)
            func pass() { w.displayIfNeeded(); CATransaction.flush() }
            pass()
            #expect(inA.draws > 0 && inB.draws > 0)
            defer { NSView.veiled(a, false); NSView.veiled(b, false) }
            NSView.veiled(a, true)
            pass()   // its own first turn
            for _ in 0..<3 {
                let n = inA.draws, m = inB.draws, skipped = SummitVeilSkipped + SummitVeilDrawsHeld
                inA.needsDisplay = true; inB.needsDisplay = true
                pass()
                #expect(inB.draws == m + 1, "the shown screen draws")
                #expect(inA.draws > n || SummitVeilSkipped + SummitVeilDrawsHeld > skipped, "neither drawn nor skipped")
                NSView.veiled(a, false)
                pass()
                #expect(inA.draws > n, "shown with a stale picture")
                NSView.veiled(a, true)
                pass()
            }
            // Hidden and left alone: catches up in a later pass.
            let n = inA.draws
            inA.needsDisplay = true
            let end = Date(timeIntervalSinceNow: 2)
            while inA.draws == n, Date() < end { inB.needsDisplay = true; pass(); RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05)) }
            #expect(inA.draws > n, "a hidden screen never caught up")
        }
    }
}
}
