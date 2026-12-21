import AppKit
import ObjectiveC
import SummitObjC
import UniformTypeIdentifiers
import SummitKit
import SummitUI
import SwiftUI

// Scripted-input UI tests, in process (mac/UITests/run.sh). The app builds real NSEvents (mouse down / drag / up,
// scroll, magnify, keys) and posts them to its own invisible window, so AppKit and SwiftUI run their normal event
// handling: hit testing, gestures, NSTableView tracking loops, menus' key equivalents. No Accessibility or
// screen-recording permission, and the user's real mouse and keyboard never reach the window (it ignores mouse
// events from the window server and is never really key). Test-only shims, installed when SUMMIT_UITEST is set:
// NSApplication.isActive reports true, and NSEvent.pressedMouseButtons / mouseLocation report the synthetic mouse
// (SwiftUI gestures check the window server's button state, so without this a tap or knob drag never fires).
//
// Drag and drop: a real NSDraggingSession follows the hardware mouse, which a test must not use. While tests run,
// `NSView.beginDraggingSession(with:event:source:)` is swapped for a recorder: the drag source still starts its drag
// from synthetic events exactly as it would for a user, the driver captures the dragged items, puts them on a private
// pasteboard and delivers them to the drop target under the end point through its NSDraggingDestination methods
// (draggingEntered / draggingUpdated / prepare / perform / conclude) with a stand-in NSDraggingInfo. That exercises
// both ends (what the source puts on the pasteboard, and the target's hit testing, validation and handling).

/// Points are in window coordinates with the origin at the top left (like SwiftUI), unless noted.
@MainActor
final class UIDriver {
    let window: SummitWindow
    private var eventNumber = 0
    static var captured: (items: [NSDraggingItem], source: NSDraggingSource, view: NSView)?
    static let pasteboard = NSPasteboard(name: NSPasteboard.Name("com.willlauer.summit.uitest.drag"))

    init(window: SummitWindow) { self.window = window }

    var height: CGFloat { window.frame.height }
    func flip(_ p: CGPoint) -> NSPoint { NSPoint(x: p.x, y: height - p.y) }
    var now: TimeInterval { ProcessInfo.processInfo.systemUptime }

    /// Runs an AppKit call, turning an Objective-C exception into a failed check (instead of a lost test task).
    @discardableResult
    func objc(_ what: String, _ body: () -> Void) -> Bool {
        if let e = SummitTryObjC(body) {
            UITest.check(false, "no exception in \(what)", "\(e.name.rawValue): \(e.reason ?? "")")
            return false
        }
        return true
    }

    // MARK: waiting

    func wait(_ s: Double) async { try? await Task.sleep(for: .seconds(s)) }

    /// Polls `cond` every 20 ms until true or the timeout; returns whether it became true.
    @discardableResult
    func until(_ timeout: Double = 3, _ cond: () -> Bool) async -> Bool {
        let end = now + timeout
        while now < end {
            if cond() { return true }
            try? await Task.sleep(for: .milliseconds(20))
        }
        return cond()
    }

    /// Let SwiftUI / AppKit settle (layout, async state).
    func settle(_ s: Double = 0.15) async {
        await wait(s)
        objc("layout / display") {
            window.contentView?.layoutSubtreeIfNeeded()
            window.displayIfNeeded()
        }
    }

    /// One pass of the main run loop (SwiftUI applies pending changes from a run-loop observer).
    nonisolated static func pumpRunLoop() { _ = CFRunLoopRunInMode(.defaultMode, 0, true) }
    /// Runs the main run loop for `s` seconds without suspending (sources, timers and the main queue run).
    nonisolated static func pump(_ s: Double) {
        let end = CFAbsoluteTimeGetCurrent() + s
        while CFAbsoluteTimeGetCurrent() < end { _ = CFRunLoopRunInMode(.defaultMode, end - CFAbsoluteTimeGetCurrent(), true) }
    }

    // MARK: mouse

