import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// [akshell] "+" next to the track: pops the Add to Playlist menu (native NSMenu, built at the click).
struct ShellAddToPlaylistButton: NSViewRepresentable {
    let item: @MainActor () -> TrackMenuItem
    func makeNSView(context: Context) -> NSButton {
        let b = PopButton()
        b.isBordered = false
        b.image = NSImage(systemSymbolName: "plus", accessibilityDescription: L("addToPl").replacingOccurrences(of: "＋ ", with: ""))?
            .withSymbolConfiguration(.init(pointSize: 11, weight: .semibold))
        b.contentTintColor = NSTokens.muted
        b.item = item
        return b
    }
    func updateNSView(_ b: NSButton, context: Context) { (b as? PopButton)?.item = item }
    func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSButton, context: Context) -> CGSize? { CGSize(width: 16, height: 16) }

    final class PopButton: NSButton {
        var item: (@MainActor () -> TrackMenuItem)?
        override func mouseDown(with e: NSEvent) {
            guard let item else { return }
            let i = item()
            let items: [TrackMenuItem]
            if case .submenu(_, _, let children) = i { items = children } else { items = [i] }
            SummitMenu.popUp(items, in: self)
        }
    }
}
