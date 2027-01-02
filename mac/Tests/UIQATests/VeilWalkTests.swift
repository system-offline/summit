import AppKit
import SummitKit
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

    @Test func tooltipsInVeiledSubtreeAreSuppressed() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 220), styleMask: .borderless, backing: .buffered, defer: false)
            w.isReleasedWhenClosed = false
            w.alphaValue = 0
            defer { w.close() }
            let root = NSView(frame: NSRect(x: 0, y: 0, width: 320, height: 220)); root.wantsLayer = true
            w.contentView = root
            let veiledScreen = NSView(frame: root.bounds); veiledScreen.wantsLayer = true
            let shownScreen = NSView(frame: root.bounds); shownScreen.wantsLayer = true
            let veiledView = NSView(frame: NSRect(x: 20, y: 20, width: 80, height: 40))
            let shownView = NSView(frame: NSRect(x: 120, y: 20, width: 80, height: 40))
            veiledView.toolTip = "Key lock: change the tempo"
            shownView.toolTip = "Library track"
            veiledScreen.addSubview(veiledView)
            shownScreen.addSubview(shownView)
            root.addSubview(veiledScreen)
            root.addSubview(shownScreen)
            w.orderFront(nil)
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
            w.displayIfNeeded(); CATransaction.flush()

            let mgrClass: AnyClass = try #require(NSClassFromString("NSToolTipManager"))
            let sharedSel = NSSelectorFromString("sharedToolTipManager")
            let mgr = try #require((mgrClass as AnyObject).perform(sharedSel)?.takeUnretainedValue())
            let orderOutSel = NSSelectorFromString("orderOutToolTipsImmediately:")
            let findTipSel = NSSelectorFromString("_findToolTipForView:passingTest:")
            let displaySel = NSSelectorFromString("displayToolTip:")
            let enteredSel = NSSelectorFromString("mouseEnteredToolTip:inWindow:withEvent:")
            let normalVisibleSel = NSSelectorFromString("isNormalToolTipVisible")

            let orderOutIMP = class_getMethodImplementation(object_getClass(mgr), orderOutSel)
            let orderOut = unsafeBitCast(orderOutIMP, to: (@convention(c) (AnyObject, Selector, Bool) -> Void).self)
            let findTipIMP = class_getMethodImplementation(object_getClass(mgr), findTipSel)
            let findTip = unsafeBitCast(findTipIMP, to: (@convention(c) (AnyObject, Selector, NSView, @convention(block) (AnyObject) -> Bool) -> AnyObject?).self)
            let visibleIMP = class_getMethodImplementation(object_getClass(mgr), normalVisibleSel)
            let isVisible = unsafeBitCast(visibleIMP, to: (@convention(c) (AnyObject, Selector) -> Bool).self)

            defer {
                NSView.veiled(veiledScreen, false)
                NSView.veiled(shownScreen, false)
                orderOut(mgr, orderOutSel, true)
            }
            orderOut(mgr, orderOutSel, true)

            let veiledTip = try #require(findTip(mgr, findTipSel, veiledView) { _ in true })
            let shownTip = try #require(findTip(mgr, findTipSel, shownView) { _ in true })

            NSView.veiled(veiledScreen, true)
            // Look up IMPs after NSView.veiled installs the tooltip swizzles.
            let enteredIMP = class_getMethodImplementation(object_getClass(mgr), enteredSel)
            let mouseEntered = unsafeBitCast(enteredIMP, to: (@convention(c) (AnyObject, Selector, AnyObject, AnyObject?, AnyObject?) -> Void).self)

            let before = SummitVeilTipsSkipped
            _ = mgr.perform(displaySel, with: veiledTip)
            #expect(SummitVeilTipsSkipped == before + 1, "displayToolTip: must skip views inside a veiled subtree")
            #expect(!isVisible(mgr, normalVisibleSel), "veiled tooltip must not become visible")

            mouseEntered(mgr, enteredSel, veiledTip, w, nil)
            #expect(SummitVeilTipsSkipped == before + 2, "mouseEnteredToolTip:inWindow:withEvent: must skip views inside a veiled subtree")

            let beforeShown = SummitVeilTipsSkipped
            _ = mgr.perform(displaySel, with: shownTip)
            #expect(SummitVeilTipsSkipped == beforeShown, "non-veiled tooltip must not be suppressed")

            if isVisible(mgr, normalVisibleSel) {
                NSView.veiled(shownScreen, true)
                #expect(!isVisible(mgr, normalVisibleSel), "veiling a screen must dismiss any open tooltip immediately")
            }
        }
    }

    @Test func missedTickleDuringUserActingDrawsOnUnveil() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 200), styleMask: .borderless, backing: .buffered, defer: false)
            w.isReleasedWhenClosed = false
            w.alphaValue = 0
            defer { w.close() }
            let root = NSView(frame: NSRect(x: 0, y: 0, width: 300, height: 200)); root.wantsLayer = true
            w.contentView = root
            let a = NSView(frame: root.bounds); a.wantsLayer = true
            let inA = Drawn(frame: NSRect(x: 10, y: 10, width: 50, height: 50)); inA.wantsLayer = true
            a.addSubview(inA); root.addSubview(a)
            w.orderFront(nil)
            func pass() { w.displayIfNeeded(); CATransaction.flush() }
            pass()
            defer { NSView.veiled(a, false) }
            NSView.veiled(a, true)
            pass()
            let before = inA.draws
            SummitVeilActing(0.5)
            inA.needsDisplay = true
            pass()
            #expect(inA.draws == before, "skipped while userActing during veil")
            NSView.veiled(a, false)
            pass()
            #expect(inA.draws > before, "missed tickle must draw immediately on unveil")
        }
    }

    @Test func rowStageSkipsVeiledTable() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let wasLive = RowStage.live
            RowStage.live = true
            defer { RowStage.live = wasLive }
            let tracks = (0..<40).map { Track(id: "t\($0)", artist: "A", title: "T\($0)", dur: 180) }
            let ctrl = TrackTableController(TrackTableSpec(tracks: tracks, columns: [.liked, .title, .artist, .bpm, .key, .time]))
            let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 800, height: 600), styleMask: .borderless, backing: .buffered, defer: false)
            w.isReleasedWhenClosed = false
            w.alphaValue = 0
            defer { w.close() }
            let host = NSView(frame: NSRect(x: 0, y: 0, width: 800, height: 600)); host.wantsLayer = true
            ctrl.view.frame = host.bounds
            host.addSubview(ctrl.view)
            w.contentView = host
            w.orderFront(nil)
            host.layoutSubtreeIfNeeded()
            let table = ctrl.tableView as! IceTableView
            defer { NSView.veiled(host, false) }
            NSView.veiled(host, true)
            table.reloadData()
            #expect(!table.stage.holding, "RowStage must not start or hold on a veiled table")
        }
    }

    private static func hasNonTransparentPixel(_ img: CGImage) -> Bool {
        let w = img.width, h = img.height
        guard w > 0, h > 0 else { return false }
        var buf = [UInt8](repeating: 0, count: w * h * 4)
        guard let ctx = CGContext(data: &buf, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                                  space: CGColorSpaceCreateDeviceRGB(),
                                  bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
        ctx.draw(img, in: CGRect(x: 0, y: 0, width: w, height: h))
        var i = 3
        while i < buf.count {
            if buf[i] > 0 { return true }
            i += 4
        }
        return false
    }

    private static func cgImage(of layer: CALayer?) -> CGImage? {
        guard let c = layer?.contents else { return nil }
        return CFGetTypeID(c as CFTypeRef) == CGImage.typeID ? (c as! CGImage) : nil
    }

    @Test func unveilUnderLiveDrainPauseDrawsDeferredAndRestoresVisibleRect() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            SummitVeilWalkInstall()
            SummitVeilSetDrainPaused(true)
            defer { SummitVeilSetDrainPaused(false) }

            let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 220), styleMask: .borderless, backing: .buffered, defer: false)
            w.isReleasedWhenClosed = false
            w.alphaValue = 0
            defer { w.close() }
            let root = NSView(frame: NSRect(x: 0, y: 0, width: 320, height: 220)); root.wantsLayer = true
            w.contentView = root

            let screenA = NSView(frame: root.bounds); screenA.wantsLayer = true
            let screenB = NSView(frame: root.bounds); screenB.wantsLayer = true
            let plain = Drawn(frame: NSRect(x: 10, y: 10, width: 50, height: 50)); plain.wantsLayer = true
            let cue = PKKey(PKKey.Face(title: "CUE", color: PKColor.cue, width: 34, height: 34, heroKey: true, circular: true), help: "CUE")
            cue.frame = NSRect(x: 80, y: 10, width: 34, height: 34)
            screenA.addSubview(plain)
            screenA.addSubview(cue)
            root.addSubview(screenA)
            root.addSubview(screenB)
            w.orderFront(nil)
            func pass() { w.displayIfNeeded(); CATransaction.flush() }
            pass()

            defer { NSView.veiled(screenA, false); NSView.veiled(screenB, false) }
            // Keep screenB veiled so veilCount remains > 0 when screenA is unveiled.
            NSView.veiled(screenB, true)
            NSView.veiled(screenA, true)
            pass()

            let plainBefore = plain.draws
            let cueBefore = Self.cgImage(of: cue.layer)
            SummitVeilActing(0.5)
            plain.needsDisplay = true
            cue.face.lit = true
            #expect(cue.keptDirty, "cue must be marked dirty after face change while veiled")
            pass()
            #expect(plain.draws == plainBefore, "plain view must be held while veiled")

            // Unveil while drain is paused (Live Mode / deck playing).
            NSView.veiled(screenA, false)
            #expect(screenA.layer?.isHidden == false, "unveiled screen layer must be unhidden before SummitVeilWalkSet")
            pass()

            #expect(plain.draws > plainBefore, "deferred plain view must draw on unveil even with drain paused")
            #expect(!cue.keptDirty, "CUE PKKey must finish redrawing on unveil")
            let cueCG = try #require(Self.cgImage(of: cue.layer), "CUE PKKey must keep CGImage layer.contents")
            #expect(cueCG !== cueBefore, "CUE PKKey must render a fresh CGImage for the updated lit state on unveil")
            #expect(Self.hasNonTransparentPixel(cueCG), "CUE PKKey layer.contents must contain rendered pixels")

            // NS_viewVisibleRectDidChange on unveiled screen must not be skipped (shownLast removed).
            let movesBefore = SummitVeilMovesSkipped
            let sel = NSSelectorFromString("NS_viewVisibleRectDidChange")
            if let l = plain.layer, l.responds(to: sel) {
                l.perform(sel)
            }
            #expect(SummitVeilMovesSkipped == movesBefore, "visibleRect must never be suppressed on an unveiled screen")
        }
    }

    @Test func hiddenChildDeferredDuringVeilDrawsWhenUnhiddenLater() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            SummitVeilWalkInstall()
            SummitVeilSetDrainPaused(true)
            defer { SummitVeilSetDrainPaused(false) }

            let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 220), styleMask: .borderless, backing: .buffered, defer: false)
            w.isReleasedWhenClosed = false
            w.alphaValue = 0
            defer { w.close() }
            let root = NSView(frame: NSRect(x: 0, y: 0, width: 320, height: 220)); root.wantsLayer = true
            w.contentView = root

            let screen = NSView(frame: root.bounds); screen.wantsLayer = true
            let child = NSView(frame: NSRect(x: 0, y: 0, width: 200, height: 100)); child.wantsLayer = true
            let plain = Drawn(frame: NSRect(x: 10, y: 10, width: 50, height: 50)); plain.wantsLayer = true
            let slip = PKKey(PKKey.Face(title: "SLIP", role: .toggle, color: PKColor.cyan, width: 44, height: 20, matte: true), help: "SLIP")
            slip.frame = NSRect(x: 80, y: 10, width: 44, height: 20)
            child.addSubview(plain)
            child.addSubview(slip)
            screen.addSubview(child)
            root.addSubview(screen)
            w.orderFront(nil)
            func pass() { w.displayIfNeeded(); CATransaction.flush() }
            pass()

            defer { NSView.veiled(screen, false) }
            NSView.veiled(screen, true)
            pass()
            let plainBefore = plain.draws
            let slipBefore = Self.cgImage(of: slip.layer)
            SummitVeilActing(0.5)
            // Dirty and run a display pass while child is still unhidden so veilDisplay holds plain.layer in `later`.
            plain.needsDisplay = true
            slip.face.lit = true
            pass()
            #expect(plain.draws == plainBefore, "plain view must be deferred into later while veiled")
            #expect(slip.keptDirty, "SLIP PKKey must remain dirty while veiled")

            // Hide child before unveiling (so drawShown sees isHiddenOrHasHiddenAncestor == true), then unhide later.
            child.isHidden = true
            NSView.veiled(screen, false)
            pass()
            child.isHidden = false
            pass()

            #expect(plain.draws > plainBefore, "hidden child plain view deferred during veil must draw when unhidden")
            #expect(!slip.keptDirty, "hidden child SLIP PKKey must finish redrawing when unhidden")
            let slipCG = try #require(Self.cgImage(of: slip.layer), "hidden child SLIP PKKey must draw into layer.contents on unhide")
            #expect(slipCG !== slipBefore, "hidden child SLIP PKKey must render updated CGImage when unhidden")
            #expect(Self.hasNonTransparentPixel(slipCG), "hidden child SLIP PKKey must have non-transparent pixels")
        }
    }

    @Test func zeroInitializedControlsDrawAfterResizeAndUnhide() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            final class TrackedLKButton: LKView {
                var draws = 0
                override init(frame: NSRect) {
                    super.init(frame: frame)
                    layerContentsRedrawPolicy = .onSetNeedsDisplay
                }
                required init?(coder: NSCoder) { fatalError() }
                override func draw(_ dirtyRect: NSRect) {
                    draws += 1
                    NSColor.white.setFill()
                    bounds.fill()
                }
            }

            let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 260), styleMask: .borderless, backing: .buffered, defer: false)
            w.isReleasedWhenClosed = false
            w.alphaValue = 0
            defer { w.close() }
            let root = NSView(frame: NSRect(x: 0, y: 0, width: 400, height: 260)); root.wantsLayer = true
            w.contentView = root

            let padMode = PKPadModeKey(d: 0)
            padMode.mode = .beatJump
            padMode.isHidden = true

            let rangeBtn = PKRangeButton()
            rangeBtn.text = "±6"
            rangeBtn.isHidden = true

            let sym = PKSymbolView("repeat", size: 10, color: PKColor.hi)
            let icon = PKIconButton("eject", size: 11, help: "Eject") {}
            let art = PKArtView(size: 38)
            art.frame = .zero
            art.set(id: "missing-test-id")
            let key = PKKey(PKKey.Face(title: "CUE", color: PKColor.cue, width: 34, height: 34, heroKey: true, circular: true), help: "CUE")
            let lkBtn = LKButton("TEST", kind: .outline, compact: true)
            let lkSeg = LKSegmented<Int>()
            lkSeg.options = [(0, "A"), (1, "B")]
            lkSeg.selection = 0
            let trackedLK = TrackedLKButton(frame: .zero)

            let all: [NSView] = [padMode, rangeBtn, sym, icon, art, key, lkBtn, lkSeg, trackedLK]
            for v in all { root.addSubview(v) }
            w.orderFront(nil)
            w.displayIfNeeded(); CATransaction.flush()

            padMode.frame = NSRect(x: 10, y: 10, width: 70, height: 24); padMode.isHidden = false
            rangeBtn.frame = NSRect(x: 90, y: 10, width: 32, height: 18); rangeBtn.isHidden = false
            sym.frame = NSRect(x: 130, y: 10, width: 16, height: 16)
            icon.frame = NSRect(x: 160, y: 10, width: 27, height: 25)
            art.frame = NSRect(x: 200, y: 10, width: 38, height: 38)
            key.frame = NSRect(x: 250, y: 10, width: 34, height: 34)
            lkBtn.frame = NSRect(x: 10, y: 60, width: 80, height: 24)
            lkSeg.frame = NSRect(x: 100, y: 60, width: 80, height: 22)
            trackedLK.frame = NSRect(x: 190, y: 60, width: 60, height: 24)

            w.displayIfNeeded(); CATransaction.flush()

            let keptControls: [(String, PKView)] = [
                ("PKPadModeKey", padMode), ("PKRangeButton", rangeBtn), ("PKSymbolView", sym),
                ("PKIconButton", icon), ("PKArtView", art), ("PKKey", key)
            ]
            for (name, v) in keptControls {
                #expect(!v.keptDirty, "\(name) must not remain dirty after resize/unhide")
                let cg = try #require(Self.cgImage(of: v.layer), "\(name) must render non-nil CGImage after resize/unhide")
                #expect(Self.hasNonTransparentPixel(cg), "\(name) rendered pixels must be non-empty")
            }
            #expect(trackedLK.draws > 0, "LKView subclass with .onSetNeedsDisplay must draw after resize from .zero")
            #expect(lkBtn.frame.size == NSSize(width: 80, height: 24) && !lkBtn.needsDisplay)
            #expect(lkSeg.frame.size == NSSize(width: 80, height: 22) && !lkSeg.needsDisplay)

            // Verify PKArtView retries once cache attaches, and does not storm redraws on missing art.
            let cache = ArtCache(api: APIClient())
            art.cache = cache
            let keptBeforeRetry = PKKeptDraw.count
            art.set(id: "missing-test-id")
            try await Task.sleep(for: .milliseconds(50))
            w.displayIfNeeded(); CATransaction.flush()
            let afterFirstMissing = PKKeptDraw.count
            art.set(id: "missing-test-id")
            try await Task.sleep(for: .milliseconds(50))
            w.displayIfNeeded(); CATransaction.flush()
            #expect(PKKeptDraw.count == afterFirstMissing, "PKArtView must not redraw-storm on repeated missing-art refreshes (before=\(keptBeforeRetry), after1=\(afterFirstMissing), after2=\(PKKeptDraw.count))")
        }
    }

    @Test func performFourDeckAllButtonsRenderedAfterVeilAndSwitch() async throws {
        try await SharedStateGate.run {
            try await PerformLayoutTests.withDefaults {
                UIQAEnv.setUp()
                let m = PerformModel.shared
                defer { m.deckCount = 2; SummitVeilSetDrainPaused(false) }
                m.deckCount = 2
                try await PerformLayoutTests.load(4)
                let app = AppModel(route: Route(.perform), snapshot: true)
                app.library.apply(try UIQALibrary.payload())
                let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
                defer { h.close() }
                await Task.yield()
                h.pump(0.8)

                let screen = try #require(ControllersAppKitTests.find(h.host, PKScreenView.self))
                SummitVeilSetDrainPaused(true)
                NSView.veiled(screen, true)
                m.setDeckCount(4)
                h.pump(0.2)
                NSView.veiled(screen, false)
                h.pump(0.6)
                h.host.layoutSubtreeIfNeeded()
                h.window.displayIfNeeded()
                CATransaction.flush()

                var missing: [String] = []
                var dirty: [String] = []
                var blank: [String] = []
                var checkedKeys = 0
                @MainActor func walk(_ v: NSView) {
                    if v.isHidden { return }
                    if let pk = v as? PKView, pk.keepsContents, pk.bounds.width >= 1, pk.bounds.height >= 1 {
                        if pk is PKKey { checkedKeys += 1 }
                        if pk.keptDirty {
                            dirty.append("\(type(of: pk))@\((pk as? PKKey)?.face.title ?? "?")(\(Int(pk.bounds.width))x\(Int(pk.bounds.height)))")
                        }
                        if let cg = Self.cgImage(of: pk.layer) {
                            if !Self.hasNonTransparentPixel(cg) {
                                blank.append("\(type(of: pk))@\((pk as? PKKey)?.face.title ?? "?")(\(Int(pk.bounds.width))x\(Int(pk.bounds.height)))")
                            }
                        } else {
                            missing.append("\(type(of: pk))@\((pk as? PKKey)?.face.title ?? "?")(\(Int(pk.bounds.width))x\(Int(pk.bounds.height)))")
                        }
                    }
                    for s in v.subviews { walk(s) }
                }
                walk(screen)
                #expect(checkedKeys >= 30, "expected >= 30 visible PKKey controls across 4 decks, found \(checkedKeys)")
                #expect(missing.isEmpty, "visible kept controls missing layer.contents: \(missing)")
                #expect(dirty.isEmpty, "visible kept controls remained keptDirty: \(dirty)")
                #expect(blank.isEmpty, "visible kept controls rendered blank pixels: \(blank)")
            }
        }
    }
}
}