    func mouseEvent(_ type: NSEvent.EventType, _ p: CGPoint, clicks: Int = 1, mods: NSEvent.ModifierFlags = []) -> NSEvent {
        // As the window server numbers them: a press and its drags and release share one number.
        if [.leftMouseDown, .rightMouseDown, .otherMouseDown, .mouseMoved].contains(type) { eventNumber += 1 }
        return NSEvent.mouseEvent(with: type, location: flip(p), modifierFlags: mods, timestamp: now,
                                  windowNumber: window.windowNumber, context: nil, eventNumber: eventNumber,
                                  clickCount: clicks, pressure: type == .leftMouseUp || type == .rightMouseUp ? 0 : 1)!
    }

    /// The synthetic mouse: buttons held and position (screen coordinates), for NSEvent.pressedMouseButtons / mouseLocation.
    nonisolated(unsafe) static var buttons = 0
    nonisolated(unsafe) static var mouseScreen = NSPoint.zero

    func post(_ e: NSEvent) {
        switch e.type {
        case .leftMouseDown: Self.buttons |= 1
        case .leftMouseUp: Self.buttons &= ~1
        case .rightMouseDown: Self.buttons |= 2
        case .rightMouseUp: Self.buttons &= ~2
        default: break
        }
        if e.window != nil { Self.mouseScreen = window.convertPoint(toScreen: e.locationInWindow) }
        NSApp.postEvent(e, atStart: false)
    }

    func click(_ p: CGPoint, count: Int = 1, mods: NSEvent.ModifierFlags = []) async {
        post(mouseEvent(.mouseMoved, p, clicks: 0, mods: mods))   // the hand arrives first (hover state, tracking areas)
        await wait(0.03)
        for c in 1...count {
            post(mouseEvent(.leftMouseDown, p, clicks: c, mods: mods))
            await wait(0.03)
            post(mouseEvent(.leftMouseUp, p, clicks: c, mods: mods))
            await wait(0.05)
        }
        await settle(0.1)
    }

    /// The views under `p`, innermost first (debugging).
    func hitChain(_ p: CGPoint) -> [String] {
        guard let root = window.contentView?.superview else { return [] }
        var v = root.hitTest(root.convert(flip(p), from: nil))
        var out: [String] = []
        while let x = v { out.append("\(Swift.type(of: x))".prefix(60) + ""); v = x.superview }
        return out
    }

    func doubleClick(_ p: CGPoint, mods: NSEvent.ModifierFlags = []) async { await click(p, count: 2, mods: mods) }

    func rightClick(_ p: CGPoint) async {
        post(mouseEvent(.rightMouseDown, p))
        await wait(0.03)
        post(mouseEvent(.rightMouseUp, p))
        await settle()
    }

    /// Press at `from`, move to `to` in `steps` (≈120 Hz), release. If the press started a drag session, the
    /// captured items are dropped on the view under `to` (see the file comment) before the release.
    /// Returns the drop result: nil when no drag session started, else whether the target accepted it.
    @discardableResult
    func drag(from: CGPoint, to: CGPoint, steps: Int = 12, mods: NSEvent.ModifierFlags = [], hold: Double = 0, hover: Double = 0.1) async -> Bool? {
        await path([from, to], steps: steps, mods: mods, hold: hold, hover: hover)
    }

    typealias Captured = (items: [NSDraggingItem], source: NSDraggingSource, view: NSView)

    /// Press at the first point, move through the others, release at the last (a lasso, a scrub, a drag). If a drag
    /// session starts on the way, its items are dropped at the last point. Returns the drop result (nil: no session).
    @discardableResult
    func path(_ pts: [CGPoint], steps: Int = 12, mods: NSEvent.ModifierFlags = [], hold: Double = 0, hover: Double = 0.1) async -> Bool? {
        guard let first = pts.first, let last = pts.last else { return nil }
        if let c = await startDrag(pts, steps: steps, mods: mods, hold: hold) {
            return await deliverDrop(c, at: last, hover: hover)
        }
        _ = first
        post(mouseEvent(.leftMouseUp, last, mods: mods))
        await settle(0.2)
        return nil
    }

