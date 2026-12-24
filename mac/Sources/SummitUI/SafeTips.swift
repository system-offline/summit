import AppKit

/// [r37] The owner of every tooltip area. AppKit keeps no reference to a tooltip's owner: a string or helper object that
/// was freed while its area was still known crashed the app at the next hover. This one is never freed, and asks the
/// area's view for the text (the view answers `NSViewToolTipOwner`). Always `addTip(rect)`, never `addToolTip` directly.
final class SafeTips: NSObject, NSViewToolTipOwner {
    nonisolated(unsafe) static let shared = SafeTips()
    func view(_ view: NSView, stringForToolTip tag: NSView.ToolTipTag, point: NSPoint, userData data: UnsafeMutableRawPointer?) -> String {
        (view as? NSViewToolTipOwner)?.view(view, stringForToolTip: tag, point: point, userData: data) ?? ""
    }
}
public extension NSView {
    func addTip(_ r: NSRect) { addToolTip(r, owner: SafeTips.shared, userData: nil) }
}
