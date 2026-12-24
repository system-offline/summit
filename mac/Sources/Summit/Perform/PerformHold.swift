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
    private static let mayLock = ProcessInfo.processInfo.environment["SUMMIT_UIQA"] == nil && !UITest.isRequested
    /// Whether the pointer is hidden and held in place now.
    private(set) static var locked = false

    enum End { case released, lost, cancelled }
    /// How the last one ended, and after how many moves (tests).
    private(set) static var last: (how: End, moves: Int)?

    /// Follow the mouse. Returns at once when the button isn't down (then the drag comes as ordinary `mouseDragged` /
    /// `mouseUp` calls: a click already over, or a test). `lock`: once the hand moves, the pointer hides and stays where it
    /// is, so it is still on the control for the next grab. `active`: the control still wants the drag.
    static func follow(_ v: NSView, lock: Bool = false, active: () -> Bool, drag: (NSEvent) -> Void, end ended: (End) -> Void) {
        guard let w = v.window, buttonDown() else { return }
        defer { free() }
        var moves = 0
        func end(_ how: End) { last = (how, moves); ended(how) }
        while active() {
            let go: Bool = autoreleasepool {
                guard let e = NSApp.nextEvent(matching: .any, until: Date(timeIntervalSinceNow: 0.25), inMode: .eventTracking, dequeue: true) else {
                    // The button came up where we don't hear of it, or the control went away.
                    if !buttonDown() || v.window !== w { end(.lost); return false }
                    return true
                }
                switch e.type {
                case .leftMouseDragged:
                    moves += 1
                    drag(e)
                    if lock, mayLock, !locked, NSApp.isActive { CGAssociateMouseAndMouseCursorPosition(0); NSCursor.hide(); locked = true }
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
                    NSApp.sendEvent(e)
                    // Another app came to the front: the pointer is its own again, the drag goes on while the button is down.
                    if !NSApp.isActive { free() }
                    if v.window !== w { end(.lost); return false }
                }
                return true
            }
            if !go { return }
        }
    }

    private static func free() {
        guard locked else { return }
        locked = false
        CGAssociateMouseAndMouseCursorPosition(1)
        NSCursor.unhide()
    }
}
