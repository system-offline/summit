import AppKit

/// [akshell] Popovers stay inside their window. AppKit keeps a popover on its screen, not in its window: one opened
/// from a control near the window's edge (the top bar's search options, a header's "Why these?") hung over it when
/// the window wasn't full screen. When any popover (AppKit or SwiftUI `.popover`) has shown, its window is slid
/// sideways (and down / up if needed) to fit the window it belongs to, 4 pt in. Installed once with the shell.
@MainActor enum PopoverClamp {
    private static var installed = false
    static func install() {
        guard !installed else { return }
        installed = true
        NotificationCenter.default.addObserver(forName: NSPopover.didShowNotification, object: nil, queue: .main) { n in
            MainActor.assumeIsolated { clamp(n.object as? NSPopover) }
        }
        for name in [NSWindow.didMoveNotification, NSWindow.didResizeNotification] {
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { n in
                MainActor.assumeIsolated {
                    guard let w = n.object as? NSWindow, isPopover(w) else { return }
                    clamp(window: w)
                }
            }
        }
    }

    private static func isPopover(_ w: NSWindow) -> Bool { NSStringFromClass(type(of: w)).contains("Popover") }

    /// The window the popover hangs from: the visible ordinary window its arrow side touches the most.
    private static func owner(of pw: NSWindow) -> NSWindow? {
        let probe = pw.frame.insetBy(dx: 0, dy: -24)
        return NSApp.windows
            .filter { $0 !== pw && $0.isVisible && !($0 is NSPanel) && !isPopover($0) && $0.frame.intersects(probe) }
            .max { $0.frame.intersection(probe).width * $0.frame.intersection(probe).height < $1.frame.intersection(probe).width * $1.frame.intersection(probe).height }
    }

    static func clamp(_ p: NSPopover?) {
        if let pw = p?.contentViewController?.view.window { clamp(window: pw) }
    }

    private static var clamping = false
    /// Slides a popover window into its owner window. Also runs when AppKit moves or resizes a shown popover (a
    /// SwiftUI popover's first show sizes its content after `didShow` and re-anchors itself).
    static func clamp(window pw: NSWindow) {
        guard !clamping, pw.isVisible, let owner = pw.parent ?? owner(of: pw), owner !== pw else { return }
        let inside = owner.frame.insetBy(dx: 4, dy: 4)
        var f = pw.frame
        guard f.width <= inside.width, !inside.contains(f) else { return }
        if f.maxX > inside.maxX { f.origin.x = inside.maxX - f.width }
        if f.minX < inside.minX { f.origin.x = inside.minX }
        if f.height <= inside.height {
            if f.maxY > inside.maxY { f.origin.y = inside.maxY - f.height }
            if f.minY < inside.minY { f.origin.y = inside.minY }
        }
        clamping = true
        pw.setFrameOrigin(f.origin)
        clamping = false
    }
}