    /// Press and move along `pts` without releasing; returns the drag session's items if one started (the release
    /// is left to the caller: `deliverDrop` then `release`).
    func startDrag(_ pts: [CGPoint], steps: Int = 12, mods: NSEvent.ModifierFlags = [], hold: Double = 0) async -> Captured? {
        Self.captured = nil
        post(mouseEvent(.leftMouseDown, pts[0], mods: mods))
        await wait(0.03 + hold)
        var prev = pts[0]
        outer: for target in pts.dropFirst() {
            for i in 1...steps {
                let f = CGFloat(i) / CGFloat(steps)
                let p = CGPoint(x: prev.x + (target.x - prev.x) * f, y: prev.y + (target.y - prev.y) * f)
                post(mouseEvent(.leftMouseDragged, p, mods: mods))
                await wait(0.008)
                if Self.captured != nil { break outer }
            }
            prev = target
        }
        await wait(0.05)
        let c = Self.captured
        Self.captured = nil
        // The source may still be tracking the mouse (NSTableView waits for the button to come up after starting a
        // session): release now. Drop targets don't look at the button.
        if c != nil { post(mouseEvent(.leftMouseUp, prev)); await settle(0.1) }
        return c
    }

    func release(at p: CGPoint) async { await settle(0.1) }   // startDrag already released

    /// Hand-made pasteboard drop (e.g. Finder-like), without a source: puts `ids` on the private pasteboard.
    @discardableResult
    func dropTracks(_ ids: [String], at p: CGPoint, source: NSDraggingSource? = nil, hover: Double = 0.1) async -> Bool {
        let item = NSDraggingItem(pasteboardWriter: TrackDrag.pasteboardItem(ids: ids, titles: ids.joined(separator: "\n")))
        return await deliverDrop((items: [item], source: source ?? UIDriverSource.shared, view: window.contentView!), at: p, hover: hover)
    }

    /// Where a drop at `p` lands, as the window server decides: the frontmost (deepest, then smallest) visible view
    /// under the point registered for a type the pasteboard's types conform to. SwiftUI's `.onDrop` areas are
    /// `_PlatformDraggingDestinationView`s that don't take part in hit testing, so this searches all subviews.
    func dropTarget(at p: CGPoint, types: [NSPasteboard.PasteboardType]) -> NSView? {
        let offered = types.compactMap { UTType($0.rawValue) }
        func accepts(_ v: NSView) -> Bool {
            v.registeredDraggedTypes.contains { r in
                types.contains(r) || UTType(r.rawValue).map { rt in offered.contains { $0.conforms(to: rt) } } ?? false
            }
        }
        var best: (NSView, Int, CGFloat)?
        func walk(_ v: NSView, depth: Int) {
            guard !v.isHidden, v.alphaValue > 0 else { return }
            let f = frame(of: v)
            if accepts(v), f.contains(p), v.visibleRect.width > 0 {
                let area = f.width * f.height
                if best == nil || depth > best!.1 || (depth == best!.1 && area < best!.2) { best = (v, depth, area) }
            }
            for s in v.subviews { walk(s, depth: depth + 1) }
        }
        if let c = window.contentView { walk(c, depth: 0) }
        return best?.0
    }

    /// Hover captured items over `p` for `hover` seconds and leave without dropping (spring-loading).
    func deliverDropHoverOnly(_ c: Captured, at p: CGPoint, hover: Double) async -> Bool {
        let pb = Self.pasteboard
        pb.clearContents()
        writeItems(c, to: pb)
        let info = UIDraggingInfo(pasteboard: pb, source: c.source, location: flip(p), window: window)
        guard let target = dropTarget(at: p, types: pb.types ?? []) else { return false }
        trace("hover: entered \(Swift.type(of: target))")
        objc("draggingEntered") { _ = target.draggingEntered(info) }
        trace("hover: entered done")
        let end = now + hover
        while now < end {
            objc("draggingUpdated") { _ = target.draggingUpdated(info) }
            await wait(0.05)
        }
        trace("hover: exit")
        objc("draggingExited") { target.draggingExited(info) }
        await settle(0.3)
        return true
    }

    /// Drop captured items at `p` after hovering `hover` seconds (spring-loading needs ~0.6 s).
    /// Puts the captured drag items on the test pasteboard. A pasteboard item can belong to one pasteboard only, so
    /// NSPasteboardItems are copied (a capture can be dropped more than once).
    func writeItems(_ c: Captured, to pb: NSPasteboard) {
        let objects: [NSPasteboardWriting] = c.items.map { d in
            guard let item = d.item as? NSPasteboardItem else { return d.item as! NSPasteboardWriting }
            let copy = NSPasteboardItem()
            for t in item.types { if let data = item.data(forType: t) { copy.setData(data, forType: t) } }
            return copy
        }
        objc("pasteboard write") { _ = pb.writeObjects(objects) }
    }

