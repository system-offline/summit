import AppKit
import PerformEngine

/// [r37] The one way a control holds the mouse: from the press until the button comes up, the drag's events are read
/// here (as NSSlider does) and handed to the control. Nothing else in the window can end it early: a gesture of a parent,
/// a view that is replaced meanwhile, a second mouse button, a scroll. Everything that isn't the mouse goes on as usual:
/// keys (cue, play), timers, the frame loop, the app losing focus.
/// Used by the knobs (`PerformKnobView`), the faders (`PerformLiveFaderView`) and Lighting's sliders (`LightFaderView`).
@MainActor enum PerformHold {
    /// Tests: the events they post are the only button there is (never the user's own hand on the mouse).
    static var buttonDown: () -> Bool = {
        ProcessInfo.processInfo.environment["SUMMIT_UIQA"] == nil && NSEvent.pressedMouseButtons & 1 != 0
    }

    enum End { case released, lost, cancelled }
    /// How the last one ended, and after how many moves (tests).
    private(set) static var last: (how: End, moves: Int)?

    /// Follow the mouse. Returns at once when the button isn't down (then the drag comes as ordinary `mouseDragged` /
    /// `mouseUp` calls: a click already over, or a test). `lock`: once the hand moves, the pointer hides and stays where it
    /// is, so it is still on the control for the next grab. `active`: the control still wants the drag.
    static func follow(_ v: NSView, lock: Bool = false, active: () -> Bool, drag: (NSEvent) -> Void, end ended: (End) -> Void) {
        guard let w = v.window, buttonDown() else { return }
        defer { Pointer.show() }
        Pointer.barred = false
        var moves = 0
        func end(_ how: End) { last = (how, moves); Pointer.show(); ended(how) }
        while active() {
            let go: Bool = autoreleasepool {
                let next = NSApp.nextEvent(matching: .any, until: Date(timeIntervalSinceNow: 0.25), inMode: .eventTracking, dequeue: true)
                // The control went away meanwhile (its screen, its window).
                if v.window !== w || v.isHiddenOrVeiled {
                    end(.lost)
                    if let next, next.type != .leftMouseDragged { NSApp.postEvent(next, atStart: true) }
                    return false
                }
                guard let e = next else {
                    if !buttonDown() { end(.lost); return false }   // the button came up where we don't hear of it
                    return true
                }
                switch e.type {
                case .leftMouseDragged:
                    moves += 1
                    drag(e)
                    if lock { Pointer.hide(for: w) }
                case .leftMouseUp:
                    end(.released); return false
                case .leftMouseDown:   // a new press: the end of the old one got lost
                    end(.lost); NSApp.postEvent(e, atStart: true); return false
                case .keyDown where e.keyCode == 53:   // Esc: as it was before the drag
                    end(.cancelled); return false
                case .rightMouseDown, .rightMouseUp, .rightMouseDragged, .otherMouseDown, .otherMouseUp, .otherMouseDragged, .mouseMoved,
                     .scrollWheel, .magnify, .rotate, .swipe, .smartMagnify, .gesture, .beginGesture, .endGesture, .pressure, .quickLook:
                    break   // one hand, one control
                default:
                    NSApp.sendEvent(e)   // (a key may open a dialog: it runs in here, with the pointer shown, see Pointer)
                }
                return true
            }
            if !go { return }
        }
    }

    /// The hidden, held pointer. One hide has one show, however the drag ends; and anything else that needs the pointer
    /// meanwhile gets it back at once: another app, a dialog or popover (our window is no longer the key one), a menu, the
    /// window closing, the app quitting. It isn't taken again in that drag. (A crash gives it back too: macOS ties both to
    /// the process.)
    @MainActor enum Pointer {
        /// Tests: whether it may be hidden, and what hiding and showing do.
        static var allowed: () -> Bool = {
            ProcessInfo.processInfo.environment["SUMMIT_UIQA"] == nil && !UITest.isRequested && NSApp.isActive
        }
        static var onHide: () -> Void = { CGAssociateMouseAndMouseCursorPosition(0); NSCursor.hide() }
        static var onShow: () -> Void = { CGAssociateMouseAndMouseCursorPosition(1); NSCursor.unhide() }
        private(set) static var hidden = false
        fileprivate static var barred = false
        private static var watch: [NSObjectProtocol] = []
        private static var backstop: Timer?

        static func hide(for w: NSWindow) {
            guard !hidden, !barred, allowed() else { return }
            hidden = true
            onHide()
            let nc = NotificationCenter.default
            let ends: [(Notification.Name, Any?)] = [
                (NSApplication.didResignActiveNotification, nil), (NSApplication.willTerminateNotification, nil),
                (NSWindow.didResignKeyNotification, w), (NSWindow.willCloseNotification, w), (NSWindow.willBeginSheetNotification, w),
                (NSMenu.didBeginTrackingNotification, nil),
            ]
            watch = ends.map { name, o in
                nc.addObserver(forName: name, object: o, queue: nil) { _ in MainActor.assumeIsolated { barred = true; show() } }
            }
            // Should the drag end without a word (an exception on its way out skips our `defer`): the button tells.
            let t = Timer(timeInterval: 0.5, repeats: true) { _ in MainActor.assumeIsolated { if !buttonDown() { show() } } }
            RunLoop.main.add(t, forMode: .common)
            backstop = t
        }
        static func show() {
            guard hidden else { return }
            hidden = false
            backstop?.invalidate(); backstop = nil
            watch.forEach(NotificationCenter.default.removeObserver); watch = []
            onShow()
        }
    }
}
