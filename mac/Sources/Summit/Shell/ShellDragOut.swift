import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// Drag a sidebar item out of the main window to open that screen in its own window where you let go. While dragging,
/// a small label follows the pointer ("Release to open in a new window" once outside the window).
struct ShellDragOutModifier: ViewModifier {
    let screen: Screen
    @State private var ghost: ShellDragGhost?

    func body(content: Content) -> some View {
        content.simultaneousGesture(
            DragGesture(minimumDistance: 10, coordinateSpace: .global)
                .onChanged { g in
                    guard let w = ShellWindows.shared?.main else { return }
                    let p = Self.screenPoint(g.location, in: w)
                    let outside = !w.frame.contains(p)
                    if ghost == nil, !UITest.isRequested { ghost = ShellDragGhost(screen: screen) }
                    ghost?.move(to: p, outside: outside)
                }
                .onEnded { g in
                    ghost?.close(); ghost = nil
                    guard let m = ShellWindows.shared, let w = m.main else { return }
                    let p = Self.screenPoint(g.location, in: w)
                    if !w.frame.contains(p) { let s = screen; DispatchQueue.main.async { m.open(.screen(s), at: p) } }   // after the gesture's update
                })
    }

    /// A SwiftUI global point (window content, top-left origin) on the screen.
    static func screenPoint(_ p: CGPoint, in w: NSWindow) -> NSPoint {
        let h = w.contentView?.bounds.height ?? w.frame.height
        return w.convertPoint(toScreen: NSPoint(x: p.x, y: h - p.y))
    }
}

extension View {
    func shellDragOut(_ screen: Screen) -> some View { modifier(ShellDragOutModifier(screen: screen)) }
}

/// The label that follows the pointer during a drag-out.
@MainActor
final class ShellDragGhost {
    private let panel: NSPanel
    private let label: NSTextField
    private let name: String

    init(screen: Screen) {
        name = screen.windowSlot.title
        panel = NSPanel(contentRect: NSRect(x: 0, y: 0, width: 260, height: 30), styleMask: [.borderless, .nonactivatingPanel],
                        backing: .buffered, defer: true)
        panel.isOpaque = false
        panel.backgroundColor = NSColor(Tokens.menuBg)
        panel.level = .floating
        panel.ignoresMouseEvents = true
        panel.hasShadow = true
        label = NSTextField(labelWithString: name)
        label.font = Typo.nsBody(12, weight: .medium)
        label.textColor = NSTokens.text
        label.frame = NSRect(x: 10, y: 6, width: 240, height: 18)
        panel.contentView?.addSubview(label)
    }

    func move(to p: NSPoint, outside: Bool) {
        label.stringValue = outside ? L("shell.win.dropHere", en: "Release to open {name} here", ja: "ここで離すと {name} を開きます", ["name": name])
                                    : L("shell.win.dragOut", en: "Drag out of the window for a new window", ja: "ウィンドウの外へドラッグで新しいウィンドウ")
        label.sizeToFit()
        let w = label.frame.width + 20
        panel.setFrame(NSRect(x: p.x + 14, y: p.y - 40, width: w, height: 30), display: true)
        label.frame.origin = NSPoint(x: 10, y: (30 - label.frame.height) / 2)
        if !panel.isVisible { panel.orderFront(nil) }
    }

    func close() { panel.orderOut(nil) }
}
