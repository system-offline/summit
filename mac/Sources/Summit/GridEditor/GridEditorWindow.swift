import AppKit
import PerformEngine
import SummitCoreKit
import SummitKit
import SummitUI
import SwiftUI

/// Opens the grid & cue editor in its own window (one per track; opening it again brings it forward). Reached from
/// the track menu ("Edit Grid & Cues…") and the deck header's edit button in Perform.
@MainActor
final class GridEditorWindows: NSObject, NSWindowDelegate {
    static let shared = GridEditorWindows()
    private var windows: [String: NSWindow] = [:]

    var core: SummitCore? { SessionGuard.shared.coreModel?.core }

    func open(uid: String) {
        if let w = windows[uid] {
            w.makeKeyAndOrderFront(nil)
            return
        }
        guard let core else {
            NSSound.beep()
            return
        }
        let model = GridEditorModel(uid: uid, core: core)
        let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1100, height: 720),
                         styleMask: [.titled, .closable, .resizable, .miniaturizable, .fullSizeContentView], backing: .buffered, defer: false)
        w.title = GES.windowTitle
        w.titlebarAppearsTransparent = true
        w.backgroundColor = NSColor(Tokens.bg)
        w.appearance = NSAppearance(named: .darkAqua)
        w.minSize = NSSize(width: 860, height: 610)   // [accents] +50 for the accent lane and legend
        w.isReleasedWhenClosed = false
        let host = NSHostingView(rootView: GridEditorView(model: model).padding(.top, 22))
        host.sizingOptions = [.minSize]
        w.contentView = host
        w.setFrameAutosaveName("summit.gridEditor")
        w.center()
        w.delegate = self
        windows[uid] = w
        w.makeKeyAndOrderFront(nil)
    }

    func windowWillClose(_ n: Notification) {
        guard let w = n.object as? NSWindow, let k = windows.first(where: { $0.value === w })?.key else { return }
        windows[k] = nil
        // drop the content so the audition engine and the model go away
        DispatchQueue.main.async { w.contentView = nil }
    }

    /// Snapshot mode (`SUMMIT_SNAPSHOT_GRIDEDIT=<uid>`): the editor as the window's content.
    static func snapshotView(uid: String, core: SummitCore) -> some View {
        let m = GridEditorModel(uid: uid, core: core)
        // [accents] snapshot only: SUMMIT_SNAPSHOT_GE_SPAN=<seconds in view>, SUMMIT_SNAPSHOT_GE_AT=<view start, s>
        let env = ProcessInfo.processInfo.environment
        if let v = env["SUMMIT_SNAPSHOT_GE_SPAN"].flatMap(Double.init) { m.span = min(max(v, 1.5), 64) }
        if let v = env["SUMMIT_SNAPSHOT_GE_AT"].flatMap(Double.init) {
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { m.viewStart = v }
        }
        return GridEditorView(model: m)
    }
}
