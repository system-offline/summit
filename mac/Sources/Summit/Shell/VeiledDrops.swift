import AppKit
import ObjectiveC

/// [r37] Hidden (veiled) kept screens catch no drops. AppKit looks for a drop's target among all views registered for its
/// type, whatever `hitTest` says and also when their layer is hidden: tracks dragged onto the upper half of a deck went to
/// an invisible list of another screen lying there. So at each press (a drag starts with one) the drop targets inside
/// hidden screens are taken off, and put back when their screen is shown. Only views that registered are looked at (some
/// dozens), not whole screens. Views that are away by `isHidden` are left alone: AppKit passes them over by itself, and
/// nothing here would hear of them being shown (the sampler's pads took no drops once the strip had been closed).
@MainActor enum VeiledDrops {
    private static let targets = NSHashTable<NSView>.weakObjects()
    private static let off = NSMapTable<NSView, NSArray>.weakToStrongObjects()
    private static var installed = false
    private static var busy = false

    /// Before the first kept screen is built: from here on every drop target is known.
    static func install() {
        guard !installed else { return }
        installed = true
        let sel = #selector(NSView.registerForDraggedTypes(_:))
        guard let m = class_getInstanceMethod(NSView.self, sel) else { return }
        typealias Fn = @convention(c) (NSView, Selector, NSArray) -> Void
        let was = unsafeBitCast(method_getImplementation(m), to: Fn.self)
        let now: @convention(block) (NSView, NSArray) -> Void = { v, types in
            was(v, sel, types)
            guard Thread.isMainThread else { return }
            MainActor.assumeIsolated {
                targets.add(v)
                if !busy { off.removeObject(forKey: v) }   // registered anew meanwhile: the new types count
            }
        }
        method_setImplementation(m, imp_implementationWithBlock(now))
        // Looks only: the press goes on as it is.
        NSEvent.addLocalMonitorForEvents(matching: .leftMouseDown) { e in
            MainActor.assumeIsolated { sweep() }
            return e
        }
    }

    private static func inVeil(_ view: NSView) -> Bool {
        var v: NSView? = view
        while let x = v { if NSView.isVeiled(x) { return true }; v = x.superview }
        return false
    }

    static func sweep() {
        for v in targets.allObjects where v.window != nil && inVeil(v) {
            let t = v.registeredDraggedTypes
            guard !t.isEmpty else { continue }
            off.setObject(t.map(\.rawValue) as NSArray, forKey: v)
            v.unregisterDraggedTypes()
        }
    }

    /// `root` is shown again: its drop targets are back at once (a drag can switch screens on its way).
    static func shown(_ root: NSView) {
        guard off.count > 0 else { return }
        busy = true
        defer { busy = false }
        for v in targets.allObjects where v === root || v.isDescendant(of: root) {
            guard let t = off.object(forKey: v) as? [String], !inVeil(v) else { continue }
            off.removeObject(forKey: v)
            v.registerForDraggedTypes(t.map { NSPasteboard.PasteboardType($0) })
        }
    }
}