    func deliverDrop(_ c: Captured, at p: CGPoint, hover: Double = 0.1) async -> Bool {
        let pb = Self.pasteboard
        pb.clearContents()
        writeItems(c, to: pb)
        let types = pb.types ?? []
        let info = UIDraggingInfo(pasteboard: pb, source: c.source, location: flip(p), window: window)
        let session = UIDriver.dummySession
        guard let target = dropTarget(at: p, types: types) else {
            c.source.draggingSession?(session, endedAt: .zero, operation: [])
            var chain: [String] = []
            var v = window.contentView!.hitTest(window.contentView!.superview?.convert(flip(p), from: nil) ?? flip(p))
            while let x = v { chain.append("\(Swift.type(of: x)):\(x.registeredDraggedTypes.map(\.rawValue))"); v = x.superview }
            log("    (drop: no target under \(p) for \(types.map(\.rawValue)); chain \(chain))")
            return false
        }
        trace("drop: \(Swift.type(of: target)) at \(p)")
        var op: NSDragOperation = []
        objc("draggingEntered") { op = target.draggingEntered(info) }
        await wait(0.03)
        // Updates while the hand settles over the target (SwiftUI and NSTableView validate on update).
        let end = now + max(hover, 0.09)
        repeat {
            objc("draggingUpdated") { op = target.draggingUpdated(info) }
            await wait(0.03)
        } while now < end
        var ok = false
        trace("drop: op \(op.rawValue)")
        objc("drop") {
            if op != [] {
                if target.prepareForDragOperation(info) {
                    ok = target.performDragOperation(info)
                    target.concludeDragOperation(info)
                }
            } else {
                target.draggingExited(info)
            }
        }
        trace("drop: performed \(ok)")
        if target.responds(to: #selector(NSDraggingDestination.draggingEnded(_:))) { objc("draggingEnded") { target.draggingEnded(info) } }
        trace("drop: source end")
        let endOp: NSDragOperation = ok ? (op.contains(.move) ? .move : .copy) : []
        objc("drag source end") { c.source.draggingSession?(session, endedAt: .zero, operation: endOp) }
        trace("drop: done")
        await settle(0.3)
        return ok
    }

    static var dummySession: NSDraggingSession { dummySessionUnsafe }

    /// Swap NSView.beginDraggingSession for the recorder (once, only in UI-test runs).
    static func installDragCapture() {
        let a = class_getInstanceMethod(NSView.self, #selector(NSView.beginDraggingSession(with:event:source:)))!
        let b = class_getInstanceMethod(NSView.self, #selector(NSView.uitest_beginDraggingSession(with:event:source:)))!
        method_exchangeImplementations(a, b)
        // The app is never activated in a test run (that would take the user's keyboard), but SwiftUI treats every click
        // in an inactive app as a first click that only activates it: report the app as active.
        let c = class_getInstanceMethod(NSApplication.self, #selector(getter: NSApplication.isActive))!
        let d = class_getInstanceMethod(NSApplication.self, #selector(NSApplication.uitest_isActive))!
        method_exchangeImplementations(c, d)
        // SwiftUI gestures check the window server's button state; report the synthetic one.
        let e = class_getClassMethod(NSEvent.self, #selector(getter: NSEvent.pressedMouseButtons))!
        let f = class_getClassMethod(NSEvent.self, #selector(NSEvent.uitest_pressedMouseButtons))!
        method_exchangeImplementations(e, f)
        let g = class_getClassMethod(NSEvent.self, #selector(getter: NSEvent.mouseLocation))!
        let h = class_getClassMethod(NSEvent.self, #selector(NSEvent.uitest_mouseLocation))!
        method_exchangeImplementations(g, h)
    }

    // MARK: scroll / magnify

    /// A trackpad scroll (pixels; positive dy scrolls content down like a two-finger swipe up) at `p`.
    func scroll(at p: CGPoint, dx: Int32 = 0, dy: Int32, steps: Int = 6, mods: NSEvent.ModifierFlags = []) async {
        for _ in 0..<steps {
            guard let cg = CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2,
                                   wheel1: dy / Int32(steps), wheel2: dx / Int32(steps), wheel3: 0) else { return }
            cg.setIntegerValueField(.scrollWheelEventIsContinuous, value: 1)
            // No gesture phases: hand-made phased events upset NSScrollView's elastic/momentum tracking (an exception
            // that drops queued main-queue work). Continuous pixel deltas are what the views read.
            if !mods.isEmpty { cg.flags = CGEventFlags(rawValue: UInt64(mods.rawValue)) }
            if let e = locate(cg, p) {
                objc("scroll") { window.sendEvent(e) }
            }
            await wait(0.008)
        }
        await settle()
    }

    /// A trackpad pinch at `p`: `total` magnification (0.5 = +50 %) spread over `steps` events.
    /// Returns false if the system wouldn't build magnify events from CGEvents.
    @discardableResult
    func magnify(at p: CGPoint, by total: Double, steps: Int = 8) async -> Bool {
        for i in 0..<steps {
            guard let cg = CGEvent(source: nil) else { return false }
            cg.type = CGEventType(rawValue: 29)!                                           // NSEventTypeGesture
            cg.setIntegerValueField(CGEventField(rawValue: 110)!, value: 8)                // HID type: zoom
            cg.setDoubleValueField(CGEventField(rawValue: 113)!, value: total / Double(steps))  // magnification
            cg.setIntegerValueField(CGEventField(rawValue: 132)!, value: i == 0 ? 1 : (i == steps - 1 ? 4 : 2))
            guard let e = locate(cg, p), e.type == .magnify else { return false }
            objc("magnify") { window.sendEvent(e) }
            await wait(0.008)
        }
        await settle()
        return true
    }

    /// Give a CGEvent this window's position (as a screen position), as an NSEvent.
    private func locate(_ cg: CGEvent, _ p: CGPoint) -> NSEvent? {
        let screenPt = window.convertPoint(toScreen: flip(p))
        let primaryH = NSScreen.screens.first?.frame.height ?? 0
        cg.location = CGPoint(x: screenPt.x, y: primaryH - screenPt.y)
        // No window fields: the NSEvent then has no window and its locationInWindow is the screen position, which
        // equals the window position because the test window sits at the main screen's origin.
        cg.timestamp = CGEventTimestamp(now * 1e9)
        return NSEvent(cgEvent: cg)
    }

    // MARK: keys

    enum Key: UInt16 { case a = 0, s = 1, d = 2, z = 6, n = 45, r = 15, f = 3, l = 37, returnKey = 36, tab = 48, space = 49,
        delete = 51, escape = 53, left = 123, right = 124, down = 125, up = 126, forwardDelete = 117 }

    /// A key press as the user would make it: window-wide keys first (AppDelegate.handleKey), then menu key
    /// equivalents, then the first responder.
    func key(_ k: Key, chars: String? = nil, mods: NSEvent.ModifierFlags = [], delegate: AppDelegate) async {
        let c: String = chars ?? {
            switch k {
            case .returnKey: return "\r"
            case .space: return " "
            case .delete: return "\u{7f}"
            case .escape: return "\u{1b}"
            case .tab: return "\t"
            case .forwardDelete: return String(UnicodeScalar(NSDeleteFunctionKey)!)
            case .left: return String(UnicodeScalar(NSLeftArrowFunctionKey)!)
            case .right: return String(UnicodeScalar(NSRightArrowFunctionKey)!)
            case .up: return String(UnicodeScalar(NSUpArrowFunctionKey)!)
            case .down: return String(UnicodeScalar(NSDownArrowFunctionKey)!)
            default: return String(describing: k).prefix(1).lowercased()
            }
        }()
        func ev(_ t: NSEvent.EventType) -> NSEvent {
            NSEvent.keyEvent(with: t, location: .zero, modifierFlags: mods, timestamp: now, windowNumber: window.windowNumber,
                             context: nil, characters: c, charactersIgnoringModifiers: c, isARepeat: false, keyCode: k.rawValue)!
        }
        let down = ev(.keyDown)
        objc("key \(k)") {
            if let e = delegate.handleKey(down) {
                if !(mods.contains(.command) && menuKey(e)) {
                    if !window.performKeyEquivalent(with: e) { window.sendEvent(e) }
                }
            }
        }
        await wait(0.02)
        let up = ev(.keyUp)
        objc("key up") { window.sendEvent(up) }
        await settle(0.1)
    }

    /// A menu key equivalent. Items with a target (Summit's own) fire through NSMenu; nil-targeted standard items
    /// (Undo, Redo, Select All…) go up this window's responder chain, then to the window and its delegate, as
    /// NSApp.sendAction would for a real key window.
    private func menuKey(_ e: NSEvent) -> Bool {
        let mods = e.modifierFlags.intersection([.command, .shift, .option, .control])
        let key = (e.charactersIgnoringModifiers ?? "").lowercased()
        func find(_ m: NSMenu) -> NSMenuItem? {
            for i in m.items {
                if let sub = i.submenu, let f = find(sub) { return f }
                if i.keyEquivalent.lowercased() == key, i.keyEquivalentModifierMask.intersection([.command, .shift, .option, .control]) == mods { return i }
            }
            return nil
        }
        guard let menu = NSApp.mainMenu, let item = find(menu), let action = item.action else { return false }
        if let t = item.target { return NSApp.sendAction(action, to: t, from: item) }
        if let r = window.firstResponder, r.tryToPerform(action, with: item) { return true }
        if window.tryToPerform(action, with: item) { return true }
        if action == Selector(("undo:")), let um = window.undoManager, um.canUndo { um.undo(); return true }
        if action == Selector(("redo:")), let um = window.undoManager, um.canRedo { um.redo(); return true }
        return false
    }

    /// Type text into the first responder (a focused field).
    func type(_ text: String) async {
        for ch in text {
            let s = String(ch)
            let e = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: now, windowNumber: window.windowNumber,
                                     context: nil, characters: s, charactersIgnoringModifiers: s, isARepeat: false, keyCode: 0)!
            objc("typing") { window.sendEvent(e) }
            await wait(0.005)
        }
        await settle(0.1)
    }

    // MARK: finding things

    func views<T: NSView>(_ type: T.Type, in root: NSView? = nil) -> [T] {
        var out: [T] = []
        func walk(_ v: NSView) {
            if let t = v as? T { out.append(t) }
            v.subviews.forEach(walk)
        }
        if let r = root ?? window.contentView { walk(r) }
        return out
    }

    /// Visible tables, biggest first.
    func tables() -> [NSTableView] {
        views(NSTableView.self).filter { $0.window != nil && !$0.isHiddenOrHasHiddenAncestor && $0.visibleRect.width > 20 }
            .sorted { $0.visibleRect.width * $0.visibleRect.height > $1.visibleRect.width * $1.visibleRect.height }
    }

    /// Centre of a table row (optionally of one column), scrolled into view, in top-left window coordinates.
    func point(row: Int, in table: NSTableView, column: Int? = nil) -> CGPoint {
        table.scrollRowToVisible(row)
        table.enclosingScrollView?.layoutSubtreeIfNeeded()
        var r = table.rect(ofRow: row)
        if let column, column < table.numberOfColumns { r = r.intersection(table.rect(ofColumn: column)) }
        let w = table.convert(NSPoint(x: r.midX, y: r.midY), to: nil)
        return CGPoint(x: w.x, y: height - w.y)
    }

    func frame(of v: NSView) -> CGRect {
        let r = v.convert(v.bounds, to: nil)
        return CGRect(x: r.minX, y: height - r.maxY, width: r.width, height: r.height)
    }

    func center(_ r: CGRect) -> CGPoint { CGPoint(x: r.midX, y: r.midY) }

    /// A `.uiAnchor` element's frame, waiting up to `timeout` for it to appear.
    func anchor(_ id: String, timeout: Double = 2) async -> CGRect? {
        await until(timeout) { UIAnchors.collectAppKit(); return UIAnchors.frames[id] != nil }
        return UIAnchors.frames[id]
    }

    // MARK: log

    func log(_ s: String) { print(s); fflush(stdout) }
    func trace(_ s: String) { if ProcessInfo.processInfo.environment["SUMMIT_UITEST_VERBOSE"] != nil { log("    · " + s) } }
}

extension NSView {
    /// Stands in for beginDraggingSession during UI tests (swapped in by UIDriver.installDragCapture).
    @objc func uitest_beginDraggingSession(with items: [NSDraggingItem], event: NSEvent, source: NSDraggingSource) -> NSDraggingSession {
        MainActor.assumeIsolated { UIDriver.captured = (items, source, self) }
        return UIDriver.dummySessionUnsafe
    }
}

/// Source for hand-made drops (Finder-like): allows copy.
final class UIDriverSource: NSObject, NSDraggingSource {
    @MainActor static let shared = UIDriverSource()
    func draggingSession(_ s: NSDraggingSession, sourceOperationMaskFor c: NSDraggingContext) -> NSDragOperation { .copy }
}

/// The NSDraggingInfo a drop target sees during a test drop.
final class UIDraggingInfo: NSObject, NSDraggingInfo {
    let pb: NSPasteboard
    let source: NSDraggingSource
    let location: NSPoint
    weak var win: NSWindow?
    init(pasteboard: NSPasteboard, source: NSDraggingSource, location: NSPoint, window: NSWindow) {
        pb = pasteboard; self.source = source; self.location = location; win = window
    }
    var draggingDestinationWindow: NSWindow? { win }
    var draggingSourceOperationMask: NSDragOperation {
        source.draggingSession(UIDriver.dummySessionUnsafe, sourceOperationMaskFor: .withinApplication)
    }
    var draggingLocation: NSPoint { location }
    var draggedImageLocation: NSPoint { location }
    var draggedImage: NSImage? { nil }
    var draggingPasteboard: NSPasteboard { pb }
    var draggingSource: Any? { source }
    var draggingSequenceNumber: Int { 4242 }
    func slideDraggedImage(to screenPoint: NSPoint) {}
    var draggingFormation: NSDraggingFormation = .none
    var animatesToDestination = false
    var numberOfValidItemsForDrop = 1
    func enumerateDraggingItems(options enumOpts: NSDraggingItemEnumerationOptions = [], for view: NSView?,
                                classes classArray: [AnyClass], searchOptions: [NSPasteboard.ReadingOptionKey: Any] = [:],
                                using block: (NSDraggingItem, Int, UnsafeMutablePointer<ObjCBool>) -> Void) {
        let objs = pb.readObjects(forClasses: classArray, options: searchOptions) ?? []
        var stop: ObjCBool = false
        for (i, o) in objs.enumerated() {
            block(NSDraggingItem(pasteboardWriter: o as! NSPasteboardWriting), i, &stop)
            if stop.boolValue { break }
        }
    }
    var springLoadingHighlight: NSSpringLoadingHighlight { .none }
    func resetSpringLoading() {}

    // Private bits AppKit / SwiftUI ask the real NSDraggingInfo for.
    var lastOp: UInt = 0
    @objc func _lastDragDestinationOperation() -> UInt { lastOp }
    @objc func _setLastDragDestinationOperation(_ op: UInt) { lastOp = op }

    override func doesNotRecognizeSelector(_ sel: Selector!) {
        print("UIDraggingInfo: unrecognized \(NSStringFromSelector(sel))"); fflush(stdout)
        super.doesNotRecognizeSelector(sel)
    }
    override func responds(to sel: Selector!) -> Bool {
        let r = super.responds(to: sel)
        if !r, ProcessInfo.processInfo.environment["SUMMIT_UITEST_VERBOSE"] != nil { print("UIDraggingInfo: asked \(NSStringFromSelector(sel)) → no"); fflush(stdout) }
        return r
    }
}

extension UIDriver {
    nonisolated(unsafe) static let dummySessionUnsafe: NSDraggingSession =
        (NSDraggingSession.self as NSObject.Type).init() as! NSDraggingSession
}

extension NSApplication {
    @objc func uitest_isActive() -> Bool { true }
}

extension NSEvent {
    @objc class func uitest_pressedMouseButtons() -> Int { UIDriver.buttons }
    @objc class func uitest_mouseLocation() -> NSPoint { UIDriver.mouseScreen }
}
